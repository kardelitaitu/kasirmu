/*
last audited 25-07-26 by RSA-Agent (modules-terminal slice A: repository verified)
crate: modules-terminal | status: SAFE | lint: CLEAN
findings: clean parameterized terminal queries
next: none | perf: N/A
*/
//! Terminal Repository — database persistence layer for POS terminals.

use crate::error::TerminalError;
use crate::models::Terminal;
use foundation::identity::{is_blank_identity, present_verbatim, validate_identity_exact};
use kasirmu_core::db::Store;
use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespacedStore};
use rusqlite::Connection;

/// The terminal module's own namespace id, as the ownership map names it.
const OWNER: ModuleId = ModuleId("terminal");

/// The module's own manifest, embedded so the runtime grant set is derived from
/// the same declaration the governance checker reads (Phase 4 P4.1 item 2).
const MANIFEST: &str = include_str!("../manifest.json");

/// Database access repository for terminal records.
///
/// Phase 3 P3.2: the repository reaches the database through a
/// [`NamespacedStore`] scoped to the `terminal` namespace rather than a bare
/// `&Connection`. `terminal` owns the `terminals` table
/// (`modules/ownership.json`), so it holds no foreign grant; the grant set is
/// derived from the embedded manifest (Phase 4 P4.1) and every statement is
/// checked against the ownership map before it runs.
pub struct TerminalRepository<'a> {
    ns: NamespacedStore<'a>,
}

impl<'a> TerminalRepository<'a> {
    /// Create a new `TerminalRepository` over the module's own namespace.
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            ns: NamespacedStore::new(
                Store::new(conn),
                OWNER,
                Grants::from_manifest_json(OWNER, MANIFEST),
            ),
        }
    }

    /// Retrieve a terminal by ID.
    ///
    /// A well-formed id naming no row returns `Ok(None)`. A blank,
    /// whitespace-padded, or control-bearing id is refused instead:
    /// mint doors refuse such identities, so a row carrying one is
    /// legacy/mirrored material, and resolving it would hand every
    /// blank-id caller the same shared terminal identity — secret
    /// included. Interior plain space stays allowed so a stored
    /// legacy id carrying one can still exact-match. Same refusal
    /// shape as the inventory module lookup.
    ///
    /// An invisible-only id (zero-width space, BOM, word joiner —
    /// format characters that are neither whitespace nor control)
    /// refuses as the blank identity it is: it survives the
    /// exact-identity seam, yet presenting it presents nothing
    /// visible, so resolving a row keyed by it would hand the shared
    /// blank identity — secret included — to whoever sends the
    /// invisible spelling. The same refusal covers a stored
    /// invisible-only `name`/`device_id`, and an invisible-only
    /// stored secret reads absent like a blank one. Any visible
    /// character makes the spelling a real identity again, matched
    /// byte-exactly. The remaining renders-as-nothing spellings the
    /// foundation blank set does not name (braille blank, Hangul
    /// fillers, bidirectional marks, embeddings, overrides and
    /// isolates, shorthand and musical format controls, variation
    /// selectors, tag characters, and kin) refuse the same way, as
    /// the loyalty balance doors already apply: a device identity
    /// presenting nothing visible must never resolve the credential
    /// bound to it.
    ///
    /// A blank stored `terminal_secret` reads as absent (`None`), never
    /// `Some("")`: the core register/update doors land a blank secret
    /// as NULL, so such a row is legacy/mirrored material, and
    /// presenting it as a credential would let any blank presentation
    /// match it. A padded real secret is exact credential material and
    /// round-trips verbatim.
    ///
    /// A stored blank, whitespace-padded, or control-bearing
    /// `device_id` refuses the lookup outright, for the same reason
    /// the id argument does: the mint doors refuse such device
    /// identities, so the row is legacy/mirrored material, and
    /// answering it would present the shared blank device identity —
    /// secret and active flag included — to a caller whose binding
    /// check against a blank device id would then pass for anyone.
    /// Interior plain space stays allowed so a stored legacy
    /// hostname-style device id carrying one still resolves.
    ///
    /// A stored `is_active` outside {0, 1} refuses the lookup
    /// outright: every writer lands `i64::from(bool)` and the
    /// 20261229 CHECK refuses such a row at write, so one here is
    /// tampered/restored material, and reading any nonzero as active would present
    /// — secret included — a terminal the exact-match eligibility
    /// gates (`is_active = 1`) treat as inactive.
    ///
    /// A stored blank, whitespace-padded, or control-bearing `name`
    /// refuses the lookup outright as well: the core create/update
    /// doors refuse such a name, so the row is legacy/mirrored
    /// material, and the name is how an operator tells registers
    /// apart — answering it would present the secret for a terminal
    /// no report can attribute to a named register. Interior plain
    /// space stays allowed so a display name carrying one resolves.
    ///
    /// The comparison pins `COLLATE BINARY` explicitly: the match
    /// must not loosen to whatever collation a rebuilt/restored
    /// table declares, or a case-variant spelling (`COLLATE NOCASE`)
    /// or the unpadded spelling of a trailing-space stored id
    /// (`COLLATE RTRIM`) would resolve a terminal — secret included —
    /// that the exact spelling alone may name.
    ///
    /// Column affinity is the same loosening in another spelling, and
    /// the comparison alone cannot pin it: a rebuilt table declaring
    /// `id NUMERIC` stores a minted `00123` as the integer 123, and
    /// then both `123` and `00123` match that row in SQL despite
    /// `COLLATE BINARY`. What withholds the secret there is the
    /// projection: a non-TEXT stored id refuses naming the column,
    /// like every other mistyped column, instead of being cast or
    /// stringified into a spelling that would present the credential
    /// to a caller who named a different terminal. A numeric-stored
    /// row is rebuilt/restored material — writers land TEXT ids — so
    /// refusal, never a cast, is the exact-match verdict.
    ///
    /// More than one row carrying the id refuses as an ambiguous
    /// identity: the id column is the primary key, so duplicates mean the
    /// table was rebuilt/restored outside the writers, and the rows
    /// can disagree on the secret and active flag — answering with
    /// whichever row scans first could present a deactivated
    /// register as active, secret included. The query reads at most
    /// two rows, which is all the ambiguity verdict needs. The same
    /// verdict names the type-variant spellings of the id — a BLOB
    /// twin carrying the id bytes, an integer/real twin whose cast
    /// spelling is the id — because text equality never returns
    /// those rows, so without the claimant count the text row would
    /// present its secret while a second row claims the same
    /// identity under another storage type, exactly as the
    /// `device_id` claimant check below refuses. A type-variant row
    /// with no text twin still resolves for no spelling: the count
    /// only refuses beside the row the lookup would present.
    ///
    /// The same ambiguity verdict covers the row's `device_id`: it
    /// is UNIQUE in the schema and is the identity a physical device
    /// presents to bind to a terminal, so a second row carrying the
    /// same exact `device_id` (rebuilt/restored material) means two
    /// registers claim one device and can disagree on the secret
    /// and active flag — answering either would present a credential
    /// for a device identity that is not uniquely bound. The check
    /// is exact-match (`COLLATE BINARY`) like the id lookup: a
    /// case-variant `device_id` is a distinct identity under the
    /// schema's unique index and still resolves. At most two rows
    /// are read, which is all the verdict needs. The claimant count
    /// also names the type-variant spellings of the same claim — a
    /// BLOB twin carrying the device bytes, an integer/real twin
    /// whose cast spelling is the device identity — because text
    /// equality alone never matches those rows, and a rebuilt table
    /// without the UNIQUE declaration is exactly where such a twin
    /// can sit beside the text row it ambiguously binds.
    ///
    /// A refusal never carries the stored secret: every error this
    /// door returns names the field, column, or stored flag value
    /// that refused, never the credential stored beside it, so a
    /// refusal logged verbatim cannot leak the very secret the
    /// lookup withholds — the same redaction the `Terminal` Debug
    /// impl applies on the success path (MSL-9).
    pub fn get_terminal(&self, id: &str) -> Result<Option<Terminal>, TerminalError> {
        validate_terminal_identity("id", id)?;
        let rows: Vec<(Terminal, i64)> = self.ns.own().query(
            "SELECT id, name, device_id, terminal_secret, is_active, last_seen_at, metadata, created_at, updated_at
             FROM terminals WHERE id = ?1 COLLATE BINARY LIMIT 2",
            rusqlite::params![id],
            |row| {
                let is_active = row.get::<_, i64>(4)?;
                let terminal = Terminal {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    device_id: row.get(2)?,
                    terminal_secret: present_verbatim(row.get::<_, Option<String>>(3)?)
                        .filter(|secret| !is_blank_terminal_identity(secret)),
                    // Exact projection below, once the row is in hand:
                    // a corrupt flag refuses the lookup, secret included.
                    is_active: false,
                    last_seen_at: row.get(5)?,
                    metadata: row.get(6)?,
                    created_at: row.get(7)?,
                    updated_at: row.get(8)?,
                };
                Ok((terminal, is_active))
            },
        )?;
        if rows.len() > 1 {
            return Err(TerminalError::validation(
                "id",
                format!("terminal id {id} matches more than one row; identity is ambiguous"),
            ));
        }
        let Some((terminal, is_active)) = rows.into_iter().next() else {
            return Ok(None);
        };
        validate_terminal_identity("name", &terminal.name)?;
        validate_terminal_identity("device_id", &terminal.device_id)?;
        let mut terminal = terminal;
        terminal.is_active = foundation::boolean::exact("is_active", is_active).map_err(|_| {
            TerminalError::validation(
                "is_active",
                format!("terminal is_active must be 0 or 1, got {is_active}"),
            )
        })?;
        let id_claimants: Vec<()> = self.ns.own().query(
            "SELECT id FROM terminals
             WHERE id = ?1 COLLATE BINARY
                OR id = CAST(?1 AS BLOB)
                OR (typeof(id) IN ('integer', 'real')
                    AND CAST(id AS TEXT) = ?1 COLLATE BINARY)
             LIMIT 2",
            rusqlite::params![id],
            |_row| Ok(()),
        )?;
        if id_claimants.len() > 1 {
            return Err(TerminalError::validation(
                "id",
                format!("terminal id {id} matches more than one row; identity is ambiguous"),
            ));
        }
        let claimants: Vec<()> = self.ns.own().query(
            "SELECT id FROM terminals
             WHERE device_id = ?1 COLLATE BINARY
                OR device_id = CAST(?1 AS BLOB)
                OR (typeof(device_id) IN ('integer', 'real')
                    AND CAST(device_id AS TEXT) = ?1 COLLATE BINARY)
             LIMIT 2",
            rusqlite::params![terminal.device_id],
            |_row| Ok(()),
        )?;
        if claimants.len() > 1 {
            return Err(TerminalError::validation(
                "device_id",
                format!(
                    "terminal device_id {} matches more than one row; device binding is ambiguous",
                    terminal.device_id
                ),
            ));
        }
        Ok(Some(terminal))
    }
}

/// The exact-identity refusal plus the invisible-only spelling:
/// format characters survive `validate_identity_exact` (neither
/// whitespace nor control), so without the blank-identity check an
/// id/name/device made only of them would resolve as a shared blank
/// identity. One helper for the id argument and the stored
/// projections so the doors cannot drift.
fn validate_terminal_identity(field: &'static str, value: &str) -> Result<(), TerminalError> {
    validate_identity_exact(field, value).map_err(terminal_identity_error)?;
    if is_blank_terminal_identity(value) {
        return Err(TerminalError::validation(
            field,
            format!("terminal {field} must not be blank, padded, or contain control characters"),
        ));
    }
    Ok(())
}

/// Whether a terminal identity or secret is effectively blank.
///
/// `foundation::identity::is_blank_identity` names whitespace,
/// controls and the common format characters, but not every
/// character that renders as nothing: braille blank, Hangul
/// fillers, combining grapheme joiner, Arabic letter mark,
/// Mongolian vowel separator and free variation selectors,
/// bidirectional marks, embeddings, overrides and isolates,
/// invisible operators, deprecated format controls, shorthand and
/// musical format controls, Khmer inherent vowels, interlinear
/// annotation anchors, variation selectors and tag characters
/// are neither whitespace nor controls in Rust, so an identity built only from
/// them resolved its stored row, secret included, and a secret
/// built only from them read as a present credential. Stripping
/// those characters and re-asking the foundation predicate keeps
/// one blank definition — the same supplement the loyalty balance
/// doors apply; a visible character alongside them stays a real,
/// byte-exact identity. When the foundation set is widened to
/// cover these, this supplement can go.
fn is_blank_terminal_identity(identity: &str) -> bool {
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
    is_blank_identity(&stripped)
}

/// Map the seam's exact-identity refusal (blank, whitespace-padded,
/// and control-bearing spellings refuse; interior plain space is part
/// of the value and kept) onto this module's error, keeping the
/// field the seam named. Shared by the id argument and the stored
/// `name`/`device_id` projections so the doors cannot drift.
fn terminal_identity_error(err: foundation::ValidationError) -> TerminalError {
    TerminalError::validation(err.field, format!("terminal {}", err.message))
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
