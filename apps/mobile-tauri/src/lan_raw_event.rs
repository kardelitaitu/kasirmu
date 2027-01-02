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
/// payload shape each producer actually emits -- and a tagged
/// payload must still pass that shape, since a tag on a cleartext
/// line authenticates nothing. Anything else, including malformed
/// JSON, is Other and emits nothing.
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
    //
    // A tag names the event, it does not authenticate the payload:
    // raw LAN lines are cleartext, so any device on the store
    // network can add a tag to a malformed payload. A recognised
    // tag therefore selects which producer shape the payload must
    // pass, never bypasses it -- otherwise every shape refusal
    // below is defeated by adding `type`, and a control-char id or
    // impossible qty rides into the tablet UI. A tagged
    // payload matching only the other kind is Other, not
    // reclassified by shape.
    let tagged =
        ["type", "event"]
            .iter()
            .find_map(|key| match obj.get(*key).and_then(|v| v.as_str()) {
                Some(tag @ ("order.course_fired" | "sale.completed")) => Some(tag),
                _ => None,
            });
    // Shape fields must look like what the producers emit (UUID/cart
    // id, canonical course name, ISO currency code): unpadded,
    // non-blank and control-free, so a malformed id never rides the
    // CourseFired announcement into the tablet UI.
    let clean_field = |key: &str| clean_identity(obj.get(key));
    if !clean_field("sale_id") {
        return RawLanEvent::Other;
    }
    let course_shape = clean_field("course_id")
        && valid_items(obj.get("items"), false)
        && valid_course_optionals(obj);
    // `total_minor` is an `i64` of minor units on the producer: a
    // negative, fractional, float-spelled or out-of-range total is a
    // shape no sale emits and must not fire the refresh.
    let sale_shape = valid_items(obj.get("line_items"), true)
        && obj
            .get("total_minor")
            .and_then(|v| v.as_i64())
            .is_some_and(|total| total >= 0)
        && clean_field("currency");
    match tagged {
        Some("order.course_fired") if course_shape => {
            RawLanEvent::CourseFired(course_fired_announcement(obj))
        }
        Some("sale.completed") if sale_shape => RawLanEvent::SaleCompleted,
        Some(_) => RawLanEvent::Other,
        None if course_shape => RawLanEvent::CourseFired(course_fired_announcement(obj)),
        None if sale_shape => RawLanEvent::SaleCompleted,
        None => RawLanEvent::Other,
    }
}

/// The announcement payload for a judged course shape, built from
/// the producer fields alone. The frame itself is cleartext wire:
/// carrying it verbatim let any device on the store network add
/// fields the UI consumes -- above all `course`, which the UI
/// speaks (`useKdsRealtime`) and the producer never sends (it sends
/// `course_id`, so a genuine frame never spoke its course either).
/// Only the judged fields cross, per item as at the top level, the
/// recognised tag is kept, and `course` is the judged `course_id`.
fn course_fired_announcement(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> serde_json::Value {
    let mut announcement = serde_json::Map::new();
    for key in ["type", "event"] {
        if let Some(tag @ ("order.course_fired" | "sale.completed")) =
            obj.get(key).and_then(|v| v.as_str())
        {
            announcement.insert(key.to_string(), serde_json::Value::String(tag.to_string()));
        }
    }
    for key in ["sale_id", "store_id", "course_id", "display_number"] {
        if let Some(value) = obj.get(key) {
            announcement.insert(key.to_string(), value.clone());
        }
    }
    if let Some(course_id) = obj.get("course_id") {
        announcement.insert("course".to_string(), course_id.clone());
    }
    let items = obj
        .get("items")
        .and_then(|v| v.as_array())
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let mut clean = serde_json::Map::new();
                    if let Some(item) = item.as_object() {
                        for key in ["sku", "qty", "name"] {
                            if let Some(value) = item.get(key) {
                                clean.insert(key.to_string(), value.clone());
                            }
                        }
                    }
                    serde_json::Value::Object(clean)
                })
                .collect()
        })
        .unwrap_or_default();
    announcement.insert("items".to_string(), serde_json::Value::Array(items));
    serde_json::Value::Object(announcement)
}

/// An identity field as producers emit it: a non-blank, unpadded,
/// control-free string (UUID/cart id, SKU, course id trimmed by
/// `normalize_course`, ISO currency code).
fn clean_identity(value: Option<&serde_json::Value>) -> bool {
    value
        .and_then(|v| v.as_str())
        .is_some_and(|s| foundation::identity::validate_identity_exact("identity", s).is_ok())
}

/// Every element of a shape's items array must match the producer
/// element shape: an object with a clean `sku` identity and a
/// positive `i64` `qty`, plus a control-free `name` for course items
/// (`CourseItem`, carried to the UI; a padded display name
/// is tolerated, names are not identities) or a non-negative `i64`
/// `unit_price_minor` for sale lines (`SaleCompletedLine`). An empty
/// array stays valid, as before.
fn valid_items(value: Option<&serde_json::Value>, priced: bool) -> bool {
    value.and_then(|v| v.as_array()).is_some_and(|items| {
        items.iter().all(|item| {
            let Some(item) = item.as_object() else {
                return false;
            };
            clean_identity(item.get("sku"))
                && item
                    .get("qty")
                    .and_then(|v| v.as_i64())
                    .is_some_and(|qty| qty > 0)
                && if priced {
                    item.get("unit_price_minor")
                        .and_then(|v| v.as_i64())
                        .is_some_and(|price| price >= 0)
                } else {
                    item.get("name")
                        .and_then(|v| v.as_str())
                        .is_some_and(|name| !name.chars().any(char::is_control))
                }
        })
    })
}

/// The producer's optional `CourseFired` fields, carried to
/// the UI like the required ones: `store_id` is `None` (absent or
/// explicit null, single-store/legacy) or a clean store identity,
/// and `display_number` is `None` or a daily-counter number (>= 1).
/// A present-but-malformed optional is a shape no producer emits.
fn valid_course_optionals(obj: &serde_json::Map<String, serde_json::Value>) -> bool {
    let store_ok = match obj.get("store_id") {
        None => true,
        Some(v) => v.is_null() || clean_identity(Some(v)),
    };
    let display_ok = match obj.get("display_number") {
        None => true,
        Some(v) => v.is_null() || v.as_i64().is_some_and(|n| n >= 1),
    };
    store_ok && display_ok
}

#[cfg(test)]
#[path = "lan_raw_event_tests.rs"]
mod tests;
