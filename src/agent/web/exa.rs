//! Desktop-only Exa overrides. A credential never enables web access.
use super::{SearchProvider, Secret, ToolError, ToolResult, search};
use crate::chatgpt::vault::Vault;
use serde::{Deserialize, Serialize};
use std::sync::Mutex;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    exa_key: Secret,
}

#[derive(Clone, Serialize)]
pub(crate) struct Status {
    source: &'static str,
    provider: SearchProvider,
    saved: bool,
    unreadable: bool,
}

pub(crate) struct Keys {
    vault: Option<Vault>,
    session: Mutex<Option<Secret>>,
    environment: fn() -> Option<Secret>,
}

const UNREADABLE: &str =
    "Cannot read the saved Exa key. Replace or forget it in Settings → Web search.";
const MISSING: &str =
    "Exa key missing or invalid. Open Settings → Web search or check EXA_API_KEY.";

impl Keys {
    pub(crate) fn new() -> Self {
        Self {
            vault: Vault::open_exa().ok(),
            session: Mutex::new(None),
            environment: || SearchProvider::Exa.credential().ok().map(Secret),
        }
    }

    #[cfg(test)]
    pub(super) fn fixture(path: &std::path::Path) -> Self {
        Self {
            vault: Some(Vault::at(path.to_owned())),
            session: Mutex::new(None),
            environment: || None,
        }
    }

    fn saved(&self) -> Result<Option<Secret>, &'static str> {
        let record: Option<Record> = self
            .vault
            .as_ref()
            .ok_or(UNREADABLE)?
            .load_value()
            .map_err(|_| UNREADABLE)?;
        match record {
            Some(record) if search::valid_key(&record.exa_key.0) => Ok(Some(record.exa_key)),
            Some(_) => Err(UNREADABLE),
            None => Ok(None),
        }
    }

    pub(crate) fn status(&self, provider: SearchProvider) -> Status {
        let session = self.session.lock().unwrap();
        let saved = self.saved();
        let source = if session.is_some() {
            "session"
        } else {
            match &saved {
                Err(_) => "unavailable",
                Ok(Some(_)) => "saved",
                Ok(None) if (self.environment)().is_some() => "environment",
                Ok(None) => "missing",
            }
        };
        Status {
            source,
            provider,
            saved: matches!(saved, Ok(Some(_))),
            unreadable: saved.is_err(),
        }
    }

    pub(super) fn credential(&self) -> ToolResult<Secret> {
        if let Some(key) = self.session.lock().unwrap().as_ref() {
            return Ok(key.clone());
        }
        self.saved()
            .map_err(ToolError::WebProvider)?
            .or_else(self.environment)
            .ok_or(ToolError::WebProvider(MISSING))
    }

    pub(super) fn protected(&self, selected: bool) -> [Option<Secret>; 2] {
        let session = self.session.lock().unwrap();
        if selected && session.is_none() {
            return [None, None];
        }
        [
            if selected { None } else { session.clone() },
            self.saved().ok().flatten(),
        ]
    }

    pub(crate) fn set(&self, key: Secret, remember: bool) -> Result<&'static str, &'static str> {
        if !search::valid_key(&key.0) {
            return Err("Invalid Exa key. Use 12–256 printable ASCII characters without spaces.");
        }
        let mut session = self.session.lock().unwrap();
        if !remember {
            *session = Some(key);
            return Ok("Session key set. Awaiting an approved Exa search.");
        }
        if self.vault.as_ref().is_none_or(|vault| {
            vault
                .lock()
                .and_then(|lock| lock.save_value(&Record { exa_key: key }))
                .is_err()
        }) {
            return Err(
                "Could not save the Exa key. Check the Windows credential store. Previous keys unchanged.",
            );
        }
        *session = None;
        Ok("Key saved. Awaiting an approved Exa search.")
    }

    pub(crate) fn forget(&self) -> Result<&'static str, &'static str> {
        let mut session = self.session.lock().unwrap();
        if self
            .vault
            .as_ref()
            .is_none_or(|vault| vault.lock().and_then(|lock| lock.clear_value()).is_err())
        {
            return Err("Could not remove the saved Exa key. Previous keys unchanged.");
        }
        *session = None;
        Ok("Saved and session keys cleared.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const FIRST: &str = "mock-exa-key-first";
    const SECOND: &str = "mock-exa-key-second";
    const ENV: &str = "mock-environment-key";

    fn fixture(path: &std::path::Path) -> Keys {
        let mut keys = Keys::fixture(path);
        keys.environment = || Some(Secret(ENV.into()));
        keys
    }

    #[test]
    fn desktop_exa_precedence_reload_replacement_and_forget() {
        let root = tempfile::tempdir().unwrap();
        let keys = fixture(root.path());
        let provider = SearchProvider::Exa;
        assert_eq!(keys.status(provider).source, "environment");
        assert!(
            keys.set(Secret(FIRST.into()), true)
                .unwrap()
                .contains("saved")
        );
        let bytes = std::fs::read(root.path().join("credentials.dpapi")).unwrap();
        assert!(!bytes.windows(FIRST.len()).any(|s| s == FIRST.as_bytes()));
        keys.set(Secret(SECOND.into()), false).unwrap();
        let status = keys.status(SearchProvider::Brave);
        assert!(
            status.saved && status.provider == SearchProvider::Brave && status.source == "session"
        );
        let data = serde_json::to_string(&status).unwrap();
        assert!(![FIRST, SECOND, ENV].iter().any(|key| data.contains(key)));
        assert!(keys.credential().unwrap().0 == SECOND);
        drop(keys);
        let keys = fixture(root.path());
        assert_eq!(keys.status(provider).source, "saved");
        assert!(keys.credential().unwrap().0 == FIRST);
        keys.set(Secret(SECOND.into()), true).unwrap();
        assert!(fixture(root.path()).credential().unwrap().0 == SECOND);
        keys.set(Secret(FIRST.into()), false).unwrap();
        keys.forget().unwrap();
        assert!(keys.credential().unwrap().0 == ENV);
        assert!(!root.path().join("credentials.dpapi").exists());
    }

    #[test]
    fn desktop_exa_rejects_foreign_records_and_forgets_only_its_own_key() {
        let root = tempfile::tempdir().unwrap();
        let gemini = Vault::at(root.path().join("gemini"));
        gemini.lock().unwrap().save_value(&FIRST).unwrap();
        let keys = fixture(&root.path().join("exa"));
        keys.vault
            .as_ref()
            .unwrap()
            .lock()
            .unwrap()
            .save_value(&FIRST)
            .unwrap();
        assert!(keys.status(SearchProvider::Exa).unreadable);
        assert!(keys.credential().is_err());
        keys.set(Secret(SECOND.into()), true).unwrap();
        assert!(keys.credential().unwrap().0 == SECOND);
        keys.forget().unwrap();
        assert!(gemini.load_value::<String>().unwrap() == FIRST);
    }

    #[test]
    fn desktop_exa_failed_replacement_and_corrupt_record_fail_closed() {
        let root = tempfile::tempdir().unwrap();
        let keys = fixture(root.path());
        keys.set(Secret(FIRST.into()), true).unwrap();
        for bad in ["short", "invalid key length", &"a".repeat(257)] {
            assert!(
                keys.set(Secret(bad.into()), true)
                    .unwrap_err()
                    .contains("Invalid")
            );
        }
        keys.set(Secret(SECOND.into()), false).unwrap();
        let lock = keys.vault.as_ref().unwrap().lock().unwrap();
        assert!(
            keys.set(Secret(ENV.into()), true)
                .unwrap_err()
                .contains("Could not save")
        );
        assert!(keys.forget().unwrap_err().contains("Could not remove"));
        assert!(keys.credential().unwrap().0 == SECOND);
        drop(lock);
        assert!(fixture(root.path()).credential().unwrap().0 == FIRST);
        std::fs::write(root.path().join("credentials.dpapi"), b"invalid").unwrap();
        let keys = fixture(root.path());
        assert!(keys.status(SearchProvider::Exa).unreadable);
        assert!(matches!(
            keys.credential(),
            Err(ToolError::WebProvider(UNREADABLE))
        ));
        keys.set(Secret(SECOND.into()), false).unwrap();
        assert!(keys.credential().unwrap().0 == SECOND);
        keys.forget().unwrap();
        assert!(keys.credential().unwrap().0 == ENV);
    }
}
