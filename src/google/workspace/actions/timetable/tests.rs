use super::*;
use crate::google::fixture::Fixture;

fn broker() -> Permissions {
    let permissions = Permissions::default();
    permissions.enable();
    permissions.enable_google();
    permissions.enable_google_writes();
    permissions
}

#[test]
fn timetable_duplicate_overlap_and_revision_are_distinct() {
    let input = sheet();
    let schedule = input.plan().unwrap();
    let mut entry = schedule.rows[0].body.clone();
    entry["status"] = json!("confirmed");
    let check =
        |item: &Value| classify(&schedule, std::slice::from_ref(item), &input.zone).unwrap();
    let exact = check(&entry);
    assert!(
        exact.skipped[0]
            .as_ref()
            .unwrap()
            .contains("Already exists")
    );
    assert!(exact.revisions.is_empty());
    entry["location"] = json!("205");
    let changed = check(&entry);
    assert_eq!(changed.revisions.len(), 1);
    assert!(
        changed.skipped[0]
            .as_ref()
            .unwrap()
            .contains("Different room")
    );
    entry["summary"] = json!("Other work");
    assert!(
        check(&entry).skipped[0]
            .as_ref()
            .unwrap()
            .contains("Overlaps")
    );
    entry["start"]["dateTime"] = json!("2027-01-05T12:00:00+04:00");
    entry["end"]["dateTime"] = json!("2027-01-05T13:00:00+04:00");
    assert!(check(&entry).skipped[0].is_none());
    assert_eq!(check(&entry).revisions.len(), 1);
}

#[test]
fn timetable_exclusions_and_term_end_bound_the_recurrence() {
    let mut input = sheet();
    input.end = "2027-01-26".into();
    input.classes[0].exclusions = vec!["2027-01-12".into(), "2027-01-26".into()];
    let schedule = input.plan().unwrap();
    assert_eq!(
        schedule.rows[0].body["recurrence"][1],
        "EXDATE;TZID=Asia/Dubai:20270112T090000,20270126T090000"
    );
    assert_eq!(schedule.rows[0].times.len(), 2);
    input.classes[0].exclusions.push("2027-01-27".into());
    assert!(input.plan().is_err());
    input.calendar = "../unauthorized".into();
    assert!(input.plan().is_err());
    assert!(extract(r#"{"classes":[{"subject":"X","day":2,"start":"09:00","end":"11:00","room":null,"week":"every","uncertain":false,"calendar":"other"}]}"#).is_err());
    assert!(extract(r#"{"classes":[{"subject":"X","day":2,"start":"25:00","end":"11:00","room":null,"week":"every","uncertain":false}]}"#).is_err());
    assert_eq!(extract(r#"{"classes":[{"subject":"X","day":2,"start":"","end":"11:00","room":null,"week":null,"uncertain":false}]}"#).unwrap()[0]["uncertain"],true);
}

#[tokio::test]
async fn timetable_rejects_insufficient_scope_before_any_read() {
    let f = Fixture::new();
    let permissions = broker();
    assert_eq!(
        sheet()
            .run(&mut f.turn(&permissions), true)
            .await
            .unwrap_err()
            .0,
        SCOPE.0
    );
    assert_eq!(f.calls(), 0);
}

#[tokio::test]
async fn timetable_denial_revocation_changed_account_and_stale_state_stop_before_post() {
    for condition in [
        "read denied",
        "write denied",
        "revoked",
        "changed account",
        "stale",
        "incomplete",
    ] {
        let f = Fixture::new();
        f.writable();
        let permissions = broker();
        let mut turn = f.turn(&permissions);
        let vault = f.turn(&permissions).vault.unwrap();
        let input = sheet();
        let mut notices = permissions.notices();
        let approvals = async {
            let mut seen = 0;
            loop {
                notices.changed().await.unwrap();
                let Some(n) = notices.borrow_and_update().clone() else {
                    continue;
                };
                seen += 1;
                if seen == 1 {
                    assert!(!n.multiline);
                    if condition == "read denied" {
                        assert!(permissions.decide(n.code, false));
                        return;
                    }
                    f.reply(200,json!({"accessRole":if condition=="incomplete" {"reader"} else {"owner"},"items":[]}));
                    assert!(permissions.decide(n.code, true));
                    if condition == "incomplete" {
                        return;
                    }
                    continue;
                }
                assert!(n.multiline);
                if condition == "changed account" {
                    let lock = vault.lock().unwrap();
                    let mut state: State = lock.load_value().unwrap();
                    state.change_fixture_connection(false);
                    lock.save_value(&state).unwrap();
                }
                if condition == "stale" {
                    let mut item = input.plan().unwrap().rows.remove(0).body;
                    item["status"] = json!("confirmed");
                    f.reply(200, json!({"accessRole":"owner","items":[item]}));
                }
                assert!(permissions.decide(n.code, condition != "write denied"));
                if condition == "revoked" {
                    permissions.revoke(None);
                }
                return;
            }
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(4), async {
            tokio::join!(input.run(&mut turn, true), approvals)
        })
        .await
        .unwrap();
        assert!(result.is_err(), "{condition}");
        assert_eq!(
            f.calls(),
            match condition {
                "read denied" => 0,
                "stale" => 2,
                _ => 1,
            }
        );
        assert!(
            !f.endpoints()
                .iter()
                .any(|e| matches!(e, Endpoint::EventWrite(..)))
        );
    }
}

#[tokio::test]
async fn timetable_session_read_is_separate_from_the_exact_write_decision() {
    use crate::permissions::WorkspaceAccess;
    let f = Fixture::new();
    f.writable();
    let permissions = broker();
    let mut turn = f.turn(&permissions);
    let mut notices = permissions.notices();
    let approve = async {
        notices.changed().await.unwrap();
        let notice = notices.borrow_and_update().clone().unwrap();
        assert!(permissions.decide(notice.code, true));
    };
    let (grant, ()) = tokio::join!(
        permissions.approve_google_preview("Calendar policy".into()),
        approve
    );
    let grant = grant.unwrap();
    assert!(permissions.install_workspace_policy(
        turn.epoch,
        WorkspaceScope::Calendar,
        "fixture-connection",
        WorkspaceAccess::Session,
        None,
        Some(&grant)
    ));
    drop(grant);
    f.reply(200, json!({"accessRole":"owner","items":[]}));
    let input = sheet();
    let approval = async {
        loop {
            notices.changed().await.unwrap();
            let Some(n) = notices.borrow_and_update().clone() else {
                continue;
            };
            assert!(n.multiline && n.summary.starts_with("Timetable · "));
            assert!(permissions.decide(n.code, false));
            return;
        }
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(4), async {
        tokio::join!(input.run(&mut turn, true), approval)
    })
    .await
    .unwrap();
    assert_eq!(result.unwrap_err().0, DENIED.0);
    assert_eq!(f.calls(), 1);
}

#[tokio::test]
async fn timetable_duplicate_import_skips_without_write_approval() {
    let permissions = broker();
    let f = Fixture::new();
    f.writable();
    let mut turn = f.turn(&permissions);
    let input = sheet();
    let mut item = input.plan().unwrap().rows.remove(0).body;
    item["status"] = json!("confirmed");
    f.reply(200, json!({"accessRole":"owner","items":[item]}));
    let mut notices = permissions.notices();
    let approval = async {
        notices.changed().await.unwrap();
        let n = notices.borrow_and_update().clone().unwrap();
        assert!(!n.multiline);
        assert!(permissions.decide(n.code, true));
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(4), async {
        tokio::join!(input.run(&mut turn, true), approval)
    })
    .await
    .unwrap();
    let report = result.unwrap();
    assert_eq!(report["planned"], 0);
    assert_eq!(report["skipped"].as_array().unwrap().len(), 1);
    assert!(report["row_findings"][0].is_string());
    assert_eq!(f.calls(), 1);
}

#[tokio::test]
async fn timetable_partial_writes_stop_and_keep_verified_receipts() {
    for outcome in ["rejected", "uncertain", "mismatch", "changed", "cancel"] {
        let f = Fixture::new();
        f.writable();
        let permissions = broker();
        let mut turn = f.turn(&permissions);
        let transition = turn.transition.clone();
        let mock = turn.transport.mock.as_ref().unwrap().clone();
        let mut input = sheet();
        for day in [3, 4] {
            let mut class = input.classes[0].clone();
            class.day = Some(day);
            input.classes.push(class);
        }
        let mut notices = permissions.notices();
        let approvals = async {
            loop {
                notices.changed().await.unwrap();
                let Some(n) = notices.borrow_and_update().clone() else {
                    continue;
                };
                if !n.multiline {
                    f.reply(200, json!({"accessRole":"owner","items":[]}));
                    assert!(permissions.decide(n.code, true));
                    continue;
                }
                let ids: Vec<_> = n
                    .summary
                    .lines()
                    .filter_map(|line| line.strip_prefix("Event ID: "))
                    .collect();
                assert_eq!(ids.len(), 3);
                let mut rows = input.plan().unwrap().rows;
                for (row, id) in rows.iter_mut().zip(ids) {
                    row.body["id"] = json!(id);
                    row.body["status"] = json!("confirmed");
                }
                f.reply(200, json!({"accessRole":"owner","items":[]}));
                f.reply(200, rows[0].body.clone());
                f.reply(200, rows[0].body.clone());
                if outcome == "changed" {
                    f.reply(200, json!({"accessRole":"owner","items":[rows[1].body]}));
                    assert!(permissions.decide(n.code, true));
                    return;
                }
                f.reply(200, json!({"accessRole":"owner","items":[]}));
                match outcome {
                    "rejected" => f.reply(403, json!({})),
                    "cancel" => f.reply(200, rows[1].body.clone()),
                    "uncertain" => f.reply(503, json!({})),
                    _ => {
                        f.reply(200, rows[1].body.clone());
                        rows[1].body["reminders"]["overrides"][0]["minutes"] = json!(5);
                        f.reply(200, rows[1].body.clone());
                    }
                }
                assert!(permissions.decide(n.code, true));
                if outcome == "cancel" {
                    // Arm each barrier before releasing the previous request.
                    let mut previous: Option<tokio::sync::oneshot::Sender<()>> = None;
                    loop {
                        let (dispatched, observed) = tokio::sync::oneshot::channel();
                        let (resume, wait) = tokio::sync::oneshot::channel();
                        mock.borrow_mut().pause_after_dispatch = Some((dispatched, wait));
                        if let Some(sender) = previous.take() {
                            sender.send(()).unwrap();
                        }
                        observed.await.unwrap();
                        if f.endpoints()
                            .iter()
                            .filter(|e| matches!(e, Endpoint::EventWrite(..)))
                            .count()
                            == 2
                        {
                            assert!(transition.cancel());
                            resume.send(()).unwrap();
                            break;
                        }
                        previous = Some(resume);
                    }
                }
                return;
            }
        };
        let (report, ()) = tokio::time::timeout(Duration::from_secs(4), async {
            tokio::join!(input.run(&mut turn, true), approvals)
        })
        .await
        .unwrap();
        let result = report.unwrap();
        assert_eq!(result["created"].as_array().unwrap().len(), 1);
        if outcome == "changed" {
            assert_eq!(result["skipped"].as_array().unwrap().len(), 2);
            assert_eq!(f.calls(), 5);
            continue;
        }
        assert_eq!(result["skipped"].as_array().unwrap().len(), 1);
        assert_eq!(
            result[if outcome == "rejected" {
                "failed"
            } else {
                "uncertain"
            }]
            .as_array()
            .unwrap()
            .len(),
            1
        );
        assert_eq!(
            f.endpoints()
                .iter()
                .filter(|e| matches!(e, Endpoint::EventWrite(..)))
                .count(),
            2
        );
        let state: State = turn.vault.as_ref().unwrap().load_value().unwrap();
        let receipt = state.receipt.unwrap();
        assert_eq!(receipt.verified.len(), 1);
        if outcome != "rejected" {
            assert!(receipt.outcome.is_none());
            assert_eq!(input.run(&mut turn, true).await.unwrap_err().0, UNCERTAIN.0);
        }
    }
}

#[tokio::test]
async fn batch_approval_rechecks_state_and_verifies_readback() {
    let permissions = Permissions::default();
    permissions.enable();
    permissions.enable_google();
    permissions.enable_google_writes();
    let f = Fixture::new();
    f.writable();
    let input = sheet();
    let mut turn = f.turn(&permissions);
    let mut notices = permissions.notices();
    let approvals = async {
        for i in 0..2 {
            loop {
                notices.changed().await.unwrap();
                let notice = notices.borrow_and_update().clone();
                let Some(n) = notice else { continue };
                if i == 0 {
                    assert!(!n.multiline);
                    f.reply(200, json!({"accessRole":"owner","items":[]}));
                } else {
                    assert!(
                        n.multiline
                            && n.summary.contains("Physics Lab")
                            && n.summary.contains("08:30")
                    );
                    let id = n
                        .summary
                        .lines()
                        .find_map(|s| s.strip_prefix("Event ID: "))
                        .unwrap();
                    let mut event = input.plan().unwrap().rows.remove(0).body;
                    event["id"] = json!(id);
                    event["status"] = json!("confirmed");
                    f.reply(200, json!({"accessRole":"owner","items":[]}));
                    f.reply(200, event.clone());
                    f.reply(200, event);
                }
                assert!(permissions.decide(n.code, true));
                break;
            }
        }
    };
    let (report, ()) = tokio::time::timeout(Duration::from_secs(4), async {
        tokio::join!(input.run(&mut turn, true), approvals)
    })
    .await
    .unwrap();
    assert_eq!(report.unwrap()["created"].as_array().unwrap().len(), 1);
    assert_eq!(f.calls(), 4);
}

fn sheet() -> Sheet {
    serde_json::from_value(json!({
        "calendar":"primary","zone":"Asia/Dubai","start":"2027-01-04","end":"2027-01-31",
        "pattern":"weekly","anchor":null,"reminder":30,"classes":[{
            "subject":"Physics Lab","day":2,"start":"09:00","end":"11:00","room":"204",
            "week":"every","uncertain":false,"exclusions":[],"reminder":null
        }]
    }))
    .unwrap()
}

#[test]
fn physics_lab_reminder_and_term_boundary() {
    let plan = sheet().plan().unwrap();
    let row = &plan.rows[0];
    assert_eq!(row.times.len(), 4);
    assert_eq!(row.times[3].date, "2027-01-26");
    assert_eq!(row.reminder_at, "08:30");
    assert_eq!(row.body["location"], "204");
    assert_eq!(row.body["reminders"]["overrides"][0]["minutes"], 30);
    assert_eq!(
        row.body["recurrence"][0],
        "RRULE:FREQ=WEEKLY;INTERVAL=1;COUNT=4"
    );
    assert_eq!(row.body["visibility"], "private");
    assert!(row.body.get("attendees").is_none());
}

#[test]
fn alternating_anchor_exclusions_and_overrides() {
    let mut input = sheet();
    input.pattern = Pattern::Alternating;
    input.classes[0].week = Some(Week::A);
    assert!(input.plan().is_err());
    input.anchor = Some("2027-01-04".into());
    input.classes[0].reminder = Some(10);
    input.classes[0].exclusions = vec!["2027-01-19".into()];
    let plan = input.plan().unwrap();
    assert_eq!(plan.rows[0].times.len(), 1);
    assert_eq!(plan.rows[0].reminder_at, "08:50");
    assert!(plan.rows[0].body.get("recurrence").is_none());
    input.classes[0].week = Some(Week::B);
    assert!(input.plan().is_err());
    input.classes[0].exclusions.clear();
    assert_eq!(input.plan().unwrap().rows[0].times[0].date, "2027-01-12");
}

#[test]
fn incomplete_invalid_and_ambiguous_timetables_fail_closed() {
    let mut input = sheet();
    input.classes[0].uncertain = true;
    assert!(input.plan().is_err());
    input.classes[0].uncertain = false;
    input.classes[0].day = None;
    assert!(input.plan().is_err());
    input.classes[0].day = Some(2);
    input.end.clear();
    assert!(input.plan().is_err());
    input.end = "2027-01-31".into();
    input.classes.push(input.classes[0].clone());
    assert!(input.plan().is_err());
    input.classes.pop();
    input.zone = "Not/AZone".into();
    assert!(input.plan().is_err());
    input.zone = "America/New_York".into();
    input.start = "2027-03-01".into();
    input.end = "2027-03-31".into();
    input.classes[0].day = Some(7);
    input.classes[0].start = "02:30".into();
    assert!(input.plan().is_err());
    for raw in [
        r#"{"classes":[]}"#,
        r#"{"classes":[],"action":"write"}"#,
        "not json",
    ] {
        assert!(extract(raw).is_err());
    }
}
