use super::*;
use tokio::time::{Duration, timeout};

#[tokio::test]
async fn desktop_calendar_uses_scoped_catalogue_and_exact_approval() {
    use serde_json::json;
    let fixture = crate::google::fixture::Fixture::new();
    let (manager, _) = TaskManager::new();
    let broker = manager.permissions();
    assert!(crate::google::Turn::new(broker, None, 16384).is_none());
    Access {
        google: true,
        ..Access::default()
    }
    .enable(broker);
    let exposed = || {
        fixture
            .turn(broker)
            .definitions()
            .iter()
            .any(|tool| tool["name"] == "calendar_create_event")
    };
    assert!(!exposed());
    fixture.writable();
    assert!(!exposed());
    Access {
        google: true,
        google_writes: true,
        ..Access::default()
    }
    .enable(broker);
    assert!(exposed());

    for allow in [false, true] {
        let start_calls = fixture.calls();
        fixture.reply(200, json!({"timeMin":"2026-12-17T09:00:00Z","timeMax":"2026-12-17T10:00:00Z","calendars":{"primary":{"busy":[]}}}));
        if allow {
            fixture.reply(403, json!({}));
        }
        let mut turn = fixture.turn(broker);
        let mut notices = broker.notices();
        let (sink, mut events) = mpsc::unbounded_channel();
        let view: View = Arc::new(move |event| {
            let _ = sink.send(event);
        });
        let approval = async {
            let mut dialog = Dialog::default();
            for write in [false, true] {
                let notice = loop {
                    notices.changed().await.unwrap();
                    if let Some(n) = notices.borrow_and_update().clone() {
                        break n;
                    }
                };
                dialog.present(&manager, &view, Some(notice), false);
                let Event::Dismiss = events.recv().await.unwrap() else {
                    panic!("missing dismiss")
                };
                assert!(matches!(events.recv().await, Some(Event::Activity { .. })));
                let Event::GoogleApproval {
                    id,
                    preview,
                    write: actual,
                    ..
                } = events.recv().await.unwrap()
                else {
                    panic!("missing Google preview")
                };
                assert_eq!(actual, write);
                assert!(preview.contains("fixture@example.com"));
                assert_eq!(fixture.calls(), start_calls + usize::from(write));
                if write {
                    assert!(
                        preview.contains("Title: Appointment") && preview.contains("Asia/Dubai")
                    );
                }
                assert!(dialog.take("stale").is_none());
                assert!(broker.decide(dialog.take(&id).unwrap(), !write || allow));
                assert!(dialog.take(&id).is_none());
            }
        };
        let args = json!({"start_time":"2026-12-17T13:00:00+04:00","end_time":"2026-12-17T14:00:00+04:00","time_zone":"Asia/Dubai","title":"Appointment"}).to_string();
        let mut trace = |_: String| {};
        let (result, ()) = timeout(Duration::from_secs(5), async {
            tokio::join!(
                turn.call("calendar_create_event", &args, &mut trace),
                approval
            )
        })
        .await
        .unwrap();
        if !allow {
            assert_eq!(result["error"]["code"], "permission_denied");
        }
        assert_eq!(fixture.calls(), start_calls + 1 + usize::from(allow));
        assert_eq!(
            fixture
                .endpoints()
                .iter()
                .any(|e| matches!(e, crate::google::Endpoint::EventWrite(..))),
            allow
        );
    }
}

#[test]
fn desktop_gemini_key_accepts_only_a_bounded_local_value() {
    for (key, expected) in [
        ("test-key", true),
        ("", false),
        ("bad key", false),
        ("💬", false),
    ] {
        let input: Input =
            serde_json::from_value(serde_json::json!({"kind":"set_gemini_key","key":key})).unwrap();
        let Input::SetGeminiKey { key, remember } = input else {
            panic!("unexpected input")
        };
        assert!(!remember);
        assert_eq!(key.valid(), expected);
    }
    assert!(
        serde_json::from_str::<Input>(
            r#"{"kind":"set_gemini_key","key":"test-key","persist":true}"#
        )
        .is_err()
    );
}

#[test]
fn command_boundary_and_stale_decisions() {
    for request in [
        r#"{"kind":"skills","request":{"action":"browse","path":"C:\\unapproved"}}"#,
        r#"{"kind":"skills","request":{"action":"install","name":"sample"}}"#,
        r#"{"kind":"toolbox","request":{"action":"memory","page":0,"search":"","verb":"clear"}}"#,
        r#"{"kind":"toolbox","request":{"action":"shell","command":"cmd"}}"#,
    ] {
        assert!(serde_json::from_str::<Input>(request).is_err());
    }
    assert!(serde_json::from_str::<Input>(r#"{"kind":"connect_google"}"#).is_ok());
    assert!(
        serde_json::from_str::<Input>(r#"{"kind":"connect_google","client":"file.json"}"#).is_err()
    );
    assert!(serde_json::from_str::<Input>(r#"{"kind":"connect_google","writes":true}"#).is_err());
    assert!(Access::default().calendar().action.is_none());
    assert!(serde_json::from_str::<Input>(r#"{"kind":"approve","code":3}"#).is_err());
    assert!(serde_json::from_str::<Input>(r#"{"kind":"ask","text":"hi","allow":true}"#).is_err());
    let mut gate = Dialog(Some(("current".into(), 8)));
    assert_eq!(gate.take("old"), None);
    assert_eq!(gate.take("current"), Some(8));
    assert_eq!(gate.take("current"), None);
}

#[tokio::test]
async fn desktop_folder_uses_broker_and_reports_verified_or_blocked_steps() {
    // Codex worktrees are under a protected directory. Use a disposable sibling
    // of that directory so this fixture can exercise the real approval flow.
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let parent = if checkout
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case(".codex"))
    {
        dirs::home_dir().unwrap()
    } else {
        checkout.to_path_buf()
    };
    let root = tempfile::tempdir_in(parent).unwrap();
    std::fs::write(root.path().join("private-label.txt"), [1; 115]).unwrap();
    for action in ["approve", "deny", "cancel", "revoke", "close"] {
        let (tx, rx) = mpsc::channel(8);
        let (shutdown, quit) = watch::channel(false);
        let (sink, mut events) = mpsc::unbounded_channel();
        let view: View = Arc::new(move |event| {
            let _ = sink.send(event);
        });
        let server = VIEW.scope(
            view.clone(),
            serve(
                Config::default(),
                Access {
                    details: true,
                    folders: true,
                    ..Access::default()
                },
                rx,
                quit,
                view,
            ),
        );
        let client = async {
            tx.send(Input::Folder {
                path: root.path().display().to_string(),
            })
            .await
            .unwrap();
            let mut seen = false;
            loop {
                match events.recv().await.unwrap() {
                    Event::Permission { id, path, .. } => {
                        assert!(!seen);
                        seen = true;
                        assert_eq!(std::path::Path::new(&path), root.path());
                        tx.send(Input::Decide {
                            id: "wrong".into(),
                            allow: true,
                        })
                        .await
                        .unwrap();
                        let choice = match action {
                            "close" => break,
                            "cancel" => Input::Cancel,
                            "revoke" => Input::Revoke,
                            _ => Input::Decide {
                                id,
                                allow: action == "approve",
                            },
                        };
                        tx.send(choice).await.unwrap();
                    }
                    Event::Activity { text, .. } => {
                        assert!(!text.contains("private-label"));
                        assert!(!text.contains(&root.path().display().to_string()));
                    }
                    Event::Task {
                        state,
                        steps,
                        result,
                        ..
                    } if matches!(state, "completed" | "cancelled" | "failed") => {
                        assert!(seen);
                        if action == "approve" {
                            assert_eq!(state, "completed");
                            assert_eq!(steps.len(), 2);
                            assert!(steps.iter().all(|s| s.state == "verified"));
                            assert!(result.unwrap().contains("115"));
                        } else {
                            assert_ne!(state, "completed");
                            assert!(steps.iter().all(|s| s.state != "verified"));
                        }
                        break;
                    }
                    _ => {}
                }
            }
            shutdown.send_replace(true);
        };
        timeout(Duration::from_secs(12), async {
            tokio::join!(server, client);
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn stream_and_skill_events_are_separate() {
    use std::io::Write;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let view: View = Arc::new(move |event| tx.send(event).unwrap());
    VIEW.scope(view, async {
        stream().unwrap().write_all(b"assistant text").unwrap();
        skill("Guide loaded");
    })
    .await;
    assert!(matches!(
        rx.try_recv(),
        Ok(Event::Activity { area: "model", .. })
    ));
    assert!(matches!(rx.try_recv(),Ok(Event::Delta{text}) if text=="assistant text"));
    assert!(matches!(
        rx.try_recv(),
        Ok(Event::Activity { area: "skill", .. })
    ));
    assert!(stream().is_none());
}
