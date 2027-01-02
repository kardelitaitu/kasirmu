//! Gift-card pure decision logic — validation, settlement bounds, list-query
//! shape, and ledger-note wording.
//!
//! Extracted from `kasirmu-core`'s `db/gift_cards.rs` for the core-size
//! ceiling. The definitions live in this tier, not in `modules-giftcards`,
//! for the same reason the `GiftCard*` types live in [`crate::loyalty`]
//! (ADR-61 / C26): `kasirmu-core`'s checkout settlement calls the redemption
//! door inside its own transaction, and core may not depend upward on a
//! business module (`core-upward-dependency`). `modules-giftcards`
//! re-exports this surface as its domain API; core keeps the SQL, the
//! transaction boundaries, and the mapping of [`GiftCardRefusal`] onto its
//! own error type, so every refusal keeps its exact field, message, and
//! check order.

use thiserror::Error;

use crate::loyalty::{GiftCard, GiftCardFilter, IssueGiftCardInput};
use crate::money::{Currency, MAX_MINOR_UNITS, format_minor, minor_within_ceiling};

/// A gift-card operation refused by a pure rule, before any SQL runs.
///
/// The three shapes mirror the core error variants these refusals have
/// always surfaced as; the caller in the tier above maps them one-to-one.
/// Deliberately exhaustive (no `#[non_exhaustive]`): a new refusal shape
/// must break that mapping's compile, not fall through a wildcard.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum GiftCardRefusal {
    /// Input validation failure on one field.
    #[error("validation error on {field}: {message}")]
    Validation {
        /// The field that failed validation.
        field: &'static str,
        /// Human-readable description of the failure.
        message: String,
    },
    /// The caller's currency differs from the card's denomination.
    #[error("currency mismatch: {0} vs {1}")]
    CurrencyMismatch(String, String),
    /// Settlement-ceiling arithmetic overflowed `i64`.
    #[error("money overflow: {left} {currency} + {right}")]
    MoneyOverflow {
        /// Left-hand minor-unit operand.
        left: i64,
        /// Right-hand minor-unit operand.
        right: i64,
        /// ISO-4217 currency code of the sale.
        currency: String,
    },
}

impl GiftCardRefusal {
    fn validation(field: &'static str, message: impl Into<String>) -> Self {
        Self::Validation {
            field,
            message: message.into(),
        }
    }
}

/// Parse a stored currency code for [`format_minor`], falling back to USD
/// (exp 2) if the code is somehow malformed — transaction notes must
/// never fail to render.
#[must_use]
pub fn parse_currency_or_usd(code: &str) -> Currency {
    code.parse::<Currency>().unwrap_or(Currency(*b"USD"))
}

/// Refuse a denomination that is not a canonical 3-letter code.
///
/// The issue door canonicalises before storing, so a non-canonical
/// stored code (`""`, `"ID"`, `"garbage!"`, lower-case, padded) is a
/// corrupt/synced row. Agreement on such a code is not validity:
/// minor units in it have no defined exponent, so no money door may
/// admit it merely because both sides carry the same string.
fn refuse_noncanonical_denomination(code: &str) -> Result<(), GiftCardRefusal> {
    match code.parse::<Currency>() {
        Ok(parsed) if parsed.to_string() == code => Ok(()),
        _ => Err(GiftCardRefusal::validation(
            "currency",
            format!("currency must be a 3-letter ISO-4217 code, got {code:?}"),
        )),
    }
}

/// Refuse when `currency` is supplied and differs from `card_currency`,
/// or when the agreed (or unchallenged) denomination is non-canonical.
///
/// `amount_minor` is a DENOMINATION, not a value: 5000 is Rp 5.000 on an
/// IDR card and 5.000 KWD on a KWD one, so an amount quoted in one
/// currency must never be applied to a balance stored in another. `None`
/// means the caller could not know its currency (tests); the stored
/// denomination must still be a real currency for value to move in it.
/// Differing codes keep the exact-comparison mismatch refusal, even
/// when one side is garbage: only agreement reaches the validity check.
pub fn refuse_currency_mismatch(
    currency: Option<&str>,
    card_currency: &str,
) -> Result<(), GiftCardRefusal> {
    match currency {
        Some(caller_currency) if caller_currency != card_currency => Err(
            GiftCardRefusal::CurrencyMismatch(card_currency.to_owned(), caller_currency.to_owned()),
        ),
        _ => refuse_noncanonical_denomination(card_currency),
    }
}

/// Refuse a card whose `expiry_date` has passed at `now`.
///
/// An unparseable stored expiry is treated as expired (fail-safe): the
/// parse failure falls back to the Unix epoch, which every real `now`
/// is after.
pub fn refuse_expired_card_at(
    expiry_date: Option<&str>,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<(), GiftCardRefusal> {
    if let Some(expiry) = expiry_date
        && crate::time_verdict::deadline_verdict(
            now,
            chrono::DateTime::parse_from_rfc3339(expiry)
                .map_or(chrono::DateTime::UNIX_EPOCH, |ts| {
                    ts.with_timezone(&chrono::Utc)
                }),
            // Inclusive: the card is still redeemable AT its expiry
            // instant; refusal starts one tick later.
            crate::time_verdict::Boundary::Inclusive,
        )
        .is_expired()
    {
        return Err(GiftCardRefusal::validation(
            "expiry_date",
            "gift card has expired",
        ));
    }
    Ok(())
}

/// Refuse a card whose `expiry_date` has passed.
///
/// Shared by redemption and top-up: the two money paths must answer the
/// expiry question identically, or a top-up can credit a card that the
/// redemption path will never release.
pub fn refuse_expired_card(expiry_date: Option<&str>) -> Result<(), GiftCardRefusal> {
    refuse_expired_card_at(expiry_date, chrono::Utc::now())
}

/// Validate an issue request and return the canonical currency code.
///
/// Check order is the historical door order: positive amount, money
/// ceiling, card number present, then the currency code — the
/// denomination is fixed at issue and every later money door
/// string-compares against the stored code (and refuses a
/// non-canonical one), so a garbled code is
/// refused rather than minted, and a lower-case code is canonicalised
/// before it is stored. Creator present and a redeemable expiry
/// follow: a blank `created_by` mints stored value with no accountable
/// issuer, and an expiry the redeem door cannot parse (or that has
/// already passed) mints an active card whose value can never be
/// released, because [`refuse_expired_card`] treats an unparseable
/// stored expiry as expired.
pub fn validate_issue_input(input: &IssueGiftCardInput) -> Result<String, GiftCardRefusal> {
    if input.initial_amount_minor <= 0 {
        return Err(GiftCardRefusal::validation(
            "initial_amount_minor",
            "initial amount must be positive",
        ));
    }
    // MONEY-BOUNDS: ceiling twin of the sign guard above — stored value
    // minted above the ceiling poisons every balance aggregate.
    if !minor_within_ceiling(input.initial_amount_minor) {
        return Err(GiftCardRefusal::validation(
            "initial_amount_minor",
            format!(
                "initial amount {} exceeds the maximum of {} minor units",
                input.initial_amount_minor, MAX_MINOR_UNITS
            ),
        ));
    }
    // The number is the sole bearer credential since PIN removal,
    // and core stores the trimmed spelling verbatim under an exact
    // UNIQUE constraint: an invisible-only or control-only number
    // is an effectively blank credential, a visible number carrying
    // a control character is untypeable at the exact redemption
    // lookup (and ESC material echoes into terminals/printers), and
    // an invisible format character mints a visually identical twin
    // beside the plain spelling. Refuse all three at mint; lookup
    // doors stay exact so already-issued cards still resolve.
    let card_number = input.card_number.trim();
    if crate::identity::is_blank_identity(card_number) {
        return Err(GiftCardRefusal::validation(
            "card_number",
            "card number is required",
        ));
    }
    if crate::identity::classify_identity_allowing_whitespace(card_number).is_err()
        || card_number.chars().any(|c| {
            matches!(
                c,
                '\u{00ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
            )
        })
    {
        return Err(GiftCardRefusal::validation(
            "card_number",
            "card number must not contain control or invisible characters",
        ));
    }
    let currency = input
        .currency
        .trim()
        .parse::<Currency>()
        .map(|c| c.to_string())
        .map_err(|_| {
            GiftCardRefusal::validation(
                "currency",
                format!(
                    "currency must be a 3-letter ISO-4217 code, got {:?}",
                    input.currency.trim()
                ),
            )
        })?;
    if input.created_by.trim().is_empty() {
        return Err(GiftCardRefusal::validation(
            "created_by",
            "created_by is required",
        ));
    }
    if let Some(expiry) = input.expiry_date.as_deref() {
        // Exact-string parse, no trim: core stores the value verbatim
        // and the redeem door parses it verbatim, so a padded or
        // date-only expiry accepted here would be stored unparseable
        // and read as expired at redemption.
        if chrono::DateTime::parse_from_rfc3339(expiry).is_err() {
            return Err(GiftCardRefusal::validation(
                "expiry_date",
                "expiry date must be an RFC 3339 timestamp",
            ));
        }
        // Same instant comparison (and inclusive boundary) as the
        // redeem/top-up doors, against the same clock they use.
        refuse_expired_card(Some(expiry))?;
    }
    Ok(currency)
}

/// Validate a redemption amount: stored value only ever leaves by a
/// positive amount, and one tender leg is bounded by the same money
/// ceiling as the minting doors (issue/top-up) — a balance inflated
/// past the ceiling in ceiling-sized pieces (or carried in on a
/// corrupt/synced row) redeems in ceiling-sized legs, never one
/// oversized leg. The replay and due doors compose this door, so an
/// oversized debit is refused on retry too.
pub fn validate_redeem_amount(amount_minor: i64) -> Result<(), GiftCardRefusal> {
    if amount_minor <= 0 {
        return Err(GiftCardRefusal::validation(
            "amount_minor",
            "redemption amount must be positive",
        ));
    }
    if !minor_within_ceiling(amount_minor) {
        return Err(GiftCardRefusal::validation(
            "amount_minor",
            format!(
                "redemption amount {amount_minor} exceeds the maximum of {MAX_MINOR_UNITS} minor units"
            ),
        ));
    }
    Ok(())
}

/// Validate a top-up amount: positive, and within the same money ceiling
/// as issue — a top-up is the other door that mints stored value.
pub fn validate_top_up_amount(amount_minor: i64) -> Result<(), GiftCardRefusal> {
    if amount_minor <= 0 {
        return Err(GiftCardRefusal::validation(
            "amount_minor",
            "top-up amount must be positive",
        ));
    }
    if !minor_within_ceiling(amount_minor) {
        return Err(GiftCardRefusal::validation(
            "amount_minor",
            format!(
                "top-up amount {amount_minor} exceeds the maximum of {MAX_MINOR_UNITS} minor units"
            ),
        ));
    }
    Ok(())
}

/// Validate a card for redemption, in door order: active status, expiry,
/// currency denomination, then sufficient balance. The currency check
/// sits before the balance check so a mismatch is reported as a currency
/// error rather than "insufficient balance" on a card that is in fact
/// well funded in its own denomination.
pub fn validate_card_for_redemption(
    card: &GiftCard,
    amount_minor: i64,
    currency: Option<&str>,
) -> Result<(), GiftCardRefusal> {
    if card.status != "active" {
        return Err(GiftCardRefusal::validation(
            "status",
            format!("gift card is not active (status: {})", card.status),
        ));
    }
    refuse_expired_card(card.expiry_date.as_deref())?;
    refuse_currency_mismatch(currency, &card.currency)?;
    if card.current_balance_minor < amount_minor {
        return Err(GiftCardRefusal::validation(
            "current_balance_minor",
            format!(
                "insufficient balance: have {}, requested {}",
                card.current_balance_minor, amount_minor
            ),
        ));
    }
    Ok(())
}

/// Validate a card for top-up, in door order: status (`active` or
/// `frozen` — a frozen card reactivates on top-up), expiry, then currency
/// denomination, so a frozen card in the wrong currency still reports
/// its status rather than the currency.
pub fn validate_card_for_top_up(
    card: &GiftCard,
    currency: Option<&str>,
) -> Result<(), GiftCardRefusal> {
    if card.status != "active" && card.status != "frozen" {
        return Err(GiftCardRefusal::validation(
            "status",
            format!("cannot top-up card with status: {}", card.status),
        ));
    }
    refuse_expired_card(card.expiry_date.as_deref())?;
    refuse_currency_mismatch(currency, &card.currency)
}

/// Validate an idempotent redemption replay: the replay key is
/// (card, sale), so a second redemption of a DIFFERENT amount cannot be
/// honoured — returning the first transaction regardless would tell the
/// caller "redeemed" for money that was never taken off the card.
/// `existing_amount_minor` is the stored ledger delta (negative).
pub fn validate_replay_amount(
    existing_amount_minor: i64,
    amount_minor: i64,
    sale_id: &str,
    card_currency: &str,
) -> Result<(), GiftCardRefusal> {
    validate_redeem_amount(amount_minor)?;
    refuse_noncanonical_denomination(card_currency)?;
    // `checked_neg`, never `-existing_amount_minor`: a corrupt
    // `i64::MIN` ledger delta has no negation, and the plain form
    // panics under the release profile's overflow checks (and wraps
    // in dev). Such a delta matches no positive amount, so it
    // refuses; the display saturates at `i64::MAX` for the same
    // reason.
    if existing_amount_minor.checked_neg() != Some(amount_minor) {
        return Err(GiftCardRefusal::validation(
            "amount_minor",
            format!(
                "gift card already redeemed {} for sale {}; a second redemption of {} is not possible on the same sale",
                format_minor(
                    existing_amount_minor.checked_neg().unwrap_or(i64::MAX),
                    parse_currency_or_usd(card_currency)
                ),
                sale_id,
                format_minor(amount_minor, parse_currency_or_usd(card_currency))
            ),
        ));
    }
    Ok(())
}

/// The tenant a local store database holds (one SQLite file per store;
/// `sales.tenant_id` is stamped `'default'` by both checkout doors). A
/// sale carrying any other tenant is not this database's to settle.
pub const LOCAL_TENANT_ID: &str = "default";

/// The sale columns a gift-card redemption is bounded by (ADR-82 D2/D3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaleSettlementRow {
    /// Sale status (`pending`/`active` are open for settlement).
    pub status: String,
    /// Tenant the sale belongs to.
    pub tenant_id: String,
    /// Store stamp, when the sale carries one.
    pub store_id: Option<String>,
    /// Stored sale total in minor units.
    pub total_minor: i64,
    /// Tip in minor units (0 when unset).
    pub tip_minor: i64,
    /// Service charge in minor units (0 when unset).
    pub service_charge_minor: i64,
    /// Currency the tender is recorded in.
    pub currency: String,
}

/// Validate that a sale may take this card's tender, in door order:
/// tenant, store scope, open status, then denomination.
///
/// `resolved_store_id` is this database's store as the caller resolved it
/// (explicit argument, else the recorded primary store) — consulted only
/// when the sale itself carries a store stamp; a NULL stamp belongs to
/// the local store. The tender is recorded in the SALE's currency, so the
/// card must be denominated in it.
pub fn validate_sale_for_redemption(
    sale: &SaleSettlementRow,
    sale_id: &str,
    card_currency: &str,
    resolved_store_id: Option<&str>,
) -> Result<(), GiftCardRefusal> {
    if sale.tenant_id != LOCAL_TENANT_ID {
        return Err(GiftCardRefusal::validation(
            "tenant_id",
            format!(
                "sale {sale_id} belongs to tenant {}, not this store's tenant ({LOCAL_TENANT_ID})",
                sale.tenant_id
            ),
        ));
    }
    if let Some(sale_store) = sale.store_id.as_deref() {
        match resolved_store_id {
            Some(expected) if expected == sale_store => {}
            Some(expected) => {
                return Err(GiftCardRefusal::validation(
                    "store_id",
                    format!("sale {sale_id} belongs to store {sale_store}, not {expected}"),
                ));
            }
            None => {
                return Err(GiftCardRefusal::validation(
                    "store_id",
                    format!(
                        "sale {sale_id} is stamped with store {sale_store} and this database \
                         records no primary store to verify it against"
                    ),
                ));
            }
        }
    }
    // Only a sale that is still open may take a tender: a completed or
    // voided sale already has a closed payment ledger.
    if !matches!(sale.status.as_str(), "pending" | "active") {
        return Err(GiftCardRefusal::validation(
            "sale_id",
            format!(
                "sale {sale_id} is not open for settlement (status: {})",
                sale.status
            ),
        ));
    }
    if sale.currency != card_currency {
        return Err(GiftCardRefusal::CurrencyMismatch(
            card_currency.to_owned(),
            sale.currency.clone(),
        ));
    }
    // Agreement is not validity: a sale and card agreeing on a
    // non-canonical denomination still may not settle in it.
    refuse_noncanonical_denomination(card_currency)
}

/// Re-derive the amount due on a sale and validate a redemption against
/// it, returning the due amount. The ceiling comes from the sale's OWN
/// line items: a stored total can be SMALLER than the lines that
/// produced it (discounts, promotions), so the cap is the smaller of the
/// two and a caller cannot inflate it by writing a total the lines never
/// summed to. A sale with no line rows (legacy/manual rows) keeps its
/// stored total as the ceiling — still the sale's own number, never one
/// the caller passes in.
#[allow(clippy::too_many_arguments)]
pub fn validate_redemption_due(
    amount_minor: i64,
    sale: &SaleSettlementRow,
    sale_id: &str,
    line_rows: i64,
    line_sum: i64,
    line_tax: i64,
    already_tendered: i64,
) -> Result<i64, GiftCardRefusal> {
    validate_redeem_amount(amount_minor)?;
    refuse_noncanonical_denomination(&sale.currency)?;
    let mut ceiling = sale.total_minor;
    if line_rows > 0 {
        let parts = line_sum
            .checked_add(line_tax)
            .and_then(|v| v.checked_add(sale.tip_minor))
            .and_then(|v| v.checked_add(sale.service_charge_minor))
            .ok_or_else(|| GiftCardRefusal::MoneyOverflow {
                left: line_sum,
                right: line_tax,
                currency: sale.currency.clone(),
            })?;
        ceiling = ceiling.min(parts);
    }
    // A negative tendered sum (corrupt or synced payment rows; every
    // producer writes non-negative splits) counts as nothing
    // tendered, never as headroom above the ceiling — the plain
    // subtraction let a -5_000 tendered sum raise the due on a
    // 10_000 sale to 15_000 of stored value. `checked_sub` for the
    // same reason: an extreme ceiling/tendered pair refuses as
    // nothing due instead of panicking under overflow checks.
    let due = ceiling.checked_sub(already_tendered.max(0));
    let Some(due) = due.filter(|due| *due > 0) else {
        return Err(GiftCardRefusal::validation(
            "sale_id",
            format!(
                "sale {sale_id} has no amount due: total {} against {} already tendered",
                sale.total_minor, already_tendered
            ),
        ));
    };
    if amount_minor > due {
        return Err(GiftCardRefusal::validation(
            "amount_minor",
            format!(
                "redemption of {amount_minor} exceeds the amount due on sale {sale_id} ({due})"
            ),
        ));
    }
    Ok(due)
}

/// Validate a freeze transition: only an `active` card may freeze.
pub fn validate_freeze_status(status: &str) -> Result<(), GiftCardRefusal> {
    if status != "active" {
        return Err(GiftCardRefusal::validation(
            "status",
            format!("cannot freeze card with status: {status}"),
        ));
    }
    Ok(())
}

/// Validate an unfreeze transition: only a `frozen` card may unfreeze.
pub fn validate_unfreeze_status(status: &str) -> Result<(), GiftCardRefusal> {
    if status != "frozen" {
        return Err(GiftCardRefusal::validation(
            "status",
            format!("card is not frozen (status: {status})"),
        ));
    }
    Ok(())
}

/// The refusal the legacy standalone redemption lane always returns
/// (ADR-82 D6): a gift card is a TENDER, and the balance may only leave
/// the card inside the sale's own settlement transaction.
#[must_use]
pub fn standalone_redemption_refusal() -> GiftCardRefusal {
    GiftCardRefusal::validation(
        "sale_id",
        "gift cards are redeemed inside the sale's settlement transaction (ADR-82); \
         tender the card at checkout instead of redeeming it against a sale id",
    )
}

/// Ledger note recorded on the issue transaction.
///
/// Deliberately takes no card number: since PIN removal the number is
/// the sole bearer credential, and the transaction row already carries
/// `gift_card_id`, so the note must not copy the secret into stored
/// notes or logs.
#[must_use]
pub fn issue_ledger_note(amount_minor: i64, currency_code: &str) -> String {
    format!(
        "Issued gift card with {}",
        format_minor(amount_minor, parse_currency_or_usd(currency_code))
    )
}

/// Ledger note recorded on a redemption transaction.
#[must_use]
pub fn redeem_ledger_note(amount_minor: i64, currency_code: &str, sale_id: &str) -> String {
    format!(
        "Redeemed {} on sale {}",
        format_minor(amount_minor, parse_currency_or_usd(currency_code)),
        sale_id
    )
}

/// Ledger note recorded on a top-up transaction.
///
/// Takes no card number for the same bearer-credential reason as
/// [`issue_ledger_note`].
#[must_use]
pub fn top_up_ledger_note(amount_minor: i64, currency_code: &str) -> String {
    format!(
        "Top-up of {}",
        format_minor(amount_minor, parse_currency_or_usd(currency_code))
    )
}

/// One bound parameter of the gift-card list query, in placeholder order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GiftCardListParam {
    /// A text parameter (LIKE pattern or status).
    Text(String),
    /// The minimum-balance floor in minor units.
    MinBalance(i64),
}

/// The assembled gift-card list query: SQL text plus its bound parameters
/// in placeholder order. The caller binds them; nothing here touches a
/// database driver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GiftCardListQuery {
    /// Full `SELECT … FROM gift_cards g … ORDER BY g.updated_at DESC`.
    pub sql: String,
    /// Parameters for `?1`, `?2`, … in order.
    pub params: Vec<GiftCardListParam>,
}

fn escape_like_pattern(term: &str) -> String {
    // Escape LIKE wildcards so user input with literal % or _ does not
    // broaden the match.
    format!(
        "%{}%",
        term.replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_")
    )
}

/// Assemble the list query for a filter. Search and issued-to terms are
/// substring LIKE matches with wildcards escaped; status is exact; the
/// balance floor is a lower bound. Placeholder numbering follows the
/// historical builder exactly (search, status, issued-to, min-balance).
#[must_use]
pub fn gift_card_list_query(filter: &GiftCardFilter) -> GiftCardListQuery {
    let mut where_clauses: Vec<String> = Vec::new();
    let mut params: Vec<GiftCardListParam> = Vec::new();
    let mut param_idx = 1;

    if let Some(search) = &filter.search {
        where_clauses.push(format!(
            "(g.card_number LIKE ?{param_idx} ESCAPE '\\' OR g.issued_to LIKE ?{param_idx} ESCAPE '\\')"
        ));
        params.push(GiftCardListParam::Text(escape_like_pattern(search)));
        param_idx += 1;
    }
    if let Some(status) = &filter.status {
        where_clauses.push(format!("g.status = ?{param_idx}"));
        params.push(GiftCardListParam::Text(status.clone()));
        param_idx += 1;
    }
    if let Some(issued_to) = &filter.issued_to {
        where_clauses.push(format!("g.issued_to LIKE ?{param_idx} ESCAPE '\\'"));
        params.push(GiftCardListParam::Text(escape_like_pattern(issued_to)));
        param_idx += 1;
    }
    if let Some(min_balance) = filter.min_balance {
        where_clauses.push(format!("g.current_balance_minor >= ?{param_idx}"));
        params.push(GiftCardListParam::MinBalance(min_balance));
    }

    let where_sql = if where_clauses.is_empty() {
        String::default()
    } else {
        format!("WHERE {}", where_clauses.join(" AND "))
    };
    let sql = format!(
        "SELECT g.id, g.card_number, g.initial_balance_minor, g.current_balance_minor,
             g.currency, g.status, g.issued_to, g.issue_date, g.expiry_date, g.created_by, g.updated_at
             FROM gift_cards g {where_sql} ORDER BY g.updated_at DESC"
    );
    GiftCardListQuery { sql, params }
}

#[cfg(test)]
#[path = "gift_card_tests.rs"]
mod tests;
