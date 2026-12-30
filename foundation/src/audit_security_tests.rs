use super::*;

fn details(event: &SecurityEvent) -> serde_json::Value {
    serde_json::from_str(&event.details_json()).unwrap()
}

#[test]
fn login_success_is_self_caused_and_carries_no_reason() {
    let e = SecurityEvent::login_success("u1", "sari", Some("term-9"));
    assert_eq!(e.action, SECURITY_ACTION_LOGIN);
    assert_eq!(e.outcome, "success");
    assert_eq!(e.reason, None);
    assert_eq!(e.subject_id, None);
    assert_eq!(e.target_ref(), "u1");
    let d = details(&e);
    assert_eq!(d["username"], "sari");
    assert_eq!(d["device_id"], "term-9");
    assert!(d.get("reason").is_none(), "success has no classifier");
    assert_eq!(d.as_object().unwrap().len(), 2);
}

#[test]
fn login_failed_unknown_user_falls_back_to_system_and_targets_username() {
    let e =
        SecurityEvent::login_failed("ghost", SECURITY_REASON_UNKNOWN_USER, None, Some("term-9"));
    assert_eq!(e.user_id, SYSTEM_ACTOR);
    assert_eq!(e.action, SECURITY_ACTION_LOGIN_FAILED);
    assert_eq!(e.outcome, "failure");
    // Brute-force grouping: target is the attempted name, not "system".
    assert_eq!(e.target_ref(), "ghost");
    let d = details(&e);
    assert_eq!(d["reason"], "unknown_user");
    assert_eq!(d["device_id"], "term-9");
}

#[test]
fn login_failed_known_user_keeps_account_and_omits_absent_device() {
    let e =
        SecurityEvent::login_failed("sari", SECURITY_REASON_BAD_PIN, Some("u1"), None::<String>);
    assert_eq!(e.user_id, "u1");
    assert_eq!(e.target_ref(), "u1");
    let d = details(&e);
    assert_eq!(d["reason"], "wrong_pin");
    assert!(d.get("device_id").is_none());
    assert_eq!(d.as_object().unwrap().len(), 2);
}

#[test]
fn logout_and_org_switch_record_actor_and_subject() {
    let out = SecurityEvent::logout("u1", "sari", None::<String>);
    assert_eq!(out.action, SECURITY_ACTION_LOGOUT);
    assert_eq!(out.outcome, "success");
    assert_eq!(out.target_ref(), "u1");

    let sw = SecurityEvent::org_switch("u1", "sari", Some("term-9"), "org-2");
    assert_eq!(sw.action, SECURITY_ACTION_ORG_SWITCH);
    assert_eq!(sw.user_id, "u1", "actor lands in user_id");
    assert_eq!(sw.subject_id.as_deref(), Some("org-2"));
    assert_eq!(sw.target_ref(), "org-2", "entered org is the target");
    assert_eq!(sw.reason, None);
}

#[test]
fn staff_change_separates_actor_from_subject() {
    let e = SecurityEvent::staff_change(
        "admin-1",
        "u2",
        "budi",
        SECURITY_ACTION_USER_UPDATE,
        SECURITY_REASON_PIN_ROTATED,
    );
    assert_eq!(e.user_id, "admin-1");
    assert_eq!(e.username, "budi", "subject username, not the admin's");
    assert_eq!(e.subject_id.as_deref(), Some("u2"));
    assert_eq!(e.target_ref(), "u2");
    assert_eq!(e.device_id, None);
    assert_eq!(details(&e)["reason"], "pin_rotated");
}

#[test]
fn impersonate_start_and_stop_are_distinct_operator_events() {
    let start = SecurityEvent::impersonate_start("op-1", "support", "u2", "budi", Some("t1"));
    let stop = SecurityEvent::impersonate_stop("op-1", "support", "u2", "budi", None::<String>);
    assert_eq!(start.action, SECURITY_ACTION_IMPERSONATE_START);
    assert_eq!(stop.action, SECURITY_ACTION_IMPERSONATE_STOP);
    assert_ne!(start.action, stop.action);
    for e in [&start, &stop] {
        assert_eq!(e.user_id, "op-1");
        assert_eq!(e.username, "support", "actor name, not subject name");
        assert_eq!(e.target_ref(), "u2");
        assert_eq!(e.outcome, "success");
        assert_eq!(e.reason, None);
    }
    assert_eq!(start.device_id.as_deref(), Some("t1"));
    assert_eq!(stop.device_id, None);
}

#[test]
fn lan_peer_event_names_actor_as_username_and_key_as_subject() {
    let e = SecurityEvent::lan_peer(
        SYSTEM_ACTOR,
        SECURITY_ACTION_LAN_PEER_PIN_MISMATCH,
        "failure",
        "ab12cd",
        Some("192.168.1.50:9100"),
    );
    assert_eq!(e.username, SYSTEM_ACTOR);
    assert_eq!(e.user_id, SYSTEM_ACTOR);
    assert_eq!(e.outcome, "failure", "refused peer stays a failure row");
    assert_eq!(e.target_ref(), "ab12cd", "subject wins over system actor");
    assert_eq!(e.device_id.as_deref(), Some("192.168.1.50:9100"));
    assert!(details(&e).get("reason").is_none());
}

#[test]
fn every_constructor_action_is_in_the_readable_allow_list() {
    let events = [
        SecurityEvent::login_success("u", "n", None::<String>),
        SecurityEvent::login_failed("n", SECURITY_REASON_RATE_LIMITED, None, None::<String>),
        SecurityEvent::logout("u", "n", None::<String>),
        SecurityEvent::staff_change(
            "a",
            "s",
            "n",
            SECURITY_ACTION_USER_CREATE,
            SECURITY_REASON_ACCOUNT_CREATED,
        ),
        SecurityEvent::staff_change(
            "a",
            "s",
            "n",
            SECURITY_ACTION_USER_UPDATE,
            SECURITY_REASON_PROFILE_CHANGED,
        ),
        SecurityEvent::impersonate_start("a", "n", "s", "m", None::<String>),
        SecurityEvent::impersonate_stop("a", "n", "s", "m", None::<String>),
        SecurityEvent::org_switch("u", "n", None::<String>, "org"),
        SecurityEvent::lan_peer(
            "a",
            SECURITY_ACTION_LAN_PEER_FIRST_SEEN,
            "success",
            "k",
            None::<String>,
        ),
        SecurityEvent::lan_peer(
            "a",
            SECURITY_ACTION_LAN_PEER_APPROVED,
            "success",
            "k",
            None::<String>,
        ),
        SecurityEvent::lan_peer(
            "a",
            SECURITY_ACTION_LAN_PEER_REJECTED,
            "success",
            "k",
            None::<String>,
        ),
        SecurityEvent::lan_peer(
            "a",
            SECURITY_ACTION_LAN_PEER_PIN_MISMATCH,
            "failure",
            "k",
            None::<String>,
        ),
    ];
    for e in &events {
        assert!(
            SECURITY_ACTIONS.contains(&e.action),
            "{} written but never readable",
            e.action
        );
    }
    assert_eq!(SECURITY_ACTIONS.len(), 13);
    assert!(SECURITY_ACTIONS.contains(&SECURITY_ACTION_LOCAL_API_LAN));
    let unique: std::collections::HashSet<_> = SECURITY_ACTIONS.iter().collect();
    assert_eq!(unique.len(), SECURITY_ACTIONS.len(), "no duplicate actions");
}

#[test]
fn details_json_escapes_username_and_never_invents_keys() {
    let e = SecurityEvent::login_failed(
        "a\"b\\c\nd",
        SECURITY_REASON_INACTIVE,
        Some("u1"),
        None::<String>,
    );
    let d = details(&e);
    assert_eq!(d["username"], "a\"b\\c\nd");
    assert_eq!(d["reason"], "account_inactive");
    assert_eq!(d.as_object().unwrap().len(), 2);
}
