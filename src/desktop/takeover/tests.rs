use super::*;
use crate::{
    Action, Args,
    agent::{WindowsAccess, application_ui::Session, visual::TEST_DESKTOP},
    chatgpt::{FunctionCall, NAMESPACE},
    desktop::{Dialog, Input, TaskManager},
};
use clap::Parser;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

#[test]
fn desktop_control_cli_prerequisites_are_mandatory_and_vision_is_independent() {
    for args in [
        vec!["jarvis", "gui", "--allow-ui-control"],
        vec![
            "jarvis",
            "gui",
            "--allow-ui-inspection",
            "--allow-ui-control",
        ],
        vec![
            "jarvis",
            "gui",
            "--allow-system-details",
            "--allow-ui-control",
        ],
    ] {
        assert!(Args::try_parse_from(args).is_err());
    }
    for control in [false, true] {
        let mut args = vec![
            "jarvis",
            "gui",
            "--allow-system-details",
            "--allow-ui-inspection",
        ];
        if control {
            args.push("--allow-ui-control");
        }
        let Some(Action::Gui {
            allow_ui_control,
            allow_window_vision,
            ..
        }) = Args::try_parse_from(args).unwrap().action
        else {
            panic!("missing GUI")
        };
        assert_eq!(allow_ui_control, control);
        assert!(!allow_window_vision);
    }
}

fn call(name: &str, args: Value) -> FunctionCall {
    FunctionCall {
        id: name.to_owned(),
        name: name.to_owned(),
        namespace: Some(NAMESPACE.into()),
        arguments: args.to_string(),
    }
}

// The actual GUI dialog, permission tickets, native worker and UIA readback.
// Only the owner's decision and physical-input source are simulated.
#[test]
fn gui_desktop_control_exact_approval_to_owned_window_and_takeover() {
    let _desktop = TEST_DESKTOP.lock().unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(Duration::from_secs(20), owned_sequence())
                .await
                .unwrap();
        });
}

async fn owned_sequence() {
    let (manager, _worker) = TaskManager::new();
    let broker = manager.permissions();
    assert!(broker.begin_gui_ui(true, false, Default::default()));
    assert!(!broker.documents_enabled());
    let control = broker.gui_control().unwrap();
    let session = Session::new(WindowsAccess::Detailed);
    let _fixture = session.owned_vision_window();
    let mut turn = session.turn(broker, 16384, 6).unwrap();
    let mut notices = broker.notices();
    let (tx, mut events) = mpsc::unbounded_channel();
    let view: View = Arc::new(move |e| tx.send(e).unwrap());
    let mut dialog = Dialog::default();
    let approve = async |action: bool,
                         allow: bool,
                         dialog: &mut Dialog,
                         events: &mut mpsc::UnboundedReceiver<Event>,
                         notices: &mut tokio::sync::watch::Receiver<
        Option<crate::permissions::ApprovalNotice>,
    >| {
        loop {
            notices.changed().await.unwrap();
            if notices.borrow().is_some() {
                break;
            }
        }
        let notice = notices.borrow().clone().unwrap();
        assert_eq!(broker.desktop_pending(notice.code), Some(action));
        assert!(!broker.guide_pending(notice.code));
        if action {
            assert!(
                !broker.decide(notice.code, true),
                "disarmed decision must be rejected"
            );
        }
        let code = notice.code;
        dialog.present(&manager, &view, Some(notice), false, None);
        let (id, preview) = loop {
            if let Event::DesktopApproval {
                id,
                preview,
                action: kind,
                ..
            } = events.recv().await.unwrap()
            {
                assert_eq!(kind, action);
                break (id, preview);
            }
        };
        assert!(preview.contains("window-1"));
        assert!(preview.contains(if action { "2. invoke" } else { "ChatGPT" }));
        assert!(!dialog.decide("other-window", true, broker, &view));
        let Input::Decide { id, allow } =
            serde_json::from_value(json!({"kind":"decide","id":id,"allow":allow})).unwrap()
        else {
            unreachable!()
        };
        assert!(dialog.decide(&id, allow, broker, &view));
        assert!(!dialog.decide(&id, true, broker, &view));
        assert_eq!(broker.desktop_pending(code), None);
    };
    let inspect = call(
        "inspect_window",
        json!({"window_id":"window-1","max_nodes":64,"max_bytes":16384}),
    );
    let (tree, ()) = tokio::join!(
        turn.call(&inspect),
        approve(false, true, &mut dialog, &mut events, &mut notices)
    );
    let id = |key: &str| {
        tree["output"]["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["automation_id"] == key)
            .unwrap()["element_id"]
            .clone()
    };
    let invoke = call(
        "interact_window",
        json!({"action":"invoke","window_id":"window-1","element_ids":[id("100"),id("100")],"verify_element_id":id("104"),"expected_name":"Practice button activations: 2","value":null}),
    );
    assert!(!control.armed());
    control.simulated.store(true, Ordering::Release);
    let (receipt, ()) = tokio::join!(
        turn.interact(&invoke),
        approve(true, true, &mut dialog, &mut events, &mut notices)
    );
    assert!(receipt.unwrap().starts_with("Verified display change"));
    assert_eq!(control.latch.count(), 2);
    control.progress("Remaining: select.");
    control.report(&view, false);
    let mut partial = false;
    while let Ok(e) = events.try_recv() {
        if let Event::DesktopStatus { state, message } = e
            && message.contains("Remaining: select")
        {
            assert_ne!(
                state, "verified",
                "a verified prefix is not the full workflow"
            );
            partial = true;
        }
    }
    assert!(partial);
    control.latch.trip();
    assert!(!control.dispatch(|| true));
    broker.cancel_ui_turn();
    assert!(!control.arm());
    control.finish(&view);
    assert!(control.guard.lock().unwrap().is_none());
    let mut paused = false;
    while let Ok(e) = events.try_recv() {
        if let Event::DesktopStatus {
            state: "paused",
            message,
        } = e
        {
            assert!(
                message.contains("2 commands covered")
                    && message.contains("select")
                    && !message.contains("activations")
            );
            paused = true;
        }
    }
    assert!(paused);
    broker.end_guidance(false);
    assert!(broker.begin_gui_ui(true, false, Default::default()));
    assert!(!broker.gui_control().unwrap().armed());
    assert!(broker.application_ui_lease("window-1").is_none());
    assert!(turn.check().is_err());
    broker.end_guidance(false);
}

#[test]
fn takeover_blocks_next_dispatch_even_before_a_slow_call_retires() {
    let mut samples = Vec::new();
    for _ in 0..12 {
        let latch = Arc::new(Latch::default());
        let running = latch.clone();
        let (start, started) = std::sync::mpsc::channel();
        let (finish, release) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            assert!(running.dispatch());
            start.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(3)).unwrap();
            assert!(!running.dispatch());
        });
        started.recv_timeout(Duration::from_secs(3)).unwrap();
        let now = Instant::now();
        latch.trip();
        let stopped = now.elapsed().as_nanos();
        assert!(!latch.dispatch());
        let blocked = now.elapsed().as_nanos();
        assert!(!worker.is_finished());
        finish.send(()).unwrap();
        worker.join().unwrap();
        samples.push((stopped, blocked, now.elapsed().as_nanos()));
        assert_eq!(latch.count(), 1);
    }
    eprintln!("Simulated trip, next dispatch rejected, released worker joined (ns): {samples:?}");
}

#[test]
fn takeover_latches_before_first_command_and_during_waits_without_replay() {
    for reason in [TAKEN, LOST, CANCELLED] {
        for committed in [false, true] {
            let control = Control::new(Default::default());
            control.simulated.store(true, Ordering::Release);
            assert!(control.waiting());
            assert!(control.arm());
            assert!(!control.dispatch(|| false), "lease lost while arming");
            if committed {
                assert!(control.dispatch(|| true));
            }
            control.latch.stop(reason);
            control.latch.fail();
            assert!(!control.dispatch(|| true));
            assert!(!control.arm());
            assert_eq!(control.latch.word.load(Ordering::Acquire) & MASK, reason);
            let (tx, mut rx) = mpsc::unbounded_channel();
            let view: View = Arc::new(move |e| tx.send(e).unwrap());
            control.finish(&view);
            let Event::DesktopStatus { message, .. } = rx.try_recv().unwrap() else {
                panic!()
            };
            assert_eq!(message.contains("without confirmed effect"), committed);
        }
    }
}

#[test]
fn main_desktop_scope_rejects_browser_guide_and_capture_escalation() {
    let broker = crate::permissions::Permissions::default();
    let begin = || broker.begin_gui_ui(true, true, Default::default());
    assert!(broker.desktop_web(true, false));
    assert!(!begin());
    assert!(broker.desktop_web(false, false));
    assert!(broker.begin_guidance(true));
    assert!(broker.window_vision_enabled());
    assert!(!broker.ui_control_enabled());
    assert!(!begin());
    assert!(broker.gui_control().is_none());
    broker.end_guidance(false);
    assert!(broker.begin_gui_ui(false, false, Default::default()));
    assert!(!broker.ui_control_enabled());
    assert!(!broker.window_vision_enabled());
    assert!(!broker.begin_guidance(false));
    assert!(!broker.desktop_web(true, false));
    broker.end_guidance(false);
    broker.enable();
    broker.enable_browser();
    assert!(!begin());
}
