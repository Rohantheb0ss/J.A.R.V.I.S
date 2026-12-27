use super::*;
use crate::{
    error::Error,
    notifications::{Attention, Notifier},
    skills::desktop::{Catalog, Command as SkillCommand},
};
use serde_json::{Value, json};

pub(super) async fn skills(
    catalog: &mut Catalog,
    config: &crate::config::SkillsConfig,
    command: SkillCommand,
    stop: &mut watch::Receiver<u64>,
) -> Option<Event> {
    let selected = if matches!(command, SkillCommand::Browse {}) {
        catalog.clear();
        match tokio::select! {
            _ = stop.changed() => Err(Error::Cancelled),
            result = shell::select_skill() => result,
        } {
            Ok(path) => Some(path),
            Err(Error::Cancelled) => return None,
            Err(_) => {
                return Some(Event::Error {
                    message: "Could not open the skill picker.",
                });
            }
        }
    } else {
        None
    };
    let settings = config.clone();
    let mut local = std::mem::take(catalog);
    let work = tokio::task::spawn_blocking(move || {
        let result = local.run(&settings, command, selected);
        (local, result)
    })
    .await;
    let Ok((local, result)) = work else {
        return Some(Event::Error {
            message: "Skill management is unavailable.",
        });
    };
    if stop.has_changed().unwrap_or(true) {
        return None;
    }
    *catalog = local;
    let data = match result {
        Ok(data) => data,
        Err(error) => {
            let mut data = catalog
                .run(config, SkillCommand::List {}, None)
                .unwrap_or_else(|_| json!({"discovery":false,"installed":[],"available":[]}));
            data["error"] = json!(match error {
                Error::Setup(message) => message,
                _ => "Could not access this skill. Check the folder and permissions.".into(),
            });
            data
        }
    };
    Some(Event::Skills { data })
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Command {
    Status {},
    Login {
        new: bool,
    },
    Select {
        number: u32,
    },
    TestNotification {},
    Notify {
        enabled: bool,
    },
    Revoke {
        id: String,
    },
    Resume {
        id: String,
        path: String,
    },
    Discard {
        id: String,
    },
    Demo {},
    Schedules {
        request: crate::automation::desktop::Command,
    },
    StopAutomation {},
    Acknowledge {
        id: u64,
    },
    Memory {
        page: u16,
        search: String,
    },
}

impl Command {
    pub(super) fn read_only(&self) -> bool {
        matches!(
            self,
            Self::Status {} | Self::Revoke { .. } | Self::StopAutomation {}
        )
    }
}

fn accounts(config: &Config) -> Value {
    crate::chatgpt::Client::new(config)
        .and_then(|client| client.desktop_profiles())
        .unwrap_or(Value::Null)
}

pub(super) fn profiles(config: &Config) -> Event {
    Event::Toolbox {
        data: json!({"profiles":accounts(config)}),
    }
}

pub(super) struct Toolbox {
    notifications: crate::config::NotificationConfig,
    notifier: Option<Notifier>,
    pub(super) schedules: crate::automation::desktop::Panel,
}

impl Toolbox {
    pub(super) fn new(notifications: crate::config::NotificationConfig) -> Self {
        Self {
            notifications,
            notifier: None,
            schedules: Default::default(),
        }
    }

    pub(super) fn notify(&self, attention: Attention) {
        if let Some(notifier) = &self.notifier {
            notifier.emit(attention);
        }
    }

    pub(super) fn schedule_status(&mut self, config: &Config) -> Event {
        let state = crate::automation::desktop_status(config, &mut self.schedules);
        if state.is_err() {
            self.schedules.clear();
        }
        Event::Toolbox {
            data: json!({"automation":state.ok(),"message":null,"error":null}),
        }
    }

    fn snapshot(&mut self, config: &Config, broker: &crate::permissions::Permissions) -> Value {
        let checkpoint = match worker::checkpoint::command("status") {
            Ok(worker::checkpoint::Command::Show(text)) => {
                serde_json::from_str::<Value>(&text).unwrap_or(Value::Null)
            }
            _ => json!({"state":"Unavailable or locked"}),
        };
        json!({
            "profiles":accounts(config),
            "grants":broker.summary(true)["grants"],
            "checkpoint":checkpoint,
            "notifications":self.notifier.as_ref().and_then(Notifier::settings).is_some_and(|n|n.enabled),
            "memory":config.memory.enabled,
            "automation":crate::automation::desktop_status(config,&mut self.schedules).ok(),
            "error":null,"message":null,
        })
    }

    pub(super) fn handle(
        &mut self,
        config: &Config,
        actions: &Actions<'_>,
        command: Command,
    ) -> Event {
        let broker = actions.manager.permissions();
        let result = match command {
            Command::Status {} => Ok(""),
            Command::Memory { page, search } => {
                let text = crate::memory::Memory::new(&config.memory, false)
                    .and_then(|memory| memory.desktop_list(page, &search).ok());
                return Event::Toolbox {
                    data: json!({"memory_text":text.unwrap_or_else(||"Memory is unavailable. Check the configuration or try a shorter search.".into())}),
                };
            }
            Command::Acknowledge { id } => crate::automation::desktop_ack(config, id)
                .map(|_| "Notification acknowledged.")
                .map_err(|_| "Could not acknowledge the notification."),
            Command::Login { .. } => Err("Sign-in unavailable."),
            Command::Select { .. } => Err("Profile change unavailable."),
            Command::TestNotification {} => {
                let notifier = self.notifier.get_or_insert_with(|| {
                    Notifier::start(crate::config::NotificationConfig {
                        enabled: false,
                        ..self.notifications
                    })
                });
                if notifier.settings().is_some() {
                    notifier.emit(Attention::Test);
                    Ok("Test requested. Look for the Windows notification banner.")
                } else {
                    Err("Windows notifications unavailable.")
                }
            }
            Command::Notify { enabled } => {
                let notifier = self
                    .notifier
                    .get_or_insert_with(|| Notifier::start(self.notifications));
                notifier.configure(if enabled { "on" } else { "off" });
                if notifier.settings().is_some() {
                    Ok("Notification preference updated for this session.")
                } else {
                    Err("Windows notifications unavailable.")
                }
            }
            Command::Revoke { id } => {
                if broker.revoke(Some(&id)).0 > 0 {
                    Ok("Permission revoked.")
                } else {
                    Err("Permission expired or unavailable.")
                }
            }
            Command::Schedules { request } => {
                // Schedule changes need only local automation state, never profiles or checkpoints.
                let result = self.schedules.dispatch(config, request);
                let mut event = self.schedule_status(config);
                if let Event::Toolbox { data } = &mut event {
                    match result {
                        Ok(message) => data["message"] = json!(message),
                        Err(Error::Setup(message)) => data["error"] = json!(message),
                        Err(_) => data["error"] = json!("Could not access local schedules."),
                    }
                }
                return event;
            }
            Command::StopAutomation {} => {
                self.schedules.clear();
                crate::automation::stop(config)
                    .map(|_| "Automation stopped.")
                    .map_err(|_| "Could not stop automation.")
            }
            Command::Demo {} => actions
                .submit_workflow(&mut actions.begin_turn(), worker::demo())
                .map(|_| "Demo queued. Open Tasks to see the result.")
                .map_err(|_| "Could not start demo."),
            Command::Discard { id } if valid(&id) => {
                match worker::checkpoint::command(&format!("discard {id}")) {
                    Ok(worker::checkpoint::Command::Show(_)) => Ok("Checkpoint discarded."),
                    Err(error) => Err(error),
                    _ => Err("Unexpected checkpoint response."),
                }
            }
            Command::Resume { id, path }
                if valid(&id) && path.len() <= 1024 && !path.contains(['\n', '\r']) =>
            {
                match worker::checkpoint::command(&format!("resume {id} {path}")) {
                    Ok(worker::checkpoint::Command::Submit(plan)) => actions
                        .submit_workflow(&mut actions.begin_turn(), plan)
                        .map(|_| "Resume queued. Open Tasks to see the result.")
                        .map_err(|_| "Could not resume this checkpoint."),
                    Err(error) => Err(error),
                    _ => Err("Unexpected checkpoint response."),
                }
            }
            _ => Err("Invalid checkpoint request."),
        };
        let mut data = self.snapshot(config, broker);
        match result {
            Ok(message) => data["message"] = json!(message),
            Err(message) => data["error"] = json!(message),
        }
        Event::Toolbox { data }
    }
}

fn valid(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}
