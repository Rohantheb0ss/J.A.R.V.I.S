use super::*;
use tokio::time::{Duration, timeout};

#[tokio::test]
async fn desktop_schedules_require_the_launch_gate_before_store_access() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    let root = dir.path().join("disallowed");
    config.automation.directory = Some(root.clone());
    let (tx, rx) = mpsc::channel(2);
    let (shutdown, quit) = watch::channel(false);
    let (sink, mut events) = mpsc::unbounded_channel();
    let view: View = Arc::new(move |ev| {
        let _ = sink.send(ev);
    });
    let server = serve(config, Access::default(), rx, quit, view);
    let client = async {
        tx.send(serde_json::from_str::<Input>(r#"{"kind":"toolbox","request":{"action":"schedules","request":{"operation":"start"}}}"#).unwrap()).await.unwrap();
        while let Some(event) = events.recv().await {
            if let Event::Error { message } = event {
                assert!(message.contains("productivity"));
                assert!(!root.exists());
                shutdown.send(true).unwrap();
                return;
            }
        }
        panic!("Missing gate result");
    };
    timeout(Duration::from_secs(5), async {
        tokio::join!(server, client);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn desktop_schedules_run_with_paired_chrome_without_sharing_access() {
    use crate::agent::browser::live::Connection;
    use serde_json::{Value, json};

    let dir = tempfile::tempdir().unwrap();
    let mut config = Config::default();
    config.automation.directory = Some(dir.path().join("automation"));
    let (tx, rx) = mpsc::channel(2);
    let (shutdown, quit) = watch::channel(false);
    let (sink, mut events) = mpsc::unbounded_channel();
    let view: View = Arc::new(move |event| {
        let _ = sink.send(event);
    });
    let access = Access {
        productivity: true,
        google: true,
        ..Access::default()
    };
    let server = Box::pin(serve(config.clone(), access, rx, quit, view));
    let schedule = |request: Value| Input::Toolbox {
        request: controls::Command::Schedules {
            request: serde_json::from_value(request).unwrap(),
        },
    };
    async fn status(events: &mut mpsc::UnboundedReceiver<Event>) -> Value {
        loop {
            match events.recv().await.unwrap() {
                Event::Toolbox { data } => {
                    assert!(data["error"].is_null());
                    return data["automation"].clone();
                }
                Event::Error { message } => panic!("{message}"),
                _ => {}
            }
        }
    }
    let client = async {
        tx.send(schedule(json!({"operation":"save","what":{"kind":"reminder","message":"Fixture"},"when":{"kind":"interval","minutes":5}}))).await.unwrap();
        assert_eq!(status(&mut events).await["editor"]["running"], false);
        tx.send(schedule(
            json!({"operation":"review","key":{"id":1,"version":1},"days":1}),
        ))
        .await
        .unwrap();
        let review = status(&mut events).await;
        let token = &review["editor"]["review"]["token"];
        tx.send(schedule(json!({"operation":"approve","token":token})))
            .await
            .unwrap();
        assert_eq!(status(&mut events).await["editor"]["running"], false);
        tx.send(schedule(json!({"operation":"start"})))
            .await
            .unwrap();
        assert_eq!(status(&mut events).await["editor"]["running"], true);

        // Starting a pairing must discard any unfinished review, but keep the runner.
        tx.send(schedule(
            json!({"operation":"review","key":{"id":1,"version":2},"days":2}),
        ))
        .await
        .unwrap();
        let pending = status(&mut events).await;
        let old_token = &pending["editor"]["review"]["token"];
        assert!(old_token.is_string());
        tx.send(Input::ConnectChrome { remember: false })
            .await
            .unwrap();
        let _peer = loop {
            match events.recv().await.unwrap() {
                Event::Chrome {
                    status: "pairing",
                    code: Some(code),
                    ..
                } => break Connection::fixture_pipe(&code),
                Event::Toolbox { data } => {
                    assert_eq!(data["automation"]["editor"]["running"], true);
                    assert!(data["automation"]["editor"]["review"].is_null());
                }
                Event::Chrome { .. } | Event::Error { .. } => panic!("Pairing failed"),
                _ => {}
            }
        };
        while !matches!(
            events.recv().await.unwrap(),
            Event::Chrome {
                status: "connected",
                ..
            }
        ) {}
        tx.send(schedule(json!({"operation":"approve","token":old_token})))
            .await
            .unwrap();
        assert!(
            matches!(events.recv().await, Some(Event::Toolbox{data}) if data["error"].as_str().is_some_and(|m| m.contains("Review expired")))
        );
        tx.send(schedule(json!({"operation":"stop"})))
            .await
            .unwrap();
        assert_eq!(status(&mut events).await["editor"]["running"], false);
        crate::automation::desktop::make_due(&config);
        tx.send(schedule(json!({"operation":"start"})))
            .await
            .unwrap();
        let state = status(&mut events).await;
        assert_eq!(state["editor"]["running"], true);
        assert_eq!(state["inbox"].as_array().unwrap().len(), 0);
        let delivered = status(&mut events).await;
        assert_eq!(delivered["inbox"].as_array().unwrap().len(), 1);
        assert_eq!(delivered["inbox"][0]["detail"], "Fixture");
        tx.send(Input::CalendarReads { session: true })
            .await
            .unwrap();
        assert!(
            matches!(events.recv().await, Some(Event::Error{message}) if message.contains("not enabled"))
        );
        tx.send(Input::Folder {
            path: "X:\\fixture".into(),
        })
        .await
        .unwrap();
        assert!(
            matches!(events.recv().await, Some(Event::Error{message}) if message.contains("folder metadata access at launch"))
        );
        tx.send(Input::Cancel).await.unwrap();
        assert_eq!(status(&mut events).await["editor"]["running"], false);
        shutdown.send(true).unwrap();
    };
    timeout(Duration::from_secs(10), async {
        tokio::join!(server, client);
    })
    .await
    .unwrap();
}

#[test]
fn desktop_control_launch_requires_explicit_inspection_and_defaults_off() {
    use clap::Parser;
    let basic = ["jarvis", "gui"];
    let Some(crate::Action::Gui {
        allow_ui_control,
        allow_ui_inspection,
        ..
    }) = crate::Args::try_parse_from(basic).unwrap().action
    else {
        panic!()
    };
    assert!(!allow_ui_control && !allow_ui_inspection);
    for args in [
        vec!["--allow-ui-control"],
        vec!["--allow-ui-control", "--allow-system-details"],
        vec!["--allow-ui-control", "--allow-ui-inspection"],
    ] {
        assert!(crate::Args::try_parse_from(basic.into_iter().chain(args)).is_err());
    }
    assert!(
        crate::Args::try_parse_from(basic.into_iter().chain([
            "--allow-ui-control",
            "--allow-ui-inspection",
            "--allow-system-details",
            "--allow-window-vision",
            "--allow-folder-metadata",
            "--allow-google",
            "--allow-google-writes"
        ]))
        .is_ok()
    );
}

#[tokio::test]
async fn desktop_calendar_uses_scoped_catalogue_and_exact_approval() {
    check_calendar_approvals(false).await;
}

#[tokio::test]
async fn paired_calendar_requires_unmodified_read_and_write_approvals() {
    check_calendar_approvals(true).await;
}

async fn check_calendar_approvals(paired: bool) {
    use crate::agent::browser::live::Connection;
    use serde_json::json;
    let fixture = crate::google::fixture::Fixture::new();
    let (manager, _) = TaskManager::new();
    let broker = manager.permissions();
    let _peer = paired.then(|| {
        let (pipe, key) = Connection::new().unwrap();
        let peer = Connection::fixture_pipe(&key);
        assert!(broker.attach_chrome(pipe));
        peer
    });
    let calendar = broker.for_workspace();
    assert!(crate::google::Turn::new(&calendar, None, 16384).is_none());
    Access {
        google: true,
        ..Access::default()
    }
    .enable(broker);
    let exposed = || {
        fixture
            .turn(&calendar)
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
    if paired {
        assert!(broker.google_epoch().is_none());
        let mut turn = fixture.turn(&calendar);
        assert!(
            turn.definitions()
                .iter()
                .all(|t| t["name"].as_str().unwrap().starts_with("calendar_"))
        );
        for name in ["gmail_search", "gmail_send", "productivity_overview"] {
            assert_eq!(
                turn.call(name, "{}", &mut |_| {}).await["error"]["code"],
                "permission_denied"
            );
        }
        assert_eq!(fixture.calls(), 0);
    }

    for allow in [false, true] {
        let start_calls = fixture.calls();
        fixture.reply(200, json!({"timeMin":"2026-12-17T09:00:00Z","timeMax":"2026-12-17T10:00:00Z","calendars":{"primary":{"busy":[]}}}));
        if allow {
            fixture.reply(403, json!({}));
        }
        let mut turn = fixture.turn(&calendar);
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
                dialog.present(&manager, &view, Some(notice), false, None);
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
    if paired {
        let previous = fixture.turn(&calendar);
        assert!(previous.recheck());
        broker.revoke(None);
        assert!(!previous.recheck());
        assert!(broker.detach_chrome(true));
        let (pipe, key) = Connection::new().unwrap();
        let _next = Connection::fixture_pipe(&key);
        assert!(broker.attach_chrome(pipe));
        assert!(calendar.google_epoch().is_none());
        assert!(broker.for_workspace().google_epoch().is_some());
    }
}

#[tokio::test]
async fn desktop_exa_key_actions_require_web_launch_access() {
    let (tx, rx) = mpsc::channel(2);
    let (shutdown, quit) = watch::channel(false);
    let (sink, mut events) = mpsc::unbounded_channel();
    let view: View = Arc::new(move |ev| {
        let _ = sink.send(ev);
    });
    let server = serve(Config::default(), Access::default(), rx, quit, view);
    let client = async {
        let input = serde_json::from_str::<Input>(
            r#"{"kind":"set_exa_key","key":"fixture-exa-token","remember":false}"#,
        )
        .unwrap();
        tx.send(input).await.unwrap();
        while let Some(event) = events.recv().await {
            assert!(
                !serde_json::to_string(&event)
                    .unwrap()
                    .contains("fixture-exa-token")
            );
            if let Event::Error { message } = event {
                assert!(message.contains("--allow-web"));
                shutdown.send(true).unwrap();
                return;
            }
        }
        panic!("Missing web gate");
    };
    timeout(Duration::from_secs(5), async {
        tokio::join!(server, client);
    })
    .await
    .unwrap();
}

#[test]
fn desktop_key_rejection_only_names_the_affected_provider() {
    for provider in ["gemini", "exa"] {
        let request: Input = serde_json::from_value(serde_json::json!({
            "kind":format!("set_{provider}_key"),"key":"synthetic-secret","remember":true
        }))
        .unwrap();
        assert_eq!(
            serde_json::to_value(request.rejected("Busy")).unwrap(),
            serde_json::json!({"kind":"key_error","provider":provider,"message":"Busy"})
        );
    }
    assert!(matches!(Input::Voice.rejected("Busy"), Event::Error { .. }));
}

#[test]
fn desktop_gemini_key_status_keeps_storage_and_active_source_separate() {
    for (session, saved, env, expected) in [
        (false, Some(false), false, "missing"),
        (false, Some(false), true, "environment"),
        (false, Some(true), true, "saved"),
        (true, Some(true), true, "session"),
        (true, Some(false), false, "session"),
        (true, None, true, "session"),
        (false, None, true, "unavailable"),
    ] {
        let status = GeminiStatus::resolve(session, saved, || {
            assert!(!session && saved == Some(false));
            env
        });
        assert_eq!(
            serde_json::to_value(status).unwrap(),
            serde_json::json!({"source":expected,"saved":saved==Some(true),"unreadable":saved.is_none()})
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

#[tokio::test]
async fn paired_voice_dialog_cannot_be_approved_as_chrome_or_replayed() {
    use crate::{
        agent::browser::live::Connection,
        permissions::{Decision, WorkScope},
    };
    let (manager, _worker) = TaskManager::new();
    let (pipe, key) = Connection::new().unwrap();
    let _peer = Connection::fixture_pipe(&key);
    let broker = manager.permissions();
    assert!(broker.attach_chrome(pipe));
    let task = manager
        .submit_task(crate::task::SubmitTask {
            instruction: "Fixture".into(),
            context: crate::task::TaskContext::PairedVoice(1),
            ..Default::default()
        })
        .unwrap();
    broker.start_work(&task, WorkScope::PairedVoice);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let view: View = Arc::new(move |event| tx.send(event).unwrap());
    let mut notices = broker.notices();
    let request = broker.confirm_voice(&task, "Fixture");
    let approve = async {
        notices.changed().await.unwrap();
        let notice = notices.borrow().clone().unwrap();
        assert!(!broker.chrome_pending(notice.code, true));
        assert!(!broker.chrome_pending(notice.code, false));
        let mut dialog = Dialog::default();
        dialog.present(&manager, &view, Some(notice), true, None);
        assert!(matches!(rx.try_recv(), Ok(Event::Dismiss)));
        assert!(matches!(rx.try_recv(), Ok(Event::Activity { .. })));
        let Event::VoiceApproval { id, preview, .. } = rx.try_recv().unwrap() else {
            panic!("expected voice approval")
        };
        assert_eq!(preview, "Fixture");
        assert!(!dialog.decide("stale", true, broker, &view));
        assert!(dialog.decide(&id, true, broker, &view));
        assert!(!dialog.decide(&id, true, broker, &view));
    };
    let (result, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(request, approve)
    })
    .await
    .unwrap();
    assert_eq!(result, Decision::Approved);
    broker.end_task(&task);
    assert!(broker.chrome().unwrap().active());
}

#[tokio::test]
async fn desktop_chrome_scopes_exact_actions_and_fresh_pairings() {
    use crate::{
        agent::browser::live::Connection,
        permissions::{Decision, Proposal},
    };
    let (manager, _worker) = TaskManager::new();
    let broker = manager.permissions();
    Access {
        google: true,
        google_writes: true,
        ..Access::default()
    }
    .enable(broker);
    let (server, key) = Connection::new().unwrap();
    assert!(!server.connected());
    let peer = Connection::fixture_pipe(&key);
    assert!(server.connected());
    assert!(broker.attach_chrome(server));
    assert!(broker.google_epoch().is_none());
    let task = manager
        .submit_task(crate::task::SubmitTask {
            instruction: "Fixture".into(),
            ..Default::default()
        })
        .unwrap();
    broker.start_task(&task);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let view: View = Arc::new(move |event| tx.send(event).unwrap());
    let mut dialog = Dialog::default();
    let mut notices = broker.notices();
    let mut decide = |notice, session, allow| {
        dialog.present(&manager, &view, Some(notice), true, None);
        assert!(matches!(rx.try_recv(), Ok(Event::Dismiss)));
        assert!(matches!(rx.try_recv(), Ok(Event::Activity { .. })));
        let Event::ChromeApproval {
            id,
            preview,
            session: actual,
            ..
        } = rx.try_recv().unwrap()
        else {
            panic!("Missing Chrome approval")
        };
        assert_eq!(actual, session);
        assert!(preview.contains("https://example.org"));
        assert!(broker.decide(dialog.take(&id).unwrap(), allow));
        assert!(dialog.take(&id).is_none());
    };
    let cap = Capability::ChromeRead;
    let label = "t1 / w1 / https://example.org";
    let proposal = Proposal {
        capability: cap,
        path: label.into(),
        label: label.into(),
        directory: false,
        lifetime: Lifetime::Session,
        seconds: None,
        purpose: "Fixture".into(),
    };
    let mut request = broker.request(&task, proposal.clone()).unwrap();
    let notice = notices.borrow_and_update().clone().unwrap();
    decide(notice, true, true);
    assert_eq!(request.wait().await, Decision::Approved);
    let id = request.install(Default::default()).unwrap();
    let lease = broker.browser_lease(&task, &id, cap, label).unwrap();
    for allow in [false, true] {
        let action = broker.confirm_action(
            &task,
            "Chrome click https://example.org".into(),
            vec![lease.clone()],
        );
        let (decision, ()) = tokio::join!(action, async {
            let notice = loop {
                timeout(Duration::from_secs(2), notices.changed())
                    .await
                    .unwrap()
                    .unwrap();
                if let Some(notice) = notices.borrow_and_update().clone() {
                    break notice;
                }
            };
            decide(notice, false, allow);
        });
        assert_eq!(
            decision,
            if allow {
                Decision::Approved
            } else {
                Decision::Denied
            }
        );
    }
    assert!(
        !broker.begin_guidance(true),
        "a Chrome task still owns the worker"
    );
    assert!(!broker.begin_gui_ui(true, true, Default::default()));
    let folder = Proposal {
        capability: Capability::FilesystemMetadata,
        directory: true,
        lifetime: Lifetime::Task,
        path: r"C:\fixture".into(),
        ..proposal.clone()
    };
    assert!(broker.request(&task, folder.clone()).is_none());
    broker.end_task(&task);
    let connection = broker.chrome().unwrap();

    assert!(broker.begin_gui_ui(true, true, Default::default()));
    assert!(broker.ui_control_enabled() && broker.window_vision_enabled());
    assert!(broker.application_ui_lease("window-1").is_none());
    assert!(
        broker
            .matching(&crate::task::TaskId::local_access(), &proposal, cap)
            .is_none()
    );
    broker.end_guidance(true);
    assert!(!broker.ui_control_enabled() && !broker.window_vision_enabled());

    broker.start_work(&task, crate::permissions::WorkScope::PairedWorker);
    assert!(
        broker.request(&task, folder.clone()).is_none(),
        "folder launch gate"
    );
    broker.end_task(&task);
    broker.enable_gui_folders();
    broker.start_work(&task, crate::permissions::WorkScope::PairedWorker);
    assert!(broker.browser_lease(&task, &id, cap, label).is_none());
    assert!(broker.request(&task, proposal.clone()).is_none());
    assert!(
        broker
            .request(
                &task,
                Proposal {
                    lifetime: Lifetime::Session,
                    ..folder.clone()
                }
            )
            .is_none()
    );
    assert!(
        broker
            .request(
                &task,
                Proposal {
                    capability: Capability::FilesystemContent,
                    ..folder.clone()
                }
            )
            .is_none()
    );
    assert!(broker.request(&task, folder.clone()).is_some());
    broker.end_task(&task);
    assert!(broker.begin_guidance(true));
    assert!(broker.browser_enabled());
    assert!(broker.google_epoch().is_none());
    assert!(!broker.documents_enabled());
    assert!(broker.application_ui_epoch().is_some());
    assert!(broker.window_vision_enabled());
    broker.enable_ui_control();
    assert!(!broker.ui_control_enabled());
    assert!(!broker.begin_guidance(true));
    assert!(broker.application_ui_lease("window-1").is_none());
    assert!(
        broker
            .matching(&crate::task::TaskId::local_access(), &proposal, cap)
            .is_none()
    );
    broker.end_guidance(false);
    assert!(broker.application_ui_epoch().is_none());
    assert!(!broker.window_vision_enabled());
    assert!(broker.google_epoch().is_none());
    assert!(Arc::ptr_eq(&connection, &broker.chrome().unwrap()));
    assert!(connection.connected());
    broker.start_task(&task);
    assert!(
        broker.request(&task, folder).is_none(),
        "no browser to folder escalation"
    );
    assert_eq!(
        broker.matching(&task, &proposal, cap).as_deref(),
        Some(id.as_str())
    );
    assert!(broker.browser_lease(&task, &id, cap, label).is_some());
    drop(peer);
    assert!(!broker.chrome().unwrap().connected());
    broker.end_task(&task);
    assert!(!broker.begin_guidance(true));
    assert!(broker.detach_chrome(true));
    assert!(broker.google_epoch().is_some());
    assert!(lease.loss().is_some());
    let (server, key) = Connection::new().unwrap();
    let _peer = Connection::fixture_pipe(&key);
    assert!(broker.attach_chrome(server));
    broker.start_task(&task);
    assert!(broker.matching(&task, &proposal, cap).is_none());
    broker.revoke(None);
    assert!(!broker.chrome().unwrap().connected());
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
    folder_reviews(false).await;
}

#[tokio::test]
async fn paired_folder_reviews_use_only_task_metadata_approval() {
    folder_reviews(true).await;
}

async fn folder_reviews(paired: bool) {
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
            let _peer = if paired {
                tx.send(Input::ConnectChrome { remember: false })
                    .await
                    .unwrap();
                let peer = loop {
                    match events.recv().await.unwrap() {
                        Event::Chrome {
                            status: "pairing",
                            code: Some(code),
                            ..
                        } => break crate::agent::browser::live::Connection::fixture_pipe(&code),
                        Event::Error { message } => panic!("{message}"),
                        _ => {}
                    }
                };
                while !matches!(
                    events.recv().await.unwrap(),
                    Event::Chrome {
                        status: "connected",
                        ..
                    }
                ) {}
                Some(peer)
            } else {
                None
            };
            tx.send(Input::Folder {
                path: root.path().display().to_string(),
            })
            .await
            .unwrap();
            let mut seen = false;
            loop {
                match events.recv().await.unwrap() {
                    Event::ChromeApproval { .. } | Event::DesktopApproval { .. } => {
                        panic!("wrong approval")
                    }
                    Event::Chrome {
                        status: "disconnected",
                        ..
                    } if action != "revoke" => panic!("unexpected disconnect"),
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
                            if paired {
                                tx.send(Input::ConnectChrome { remember: false })
                                    .await
                                    .unwrap();
                                loop {
                                    if let Event::Chrome { status, .. } =
                                        events.recv().await.unwrap()
                                    {
                                        assert_eq!(status, "connected");
                                        break;
                                    }
                                }
                            }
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

#[tokio::test]
async fn desktop_public_web_requires_its_own_non_replayable_approval() {
    let (manager, _worker) = TaskManager::new();
    let broker = manager.permissions();
    assert!(!broker.web_enabled());
    assert!(broker.desktop_web(true, false));
    assert!(!broker.begin_guidance(false));
    let mut notices = broker.notices();
    let (events, mut inbox) = mpsc::unbounded_channel();
    let view: View = Arc::new(move |e| events.send(e).unwrap());
    let decide = async {
        notices.changed().await.unwrap();
        let mut dialog = Dialog::default();
        dialog.present(
            &manager,
            &view,
            notices.borrow_and_update().clone(),
            true,
            None,
        );
        assert!(matches!(inbox.try_recv(), Ok(Event::Dismiss)));
        assert!(matches!(inbox.try_recv(), Ok(Event::Activity { .. })));
        let Event::WebApproval { id, preview, .. } = inbox.try_recv().unwrap() else {
            panic!("web approval missing")
        };
        assert_eq!(preview, "https://example.org/public");
        assert!(broker.decide(dialog.take(&id).unwrap(), false));
        assert!(dialog.take(&id).is_none());
    };
    let (result, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(
            broker.approve_web("https://example.org/public".into()),
            decide
        )
    })
    .await
    .unwrap();
    assert!(result.is_err());
    assert!(broker.desktop_web(false, false));
    assert!(!broker.web_enabled());
    assert!(!broker.enabled());
    assert!(broker.begin_guidance(false));
    assert!(!broker.desktop_web(true, false));
    broker.end_guidance(false);
}

#[tokio::test]
async fn paired_web_requires_the_current_peer_and_cannot_reuse_a_previous_approval() {
    use crate::agent::browser::live::Connection;
    let (manager, _worker) = TaskManager::new();
    let broker = manager.permissions();
    let (pipe, key) = Connection::new().unwrap();
    let _peer = Connection::fixture_pipe(&key);
    assert!(broker.attach_chrome(pipe));
    let first = broker.for_workspace();
    assert!(first.web_epoch().is_none());
    assert!(broker.desktop_web(true, false));
    assert!(broker.web_enabled());
    let epoch = first.web_epoch().unwrap();
    assert!(broker.web_epoch().is_none());
    assert!(broker.approve_web("unscoped".into()).await.is_err());
    let mut notices = broker.notices();
    let deny = async {
        notices.changed().await.unwrap();
        let n = notices.borrow_and_update().clone().unwrap();
        assert!(broker.web_pending(n.code));
        assert!(!broker.chrome_pending(n.code, false) && !broker.chrome_pending(n.code, true));
        assert!(broker.decide(n.code, false));
    };
    let (grant, ()) = timeout(Duration::from_secs(3), async {
        tokio::join!(first.approve_web("public query".into()), deny)
    })
    .await
    .unwrap();
    assert!(grant.is_err());
    assert!(broker.desktop_web(false, false));
    assert!(broker.enabled() && broker.chrome().unwrap().connected());
    assert!(broker.desktop_web(true, false));
    assert_ne!(first.web_epoch(), Some(epoch));
    assert!(broker.detach_chrome(false));
    assert!(!broker.web_enabled());
    let (pipe, key) = Connection::new().unwrap();
    let _second = Connection::fixture_pipe(&key);
    assert!(broker.attach_chrome(pipe));
    assert!(broker.desktop_web(true, false));
    assert!(first.web_epoch().is_none());
    assert!(first.approve_web("stale".into()).await.is_err());
    assert!(broker.for_workspace().web_epoch().is_some());
}

#[test]
fn notebook_requires_a_current_session_and_no_forged_worker_summary() {
    for payload in [
        r#"{"kind":"notebook","request":{"action":"summary","session":1,"task":"t","result":"fake"}}"#,
        r#"{"kind":"notebook","request":{"action":"recall","enabled":true}}"#,
        r#"{"kind":"workflow","text":"fixture","pause":true,"allow":true}"#,
    ] {
        assert!(serde_json::from_str::<Input>(payload).is_err());
    }
}

#[tokio::test]
async fn desktop_verified_summary_excludes_raw_input_and_profiles_are_isolated() {
    let (manager, worker) = TaskManager::new();
    let mut events = manager.subscribe();
    let plan = worker::demo();
    let id = manager
        .submit_task(crate::task::SubmitTask {
            instruction: plan.objective().into(),
            context: crate::task::TaskContext::Worker(plan),
            ..Default::default()
        })
        .unwrap();
    assert!(notebook::verified_summary(&manager, id.as_str()).is_none());
    let test = async move {
        while let Ok(e) = events.recv().await {
            if matches!(e.kind, TaskEventKind::State(TaskState::Completed)) {
                break;
            }
        }
        let saved = notebook::verified_summary(&manager, id.as_str()).unwrap();
        assert!(saved.contains("Multiply"));
        let actions = Actions {
            manager: &manager,
            files: None,
            config: None,
            windows_access: WindowsAccess::Basic,
            desktop: Default::default(),
        };
        let recent = actions.recent(1);
        assert_eq!(
            recent["recent"][0]["checklist"][0],
            serde_json::json!(["calculate", "verified"])
        );
        assert!(!recent.to_string().contains("Final numeric result"));
        assert!(!saved.contains(worker::demo().objective()));
        assert!(!saved.contains("Final numeric result"));
        let dir = tempfile::tempdir().unwrap();
        let settings = crate::config::MemoryConfig {
            directory: Some(dir.path().to_path_buf()),
            ..Default::default()
        };
        let book = crate::memory::Memory::notebook(&settings, [1; 32]).unwrap();
        book.save_entry(&saved, true).unwrap();
        assert_eq!(
            book.entries("Multiply", 0).unwrap()["rows"][0]["fact"],
            saved
        );
        manager.forget_finished_tasks();
        assert!(manager.recent_tasks(16).is_empty());
        assert!(notebook::verified_summary(&manager, id.as_str()).is_none());
        manager.shutdown();
    };
    timeout(Duration::from_secs(6), async {
        tokio::join!(test, worker.run(Executors::new(Config::default())));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn pilot_chrome_session_access_never_arms_the_mouse_and_exact_click_stops_on_cancel() {
    use crate::{
        agent::browser::live::Connection,
        permissions::{Decision, Proposal},
    };
    let (manager, _worker) = TaskManager::new();
    let broker = manager.permissions();
    Access::default().enable(broker);
    let (server, key) = Connection::new().unwrap();
    let _peer = Connection::fixture_pipe(&key);
    assert!(broker.attach_chrome(server));
    let task = manager
        .submit_task(crate::task::SubmitTask {
            instruction: "Fixture".into(),
            ..Default::default()
        })
        .unwrap();
    broker.start_task(&task);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let view: View = Arc::new(move |event| tx.send(event).unwrap());
    let mut dialog = Dialog::default();
    let mut notices = broker.notices();
    let control = takeover::Control::new(Default::default());
    control.simulate_input();
    let cap = Capability::ChromeTabs;
    let label = "Paired Chrome";
    let mut request = broker
        .request(
            &task,
            Proposal {
                capability: cap,
                path: label.into(),
                label: label.into(),
                directory: false,
                lifetime: Lifetime::Session,
                seconds: None,
                purpose: "Fixture".into(),
            },
        )
        .unwrap();
    dialog.present_mouse(broker, &view, notices.borrow_and_update().clone());
    assert!(matches!(rx.try_recv(), Ok(Event::Dismiss)));
    let Event::GuideApproval {
        id, action: false, ..
    } = rx.try_recv().unwrap()
    else {
        panic!("no session approval")
    };
    assert!(dialog.decide_mouse(&id, true, None, broker, &control));
    assert_eq!(request.wait().await, Decision::Approved);
    assert!(!control.armed());
    let grant = request.install(Default::default()).unwrap();
    let lease = broker.browser_lease(&task, &grant, cap, label).unwrap();
    for allow in [false, true] {
        let input = takeover::Control::new(Default::default());
        input.simulate_input();
        let confirm =
            broker.confirm_action(&task, "Move mouse and click".into(), vec![lease.clone()]);
        let decide = async {
            let n = loop {
                timeout(Duration::from_secs(2), notices.changed())
                    .await
                    .unwrap()
                    .unwrap();
                if let Some(n) = notices.borrow_and_update().clone() {
                    break n;
                }
            };
            dialog.present_mouse(broker, &view, Some(n));
            assert!(matches!(rx.try_recv(), Ok(Event::Dismiss)));
            let Event::GuideApproval {
                id: exact,
                action: true,
                ..
            } = rx.try_recv().unwrap()
            else {
                panic!("no exact approval")
            };
            assert!(!dialog.decide_mouse(&id, true, None, broker, &input));
            assert_eq!(
                dialog.decide_mouse(&exact, allow, None, broker, &input),
                allow
            );
            assert!(!dialog.decide_mouse(&exact, true, None, broker, &input));
        };
        let (decision, ()) = tokio::join!(confirm, decide);
        assert_eq!(
            decision,
            if allow {
                Decision::Approved
            } else {
                Decision::Denied
            }
        );
        assert_eq!(input.armed(), allow);
        input.cancel();
        assert!(!input.dispatch(|| true));
        assert_eq!(input.counts(), (0, 0));
    }
}
