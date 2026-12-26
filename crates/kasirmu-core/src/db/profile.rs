//! User profile data contract (ADR #35 D6 / spec 0049).
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5 part 3: profile/PII deep read)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: model PII implementation — national_id + monthly pay encrypted at rest (encrypt_profile_field), uniqueness via SHA-256 hash (plaintext never stored), last-4 masking everywhere, sensitive reads permission-gated (staff:read_identity / staff:read_payroll) AND audited (access recorded, never values), decrypt fails closed, incomplete-profile blocks sensitive-role assignment. CROSS-CRATE: ciphertext keys derive from kasirmu-crypto static key (CRY-1) — the at-rest guarantee for PII is only as strong as CRY-1's remediation; elevate CRY-1 fix priority. COR-24 FIXED 2026-10-04: the display read still fails closed, but a corrupt/unopenable seal is no longer silent — decrypt_sensitive logs a tracing::warn! (key-rotation or storage fault is now visible) and Store::user_profile_has_unreadable_seal reports the distinction between empty and unreadable from the stored bytes
next: none here; CRY-1 remediation covers the encryption gap | perf: single-row queries, indexed
*/
//!
//! The `users` table gains the profile columns in migration 130. This module
//! carries the contract: what is mandatory-at-creation, how each field is
//! validated, and the incomplete-profile derivation. Columns are nullable in
//! SQL — "mandatory" is enforced at creation with field-specific errors, and
//! legacy rows (or direct-SQL inserts) enter the incomplete-profile state
//! instead of being rejected.
//!
//! The 9 mandatory-at-creation items: username + full name (both already on
//! `users`, enforced by `create_user`) plus the 8 profile fields below. The
//! D6 not-collected fields (gender, religion, marital status, ethnicity,
//! blood type, bank account, shift/availability) never appear here.
//!
//! INVARIANT (COR-24): a stored value that no longer decrypts is UNREADABLE,
//! not empty. Reads may fail closed to `None`, but `write_user_profile` re-
//! separates the states from the stored bytes (`StoredCipher`) so a view-then-
//! save round trip can never NULL out a ciphertext a key restore would revive.
//!
//! INVARIANT (ADR #35 D6 write side): a value the caller was never permitted to
//! READ is not a value they may be asked to re-supply. A view withholds a
//! sensitive field by returning `None`, which is indistinguishable from an
//! empty column, so a write from such a caller preserves the stored bytes
//! instead of requiring the field or blanking it — see
//! [`SensitiveWritePolicy`] and [`Store::write_user_profile_with`]. Without
//! this, the only way past a required-field error was to type a value for a
//! field the caller could not see, silently replacing it.

use rusqlite::{OptionalExtension, params};

use crate::crypto::decrypt_profile_field;
// `profile_tests.rs` reaches `encrypt_profile_field` through `use super::*` to
// build sealed fixtures; the production writer lives in `db::profile::user`,
// which imports it directly, so an unconditional import here would be unused.
#[cfg(test)]
use crate::crypto::encrypt_profile_field;
use crate::error::CoreError;

use super::Store;

pub use foundation::profile::{ProfileView, SensitiveWritePolicy, UserProfile, mask_last4};

/// The profile columns of `users`, in parameter order (SELECT list).
pub(super) const PROFILE_COLUMNS: &str = "date_of_birth, phone, national_id_type, national_id, email, \
     monthly_take_home_minor, emergency_contact_name, emergency_contact_phone, job_title, notes, \
     address, language, avatar, tax_id, national_id_expires_at, emergency_contact_relationship, \
     hire_date";

/// The same columns as `col = ?N` assignments, in parameter order (UPDATE).
/// `national_id` and `monthly_take_home_minor` hold ciphertext and
/// `national_id_hash` carries the plaintext hash that preserves uniqueness.
pub(super) const PROFILE_ASSIGNMENTS: &str = "date_of_birth=?1, phone=?2, national_id_type=?3, \
     national_id=?4, national_id_hash=?5, email=?6, monthly_take_home_minor=?7, \
     emergency_contact_name=?8, emergency_contact_phone=?9, job_title=?10, notes=?11, \
     address=?12, language=?13, avatar=?14, tax_id=?15, national_id_expires_at=?16, \
     emergency_contact_relationship=?17, hire_date=?18";

/// Deterministic SHA-256 hex digest (national-id uniqueness hash).
fn sha256_hex(value: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(value.as_bytes());
    hex::encode(hasher.finalize())
}

/// Decrypt a stored ciphertext for **display**, failing closed (never
/// plaintext) on error.
///
/// `None` here means "nothing safe to render" and deliberately collapses three
/// different column states — absent, decrypts to an empty value, and present
/// but UNDECRYPTABLE. That is fine for a view but must never be read as "the
/// field is empty" by a writer: a round trip that feeds this `None` back into
/// [`Store::write_user_profile`] would otherwise NULL out ciphertext that a
/// later key restore could still read. The write path therefore re-derives the
/// distinction from the stored bytes themselves — see [`StoredCipher`].
fn decrypt_sensitive(cipher: Option<String>) -> Option<String> {
    let stored = cipher.filter(|s| !s.is_empty())?;
    match decrypt_profile_field(&stored) {
        Ok(clear) => Some(clear),
        Err(e) => {
            // COR-24: a seal that no longer opens is NOT an empty field, and
            // returning `None` without a signal made the two indistinguishable
            // to every caller and every log. The value still fails closed (we
            // return `None`, never ciphertext), but corruption is now LOUD: an
            // operator can see a key-rotation or storage fault instead of
            // reading an undecryptable PII column as "this staff member has no
            // national id". The write path independently protects the bytes.
            tracing::warn!(
                error = %e,
                "a stored profile seal could not be decrypted; reporting the field as absent (the ciphertext is preserved for a later key restore)"
            );
            None
        }
    }
}

/// What one sensitive profile column actually holds, as the **write** path must
/// see it: the three states [`decrypt_sensitive`] collapses for display are
/// kept apart here, because only one of them may be overwritten with a null.
#[derive(Debug, Clone, PartialEq, Eq)]
enum StoredCipher {
    /// Column is NULL or the empty string — genuinely empty, nothing to keep.
    Absent,
    /// Ciphertext that decrypts to a usable value. The read path had its chance
    /// to show it, so a caller sending no value is clearing it on purpose.
    /// Carries the stored bytes so a write that must NOT clear it (a withheld
    /// field, see [`SensitiveWritePolicy`]) can re-bind them verbatim.
    Readable(String),
    /// Ciphertext present but unreadable (decrypt failed, or it decrypts to
    /// something that is not a value at all). Carries the stored bytes so the
    /// write can put them back verbatim.
    Unreadable(String),
}

impl StoredCipher {
    /// Classify a text column: readable iff it decrypts to any string.
    fn classify(raw: Option<String>) -> Self {
        Self::classify_with(raw, |_| true)
    }

    /// Classify the encrypted pay column, where "decrypts" is not enough: a
    /// clear text that is not an `i64` never reached the caller as a value
    /// either, so it counts as unreadable rather than as something the caller
    /// could have decided to clear.
    fn classify_pay(raw: Option<String>) -> Self {
        Self::classify_with(raw, |clear| {
            clear.is_empty() || clear.parse::<i64>().is_ok()
        })
    }

    fn classify_with(raw: Option<String>, usable: impl Fn(&str) -> bool) -> Self {
        let Some(stored) = raw.filter(|s| !s.is_empty()) else {
            return Self::Absent;
        };
        match decrypt_profile_field(&stored) {
            Ok(clear) if usable(&clear) => Self::Readable(stored),
            // A read failure is never evidence that a field is empty; the only
            // safe verdict for a present-but-unopenable seal.
            _ => Self::Unreadable(stored),
        }
    }

    /// The stored bytes this write must leave byte-identical because they
    /// cannot be opened, if any.
    ///
    /// Deliberately NOT the same as [`Self::raw`]: a readable value that the
    /// caller simply sent nothing for is a deliberate clear, and only the
    /// unreadable case is unambiguously not a decision anyone made.
    fn preserve(&self) -> Option<&str> {
        match self {
            Self::Unreadable(raw) => Some(raw),
            Self::Absent | Self::Readable(_) => None,
        }
    }

    /// The stored bytes, whatever state the column is in — what a write
    /// re-binds to leave the column byte-identical. Callers gate this on a
    /// policy or on unreadability; it never decides the question itself.
    fn raw(&self) -> Option<&str> {
        match self {
            Self::Absent => None,
            Self::Readable(raw) | Self::Unreadable(raw) => Some(raw),
        }
    }
}

/// The stored sensitive columns of one user row, read by
/// [`Store::write_user_profile_with`] before it binds anything.
struct StoredColumns {
    /// `national_id` (ciphertext).
    national_id: StoredCipher,
    /// `national_id_hash` — the uniqueness proof of the value still stored, so
    /// it is preserved together with a preserved ciphertext.
    national_id_hash: Option<String>,
    /// `monthly_take_home_minor` (ciphertext).
    pay: StoredCipher,
    /// `national_id_type` (plaintext) — withheld with the national id, and
    /// preserved with it so a caller who cannot read the document cannot
    /// re-label it either.
    national_id_type: Option<String>,
    /// `tax_id` (plaintext, withheld under `staff:read_identity`). Plaintext,
    /// so it needs no cipher handling — only the same preserve-on-withheld rule.
    tax_id: Option<String>,
}

impl Store<'_> {
    /// Read the raw (still-encrypted) sensitive profile columns of `user_id`.
    ///
    /// Read-only, so it is safe inside a caller-owned transaction (no nested
    /// BEGIN). A row that does not (yet) exist classifies as all-empty, which
    /// leaves the `NotFound` verdict to the UPDATE itself rather than here.
    /// The narrow race between this read and the write fails safe: the worst
    /// case is re-binding a value that was just replaced, never erasing a seal.
    fn stored_sensitive_columns(&self, user_id: &str) -> Result<StoredColumns, CoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT national_id, national_id_hash, monthly_take_home_minor, \
                 national_id_type, tax_id \
                 FROM users WHERE id = ?1",
                params![user_id],
                |r| {
                    Ok((
                        r.get::<_, Option<String>>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .optional()?;
        let (national_id, national_id_hash, pay, national_id_type, tax_id) =
            row.unwrap_or_default();
        Ok(StoredColumns {
            national_id: StoredCipher::classify(national_id),
            national_id_hash,
            pay: StoredCipher::classify_pay(pay),
            national_id_type,
            tax_id,
        })
    }
}

pub mod user;

#[cfg(test)]
#[path = "profile_tests.rs"]
mod tests;
