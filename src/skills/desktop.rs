//! Local skill management. Only an explicit desktop decision can consume a review.
use super::{
    store::{Package, Store},
    *,
};
use crate::config::SkillsConfig;
use std::time::{Duration, Instant};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Command {
    List {},
    Example { name: String },
    Browse {},
    View { name: String },
    Enable { name: String },
    Disable { name: String },
    Remove { name: String },
    Decide { id: String, allow: bool },
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Install,
    Enable,
    Remove,
    View,
}

struct Pending {
    id: String,
    deadline: Instant,
    package: Package,
    action: Action,
}

#[derive(Default)]
pub(crate) struct Catalog {
    pending: Option<Pending>,
}

pub(crate) fn timetable_guide() -> Result<String> {
    Ok(Package::bundled(
        include_str!("../../skills/timetable-to-calendar/SKILL.md"),
        None,
    )?
    .body)
}

fn examples() -> Result<[Package; 4]> {
    Ok([
        Package::bundled(include_str!("../../skills/code-review/SKILL.md"), None)?,
        Package::bundled(
            include_str!("../../skills/company-research/SKILL.md"),
            Some((
                "references/brief.md",
                include_str!("../../skills/company-research/references/brief.md"),
            )),
        )?,
        Package::bundled(include_str!("../../skills/file-organizer/SKILL.md"), None)?,
        Package::bundled(
            include_str!("../../skills/interview-preparation/SKILL.md"),
            None,
        )?,
    ])
}

impl Catalog {
    pub(crate) fn clear(&mut self) {
        self.pending = None;
    }

    pub(crate) fn run(
        &mut self,
        config: &SkillsConfig,
        command: Command,
        selected: Option<PathBuf>,
    ) -> Result<serde_json::Value> {
        let pending = self.pending.take();
        let store = Store::new(config)?;
        let mut review = None;
        let mut message = None;
        let request = match command {
            Command::List {} => None,
            Command::Example { name } => {
                let package = examples()?
                    .into_iter()
                    .find(|p| p.data.name == name)
                    .ok_or_else(|| invalid("Unknown bundled skill."))?;
                Some((Action::Install, package))
            }
            Command::Browse {} => {
                let file = selected.ok_or(Error::Cancelled)?;
                if file.file_name() != Some(std::ffi::OsStr::new(MANIFEST)) {
                    return Err(invalid("Select the SKILL.md file inside the skill folder."));
                }
                let parent = file
                    .parent()
                    .ok_or_else(|| invalid("Select a skill folder."))?;
                Some((Action::Install, Package::read(parent, false)?))
            }
            Command::View { name } => Some((Action::View, store.package(&name)?)),
            Command::Enable { name } => {
                if !config.enabled {
                    return Err(invalid(
                        "Skill discovery is disabled in the active configuration.",
                    ));
                }
                Some((Action::Enable, store.package(&name)?))
            }
            Command::Remove { name } => Some((Action::Remove, store.package(&name)?)),
            Command::Disable { name } => {
                store.enable(&name, false)?;
                message = Some("Skill disabled.");
                None
            }
            Command::Decide { id, allow } => {
                let pending = pending
                    .filter(|p| p.id == id && Instant::now() < p.deadline)
                    .ok_or_else(|| invalid("This review expired. Open the skill again."))?;
                if allow {
                    let package = &pending.package;
                    let key = &package.data.name;
                    message = Some(match pending.action {
                        Action::Install => {
                            store.install(package)?;
                            "Installed disabled. Enable the skill when you’re ready to use it."
                        }
                        Action::Enable if config.enabled => {
                            store.set_enabled(key, true, Some(package))?;
                            "Skill enabled for future requests."
                        }
                        Action::Remove => {
                            store.remove_reviewed(key, Some(package))?;
                            "Skill removed."
                        }
                        _ => return Err(invalid("This action is unavailable.")),
                    });
                }
                None
            }
        };
        let entries = store.list()?;
        let installed: Vec<_> = entries
            .values()
            .map(|e| {
                serde_json::json!({
                    "data": e.data, "enabled": e.enabled
                })
            })
            .collect();
        let available: Vec<_> = examples()?
            .into_iter()
            .filter(|p| !entries.contains_key(&p.data.name))
            .map(|p| p.data)
            .collect();
        if let Some((action, package)) = request {
            let id = crate::permissions::random::<16>()
                .ok_or_else(|| invalid("Cannot start a secure review."))?
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>();
            let files: Vec<_> = package
                .paths()
                .map(|path| {
                    serde_json::json!({
                        "path": path, "text": package.resource(path)
                    })
                })
                .collect();
            review = Some(
                serde_json::json!({"id":id,"action":action,"name":package.data.name,"files":files}),
            );
            if !matches!(action, Action::View) {
                self.pending = Some(Pending {
                    id,
                    action,
                    package,
                    deadline: Instant::now() + Duration::from_secs(300),
                });
            }
        }
        Ok(serde_json::json!({
            "discovery":config.enabled, "installed":installed, "available":available,
            "review":review, "message":message
        }))
    }
}
