use super::*;

/// One required-field case: clears the field, paired with the name
/// `validate` must report for it.
type MissingFieldCase = (fn(&mut UserProfile), &'static str);

fn complete() -> UserProfile {
    UserProfile {
        date_of_birth: Some("1990-05-17".into()),
        phone: Some("+628123456789".into()),
        national_id_type: Some("nik".into()),
        national_id: Some("3201234567890001".into()),
        email: Some("staff@example.co.id".into()),
        monthly_take_home_minor: Some(500_000_000),
        emergency_contact_name: Some("Emergency Contact".into()),
        emergency_contact_phone: Some("+628123456780".into()),
        ..UserProfile::default()
    }
}

fn err_field(p: &UserProfile) -> &'static str {
    p.validate().expect_err("profile must be refused").field
}

#[test]
fn complete_profile_validates_and_optional_fields_do_not_affect_completeness() {
    let mut p = complete();
    assert!(p.is_complete());
    assert!(p.validate().is_ok());
    p.job_title = "cashier".into();
    p.notes = "note".into();
    assert!(p.is_complete());
    assert!(p.validate().is_ok());
}

#[test]
fn each_missing_required_field_is_refused_by_name_and_incomplete() {
    let cases: [MissingFieldCase; 8] = [
        (|p| p.date_of_birth = None, "date_of_birth"),
        (|p| p.phone = None, "phone"),
        (|p| p.national_id_type = None, "national_id_type"),
        (|p| p.national_id = None, "national_id"),
        (|p| p.email = None, "email"),
        (
            |p| p.monthly_take_home_minor = None,
            "monthly_take_home_minor",
        ),
        (
            |p| p.emergency_contact_name = None,
            "emergency_contact_name",
        ),
        (
            |p| p.emergency_contact_phone = None,
            "emergency_contact_phone",
        ),
    ];
    for (clear, field) in cases {
        let mut p = complete();
        clear(&mut p);
        assert!(!p.is_complete(), "{field} missing must be incomplete");
        assert_eq!(err_field(&p), field);
    }
}

#[test]
fn missing_fields_are_reported_in_fixed_order() {
    let p = UserProfile::default();
    assert_eq!(err_field(&p), "date_of_birth");
}

#[test]
fn preserved_national_id_and_pay_are_not_required_but_others_still_are() {
    let mut p = complete();
    p.national_id = None;
    p.monthly_take_home_minor = None;
    assert!(p.validate_with_preserved(true, true).is_ok());
    assert_eq!(
        p.validate_with_preserved(true, false)
            .expect_err("pay not preserved")
            .field,
        "monthly_take_home_minor"
    );
    assert_eq!(
        p.validate_with_preserved(false, true)
            .expect_err("national id not preserved")
            .field,
        "national_id"
    );
    p.email = None;
    assert_eq!(
        p.validate_with_preserved(true, true)
            .expect_err("email is never preserved")
            .field,
        "email"
    );
}

#[test]
fn preserved_exemption_does_not_excuse_a_present_malformed_value() {
    let mut p = complete();
    p.national_id = Some("123".into());
    assert_eq!(
        p.validate_with_preserved(true, true)
            .expect_err("present national id is shape-checked")
            .field,
        "national_id"
    );
    let mut p = complete();
    p.monthly_take_home_minor = Some(0);
    assert_eq!(
        p.validate_with_preserved(true, true)
            .expect_err("present pay is checked")
            .field,
        "monthly_take_home_minor"
    );
}

#[test]
fn national_id_shape_is_checked_per_type() {
    let mut p = complete();
    p.national_id_type = Some("passport".into());
    assert_eq!(err_field(&p), "national_id_type");

    p.national_id_type = Some("ssn".into());
    p.national_id = Some("123456789".into());
    assert!(p.validate().is_ok());
    for bad in ["12345678", "1234567890", "12345678a"] {
        p.national_id = Some(bad.into());
        assert_eq!(err_field(&p), "national_id", "{bad}");
    }

    p.national_id_type = Some("nik".into());
    for bad in ["320123456789001", "32012345678900012", "320123456789000a"] {
        p.national_id = Some(bad.into());
        assert_eq!(err_field(&p), "national_id", "{bad}");
    }
}

#[test]
fn malformed_emails_are_refused() {
    let mut p = complete();
    for bad in [
        "staff.example.co.id",
        "@example.co.id",
        "staff@example",
        "staff @example.co.id",
        "staff@example .co.id",
        "",
    ] {
        p.email = Some(bad.into());
        assert_eq!(err_field(&p), "email", "{bad:?}");
    }
    p.email = Some("a@b.co".into());
    assert!(p.validate().is_ok());
}

#[test]
fn phone_must_be_e164_with_7_to_15_digits() {
    let mut p = complete();
    // E.164 maximum: 15 digits after the plus.
    p.phone = Some("+123456789012345".into());
    assert!(
        p.validate().is_ok(),
        "15-digit E.164 number must be accepted"
    );
    p.phone = Some("+1234567".into());
    assert!(p.validate().is_ok(), "7-digit minimum must be accepted");
    for bad in [
        "+1234567890123456",
        "+123456",
        "628123456789",
        "+62812abc6789",
        "+",
        "",
    ] {
        p.phone = Some(bad.into());
        assert_eq!(err_field(&p), "phone", "{bad:?}");
    }
}

#[test]
fn date_of_birth_must_be_a_real_past_iso_date() {
    let mut p = complete();
    for bad in ["2999-01-01", "1990-02-30", "17-05-1990", "1990/05/17", ""] {
        p.date_of_birth = Some(bad.into());
        assert_eq!(err_field(&p), "date_of_birth", "{bad:?}");
    }
    p.date_of_birth = Some("2000-02-29".into());
    assert!(p.validate().is_ok());
}

#[test]
fn monthly_pay_must_be_strictly_positive() {
    let mut p = complete();
    for bad in [0, -1, i64::MIN] {
        p.monthly_take_home_minor = Some(bad);
        assert_eq!(err_field(&p), "monthly_take_home_minor");
    }
    p.monthly_take_home_minor = Some(1);
    assert!(p.validate().is_ok());
}

#[test]
fn mask_last4_never_reveals_more_than_four_characters() {
    assert_eq!(mask_last4(""), "****");
    assert_eq!(mask_last4("x"), "*");
    assert_eq!(mask_last4("1234"), "****");
    assert_eq!(mask_last4("12345"), "*2345");
    assert_eq!(mask_last4("3201234567890001"), "************0001");
    assert_eq!(mask_last4("一二三四五六"), "**三四五六");
}

#[test]
fn sensitive_write_policy_defaults_to_preserving_nothing() {
    let policy = SensitiveWritePolicy::default();
    assert!(!policy.keep_identity_record);
    assert!(!policy.keep_pay);
}

#[test]
fn blank_emergency_contact_is_missing_not_complete() {
    // The other six required fields are shape-checked, so a blank value
    // is refused; the emergency pair was presence-only, so `Some("")`
    // validated and counted as complete — a profile with no reachable
    // emergency contact presented as finished.
    for blank in ["", "   ", "\t"] {
        let mut p = complete();
        p.emergency_contact_name = Some(blank.into());
        assert!(!p.is_complete(), "blank name {blank:?} must be incomplete");
        assert_eq!(err_field(&p), "emergency_contact_name", "{blank:?}");

        let mut p = complete();
        p.emergency_contact_phone = Some(blank.into());
        assert!(!p.is_complete(), "blank phone {blank:?} must be incomplete");
        assert_eq!(err_field(&p), "emergency_contact_phone", "{blank:?}");
    }
}
