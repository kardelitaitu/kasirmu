//! User profile data contract (ADR #35 D6 / spec 0049): the profile
//! fields, their validation, the viewer-scoped [`ProfileView`], last-4
//! masking and the sensitive-write policy.
//!
//! Pure types and validation only — encrypted persistence stays in
//! `kasirmu_core::db::profile`, which re-exports this surface so existing
//! paths resolve unchanged.

use crate::ValidationError;

/// The user profile fields added by migration 130.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UserProfile {
    // ── Required at creation (nullable in SQL) ──────────────────────
    /// ISO date (`YYYY-MM-DD`), never in the future.
    pub date_of_birth: Option<String>,
    /// Phone in E.164 form (`+<country><number>`).
    pub phone: Option<String>,
    /// `"ssn"` (US) or `"nik"` (Indonesian KTP).
    pub national_id_type: Option<String>,
    /// The national id — 9 digits for `ssn`, 16 for `nik`.
    pub national_id: Option<String>,
    /// Lowercase email, unique when present.
    pub email: Option<String>,
    /// Monthly take-home pay in i64 minor units, strictly positive.
    pub monthly_take_home_minor: Option<i64>,
    /// Emergency contact's name (required at creation).
    pub emergency_contact_name: Option<String>,
    /// Emergency contact's phone (required at creation).
    pub emergency_contact_phone: Option<String>,
    // ── Optional ─────────────────────────────────────────────────────
    /// Job title (free text), stable string slot — never affects completeness.
    pub job_title: String,
    /// Free-text notes, stable string slot — never affects completeness.
    pub notes: String,
    /// Street address, optional.
    pub address: Option<String>,
    /// UI language preference, optional.
    pub language: Option<String>,
    /// Avatar reference (path/URL), optional.
    pub avatar: Option<String>,
    /// Tax identification number, optional (distinct from the national id).
    pub tax_id: Option<String>,
    /// Expiry of the national id document (`YYYY-MM-DD`), optional.
    pub national_id_expires_at: Option<String>,
    /// Relationship of the emergency contact (e.g. "spouse"), optional.
    pub emergency_contact_relationship: Option<String>,
    /// Hire date (`YYYY-MM-DD`), optional.
    pub hire_date: Option<String>,
}

impl UserProfile {
    /// Whether all 8 profile-side required fields are present (username +
    /// full name are enforced by `create_user`). A missing required field
    /// means the user is in the incomplete-profile state. A blank
    /// emergency-contact name/phone counts as missing: it is the only
    /// required pair with no shape check below, so presence alone would
    /// call a profile with no reachable emergency contact complete.
    pub fn is_complete(&self) -> bool {
        self.date_of_birth.is_some()
            && self.phone.is_some()
            && self.national_id_type.is_some()
            && self.national_id.is_some()
            && self.email.is_some()
            && self.monthly_take_home_minor.is_some()
            && non_blank(self.emergency_contact_name.as_deref())
            && non_blank(self.emergency_contact_phone.as_deref())
    }

    /// Field-specific validation for creation and profile updates: every
    /// required field present, `national_id` shaped per its type (ssn 9 /
    /// nik 16), email well-formed, phone E.164, DOB not in the future,
    /// monthly pay strictly positive.
    pub fn validate(&self) -> Result<(), ValidationError> {
        self.validate_with_preserved(false, false)
    }

    /// `Self::validate` plus the write-path exemption for a field this write
    /// must not decide (`national_id_kept` / `pay_kept`). Two cases reach it,
    /// and both mean "not supplied, and not missing":
    ///
    /// * the stored ciphertext exists but cannot be decrypted — a caller that
    ///   round-tripped a failed read into `None` must not be told the field is
    ///   required, and its shape cannot be checked because no plaintext exists
    ///   to check;
    /// * the caller was never permitted to read the field, so the `None` is
    ///   the read path's withholding rather than an empty column. There is
    ///   nothing to check shape against either, and no honest value to supply.
    ///
    /// See `Store::write_user_profile_with` in kasirmu-core. Plain [`Self::validate`]
    /// (creation) passes `false` for both: a new account has no stored value
    /// to preserve and no withholding, so every mandatory field must be
    /// supplied outright.
    pub fn validate_with_preserved(
        &self,
        national_id_kept: bool,
        pay_kept: bool,
    ) -> Result<(), ValidationError> {
        // 1. All 8 required fields present, reported in a fixed order.
        let required: [(bool, &str, &str); 8] = [
            (
                self.date_of_birth.is_none(),
                "date_of_birth",
                "date of birth is required",
            ),
            (self.phone.is_none(), "phone", "phone number is required"),
            (
                self.national_id_type.is_none(),
                "national_id_type",
                "national id type is required",
            ),
            (
                self.national_id.is_none() && !national_id_kept,
                "national_id",
                "national id is required",
            ),
            (self.email.is_none(), "email", "email address is required"),
            (
                self.monthly_take_home_minor.is_none() && !pay_kept,
                "monthly_take_home_minor",
                "monthly take-home pay is required",
            ),
            (
                !non_blank(self.emergency_contact_name.as_deref()),
                "emergency_contact_name",
                "emergency contact name is required",
            ),
            (
                !non_blank(self.emergency_contact_phone.as_deref()),
                "emergency_contact_phone",
                "emergency contact phone is required",
            ),
        ];
        for (missing, field, message) in required {
            if missing {
                return Err(validation(field, message));
            }
        }

        // 2. National id type: ssn (US) or nik (Indonesian KTP) only.
        // INVARIANT (COR-6): the `national_id_type.is_none()` guard above
        // returns early, so this unwrap cannot fail.
        let id_type = self.national_id_type.as_deref().unwrap();
        let expected = match id_type {
            "ssn" => 9,
            "nik" => 16,
            _ => {
                return Err(validation(
                    "national_id_type",
                    "national id type must be 'ssn' or 'nik'",
                ));
            }
        };

        // 3. National id shape: exactly 9 digits (ssn) or 16 (nik).
        // Only checkable when a plaintext value is on hand: a preserved
        // (undecryptable) ciphertext has no readable value to shape-check,
        // which is why the block is gated rather than unconditional.
        // INVARIANT (COR-6): inside the `Some(id)` arm the shape is validated
        // against the unwrapped `national_id_type`, whose `is_none()` guard
        // above already returned early.
        if let Some(id) = self.national_id.as_deref()
            && (id.len() != expected || !id.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err(validation(
                "national_id",
                format!("national id must be {expected} digits for {id_type}"),
            ));
        }

        // 4. Email: local@domain.tld, no whitespace.
        if let Some(email) = self.email.as_deref() {
            let valid = email.split_once('@').is_some_and(|(local, domain)| {
                !local.is_empty() && domain.contains('.') && !email.chars().any(char::is_whitespace)
            });
            if !valid {
                return Err(validation("email", "email address is not well-formed"));
            }
        }

        // 5. Phone: E.164 — `+` then 7..=15 digits.
        if let Some(phone) = self.phone.as_deref() {
            let digits = phone.strip_prefix('+');
            let valid = matches!(digits, Some(d) if (7..=15).contains(&d.len()) && d.bytes().all(|b| b.is_ascii_digit()));
            if !valid {
                return Err(validation(
                    "phone",
                    "phone must be E.164 (+country number, max 15 digits)",
                ));
            }
        }

        // 6. Date of birth: ISO date, never in the future.
        if let Some(dob) = self.date_of_birth.as_deref() {
            let today = chrono::Utc::now().date_naive();
            if !matches!(chrono::NaiveDate::parse_from_str(dob, "%Y-%m-%d"), Ok(parsed) if parsed <= today)
            {
                return Err(validation(
                    "date_of_birth",
                    "date of birth must be a valid past date (YYYY-MM-DD)",
                ));
            }
        }

        // 7. Monthly take-home pay: strictly positive minor units.
        if let Some(pay) = self.monthly_take_home_minor
            && pay <= 0
        {
            return Err(validation(
                "monthly_take_home_minor",
                "monthly take-home pay must be positive",
            ));
        }

        Ok(())
    }
}

/// True when an optional text field carries a non-blank value.
fn non_blank(value: Option<&str>) -> bool {
    value.is_some_and(|v| !v.trim().is_empty())
}

fn validation(field: &'static str, message: impl Into<String>) -> ValidationError {
    ValidationError {
        field,
        message: message.into(),
    }
}

/// The profile of a user as seen by a specific viewer (ADR #35 D6):
/// sensitive fields are withheld or masked unless the viewer holds the
/// explicit sensitive grants, and reads are audited by
/// `Store::get_user_profile_viewed_by` (in `kasirmu-core`, above this
/// crate).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileView {
    /// Login username (not sensitive).
    pub username: String,
    /// Display name (not sensitive).
    pub display_name: String,
    /// ISO date of birth (not sensitive).
    pub date_of_birth: Option<String>,
    /// Phone in E.164 form (not sensitive).
    pub phone: Option<String>,
    /// `"ssn"` or `"nik"` — the *type* is not sensitive.
    pub national_id_type: Option<String>,
    /// Full national id — present only when the viewer holds
    /// `staff:read_identity`.
    pub national_id: Option<String>,
    /// Last-4 masked national id — always present, never reveals more.
    pub national_id_masked: String,
    /// Lowercase email (an identifier only, per ADR #35 D6 non-goals).
    pub email: Option<String>,
    /// Monthly take-home pay in minor units — present only when the viewer
    /// holds `staff:read_payroll`.
    pub monthly_take_home_minor: Option<i64>,
    /// Emergency contact name (not sensitive).
    pub emergency_contact_name: Option<String>,
    /// Emergency contact phone (not sensitive).
    pub emergency_contact_phone: Option<String>,
    /// Job title (not sensitive).
    pub job_title: String,
    /// Free-text notes (not sensitive).
    pub notes: String,
    /// Street address (not sensitive).
    pub address: Option<String>,
    /// UI language preference (not sensitive).
    pub language: Option<String>,
    /// Avatar reference (not sensitive).
    pub avatar: Option<String>,
    /// Tax id — present only when the viewer holds `staff:read_identity`.
    pub tax_id: Option<String>,
    /// National id document expiry (not sensitive).
    pub national_id_expires_at: Option<String>,
    /// Emergency contact relationship (not sensitive).
    pub emergency_contact_relationship: Option<String>,
    /// Hire date (not sensitive).
    pub hire_date: Option<String>,
    /// Whether all 8 required profile fields are present.
    pub is_complete: bool,
    /// True when the viewer does NOT hold `staff:read_identity`, so
    /// `national_id` and `tax_id` above are absent because they were
    /// WITHHELD, not because the columns are empty.
    ///
    /// The distinction is the whole point of this field: a consumer that
    /// cannot tell the two apart either demands a value the viewer was never
    /// shown, or offers an empty box that looks like "unset" and invites a
    /// blank write over a stored document. It exists here for the same reason
    /// as `RoleHolderDto::has_assignment` — a null that means two things has
    /// to say which one it is.
    pub identity_withheld: bool,
}

/// Mask a value to its last 4 characters (ADR #35 D6: national_id renders
/// last-4 in every UI surface; the full value only via the explicit grant).
pub fn mask_last4(value: &str) -> String {
    let len = value.chars().count();
    if len == 0 {
        return "****".to_string();
    }
    if len <= 4 {
        return "*".repeat(len);
    }
    let last4: String = value.chars().skip(len - 4).collect();
    format!("{}{last4}", "*".repeat(len - 4))
}

/// What a caller-aware profile write must leave alone (ADR #35 D6).
///
/// Exists because a sensitive field can be absent from an update for a reason
/// that is not a decision: the caller was never permitted to read it, so the
/// read withheld it and they cannot honestly supply it back. Such a field has
/// to be preserved rather than required (which forces an invented value) or
/// blanked (which silently destroys the real one).
///
/// The policy is the *caller's* half of that judgement; the other half is read
/// from the stored bytes, which can independently say "unreadable, keep it".
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SensitiveWritePolicy {
    /// Preserve the stored identity record — `national_id`, its uniqueness
    /// hash, and the plaintext `national_id_type` / `tax_id` that go with it —
    /// for any field the caller sent no value for. Set this when the editor
    /// does not hold `staff:read_identity`.
    pub keep_identity_record: bool,
    /// Preserve the stored `monthly_take_home_minor` when the caller sent none.
    ///
    /// Set this by any surface that does not OWN payroll: leaving it unset
    /// means an update that omits the field clears it, which is the right
    /// semantic for the payroll surface that displays the amount and can clear
    /// it deliberately, and the wrong one for a staff screen that never shows
    /// it. Note this also lifts the field's required-ness, so a surface that
    /// keeps the pay column must still collect it at creation.
    pub keep_pay: bool,
}

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
