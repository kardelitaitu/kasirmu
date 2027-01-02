/*
last audited 25-07-26 by RSA-Agent (modules-loyalty slice A: repository verified)
crate: modules-loyalty | status: SAFE | lint: CLEAN
findings: clean parameterized loyalty/gift-card read queries
next: none | perf: N/A
*/
//! Loyalty & Gift Card Repository — database persistence layer.

use crate::error::LoyaltyError;
use crate::models::{GiftCard, LoyaltyAccount};
use foundation::identity::is_blank_identity;
use kasirmu_core::db::Store;
use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespacedStore};
use rusqlite::Connection;

/// The loyalty module's own namespace id, as the ownership map names it.
const OWNER: ModuleId = ModuleId("loyalty");

/// The module's own manifest, embedded so the runtime grant set is derived from
/// the same declaration the governance checker reads (Phase 4 P4.1 item 2).
const MANIFEST: &str = include_str!("../manifest.json");

/// The module whose table loyalty reads across the vertical seam (P3.3).
/// Kept as a named constant for the read handle; the grant itself comes from
/// the embedded manifest (Phase 4 P4.1).
const GIFTCARDS: ModuleId = ModuleId("giftcards");

/// The module whose table loyalty reads to judge whether an account
/// holder has been erased (erasure forfeits the points balance).
/// Like `GIFTCARDS`, the grant itself comes from the embedded
/// manifest (`read:crm` in `capabilities`).
const CRM: ModuleId = ModuleId("crm");

/// Whether an identity presented at a balance door is effectively blank.
///
/// `foundation::identity::is_blank_identity` names whitespace, controls
/// and the common format characters, but not every character that
/// renders as nothing: braille blank, Hangul fillers, combining
/// grapheme joiner, Arabic letter mark, Mongolian vowel separator and
/// free variation selectors, bidirectional marks, embeddings,
/// overrides and isolates, invisible operators, deprecated format
/// controls, shorthand and musical format controls, Khmer inherent
/// vowels, interlinear annotation anchors, variation selectors and tag
/// characters are neither whitespace nor controls in Rust, so an
/// identity built only from them resolved its stored balance. For a
/// gift card the number is the bearer credential, so an effectively
/// blank credential must never project a spendable balance, and the
/// same holds for a customer's points. Stripping those characters and
/// re-asking the foundation predicate keeps one blank definition; a
/// visible character alongside them stays a real, byte-exact identity.
/// When the foundation set is widened to cover these, this supplement
/// can go.
fn is_blank_balance_identity(identity: &str) -> bool {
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

/// Database access repository for loyalty accounts and gift cards.
///
/// Phase 3 P3.2/P3.3, tightened in Phase 4 P4.1: reaches the database through a
/// [`NamespacedStore`] scoped to the `loyalty` namespace. `loyalty_accounts` is
/// its own table, so its read goes through `ns.own()`; `gift_cards` belongs to
/// the `giftcards` module, so that read goes through a granted
/// [`read`](NamespacedStore::read) handle in the `ReadOnly` posture. The grant
/// set is derived from the embedded manifest, so a code-level grant the
/// manifest does not declare (or a missing one it does) cannot drift:
/// `giftcards` is in `capabilities` and `dependencies`.
pub struct LoyaltyRepository<'a> {
    ns: NamespacedStore<'a>,
}

impl<'a> LoyaltyRepository<'a> {
    /// Create a new `LoyaltyRepository` over the module's own namespace.
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            ns: NamespacedStore::new(
                Store::new(conn),
                OWNER,
                Grants::from_manifest_json(OWNER, MANIFEST),
            ),
        }
    }

    /// Retrieve loyalty account by customer ID.
    ///
    /// More than one row carrying the customer id refuses as an
    /// ambiguous identity, the twin of the CRM/terminal duplicate-id
    /// refusals: `customer_id` is UNIQUE, so duplicates mean the
    /// table was rebuilt/restored outside the writers, and the rows
    /// can disagree on the points — answering with whichever row
    /// scans first would present an arbitrary balance as spendable.
    /// The query reads at most two rows, which is all the ambiguity
    /// verdict needs. The id comparison pins `COLLATE BINARY`, the
    /// twin of the crm/terminal exact-id doors: a rebuilt/restored
    /// table declaring `COLLATE NOCASE`/`RTRIM` cannot loosen it into
    /// resolving a case-variant or unpadded spelling — points
    /// included — that only the exact spelling may name. The
    /// `typeof` guard closes the affinity twin of that loosening: a
    /// rebuilt table declaring `customer_id` with NUMERIC affinity
    /// stores '001234' as the integer 1234 and applies that affinity
    /// to the presented text, so numeric-variant spellings compare
    /// equal to the stored row; a non-TEXT stored identity simply
    /// does not resolve, as with the BLOB-keyed rows. The mirror
    /// multiplicity refuses too: a row whose `id` is shared with
    /// another holder's row (a rebuilt table that lost its PRIMARY
    /// KEY) presents a balance keyed by an ambiguous handle, and
    /// every downstream id-keyed write — earn and refund-reversal
    /// UPDATE ... WHERE id with no row-count guard — would act on
    /// both rows. The twin count deliberately uses the column's own
    /// equality, the same match those id-keyed doors make, and reads
    /// at most two twin rows. A blank stored id refuses likewise:
    /// the handle must be an identity before it can name one row.
    /// A spendable balance beside an erased holder refuses too:
    /// erasure forfeits the points (the core scrub zeroes them in
    /// the transaction that stamps `customers.erased_at`, and the
    /// core earn/redeem doors refuse an erased holder), so points
    /// surviving beside the tombstone arrived by bypassing that
    /// scrub and must not project as a live balance. The refusal
    /// is scoped to the forfeit: a zero balance beside an erased
    /// holder still projects, since `lifetime_points` is aggregate
    /// accounting the erasure deliberately keeps. The tombstone
    /// match also judges a stored id wearing a non-text SQLite
    /// type (BLOB, INTEGER, integral REAL) as the same rendered
    /// identity, the twin of the CRM door's type-variant erased
    /// refusal: a TEXT-only match let forfeited points project
    /// beside such a tombstone. Spendable points with no holder
    /// row at all refuse likewise, as `NotFound`: `customer_id`
    /// references `customers(id)`, so an orphaned account arrived
    /// by bypassing that foreign key (hard delete, FK-off
    /// restore), and the core credit/spend doors already refuse
    /// a missing customer rather than act on the balance.
    /// Spendable points beside duplicate live holder rows refuse
    /// likewise: `customers.id` is the primary key, so two live rows
    /// carrying it (counting a type-variant twin of the same rendered
    /// identity, as the erased check does) mean the table was
    /// rebuilt/restored outside the writers, and the CRM door refuses
    /// that state as an ambiguous identity — the points must not
    /// project for a holder who is two people.
    /// Spendable points above `lifetime_points` refuse likewise:
    /// every writer keeps `points <= lifetime_points` (earn credits
    /// both equally, redeem debits only points behind a balance
    /// guard, refund reversal debits both, erasure zeroes points),
    /// so an excess over everything ever earned is un-earned value
    /// that arrived by bypassing those writers. The gift-card door
    /// has no twin refusal: top-ups legitimately lift
    /// `current_balance_minor` above the issued amount.
    pub fn get_account_by_customer(
        &self,
        customer_id: &str,
    ) -> Result<Option<LoyaltyAccount>, LoyaltyError> {
        // A blank identity is no identity: never resolve a stored
        // blank-keyed row to a caller who presented nothing.
        if is_blank_balance_identity(customer_id) {
            return Ok(None);
        }
        let rows = self.ns.own().query_try(
            "SELECT id, customer_id, points, lifetime_points, tier_id, updated_at, created_at
             FROM loyalty_accounts WHERE typeof(customer_id) = 'text' AND customer_id = ?1 COLLATE BINARY LIMIT 2",
            rusqlite::params![customer_id],
            |row| -> Result<LoyaltyAccount, LoyaltyError> {
                Ok(LoyaltyAccount {
                    id: row.get(0)?,
                    customer_id: row.get(1)?,
                    points: row.get::<_, i64>(2)?.max(0),
                    lifetime_points: row.get::<_, i64>(3)?.max(0),
                    tier_id: row.get(4)?,
                    updated_at: row.get(5)?,
                    created_at: row.get(6)?,
                })
            },
        )?;
        if rows.len() > 1 {
            return Err(LoyaltyError::validation(
                "customer_id",
                format!(
                    "customer id {customer_id} matches more than one row; identity is ambiguous"
                ),
            ));
        }
        let Some(account) = rows.into_iter().next() else {
            return Ok(None);
        };
        // The handle must be a handle at all: `id TEXT PRIMARY KEY`
        // admits blank spellings, so a corrupt row can carry a real
        // customer_id under an effectively blank id. Projecting it
        // would present points keyed by a handle the id-keyed earn
        // and reversal doors cannot honestly act on — and, at the
        // card door, by a guessable blank credential.
        if is_blank_balance_identity(&account.id) {
            return Err(LoyaltyError::validation(
                "id",
                "account id is blank; handle is not an identity",
            ));
        }
        // The handle must name one row: a second row carrying this id
        // (under the column's own equality, the match id-keyed doors
        // make) makes every id-keyed write act on both holders.
        let id_rows = self.ns.own().query_try(
            "SELECT 1 FROM loyalty_accounts WHERE id = ?1 LIMIT 2",
            rusqlite::params![account.id],
            |row| -> Result<i64, LoyaltyError> { Ok(row.get(0)?) },
        )?;
        if id_rows.len() > 1 {
            return Err(LoyaltyError::validation(
                "id",
                "account id matches more than one row; handle is ambiguous",
            ));
        }
        // The spendable balance cannot exceed what was ever earned:
        // writers maintain points <= lifetime_points, so an excess
        // (judged on the clamped projection, so a negative stored
        // lifetime counts as zero earned) is un-earned value.
        if account.points > account.lifetime_points {
            return Err(LoyaltyError::validation(
                "points",
                "points exceed lifetime points earned; balance is unearned",
            ));
        }
        // Erasure forfeits the balance: spendable points beside an
        // erased holder bypassed the scrub that zeroes them, so
        // they are not a live balance this door may project. The
        // holder match is exact (`COLLATE BINARY`) like the account
        // match above, widened only to the same rendered identity
        // stored in a non-text type (BLOB/INTEGER/integral REAL),
        // as the CRM door judges its type-variant tombstones, and
        // `erased_at` non-NULL is the only erased spelling. No
        // matching holder row at all is the same refusal one step
        // further: the balance is orphaned, and the core doors
        // refuse a missing customer rather than spend it. A zero
        // balance skips the read: nothing spendable survived, and
        // lifetime accounting is the erasure's to keep.
        if account.points > 0 {
            // namespace: cross-vertical read customers granted (loyalty judges holder erasure but crm owns the table)
            let holders = self.ns.read(CRM)?.query_try(
                "SELECT COUNT(*), COALESCE(SUM(erased_at IS NOT NULL), 0)
                 FROM customers
                 WHERE (id = ?1 COLLATE BINARY
                        OR (typeof(id) <> 'text'
                            AND CAST(id AS TEXT) = ?1 COLLATE BINARY)
                        OR (typeof(id) = 'real'
                            AND id = CAST(id AS INTEGER)
                            AND CAST(CAST(id AS INTEGER) AS TEXT)
                                = ?1 COLLATE BINARY))",
                rusqlite::params![customer_id],
                |row| -> Result<(i64, i64), LoyaltyError> { Ok((row.get(0)?, row.get(1)?)) },
            )?;
            let (holder_rows, erased_rows) = holders.into_iter().next().unwrap_or((0, 0));
            if erased_rows > 0 {
                return Err(LoyaltyError::validation(
                    "customer_id",
                    "customer has been erased; points balance was forfeited",
                ));
            }
            if holder_rows == 0 {
                return Err(LoyaltyError::NotFound {
                    entity: "customer",
                    id: customer_id.to_owned(),
                });
            }
            // Any erased row already refused above, so a count past
            // one here is duplicate live holders: the identity is
            // ambiguous, as the CRM door judges it, and the points
            // must not project for either duplicate.
            if holder_rows > 1 {
                return Err(LoyaltyError::validation(
                    "customer_id",
                    format!(
                        "customer id {customer_id} matches more than one holder row; identity is ambiguous"
                    ),
                ));
            }
        }
        Ok(Some(account))
    }

    /// Retrieve gift card by card number.
    ///
    /// More than one row carrying the card number refuses as an
    /// ambiguous identity, for the same reason as the account door
    /// above: `card_number` is UNIQUE and is the bearer credential,
    /// so duplicate rows that disagree on the balance must never
    /// resolve to whichever scans first. The number comparison pins
    /// `COLLATE BINARY` like the account door: under a rebuilt table
    /// declaring `COLLATE NOCASE`/`RTRIM`, a case-variant or unpadded
    /// spelling must never resolve a spendable balance for a
    /// credential variant the issuer never issued. The `typeof`
    /// guard closes the affinity twin: under a rebuilt NUMERIC
    /// `card_number` column, '001234' is stored as the integer 1234
    /// and numeric-variant spellings ('1234', '+1234', '1234.0')
    /// compare equal to it, so a non-TEXT stored number never
    /// resolves, as with the BLOB-keyed rows. The mirror
    /// multiplicity refuses too, as at the account door: a row whose
    /// `id` is shared with another card presents a balance keyed by
    /// an ambiguous handle, and the id-keyed status flips and
    /// transaction history downstream would act on both cards. The
    /// twin count uses the column's own equality and reads at most
    /// two twin rows. A blank stored id refuses likewise, as at the
    /// account door.
    pub fn get_gift_card_by_number(
        &self,
        card_number: &str,
    ) -> Result<Option<GiftCard>, LoyaltyError> {
        // The card number is the bearer credential: a blank number must
        // never resolve a stored blank-numbered card's balance.
        if is_blank_balance_identity(card_number) {
            return Ok(None);
        }
        // namespace: cross-vertical read gift_cards granted (loyalty redeems gift cards but giftcards owns the table; Phase 4 replaces this with a store read API)
        let rows = self.ns.read(GIFTCARDS)?.query_try(
            "SELECT id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, expiry_date, created_by, updated_at
             FROM gift_cards WHERE typeof(card_number) = 'text' AND card_number = ?1 COLLATE BINARY LIMIT 2",
            rusqlite::params![card_number],
            |row| -> Result<GiftCard, LoyaltyError> {
                Ok(GiftCard {
                    id: row.get(0)?,
                    card_number: row.get(1)?,
                    initial_balance_minor: row.get::<_, i64>(2)?.max(0),
                    current_balance_minor: row.get::<_, i64>(3)?.max(0),
                    currency: row.get(4)?,
                    status: row.get(5)?,
                    issued_to: row.get(6)?,
                    issue_date: row.get(7)?,
                    expiry_date: row.get(8)?,
                    created_by: row.get(9)?,
                    updated_at: row.get(10)?,
                })
            },
        )?;
        if rows.len() > 1 {
            // Never echo the card number: it is the sole bearer
            // credential, and this error is exactly what a caller logs.
            return Err(LoyaltyError::validation(
                "card_number",
                "card number matches more than one row; identity is ambiguous",
            ));
        }
        let Some(card) = rows.into_iter().next() else {
            return Ok(None);
        };
        // The handle must be a handle at all, as at the account
        // door: the core spend door accepts the id itself as a
        // credential behind only a trim-blank guard, so an
        // invisible-only id is a guessable blank credential, and
        // a whitespace id presents a balance the id-keyed doors
        // refuse to act on. Never echo the id or the number.
        if is_blank_balance_identity(&card.id) {
            return Err(LoyaltyError::validation(
                "id",
                "card id is blank; handle is not an identity",
            ));
        }
        // The handle must name one row, as at the account door.
        // namespace: cross-vertical read gift_cards granted (same grant as the lookup above)
        let id_rows = self.ns.read(GIFTCARDS)?.query_try(
            "SELECT 1 FROM gift_cards WHERE id = ?1 LIMIT 2",
            rusqlite::params![card.id],
            |row| -> Result<i64, LoyaltyError> { Ok(row.get(0)?) },
        )?;
        if id_rows.len() > 1 {
            // Never echo the id: the core spend door accepts it as a
            // credential in its own right.
            return Err(LoyaltyError::validation(
                "id",
                "card id matches more than one row; handle is ambiguous",
            ));
        }
        Ok(Some(card))
    }
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
