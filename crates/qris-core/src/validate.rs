//! Structural validation of a [`QrisPayload`].

use crate::{error::QrisError, payload::QrisPayload, tag::*};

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

    // Merchant accounts
    if payload.merchant_accounts.is_empty() {
        errors.push(QrisError::NoMerchantAccount);
    } else if payload.merchant_accounts[0].nmid.is_empty() {
        errors.push(QrisError::MissingNmid);
    }

    // Mandatory string fields
    if payload.merchant_name.is_empty() {
        errors.push(QrisError::MissingTag(TAG_MERCHANT_NAME));
    }
    if payload.merchant_city.is_empty() {
        errors.push(QrisError::MissingTag(TAG_MERCHANT_CITY));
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
    for slot in &payload.merchant_accounts {
        if slot.guid.is_empty() {
            errors.push(QrisError::InvalidTagValue {
                tag: slot.tag,
                value: String::new(),
                reason: "merchant account slot is missing its provider GUID (sub-tag 00)",
            });
        }
    }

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
        if !crate::amount::is_valid_wire_amount(a)
            || crate::amount::parse_amount(a).is_ok_and(|v| v == 0)
        {
            errors.push(QrisError::InvalidAmount(a.clone()));
        }
    }

    // Tip consistency
    if let Some(ref tip) = payload.tip {
        match tip {
            crate::payload::Tip::Prompted => {}
            crate::payload::Tip::Fixed { amount } => {
                if !crate::amount::is_valid_wire_amount(amount) {
                    errors.push(QrisError::InvalidAmount(amount.clone()));
                }
            }
            crate::payload::Tip::Percentage { percent } => {
                if !crate::amount::is_valid_wire_percent(percent) {
                    errors.push(QrisError::InvalidAmount(percent.clone()));
                }
            }
        }
    }

    // Dynamic QR should have an amount
    if payload.is_dynamic() && payload.amount.is_none() {
        errors.push(QrisError::MissingTag(TAG_AMOUNT));
    }

    errors
}

#[cfg(test)]
#[path = "validate_tests.rs"]
mod tests;
