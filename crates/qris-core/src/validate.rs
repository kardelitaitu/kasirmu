//! Structural validation of a [`QrisPayload`].

use crate::{
    error::QrisError,
    payload::{MAX_QRIS_PAYLOAD_BYTES, QrisPayload, Tip},
    tag::*,
};

/// MCC (tag 52) wire format: exactly four decimal digits.
pub(crate) fn is_valid_mcc(s: &str) -> bool {
    s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit())
}

/// Currency (tag 53) wire format: ISO 4217 numeric, exactly three digits.
pub(crate) fn is_valid_currency(s: &str) -> bool {
    s.len() == 3 && s.bytes().all(|b| b.is_ascii_digit())
}

/// Country (tag 58) wire format: ISO 3166-1 alpha-2, uppercase.
pub(crate) fn is_valid_country(s: &str) -> bool {
    s.len() == 2 && s.bytes().all(|b| b.is_ascii_uppercase())
}

/// Merchant Name (tag 59) EMVCo cap, in characters (not bytes).
pub(crate) const MERCHANT_NAME_MAX_CHARS: usize = 25;
/// Merchant City (tag 60) EMVCo cap, in characters (not bytes).
pub(crate) const MERCHANT_CITY_MAX_CHARS: usize = 15;

/// Merchant name/city wire format: carries real text (not empty, not
/// whitespace-only — spaces identify no merchant to the payer) and
/// within the EMVCo character cap. Overlong values are refused, never
/// truncated — the name a payer app shows is merchant identity, and
/// readers disagree on whether/how to cut it.
pub(crate) fn is_valid_merchant_name(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= MERCHANT_NAME_MAX_CHARS
        && !contains_display_control(s)
}
pub(crate) fn is_valid_merchant_city(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= MERCHANT_CITY_MAX_CHARS
        && !contains_display_control(s)
}

/// Postal Code (tag 61) EMVCo cap, in characters (not bytes).
pub(crate) const POSTAL_CODE_MAX_CHARS: usize = 10;

/// Postal code wire format: visible text within the EMVCo cap.
/// Readers disagree on truncating overlong values, so refuse. The
/// whitespace-only refusal is the known-field rule applied at every
/// door (parse, validation, builder): a value of only blanks is a
/// missing value wearing a present tag, like the empty string --
/// it identifies no merchant, account or transaction, and readers
/// that trim read it as absent while a literal reader keeps the
/// blanks. Unknown (extra) values stay opaque, never blank-checked.
pub(crate) fn is_valid_postal_code(s: &str) -> bool {
    !s.trim().is_empty()
        && s.chars().count() <= POSTAL_CODE_MAX_CHARS
        && !contains_display_control(s)
}

/// Display-control characters have no legitimate place in a QRIS
/// text value: C0/C1 controls and DEL (newline/CR forge a second
/// display line, ESC is terminal injection when a payload is
/// logged), bidi embeddings/overrides/isolates and marks (U+202A-202E,
/// U+2066-2069, U+200E/200F, U+061C reorder the merchant name the
/// payer confirms), and invisible format characters (zero-width
/// space, word joiner, BOM, soft hyphen, deprecated format controls,
/// language tags) that make distinct values display identically --
/// including a merchant name of nothing but invisible marks, which
/// trim does not catch. ZWNJ/ZWJ (U+200C/200D) stay legitimate:
/// they shape glyphs in real scripts and emoji sequences without
/// hiding or reordering text.
pub(crate) fn contains_display_control(s: &str) -> bool {
    s.chars().any(|c| {
        c.is_control()
            || matches!(
                c,
                '\u{00ad}'
                    | '\u{061c}'
                    | '\u{180e}'
                    | '\u{200b}'
                    | '\u{200e}'
                    | '\u{200f}'
                    | '\u{2028}'
                    | '\u{2029}'
                    | '\u{202a}'..='\u{202e}'
                    | '\u{2060}'..='\u{2064}'
                    | '\u{2066}'..='\u{206f}'
                    | '\u{feff}'
                    | '\u{fff9}'..='\u{fffb}'
                    | '\u{e0001}'
                    | '\u{e0020}'..='\u{e007f}'
            )
    })
}

/// The display-control refusal for one (tag, value) pair, shared by
/// parse, validation, the builder and the serializer so the four
/// surfaces cannot drift. None means clean.
pub(crate) fn display_control_error(tag: u8, value: &str) -> Option<QrisError> {
    contains_display_control(value).then(|| QrisError::InvalidTagValue {
        tag,
        value: value.to_owned(),
        reason: "value must not contain control, bidi-override or invisible format characters",
    })
}

/// The serializer's emittability rule for one (tag, value) pair,
/// shared by validation and the builder so the three surfaces cannot
/// drift: the tag and the value's BYTE length must each fit the
/// two-digit wire fields. `None` means emittable.
pub(crate) fn unemittable_error(tag: u8, value: &str) -> Option<QrisError> {
    if tag > 99 {
        Some(QrisError::InvalidTagValue {
            tag,
            value: value.to_owned(),
            reason: "tag must fit the two-digit wire format (00-99)",
        })
    } else if value.len() > 99 {
        Some(QrisError::FieldTooLong {
            tag,
            len: value.len(),
        })
    } else {
        None
    }
}

/// Aggregate twin of [`unemittable_error`] for a nested container
/// (merchant slot, additional data): every sub-tag can fit alone
/// while their encoded sum overflows the outer tag's two-digit
/// length, so the container cannot be emitted at all. Suppressed
/// when a sub-tag is itself unemittable, mirroring the serializer,
/// which encodes (and refuses) the inner fields first.
pub(crate) fn nested_overflow_error(outer_tag: u8, fields: &[(u8, &str)]) -> Option<QrisError> {
    if fields
        .iter()
        .any(|(tag, value)| unemittable_error(*tag, value).is_some())
    {
        return None;
    }
    let len: usize = fields.iter().map(|(_, value)| value.len() + 4).sum();
    (len > 99).then_some(QrisError::FieldTooLong {
        tag: outer_tag,
        len,
    })
}

/// Exact byte length of `payload` as [`QrisPayload::to_qris_string`]
/// would emit it, CRC tag included, computed without building the
/// string. Mirrors the serializer's field order and its one
/// normalisation (a constructed empty additional-data template
/// drops tag 62). Saturating, so a payload with enormous field
/// values reports a huge length instead of wrapping under the cap.
fn serialized_len(payload: &QrisPayload) -> usize {
    fn field(value: &str) -> usize {
        value.len().saturating_add(4)
    }
    // Tags 00 and 01 (6 bytes each) plus the 8-byte CRC tag.
    let mut len = 20usize;
    let mut add = |n: usize| len = len.saturating_add(n);
    for slot in &payload.merchant_accounts {
        add(4);
        add(field(&slot.guid));
        if let Some(pan) = &slot.merchant_pan {
            add(field(pan));
        }
        add(field(&slot.nmid));
        if let Some(criteria) = &slot.criteria {
            add(field(criteria));
        }
        for (_, value) in &slot.extra_sub_tags {
            add(field(value));
        }
    }
    add(field(&payload.merchant_category_code));
    add(field(&payload.currency));
    if let Some(amount) = &payload.amount {
        add(field(amount));
    }
    match &payload.tip {
        Some(Tip::Prompted) => add(6),
        Some(Tip::Fixed { amount }) => {
            add(6);
            add(field(amount));
        }
        Some(Tip::Percentage { percent }) => {
            add(6);
            add(field(percent));
        }
        None => {}
    }
    add(field(&payload.country_code));
    add(field(&payload.merchant_name));
    add(field(&payload.merchant_city));
    if let Some(postal_code) = &payload.postal_code {
        add(field(postal_code));
    }
    if let Some(ad) = &payload.additional_data
        && !ad.is_empty()
    {
        add(4);
        for value in [
            &ad.bill_number,
            &ad.mobile_number,
            &ad.store_label,
            &ad.loyalty_number,
            &ad.reference_label,
            &ad.customer_label,
            &ad.terminal_label,
            &ad.purpose,
        ] {
            if let Some(value) = value {
                add(field(value));
            }
        }
        for (_, value) in &ad.extra {
            add(field(value));
        }
    }
    for (_, value) in &payload.extra {
        add(field(value));
    }
    len
}

/// The parser's total-size cap as a construction-door refusal,
/// shared by validation, the serializer, the builder and
/// `into_dynamic` so the four surfaces cannot drift: a payload
/// whose wire form exceeds [`MAX_QRIS_PAYLOAD_BYTES`] is one
/// [`QrisPayload::parse`] refuses and no QR symbol can hold, so no
/// door may mint or bless it. `None` means within the cap;
/// exactly the cap is legitimate, matching the parser.
pub(crate) fn total_size_error(payload: &QrisPayload) -> Option<QrisError> {
    let len = serialized_len(payload);
    (len > MAX_QRIS_PAYLOAD_BYTES).then_some(QrisError::TooLong {
        max: MAX_QRIS_PAYLOAD_BYTES,
        got: len,
    })
}

/// Validate that `payload` satisfies all QRIS structural requirements.
///
/// Returns the first error found. To collect *all* errors at once, use [`validate_all`].
pub fn validate(payload: &QrisPayload) -> Result<(), QrisError> {
    let errors = validate_all(payload);
    errors.into_iter().next().map_or(Ok(()), Err)
}

/// Validate `payload` and return every error found.
///
/// An empty `Vec` means the payload is structurally valid.
pub fn validate_all(payload: &QrisPayload) -> Vec<QrisError> {
    let mut errors = Vec::new();
    validate_merchant_nmids(payload, &mut errors);
    validate_mandatory_fields(payload, &mut errors);
    validate_merchant_slots(payload, &mut errors);
    validate_postal_and_additional(payload, &mut errors);
    validate_extra_tags(payload, &mut errors);
    validate_amount_and_tip(payload, &mut errors);
    // Total-size twin of the parser cap: individually legal fields
    // (many distinct unknown extras at the 99-byte ceiling) can sum
    // past the cap parse refuses, and validation must not bless a
    // payload that cannot re-parse. Last, so a payload with other
    // defects still reports those first.
    if let Some(e) = total_size_error(payload) {
        errors.push(e);
    }
    errors
}

fn validate_merchant_nmids(payload: &QrisPayload, errors: &mut Vec<QrisError>) {
    // Merchant accounts: every slot's NMID must be a real NMID
    // (ID + 4-digit acquirer + digit merchant number), not any string.
    if payload.merchant_accounts.is_empty() {
        errors.push(QrisError::NoMerchantAccount);
    }
    for slot in &payload.merchant_accounts {
        if slot.nmid.is_empty() {
            errors.push(QrisError::MissingNmid);
        } else if let Err(e) = crate::nmid::NmidInfo::parse(&slot.nmid) {
            errors.push(e);
        }
    }
}

fn validate_mandatory_fields(payload: &QrisPayload, errors: &mut Vec<QrisError>) {
    // Mandatory string fields
    if payload.merchant_name.is_empty() {
        errors.push(QrisError::MissingTag(TAG_MERCHANT_NAME));
    } else if !is_valid_merchant_name(&payload.merchant_name) {
        errors.push(QrisError::InvalidTagValue {
            tag: TAG_MERCHANT_NAME,
            value: payload.merchant_name.clone(),
            reason: "merchant name must carry visible text and be at most 25 characters",
        });
    }
    // The character cap alone does not bound bytes: 25 four-byte
    // chars are 100 bytes, past the two-digit length field.
    if let Some(e) = unemittable_error(TAG_MERCHANT_NAME, &payload.merchant_name) {
        errors.push(e);
    }
    if payload.merchant_city.is_empty() {
        errors.push(QrisError::MissingTag(TAG_MERCHANT_CITY));
    } else if !is_valid_merchant_city(&payload.merchant_city) {
        errors.push(QrisError::InvalidTagValue {
            tag: TAG_MERCHANT_CITY,
            value: payload.merchant_city.clone(),
            reason: "merchant city must carry visible text and be at most 15 characters",
        });
    }
    if payload.merchant_category_code.is_empty() {
        errors.push(QrisError::MissingTag(TAG_MCC));
    } else if !is_valid_mcc(&payload.merchant_category_code) {
        errors.push(QrisError::InvalidTagValue {
            tag: TAG_MCC,
            value: payload.merchant_category_code.clone(),
            reason: "merchant category code must be four decimal digits",
        });
    }
    if payload.currency.is_empty() {
        errors.push(QrisError::MissingTag(TAG_CURRENCY));
    } else if !is_valid_currency(&payload.currency) {
        errors.push(QrisError::InvalidTagValue {
            tag: TAG_CURRENCY,
            value: payload.currency.clone(),
            reason: "currency must be the three-digit ISO 4217 numeric code",
        });
    }
    if payload.country_code.is_empty() {
        errors.push(QrisError::MissingTag(TAG_COUNTRY));
    } else if !is_valid_country(&payload.country_code) {
        errors.push(QrisError::InvalidTagValue {
            tag: TAG_COUNTRY,
            value: payload.country_code.clone(),
            reason: "country code must be two uppercase letters (ISO 3166-1 alpha-2)",
        });
    }
}

fn validate_merchant_slots(payload: &QrisPayload, errors: &mut Vec<QrisError>) {
    let mut seen_slot_tags: Vec<u8> = Vec::new();
    for slot in &payload.merchant_accounts {
        if !(TAG_MERCHANT_INFO_START..=TAG_MERCHANT_INFO_END).contains(&slot.tag) {
            errors.push(QrisError::InvalidTagValue {
                tag: slot.tag,
                value: slot.nmid.clone(),
                reason: "merchant account slot tag must be within 26-51",
            });
        }
        if seen_slot_tags.contains(&slot.tag) {
            errors.push(QrisError::DuplicateTag(slot.tag));
        }
        seen_slot_tags.push(slot.tag);
        for optional in [&slot.merchant_pan, &slot.criteria] {
            if optional.as_deref().is_some_and(|v| v.trim().is_empty()) {
                errors.push(QrisError::InvalidTagValue {
                    tag: slot.tag,
                    value: String::default(),
                    reason: "optional field must not be empty or whitespace-only when set",
                });
            }
        }
        if slot.guid.trim().is_empty() {
            errors.push(QrisError::InvalidTagValue {
                tag: slot.tag,
                value: String::default(),
                reason: "merchant account slot is missing its provider GUID (sub-tag 00)",
            });
        }
        // `extra_sub_tags` holds unrecognised sub-tags only, like the
        // top-level `extra` below: a known sub-tag (00 GUID, 01 PAN,
        // 02 NMID, 03 criteria) there duplicates the typed field the
        // serialiser emits first -- a second NMID the parser refuses
        // and a payer app may honour first- or last-wins, settling to
        // a different merchant -- or smuggles an absent PAN/criteria
        // past the empty-optional check above. The parser never puts
        // a known sub-tag there; mirror it. Repeated unknown sub-tags
        // stay legitimate: the nested parser preserves them verbatim.
        // Typed sub-tags get the same individual byte check as the
        // extras below: nested_overflow_error suppresses itself
        // when a sub-tag is itself unemittable, so without this a
        // 100-byte GUID/PAN/NMID/criteria passed validation while
        // the serializer refused it.
        let mut typed_slot_fields: Vec<(u8, &str)> = vec![(SUB_TAG_GUID, &slot.guid)];
        if let Some(pan) = &slot.merchant_pan {
            typed_slot_fields.push((0x01, pan));
        }
        typed_slot_fields.push((SUB_TAG_NMID, &slot.nmid));
        if let Some(criteria) = &slot.criteria {
            typed_slot_fields.push((0x03, criteria));
        }
        for (sub, value) in typed_slot_fields {
            if let Some(e) = unemittable_error(sub, value) {
                errors.push(e);
            }
            if let Some(e) = display_control_error(sub, value) {
                errors.push(e);
            }
        }
        for (sub, value) in &slot.extra_sub_tags {
            if matches!(*sub, SUB_TAG_GUID | 0x01 | SUB_TAG_NMID | 0x03) {
                errors.push(QrisError::DuplicateTag(*sub));
            }
            if let Some(e) = unemittable_error(*sub, value) {
                errors.push(e);
            }
            if let Some(e) = display_control_error(*sub, value) {
                errors.push(e);
            }
        }
        // The slot as a whole must fit its outer two-digit length:
        // GUID/PAN/NMID/criteria plus extras can overflow it while
        // each sub-tag fits alone.
        let mut slot_fields: Vec<(u8, &str)> = vec![(SUB_TAG_GUID, &slot.guid)];
        if let Some(pan) = &slot.merchant_pan {
            slot_fields.push((0x01, pan));
        }
        slot_fields.push((SUB_TAG_NMID, &slot.nmid));
        if let Some(criteria) = &slot.criteria {
            slot_fields.push((0x03, criteria));
        }
        slot_fields.extend(
            slot.extra_sub_tags
                .iter()
                .map(|(t, value)| (*t, value.as_str())),
        );
        if let Some(e) = nested_overflow_error(slot.tag, &slot_fields) {
            errors.push(e);
        }
    }
}

fn validate_postal_and_additional(payload: &QrisPayload, errors: &mut Vec<QrisError>) {
    if let Some(pc) = &payload.postal_code
        && !is_valid_postal_code(pc)
    {
        errors.push(QrisError::InvalidTagValue {
            tag: TAG_POSTAL_CODE,
            value: pc.clone(),
            reason: "postal code must be 1-10 visible characters",
        });
    }
    if let Some(ad) = &payload.additional_data {
        // Constructed twin of the wire "6200" the parser refuses:
        // a present template carrying nothing is dropped by the
        // serialiser and normalised to None by the builder, so
        // validation must not bless it either.
        if ad.is_empty() {
            errors.push(QrisError::InvalidTagValue {
                tag: TAG_ADDITIONAL_DATA,
                value: String::default(),
                reason: "additional data template must not be empty when present",
            });
        }
        for field in [
            &ad.bill_number,
            &ad.mobile_number,
            &ad.store_label,
            &ad.loyalty_number,
            &ad.reference_label,
            &ad.customer_label,
            &ad.terminal_label,
            &ad.purpose,
        ] {
            if field.as_deref().is_some_and(|v| v.trim().is_empty()) {
                errors.push(QrisError::InvalidTagValue {
                    tag: TAG_ADDITIONAL_DATA,
                    value: String::default(),
                    reason: "optional field must not be empty or whitespace-only when set",
                });
            }
        }
        // Same rule inside tag 62: additional-data `extra` holds
        // unrecognised sub-tags only. A known sub-tag (01 bill ..
        // 08 purpose) there duplicates the typed label the serialiser
        // emits first -- a second reference label is first-vs-last
        // ambiguous for reconciliation and the parser refuses it --
        // or smuggles an absent label past the empty-optional check
        // above. Repeated unknown sub-tags stay legitimate, as in the
        // merchant slot.
        for (sub, field) in [
            (SUB_TAG_BILL_NUMBER, &ad.bill_number),
            (SUB_TAG_MOBILE_NUMBER, &ad.mobile_number),
            (SUB_TAG_STORE_LABEL, &ad.store_label),
            (SUB_TAG_LOYALTY_NUMBER, &ad.loyalty_number),
            (SUB_TAG_REFERENCE_LABEL, &ad.reference_label),
            (SUB_TAG_CUSTOMER_LABEL, &ad.customer_label),
            (SUB_TAG_TERMINAL_LABEL, &ad.terminal_label),
            (SUB_TAG_PURPOSE, &ad.purpose),
        ] {
            if let Some(value) = field {
                if let Some(e) = unemittable_error(sub, value) {
                    errors.push(e);
                }
                if let Some(e) = display_control_error(sub, value) {
                    errors.push(e);
                }
            }
        }
        for (sub, value) in &ad.extra {
            if (SUB_TAG_BILL_NUMBER..=SUB_TAG_PURPOSE).contains(sub) {
                errors.push(QrisError::DuplicateTag(*sub));
            }
            if let Some(e) = unemittable_error(*sub, value) {
                errors.push(e);
            }
            if let Some(e) = display_control_error(*sub, value) {
                errors.push(e);
            }
        }
        // Same aggregate rule for tag 62 as a whole.
        let mut ad_fields: Vec<(u8, &str)> = Vec::new();
        for (sub, field) in [
            (SUB_TAG_BILL_NUMBER, &ad.bill_number),
            (SUB_TAG_MOBILE_NUMBER, &ad.mobile_number),
            (SUB_TAG_STORE_LABEL, &ad.store_label),
            (SUB_TAG_LOYALTY_NUMBER, &ad.loyalty_number),
            (SUB_TAG_REFERENCE_LABEL, &ad.reference_label),
            (SUB_TAG_CUSTOMER_LABEL, &ad.customer_label),
            (SUB_TAG_TERMINAL_LABEL, &ad.terminal_label),
            (SUB_TAG_PURPOSE, &ad.purpose),
        ] {
            if let Some(value) = field {
                ad_fields.push((sub, value));
            }
        }
        ad_fields.extend(ad.extra.iter().map(|(t, value)| (*t, value.as_str())));
        if let Some(e) = nested_overflow_error(TAG_ADDITIONAL_DATA, &ad_fields) {
            errors.push(e);
        }
    }
}

fn validate_extra_tags(payload: &QrisPayload, errors: &mut Vec<QrisError>) {
    // `extra` holds unrecognised tags only. A known tag there either
    // duplicates the typed field the serialiser emits (a second amount
    // tag 54, which the parser refuses and a payer app may read first-
    // or last-wins) or smuggles that field past the typed checks above
    // when the field itself is absent (extra 54 on a static payload,
    // extra 26-51 re-parsed as a merchant slot). A repeated unknown
    // tag is refused too: the parser's duplicate check runs before the
    // known/unknown split, so the serialised payload would not
    // re-parse. Mirror both here.
    let mut seen_extra_tags: Vec<u8> = Vec::new();
    for (tag, value) in &payload.extra {
        let known = matches!(*tag, TAG_PAYLOAD_FORMAT | TAG_INITIATION_METHOD)
            || (TAG_MERCHANT_INFO_START..=TAG_CRC).contains(tag);
        if known || seen_extra_tags.contains(tag) {
            errors.push(QrisError::DuplicateTag(*tag));
        }
        // Past 99 the tag -- or a value past 99 bytes -- cannot be
        // emitted in the two-digit wire format at all: the
        // serialiser refuses it, so validation must not bless a
        // payload that cannot be serialised.
        if let Some(e) = unemittable_error(*tag, value) {
            errors.push(e);
        }
        if let Some(e) = display_control_error(*tag, value) {
            errors.push(e);
        }
        seen_extra_tags.push(*tag);
    }
}

fn validate_amount_and_tip(payload: &QrisPayload, errors: &mut Vec<QrisError>) {
    // Amount must be a positive wire decimal if present, and a static
    // payload must not carry one (same rules as the parser).
    if let Some(ref a) = payload.amount {
        if payload.is_static() {
            errors.push(QrisError::InvalidTagValue {
                tag: TAG_AMOUNT,
                value: a.clone(),
                reason: "static payload must not carry a transaction amount",
            });
        }
        // parse_amount must also succeed: a wire-digit amount past
        // u64::MAX passes the shape check but the parser refuses it, so
        // validation must refuse it too rather than blessing a payload
        // that re-parses to an error (or a truncated payer amount).
        if !crate::amount::is_valid_wire_amount(a)
            || crate::amount::parse_amount(a).map_or(true, |v| v == 0)
        {
            errors.push(QrisError::InvalidAmount(a.clone()));
        }
        // Leading zeros keep the value in range at any length, so
        // the shape check does not bound the byte length.
        if let Some(e) = unemittable_error(TAG_AMOUNT, a) {
            errors.push(e);
        }
    }

    // Tip consistency
    if let Some(ref tip) = payload.tip {
        match tip {
            crate::payload::Tip::Prompted => {}
            crate::payload::Tip::Fixed { amount } => {
                // Overflow past u64::MAX refuses too, mirroring the
                // tag-54 amount rule above and the parser.
                if !crate::amount::is_valid_wire_amount(amount)
                    || crate::amount::parse_amount(amount).is_err()
                {
                    errors.push(QrisError::InvalidAmount(amount.clone()));
                }
                if let Some(e) = unemittable_error(TAG_FEE_FIXED, amount) {
                    errors.push(e);
                }
            }
            crate::payload::Tip::Percentage { percent } => {
                if !crate::amount::is_valid_wire_percent(percent) {
                    errors.push(QrisError::InvalidAmount(percent.clone()));
                }
                if let Some(e) = unemittable_error(TAG_FEE_PERCENT, percent) {
                    errors.push(e);
                }
            }
        }
    }

    // Dynamic QR should have an amount
    if payload.is_dynamic() && payload.amount.is_none() {
        errors.push(QrisError::MissingTag(TAG_AMOUNT));
    }
}

#[cfg(test)]
#[path = "validate_tests.rs"]
mod tests;
