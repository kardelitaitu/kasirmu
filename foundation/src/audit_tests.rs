use super::*;

#[test]
fn audit_entry_new_generates_id_and_timestamp() {
    let entry = AuditEntry::new(
        "user-1",
        "sale.void",
        Some("sale"),
        Some("sale-abc"),
        Some(r#"{"reason": "customer request"}"#),
        "success",
    );
    assert_ne!(entry.id, "");
    assert_eq!(entry.user_id, "user-1");
    assert_eq!(entry.action, "sale.void");
    assert_eq!(entry.target_type.as_deref(), Some("sale"));
    assert_eq!(entry.target_id.as_deref(), Some("sale-abc"));
    assert_eq!(entry.details, r#"{"reason": "customer request"}"#);
    assert_eq!(entry.outcome, "success");
    assert_ne!(entry.created_at, "");
}

#[test]
fn audit_entry_system_action() {
    let entry = AuditEntry::new(
        "",
        "system.backup",
        None::<String>,
        None::<String>,
        None::<String>,
        "success",
    );
    assert_eq!(entry.user_id, "");
    assert!(entry.target_type.is_none());
    assert!(entry.target_id.is_none());
    assert_eq!(entry.details, "{}");
}

#[test]
fn audit_entry_failure_outcome() {
    let entry = AuditEntry::new(
        "user-2",
        "login",
        None::<String>,
        None::<String>,
        Some(r#"{"reason": "invalid PIN"}"#),
        "failure",
    );
    assert_eq!(entry.action, "login");
    assert_eq!(entry.outcome, "failure");
}

#[test]
fn audit_entry_generates_uuid() {
    let entry = AuditEntry::new(
        "u1",
        "test",
        None::<String>,
        None::<String>,
        None::<String>,
        "success",
    );
    assert_ne!(entry.id, "");
    assert_eq!(entry.id.len(), 36); // UUID v4 format
    assert_eq!(entry.id.matches('-').count(), 4);
}

#[test]
fn audit_entry_generates_iso8601_timestamp() {
    let entry = AuditEntry::new(
        "u1",
        "test",
        None::<String>,
        None::<String>,
        None::<String>,
        "success",
    );
    assert_ne!(entry.created_at, "");
    assert!(entry.created_at.contains('T'), "expected ISO-8601 format");
    assert!(entry.created_at.ends_with('Z'), "expected UTC timezone");
}

#[test]
fn audit_entry_serde_roundtrip() {
    let entry = AuditEntry::new(
        "user-1",
        "sale.void",
        Some("sale"),
        Some("sale-abc"),
        Some(r#"{"reason": "customer request"}"#),
        "success",
    );
    let json = serde_json::to_string(&entry).unwrap();
    let back: AuditEntry = serde_json::from_str(&json).unwrap();
    assert_eq!(back.id, entry.id);
    assert_eq!(back.user_id, entry.user_id);
    assert_eq!(back.action, entry.action);
    assert_eq!(back.target_type, entry.target_type);
    assert_eq!(back.target_id, entry.target_id);
    assert_eq!(back.details, entry.details);
    assert_eq!(back.outcome, entry.outcome);
    assert_eq!(back.created_at, entry.created_at);
}

#[test]
fn audit_entry_serde_json_field_names() {
    let entry = AuditEntry::new(
        "u1",
        "login",
        None::<String>,
        None::<String>,
        None::<String>,
        "success",
    );
    let json = serde_json::to_value(&entry).unwrap();
    assert_eq!(json["user_id"], "u1");
    assert_eq!(json["action"], "login");
    assert_eq!(json["outcome"], "success");
    assert!(json.get("target_type").unwrap().is_null());
    assert!(json.get("target_id").unwrap().is_null());
}

#[test]
fn audit_entry_details_defaults_to_empty_json() {
    let entry = AuditEntry::new(
        "u1",
        "action",
        None::<String>,
        None::<String>,
        None::<String>,
        "ok",
    );
    assert_eq!(entry.details, "{}");
}

#[test]
fn audit_entry_details_custom_value() {
    let entry = AuditEntry::new(
        "u1",
        "action",
        None::<String>,
        None::<String>,
        Some("{\"key\":\"val\"}"),
        "ok",
    );
    assert_eq!(entry.details, "{\"key\":\"val\"}");
}

#[test]
fn audit_entry_empty_user_id() {
    let entry = AuditEntry::new(
        "",
        "system.backup",
        None::<String>,
        None::<String>,
        None::<String>,
        "success",
    );
    assert_eq!(entry.user_id, "");
}

#[test]
fn audit_entry_clone_eq() {
    let a = AuditEntry::new(
        "u1",
        "login",
        None::<String>,
        None::<String>,
        None::<String>,
        "success",
    );
    let b = a.clone();
    assert_eq!(a, b);
}

#[test]
fn audit_entry_debug_output() {
    let entry = AuditEntry::new(
        "u1",
        "test",
        None::<String>,
        None::<String>,
        None::<String>,
        "ok",
    );
    let debug = format!("{entry:?}");
    assert!(debug.contains("u1"));
    assert!(debug.contains("test"));
}

// ── AUD-06 sanitize_details ─────────────────────────────────────────

#[test]
fn sanitize_redacts_sensitive_keys_case_insensitively_and_nested() {
    let out = sanitize_details(
        r#"{"user":"u1","Password":"hunter2","nested":{"API_KEY":"k-123"},"items":[{"pin":"1234"},{"note":"ok"}]}"#,
    );
    assert!(!out.contains("hunter2"), "{out}");
    assert!(!out.contains("k-123"), "{out}");
    assert!(!out.contains("1234"), "{out}");
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["user"], "u1");
    assert_eq!(v["Password"], "[REDACTED]");
    assert_eq!(v["nested"]["API_KEY"], "[REDACTED]");
    assert_eq!(v["items"][0]["pin"], "[REDACTED]");
    assert_eq!(v["items"][1]["note"], "ok");
}

#[test]
fn sanitize_redacts_camel_case_and_compound_sensitive_keys() {
    // IPC/wire payloads commonly arrive camelCase; a redactor that only
    // knows snake_case leaks exactly the secrets it exists to hide.
    let out = sanitize_details(
        r#"{"accessToken":"a-secret","refreshToken":"r-secret","apiKey":"k-secret","clientSecret":"c-secret","privateKey":"p-secret","cardNumber":"4111111111111111","user_password":"u-secret","password_hash":"h-secret","newPin":"9876","session-token":"s-secret"}"#,
    );
    for secret in [
        "a-secret",
        "r-secret",
        "k-secret",
        "c-secret",
        "p-secret",
        "4111111111111111",
        "u-secret",
        "h-secret",
        "9876",
        "s-secret",
    ] {
        assert!(!out.contains(secret), "{secret} leaked in {out}");
    }
}

#[test]
fn sanitize_does_not_redact_keys_that_merely_contain_a_sensitive_substring() {
    let input = r#"{"shipping":"fast","pinned":true,"spinner":"off","secretary":"ann"}"#;
    assert_eq!(sanitize_details(input), input);
}

#[test]
fn sanitize_replaces_sensitive_values_of_any_json_type() {
    let out = sanitize_details(r#"{"token":12345,"secret":{"inner":"x"},"pin":[1,2,3]}"#);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["token"], "[REDACTED]");
    assert_eq!(v["secret"], "[REDACTED]");
    assert_eq!(v["pin"], "[REDACTED]");
}

#[test]
fn sanitize_returns_non_sensitive_json_verbatim() {
    let input = r#"{ "b": 1,  "a": [1, 2] }"#;
    assert_eq!(sanitize_details(input), input);
    assert_eq!(sanitize_details("plain text"), "plain text");
    assert_eq!(sanitize_details(""), "");
    assert_eq!(sanitize_details("123"), "123");
}

#[test]
fn sanitize_truncates_oversized_payloads_with_a_marker() {
    let exact = "x".repeat(4000);
    assert_eq!(sanitize_details(&exact), exact);
    let over = "x".repeat(4001);
    let out = sanitize_details(&over);
    assert!(out.ends_with("…[truncated]"), "{out:.80}");
    assert_eq!(out.chars().count(), 4000 + "…[truncated]".chars().count());
    // Truncation counts chars, not bytes: multibyte text is not cut mid-char.
    let unicode = "é".repeat(4001);
    let out = sanitize_details(&unicode);
    assert!(out.starts_with(&"é".repeat(4000)));
    assert!(out.ends_with("…[truncated]"));
}

#[test]
fn sanitize_redacts_before_truncating() {
    let filler = "y".repeat(5000);
    let input = format!(r#"{{"password":"hunter2","note":"{filler}"}}"#);
    let out = sanitize_details(&input);
    assert!(!out.contains("hunter2"), "secret survived truncation");
    assert!(out.ends_with("…[truncated]"));
}

#[test]
fn sanitize_redacts_passphrase_psk_credential_and_one_time_code_keys() {
    // The LAN passphrase / PSK, stored credentials and one-time codes are
    // secrets of exactly the kind AUD-06 exists to keep out of the audit
    // table, but none of their key spellings tokenised to a listed word,
    // so a details payload naming them persisted verbatim. The same held
    // for the `*_key` compounds other than api/private/card.
    let out = sanitize_details(
        r#"{"lan_passphrase":"pp-secret","psk":"psk-secret","credential":"cred-secret","credentials":"creds-secret","otp":"otp-secret","totp":"totp-secret","encryption_key":"enc-secret","signing_key":"sign-secret","access_key":"acc-secret","note":"ok"}"#,
    );
    for secret in [
        "pp-secret",
        "psk-secret",
        "cred-secret",
        "creds-secret",
        "otp-secret",
        "totp-secret",
        "enc-secret",
        "sign-secret",
        "acc-secret",
    ] {
        assert!(!out.contains(secret), "{secret} leaked in {out}");
    }
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["note"], "ok");
}
