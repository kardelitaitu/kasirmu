//! Classification of raw (untagged) LAN lines for the tablet UI.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! this classifier lived where no test could reach it and was proven only in
//! an external harness when it landed. It now lives here, and the daemon in
//! `setup_lan` reads it (same extraction as `lan_dial` and `lan_backoff`).
//! Behaviour is unchanged from the in-place version; the tests in
//! `lan_raw_event_tests.rs` pin every arm in-repo.

/// What a raw (untagged) LAN line asks the tablet UI to do.
///
/// The desktop forwarder serialises CourseFired / SaleCompleted
/// verbatim, and neither payload carries its event name, so the old
/// substring dispatch on the event-name string never
/// fired for a genuine event -- and fired spuriously for any payload
/// merely mentioning the string (a product name, a note). Classify by
/// an explicit tag when a producer sends one, otherwise by the
/// payload shape each producer actually emits; anything else,
/// including malformed JSON, is Other and emits nothing.
pub(crate) enum RawLanEvent {
    CourseFired(serde_json::Value),
    SaleCompleted,
    Other,
}

pub(crate) fn classify_raw_lan_event(raw: &str) -> RawLanEvent {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return RawLanEvent::Other;
    };
    let Some(obj) = value.as_object() else {
        return RawLanEvent::Other;
    };
    // Consult both tag keys: a `type` carrying no recognised tag
    // (non-string, null, or a generic wrapper name) must not mask a
    // recognised `event` tag, just as an unrecognised tag already
    // falls through to shape classification below. A recognised
    // `type` still wins over a conflicting `event`.
    for key in ["type", "event"] {
        match obj.get(key).and_then(|v| v.as_str()) {
            Some("order.course_fired") => return RawLanEvent::CourseFired(value),
            Some("sale.completed") => return RawLanEvent::SaleCompleted,
            _ => {}
        }
    }
    // Shape fields must look like what the producers emit (UUID/cart
    // id, canonical course name, ISO currency code): non-blank and
    // control-free, so a malformed id never rides the verbatim
    // CourseFired payload into the tablet UI.
    let clean_field = |key: &str| {
        obj.get(key)
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
    };
    if !clean_field("sale_id") {
        return RawLanEvent::Other;
    }
    if clean_field("course_id") && obj.get("items").is_some_and(|v| v.is_array()) {
        return RawLanEvent::CourseFired(value);
    }
    // `total_minor` is an `i64` of minor units on the producer: a
    // negative, fractional, float-spelled or out-of-range total is a
    // shape no sale emits and must not fire the refresh.
    if obj.get("line_items").is_some_and(|v| v.is_array())
        && obj
            .get("total_minor")
            .and_then(|v| v.as_i64())
            .is_some_and(|total| total >= 0)
        && clean_field("currency")
    {
        return RawLanEvent::SaleCompleted;
    }
    RawLanEvent::Other
}

#[cfg(test)]
#[path = "lan_raw_event_tests.rs"]
mod tests;
