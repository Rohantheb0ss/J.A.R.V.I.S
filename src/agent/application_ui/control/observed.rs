use super::*;
use crate::agent::visual::{TEST_DESKTOP, TestFixture};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;

#[test]
fn owned_observed_sequence_requires_the_same_grant_and_exact_live_controls() {
    let _desktop = TEST_DESKTOP.lock().unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(30), check_sequence())
                .await
                .unwrap();
        });
}

async fn check_sequence() {
    let fixture = TestFixture::start(&ToolCancellation::default()).unwrap();
    let hwnd = fixture.identity.window().unwrap();
    let session = Session::new(WindowsAccess::Detailed);
    let window = session.registry.windows.fixture_alias(&fixture);
    let broker = Permissions::default();
    assert!(broker.begin_guidance(false));
    let mut notices = broker.notices();
    let mut turn = session.turn(&broker, MAX_BYTES, 6).unwrap();
    let inspect = FunctionCall {
        id: "fixture".into(),
        namespace: Some(NAMESPACE.into()),
        name: "inspect_window".into(),
        arguments: json!({"window_id":window}).to_string(),
    };
    let (result, ()) = tokio::join!(turn.execute(&inspect), async {
        notices.changed().await.unwrap();
        let code = notices.borrow().as_ref().unwrap().code;
        assert!(broker.decide(code, true));
    });
    result.unwrap();
    let (grant, _) = broker.application_ui_lease(&window).unwrap();
    let mut o = session
        .guide_inspect(&broker, hwnd as usize, Some(&window))
        .await
        .unwrap();
    let index = |key: &str| {
        o.nodes
            .iter()
            .position(|n| n["automation_id"] == key)
            .unwrap()
    };
    let row = index("100");
    let button = &o.nodes[row]["element_id"];
    let action = FunctionCall {
        id: "fixture".into(),
        namespace: Some(NAMESPACE.into()),
        name: "interact_window".into(),
        arguments: json!({
            "window_id": window, "action": "invoke", "element_ids": [button,button],
            "value": null, "remaining_actions": [], "verify_element_id": o.nodes[index("104")]["element_id"],
            "expected_name": "Practice button activations: 2"
        }).to_string(),
    };
    assert_eq!(
        session.control_definition()[0]["tools"][0]["name"],
        "interact_window"
    );
    assert!(
        session
            .control_observed(&broker, &grant, &o, &action)
            .await
            .is_err()
    );
    assert!(broker.review_control(&window, "wrong").is_none());
    assert!(broker.gui_control().is_none());
    let review = broker.review_control(&window, &grant).unwrap();
    assert!(!broker.gui_ui_active());
    let protection = broker.gui_control().unwrap();
    protection.simulate_input();
    assert!(
        session
            .control_observed(&broker, "wrong", &o, &action)
            .await
            .is_err()
    );
    let name = o.nodes[row]["name"].take();
    o.nodes[row]["name"] = json!("Previous label");
    assert!(
        session
            .control_observed(&broker, &grant, &o, &action)
            .await
            .is_err()
    );
    o.nodes[row]["name"] = name;
    assert_eq!(fixture.counter(), 0);
    drop(review);
    for (allow, blocked) in [(false, false), (true, true), (true, false)] {
        let review = broker.review_control(&window, &grant).unwrap();
        let protection = broker.gui_control().unwrap();
        protection.simulate_input();
        let mut notices = broker.notices();
        let started = Instant::now();
        let (result, approved_at) = tokio::join!(
            session.control_observed(&broker, &grant, &o, &action),
            async {
                notices.changed().await.unwrap();
                let notice = notices.borrow().clone().unwrap();
                assert!(notice.multiline);
                assert!(broker.guide_pending(notice.code));
                for text in [
                    "PID ",
                    "1. invoke",
                    "2. invoke",
                    "Count a practice action",
                    "activations: 2",
                ] {
                    assert!(notice.summary.contains(text));
                }
                if blocked {
                    // A modal dialog disables its owner after the preview was built.
                    unsafe { EnableWindow(hwnd, 0) };
                }
                assert_eq!(broker.desktop_pending(notice.code), None);
                assert!(
                    !broker.decide(notice.code, true),
                    "review cannot bypass takeover"
                );
                assert!(!broker.decide_guide(notice.code + 1, true));
                assert!(broker.decide_guide(notice.code, allow));
                assert!(!broker.guide_pending(notice.code));
                assert!(!broker.decide_guide(notice.code, true));
                Instant::now()
            }
        );
        if blocked {
            unsafe { EnableWindow(hwnd, 1) };
            let receipt = result.unwrap();
            assert!(receipt.contains("0 of 2 attempted"), "{receipt}");
            assert_eq!(fixture.counter(), 0);
        } else if allow {
            let receipt = result.unwrap();
            assert!(
                verified_action(&receipt) && receipt.contains("activations: 2"),
                "{receipt}"
            );
            eprintln!(
                "Owned two-action review {:?}, dispatch and display readback {:?}",
                approved_at.duration_since(started),
                approved_at.elapsed()
            );
        } else {
            assert!(result.unwrap_err().contains("denied"));
            assert_eq!(fixture.counter(), 0);
        }
        drop(review);
        assert!(broker.gui_control().is_none());
        assert!(!protection.dispatch(|| true));
    }
    assert_eq!(fixture.counter(), 2);
    // No repeated call from the stale, pre-dispatch observation.
    let review = broker.review_control(&window, &grant).unwrap();
    assert!(
        session
            .control_observed(&broker, &grant, &o, &action)
            .await
            .is_err()
    );
    drop(review);
    assert!(broker.gui_control().is_none());
    assert!(!protection.dispatch(|| true));
    assert!(!broker.ui_control_enabled());
    assert_eq!(broker.revoke(Some(&grant)).0, 1);
    assert!(broker.review_control(&window, &grant).is_none());
    broker.end_guidance(false);
    assert!(
        session
            .control_observed(&broker, &grant, &o, &action)
            .await
            .is_err()
    );
    assert_eq!(fixture.counter(), 2);
}
#[test]
fn control_never_sends_likely_credentials_or_accepts_ambiguous_labels() {
    let entry = Identity {
        role: 50000,
        name: "Sort".into(),
        automation_id: "SortList".into(),
        toggle: None,
        scroll_position: None,
    };
    let row = json!({"name":"Sort", "automation_id":"SortList", "type":"button", "element_id":"ui-1", "enabled":true});
    assert!(entry.matches_observation("ui-1", std::slice::from_ref(&row)));
    assert!(!entry.matches_observation("ui-1", &[row.clone(), row]));
    assert!(!printable("One-time code"));
    for value in ["Authentication code", "123456", "0000 0000 0000 0000"] {
        let args = json!({"window_id":"window-1","action":"set_value","element_ids":["ui-1"],"value":value});
        let action = Action::parse(&args.to_string()).unwrap();
        assert!(matches!(
            action.validate(&["ui-1".into()]),
            Err(ToolError::Unsupported(_))
        ));
    }
}

#[test]
fn gui_never_reports_a_verified_prefix_as_full_completion() {
    let args = json!({"window_id":"window-1","action":"expand","element_ids":["ui-1"],"remaining_actions":["select","scroll_down"]});
    let action = Action::parse(&args.to_string()).unwrap();
    let message = action.gui_receipt("Verified expand".into());
    assert!(!verified_action(&message));
    assert!(
        message.contains("Verified expand")
            && message.contains("not attempted: select, scroll_down")
    );
}
