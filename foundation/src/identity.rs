//! The one identity seam: how a stored or wire identity string is
//! normalised, and when it is refused instead.
//!
//! Identity helpers had diverged per consumer — the tablet and desktop
//! LAN shells each carried a trim-and-blank classifier plus a copy of
//! the CRDT tenant gate, the tablet health flow layered a control-char
//! refusal on top, the cloud materializer spelled the strict rule
//! inline, and the bridge hostname/boot doors used weaker
//! empty-only checks that let a blank or padded name win verbatim.
//! Two spellings of one identity are two identities to every
//! exact-match consumer downstream (terminal binding, tenant gate,
//! idempotency key), so the classifiers live here, in the bottom
//! tier every consumer already depends on, and the copies are gone.
//!
//! # Two disciplines, deliberately distinct
//!
//! - **Tolerant normalisation** ([`trimmed_identity`],
//!   [`trimmed_identity_ref`], [`trimmed_identity_strict_control`]):
//!   for values an operator or a legacy install may have padded —
//!   surrounding whitespace is paste noise, a blank value is an
//!   absent one. The strict-control variant additionally refuses
//!   control characters outright: a garbled
//!   identity is no identity, and persisting one verbatim would flip
//!   or share the binding between consumers that trim and consumers
//!   that trust the stored value.
//! - **Strict classification** ([`classify_identity`]): for values a
//!   producer minted and a consumer stores or matches verbatim. Such
//!   an identity is never trimmed into one the payload did not name —
//!   `" sale-1 "` materialising beside `sale-1` is a second sale, not
//!   a spelling variant — so any whitespace or control character, or
//!   emptiness, is a fault the caller maps to its own error.
//!   [`classify_identity_allowing_whitespace`] is the key-segment
//!   variant: an identity embedded verbatim in a composite key may
//!   carry whitespace as part of its spelling, so only blankness
//!   and control characters fault there.

use crate::ValidationError;

/// Why a strict identity ([`classify_identity`]) was refused.
///
/// The caller maps the fault to its own error type, keeping the
/// field/line context only it knows; the variant says which rule the
/// value broke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IdentityFault {
    /// The value is empty: an identity that names nothing.
    Empty,
    /// The value carries whitespace — padding a producer never mints,
    /// or an interior gap no exact-match row can carry.
    Whitespace,
    /// The value carries a control character: garbled material, never
    /// part of a minted identity.
    Control,
}

/// Normalize a stored/wire identity before it is compared, dialled or
/// persisted: surrounding whitespace is operator paste noise, and a
/// blank value is an absent one, never an identity named spaces that
/// every such install would share. Interior whitespace is part of
/// the value and is kept. A control character is kept too — refusing
/// garbled material is [`trimmed_identity_strict_control`]'s job, and
/// doors that judge a spelled tenant against a recorded binding must
/// see the spelling as proved, not read it as unnamed.
pub fn trimmed_identity(value: Option<String>) -> Option<String> {
    trimmed_identity_ref(value.as_deref()).map(str::to_owned)
}

/// [`trimmed_identity`] over a borrowed value, for doors that judge
/// an identity in place — comparing a spelled tenant against the
/// recorded binding, or reading an id out of a borrowed payload —
/// and must not allocate, or change the lifetime they hand back, to
/// learn whether it names anything.
pub fn trimmed_identity_ref(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|v| !v.is_empty())
}

/// A blank value is absent, a present value is verbatim: for exact
/// credential material (a stored terminal secret) where padding is
/// part of the spelling a presenter must match byte-for-byte, so
/// [`trimmed_identity`] would silently re-spell the credential, yet
/// presenting `Some("")` would hand callers an empty credential any
/// blank presentation matches. Blank reads absent; anything with a
/// non-whitespace character round-trips exactly as stored.
pub fn present_verbatim(value: Option<String>) -> Option<String> {
    present_verbatim_ref(value.as_deref()).map(str::to_owned)
}

/// [`present_verbatim`] over a borrowed value, for write doors that
/// land a blank secret as NULL without allocating to learn whether
/// it names a credential.
pub fn present_verbatim_ref(value: Option<&str>) -> Option<&str> {
    value.filter(|v| !v.trim().is_empty())
}

/// [`trimmed_identity`], plus control characters refused outright.
///
/// For device/terminal identities: padding is repaired by trimming,
/// but a value carrying a control character after trimming is garbled
/// material, not an identity — returning it verbatim would let it
/// flip or share the terminal binding between consumers that trim
/// and consumers that trust the stored value. Refusal reads as
/// absent, so the caller's next candidate (or fresh provisioning)
/// takes over.
pub fn trimmed_identity_strict_control(value: Option<String>) -> Option<String> {
    trimmed_identity(value).filter(|v| !v.chars().any(char::is_control))
}

/// The first candidate that names an identity under
/// [`trimmed_identity_strict_control`], in precedence order.
///
/// For doors with a fallback chain (a caller-supplied id, then
/// `COMPUTERNAME`, then `HOSTNAME`): classifying only the first
/// PRESENT candidate lets a blank or garbled value shadow every
/// later name — an environment exporting `COMPUTERNAME=` read as
/// "no device id" while `HOSTNAME` named the bound terminal, and
/// the tablet health door fell through to minting a fresh random
/// id. Each candidate is classified in turn, so refusal reads as
/// absent and the next candidate takes over.
pub fn first_trimmed_identity_strict_control(
    candidates: impl IntoIterator<Item = Option<String>>,
) -> Option<String> {
    candidates
        .into_iter()
        .find_map(trimmed_identity_strict_control)
}

/// Classify a producer-minted identity a consumer stores or matches
/// verbatim: it must be non-empty and free of whitespace and control
/// characters, and is never trimmed into an identity the payload did
/// not name. No producer pads or embeds a control in an identity it
/// minted, so such a spelling can never exact-match the row it
/// almost names — a padded id links to a phantom row, or
/// materialises beside the real one.
///
/// The fault is the first offending character's class, scanning left
/// to right; a character that is both whitespace and control (tab,
/// newline) reports as [`IdentityFault::Whitespace`].
pub fn classify_identity(id: &str) -> Result<(), IdentityFault> {
    if id.is_empty() {
        return Err(IdentityFault::Empty);
    }
    for c in id.chars() {
        if c.is_whitespace() {
            return Err(IdentityFault::Whitespace);
        }
        if c.is_control() {
            return Err(IdentityFault::Control);
        }
    }
    Ok(())
}

/// [`classify_identity`] as a field validation, for command doors
/// whose identity argument is stored or matched verbatim.
///
/// This is the identity counterpart of
/// [`crate::validation::validate_not_empty`]: that helper is for
/// display/free-text fields, where padding is harmless, and it let a
/// padded or garbled id through to an exact-match lookup or insert.
/// Identity doors use this instead, so blank, padded, interior-
/// whitespace and control spellings all refuse with the field named.
pub fn validate_identity(field: &'static str, value: &str) -> Result<(), ValidationError> {
    classify_identity(value).map_err(|_| ValidationError {
        field,
        message: format!("{field} must not be empty or contain whitespace/control characters"),
    })
}

/// Field validation for an identity whose spelling may carry
/// interior whitespace — a hostname-style `device_id`, a username
/// already trimmed/lowercased by its door — but is otherwise stored
/// or matched verbatim: blank, padded and control spellings refuse,
/// interior whitespace is part of the spelling and is kept. This is
/// [`classify_identity_allowing_whitespace`] plus the padding
/// comparison its contract leaves to the caller, packaged so doors
/// cannot forget the second half.
pub fn validate_identity_exact(field: &'static str, value: &str) -> Result<(), ValidationError> {
    if classify_identity_allowing_whitespace(value).is_err()
        || trimmed_identity_ref(Some(value)) != Some(value)
    {
        return Err(ValidationError {
            field,
            message: format!("{field} must not be blank, padded, or contain control characters"),
        });
    }
    Ok(())
}

/// [`validate_identity_exact`] for an optional reference identity: absent
/// (`None`) names nothing and is legitimate — an uncategorised product, a
/// global-catalog row, an unscoped tax rate — while a present value must
/// be canonical, because a blank/padded/control-bearing reference names
/// no stored row yet lands (or is silently skipped) as if it did.
pub fn validate_optional_identity_exact(
    field: &'static str,
    value: Option<&str>,
) -> Result<(), ValidationError> {
    match value {
        None => Ok(()),
        Some(value) => validate_identity_exact(field, value),
    }
}

/// The first present-but-noncanonical reference identity in `fields`, as
/// `(field, value)` — the batch form of
/// [`validate_optional_identity_exact`] for validators that refuse a whole
/// payload on any bad reference (snapshot import) and need the offender
/// named in their own error type.
pub fn first_noncanonical_reference<'a>(
    fields: &[(&'static str, Option<&'a str>)],
) -> Option<(&'static str, &'a str)> {
    fields.iter().find_map(|(field, value)| {
        value
            .filter(|v| validate_identity_exact(field, v).is_err())
            .map(|v| (*field, v))
    })
}

/// Classify an identity embedded verbatim in a composite key — a
/// branch segment of a settings key, a request id suffixing a
/// ledger prefix — where whitespace is part of the spelling the key
/// is stored and matched under, so [`classify_identity`]'s
/// no-whitespace rule would refuse keys already in use. Blank still
/// names nothing ([`IdentityFault::Empty`], whitespace-only
/// included) and a control character is still garbled material
/// ([`IdentityFault::Control`], tab and newline included, wherever
/// they hide behind allowed whitespace); padding and interior
/// whitespace pass as spelled. The caller keeps its domain rules —
/// separator, length cap — and, where padding would silently
/// re-scope the key to a spelling no other door names, refuses it
/// by comparing [`trimmed_identity_ref`]`(Some(id))` against
/// `Some(id)`.
pub fn classify_identity_allowing_whitespace(id: &str) -> Result<(), IdentityFault> {
    if trimmed_identity_ref(Some(id)).is_none() {
        return Err(IdentityFault::Empty);
    }
    if id.chars().any(char::is_control) {
        return Err(IdentityFault::Control);
    }
    Ok(())
}

/// The spelling a stored identity almost names: edge whitespace
/// and edge control characters stripped. Bearing comparisons judge
/// whether an inexact stored spelling would name a given identity
/// if it were exact — trimming whitespace alone misses an
/// edge-control spelling (an ESC suffix is control, not
/// whitespace), which then silently misses its exact-match row
/// instead of refusing. Interior characters are part of the
/// spelling and stay, so an interior control or interior
/// whitespace names a different identity and does not bear. For
/// bearing comparisons only: never normalise a stored identity
/// into its bearing core, which would mint the identity the
/// stored spelling did not name.
pub fn identity_bearing_core(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || c.is_control())
}

/// Whether a character belongs to the invisible format class: every
/// Unicode `Cf` (format) code point -- soft hyphen, zero-width and
/// bidi controls, word joiner and the deprecated format controls,
/// interlinear annotation anchors, tag characters, the language tag
/// -- plus the other characters that render as nothing on their
/// own: the variation selectors (U+FE00..U+FE0F, U+E0100..U+E01EF),
/// the combining grapheme joiner (U+034F), the Mongolian free
/// variation selectors, the Khmer inherent vowels, and the Hangul
/// and braille-blank fillers. The loyalty, terminal and crm blank
/// doors each carried this wider set as a local supplement over
/// [`is_blank_identity`]; it lives here now so the class has one
/// definition (their supplements are redundant, not wrong).
/// A few `Cf` code points render as ornaments in their home script
/// (U+06DD, U+110BD); none of the class belongs in an exact-match
/// identity, where it mints a spelling no operator can tell apart
/// from the plain one. This is the one class definition: doors that
/// refuse invisible material judge by it instead of enumerating a
/// subset of code points, which is how the unenumerated remainder
/// kept minting twins.
pub fn is_invisible_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{00ad}'
            | '\u{034f}'
            | '\u{0600}'..='\u{0605}'
            | '\u{061c}'
            | '\u{06dd}'
            | '\u{070f}'
            | '\u{0890}'..='\u{0891}'
            | '\u{08e2}'
            | '\u{115f}'
            | '\u{1160}'
            | '\u{17b4}'
            | '\u{17b5}'
            | '\u{180b}'..='\u{180f}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}'
            | '\u{2800}'
            | '\u{3164}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{ffa0}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{110bd}'
            | '\u{110cd}'
            | '\u{13430}'..='\u{13438}'
            | '\u{1bca0}'..='\u{1bca3}'
            | '\u{1d173}'..='\u{1d17a}'
            | '\u{e0001}'
            | '\u{e0020}'..='\u{e007f}'
            | '\u{e0100}'..='\u{e01ef}'
    )
}

/// Whether an identity carries no visible character at all, and so
/// names nothing. [`trimmed_identity_ref`] only removes Unicode
/// whitespace; format characters ([`is_invisible_format_char`]) and
/// control characters survive it, so a stored row keyed by invisible
/// characters alone would resolve to whoever presents that
/// effectively blank credential. For exact-match lookup doors that
/// must not trim a real identity into a twin: any visible character
/// makes it a real identity again, matched byte-exactly as spelled.
pub fn is_blank_identity(identity: &str) -> bool {
    identity
        .chars()
        .all(|c| c.is_whitespace() || c.is_control() || is_invisible_format_char(c))
}

/// Whether a replicated CRDT batch belongs to this store, judged on
/// EVERY item in the batch.
///
/// The apply path inserts the whole batch into this store's outbox,
/// so judging only the first item let a batch whose first item was
/// this store's — or blank — carry another tenant's sale/stock
/// mutations into this store and on to the cloud. A blank item tenant
/// is unstamped (queued before tenant stamping) and keeps the legacy
/// apply; any stamped item naming a different tenant than a stamped
/// store refuses the batch, and a batch mixing two stamped tenants
/// refuses even for an unstamped store — it cannot belong to one
/// store. Surrounding whitespace is paste noise on both sides.
pub fn crdt_batch_belongs_to_store<'a>(
    store_tenant: Option<&str>,
    item_tenants: impl IntoIterator<Item = &'a str>,
) -> bool {
    let store = store_tenant.map(str::trim).filter(|t| !t.is_empty());
    let mut batch_tenant: Option<&str> = None;
    for item in item_tenants {
        let item = item.trim();
        if item.is_empty() {
            continue;
        }
        match batch_tenant {
            None => batch_tenant = Some(item),
            Some(seen) if seen != item => return false,
            _ => {}
        }
    }
    match (store, batch_tenant) {
        (Some(store), Some(batch)) => store == batch,
        _ => true,
    }
}

#[cfg(test)]
#[path = "identity_tests.rs"]
mod tests;
