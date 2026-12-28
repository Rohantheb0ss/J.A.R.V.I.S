use super::*;
use crate::agent::visual::{TEST_DESKTOP, TestFixture};

fn call(name: &str, args: Value) -> FunctionCall {
    FunctionCall {
        id: "fixture".into(),
        name: name.into(),
        namespace: Some(NAMESPACE.into()),
        arguments: args.to_string(),
    }
}

fn action(op: &str, ids: Value) -> Value {
    json!({"window_id":"window-1","action":op,"element_ids":ids,"value":null,"verify_element_id":null,"expected_name":null})
}

#[cfg(feature = "desktop")]
#[test]
fn pilot_binds_only_a_complete_result_reference_before_normal_action_validation() {
    let mut args = action("set_value", json!(["ui-2"]));
    args["value"] = json!("@pilot_result");
    for value in [
        None,
        Some("8256"),
        Some("8,256 extra"),
        Some("123,456,789,012"),
    ] {
        let mut edit = call("interact_window", args.clone());
        assert!(bind_pilot_number(&mut edit, value).is_err());
    }
    let mut edit = call("interact_window", args.clone());
    bind_pilot_number(&mut edit, Some("8,256")).unwrap();
    let bound = Action::parse(&edit.arguments).unwrap();
    assert_eq!(bound.value.as_deref(), Some("8,256"));
    assert!(bound.validate(&["ui-2".into()]).is_ok());
    assert!(bound.validate(&["ui-3".into()]).is_err());

    let mut duplicate = call("interact_window", args.clone());
    duplicate.arguments.insert_str(1, r#""value":"other","#);
    assert!(bind_pilot_number(&mut duplicate, Some("8,256")).is_err());

    args["action"] = json!("invoke");
    assert!(bind_pilot_number(&mut call("interact_window", args.clone()), Some("8,256")).is_err());
    args["action"] = json!("set_value");
    for literal in ["8,257", "8,256", "Result: @pilot_result"] {
        args["value"] = json!(literal);
        assert!(
            bind_pilot_number(&mut call("interact_window", args.clone()), Some("8,256")).is_err()
        );
    }
    args["value"] = json!("Ordinary text");
    let mut other = call("interact_window", args);
    let original = other.arguments.clone();
    bind_pilot_number(&mut other, Some("8,256")).unwrap();
    assert_eq!(other.arguments, original);
}

#[test]
fn malformed_action_shapes_report_only_known_field_names() {
    for field in [
        "window_id",
        "action",
        "element_ids",
        "remaining_actions",
        "value",
        "verify_element_id",
        "expected_name",
    ] {
        let mut args = action("select", json!(["ui-1"]));
        args[field] = json!({"private-marker":true});
        let err = Action::parse(&args.to_string()).err().unwrap().to_string();
        assert!(
            err.contains(field) && !err.contains("private-marker"),
            "{err}"
        );
    }
    assert!(
        Action::parse(
            r#"{"window_id":"window-1","action":"select","action":"invoke","element_ids":["ui-1"]}"#
        )
        .is_err()
    );
}

#[test]
fn incompatible_action_fields_identify_the_argument_without_echoing_data() {
    let observed = vec!["ui-1".into()];
    for (op, field, bad) in [
        ("select", "expected_name", json!("private-marker")),
        ("select", "value", json!("private-marker")),
        ("scroll_down", "verify_element_id", json!("ui-1")),
        ("scroll_down", "element_ids", json!(["ui-1", "ui-1"])),
        ("set_value", "value", Value::Null),
        ("invoke", "expected_name", json!("private-marker")),
        ("select", "remaining_actions", json!(vec!["select"; 33])),
    ] {
        let mut args = action(op, json!(["ui-1"]));
        args[field] = bad;
        let err = arguments::<Action>(&args.to_string())
            .unwrap()
            .validate(&observed)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains(field) && !err.contains("private-marker"),
            "{err}"
        );
    }
}

#[test]
fn malformed_or_unobserved_actions_are_rejected_before_approval() {
    let ids = vec!["ui-1".into()];
    let mut edit = action("set_value", json!(["ui-1"]));
    for value in [
        "password: example",
        "verification code 123456",
        "123456",
        "4111 1111 1111 1111",
        "4321",
        "4111.1111.1111.1111",
        "Payment method",
        "Card security",
        "x\n/approve 123",
        "a\u{202e}b",
        &"x".repeat(257),
    ] {
        edit["value"] = json!(value);
        assert!(
            arguments::<Action>(&edit.to_string())
                .unwrap()
                .validate(&ids)
                .is_err()
        );
    }
    for bad in [
        action("invoke", json!(["ui-1", "ui-1"])),
        action("select", json!(["ui-2"])),
        action("toggle", json!([])),
        action("scroll_up", json!(["ui-2"])),
        action("set_value", json!(["ui-1"])),
    ] {
        assert!(
            arguments::<Action>(&bad.to_string())
                .unwrap()
                .validate(&ids)
                .is_err()
        );
    }
    edit["approved"] = json!(true);
    assert!(arguments::<Action>(&edit.to_string()).is_err());
}

#[test]
fn desktop_scroll_requires_movement_on_the_requested_axis_and_direction() {
    for (op, expected) in [
        (Operation::ScrollUp, (false, false)),
        (Operation::ScrollDown, (false, true)),
        (Operation::ScrollLeft, (true, false)),
        (Operation::ScrollRight, (true, true)),
    ] {
        assert_eq!(scroll_direction(op), Some(expected));
        assert!(op.pattern().is_some());
    }
    assert!(scroll_moved(70.0, 100.0, true));
    assert!(scroll_moved(70.0, 0.0, false));
    assert!(!scroll_moved(70.0, 70.0, true));
    assert!(!scroll_moved(70.0, 90.0, false));
    assert!(!scroll_moved(70.0, -1.0, false));
}

async fn grant(permissions: &Permissions) -> String {
    permissions.enable();
    permissions.enable_application_ui();
    let mut request = permissions
        .request(
            &TaskId::local_access(),
            Proposal {
                capability: Capability::ApplicationUi,
                label: "window-1".into(),
                path: "owned test".into(),
                directory: false,
                lifetime: Lifetime::Session,
                seconds: None,
                purpose: "Fixture".into(),
            },
        )
        .unwrap();
    let code = permissions.notices().borrow().as_ref().unwrap().code;
    assert!(permissions.decide(code, true));
    assert!(request.wait().await == Decision::Approved);
    request.install(Grants::default()).unwrap()
}

#[tokio::test]
async fn inspection_is_not_control_and_withdrawal_stops_in_flight_action() {
    let permissions = Permissions::default();
    let id = grant(&permissions).await;
    let session = Session::new(WindowsAccess::Detailed);
    let turn = session.turn(&permissions, MAX_BYTES, 5).unwrap();
    let proposal = call("interact_window", action("invoke", json!(["ui-1"])));
    assert!(matches!(
        turn.request_action(&proposal).await,
        Err(ToolError::DeniedDesktop(_))
    ));
    assert!(
        permissions
            .approve_ui_action("window-1", &id, "preview".into())
            .await
            .is_err()
    );
    permissions.enable_ui_control();
    assert!(!turn.definitions().to_string().contains("interact_window"));
    assert!(
        permissions
            .approve_ui_action("window-2", &id, "preview".into())
            .await
            .is_err()
    );
    let pending = permissions.approve_ui_action("window-1", &id, "preview".into());
    tokio::pin!(pending);
    tokio::select! {
        biased;
        _ = &mut pending => panic!("approved without local decision"),
        _ = tokio::task::yield_now() => {}
    }
    let code = permissions.notices().borrow().as_ref().unwrap().code;
    assert!(permissions.foreground_pending(code));
    assert!(permissions.decide(code, true));
    let approval = pending.await.ok().unwrap();
    assert!(!permissions.decide(code, true));
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (resume, wait) = std::sync::mpsc::channel();
    let work = session
        .registry
        .blocking(Some(approval.lease.clone()), move |cancel| {
            checkpoint(&cancel, Instant::now() + Duration::from_secs(5))?;
            tx.send(()).unwrap();
            wait.recv().unwrap();
            checkpoint(&cancel, Instant::now() + Duration::from_secs(5))
        });
    let revoke = async {
        rx.await.unwrap();
        assert_eq!(permissions.revoke(Some(&id)).0, 1);
        resume.send(()).unwrap();
    };
    assert!(matches!(
        tokio::join!(work, revoke).0,
        Err(ToolError::Revoked)
    ));
}

#[tokio::test]
async fn cancelling_preview_withdraws_code_and_preserves_inspection_grant() {
    let permissions = Permissions::default();
    let id = grant(&permissions).await;
    permissions.enable_ui_control();
    let session = Session::new(WindowsAccess::Detailed);
    let turn = session.turn(&permissions, MAX_BYTES, 5).unwrap();
    let mut notices = permissions.notices();
    let pending = permissions.approve_ui_action("window-1", &id, "review".into());
    tokio::pin!(pending);
    tokio::select! {
        _ = &mut pending => panic!("unexpected decision"),
        changed = notices.changed() => changed.unwrap(),
    }
    let code = notices.borrow().as_ref().unwrap().code;
    permissions.cancel_ui_turn();
    assert!(!permissions.decide(code, true));
    assert!(matches!(pending.await, Err(Decision::Cancelled)));
    assert!(turn.check().is_err());
    assert!(permissions.application_ui_lease("window-1").is_some());
}

async fn decision(turn: &Turn<'_>, args: Value, allow: bool, preview: &str) -> String {
    let mut notices = turn.permissions.notices();
    let call = call("interact_window", args);
    let interaction = turn.interact(&call);
    tokio::pin!(interaction);
    tokio::select! {
        result = &mut interaction => panic!("Missing preview. {result:?}"),
        result = notices.changed() => result.unwrap(),
    }
    let notice = notices.borrow().clone().unwrap();
    assert!(notice.multiline && notice.summary.contains(preview));
    assert!(turn.permissions.decide(notice.code, allow));
    interaction.await.unwrap()
}

#[test]
fn owned_controls_verify_invocation_text_toggle_and_selection_and_reject_stale_targets() {
    let _desktop = TEST_DESKTOP.lock().unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(owned_controls());
}

async fn owned_controls() {
    let fixture = TestFixture::start(&ToolCancellation::default()).unwrap();
    let permissions = Permissions::default();
    grant(&permissions).await;
    permissions.enable_ui_control();
    let session = Session::new(WindowsAccess::Detailed);
    assert_eq!(session.registry.windows.fixture_alias(&fixture), "window-1");
    let mut turn = session.turn(&permissions, MAX_BYTES, 6).unwrap();
    let result = turn
        .execute(&call(
            "inspect_window",
            json!({"window_id":"window-1","max_nodes":64,"max_bytes":16384}),
        ))
        .await
        .unwrap();
    assert!(turn.definitions().to_string().contains("interact_window"));
    let rows = result["nodes"].as_array().unwrap();
    let id = |key: &str| {
        rows.iter()
            .find(|row| row["automation_id"] == key || row["name"] == key)
            .expect("fixture control")["element_id"]
            .clone()
    };
    let mut invoke = action("invoke", json!([id("100"), id("100")]));
    invoke["verify_element_id"] = id("104");
    invoke["expected_name"] = json!("Practice button activations: 2");
    let denied = decision(&turn, invoke.clone(), false, "2. invoke").await;
    assert!(denied.contains("denied"), "{denied}");
    let receipt = decision(&turn, invoke.clone(), true, "Count a practice action").await;
    assert!(
        receipt.starts_with("Verified display change") && receipt.contains("activations: 2"),
        "{receipt}"
    );
    invoke["expected_name"] = json!("Practice button activations: 99");
    let mismatch = decision(&turn, invoke, true, "activations: 99").await;
    assert!(
        mismatch.starts_with("Unverified") && mismatch.contains("activations: 4"),
        "{mismatch}"
    );
    let mut text = action("set_value", json!([id("112")]));
    text["value"] = json!("Test only");
    let receipt = decision(&turn, text, true, "Test only").await;
    assert!(
        receipt.starts_with("Verified set_value") && !receipt.contains("Test only"),
        "{receipt}"
    );
    for (op, key) in [("toggle", "113"), ("select", "Second card")] {
        let receipt = decision(&turn, action(op, json!([id(key)])), true, op).await;
        assert!(receipt.starts_with(&format!("Verified {op}")), "{receipt}");
    }
    let disabled = call("interact_window", action("invoke", json!([id("116")])));
    assert!(matches!(
        turn.request_action(&disabled).await,
        Err(ToolError::Unsupported(_))
    ));
    let mut wrong = action("invoke", json!([id("100")]));
    wrong["window_id"] = json!("window-2");
    assert!(matches!(
        turn.request_action(&call("interact_window", wrong)).await,
        Err(ToolError::DeniedDesktop(_))
    ));
    // The same HWND and runtime ID now label a different action while approval is open.
    {
        let mut notices = permissions.notices();
        let changed = call("interact_window", action("invoke", json!([id("100")])));
        let pending = turn.interact(&changed);
        tokio::pin!(pending);
        tokio::select! {
            result = &mut pending => panic!("Missing preview. {result:?}"),
            changed = notices.changed() => changed.unwrap(),
        }
        let code = notices.borrow().as_ref().unwrap().code;
        use windows_sys::{
            Win32::UI::WindowsAndMessaging::{GetDlgItem, SetWindowTextW},
            core::w,
        };
        unsafe {
            let button = GetDlgItem(fixture.identity.window().unwrap(), 100);
            assert_ne!(SetWindowTextW(button, w!("Different action")), 0);
        }
        assert!(permissions.decide(code, true));
        assert!(pending.await.unwrap().starts_with("Interaction unverified"));
        assert_eq!(fixture.counter(), 4);
    }
    let stale = action("invoke", json!([id("100")]));
    session
        .refs
        .lock()
        .unwrap()
        .elements
        .iter_mut()
        .find(|(alias, _)| alias == id("100").as_str().unwrap())
        .unwrap()
        .1
        .runtime
        .push(-1);
    assert!(matches!(
        turn.request_action(&call("interact_window", stale.clone()))
            .await,
        Err(ToolError::StaleTarget)
    ));
    assert_eq!(
        turn.interact(&call("interact_window", stale))
            .await
            .unwrap_err(),
        STALE_ACTION
    );
    let expand = call("interact_window", action("expand", json!([id("100")])));
    let (tree, op, _) = turn.inspect_after_action(&expand).await.unwrap();
    assert_eq!(op, "expand");
    assert_eq!(tree["window_id"], "window-1");
    assert!(
        tree["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["name"] == "Second card")
    );
}

#[cfg(feature = "desktop")]
#[test]
fn pilot_fresh_path_preserves_runtime_and_bounds_and_rejects_ambiguity() {
    let mut entry = Location {
        path: vec![1],
        runtime: vec![42],
    };
    let mut refs = References::default();
    let candidate = Element {
        window: "window-1".into(),
        grant: "grant".into(),
        path: vec![3],
        runtime: vec![42],
    };
    let nodes = [json!({"name":"Open","element_id":"ui-1","enabled":true,"bounds":[1,2,3,4]})];
    let rect = Some(&[1, 2, 3, 4]);
    refs.remember(
        "ui-1".into(),
        Element {
            runtime: vec![49],
            ..candidate.clone()
        },
    );
    assert!(entry.refresh_path(&refs, &nodes, rect).is_err());
    refs.elements.clear();
    refs.remember("ui-1".into(), candidate.clone());
    assert!(
        entry
            .refresh_path(&refs, &nodes, Some(&[2, 2, 3, 4]))
            .is_err()
    );
    assert_eq!(entry.path, vec![1]);
    entry.refresh_path(&refs, &nodes, rect).unwrap();
    assert_eq!(entry.path, vec![3]);
    refs.remember("ui-2".into(), candidate);
    assert!(entry.refresh_path(&refs, &nodes, rect).is_err());
}
