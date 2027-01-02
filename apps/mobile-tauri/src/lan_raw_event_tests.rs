//! Tests for raw LAN event classification (`lan_raw_event.rs`).
//!
//! The decision these pin is dispatch by explicit tag or payload shape,
//! never by substring: a payload that merely mentions an event name (a
//! product name, a note) must emit nothing, while a genuine untagged
//! CourseFired / SaleCompleted payload must still reach the tablet UI.

use super::*;

fn assert_course_fired(raw: &str) -> serde_json::Value {
    match classify_raw_lan_event(raw) {
        RawLanEvent::CourseFired(value) => value,
        RawLanEvent::SaleCompleted => panic!("expected CourseFired, got SaleCompleted: {raw}"),
        RawLanEvent::Other => panic!("expected CourseFired, got Other: {raw}"),
    }
}

fn assert_sale_completed(raw: &str) {
    match classify_raw_lan_event(raw) {
        RawLanEvent::SaleCompleted => {}
        RawLanEvent::CourseFired(_) => panic!("expected SaleCompleted, got CourseFired: {raw}"),
        RawLanEvent::Other => panic!("expected SaleCompleted, got Other: {raw}"),
    }
}

fn assert_other(raw: &str) {
    match classify_raw_lan_event(raw) {
        RawLanEvent::Other => {}
        RawLanEvent::CourseFired(_) => panic!("expected Other, got CourseFired: {raw}"),
        RawLanEvent::SaleCompleted => panic!("expected Other, got SaleCompleted: {raw}"),
    }
}

/// An explicit `type` tag on a genuine producer-shaped payload
/// classifies as CourseFired, and the payload is carried through
/// verbatim for the KDS emit. (A tag alone no longer classifies:
/// see `tagged_payload_with_malformed_shape_is_other`.)
#[test]
fn explicit_type_tag_course_fired_carries_payload() {
    let value = assert_course_fired(
        r#"{"type":"order.course_fired","sale_id":"s-1","course_id":"main","items":[]}"#,
    );
    assert_eq!(value["sale_id"], "s-1");
    assert_eq!(value["type"], "order.course_fired");
}

/// An explicit `type` tag on a genuine producer-shaped payload
/// classifies as a sale completion.
#[test]
fn explicit_type_tag_sale_completed() {
    assert_sale_completed(
        r#"{"type":"sale.completed","sale_id":"s-1","line_items":[],"total_minor":1,"currency":"IDR"}"#,
    );
}

/// The `event` key is the fallback tag when `type` is absent.
#[test]
fn explicit_event_tag_classifies_both_kinds() {
    assert_course_fired(
        r#"{"event":"order.course_fired","sale_id":"s-1","course_id":"main","items":[]}"#,
    );
    assert_sale_completed(
        r#"{"event":"sale.completed","sale_id":"s-1","line_items":[],"total_minor":1,"currency":"IDR"}"#,
    );
}

/// The genuine untagged CourseFired shape: non-blank sale and course ids
/// plus an items array. The payload is carried through for the KDS emit.
#[test]
fn course_shape_without_tag_is_course_fired() {
    let value = assert_course_fired(
        r#"{"sale_id":"s-1","course_id":"c-1","items":[{"sku":"SKU-1","name":"Soup","qty":1}]}"#,
    );
    assert_eq!(value["course_id"], "c-1");
    assert_eq!(value["items"][0]["name"], "Soup");
}

/// The genuine untagged SaleCompleted shape: non-blank sale id, a
/// line_items array, a numeric total and a non-blank currency.
#[test]
fn sale_shape_without_tag_is_sale_completed() {
    assert_sale_completed(
        r#"{"sale_id":"s-1","line_items":[{"sku":"SKU-1","qty":1,"unit_price_minor":15000}],"total_minor":15000,"currency":"IDR"}"#,
    );
}

/// An unrecognised tag does not block shape classification: the tag match
/// falls through and the payload shape still decides.
#[test]
fn unknown_tag_falls_through_to_shape() {
    assert_sale_completed(
        r#"{"type":"something.else","sale_id":"s-1","line_items":[],"total_minor":0,"currency":"IDR"}"#,
    );
}

/// The spurious-fire regression: a payload that merely mentions the event
/// names in a note or product name — even alongside a sale id — is Other.
/// The old substring dispatch fired the KDS refresh for exactly this.
#[test]
fn mention_only_payload_is_other() {
    assert_other(r#"{"note":"order.course_fired"}"#);
    assert_other(r#"{"sale_id":"s-1","note":"sale.completed, thanks!"}"#);
    assert_other(
        r#"{"sale_id":"s-1","items":[{"name":"order.course_fired special"}],"line_items":[{"name":"sale.completed"}]}"#,
    );
}

/// Malformed JSON emits nothing rather than guessing.
#[test]
fn malformed_json_is_other() {
    assert_other("");
    assert_other("not json");
    assert_other(r#"{"type":"order.course_fired""#);
    assert_other(r#"{"sale_id":"s-1",}"#);
}

/// Valid JSON that is not an object has no tag and no shape.
#[test]
fn non_object_json_is_other() {
    assert_other(r#"["order.course_fired"]"#);
    assert_other(r#""sale.completed""#);
    assert_other("42");
    assert_other("true");
    assert_other("null");
}

/// Shape classification needs a non-blank sale id: absent, blank,
/// whitespace-only and non-string ids are all Other, however complete
/// the rest of the shape is.
#[test]
fn shape_without_non_blank_sale_id_is_other() {
    assert_other(r#"{"course_id":"c-1","items":[]}"#);
    assert_other(r#"{"sale_id":"","course_id":"c-1","items":[]}"#);
    assert_other(r#"{"sale_id":"   ","line_items":[],"total_minor":1,"currency":"IDR"}"#);
    assert_other(r#"{"sale_id":7,"course_id":"c-1","items":[]}"#);
}

/// A course shape missing either half — non-blank course id or items
/// array — is Other, not a partial fire.
#[test]
fn incomplete_course_shape_is_other() {
    assert_other(r#"{"sale_id":"s-1","items":[]}"#);
    assert_other(r#"{"sale_id":"s-1","course_id":"  ","items":[]}"#);
    assert_other(r#"{"sale_id":"s-1","course_id":"c-1"}"#);
    assert_other(r#"{"sale_id":"s-1","course_id":"c-1","items":{"name":"Soup"}}"#);
}

/// A sale shape missing any of line_items array, numeric total or
/// non-blank currency is Other.
#[test]
fn incomplete_sale_shape_is_other() {
    assert_other(r#"{"sale_id":"s-1","total_minor":1,"currency":"IDR"}"#);
    assert_other(r#"{"sale_id":"s-1","line_items":{},"total_minor":1,"currency":"IDR"}"#);
    assert_other(r#"{"sale_id":"s-1","line_items":[],"currency":"IDR"}"#);
    assert_other(r#"{"sale_id":"s-1","line_items":[],"total_minor":"1","currency":"IDR"}"#);
    assert_other(r#"{"sale_id":"s-1","line_items":[],"total_minor":1}"#);
    assert_other(r#"{"sale_id":"s-1","line_items":[],"total_minor":1,"currency":" "}"#);
}

/// An object with neither tag nor shape is Other.
#[test]
fn unrelated_object_is_other() {
    assert_other("{}");
    assert_other(r#"{"sale_id":"s-1","status":"open"}"#);
    assert_other(r#"{"type":"table.updated","sale_id":"s-1"}"#);
}

/// A `type` that carries no recognised tag — non-string, null, or an
/// unrecognised string — must not mask a recognised `event` tag: the
/// fallback exists for producers that wrap the event name in `event`,
/// and a generic wrapper `type` alongside it silently dropped the
/// KDS/sale refresh instead of classifying. A recognised `type`
/// still wins over a conflicting `event`.
#[test]
fn unrecognised_type_does_not_mask_event_tag() {
    assert_sale_completed(
        r#"{"type":7,"event":"sale.completed","sale_id":"s-1","line_items":[],"total_minor":1,"currency":"IDR"}"#,
    );
    assert_course_fired(
        r#"{"type":null,"event":"order.course_fired","sale_id":"s-1","course_id":"main","items":[]}"#,
    );
    assert_sale_completed(
        r#"{"type":"pos.event","event":"sale.completed","sale_id":"s-1","line_items":[],"total_minor":1,"currency":"IDR"}"#,
    );
    // A recognised `type` wins over a conflicting `event`: the
    // course tag selects the course shape, which this payload has.
    assert_course_fired(
        r#"{"type":"order.course_fired","event":"sale.completed","sale_id":"s-1","course_id":"main","items":[]}"#,
    );
}

/// The untagged sale shape is a heuristic match against the producer's
/// `SaleCompleted` payload, whose `total_minor` is an `i64` of minor
/// units: a negative, fractional, float-spelled or out-of-`i64`-range
/// total is a shape no producer emits, so it must not fire the KDS
/// refresh. Zero (fully discounted) and the `i64` ceiling stay valid.
#[test]
fn sale_shape_with_malformed_total_minor_is_other() {
    for total in ["-1", "1.5", "15000.0", "9223372036854775808"] {
        assert_other(&format!(
            r#"{{"sale_id":"s-1","line_items":[],"total_minor":{total},"currency":"IDR"}}"#
        ));
    }
    assert_sale_completed(
        r#"{"sale_id":"s-1","line_items":[],"total_minor":9223372036854775807,"currency":"IDR"}"#,
    );
}

/// Shape identity fields carrying control characters are not producer
/// ids (UUID/cart id, canonical course name, ISO currency code): a
/// control-char sale/course id would otherwise ride the verbatim
/// CourseFired payload into the tablet UI, and a control-char currency
/// would fire the sale refresh on a shape no producer emits.
#[test]
fn shape_with_control_char_identity_fields_is_other() {
    assert_other(r#"{"sale_id":"s\u0001-1","course_id":"main","items":[]}"#);
    assert_other(r#"{"sale_id":"s-1","course_id":"ma\u001bin","items":[]}"#);
    assert_other(r#"{"sale_id":"s\n-1","line_items":[],"total_minor":1,"currency":"IDR"}"#);
    assert_other(r#"{"sale_id":"s-1","line_items":[],"total_minor":1,"currency":"ID\u0007R"}"#);
}

/// Course items ride verbatim into the tablet UI, so each element must
/// match the producer `CourseItem` shape (`sku` identity, positive
/// `i64` qty, control-free name): a non-object element, a
/// zero/negative/fractional/string qty, or a blank/padded/control-char
/// sku or control-char name is a shape no producer emits. A padded
/// display name stays tolerated -- names are not identities.
#[test]
fn course_shape_with_malformed_items_is_other() {
    for items in [
        "[42]",
        "[\"Soup\"]",
        "[null]",
        "[{\"sku\":\"SKU-1\",\"qty\":0,\"name\":\"Soup\"}]",
        "[{\"sku\":\"SKU-1\",\"qty\":-1,\"name\":\"Soup\"}]",
        "[{\"sku\":\"SKU-1\",\"qty\":1.5,\"name\":\"Soup\"}]",
        "[{\"sku\":\"SKU-1\",\"qty\":\"1\",\"name\":\"Soup\"}]",
        "[{\"qty\":1,\"name\":\"Soup\"}]",
        "[{\"sku\":\"SKU-1\",\"name\":\"Soup\"}]",
        "[{\"sku\":\"SKU-1\",\"qty\":1}]",
        "[{\"sku\":\" \",\"qty\":1,\"name\":\"Soup\"}]",
        "[{\"sku\":\" SKU-1\",\"qty\":1,\"name\":\"Soup\"}]",
        "[{\"sku\":\"SKU\\u0001-1\",\"qty\":1,\"name\":\"Soup\"}]",
        "[{\"sku\":\"SKU-1\",\"qty\":1,\"name\":\"So\\u001bup\"}]",
        "[{\"sku\":\"SKU-1\",\"qty\":1,\"name\":7}]",
        "[{\"sku\":\"SKU-1\",\"qty\":1,\"name\":\"Soup\"},42]",
    ] {
        assert_other(&format!(
            "{{\"sale_id\":\"s-1\",\"course_id\":\"main\",\"items\":{items}}}"
        ));
    }
    assert_course_fired(
        r#"{"sale_id":"s-1","course_id":"main","items":[{"sku":"SKU-1","qty":9223372036854775807,"name":" Soup "}]}"#,
    );
}

/// Sale line items must match the producer `SaleCompletedLine` shape
/// (`sku` identity, positive `i64` qty, non-negative `i64`
/// `unit_price_minor`): anything else firing the refresh is a shape
/// no sale emits. A zero unit price (free line) stays valid.
#[test]
fn sale_shape_with_malformed_line_items_is_other() {
    for line_items in [
        "[42]",
        "[{\"sku\":\"SKU-1\",\"qty\":0,\"unit_price_minor\":100}]",
        "[{\"sku\":\"SKU-1\",\"qty\":-2,\"unit_price_minor\":100}]",
        "[{\"sku\":\"SKU-1\",\"qty\":1.5,\"unit_price_minor\":100}]",
        "[{\"sku\":\"SKU-1\",\"qty\":1,\"unit_price_minor\":-1}]",
        "[{\"sku\":\"SKU-1\",\"qty\":1,\"unit_price_minor\":1.5}]",
        "[{\"sku\":\"SKU-1\",\"qty\":1,\"unit_price_minor\":\"100\"}]",
        "[{\"sku\":\"SKU-1\",\"qty\":1}]",
        "[{\"qty\":1,\"unit_price_minor\":100}]",
        "[{\"sku\":\"SKU-1 \",\"qty\":1,\"unit_price_minor\":100}]",
        "[{\"sku\":\"SKU\\u0007-1\",\"qty\":1,\"unit_price_minor\":100}]",
    ] {
        assert_other(&format!(
            "{{\"sale_id\":\"s-1\",\"line_items\":{line_items},\"total_minor\":100,\"currency\":\"IDR\"}}"
        ));
    }
    assert_sale_completed(
        r#"{"sale_id":"s-1","line_items":[{"sku":"SKU-1","qty":1,"unit_price_minor":0}],"total_minor":0,"currency":"IDR"}"#,
    );
}

/// Shape identity fields are never padded by a producer (UUID/cart id,
/// course id trimmed by `normalize_course`, ISO currency code), so a
/// padded sale/course id or currency is not the genuine shape.
#[test]
fn shape_with_padded_identity_fields_is_other() {
    assert_other(r#"{"sale_id":" s-1","course_id":"main","items":[]}"#);
    assert_other(r#"{"sale_id":"s-1 ","course_id":"main","items":[]}"#);
    assert_other(r#"{"sale_id":"s-1","course_id":" main","items":[]}"#);
    assert_other(r#"{"sale_id":"s-1","line_items":[],"total_minor":1,"currency":" IDR"}"#);
    assert_other(r#"{"sale_id":"s-1","line_items":[],"total_minor":1,"currency":"IDR "}"#);
}

/// The producer's optional `CourseFired` fields ride verbatim into
/// the tablet UI alongside the required ones: `store_id` is `None`
/// or a clean store identity and `display_number` is `None` or a
/// daily-counter number (>= 1). A present-but-malformed optional --
/// a blank/padded/control-char/non-string store id, or a
/// zero/negative/fractional/string display number -- is a shape no
/// producer emits, so it must not fire the KDS emit. Absent and
/// explicit-null optionals stay valid (legacy/single-store).
#[test]
fn course_shape_with_malformed_optional_fields_is_other() {
    for extra in [
        r#","store_id":7"#,
        r#","store_id":"""#,
        r#","store_id":" store-1""#,
        r#","store_id":"store\u0001-1""#,
        r#","store_id":{}"#,
        r#","display_number":0"#,
        r#","display_number":-1"#,
        r#","display_number":1.5"#,
        r#","display_number":"42""#,
        r#","display_number":{}"#,
        r#","display_number":9223372036854775808"#,
    ] {
        assert_other(&format!(
            r#"{{"sale_id":"s-1","course_id":"main","items":[] {extra}}}"#
        ));
    }
    assert_course_fired(
        r#"{"sale_id":"s-1","store_id":null,"course_id":"main","display_number":null,"items":[]}"#,
    );
    assert_course_fired(
        r#"{"sale_id":"s-1","store_id":"store-1","course_id":"main","display_number":42,"items":[]}"#,
    );
}

/// An explicit tag names the event, it does not authenticate the
/// payload: raw LAN lines are cleartext, so any device on the store
/// network can add `type`/`event` to a malformed payload. A tagged
/// payload must therefore pass the same producer-shape gate as an
/// untagged one -- otherwise every shape refusal above is bypassed
/// by adding the tag, and a control-char id or impossible qty rides
/// verbatim into the tablet UI. A tag whose payload matches only the
/// other kind is likewise Other: the tag selects the shape, it does
/// not fall through to the opposite classification.
#[test]
fn tagged_payload_with_malformed_shape_is_other() {
    assert_other(
        r#"{"type":"order.course_fired","sale_id":"s\u0001-1","course_id":"main","items":[]}"#,
    );
    assert_other(
        r#"{"type":"order.course_fired","sale_id":"s-1","course_id":"main","items":[{"sku":"SKU-1","qty":-1,"name":"Soup"}]}"#,
    );
    assert_other(r#"{"event":"order.course_fired"}"#);
    assert_other(
        r#"{"type":"sale.completed","sale_id":"s-1","line_items":[],"total_minor":-1,"currency":"IDR"}"#,
    );
    assert_other(r#"{"type":"sale.completed"}"#);
    // Tag selects its own shape: a sale-shaped payload tagged as a
    // course (and vice versa) is not reclassified by shape.
    assert_other(
        r#"{"type":"order.course_fired","sale_id":"s-1","line_items":[],"total_minor":1,"currency":"IDR"}"#,
    );
    assert_other(r#"{"type":"sale.completed","sale_id":"s-1","course_id":"main","items":[]}"#);
    // A tagged payload in genuine producer shape still classifies.
    assert_course_fired(
        r#"{"type":"order.course_fired","sale_id":"s-1","course_id":"main","items":[]}"#,
    );
    assert_sale_completed(
        r#"{"event":"sale.completed","sale_id":"s-1","line_items":[],"total_minor":1,"currency":"IDR"}"#,
    );
}

/// The announcement payload is built from the judged producer fields
/// only. Raw lines are cleartext, and the UI speaks `payload.course`
/// (`useKdsRealtime` / `KdsScreen.handleCourseFired`) -- a field the
/// producer never sends (it sends `course_id`). Carrying the frame
/// verbatim therefore let any device on the store network add a
/// `course` string of its choosing and have the tablet speak it,
/// while a genuine frame never spoke its course at all. Unknown
/// top-level and per-item fields are dropped, and `course` is the
/// judged `course_id`.
#[test]
fn course_fired_announcement_carries_only_judged_fields() {
    let value = assert_course_fired(
        r#"{"type":"order.course_fired","sale_id":"s-1","store_id":"store-1","course_id":"main","course":"forged announcement","display_number":42,"note":"extra","items":[{"sku":"SKU-1","qty":1,"name":"Soup","course":"nested forged"}]}"#,
    );
    assert_eq!(value["course"], "main");
    assert_eq!(value["course_id"], "main");
    assert_eq!(value["sale_id"], "s-1");
    assert_eq!(value["store_id"], "store-1");
    assert_eq!(value["display_number"], 42);
    assert_eq!(value["type"], "order.course_fired");
    assert!(
        value.get("note").is_none(),
        "unknown fields must not ride into the UI: {value}"
    );
    assert!(
        value["items"][0].get("course").is_none(),
        "unknown item fields must not ride into the UI: {value}"
    );
    assert_eq!(value["items"][0]["name"], "Soup");
    // A genuine untagged frame gains the spoken course from its
    // judged course_id, with no display number invented.
    let value = assert_course_fired(r#"{"sale_id":"s-1","course_id":"dessert","items":[]}"#);
    assert_eq!(value["course"], "dessert");
    assert!(value.get("display_number").is_none());
}
