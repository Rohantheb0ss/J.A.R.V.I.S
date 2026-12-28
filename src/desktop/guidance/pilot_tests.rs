use super::*;

#[test]
fn pilot_guide_never_requests_actions_or_pixels_and_a_revision_rejects_stale_commands() {
    let guide = PilotTurn::default().begin(1, false);
    let ask = Command::Ask {
        text: "Where do I start?".into(),
        image: false,
    };
    let act = Command::Propose {
        text: "Press that button".into(),
    };
    assert!(guide.authorize(&ask).is_ok());
    assert!(guide.authorize(&act).is_err());
    assert!(
        guide
            .authorize(&Command::Crop {
                area: [0, 0, 64, 64]
            })
            .is_err()
    );
    assert!(
        guide
            .authorize(&Command::Ask {
                text: "show".into(),
                image: true
            })
            .is_err()
    );
    let next = guide.clone().begin(2, true);
    assert!(guide.authorize(&ask).is_err());
    assert!(next.authorize(&act).is_ok());
    assert!(next.authorize(&ask).is_err());
    guide.cancel();
    assert!(next.authorize(&act).is_ok());
    next.cancel();
    assert!(next.authorize(&act).is_err());
}

#[test]
fn pilot_revisions_keep_verified_progress_without_replaying_controls() {
    let turn = PilotTurn::default().begin(1, true);
    let mut continuation = Continuation::default();
    turn.request("Calculate 172 times 48", &mut continuation)
        .unwrap();
    turn.receipt(
        "invoke",
        &[],
        (7, 7),
        true,
        Some("Verified display change. Observed display (untrusted) 8,256"),
    );
    assert!(turn.request("", &mut continuation).is_err());
    let next = turn.begin(2, true);
    let revision = next
        .request("Actually, use 49 instead", &mut continuation)
        .unwrap();
    assert_eq!(revision, "Actually, use 49 instead");
    assert_eq!(next.snapshot()["objective"], "Calculate 172 times 48");
    assert_eq!(next.snapshot()["latest"], revision);
    assert_eq!(next.snapshot()["budget"], MAX_TURNS - 2);
    let context = next.context();
    assert_eq!(context["verified_operations"], json!(["invoke"]));
    assert!(!context.to_string().contains("8,256"));
    assert!(
        next.snapshot()["verified"][0]
            .as_str()
            .unwrap()
            .contains("8,256")
    );
}

#[test]
fn pilot_requires_a_verified_prefix_and_stops_after_an_uncertain_effect() {
    let turn = PilotTurn::default().begin(1, true);
    let mut continuation = Continuation::default();
    turn.request("Open the menu and choose an option", &mut continuation)
        .unwrap();
    turn.receipt(
        "expand",
        &["select"],
        (1, 1),
        true,
        Some("Partial workflow. Verified expand."),
    );
    turn.cancel();
    let resumed = turn.begin(2, true);
    resumed.request("", &mut continuation).unwrap();
    assert!(continuation.accepts("select", &[]));
    assert!(!continuation.accepts("expand", &["select"]));
    resumed.cancel();
    // A dispatch that retired after cancellation still belongs to this attempt.
    resumed.receipt("select", &[], (1, 0), false, None);
    assert_eq!(resumed.snapshot()["uncertain"], true);
    let blocked = resumed.begin(3, true);
    assert!(blocked.request("", &mut continuation).is_err());
    assert!(blocked.request("Go again", &mut continuation).is_err());
    let guide = blocked.begin(4, false);
    assert!(
        guide
            .request("Check what happened", &mut continuation)
            .is_ok()
    );
    assert_eq!(guide.snapshot()["verified"].as_array().unwrap().len(), 1);
}

#[test]
fn pilot_verified_prefix_cannot_replay_an_interrupted_batch() {
    let turn = PilotTurn::default().begin(1, true);
    let mut continuation = Continuation::default();
    turn.request("Calculate 172 times 48", &mut continuation)
        .unwrap();
    turn.receipt("invoke", &[], (2, 2), false, None);
    assert_eq!(turn.snapshot()["finished"], false);
    assert_eq!(turn.snapshot()["uncertain"], false);
    assert_eq!(turn.snapshot()["incomplete"], 2);
    assert!(turn.request("", &mut continuation).is_err());
    assert!(
        turn.request(
            "Use 49 instead and start at the current state",
            &mut continuation
        )
        .is_ok()
    );
    turn.receipt("invoke", &[], (3, 2), false, None);
    assert_eq!(turn.snapshot()["unverified"], 1);
    assert_eq!(turn.snapshot()["incomplete"], 2);
    assert_eq!(turn.snapshot()["verified"].as_array().unwrap().len(), 2);
}

#[test]
fn pilot_model_budget_is_shared_across_mode_switches() {
    let mut turn = PilotTurn::default();
    for i in 1..=MAX_TURNS {
        turn = turn.begin(i as u64, i % 2 == 0);
        turn.request("Another question", &mut Continuation::default())
            .unwrap();
    }
    assert_eq!(turn.snapshot()["budget"], 0);
    assert!(
        turn.request("Extra turn", &mut Continuation::default())
            .is_err()
    );
}

#[test]
fn pilot_serve_routes_owned_inspection_and_exact_approval_and_discards_late_model_results() {
    let _desktop = crate::agent::visual::TEST_DESKTOP.lock().unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(40), owned_workflow())
                .await
                .unwrap();
        });
}

async fn approval(events: &mut mpsc::UnboundedReceiver<Event>, expected_action: bool) -> String {
    loop {
        match events.recv().await.unwrap() {
            Event::GuideApproval {
                id,
                preview,
                action,
            } => {
                assert_eq!(action, expected_action);
                assert!(
                    preview.contains(if action { "1. invoke" } else { "window-1" }),
                    "{preview}"
                );
                return id;
            }
            Event::Error { message } => panic!("Unexpected error: {message}"),
            Event::GuideEnded => panic!("Guide retired before approval"),
            _ => {}
        }
    }
}

async fn owned_workflow() {
    use crate::{
        agent::application_ui::guidance::pilot_fixture,
        chatgpt::{Completion, FunctionCall},
    };
    use std::{cell::RefCell, rc::Rc};
    let (anchor, _owned) = pilot_fixture();
    let (tx, rx) = mpsc::channel(8);
    let (shutdown, quit) = watch::channel(false);
    let (sink, mut events) = mpsc::unbounded_channel();
    let view: View = Arc::new(move |event| {
        let _ = sink.send(event);
    });
    let access = Access {
        details: true,
        inspection: true,
        control: true,
        vision: true,
        ..Default::default()
    };
    let mut config = Config::default();
    config.chatgpt.model = Some("fixture-model".into());
    config.chatgpt.reasoning_effort = Some("high".into());
    let sizes = Rc::new(RefCell::new(Vec::new()));
    let requests = sizes.clone();
    let active = Rc::new(RefCell::new(PilotTurn::default()));
    let stop_during_model = active.clone();
    let model = move |bytes: &[u8]| {
        let mut requests = requests.borrow_mut();
        let len = bytes.len();
        let request: Value = serde_json::from_slice(bytes).unwrap();
        assert!(!request.to_string().contains("Declined private draft"));
        assert_eq!(request["model"], "fixture-model");
        assert_eq!(request["reasoning"]["effort"], "high");
        assert_eq!(request["store"], false);
        let input = &request["input"][0]["content"];
        assert_eq!(input.as_array().unwrap().len(), 1);
        assert_eq!(input[0]["type"], "input_text");
        let data: Value = serde_json::from_str(input[0]["text"].as_str().unwrap()).unwrap();

        let tools = request["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        let mut response = Completion {
            answer: String::new(),
            input_tokens: None,
            output_tokens: None,
            cached_input_tokens: None,
            items: vec![],
            calls: vec![],
        };
        if tools[0]["name"] == "pilot_intent" {
            assert_eq!(
                data,
                json!({"request":"Show me the practice button","previous_request":null})
            );
            assert_eq!(tools[0]["strict"], true);
            assert!(!request.to_string().contains("private fixture label"));
            response.calls.push(FunctionCall {
                id: "route1".into(),
                name: "pilot_intent".into(),
                namespace: None,
                arguments: json!({"route":"guide"}).to_string(),
            });
            return response;
        }
        requests.push(len);
        assert_eq!(data["pilot"]["user_requests"][0], "How can I practice?");
        if requests.len() == 1 {
            assert_eq!(tools[0]["name"], "indicate");
            response.answer = "Use the practice button.".into();
            return response;
        }
        assert_eq!(tools[0]["tools"].as_array().unwrap().len(), 1);
        assert_eq!(tools[0]["tools"][0]["name"], "interact_window");
        let controls = data["controls"].as_array().unwrap();
        let id = |key: &str| controls.iter().find(|row| row[3] == key).unwrap()[0].clone();
        let late = requests.len() == 4;
        if late {
            assert_eq!(data["pilot"]["verified_operations"], json!(["invoke"]));
            stop_during_model.borrow().cancel();
        }
        response.calls.push(FunctionCall{
            id:format!("fixture-{}",requests.len()),name:"interact_window".into(),namespace:Some(tools[0]["name"].as_str().unwrap().into()),
            arguments:json!({"window_id":data["window_id"],"action":"invoke","element_ids":[id("100")],
                "value":null, "verify_element_id":id("104"),"expected_name":if late {"Practice button activations: 2"}else{"Practice button activations: 1"},
                "remaining_actions":[]}).to_string(),
        });
        response
    };
    let server = VIEW.scope(view.clone(), serve(config, access, rx, quit, view));
    let client = async {
        let mut turn = PilotTurn::default().begin(99, false);
        turn.routing = true;
        turn.bind(1, "private fixture label".into(), false);
        let (queue, input) = mpsc::channel(1);
        let (reply, answer) = oneshot::channel();
        queue
            .try_send(Request(
                Command::Ask {
                    text: "Show me the practice button".into(),
                    image: false,
                },
                reply,
            ))
            .unwrap();
        let (_cancel, stop) = watch::channel(false);
        let (retire, mut retired) = watch::channel(());
        let routing = Start {
            pilot: Some(turn.clone()),
            anchor: anchor.clone(),
            mode: Mode::Controls,
            hwnd: anchor.current().unwrap(),
            ink: 0,
            input,
            stop,
        };
        tx.send(Input::Guide((routing, Some(retire))))
            .await
            .unwrap();
        assert_eq!(answer.await.unwrap().unwrap().route, Some(Route::Guide));
        assert!(retired.changed().await.is_err());
        assert_eq!(turn.snapshot()["objective"], "");
        assert_eq!(turn.snapshot()["budget"], MAX_TURNS);
        for (revision, act) in [false, false, true].into_iter().enumerate() {
            turn = turn.begin(revision as u64 + 1, act);
            *active.borrow_mut() = turn.clone();
            let (send, input) = mpsc::channel(1);
            let (cancel, stop) = watch::channel(false);
            let (retire, mut done) = watch::channel(());
            let request = |cmd| {
                let (reply, receive) = oneshot::channel();
                send.try_send(Request(cmd, reply)).unwrap();
                receive
            };
            let answer = request(if act {
                Command::Propose {
                    text: "Press it once".into(),
                }
            } else {
                Command::Ask {
                    text: if revision == 0 {
                        "Declined private draft"
                    } else {
                        "How can I practice?"
                    }
                    .into(),
                    image: false,
                }
            });
            let start = Start {
                pilot: Some(turn.clone()),
                anchor: anchor.clone(),
                mode: Mode::Controls,
                hwnd: anchor.current().unwrap(),
                ink: 0,
                input,
                stop,
            };
            tx.send(Input::Guide((start, Some(retire)))).await.unwrap();
            let inspect = approval(&mut events, false).await;
            tx.send(Input::GuideDecision {
                input: None,
                id: inspect.clone(),
                allow: revision != 0,
            })
            .await
            .unwrap();
            if revision == 0 {
                assert!(answer.await.unwrap().is_err());
                assert!(sizes.borrow().is_empty());
                assert!(!turn.context().to_string().contains("Declined"));
            } else if !act {
                let guide = answer.await.unwrap().unwrap();
                assert!(!guide.finished && !guide.control);
                assert_eq!(guide.message, "Use the practice button.");
            } else {
                let denied = approval(&mut events, true).await;
                // A stale read decision cannot substitute for exact confirmation.
                tx.send(Input::GuideDecision {
                    input: None,
                    id: inspect,
                    allow: true,
                })
                .await
                .unwrap();
                tx.send(Input::GuideDecision {
                    input: None,
                    id: denied.clone(),
                    allow: false,
                })
                .await
                .unwrap();
                let blocked = answer.await.unwrap().err().unwrap();
                assert!(blocked.contains("denied"), "{blocked}");
                let next = request(Command::Propose {
                    text: "Press the button once".into(),
                });
                let current = approval(&mut events, true).await;
                assert_ne!(current, denied);
                tx.send(Input::GuideDecision {
                    input: None,
                    id: current.clone(),
                    allow: true,
                })
                .await
                .unwrap();
                tx.send(Input::GuideDecision {
                    input: None,
                    id: current,
                    allow: true,
                })
                .await
                .unwrap();
                let result = next.await.unwrap().unwrap();
                assert!(
                    result.finished && result.message.contains("activations: 1"),
                    "{}",
                    result.message
                );
                assert_eq!(turn.snapshot()["verified"].as_array().unwrap().len(), 1);
                let late = request(Command::Propose {
                    text: "Press it once more".into(),
                });
                assert!(late.await.unwrap().is_err());
                assert_eq!(turn.snapshot()["verified"].as_array().unwrap().len(), 1);
            }
            cancel.send(true).unwrap();
            assert!(done.changed().await.is_err());
            while let Ok(event) = events.try_recv() {
                assert!(!matches!(
                    event,
                    Event::GuideApproval { .. } | Event::Task { .. }
                ));
            }
        }
        assert_eq!(sizes.borrow().len(), 4);
        eprintln!(
            "Pilot owned fixture model request bytes: {:?}",
            sizes.borrow()
        );
        shutdown.send(true).unwrap();
    };
    tokio::join!(
        conversation::GUIDE_FIXTURE.scope(Box::new(model), server),
        client
    );
}

#[test]
fn pilot_three_modes_share_budget_without_sharing_approval_or_picture() {
    let mut calc = PilotTurn::default().begin(1, true);
    calc.bind(11, "Calculator".into(), false);
    let mut steps = Continuation::default();
    calc.request("Calculate then enter it", &mut steps).unwrap();
    calc.calculation(Some("8,256".into()));
    calc.receipt("invoke", &["set_value"], (7, 7), true, None);
    assert!(calc.transfer().is_none());
    calc.cancel();
    assert!(
        calc.authorize(&Command::Propose { text: "old".into() })
            .is_err()
    );
    let mut editor = calc.begin(2, true);
    editor.bind(12, "Notepad".into(), false);
    assert!(editor.request("", &mut steps).is_err());
    assert!(
        editor.snapshot()["verified"][0]
            .as_str()
            .unwrap()
            .contains("Calculator")
    );
    editor.request("Enter the answer", &mut steps).unwrap();
    assert_eq!(editor.transfer().as_deref(), Some("8,256"));
    assert_eq!(editor.context()["pending"], json!(["set_value"]));
    assert!(editor.request("", &mut steps).is_err());
    assert!(steps.pending.is_empty());
    assert_eq!(
        editor.context()["verified_calculation"]["from"],
        "Calculator"
    );
    editor.receipt("set_value", &[], (1, 1), true, None);
    assert!(editor.transfer().is_none());
    let mut visual = editor.begin(3, false);
    visual.bind(12, "Notepad".into(), true);
    assert!(visual.authorize(&Command::PilotCapture).is_ok());
    assert!(
        visual
            .authorize(&Command::Propose { text: "no".into() })
            .is_err()
    );
    assert!(visual.authorize(&Command::Inspect { area: None }).is_err());
    assert!(visual.transfer().is_none());
    visual.visual_request("private image question").unwrap();
    assert!(!visual.context().to_string().contains("private image"));
    assert_eq!(visual.snapshot()["budget"], MAX_TURNS - 3);
    assert_eq!(
        visual.context()["verified_targets"],
        json!(["Calculator", "Notepad"])
    );
    assert_eq!(visual.snapshot()["verified"].as_array().unwrap().len(), 2);
    visual.cancel();
    assert!(visual.visual_request("later").is_err());
}

#[test]
fn pilot_chrome_never_carries_desktop_context_or_replays_an_old_objective() {
    let mut turn = PilotTurn::default().begin(1, true);
    turn.request("previous private info", &mut Continuation::default())
        .unwrap();
    assert!(turn.browser_request("new tab".into()).is_err());
    turn.chrome = true;
    assert!(turn.attach(&Permissions::default()).is_err());
    assert!(turn.browser_request(String::new()).is_err());
    let job = turn.browser_request("Open a blank tab".into()).unwrap();
    assert!(!job.instruction.contains("private info"));
    assert!(job.instruction.contains("new_tab"));
    assert!(matches!(job.context, crate::task::TaskContext::None));
    assert!(!job.desktop.enabled());
    assert!(job.windows_access == crate::agent::WindowsAccess::Basic);
    turn.mouse = true;
    assert!(turn.browser_request("click".into()).is_err());
    let input = Arc::new(crate::desktop::takeover::Control::new(Default::default()));
    turn.chrome_pointer = Some(input.clone());
    let job = turn
        .browser_request("Use my mouse to open a tab".into())
        .unwrap();
    assert!(
        matches!(job.context,crate::task::TaskContext::PilotPointer(ref p) if p.ptr_eq(&Arc::downgrade(&input)))
    );
    assert!(!job.desktop.enabled() && !job.instruction.contains("previous private info"));
    assert!(crate::task::TaskManager::new().0.submit_task(job).is_err());
    turn.mouse = false;
    assert!(turn.browser_request("click".into()).is_err());
    turn.cancel();
    assert!(turn.stopped());
    assert!(turn.browser_request("go".into()).is_err());
}

#[tokio::test]
async fn pilot_chrome_emergency_cancels_its_queue_entry_without_revoking_the_pairing() {
    use crate::{agent::browser::live::Connection, task::TaskState};
    let (manager, _worker) = TaskManager::new();
    let mut turn = PilotTurn::default().begin(1, true);
    turn.chrome = true;
    let (stop, mut paused) = watch::channel(false);
    let (_cancel, mut signal) = watch::channel(0);
    let (pipe, key) = Connection::new().unwrap();
    let _peer = Connection::fixture_pipe(&key);
    assert!(manager.permissions().attach_chrome(pipe));
    let mut events = manager.subscribe();
    let id = manager
        .submit_task(turn.browser_request("Open a new tab".into()).unwrap())
        .unwrap();
    let request = wait_for_browser(&manager, &id, &mut events, &mut paused, &mut signal);
    let interrupt = async {
        assert_eq!(
            manager.get_task_status(None).unwrap().state,
            TaskState::Queued
        );
        turn.cancel();
        stop.send_replace(true);
    };
    let (result, ()) = tokio::join!(biased;request,interrupt);
    assert!(result.is_err());
    assert_eq!(
        manager.get_task_status(None).unwrap().state,
        TaskState::Cancelled
    );
    assert!(manager.permissions().chrome().unwrap().active());
}

#[tokio::test]
async fn pilot_chrome_only_reports_new_tab_from_an_exact_verified_receipt() {
    use crate::task::{
        Progress, SubmitTask, TaskEvent, TaskEventKind, TaskId, TaskProvider, TaskState,
    };
    let (manager, _worker) = TaskManager::new();
    let id = manager
        .submit_task(SubmitTask {
            instruction: "Open a tab".into(),
            ..Default::default()
        })
        .unwrap();
    let (_stop, mut paused) = watch::channel(false);
    let (_cancel, mut signal) = watch::channel(0);
    for state in ["dispatch", "verified", "update_required"] {
        let (tx, mut rx) = tokio::sync::broadcast::channel(4);
        let send = |id, kind| {
            tx.send(TaskEvent {
                id,
                provider: TaskProvider::ChatGpt,
                kind,
            })
            .unwrap()
        };
        let receipt = |state| {
            TaskEventKind::Progress(Progress::Chrome {
                operation: "new_tab",
                state,
                tab: None,
                bytes: None,
            })
        };
        send(TaskId::local_access(), receipt("verified"));
        send(id.clone(), receipt(state));
        send(id.clone(), TaskEventKind::State(TaskState::Completed));
        let result = wait_for_browser(&manager, &id, &mut rx, &mut paused, &mut signal).await;
        if state == "update_required" {
            assert!(result.unwrap_err().contains("1.2.0"));
        } else {
            assert_eq!(
                result.unwrap().contains("opened and activated"),
                state == "verified"
            );
        }
    }
}

#[test]
fn pilot_intent_is_one_strict_non_executable_choice() {
    let choice = |args: &str| crate::chatgpt::FunctionCall {
        id: "c".into(),
        name: "pilot_intent".into(),
        namespace: None,
        arguments: args.into(),
    };
    for (name, route) in [
        ("act", Route::Act),
        ("mouse", Route::Mouse),
        ("guide", Route::Guide),
        ("locate", Route::Locate),
        ("explain", Route::Explain),
    ] {
        assert_eq!(
            read_route(&[choice(&json!({"route":name}).to_string())]).unwrap(),
            route
        );
    }
    for args in [
        r#"{"route":"act","allow":true}"#,
        r#"{"route":"clarify"}"#,
        r#"{"route":"shell"}"#,
        r#"{"route":"guide","route":"act"}"#,
        "invalid",
    ] {
        assert!(read_route(&[choice(args)]).is_err());
    }
    let guide = r#"{"route":"guide"}"#;
    assert!(read_route(&[]).is_err());
    assert!(read_route(&[choice(guide), choice(guide)]).is_err());
    let mut wrong = choice(guide);
    wrong.name = "interact_window".into();
    assert!(read_route(&[wrong]).is_err());
}

#[test]
fn pilot_intent_only_uses_admitted_same_target_text_and_honors_stop() {
    let mut turn = PilotTurn::default().begin(1, false);
    turn.bind(1, "private".into(), false);
    turn.request("Show practice", &mut Continuation::default())
        .unwrap();
    let mut next = turn.begin(2, false);
    next.routing = true;
    assert_eq!(
        next.routing_input("How?").unwrap(),
        json!({"request":"How?","previous_request":"Show practice"})
    );
    assert!(next.routing_input("").is_err());
    next.bind(2, "another".into(), false);
    assert_eq!(
        next.routing_input("Help").unwrap()["previous_request"],
        Value::Null
    );
    next.cancel();
    assert!(next.routing_input("late").is_err());
}
