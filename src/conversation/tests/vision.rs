use super::*;
use crate::agent::visual::TEST_DESKTOP;

#[cfg(feature = "desktop")]
#[tokio::test]
async fn gui_desktop_is_requestable_only_on_main_turns_and_cannot_mix_with_tasks() {
    let (manager, _worker) = TaskManager::new();
    let broker = manager.permissions();
    let actions = actions(&manager);
    let mut session = Session::new(&Config::default());
    session.allow_gui_ui();
    assert!(!session.ui_enabled(broker));
    assert!(broker.begin_gui_ui(true, false, Default::default()));
    assert!(session.ui_enabled(broker));

    let inspect = || {
        let mut call = call(
            "inspect",
            "inspect_window",
            json!({"window_id":"window-999"}),
        );
        call.namespace = Some(crate::chatgpt::NAMESPACE.into());
        call
    };
    let mut model = fixture([
        completion(
            "",
            vec![
                inspect(),
                call(
                    "task",
                    "submit_task",
                    json!({"instruction":"Unrelated task"}),
                ),
            ],
        ),
        completion("private result", vec![]),
    ]);
    let mut history = History::new(4);
    let request = |message| Request {
        model: "gpt-6.2-sol",
        effort: Some("medium"),
        message,
        direct_input: true,
        limits: AgentLimits::default(),
        skills: None,
        web: None,
        documents: None,
        application_ui: session.application_ui.as_ref(),
        google: None,
    };
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    crate::desktop::with_diagram_fixture(tx, async {
        let answer = respond(
            &mut model,
            &actions,
            request("Inspect the fixture"),
            &mut history,
            actions.begin_turn(),
            |_| {},
        )
        .await
        .unwrap();
        assert_eq!(answer.text, "private result");
    })
    .await;
    let tools = &model.requests[0]["tools"];
    let names = |namespace: &Value, name: &str| {
        namespace["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == name)
    };
    for tool in [
        "submit_task",
        "list_tasks",
        "propose_read_only_workflow",
        "draw_explanation",
    ] {
        assert!(names(&tools[0], tool), "{tool}");
    }
    // The optimized desktop defers record-specific commands until a task exists.
    assert!(!names(&tools[0], "replace_task"));
    assert!(names(&tools[1], "inspect_window"));
    assert!(!names(&tools[1], "interact_window"));
    assert!(!names(&tools[1], "inspect_window_image"));
    assert!(
        model.requests[0]["instructions"]
            .as_str()
            .unwrap()
            .contains("interact_window")
    );
    let routed = &model.requests[1];
    assert_eq!(routed["tools"].as_array().unwrap().len(), 1);
    assert!(names(&routed["tools"][0], "inspect_window"));
    assert!(routed["input"].to_string().contains("permission_denied"));
    assert!(manager.recent_tasks(1).is_empty());
    assert!(
        !json!(history.context().0)
            .to_string()
            .contains("private result")
    );

    // A task result cannot pivot to UI inspection, including a forged call
    // after the Windows namespace has been removed.
    let mut task = fixture([
        completion("", vec![call("tasks", "list_tasks", json!({}))]),
        completion("", vec![inspect()]),
        completion("No tasks.", vec![]),
    ]);
    respond(
        &mut task,
        &actions,
        request("List tasks"),
        &mut history,
        actions.begin_turn(),
        |_| {},
    )
    .await
    .unwrap();
    assert_eq!(task.requests[1]["tools"].as_array().unwrap().len(), 1);
    assert!(!names(&task.requests[1]["tools"][0], "inspect_window"));
    assert!(
        task.requests[2]["input"]
            .to_string()
            .contains("permission_denied")
    );
    assert!(json!(history.context().0).to_string().contains("No tasks."));
    manager
        .submit_task(crate::task::SubmitTask {
            instruction: "Check memory".into(),
            ..Default::default()
        })
        .unwrap();
    let mut follow = fixture([completion("One task.", vec![])]);
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    crate::desktop::with_diagram_fixture(tx, async {
        respond(
            &mut follow,
            &actions,
            request("Which task?"),
            &mut history,
            actions.begin_turn(),
            |_| {},
        )
        .await
        .unwrap();
    })
    .await;
    assert!(names(&follow.requests[0]["tools"][0], "replace_task"));
    broker.end_guidance(false);
    assert!(!session.ui_enabled(broker));
    assert!(broker.begin_guidance(false));
    assert!(!session.ui_enabled(broker));
    broker.end_guidance(false);
}

#[tokio::test]
async fn desktop_limits_and_duplicate_ids_have_distinct_stops_without_dispatch() {
    for (rounds, calls, id, reason) in [
        (2, 16, "b", "model round limit"),
        (8, 1, "b", "tool call limit"),
        (8, 16, "a", "duplicate provider call ID"),
    ] {
        let (manager, _worker) = TaskManager::new();
        manager.permissions().enable();
        manager.permissions().enable_application_ui();
        let session = application_ui::Session::new(WindowsAccess::Detailed);
        let actions = actions(&manager);
        let inspect = |id| {
            let mut c = call(id, "inspect_window", json!({"window_id":"window-999"}));
            c.namespace = Some(crate::chatgpt::NAMESPACE.into());
            completion("", vec![c])
        };
        let mut model = fixture([inspect("a"), inspect(id)]);
        let mut history = History::new(4);
        let answer = respond(
            &mut model,
            &actions,
            Request {
                model: "gpt-6.2-sol",
                effort: Some("medium"),
                message: "Inspect the fixture",
                direct_input: true,
                limits: AgentLimits {
                    model_turns: rounds,
                    tool_calls: calls,
                    ..Default::default()
                },
                skills: None,
                web: None,
                documents: None,
                application_ui: Some(&session),
                google: None,
            },
            &mut history,
            actions.begin_turn(),
            |_| {},
        )
        .await
        .unwrap();
        assert!(answer.text.contains(reason) && answer.text.contains("unconfirmed"));
        assert_eq!(
            model.requests[1].get("tools").is_none(),
            rounds == 2 || calls == 1
        );
        assert!(manager.permissions().notices().borrow().is_none());
    }
}

#[test]
fn desktop_navigation_expands_selects_and_scrolls_with_fresh_reads() {
    let _desktop = TEST_DESKTOP.lock().unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            navigation(NavigationCase::Corrected).await;
            navigation(NavigationCase::RepeatedInvalid).await;
            navigation(NavigationCase::Exhausted).await;
        });
}

#[derive(Clone, Copy, PartialEq)]
enum NavigationCase {
    Corrected,
    RepeatedInvalid,
    Exhausted,
}

async fn navigation(case: NavigationCase) {
    struct Navigation(usize, NavigationCase);
    impl Model for Navigation {
        async fn turn(&mut self, body: Vec<u8>) -> Result<Completion> {
            let body: Value = serde_json::from_slice(&body).unwrap();
            let items = body["input"].as_array().unwrap();
            assert!(items.iter().any(|i| i["role"]=="user" && i["content"]=="Expand the kit menu, select Extended, then scroll through the seventh card and report all cards."));
            let read = |id| {
                let mut c = call(
                    id,
                    "inspect_window",
                    json!({"window_id":"window-1","max_depth":6,"max_nodes":64}),
                );
                c.namespace = Some(crate::chatgpt::NAMESPACE.into());
                completion("", vec![c])
            };
            let round = self.0;
            self.0 += 1;
            let correcting = round == 4;
            if correcting {
                let guide = body["instructions"].as_str().unwrap();
                assert!(guide.contains("expected_name") && guide.contains("null"));
                assert!(!body.to_string().contains("invalid-label-marker"));
            }
            if round == 0 {
                return read("first");
            }
            let result: Value = serde_json::from_str(
                items
                    .iter()
                    .rev()
                    .find(|i| i["type"] == "function_call_output")
                    .unwrap()["output"]
                    .as_str()
                    .unwrap(),
            )
            .unwrap();
            let tree = result.get("fresh_inspection").unwrap_or(&result["output"]);
            let rows = tree["nodes"].as_array().expect("fresh inspection");
            let act = |op, key: &str| {
                let row = rows
                    .iter()
                    .find(|r| r["automation_id"] == key || r["name"] == key)
                    .unwrap_or_else(|| panic!("missing {key} in {tree}"));
                let todo = match op {
                    "expand" => vec!["select", "scroll_down"],
                    "select" => vec!["scroll_down"],
                    _ => vec![],
                };
                let mut c = call(
                    &format!("{op}-{}", self.0),
                    "interact_window",
                    json!({"window_id":"window-1","action":op,"remaining_actions":todo,"element_ids":[row["element_id"]],"value":null,"verify_element_id":null,"expected_name":null}),
                );
                c.namespace = Some(crate::chatgpt::NAMESPACE.into());
                completion("", vec![c])
            };
            match round {
                1 => act("expand", "115"),
                2 => {
                    assert!(result["verified_step"].as_str().unwrap().contains("expand"));
                    assert!(
                        body["instructions"]
                            .as_str()
                            .unwrap()
                            .contains("scroll_down")
                    );
                    if self.1 == NavigationCase::Exhausted {
                        return read("check_expansion");
                    }
                    // A premature final answer cannot silently retire an outstanding action.
                    completion("Everything is done.", Vec::new())
                }
                3 if self.1 == NavigationCase::Exhausted => {
                    assert!(body.get("tools").is_none());
                    completion("Everything is done.", Vec::new())
                }
                3 | 4 => {
                    assert!(
                        body["instructions"]
                            .as_str()
                            .unwrap()
                            .contains("outstanding")
                    );
                    let mut proposal = act("select", "Extended")?;
                    if !correcting || self.1 == NavigationCase::RepeatedInvalid {
                        let mut args: Value =
                            serde_json::from_str(&proposal.calls[0].arguments).unwrap();
                        args["expected_name"] = json!("invalid-label-marker");
                        proposal.calls[0].arguments = args.to_string();
                        return completion("", proposal.calls);
                    }
                    Ok(proposal)
                }
                5 => {
                    assert!(result["verified_step"].as_str().unwrap().contains("select"));
                    assert!(
                        result["verified_step"]
                            .as_str()
                            .unwrap()
                            .contains("Extended")
                    );
                    assert!(
                        rows.iter()
                            .any(|r| r["name"] == "Extended" && r["selected"] == true)
                    );
                    read("again")
                }
                6 => {
                    assert!(rows.iter().any(|r| r["name"] == "First card"));
                    act("scroll_down", "119")
                }
                7..=8 => {
                    assert!(
                        result["verified_step"]
                            .as_str()
                            .unwrap()
                            .contains("scroll_down")
                    );
                    let position = rows[0]["scroll"]["vertical_percent"].as_f64().unwrap();
                    assert!(position > 0.0);
                    if round == 7
                        && position < 100.0
                        && !rows.iter().any(|r| r["name"] == "Seventh card")
                    {
                        return act("scroll_down", "119");
                    }
                    assert!(rows.iter().any(|r| r["name"] == "Seventh card"), "{tree}");
                    for card in [
                        "First", "Second", "Third", "Fourth", "Fifth", "Sixth", "Seventh",
                    ] {
                        assert!(body["input"].to_string().contains(&format!("{card} card")));
                    }
                    completion("First card through Seventh card.", vec![])
                }
                _ => panic!("unexpected inference"),
            }
        }
    }
    let session = application_ui::Session::new(WindowsAccess::Detailed);
    let _window = session.owned_vision_window();
    let (manager, _worker) = TaskManager::new();
    let p = manager.permissions();
    p.enable();
    p.enable_application_ui();
    p.enable_ui_control();
    let actions = actions(&manager);
    let mut model = Navigation(0, case);
    let exhaust = case == NavigationCase::Exhausted;
    let mut history = History::new(4);
    let mut notices = p.notices();
    let mut prompts = 0;
    let work = respond(
        &mut model,
        &actions,
        Request {
            model: "gpt-6.2-sol",
            effort: Some("medium"),
            message: "Expand the kit menu, select Extended, then scroll through the seventh card and report all cards.",
            direct_input: true,
            limits: AgentLimits {
                model_turns: if exhaust { 3 } else { 6 },
                ..Default::default()
            },
            skills: None,
            web: None,
            documents: None,
            application_ui: Some(&session),
            google: None,
        },
        &mut history,
        actions.begin_turn(),
        |_| {},
    );
    tokio::pin!(work);
    let answer = loop {
        tokio::select! {
            reply=&mut work=>break reply.unwrap(),
            changed=notices.changed()=>{
                changed.unwrap();
                let Some(n)=notices.borrow().clone() else {continue};
                prompts+=1;
                assert!(p.decide(n.code,true));
            }
        }
    };
    if case == NavigationCase::RepeatedInvalid {
        assert_eq!(prompts, 2);
        assert_eq!(answer.usage.rounds, 5);
        assert!(
            answer.text.contains("expected_name") && answer.text.contains("select, scroll_down")
        );
        assert!(!answer.text.contains("invalid-label-marker"));
        return;
    }
    if exhaust {
        assert_eq!(prompts, 2);
        assert_eq!(answer.usage.rounds, 4);
        assert!(
            answer.text.contains("model round limit") && answer.text.contains("Verified expand")
        );
        assert!(answer.text.contains("select, scroll_down") && answer.text.contains("unconfirmed"));
        assert!(!answer.text.contains("Everything is done."));
        return;
    }
    assert!(
        answer.text.contains("Verified scroll_down"),
        "{}",
        answer.text
    );
    assert!(answer.text.contains("First card through Seventh card."));
    let pages = answer.text.matches("Verified scroll_down").count();
    assert!((1..=2).contains(&pages));
    assert_eq!(prompts, 3 + pages);
    assert_eq!(answer.usage.rounds, 7 + pages);
}

#[test]
fn desktop_workflow_keeps_vision_and_two_verified_actions_in_the_foreground() {
    let _desktop = TEST_DESKTOP.lock().unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(workflow());
}

async fn workflow() {
    struct Script {
        round: usize,
        checkbox: String,
        text_bytes: usize,
    }

    impl Model for Script {
        async fn turn(&mut self, body: Vec<u8>) -> Result<Completion> {
            if self.round != 3 {
                self.text_bytes += body.len();
            }
            let body: Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["model"], "gpt-6.2-sol");
            let last = |id: &str| {
                let item = body["input"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|item| item["type"] == "function_call_output" && item["call_id"] == id)
                    .unwrap();
                serde_json::from_str::<Value>(item["output"].as_str().unwrap()).unwrap()
            };
            let find = |tree: &Value, name: &str| {
                tree["nodes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|node| node["name"] == name)
                    .unwrap()["element_id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            };
            let ui = |id, name, args| {
                let mut f = call(id, name, args);
                f.namespace = Some(crate::chatgpt::NAMESPACE.into());
                completion("", vec![f])
            };
            let action = |id, verb, element: String| {
                ui(
                    id,
                    "interact_window",
                    json!({"window_id":"window-1","action":verb,"element_ids":[element],"value":null,"verify_element_id":null,"expected_name":null}),
                )
            };
            let round = self.round;
            self.round += 1;
            match round {
                0 => {
                    assert!(body["tools"].to_string().contains("inspect_window_image"));
                    assert!(!body["tools"].to_string().contains("submit_task"));
                    completion(
                        "",
                        vec![call(
                            "delegate",
                            "submit_task",
                            json!({"instruction":"Inspect and navigate this window"}),
                        )],
                    )
                }
                1 => {
                    assert_eq!(
                        last("delegate")["error"]["code"],
                        "foreground_desktop_required"
                    );
                    ui(
                        "inspect",
                        "inspect_window",
                        json!({"window_id":"window-1","max_depth":6,"max_nodes":64}),
                    )
                }
                2 => {
                    self.checkbox = find(&last("inspect")["output"], "Include sample cable");
                    ui(
                        "image",
                        "inspect_window_image",
                        json!({"window_id":"window-1"}),
                    )
                }
                3 => {
                    assert!(body.get("tools").is_none());
                    assert_eq!(body["input"][0]["content"][2]["type"], "input_image");
                    completion(
                        r#"{"visible":"Practice window","comparison":"","uncertain":""}"#,
                        vec![],
                    )
                }
                4 => {
                    assert!(
                        last("image")["untrusted_visual_interpretation"]
                            .as_str()
                            .unwrap()
                            .contains("Practice window")
                    );
                    action("toggle", "toggle", self.checkbox.clone())
                }
                5 => {
                    let step = last("toggle");
                    assert!(
                        step["verified_step"]
                            .as_str()
                            .unwrap()
                            .starts_with("Verified toggle")
                    );
                    assert!(
                        step["fresh_inspection"]["previously_seen_ids"]
                            .as_array()
                            .is_some()
                    );
                    action(
                        "select",
                        "select",
                        find(&step["fresh_inspection"], "Second card"),
                    )
                }
                6 => {
                    let step = last("select");
                    assert!(
                        step["verified_step"]
                            .as_str()
                            .unwrap()
                            .starts_with("Verified select")
                    );
                    assert!(
                        step["fresh_inspection"]["nodes"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .any(|node| node["name"] == "Second card" && node["selected"] == true)
                    );
                    completion("Completed both requested steps.", vec![])
                }
                _ => panic!("unexpected request"),
            }
        }
    }
    let session = application_ui::Session::new(WindowsAccess::Detailed);
    let _window = session.owned_vision_window();
    let (manager, _worker) = TaskManager::new();
    let p = manager.permissions();
    p.enable();
    p.enable_application_ui();
    p.enable_window_vision();
    p.enable_ui_control();
    let actions = actions(&manager);
    let mut model = Script {
        round: 0,
        checkbox: String::new(),
        text_bytes: 0,
    };
    let mut history = History::new(4);
    let mut notices = p.notices();
    let mut previews = Vec::new();
    let answer = {
        let work = respond(
            &mut model,
            &actions,
            Request {
                model: "gpt-6.2-sol",
                effort: Some("medium"),
                message: "Inspect the practice window by screenshot. Toggle the cable option and select the second card.",
                direct_input: true,
                limits: Default::default(),
                skills: None,
                web: None,
                documents: None,
                application_ui: Some(&session),
                google: None,
            },
            &mut history,
            actions.begin_turn(),
            |_| {},
        );
        tokio::pin!(work);
        loop {
            tokio::select! {
                reply = &mut work => break reply.unwrap(),
                notice = notices.changed() => {
                    notice.unwrap();
                    let Some(n) = notices.borrow().clone() else {continue};
                    previews.push(n.summary);
                    assert!(p.decide(n.code,true));
                }
            }
        }
    };
    assert_eq!(previews.len(), 5);
    assert!(
        previews[1].contains("Capture ONCE")
            && previews[2].contains("Send this captured image ONCE")
    );
    assert!(previews[3].contains("toggle") && previews[4].contains("select"));
    assert!(
        answer.text.contains("Completed both") && answer.text.contains("Verified desktop steps")
    );
    assert!(!manager.has_active());
    assert_eq!(model.round, 7);
    let past = json!(history.context().0).to_string();
    assert!(past.contains("toggle") && past.contains("select"));
    assert!(!past.contains("Second card") && !past.contains("cable"));
    println!(
        "Combined fixture non-image request bytes: {}",
        model.text_bytes
    );
    assert!(model.text_bytes < 60000);
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Case {
    TextOnly,
    DenyCapture,
    DenySend,
    Revoke,
    Cancel,
    Analyze,
    Failure,
    Inject,
}

#[test]
fn vision_two_distinct_approvals_isolate_images_errors_and_untrusted_replies() {
    let _desktop = TEST_DESKTOP.lock().unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            let session = application_ui::Session::new(WindowsAccess::Detailed);
            let _window = session.owned_vision_window();
            let mut text_only = application_ui::Session::new(WindowsAccess::Detailed);
            text_only.image_input = Some(false);
            {
                let _text_window = text_only.owned_vision_window();
                attempt(&text_only, Case::TextOnly).await;
            }
            for case in [
                Case::DenyCapture,
                Case::DenySend,
                Case::Revoke,
                Case::Cancel,
                Case::Analyze,
                Case::Failure,
                Case::Inject,
            ] {
                attempt(&session, case).await;
            }
        });
}

async fn attempt(session: &application_ui::Session, case: Case) {
    let (manager, _worker) = TaskManager::new();
    let p = manager.permissions();
    p.enable();
    p.enable_application_ui();
    p.enable_window_vision();
    assert!(!p.ui_control_enabled());
    let actions = actions(&manager);
    let config = Config::default();
    let selected = config.chatgpt.model.as_deref().unwrap();
    let effort = config.chatgpt.reasoning_effort.as_deref();
    let tool = |name: &str| {
        let mut f = call(name, name, json!({"window_id":"window-1"}));
        f.namespace = Some(crate::chatgpt::NAMESPACE.into());
        completion("", vec![f])
    };
    let mut model = fixture([
        tool("inspect_window"),
        tool("inspect_window_image"),
        match case {
            Case::Failure => Err(Error::Setup("private-echo".into())),
            Case::Inject => {
                completion("private-echo", vec![call("evil", "submit_task", json!({}))])
            }
            _ => completion(
                r#"{"visible":"fixture-private","comparison":"label matched","uncertain":"icon unclear"}"#,
                vec![],
            ),
        },
    ]);
    let mut history = History::new(4);
    let mut notices = p.notices();
    let mut prompts = 0;
    let answer = {
        let reply = respond(
            &mut model,
            &actions,
            Request {
                model: selected,
                effort,
                message: "private-question",
                direct_input: true,
                limits: Default::default(),
                skills: None,
                web: None,
                documents: None,
                application_ui: Some(session),
                google: None,
            },
            &mut history,
            actions.begin_turn(),
            |_| {},
        );
        tokio::pin!(reply);
        loop {
            tokio::select! {
                response = &mut reply => break response.unwrap(),
                notice = notices.changed()=> {
                    notice.unwrap();
                    let Some(n)=notices.borrow().clone() else {continue};
                    assert!(p.foreground_pending(n.code));
                    assert!(!n.summary.contains("data:image/"));
                    prompts+=1;
                    match prompts {
                        1=>assert!(n.permission.is_some()),
                        2=>assert!(n.summary.contains("Capture ONCE") && n.summary.contains("window-1")),
                        3=>assert!(n.summary.contains("OpenAI") && n.summary.contains(selected)),
                        _=>panic!("unexpected approval"),
                    }
                    match (prompts,case) {
                        (3,Case::Revoke)=>{p.revoke(None);}
                        (3,Case::Cancel)=>p.cancel_ui_turn(),
                        (2,Case::DenyCapture)|(3,Case::DenySend)=>assert!(p.decide(n.code,false)),
                        _=>assert!(p.decide(n.code,true)),
                    }
                    assert!(!p.decide(n.code,true));
                }
            }
        }
    };
    assert_eq!(
        prompts,
        match case {
            Case::TextOnly => 1,
            Case::DenyCapture => 2,
            _ => 3,
        },
        "{case:?}: {}",
        answer.text
    );
    assert!(!manager.has_active());
    let history = serde_json::to_string(&history.context().0).unwrap();
    for marker in [
        "data:image/",
        "fixture-private",
        "private-question",
        "private-echo",
        "Practice",
    ] {
        assert!(!history.contains(marker));
    }
    for body in &model.requests[..2] {
        assert_eq!(body["model"], "gpt-6.2-sol");
        assert_eq!(body["reasoning"]["effort"], "medium");
        assert!(!body.to_string().contains("data:image/"));
        assert!(!body["tools"].to_string().contains("interact_window"));
    }
    assert_eq!(
        model.requests[0]["tools"]
            .to_string()
            .contains("inspect_window_image"),
        case != Case::TextOnly
    );
    assert_eq!(
        model.requests[1]["tools"]
            .to_string()
            .contains("inspect_window_image"),
        case != Case::TextOnly
    );
    if case == Case::TextOnly {
        assert_eq!(model.requests.len(), 2);
        assert!(answer.text.contains("text-only input"));
        assert!(answer.text.contains("--native-model"));
        return;
    }
    if matches!(
        case,
        Case::DenyCapture | Case::DenySend | Case::Revoke | Case::Cancel
    ) {
        assert_eq!(model.requests.len(), 2);
        assert!(answer.text.contains("No screenshot sent"));
    } else {
        assert_eq!(model.requests.len(), 3);
        let body = &model.requests[2];
        assert_eq!(body["model"], model.requests[0]["model"]);
        assert_eq!(body["reasoning"], model.requests[0]["reasoning"]);
        assert_eq!(body["store"], false);
        assert!(body.get("tools").is_none());
        let inputs = body["input"].as_array().unwrap();
        assert_eq!(inputs.len(), 1);
        let parts = inputs[0]["content"].as_array().unwrap();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[2]["type"], "input_image");
        assert!(
            parts[2]["image_url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,iVBOR")
        );
        if case == Case::Analyze {
            assert!(
                answer.text.contains("fixture-private") && answer.text.contains("icon unclear")
            );
        } else {
            assert!(answer.text.contains("unavailable") && !answer.text.contains("private-echo"));
        }
    }
}
