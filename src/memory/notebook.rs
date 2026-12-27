//! Explicit desktop saves share the memory store implementation, never the CLI file.
use super::*;

impl Memory {
    pub(crate) fn notebook(settings: &MemoryConfig, identity: [u8; 32]) -> Result<Self> {
        let root = settings
            .directory
            .clone()
            .or_else(|| Some(dirs::data_local_dir()?.join("Jarvis").join("memory")))
            .ok_or(Error::Storage)?;
        let name: String = identity.iter().map(|b| format!("{b:02x}")).collect();
        let settings = MemoryConfig {
            directory: Some(root.join("desktop").join(name)),
            enabled: true,
            automatic: false,
            task_experiences: false,
            ..settings.clone()
        };
        Self::new(&settings, false).ok_or(Error::Storage)
    }

    pub(crate) fn entries(&self, query: &str, page: u16) -> Result<Value> {
        if query.len() > 300 || query.chars().any(char::is_control) || page > 999 {
            return Err(Error::Invalid);
        }
        let Some(db) = self.open(false)? else {
            return Ok(json!({"epoch":0,"rows":[]}));
        };
        let epoch = db.number("SELECT epoch FROM revision")?;
        let records = if query.trim().is_empty() {
            self.list(&db, "", 10, i64::from(page) * 10)?
        } else {
            self.search(&db, query, "", 30, false)?
        };
        let rows: Vec<_> = records
            .into_iter()
            .map(|r| {
                json!({
                    "id":r.id, "kind":r.kind,"fact":r.fact,"time":r.created
                })
            })
            .collect();
        Ok(json!({"epoch":epoch, "rows":rows}))
    }

    pub(crate) fn save_entry(&self, text: &str, task: bool) -> Result<()> {
        let fact = valid_text(text, self.settings.record_bytes.min(480))?;
        if fact.contains(['@', '\\']) || fact.contains("://") {
            return Err(Error::Invalid);
        }
        let subject = format!(
            "entry-{}-{}-{}",
            now(),
            std::process::id(),
            crate::permissions::next_id()
        );
        let result = self.write(
            self.epoch()?,
            Draft {
                kind: if task { Kind::Task } else { Kind::Fact },
                project: "desktop",
                subject: &subject,
                fact,
                source: if task {
                    "verified_tool"
                } else {
                    "explicit_user"
                },
                reference: "desktop",
                expiry: 0,
                replaces: None,
            },
        )?;
        match result["status"].as_str() {
            Some("saved" | "already_saved") => Ok(()),
            _ => Err(Error::Invalid),
        }
    }

    pub(crate) fn remove_entry(&self, id: i64, epoch: i64) -> Result<()> {
        self.forget(id, Some(epoch))?
            .then_some(())
            .ok_or(Error::Stale)
    }
}
