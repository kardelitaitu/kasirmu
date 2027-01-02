/*
last audited 25-07-26 by RSA-Agent (modules-crm slice A: repository verified)
crate: modules-crm | status: SAFE | lint: CLEAN
findings: clean parameterized customer queries
next: none | perf: N/A
*/
//! CRM Repository — database persistence for customer profiles.

use crate::error::CrmError;
use crate::models::Customer;
use foundation::{Email, Phone};
use kasirmu_core::db::Store;
use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};
use rusqlite::{Connection, Transaction};

/// The crm module's own namespace id, as the ownership map names it.
const OWNER: ModuleId = ModuleId("crm");

/// The module's own manifest, embedded so the runtime grant set is derived from
/// the same declaration the governance checker reads (Phase 4 P4.1 item 2).
const MANIFEST: &str = include_str!("../manifest.json");

/// Database repository for customer records.
///
/// Phase 3 P3.2: reads and writes go through a [`NamespacedStore`] scoped to the
/// `crm` namespace rather than a bare `&Connection`, so every statement is
/// checked against `modules/ownership.json` before it runs. `crm` owns
/// `customers` and declares no foreign read, so its embedded manifest
/// (Phase 4 P4.1) yields no grant.
pub struct CrmRepository<'a> {
    ns: NamespacedStore<'a>,
}

/// Canonicalise one supplied or stored stamp to the UTC-millisecond
/// form every door writes, refusing a spelling that is not a real
/// RFC 3339 instant inside the canonical stamp space. Empty or
/// whitespace-only means absent (`None`); each caller decides what
/// absence means at its door. Shared by create and read so the two
/// doors cannot drift on what a stamp is.
fn canonical_stamp(
    field: &'static str,
    raw: &str,
    customer_id: &str,
) -> Result<Option<(String, chrono::DateTime<chrono::Utc>)>, CrmError> {
    if raw.trim().is_empty() {
        Ok(None)
    } else if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(raw) {
        let instant = parsed.with_timezone(&chrono::Utc);
        // The canonical form must stay inside the stamp space
        // every other door writes: an offset can push the UTC
        // instant into an expanded year (10000, or before 0000)
        // whose spelling sorts before every digit-year stamp and
        // cannot be re-supplied to this door, and a leap second
        // canonicalises to `:60`, which downstream readers such
        // as JS `Date` reject. Refuse both by field name.
        use chrono::Datelike;
        if !(0..=9999).contains(&instant.year())
            || instant.timestamp_subsec_nanos() >= 1_000_000_000
        {
            return Err(CrmError::validation(
                field,
                format!(
                    "customer {} carries {field} {raw:?} outside the canonical UTC timestamp range",
                    customer_id
                ),
            ));
        }
        // Coherence is judged on the canonical instant that is
        // stored, not the supplied precision: a microsecond pair
        // canonicalising to one millisecond is coherent, and
        // comparing raw instants would refuse it while naming two
        // identical canonical stamps as inverted.
        let canonical =
            chrono::DateTime::from_timestamp_millis(instant.timestamp_millis()).unwrap_or(instant);
        Ok(Some((
            canonical.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            canonical,
        )))
    } else {
        Err(CrmError::validation(
            field,
            format!(
                "customer {} carries invalid {field} {raw:?}; expected an RFC 3339 timestamp",
                customer_id
            ),
        ))
    }
}

/// Read one stored TEXT column, refusing a non-text stored value by
/// field name. SQLite type affinity lets a BLOB sit in a TEXT column;
/// projecting it through `row.get::<String>` surfaces a transient
/// database error a caller would retry, while every other stored
/// garbage value in these fields refuses as validation naming the
/// field. Type garbage is the same stored corruption, so it gets the
/// same classification.
fn stored_text(
    row: &rusqlite::Row<'_>,
    index: usize,
    field: &'static str,
) -> Result<String, CrmError> {
    match row.get::<_, rusqlite::types::Value>(index)? {
        rusqlite::types::Value::Text(text) => Ok(text),
        _ => Err(CrmError::validation(
            field,
            format!("stored customer {field} is not text"),
        )),
    }
}

/// Read one stored balance column, refusing a non-integer stored value
/// by field name. Type affinity lets a REAL or TEXT value sit in an
/// INTEGER column; that is stored garbage in a money field, so it
/// refuses as validation like the create door refuses a negative
/// balance, never as a transient database error. A stored negative
/// integer still floors at zero, the projection every read door gives.
fn stored_balance(
    row: &rusqlite::Row<'_>,
    index: usize,
    field: &'static str,
    customer_id: &str,
) -> Result<i64, CrmError> {
    match row.get::<_, rusqlite::types::Value>(index)? {
        rusqlite::types::Value::Integer(value) => Ok(value.max(0)),
        _ => Err(CrmError::validation(
            field,
            format!("customer {customer_id} carries a non-integer stored {field}"),
        )),
    }
}

/// Whether a customer identity (id or display name) is effectively
/// blank: built only from characters that render as nothing.
///
/// `foundation::validate_identity_exact` refuses blank, padded and
/// control-bearing ids, but format characters are neither whitespace
/// nor controls in Rust, so an id of zero-width/BOM/bidi/braille-blank
/// characters alone planted a customer that renders blank in every
/// list while carrying loyalty points and lifetime spend, resolvable
/// by whoever presents that effectively blank spelling. The loyalty
/// and terminal doors already refuse this class at their balance and
/// identity lookups; the doors that plant and project the same
/// balance apply the same supplement over
/// `foundation::identity::is_blank_identity`. A visible character
/// alongside format characters stays a real, byte-exact identity.
/// When the foundation set is widened to cover these, this supplement
/// can go.
fn is_blank_customer_identity(identity: &str) -> bool {
    fn renders_as_nothing(c: char) -> bool {
        matches!(
            c,
            '\u{034f}'
                | '\u{061c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{17b4}'
                | '\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200e}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2061}'..='\u{2064}'
                | '\u{2066}'..='\u{206f}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{ffa0}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0001}'
                | '\u{e0020}'..='\u{e007f}'
                | '\u{e0100}'..='\u{e01ef}'
        )
    }
    let stripped: String = identity
        .chars()
        .filter(|c| !renders_as_nothing(*c))
        .collect();
    foundation::identity::is_blank_identity(&stripped)
}

/// Whether a live and/or an erased stored id bearing on `id` is
/// edged with NUL (alone or mixed with other edge whitespace or
/// controls).
///
/// SQLite `TRIM` is NUL-blind — both its subject and its trim set
/// stop at the first NUL byte — so the SQL twin predicates in the
/// read and create doors cannot judge a `cust-1<NUL>` spelling,
/// even though it is the same non-canonical bearing identity as a
/// padded or control-edged one. This scan fetches only text ids
/// whose hex carries a `00` pair (a superset of the NUL-bearing
/// spellings; a `00` spanning a byte boundary is a false candidate
/// the Rust judgement below discards) and strips edge whitespace
/// and edge controls in Rust, where NUL is an ordinary control
/// character. An interior NUL stays part of the spelling and bears
/// on nothing. The verdict can only turn an absent or present
/// answer into a refusal, never present a balance the SQL counts
/// did not judge.
fn nul_edged_twin_presence(ns: &NamespacedStore<'_>, id: &str) -> Result<(bool, bool), CrmError> {
    let candidates = ns.own().query(
        "SELECT CAST(id AS BLOB), erased_at FROM customers
          WHERE typeof(id) = 'text'
            AND id <> ?1 COLLATE BINARY
            AND hex(id) LIKE '%00%'",
        rusqlite::params![id],
        |row| {
            Ok((
                row.get::<_, Vec<u8>>(0)?,
                row.get::<_, rusqlite::types::Value>(1)?,
            ))
        },
    )?;
    let mut live = false;
    let mut erased = false;
    for (stored_bytes, erased_at) in candidates {
        let Ok(stored) = std::str::from_utf8(&stored_bytes) else {
            continue;
        };
        if !stored.contains('\0') {
            continue;
        }
        let bearing_core = stored.trim_matches(|c: char| c.is_whitespace() || c.is_control());
        if bearing_core == id {
            if matches!(erased_at, rusqlite::types::Value::Null) {
                live = true;
            } else {
                erased = true;
            }
        }
    }
    Ok((live, erased))
}

impl<'a> CrmRepository<'a> {
    /// Create a new `CrmRepository` over the module's own namespace.
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            ns: NamespacedStore::new(
                Store::new(conn),
                OWNER,
                Grants::from_manifest_json(OWNER, MANIFEST),
            ),
        }
    }

    /// Retrieve a customer by ID.
    ///
    /// An erased customer reads as absent: erasure keeps the row only so
    /// ledger references stay intact, and every other customer-facing door
    /// (list, search, update, loyalty projection) already treats the
    /// tombstone as retired. Returning the scrubbed row here would let a
    /// caller re-attach activity to an identity that was erased.
    ///
    /// The id comparison pins `COLLATE BINARY` explicitly, the twin of
    /// the terminal lookup: the match must not loosen to whatever
    /// collation a rebuilt/restored table declares, or a case-variant
    /// spelling (`COLLATE NOCASE`) or a padded spelling (`COLLATE
    /// RTRIM`) would resolve the row — loyalty points and lifetime
    /// spend included — that the exact spelling alone may name.
    ///
    /// A live row beside an erased twin refuses the same way, the
    /// read twin of the create door's erased-id refusal: filtering
    /// tombstones out before judging multiplicity presented the live
    /// row — balances included — for an id erasure retired
    /// permanently, whenever a rebuilt/restored table without the
    /// primary key held both rows. Any erased row beside a live one
    /// retires the identity in any scan order and however many
    /// tombstones precede the live row; erased rows alone still
    /// read absent above. The verdict counts every matching row in
    /// the same statement that fetches the single live row it may
    /// present, so no erased twin can hide behind a row limit and
    /// the counts cannot drift from the fetched row between
    /// statements.
    ///
    /// A stored id carrying the same spelling in a non-text SQLite
    /// type is the same identity wearing a type variant: a BLOB id
    /// sits in the TEXT primary key untouched by affinity, and an
    /// INTEGER id survives in a rebuilt table whose id column lost
    /// its type name. Neither compares equal to the text spelling,
    /// so an exact-match-only door reads the balance-bearing row
    /// as absent and invites a duplicate create under one rendered
    /// id. A live variant refuses by field name, an erased variant
    /// beside a live row retires the identity like an exact erased
    /// twin, and an erased variant alone still reads absent. An
    /// integral REAL id (`1234.0` in a column that lost its type
    /// name) is that integer identity in a float spelling: its text
    /// rendering is `1234.0`, never the canonical `1234` a caller
    /// presents, so it is judged by its exact integer value; a
    /// fractional REAL is a different identity and matches nothing.
    /// The variant counts ride the same statement as the exact counts;
    /// the no-live-row branch re-checks for a live variant alone,
    /// which can only turn an absent verdict into a refusal, never
    /// present a balance the first statement did not judge.
    ///
    /// A stored id padded with whitespace is the same rendered
    /// identity in a non-canonical text spelling: the create door
    /// refuses a padded id, so the row is legacy/mirrored material,
    /// yet it carries the same balances under a spelling no canonical
    /// lookup names. It is judged exactly like a type variant above
    /// — a live padded twin refuses, an erased padded twin beside a
    /// live row retires the identity, an erased padded row alone
    /// reads absent — or the exact door would read the padded row
    /// as absent and invite a duplicate create under one rendered
    /// id. The trim set is the Unicode whitespace the identity seam
    /// trims, so a tab- or NBSP-padded twin cannot slip past a
    /// space-only trim; a padded caller spelling still reads absent,
    /// because the twin predicate trims the stored spelling to the
    /// exact id presented, never the other way round. Edge control
    /// characters bear the same way — the bearing core the identity
    /// seam defines strips edge whitespace and edge controls — since
    /// the create door refuses any control-bearing id, so a stored
    /// `cust-1<ESC>` is the same non-canonical legacy spelling as a
    /// padded one; an interior control stays part of the spelling
    /// and bears on nothing. A NUL edge bears the same way, but
    /// SQLite `TRIM` is NUL-blind, so that spelling is judged by
    /// the Rust-side scan in `nul_edged_twin_presence` instead.
    ///
    /// More than one live row carrying the id refuses as an ambiguous
    /// identity, the twin of the terminal lookup: the id column is
    /// the primary key, so duplicates mean the table was
    /// rebuilt/restored outside the writers, and the rows can
    /// disagree on the loyalty points and lifetime spend — answering
    /// with whichever row scans first would present one customer's
    /// balance as the other's.
    pub fn get_customer(&self, id: &str) -> Result<Option<Customer>, CrmError> {
        // NULL is the only live spelling of `erased_at`: any
        // non-NULL value (blank, BLOB, number) is a tombstone,
        // judged exactly as the create door judges it, so the
        // counts split on `IS NULL` and a tombstone's scrubbed
        // fields are never decoded — they may not satisfy the
        // live-row projections below, and they must not turn an
        // erased-only read from absent into an error.
        let rows = self.ns.own().query_try(
            "SELECT id, name, email, phone, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at,
                    (SELECT COUNT(*) FROM customers
                      WHERE id = ?1 COLLATE BINARY AND erased_at IS NULL),
                    (SELECT COUNT(*) FROM customers
                      WHERE id = ?1 COLLATE BINARY AND erased_at IS NOT NULL),
                    (SELECT COUNT(*) FROM customers
                      WHERE ((typeof(id) <> 'text'
                              AND CAST(id AS TEXT) = ?1 COLLATE BINARY)
                             OR (typeof(id) = 'real'
                                 AND id = CAST(id AS INTEGER)
                                 AND CAST(CAST(id AS INTEGER) AS TEXT)
                                     = ?1 COLLATE BINARY)
                             OR (typeof(id) = 'text'
                                 AND id <> ?1 COLLATE BINARY
                                 AND TRIM(id, char(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
                                              13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
                                              24, 25, 26, 27, 28, 29, 30, 31, 32, 127, 128,
                                              129, 130, 131, 132, 133, 134, 135, 136, 137,
                                              138, 139, 140, 141, 142, 143, 144, 145, 146,
                                              147, 148, 149, 150, 151, 152, 153, 154, 155,
                                              156, 157, 158, 159, 160, 5760, 8192, 8193,
                                              8194, 8195, 8196, 8197, 8198, 8199, 8200,
                                              8201, 8202, 8232, 8233, 8239, 8287, 12288))
                                     = ?1 COLLATE BINARY))
                        AND erased_at IS NULL),
                    (SELECT COUNT(*) FROM customers
                      WHERE ((typeof(id) <> 'text'
                              AND CAST(id AS TEXT) = ?1 COLLATE BINARY)
                             OR (typeof(id) = 'real'
                                 AND id = CAST(id AS INTEGER)
                                 AND CAST(CAST(id AS INTEGER) AS TEXT)
                                     = ?1 COLLATE BINARY)
                             OR (typeof(id) = 'text'
                                 AND id <> ?1 COLLATE BINARY
                                 AND TRIM(id, char(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12,
                                              13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23,
                                              24, 25, 26, 27, 28, 29, 30, 31, 32, 127, 128,
                                              129, 130, 131, 132, 133, 134, 135, 136, 137,
                                              138, 139, 140, 141, 142, 143, 144, 145, 146,
                                              147, 148, 149, 150, 151, 152, 153, 154, 155,
                                              156, 157, 158, 159, 160, 5760, 8192, 8193,
                                              8194, 8195, 8196, 8197, 8198, 8199, 8200,
                                              8201, 8202, 8232, 8233, 8239, 8287, 12288))
                                     = ?1 COLLATE BINARY))
                        AND erased_at IS NOT NULL)
             FROM customers WHERE id = ?1 COLLATE BINARY AND erased_at IS NULL LIMIT 1",
            rusqlite::params![id],
            |row| -> Result<(Customer, i64, i64, i64, i64), CrmError> {
                // A non-text stored contact (a BLOB in a TEXT column)
                // is unparseable contact data, so it projects absent
                // under the same contract as invalid text rather than
                // failing the whole record as a database error.
                let email = match row.get::<_, rusqlite::types::Value>(2)? {
                    rusqlite::types::Value::Text(e) => Email::new(e).ok(),
                    _ => None,
                };
                let phone = match row.get::<_, rusqlite::types::Value>(3)? {
                    rusqlite::types::Value::Text(p) => Phone::new(p).ok(),
                    _ => None,
                };

                // `currency` labels `total_spent_minor`, so a stored code
                // that does not parse must not project verbatim beside
                // the balance: a blank or garbage label re-denominates
                // the spend for every reader. Refuse by field name, the
                // classification the create door gives the same value;
                // an unambiguous legacy spelling (lowercase, padded)
                // canonicalises exactly as create canonicalises it.
                let customer_id = stored_text(row, 0, "id")?;
                // The id is the identity the balances below attach to,
                // so a stored blank, padded, or control-bearing id
                // must not resolve: the create door refuses the same
                // value by field name, and answering it would hand
                // every blank-id caller the same shared customer —
                // loyalty points and lifetime spend included. A
                // padded spelling naming no row still reads absent
                // (exact-id lookup); only a matching stored row
                // refuses, through the same identity seam the
                // terminal/inventory lookups use.
                foundation::validate_identity_exact("id", &customer_id).map_err(|err| {
                    CrmError::validation(err.field, format!("customer {}", err.message))
                })?;
                if is_blank_customer_identity(&customer_id) {
                    return Err(CrmError::validation(
                        "id",
                        "customer id must not be blank or contain only invisible characters"
                            .to_owned(),
                    ));
                }
                // The name is the identity the balances below attach to,
                // so a stored blank or overlong name must not project as
                // a customer no door can plant or re-save: the create
                // door refuses the same values by field name. A padded
                // spelling canonicalises trimmed, exactly as create
                // stores it, rather than reading as a second identity
                // beside the trimmed one, and the cap counts the
                // trimmed characters create counts.
                let stored_name = stored_text(row, 1, "name")?;
                let name = stored_name.trim();
                if name.is_empty() {
                    return Err(CrmError::validation(
                        "name",
                        format!("customer {customer_id} carries a blank stored name"),
                    ));
                }
                // An invisible-only name is the same blank identity
                // with a spelling the trim cannot see: it renders as
                // nothing beside the balances below, indistinguishable
                // from every other blank-rendering customer, exactly
                // as an invisible-only id does above. The terminal
                // door refuses an invisible-only stored name the same
                // way; a visible character alongside format characters
                // stays a real name.
                if is_blank_customer_identity(name) {
                    return Err(CrmError::validation(
                        "name",
                        format!(
                            "customer {customer_id} carries a stored name of only invisible characters"
                        ),
                    ));
                }
                // A control-bearing stored name is garbled identity
                // material the trim cannot repair (it strips only the
                // edges): an interior ESC is a printer command when
                // the name is forwarded to a printed customer
                // document and an interior newline forges an extra
                // line beside the balances below, exactly the class
                // the inventory stored-name door refuses. Refuse by
                // field name without echoing the stored value;
                // interior plain space and non-ASCII letters stay
                // legitimate.
                if name.chars().any(char::is_control) {
                    return Err(CrmError::validation(
                        "name",
                        format!(
                            "customer {customer_id} carries a stored name containing control characters"
                        ),
                    ));
                }
                if name.chars().count() > 255 {
                    return Err(CrmError::validation(
                        "name",
                        format!(
                            "customer {customer_id} carries a stored name of {} characters; a customer name must not exceed 255 characters",
                            name.chars().count()
                        ),
                    ));
                }
                let name = name.to_owned();
                let stored_currency = stored_text(row, 6, "currency")?;
                let currency = match stored_currency.trim().parse::<foundation::Currency>() {
                    Ok(parsed) => parsed.to_string(),
                    Err(_) => {
                        return Err(CrmError::validation(
                            "currency",
                            format!(
                                "customer {customer_id} carries invalid stored currency code {stored_currency:?}"
                            ),
                        ));
                    }
                };

                // The stamps order this identity against every other
                // record, so a stored garbage, blank, or inverted pair
                // must not project verbatim: a non-timestamp sorts
                // lexicographically among real stamps and parses as
                // invalid downstream. Refuse by field name, the
                // classification the create door gives the same value,
                // through the same canonicaliser create uses; an
                // unambiguous offset or non-millisecond spelling
                // canonicalises exactly as create canonicalises it.
                let stored_created = stored_text(row, 8, "created_at")?;
                let stored_updated = stored_text(row, 9, "updated_at")?;
                let (created_at, created) =
                    match canonical_stamp("created_at", &stored_created, &customer_id)? {
                        Some(stamp) => stamp,
                        None => {
                            return Err(CrmError::validation(
                                "created_at",
                                format!(
                                    "customer {customer_id} carries a blank stored created_at"
                                ),
                            ));
                        }
                    };
                let (updated_at, updated) =
                    match canonical_stamp("updated_at", &stored_updated, &customer_id)? {
                        Some(stamp) => stamp,
                        None => {
                            return Err(CrmError::validation(
                                "updated_at",
                                format!(
                                    "customer {customer_id} carries a blank stored updated_at"
                                ),
                            ));
                        }
                    };
                if updated < created {
                    return Err(CrmError::validation(
                        "updated_at",
                        format!(
                            "customer {customer_id} carries updated_at {updated_at} before created_at {created_at}"
                        ),
                    ));
                }

                let loyalty_points = stored_balance(row, 4, "loyalty_points", &customer_id)?;
                let total_spent_minor =
                    stored_balance(row, 5, "total_spent_minor", &customer_id)?;
                let notes = stored_text(row, 7, "notes")?;
                Ok((
                    Customer {
                        id: customer_id,
                        name,
                        email,
                        phone,
                        loyalty_points,
                        total_spent_minor,
                        currency,
                        notes,
                        created_at,
                        updated_at,
                    },
                    row.get(10)?,
                    row.get(11)?,
                    row.get(12)?,
                    row.get(13)?,
                ))
            },
        )?;
        let Some((customer, live_rows, erased_rows, variant_live, variant_erased)) =
            rows.into_iter().next()
        else {
            let variant_live = self.ns.own().query(
                "SELECT COUNT(*) FROM customers
                  WHERE ((typeof(id) <> 'text'
                          AND CAST(id AS TEXT) = ?1 COLLATE BINARY)
                         OR (typeof(id) = 'real'
                             AND id = CAST(id AS INTEGER)
                             AND CAST(CAST(id AS INTEGER) AS TEXT)
                                 = ?1 COLLATE BINARY)
                         OR (typeof(id) = 'text'
                             AND id <> ?1 COLLATE BINARY
                             AND TRIM(id, char(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13,
                                          14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25,
                                          26, 27, 28, 29, 30, 31, 32, 127, 128, 129, 130,
                                          131, 132, 133, 134, 135, 136, 137, 138, 139, 140,
                                          141, 142, 143, 144, 145, 146, 147, 148, 149, 150,
                                          151, 152, 153, 154, 155, 156, 157, 158, 159, 160,
                                          5760, 8192, 8193, 8194, 8195, 8196, 8197, 8198,
                                          8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287,
                                          12288))
                                 = ?1 COLLATE BINARY))
                    AND erased_at IS NULL",
                rusqlite::params![id],
                |row| row.get::<_, i64>(0),
            )?;
            let (nul_live, _) = nul_edged_twin_presence(&self.ns, id)?;
            if variant_live.into_iter().next().unwrap_or(0) > 0 || nul_live {
                return Err(CrmError::validation(
                    "id",
                    format!(
                        "customer id {id} is stored in a non-canonical form; identity is ambiguous"
                    ),
                ));
            }
            return Ok(None);
        };
        if live_rows > 1 {
            return Err(CrmError::validation(
                "id",
                format!("customer id {id} matches more than one row; identity is ambiguous"),
            ));
        }
        let (nul_live, nul_erased) = nul_edged_twin_presence(&self.ns, id)?;
        if erased_rows > 0 || variant_erased > 0 || nul_erased {
            return Err(CrmError::validation(
                "id",
                format!("customer {id} has been erased and its id cannot be reused"),
            ));
        }
        if variant_live > 0 || nul_live {
            return Err(CrmError::validation(
                "id",
                format!(
                    "customer id {id} is stored in a non-canonical form; identity is ambiguous"
                ),
            ));
        }
        Ok(Some(customer))
    }

    /// Insert a customer inside a transaction.
    pub fn create_customer_tx(
        &self,
        tx: &Transaction,
        customer: &Customer,
    ) -> Result<(), CrmError> {
        // Twin parity with the kasirpkg/bridge import doors, which refuse a
        // negative customer balance by name: a balance cannot be negative,
        // and planting one here would store a value every read must floor.
        if customer.loyalty_points < 0 {
            return Err(CrmError::validation(
                "loyalty_points",
                format!(
                    "customer {} carries negative loyalty points ({}); a customer balance cannot be negative",
                    customer.id, customer.loyalty_points
                ),
            ));
        }
        if customer.total_spent_minor < 0 {
            return Err(CrmError::validation(
                "total_spent_minor",
                format!(
                    "customer {} carries negative total spent ({}); a customer balance cannot be negative",
                    customer.id, customer.total_spent_minor
                ),
            ));
        }
        // Twin parity with the kasirmu-core and bridge create doors: a blank,
        // padded, or control-bearing id plants an unreachable or duplicate
        // identity, a blank or overlong name plants an unnamed customer,
        // and `currency` labels
        // `total_spent_minor`, so it is stored as the canonical uppercase
        // code or refused — never verbatim garbage.
        foundation::validate_identity_exact("id", &customer.id)
            .map_err(|err| CrmError::validation(err.field, format!("customer {}", err.message)))?;
        if is_blank_customer_identity(&customer.id) {
            return Err(CrmError::validation(
                "id",
                "customer id must not be blank or contain only invisible characters",
            ));
        }
        let name = customer.name.trim();
        if name.is_empty() {
            return Err(CrmError::validation(
                "name",
                "customer name must not be empty",
            ));
        }
        // An invisible-only name plants the blank-rendering identity
        // the read door refuses above: a balance-bearing customer no
        // list or search result can tell from another blank row.
        if is_blank_customer_identity(name) {
            return Err(CrmError::validation(
                "name",
                "customer name must not contain only invisible characters",
            ));
        }
        // A control-bearing name plants the garbled identity the
        // read door refuses above: trimming strips only the edges,
        // so an interior ESC (a printer command when forwarded to
        // a printed customer document) or newline (a forged extra
        // line beside the balance) would persist verbatim.
        if name.chars().any(char::is_control) {
            return Err(CrmError::validation(
                "name",
                "customer name must not contain control characters",
            ));
        }
        if name.chars().count() > 255 {
            return Err(CrmError::validation(
                "name",
                format!(
                    "customer name must not exceed 255 characters, got {}",
                    name.chars().count()
                ),
            ));
        }
        let currency = match customer.currency.trim().parse::<foundation::Currency>() {
            Ok(parsed) => parsed.to_string(),
            Err(_) => {
                return Err(CrmError::validation(
                    "currency",
                    format!(
                        "customer {} carries invalid currency code {:?}",
                        customer.id, customer.currency
                    ),
                ));
            }
        };
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        // A supplied stamp is preserved as an instant (restore-style
        // create), so it must be a real RFC 3339 instant, and it is stored
        // in the canonical UTC-millisecond form every other door stamps:
        // an offset or non-millisecond spelling stored verbatim would break
        // the lexicographic ordering downstream readers rely on (the sync
        // settings twin normalises for exactly this reason). Empty or
        // whitespace-only means absent. A supplied pair whose updated
        // instant precedes its created instant is incoherent and refuses
        // rather than planting an inverted record. A one-sided stamp
        // mirrors onto the absent side instead of stamping it at insert:
        // insert-time stamping inverts the pair whenever the supplied
        // updated instant is in the past or the supplied created instant
        // is in the future, and fabricates a fresh modification time a
        // restore never claimed. Only a pair with neither stamp supplied
        // is stamped at insert.
        let supplied_created = canonical_stamp("created_at", &customer.created_at, &customer.id)?;
        let supplied_updated = canonical_stamp("updated_at", &customer.updated_at, &customer.id)?;
        let (created_at, updated_at) = match (supplied_created, supplied_updated) {
            (Some((created_at, created)), Some((updated_at, updated))) => {
                if updated < created {
                    return Err(CrmError::validation(
                        "updated_at",
                        format!(
                            "customer {} carries updated_at {updated_at} before created_at {created_at}",
                            customer.id
                        ),
                    ));
                }
                (created_at, updated_at)
            }
            (Some((created_at, _)), None) => (created_at.clone(), created_at),
            (None, Some((updated_at, _))) => (updated_at.clone(), updated_at),
            (None, None) => (now.clone(), now),
        };
        // The transaction is a property of the connection, not this handle: a
        // store over the same transaction writes inside it. We build the store
        // from the passed `tx` so the statement is namespace-checked in exactly
        // the same way as `get_customer`.
        let ns = NamespacedStore::new(
            Store::new(tx),
            OWNER,
            Grants::from_manifest_json(OWNER, MANIFEST),
        );
        // An erased id is retired permanently, so recreating it is a
        // validation refusal naming the id — the same classification the
        // core update door gives an edit over a tombstone — never the
        // generic storage conflict a live duplicate produces. A caller
        // that retries storage failures would otherwise burn retries on
        // an identity that can never plant again. The check rides the
        // caller's transaction; a tombstone planted concurrently after
        // it still refuses at the primary key, so no interleaving
        // resurrects the erased customer.
        // The comparison pins `COLLATE BINARY` like the read door: a
        // case-variant of an erased id is a different identity, so it
        // must not earn the erased-id refusal under a rebuilt table's
        // `COLLATE NOCASE` — it meets the storage conflict a live
        // duplicate meets, and no spelling plants over the tombstone.
        // Read the stamp as a raw value, not `Option<String>`: type
        // affinity lets a BLOB/INTEGER/REAL sit in this TEXT column,
        // and NULL is the only live spelling, so any non-NULL value
        // is a tombstone. Decoding as text would surface that stored
        // corruption as a transient database error a caller retries
        // forever, instead of the permanent refusal below.
        // Every matching row is judged, not the first the scan
        // returns: in a rebuilt/restored table without the primary
        // key a live row can sit beside the tombstone, and reading
        // only the first row would plant over the erased identity
        // whenever the live twin scanned first. Any erased row
        // retires the id, in either scan order. A matching row
        // wearing a non-text type (a BLOB id affinity never
        // converts, an INTEGER id in a rebuilt table whose id
        // column lost its type name) is judged the same way: it
        // never compares equal to the text spelling, so an
        // exact-only scan would plant a second balance-bearing
        // row under one rendered id, or reuse an erased id whose
        // tombstone wears the variant. An integral REAL id is
        // judged by its exact integer value for the same reason:
        // `1234.0` renders as text `1234.0`, never the canonical
        // `1234`, while a fractional REAL names a different
        // identity and blocks nothing. A whitespace-padded text id
        // is judged the same way for the same reason: it renders as
        // the exact id, no canonical door can name it, and planting
        // beside it (or reusing its erased spelling) would split or
        // resurrect one rendered identity. An edge-control spelling
        // (`cust-1<ESC>`) is judged the same way: create refuses any
        // control-bearing id, so it is equally non-canonical legacy
        // material bearing on the exact identity, while an interior
        // control remains part of a distinct spelling. A NUL edge
        // bears the same way, but SQLite `TRIM` is NUL-blind, so
        // that spelling is judged by the Rust-side scan in
        // `nul_edged_twin_presence` over this same transaction.
        let existing_rows = ns.own().query(
            "SELECT erased_at FROM customers
              WHERE id = ?1 COLLATE BINARY
                 OR (typeof(id) <> 'text'
                     AND CAST(id AS TEXT) = ?1 COLLATE BINARY)
                 OR (typeof(id) = 'real'
                     AND id = CAST(id AS INTEGER)
                     AND CAST(CAST(id AS INTEGER) AS TEXT)
                         = ?1 COLLATE BINARY)
                 OR (typeof(id) = 'text'
                     AND id <> ?1 COLLATE BINARY
                     AND TRIM(id, char(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
                                  16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 29,
                                  30, 31, 32, 127, 128, 129, 130, 131, 132, 133, 134, 135,
                                  136, 137, 138, 139, 140, 141, 142, 143, 144, 145, 146,
                                  147, 148, 149, 150, 151, 152, 153, 154, 155, 156, 157,
                                  158, 159, 160, 5760, 8192, 8193, 8194, 8195, 8196, 8197,
                                  8198, 8199, 8200, 8201, 8202, 8232, 8233, 8239, 8287,
                                  12288))
                         = ?1 COLLATE BINARY)",
            rusqlite::params![customer.id],
            |row| row.get::<_, rusqlite::types::Value>(0),
        )?;
        let (nul_live, nul_erased) = nul_edged_twin_presence(&ns, &customer.id)?;
        if nul_erased
            || existing_rows
                .iter()
                .any(|value| !matches!(value, rusqlite::types::Value::Null))
        {
            return Err(CrmError::validation(
                "id",
                format!(
                    "customer {} has been erased and its id cannot be reused",
                    customer.id
                ),
            ));
        }
        // A live row carrying the id is a duplicate create, which
        // the primary key normally reports as a storage conflict.
        // A rebuilt/restored table that lost the key would let the
        // insert below plant a second balance-bearing row under one
        // id, after which the read door refuses the identity as
        // ambiguous — a create reported as succeeded for a customer
        // no door can resolve. Produce the same storage conflict
        // the key would have, so the classification a live
        // duplicate gets does not depend on the rebuilt schema.
        if !existing_rows.is_empty() || nul_live {
            return Err(CrmError::Namespace(NamespaceError::Db(
                "UNIQUE constraint failed: customers.id".to_owned(),
            )));
        }
        ns.own().execute(
            "INSERT INTO customers (id, name, email, phone, loyalty_points, total_spent_minor, currency, notes, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            rusqlite::params![
                customer.id,
                name,
                customer.email.as_ref().map(|e| e.as_str()),
                customer.phone.as_ref().map(|p| p.as_str()),
                customer.loyalty_points,
                customer.total_spent_minor,
                currency,
                customer.notes,
                created_at,
                updated_at,
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
