use super::*;
#[test]
fn guide_local_lookup_is_read_only_and_rechecks_identity() {
    let mut o = sample();
    let mut walk = locate(&o, " one ").unwrap();
    let update = walk.tick(&o).unwrap();
    assert_eq!(update.rect, Some([-740, 100, 60, 50]));
    assert!(update.watching && !update.finished && !update.control);
    assert!(locate(&o, "on").is_err());
    o.nodes[0]["name"] = json!("Two");
    assert!(walk.tick(&o).is_err());
    let mut other = o.nodes[0].clone();
    other["element_id"] = json!("u3");
    o.nodes.push(other);
    assert!(locate(&o, "Two").is_err());
    for cmd in [
        Command::Changes,
        Command::Locate {
            label: "Two".into(),
        },
    ] {
        assert!(Mode::Controls.allows(&cmd) && !Mode::Crop.allows(&cmd));
        assert!(cmd.start_mode().is_none());
    }
}
#[test]
fn guide_local_diff_checks_selected_state_and_partial_coverage() {
    let mut o = sample();
    let mut previous = ControlView::observe(&o);
    o.nodes.reverse();
    assert!(previous.compare(&o).contains("No change"));
    o.nodes[0]["name"] = json!("Display is 1");
    o.nodes[1]["selected"] = json!(true);
    o.truncated = true;
    let diff = previous.compare(&o);
    assert!(diff.contains("Before · Display is 0") && diff.contains("Now · Display is 1"));
    assert!(diff.contains("selected") && diff.contains("Partial view") && !diff.contains("u2"));
    assert!(previous.compare(&o).contains("No change"));
}

pub(super) fn sample() -> Observation {
    Observation {
        window: "w1".into(),
        frame: [-800, 50, 600, 700],
        truncated: false,
        nodes: vec![
            json!({"element_id":"u1","type":"button","automation_id":"one","name":"One","enabled":true,"bounds":[-740,100,-680,150]}),
            json!({"element_id":"u2","type":"text","automation_id":"display","name":"Display is 0","bounds":[-700,70,-520,90]}),
        ],
    }
}
#[test]
fn guidance_handoff_cannot_substitute_a_similarly_named_or_disabled_control() {
    let mut o = sample();
    let selected = identity(&o.nodes[0]);
    let mut other = o.nodes[0].clone();
    other["element_id"] = json!("other");
    o.nodes.push(other);
    assert_eq!(selected_id(Some(&selected), &o).unwrap(), Some("u1"));
    o.nodes[0]["name"] = json!("One new");
    assert!(selected_id(Some(&selected), &o).is_err());
    o.nodes.remove(0);
    assert!(selected_id(Some(&selected), &o).is_err());
    let mut o = sample();
    let site = Site::new(&o, [-760, 90, 100, 80]);
    o.nodes[0]["enabled"] = json!(false);
    assert!(site.check(&o).is_err());
}
fn plan() -> Plan {
    serde_json::from_value(json!({"answer":"Use the keypad.","steps":[{"target":"u1","instruction":"Choose 1","watch":"u2","state":"number","expected":"1"}]})).unwrap()
}
#[test]
fn guidance_real_state_required_and_moved_identity_rechecked() {
    let mut o = sample();
    let mut walk = Walk::new(plan(), &o).unwrap();
    let first = walk.tick(&o).unwrap();
    assert_eq!(first.rect, Some([-740, 100, 60, 50]));
    assert_eq!(first.step, "Choose 1");
    assert!(first.message.contains("Waiting for the expected change"));
    o.nodes[1]["name"] = json!("Display is 12");
    assert!(!walk.tick(&o).unwrap().finished);
    o.frame[0] += 20;
    o.nodes[0]["bounds"] = json!([-720, 100, -660, 150]);
    assert_eq!(walk.tick(&o).unwrap().rect.unwrap()[0], -720);
    o.nodes[1]["name"] = json!("Display is 1");
    assert!(walk.tick(&o).unwrap().finished);
}
#[test]
fn guidance_rejects_stale_ambiguous_wrong_and_unsupported_targets() {
    let mut o = sample();
    let mut walk = Walk::new(plan(), &o).unwrap();
    o.nodes[0]["element_id"] = json!("replaced");
    assert!(walk.tick(&o).is_err());
    assert!(Walk::new(plan(), &o).is_err());
    let mut o = sample();
    o.nodes.push(o.nodes[0].clone());
    assert!(Walk::new(plan(), &o).is_err());
    assert!(pick(&o, [-738, 104, 42, 40]).is_err());
    assert!(
        serde_json::from_value::<Plan>(json!({"answer":"test","steps":[],"click":true})).is_err()
    );
}
#[test]
fn guidance_crop_negative_origin_and_scaled_target() {
    let o = sample();
    assert_eq!(pick(&o, [-738, 104, 42, 40]).unwrap(), "u1");
    assert_eq!(crop(&o, [-738, 104, 42, 40]).unwrap(), [62, 54, 42, 40]);
    assert!(crop(&o, [-801, 100, 80, 80]).is_err());
    assert!(crop(&o, [-610, 200, 20, 2]).is_err());
}
#[test]
fn guidance_no_false_verification_timeout_or_skip() {
    let mut o = sample();
    o.nodes[1]["name"] = json!("Display is 1");
    let mut walk = Walk::new(plan(), &o).unwrap();
    assert!(!walk.tick(&o).unwrap().finished);
    walk.deadline = Instant::now();
    assert!(walk.tick(&o).is_err());
    assert!(number("Display is 8,256", "8256"));
    assert!(!number("Display is -8,256", "8256"));
    assert!(!number("Display is 8.256", "8256"));
    assert!(!number("Display is 82,560", "8256"));
}

#[test]
fn guidance_waits_for_presentation_then_rejects_replaced_target_on_final_tick() {
    let mut o = sample();
    let mut walk = Walk::new(plan(), &o).unwrap();
    o.nodes[1]["name"] = json!("Display is 1");
    assert!(!walk.tick(&o).unwrap().finished);
    o.nodes[1]["name"] = json!("Display is 0");
    assert!(walk.tick(&o).unwrap().watching);
    o.nodes[1]["name"] = json!("Display is 1");
    o.nodes[0]["automation_id"] = json!("substitute");
    assert!(walk.tick(&o).is_err());
}

#[test]
fn guidance_calculator_checks_each_result_and_never_counts_the_wrong_button_or_skip() {
    let mut o = sample();
    o.nodes.push(json!({"element_id":"op","type":"text","automation_id":"CalculatorExpression","name":"","bounds":[-700,50,-520,70]}));
    let mut steps = Vec::new();
    let values = ["1", "17", "172", "172 ×", "4", "48", "8256"];
    for (i, key) in ["1", "7", "2", "×", "4", "8", "="].iter().enumerate() {
        let id = format!("button{i}");
        o.nodes.push(json!({"element_id":id,"name":key,"type":"button","automation_id":id,"enabled":true,"bounds":[-650,120,-580,170]}));
        steps.push(
            json!({"target":id,"instruction":key,"watch":if i==3 {"op"} else {"u2"},
            "state":if i==3 {"text"} else {"number"},"expected":values[i]}),
        );
    }
    let payload = json!({"answer":"Follow the keys.","steps":steps});
    let start = Instant::now();
    let mut walk = Walk::new(serde_json::from_value(payload.clone()).unwrap(), &o).unwrap();
    assert!(walk.tick(&o).unwrap().watching);
    for (i, value) in values.iter().enumerate() {
        o.nodes[1]["name"] = json!("Display is 9");
        let waiting = walk.tick(&o).unwrap();
        assert!(waiting.watching && !waiting.advanced);
        assert_eq!(walk.index, i);
        assert_eq!(walk.progress()["remaining"], 7 - i);
        assert_eq!(
            walk.progress()["current"],
            payload["steps"][i]["instruction"]
        );
        if i == 3 {
            o.nodes[2]["name"] = json!("Expression is 172 ×");
        } else if i == 6 {
            o.nodes[1]["name"] = json!("Display is 8,256");
        } else {
            o.nodes[1]["name"] = json!(format!("Display is {value}"));
        }
        let progress = walk.tick(&o).unwrap();
        assert_eq!(walk.index, i + 1);
        assert_eq!(progress.finished, i == 6);
        assert_eq!(progress.advanced, i < 6);
    }
    eprintln!(
        "Mock 7-step guide: {} bytes, {:?} for validation and ticks",
        payload.to_string().len(),
        start.elapsed()
    );
    let mut skipped = Walk::new(plan(), &o).unwrap();
    let result = skipped.advance(&o, true).unwrap();
    assert!(!result.finished && !result.advanced && result.message.contains("unverified"));
}

#[tokio::test]
async fn guidance_paired_chrome_routes_control_questions_through_window_checks() {
    use crate::agent::browser::live::Connection;
    let broker = Permissions::default();
    let (pipe, key) = Connection::new().unwrap();
    let _peer = Connection::fixture_pipe(&key);
    assert!(broker.attach_chrome(pipe));
    assert!(broker.begin_guidance(false));
    assert!(!broker.window_vision_enabled());
    let ui = Session::new(WindowsAccess::Detailed);
    let config = Config::default();
    let mut chat = conversation::Session::new(&config);
    let mut ctx = Context {
        ui: &ui,
        broker: &broker,
        chat: &mut chat,
        control: true,
        config: &config,
    };
    // A stale window grant must stop both requests before any inspection or inference.
    let mut state = Interaction {
        pilot: None,
        mode: Mode::Controls,
        hwnd: 0,
        window: "window-1".into(),
        grant: "expired".into(),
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
    for cmd in [
        Command::Changes,
        Command::Locate {
            label: "One".into(),
        },
        Command::Propose {
            text: "Do it".into(),
        },
        Command::Inspect { area: None },
        Command::Inspect {
            area: Some([0, 0, 20, 20]),
        },
        Command::Ask {
            text: "Where is Clear?".into(),
            image: false,
        },
    ] {
        assert_eq!(
            state
                .execute(&mut ctx, cmd, &mut signal)
                .await
                .err()
                .as_deref(),
            Some(EXPIRED)
        );
    }
    broker.end_guidance(false);
    assert!(broker.chrome().unwrap().connected());
    assert!(broker.application_ui_epoch().is_none());
}

#[test]
fn guidance_disclosure_and_followups_are_bound_to_the_opening_command() {
    let inspect = Command::Inspect { area: None };
    let crop = Command::Crop {
        area: [0, 0, 10, 10],
    };
    let controls = inspect.start_mode().unwrap();
    let picture = crop.start_mode().unwrap();
    assert!(
        controls
            .preview("Calculator")
            .contains("Named controls and IDs")
    );
    assert!(picture.preview("Calculator").contains("separate approval"));
    assert!(!picture.allows(&inspect));
    let action = Command::Propose {
        text: "Do it".into(),
    };
    assert!(action.start_mode().is_none());
    assert!(!picture.allows(&action));
    assert!(serde_json::from_value::<Command>(json!({"action":"propose","text":"do it"})).is_err());
    assert!(
        serde_json::from_value::<Command>(
            json!({"action":"ask","text":"do it","image":false,"approved":true})
        )
        .is_err()
    );
    assert!(!controls.allows(&crop));
    for image in [false, true] {
        let question = Command::Ask {
            text: "Explain".into(),
            image,
        };
        assert!(question.start_mode().is_none());
        assert_eq!(controls.allows(&question), !image);
        assert_eq!(picture.allows(&question), image);
    }
}

#[test]
fn guidance_cannot_use_an_isolated_browser_or_revoked_pairing() {
    use crate::agent::browser::live::Connection;
    let isolated = Permissions::default();
    isolated.enable();
    isolated.enable_browser();
    assert!(!isolated.begin_guidance(true));
    assert!(isolated.application_ui_epoch().is_none());

    let broker = Permissions::default();
    let (pipe, key) = Connection::new().unwrap();
    let _peer = Connection::fixture_pipe(&key);
    assert!(broker.attach_chrome(pipe));
    assert!(broker.begin_guidance(true));
    assert!(broker.window_vision_enabled());
    broker.revoke(None);
    assert!(!broker.window_vision_enabled());
    assert!(broker.application_ui_epoch().is_none());
    broker.end_guidance(false);
    assert!(!broker.begin_guidance(true));
    assert!(!broker.chrome().unwrap().active());
}

#[test]
fn guidance_teardown_preserves_only_the_launch_policy() {
    for enabled in [true, false] {
        let broker = Permissions::default();
        broker.enable();
        broker.enable_application_ui();
        broker.enable_window_vision();
        assert!(broker.window_vision_enabled());
        broker.end_guidance(enabled);
        assert!(!broker.window_vision_enabled());
        assert_eq!(broker.enabled(), enabled);
    }
    for input in [
        json!({"kind":"guide"}),
        json!({"kind":"guide_decision","id":"made-up","allow":true}),
    ] {
        assert!(serde_json::from_value::<Input>(input).is_err());
    }
}

#[test]
fn continuation_requires_verified_prefix_and_exact_unexecuted_sequence() {
    let mut steps = Continuation::default();
    steps.update(
        "expand",
        vec!["select", "scroll_down"],
        "Partial workflow. Verified expand on control.",
    );
    assert_eq!(steps.verified, ["expand"]);
    assert!(steps.accepts("select", &["scroll_down"]));
    assert!(!steps.accepts("expand", &["select", "scroll_down"]));
    assert!(!steps.accepts("select", &[]));
    steps.update(
        "select",
        vec!["scroll_down"],
        "Partial workflow. Unverified selection.",
    );
    assert!(steps.pending.is_empty());
    assert!(steps.verified.is_empty());
}
