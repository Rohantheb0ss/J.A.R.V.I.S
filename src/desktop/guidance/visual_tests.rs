use super::*;

#[test]
fn pilot_capture_is_internal_and_bounded_by_the_current_client() {
    assert!(serde_json::from_value::<Command>(json!({"action":"pilot_capture"})).is_err());
    let cmd = Command::PilotCapture;
    assert!(cmd.start_mode().is_none());
    assert!(!Mode::Controls.allows(&cmd) && Mode::Crop.allows(&cmd));
    let mut o = tests::sample();
    o.truncated = true;
    assert_eq!(crop(&o, o.frame).unwrap(), [0, 0, 600, 700]);
    let mut preview = Preview {
        site: Site::new(&o, o.frame),
        taken: Instant::now(),
        url: "synthetic".into(),
    };
    assert!(preview.check(&o).is_ok());
    o.frame[0] -= 1;
    assert!(preview.check(&o).is_err());
    o.frame[0] += 1;
    o.truncated = false;
    assert!(preview.check(&o).is_err());
    o.truncated = true;
    preview.taken -= Duration::from_secs(91);
    assert!(preview.check(&o).is_err());
}

#[test]
fn pilot_visual_estimate_checks_fresh_uia_but_never_creates_an_action() {
    let mut o = tests::sample();
    let mut mark: diagram::Mark =
        serde_json::from_value(json!({"kind":"arrow","ink":"mint","xy":[0,0,150,100]})).unwrap();
    assert!(mark.map_to_crop());
    let marked = |o: &Observation| {
        let mut update = Update {
            message: "Look here.".into(),
            rect: Some(o.frame),
            marks: vec![mark.clone()],
            ..Default::default()
        };
        visual::describe(&mut update, o);
        assert!(!update.control && !update.finished && !update.advanced);
        assert!(update.message.contains("Visual estimate"));
        assert!(!update.message.contains("u1"));
        update.message.contains("One")
    };
    assert!(marked(&o));
    o.truncated = true;
    assert!(!marked(&o));
    o.truncated = false;
    o.nodes[0]["enabled"] = json!(false);
    assert!(!marked(&o));
    o.nodes[0]["enabled"] = json!(true);
    o.nodes.push(o.nodes[0].clone());
    assert!(!marked(&o));
    o.nodes.clear();
    assert!(!marked(&o));
}

#[test]
fn pilot_visual_uses_separate_local_and_remote_decisions_on_an_owned_fixture() {
    let _desktop = crate::agent::visual::TEST_DESKTOP.lock().unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(35), owned_visual())
                .await
                .unwrap();
        });
}

async fn owned_visual() {
    use crate::agent::application_ui::guidance::pilot_fixture;
    use std::{cell::Cell, rc::Rc};
    let (anchor, _owned) = pilot_fixture();
    let hwnd = anchor.current().unwrap();
    let broker = Permissions::default();
    assert!(broker.begin_guidance(true));
    let mut turn = PilotTurn::default().begin(1, false);
    turn.visual = true;
    assert!(turn.compatible(Mode::Crop) && !turn.compatible(Mode::Controls));
    assert!(
        turn.authorize(&Command::Propose {
            text: "Press it".into()
        })
        .is_err()
    );
    assert!(
        turn.authorize(&Command::Crop {
            area: [0, 0, 64, 64]
        })
        .is_err()
    );
    turn.attach(&broker).unwrap();
    let ui = Session::new(WindowsAccess::Detailed);
    let mut config = Config::default();
    config.chatgpt.model = Some("fixture-vision".into());
    let mut chat = conversation::Session::new(&config);
    let mut ctx = Context {
        ui: &ui,
        broker: &broker,
        chat: &mut chat,
        config: &config,
        control: true,
    };
    let decide = |allow| {
        let mut notices = broker.notices();
        let broker = &broker;
        async move {
            notices.changed().await.unwrap();
            let notice = notices.borrow();
            let n = notice.as_ref().unwrap();
            let (code, summary) = (n.code, n.summary.clone());
            drop(notice);
            assert!(broker.guide_pending(code));
            assert!(broker.decide(code, allow));
            summary
        }
    };
    let (first, _) = tokio::join!(ui.guide_inspect(&broker, hwnd, None), decide(true));
    let window = first.unwrap().window;
    let grant = broker.application_ui_lease(&window).unwrap().0;
    assert!(broker.review_control(&window, &grant).is_none());
    let mut state = Interaction {
        pilot: Some(pilot::Run {
            turn: turn.clone(),
            anchor,
            panel: 0,
        }),
        mode: Mode::Crop,
        hwnd,
        window,
        grant,
        baseline: Default::default(),
        selected: None,
        prior: String::new(),
        objective: String::new(),
        continuation: Continuation::default(),
        image: None,
        drawing: None,
        walk: None,
    };
    let (_stop, mut signal) = watch::channel(0);
    let calls = Rc::new(Cell::new(0));
    let counter = calls.clone();
    let model = move |bytes: &[u8]| {
        counter.set(counter.get() + 1);
        let body: Value = serde_json::from_slice(bytes).unwrap();
        assert_eq!(body["store"], false);
        assert_eq!(body["model"], "fixture-vision");
        assert_eq!(body["tools"].as_array().unwrap().len(), 1);
        assert_eq!(body["tools"][0]["name"], DRAW_TOOL);
        let parts = &body["input"][0]["content"];
        let data: Value = serde_json::from_str(parts[0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(data, json!({"question":"What is this?"}));
        assert_eq!(parts[1]["type"], "input_image");
        eprintln!("Pilot fixture image request: {} bytes", bytes.len());
        crate::chatgpt::Completion {
            answer: "The label is unclear.".into(),
            calls: vec![],
            items: vec![],
            input_tokens: None,
            output_tokens: None,
            cached_input_tokens: None,
        }
    };
    conversation::GUIDE_FIXTURE
        .scope(Box::new(model), async {
            let ask = || Command::Ask {
                image: true,
                text: "What is this?".into(),
            };
            for (capture, send) in [(false, false), (true, false), (true, true)] {
                let start = Instant::now();
                let (result, prompt) = tokio::join!(
                    state.execute(&mut ctx, Command::PilotCapture, &mut signal),
                    decide(capture)
                );
                assert!(prompt.contains("Capture once locally"));
                assert_eq!(calls.get(), 0);
                if !capture {
                    assert!(result.is_err() && state.image.is_none());
                    continue;
                }
                let preview = result.unwrap();
                eprintln!(
                    "Pilot fixture local visual preparation: {:?}",
                    start.elapsed()
                );
                assert!(
                    preview
                        .preview
                        .unwrap()
                        .starts_with("data:image/png;base64,")
                );
                let (result, prompt) =
                    tokio::join!(state.execute(&mut ctx, ask(), &mut signal), decide(send));
                assert!(prompt.contains("fixture-vision"));
                assert!(state.image.is_none());
                if send {
                    let out = result.unwrap();
                    assert!(
                        out.message.contains("Uncertain") && out.rect.is_none() && !out.control
                    );
                    assert_eq!(calls.get(), 1);
                } else {
                    assert!(result.is_err());
                    assert_eq!(calls.get(), 0);
                }
                assert!(state.execute(&mut ctx, ask(), &mut signal).await.is_err());
            }
            let log = turn.context().to_string();
            assert!(!log.contains("What is this?") && !log.contains("image/png"));
            assert_eq!(broker.revoke(Some(&state.grant)).0, 1);
            assert!(
                state
                    .execute(&mut ctx, Command::PilotCapture, &mut signal)
                    .await
                    .is_err()
            );
            assert_eq!(calls.get(), 1);
        })
        .await;
    broker.end_guidance(false);
}

#[test]
fn pilot_find_requires_one_unambiguous_read_only_pointer() {
    let page = |kind: &str| {
        let mut mark: diagram::Mark =
            serde_json::from_value(json!({"kind":kind,"ink":"mint","xy":[0,0,150,100]})).unwrap();
        assert!(mark.map_to_crop());
        Page {
            step: "Find".into(),
            caption: "Here".into(),
            equation: String::new(),
            marks: vec![mark],
        }
    };
    assert!(visual::single_target(&[page("arrow")]).is_ok());
    assert!(visual::single_target(&[page("line")]).is_err());
    assert!(visual::single_target(&[page("arrow"), page("arrow")]).is_err());
    assert!(
        serde_json::from_value::<Command>(json!({"action":"pilot_find","text":"find"})).is_err()
    );
}
