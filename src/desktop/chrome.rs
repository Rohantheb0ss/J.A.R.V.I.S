//! Desktop-only setup. No extension commands or tab reads during pairing.
use super::*;
use crate::{
    agent::browser::live::{Connection, EXTENSION, resume},
    permissions::Permissions,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE},
};

const HOST: &str = r"Software\Google\Chrome\NativeMessagingHosts\org.jarvis.paired";
const REG_ERROR: &str = "Could not register the Chrome bridge for this Windows user. Check your Windows and Chrome policies.";

fn manifest(exe: &Path) -> serde_json::Value {
    serde_json::json!({
        "name":"org.jarvis.paired","type":"stdio","description":"J.A.R.V.I.S. local Chrome bridge",
        "path":exe, "allowed_origins":[EXTENSION]
    })
}

fn register() -> Result<(), &'static str> {
    // The in-process test peer uses a disposable pipe and never registers a native host.
    if cfg!(test) {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|_| REG_ERROR)?;
    if !exe.is_absolute()
        || exe.to_str().is_none()
        || exe
            .file_name()
            .is_none_or(|name| !name.eq_ignore_ascii_case("jarvis.exe"))
    {
        return Err("Launch the installed jarvis.exe to connect Chrome.");
    }
    let dir = dirs::data_local_dir()
        .ok_or(REG_ERROR)?
        .join("Jarvis")
        .join("ChromeHost");
    let path = dir.join("org.jarvis.paired.json");
    let target = path.to_str().ok_or(REG_ERROR)?;
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey_with_flags(HOST, KEY_QUERY_VALUE | KEY_SET_VALUE)
        .map_err(|_| REG_ERROR)?;
    match key.get_value::<String, _>("") {
        Ok(old) if !old.eq_ignore_ascii_case(target) => {
            return Err(
                "A different Chrome host owns this registration. Review it before connecting.",
            );
        }
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(REG_ERROR),
        _ => {}
    }
    std::fs::create_dir_all(&dir).map_err(|_| REG_ERROR)?;
    let mut tmp = tempfile::NamedTempFile::new_in(&dir).map_err(|_| REG_ERROR)?;
    serde_json::to_writer(tmp.as_file_mut(), &manifest(&exe)).map_err(|_| REG_ERROR)?;
    tmp.persist(&path).map_err(|_| REG_ERROR)?;
    key.set_value("", &target).map_err(|_| REG_ERROR)
}

pub(super) struct Pairing {
    pipe: Connection,
    code: Option<String>,
    remember: bool,
    expires: Instant,
}

fn record() -> Option<std::path::PathBuf> {
    // Automated desktop fixtures never touch the owner's saved connection.
    if cfg!(test) {
        return None;
    }
    resume::path()
}

pub(super) fn forget() -> bool {
    record().is_none_or(|path| resume::forget(&path).is_ok())
}

impl Pairing {
    pub(super) fn restore() -> Option<Self> {
        Some(Self {
            pipe: resume::listener(&record()?)?,
            code: None,
            remember: true,
            expires: Instant::now() + Duration::from_secs(8),
        })
    }

    pub(super) fn begin(view: &View, remember: bool) -> Option<Self> {
        let result = register().and_then(|()| {
            // A fresh manual pairing supersedes any older remembered session,
            // even if the user chooses session-only this time.
            if !forget() {
                return Err("Could not retire the previous Chrome pairing. Check local storage.");
            }
            Connection::new().ok_or("Cannot open a private pairing channel.")
        });
        match result {
            Ok((pipe, code)) => {
                view(Event::Chrome {
                    status: "pairing",
                    code: Some(code.clone()),
                    error: None,
                });
                Some(Self {
                    pipe,
                    code: Some(code),
                    remember,
                    expires: Instant::now() + Duration::from_secs(120),
                })
            }
            Err(error) => {
                disconnected(view, Some(error));
                None
            }
        }
    }

    pub(super) fn check(slot: &mut Option<Self>, broker: &Permissions, view: &View) {
        let Some(waiting) = slot.as_ref() else { return };
        if Instant::now() >= waiting.expires {
            let restoring = waiting.code.is_none();
            slot.take();
            // A late startup is not a revocation. Leave the protected binding
            // available on next launch, unless the owner disconnects or revokes.
            disconnected(
                view,
                Some(if restoring {
                    "Chrome did not reconnect. Keep Chrome open and reopen this build, or select Connect Chrome for a fresh pairing."
                } else {
                    "Pairing expired. Select Connect Chrome for a fresh code."
                }),
            );
        } else if waiting.pipe.connected() {
            let pairing = slot.take().unwrap();
            let save = pairing.remember && pairing.code.is_some();
            if broker.attach_chrome(pairing.pipe) {
                let error = if save
                    && !record()
                        .zip(broker.chrome())
                        .is_some_and(|(path, pipe)| pipe.remember(&path).is_ok())
                {
                    Some("Connected for this session. Windows could not save the reconnect key.")
                } else {
                    None
                };
                view(Event::Chrome {
                    status: "connected",
                    code: None,
                    error,
                });
            } else {
                disconnected(
                    view,
                    Some("Finish the current task before connecting Chrome."),
                );
            }
        }
    }

    pub(super) fn status(slot: &Option<Self>, broker: &Permissions, view: &View) {
        if let Some(p) = slot {
            view(Event::Chrome {
                status: if p.code.is_some() {
                    "pairing"
                } else {
                    "reconnecting"
                },
                code: p.code.clone(),
                error: None,
            });
        } else if broker.chrome().is_some_and(|p| p.active()) {
            view(Event::Chrome {
                status: "connected",
                code: None,
                error: None,
            });
        } else {
            disconnected(view, None)
        }
    }
}

pub(super) fn disconnected(view: &View, error: Option<&'static str>) {
    view(Event::Chrome {
        status: "disconnected",
        code: None,
        error,
    });
}

pub(super) fn preview(n: &ApprovalNotice, broker: &Permissions) -> Option<(String, bool)> {
    if !broker.chrome_pending(n.code, n.permission.is_none()) {
        return None;
    }
    let safe = crate::terminal::safe_text;
    if let Some(p) = &n.permission {
        if !matches!(
            p.capability,
            Capability::ChromeTabs | Capability::ChromeRead | Capability::ChromeNavigate
        ) || p.lifetime != Lifetime::Session
            || !p.related.is_empty()
            || p.routine
            || p.directory
        {
            return None;
        }
        Some((
            format!(
                "{}\nScope: {}\n{}\nUntil disconnected or revoked. Tab titles, origins and approved page content may reach ChatGPT.",
                p.capability.label(),
                safe(&p.path.to_string_lossy()),
                safe(&p.purpose)
            ),
            true,
        ))
    } else {
        Some((safe(&n.summary).into_owned(), false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chrome_manifest_is_limited_to_our_extension_and_current_binary() {
        let exe = Path::new(r"C:\Example Folder\jarvis.exe");
        let data = manifest(exe);
        assert_eq!(data["path"], exe.to_str().unwrap());
        assert_eq!(
            data["allowed_origins"],
            serde_json::json!(["chrome-extension://gpioompgcdpmkcomlfemglmlcggpcacg/"])
        );
        assert_eq!(data["type"], "stdio");
    }
    #[test]
    fn chrome_pairing_expires_and_only_connects_after_peer_arrives() {
        let broker = Permissions::default();
        let (tx, mut rx) = mpsc::unbounded_channel();
        let view: View = Arc::new(move |event| tx.send(event).unwrap());
        for expired in [true, false] {
            let (pipe, code) = Connection::new().unwrap();
            let _peer = Connection::fixture_pipe(&code);
            let mut slot = Some(Pairing {
                pipe,
                code: Some(code),
                remember: false,
                expires: Instant::now() + Duration::from_secs(if expired { 0 } else { 60 }),
            });
            Pairing::check(&mut slot, &broker, &view);
            assert!(slot.is_none());
            assert_eq!(broker.browser_enabled(), !expired);
            let Event::Chrome { status, code, .. } = rx.try_recv().unwrap() else {
                panic!("missing status")
            };
            assert_eq!(status, if expired { "disconnected" } else { "connected" });
            assert!(code.is_none());
        }
    }
}
