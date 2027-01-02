/*
last audited 25-07-26 by RSA-Agent (modules-currency slice A: repository deep read)
crate: modules-currency | status: SAFE | lint: CLEAN
findings: exemplary — F-022 tx-wrapped writes with consistent read-back; CUR-04 as-of-date selection with documented forward-looking fallback; CUR-08 pair-scoped checkout query; rate_millionths strictly positive with pre-write validation and code trimming; settings delegated to platform-core (encrypted-at-rest and old-key migration preserved); all SQL parameterized
next: none | perf: N/A
*/
//! Currency/Exchange repository — database persistence for exchange rates.

use rusqlite::Connection;

use crate::commands::CurrencyDto;
use crate::error::CurrencyError;
use crate::models::ExchangeRateRow;

/// Canonical stored form of a currency code: trimmed and ASCII-
/// uppercased. Writes and pair lookups must agree on this, or a code
/// spelling the write path accepts cannot read its own row back.
///
/// ASCII-only, like the typed `Currency` door in foundation: Unicode
/// uppercase expands some characters ("ß" -> "SS", "ﬀ" -> "FF"), so
/// a two-character non-code like "ßp" would canonicalise into the
/// well-formed code "SSP" -- inventing a currency the caller never
/// named at every door that shares this helper (default-currency
/// write/read, exchange-rate writes, pair lookups).
fn normalize_currency_code(code: &str) -> String {
    code.trim().to_ascii_uppercase()
}

/// Canonical stored form of an effective date: zero-padded
/// `YYYY-MM-DD`, or a validation refusal.
///
/// Every ordering in this repository is lexicographic on the stored
/// string, which is chronological only for the zero-padded form.
/// The command/API layers validate with chrono `"%Y-%m-%d"`, which
/// also accepts non-padded spellings like `"2026-8-1"` — stored
/// verbatim that string sorts after `"2026-12-01"`, resurrecting a
/// stale rate as current, and evades the `(pair, effective_date)`
/// uniqueness rule against its padded twin. Canonicalizing here
/// keeps those spellings accepted (callers must not disagree on
/// what a valid date is) while storing exactly one form per date.
/// Impossible dates (`2026-02-30`) are refused naming the field
/// instead of sorting arbitrarily; rate-sync feeds an external
/// date straight into upsert, so this layer cannot assume every
/// caller pre-validated.
fn canonical_effective_date(raw: &str) -> Result<String, CurrencyError> {
    let refuse = || {
        CurrencyError::validation(
            "effective_date",
            format!("effective_date must be a real YYYY-MM-DD date; got {raw:?}"),
        )
    };
    let mut parts = raw.trim().split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(refuse());
    };
    let digits = |part: &str, min: usize, max: usize| -> Option<u32> {
        if part.len() < min || part.len() > max || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        part.parse().ok()
    };
    let (Some(year), Some(month), Some(day)) =
        (digits(year, 4, 4), digits(month, 1, 2), digits(day, 1, 2))
    else {
        return Err(refuse());
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err(refuse()),
    };
    if day == 0 || day > days_in_month {
        return Err(refuse());
    }
    Ok(format!("{year:04}-{month:02}-{day:02}"))
}

/// SQL predicate for a stored exchange-rate row a converter may use.
///
/// Writes refuse a non-positive rate, a same-currency pair, and any
/// effective date that is not a real zero-padded `YYYY-MM-DD` date,
/// but the schema carries no CHECK on any of them, so a
/// legacy/foreign writer can leave such rows behind. Returning one
/// converts money wrongly: a zero/negative rate zeroes or inverts
/// the amount, a USD->USD row at 2.0 doubles it where the identity
/// rate belongs, and every ordering here is lexicographic on the
/// stored date string, so a non-padded (`2026-8-1`), month-13, or
/// garbage date sorts after the real current rate and shadows it as
/// "latest" forever. Unusable stored rows therefore read as absent
/// on every read path, falling back to the newest usable rate. A
/// padded impossible day (`2026-02-30`) still passes: it sorts
/// between its real neighbours, so it can only take effect a day
/// late, never shadow a newer rate.
///
/// The predicate checks storage types, not just values:
/// `rate_millionths > 0` alone is true for a REAL, TEXT, or BLOB
/// rate (SQLite type ordering puts TEXT/BLOB above INTEGER), and
/// such a row then fails projection -- one type-corrupt row turned
/// every read path into a Db error instead of falling back. The
/// same for BLOB text columns, and for non-canonical codes: the
/// raw-string pair comparison let a stored `usd`->`USD` doubling
/// row (or a space-padded code no pair lookup can match) surface
/// on the list paths while `get_latest` could not see it. The
/// codes must also be codes at all -- three uppercase letters,
/// the shape `usable_stored_currency` requires -- or a stored
/// `ZZ`->`EUR`, `USDD`->`EUR`, or empty-code row is offered as a
/// current conversion in a currency that does not exist, which
/// the write doors refuse to create. The denominating currencies
/// must also exist and be usable themselves: a stored rate into a
/// currency row `list_currencies` hides (exponent not canonical
/// for its code, type-corrupt fields) or into no currency row at all converts
/// at an exponent that mis-scales the amount, and the write doors
/// refuse to create it for exactly that reason -- the reads must
/// not offer what the writes refuse.
fn usable_stored_rate(alias: &str) -> String {
    format!(
        "typeof({alias}rate_millionths) = 'integer' \
         AND {alias}rate_millionths > 0 \
         AND typeof({alias}id) = 'text' \
         AND typeof({alias}source) = 'text' \
         AND typeof({alias}created_at) = 'text' \
         AND typeof({alias}from_currency) = 'text' \
         AND typeof({alias}to_currency) = 'text' \
         AND {alias}from_currency GLOB '[A-Z][A-Z][A-Z]' \
         AND {alias}to_currency GLOB '[A-Z][A-Z][A-Z]' \
         AND {alias}from_currency = upper(trim({alias}from_currency)) \
         AND {alias}to_currency = upper(trim({alias}to_currency)) \
         AND {alias}from_currency <> {alias}to_currency \
         AND typeof({alias}effective_date) = 'text' \
         AND {alias}effective_date GLOB \
             '[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]' \
         AND substr({alias}effective_date, 6, 2) BETWEEN '01' AND '12' \
         AND substr({alias}effective_date, 9, 2) BETWEEN '01' AND '31' \
         AND EXISTS (SELECT 1 FROM currencies cf \
                     WHERE cf.code = {alias}from_currency AND {usable_from}) \
         AND EXISTS (SELECT 1 FROM currencies ct \
                     WHERE ct.code = {alias}to_currency AND {usable_to})",
        usable_from = usable_stored_currency("cf."),
        usable_to = usable_stored_currency("ct.")
    )
}

/// SQL predicate for a stored currency row a converter may use.
///
/// The schema carries no CHECK on `minor_exponent`, so a
/// legacy/foreign writer can leave a negative, oversized, or
/// type-corrupt exponent behind. That exponent scales every amount
/// in the currency -- listing a `9` mis-scales money by orders of
/// magnitude, and projecting a negative or TEXT/REAL exponent into
/// `u32` turned the whole list into a Db error hiding the valid
/// currencies beside it. An in-range exponent is not enough either:
/// every converter derives the exponent from the code itself
/// (`foundation::money::Currency::minor_unit_exponent`, mirrored by
/// the UI), so a stored IDR at 2, KRW at 3, OMR at 2, or GBP at 0
/// disagrees with the scale amounts are actually converted at by
/// 10x-1000x -- the row is usable only at its code's canonical
/// exponent (0 for IDR/JPY/KRW/VND/CLP/ISK/HUF, 3 for
/// KWD/OMR/BHD/JOD/TND, 2 otherwise). A non-canonical code (`usd`,
/// `ZZ`) names no currency a converter can match. BLOB name/symbol
/// rows are likewise unusable. The list
/// path and the exchange-rate write doors share this predicate so
/// they cannot disagree on what a usable currency is: a rate must
/// never be persisted for a currency the list refuses to offer.
fn usable_stored_currency(alias: &str) -> String {
    format!(
        "typeof({alias}code) = 'text' \
         AND {alias}code GLOB '[A-Z][A-Z][A-Z]' \
         AND typeof({alias}name) = 'text' \
         AND typeof({alias}symbol) = 'text' \
         AND typeof({alias}minor_exponent) = 'integer' \
         AND {alias}minor_exponent = CASE \
             WHEN {alias}code IN ('IDR', 'JPY', 'KRW', 'VND', 'CLP', 'ISK', 'HUF') THEN 0 \
             WHEN {alias}code IN ('KWD', 'OMR', 'BHD', 'JOD', 'TND') THEN 3 \
             ELSE 2 END"
    )
}

/// Canonical form of a currency-format setting value, or a validation
/// refusal naming the field.
///
/// The format getters promise a closed vocabulary, and downstream
/// parsers match it exactly (the receipt grouping parser treats
/// anything unrecognised as no grouping), so storing a value outside
/// the vocabulary does not fail at the write -- it silently changes
/// how amounts are grouped and read later. Refuse it here, like
/// `set_default_currency` refuses a malformed code, leaving the
/// previous value untouched. A padded or upper-case spelling of a
/// real value canonicalises to the form exact-match readers expect.
fn canonical_format_setting(
    field: &'static str,
    raw: &str,
    allowed: &[&str],
) -> Result<String, CurrencyError> {
    let canonical = raw.trim().to_ascii_lowercase();
    if allowed.contains(&canonical.as_str()) {
        Ok(canonical)
    } else {
        Err(CurrencyError::validation(
            field,
            format!("{field} must be one of {}; got {raw:?}", allowed.join("/")),
        ))
    }
}

/// Canonical form of a stored currency-format setting value.
///
/// The write side (`canonical_format_setting`) refuses values
/// outside the vocabulary, but rows written before that refusal --
/// or hand-edited since -- can hold a padded or upper-case
/// spelling of a real value. The getters promise a closed
/// vocabulary and downstream readers match it exactly, so
/// returning the stored spelling reads as a different setting: a
/// stored `"COMMA"` decimal separator matches neither `"dot"` nor
/// `"comma"` and amounts render with the wrong separator, and a
/// stored `"DOT"` thousands separator ungroups large amounts.
/// The strict platform typed getters would refuse `" CODE "`
/// before normalisation could run, so -- like the bridge
/// thousands-separator DTO -- read the raw row, normalise, then
/// validate against the vocabulary: a real value's spelling
/// canonicalises, a genuinely bogus value still refuses naming
/// the field instead of silently reading as the default, and an
/// absent row keeps the setting's default.
fn stored_format_setting(
    conn: &Connection,
    key: &'static str,
    field: &'static str,
    default: &'static str,
    allowed: &[&str],
) -> Result<String, CurrencyError> {
    let Some(raw) = platform_core::settings::Settings::get(conn, key)? else {
        return Ok(default.into());
    };
    canonical_format_setting(field, &raw, allowed)
}

/// Database access repository for currency and exchange-rate data.
pub struct CurrencyRepository<'a> {
    conn: &'a Connection,
}

impl<'a> CurrencyRepository<'a> {
    /// Create a new `CurrencyRepository` borrowing a SQLite connection.
    pub fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// List all currencies from the ISO-4217 table, ordered by code.
    ///
    /// Unusable stored rows read as absent, mirroring
    /// `usable_stored_rate` -- see `usable_stored_currency`.
    pub fn list_currencies(&self) -> Result<Vec<CurrencyDto>, CurrencyError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT code, name, minor_exponent, symbol FROM currencies
             WHERE {usable}
             ORDER BY code",
            usable = usable_stored_currency("")
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(CurrencyDto {
                code: row.get(0)?,
                name: row.get(1)?,
                minor_exponent: row.get(2)?,
                symbol: row.get(3)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Default safety cap for `list_exchange_rates` to prevent unbounded memory growth (O-M62).
    pub const DEFAULT_MAX_EXCHANGE_RATES: u32 = 500;

    /// List all exchange rates ordered by `(from_currency, to_currency)`,
    /// newest effective date first WITHIN each pair (CUR-04: consumers
    /// that take the first match per pair must get the current rate, not
    /// the oldest inserted).
    ///
    /// Bounded by [`Self::DEFAULT_MAX_EXCHANGE_RATES`] (O-M62). For custom bounds,
    /// see [`Self::list_exchange_rates_bounded`].
    pub fn list_exchange_rates(&self) -> Result<Vec<ExchangeRateRow>, CurrencyError> {
        self.list_exchange_rates_bounded(Self::DEFAULT_MAX_EXCHANGE_RATES)
    }

    /// List exchange rates with an explicit upper bound (O-M62).
    ///
    /// Prevents unbounded memory growth when long-lived stores accumulate
    /// thousands of daily rate changes. Ordered newest first.
    ///
    /// Unusable stored rows (non-positive rate, same-currency pair,
    /// non-canonical effective date) are treated as absent on every
    /// read path in this repository -- see `usable_stored_rate`.
    pub fn list_exchange_rates_bounded(
        &self,
        limit: u32,
    ) -> Result<Vec<ExchangeRateRow>, CurrencyError> {
        let limit = limit.clamp(1, 1000);
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, from_currency, to_currency, rate_millionths, source, effective_date, created_at
             FROM exchange_rates
             WHERE {usable}
             ORDER BY from_currency, to_currency, effective_date DESC, created_at DESC, rowid DESC
             LIMIT ?1",
            usable = usable_stored_rate("")
        ))?;
        let rows = stmt.query_map([limit], |row| {
            Ok(ExchangeRateRow {
                id: row.get(0)?,
                from_currency: row.get(1)?,
                to_currency: row.get(2)?,
                rate_millionths: row.get(3)?,
                source: row.get(4)?,
                effective_date: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// The CURRENT rate for every pair — one row per
    /// `(from_currency, to_currency)`, the full history excluded (CUR-11).
    ///
    /// `list_exchange_rates` grows without bound as rates are recorded;
    /// consumers that only ever read the first row per pair (dashboards,
    /// converters, the no-session PaymentModal fallback) should use this
    /// instead of shipping every historical row over IPC. Ordering within
    /// a pair mirrors the CUR-04 rule: newest `effective_date` wins —
    /// `UNIQUE(from, to, effective_date)` makes ties impossible, so the
    /// `created_at`/`rowid` tail of the ordering is defence in depth.
    /// The winning row is matched by `rowid`, not `id`: in a table
    /// rebuilt without the PRIMARY KEY, rows sharing the winner's id
    /// (an older rate, a corrupt negative twin) would otherwise all
    /// match and break the one-row-per-pair promise.
    pub fn list_latest_exchange_rates(&self) -> Result<Vec<ExchangeRateRow>, CurrencyError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT er.id, er.from_currency, er.to_currency, er.rate_millionths,
                    er.source, er.effective_date, er.created_at
             FROM exchange_rates er
             WHERE er.rowid = (
                 SELECT e2.rowid FROM exchange_rates e2
                 WHERE e2.from_currency = er.from_currency
                   AND e2.to_currency = er.to_currency
                   AND {usable}
                 ORDER BY e2.effective_date DESC, e2.created_at DESC, e2.rowid DESC
                 LIMIT 1
             )
             ORDER BY er.from_currency, er.to_currency",
            usable = usable_stored_rate("e2.")
        ))?;
        let rows = stmt.query_map([], |row| {
            Ok(ExchangeRateRow {
                id: row.get(0)?,
                from_currency: row.get(1)?,
                to_currency: row.get(2)?,
                rate_millionths: row.get(3)?,
                source: row.get(4)?,
                effective_date: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// List exchange rates for a specific currency pair, ordered by
    /// effective date descending (most recent first).
    ///
    /// CUR-08: the checkout path must not load the full rate history; this
    /// bounds the query to the pair the payment modal actually needs.
    pub fn list_exchange_rates_for_pair(
        &self,
        from_currency: &str,
        to_currency: &str,
    ) -> Result<Vec<ExchangeRateRow>, CurrencyError> {
        let from_currency = normalize_currency_code(from_currency);
        let to_currency = normalize_currency_code(to_currency);
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, from_currency, to_currency, rate_millionths, source, effective_date, created_at
             FROM exchange_rates
             WHERE from_currency = ?1 AND to_currency = ?2 AND {usable}
             ORDER BY effective_date DESC, created_at DESC, rowid DESC",
            usable = usable_stored_rate("")
        ))?;
        let rows = stmt.query_map(rusqlite::params![from_currency, to_currency], |row| {
            Ok(ExchangeRateRow {
                id: row.get(0)?,
                from_currency: row.get(1)?,
                to_currency: row.get(2)?,
                rate_millionths: row.get(3)?,
                source: row.get(4)?,
                effective_date: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    /// Return the exchange rate for a pair that is effective **on or
    /// before** `as_of_date`, preferring the most recent effective date
    /// (CUR-04). When no rate is effective on or before the date, returns
    /// the earliest rate *after* the date as a forward-looking fallback
    /// (a rate with a future effective date is still better than none when
    /// the store just added it). Returns `None` when the pair has no rate
    /// at all. Ties on `(effective_date, created_at)` -- possible
    /// only in a table rebuilt without the uniqueness rule -- break
    /// by `rowid DESC` (last writer wins) on every read door, so
    /// this, the pair/bounded lists, and
    /// `list_latest_exchange_rates` always name the same winner.
    pub fn get_latest_exchange_rate(
        &self,
        from_currency: &str,
        to_currency: &str,
        as_of_date: &str,
    ) -> Result<Option<ExchangeRateRow>, CurrencyError> {
        let from_currency = normalize_currency_code(from_currency);
        let to_currency = normalize_currency_code(to_currency);
        let as_of_date = canonical_effective_date(as_of_date)?;
        // 1. Most recent rate effective on or before the requested date.
        let on_or_before = self.conn.query_row(
            &format!(
                "SELECT id, from_currency, to_currency, rate_millionths, source, effective_date, created_at
                 FROM exchange_rates
                 WHERE from_currency = ?1 AND to_currency = ?2 AND effective_date <= ?3
                   AND {usable}
                 ORDER BY effective_date DESC, created_at DESC, rowid DESC
                 LIMIT 1",
                usable = usable_stored_rate("")
            ),
            rusqlite::params![from_currency, to_currency, as_of_date],
            |row| {
                Ok(ExchangeRateRow {
                    id: row.get(0)?,
                    from_currency: row.get(1)?,
                    to_currency: row.get(2)?,
                    rate_millionths: row.get(3)?,
                    source: row.get(4)?,
                    effective_date: row.get(5)?,
                    created_at: row.get(6)?,
                })
            },
        );
        match on_or_before {
            Ok(row) => return Ok(Some(row)),
            Err(rusqlite::Error::QueryReturnedNoRows) => {}
            Err(e) => return Err(e.into()),
        }

        // 2. Earliest forward-looking rate (rate added with a future date).
        let forward = self.conn.query_row(
            &format!(
                "SELECT id, from_currency, to_currency, rate_millionths, source, effective_date, created_at
                 FROM exchange_rates
                 WHERE from_currency = ?1 AND to_currency = ?2 AND effective_date > ?3
                   AND {usable}
                 ORDER BY effective_date ASC, created_at ASC, rowid DESC
                 LIMIT 1",
                usable = usable_stored_rate("")
            ),
            rusqlite::params![from_currency, to_currency, as_of_date],
            |row| {
                Ok(ExchangeRateRow {
                    id: row.get(0)?,
                    from_currency: row.get(1)?,
                    to_currency: row.get(2)?,
                    rate_millionths: row.get(3)?,
                    source: row.get(4)?,
                    effective_date: row.get(5)?,
                    created_at: row.get(6)?,
                })
            },
        );
        match forward {
            Ok(row) => Ok(Some(row)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Whether `code` names a row of the ISO-4217 `currencies` table.
    ///
    /// MSL-49: `exchange_rates.from_currency`/`to_currency` are
    /// `REFERENCES currencies(code)`, so an unknown code was rejected by the
    /// FK — as a raw `Db(SqliteFailure(ConstraintViolation))` that named no
    /// field and read as a storage fault. The existing tests asserted only
    /// `is_err()`, which is why the wrong kind went unnoticed. Checking here
    /// turns it into the `Validation { field }` the caller can act on, and
    /// costs one indexed lookup instead of a failed INSERT.
    fn currency_exists(&self, code: &str) -> Result<bool, CurrencyError> {
        // Presence is not enough: a stored row the list deems
        // unusable (exponent not canonical for its code, type-corrupt fields)
        // must not denominate a new rate either, or the write door
        // persists a conversion the picker can never offer and
        // whose exponent would mis-scale the amount.
        let n: i64 = self.conn.query_row(
            &format!(
                "SELECT COUNT(*) FROM currencies WHERE code = ?1 AND {usable}",
                usable = usable_stored_currency("")
            ),
            rusqlite::params![code],
            |row| row.get(0),
        )?;
        Ok(n > 0)
    }

    /// Create a new exchange rate entry.
    ///
    /// `rate_millionths` is the fixed-point exchange rate at a 6-decimal
    /// scale (e.g. `0.92` → `920_000`). Strictly positive — zero and
    /// negative rates are rejected at this layer. A second rate for the
    /// same `(from, to, effective_date)` is refused as `Validation`
    /// naming `effective_date` (use [`Self::upsert_exchange_rate`] to
    /// replace one deliberately).
    pub fn create_exchange_rate(
        &self,
        from_currency: &str,
        to_currency: &str,
        rate_millionths: i64,
        source: &str,
        effective_date: &str,
    ) -> Result<ExchangeRateRow, CurrencyError> {
        if rate_millionths <= 0 {
            return Err(CurrencyError::validation(
                "rate_millionths",
                "rate must be strictly positive; zero and negative exchange rates are not valid",
            ));
        }
        if from_currency.trim().is_empty() {
            return Err(CurrencyError::validation(
                "from_currency",
                "from_currency must not be empty",
            ));
        }
        if to_currency.trim().is_empty() {
            return Err(CurrencyError::validation(
                "to_currency",
                "to_currency must not be empty",
            ));
        }
        if source.trim().is_empty() {
            return Err(CurrencyError::validation(
                "source",
                "source must not be empty",
            ));
        }
        if effective_date.trim().is_empty() {
            return Err(CurrencyError::validation(
                "effective_date",
                "effective_date must not be empty",
            ));
        }
        let id = uuid::Uuid::now_v7().to_string();
        // Normalize currency codes to canonical uppercase: validation
        // accepts mixed case ("usd") and trims for emptiness, but lookups
        // (get_latest, CUR-08) compare exact stored codes — a lowercase
        // row would be invisible to the uppercase form.
        let from_currency = normalize_currency_code(from_currency);
        let to_currency = normalize_currency_code(to_currency);
        // A same-currency pair is refused after normalization, not only
        // by exact string compare at the bridge: "USD" -> "usd" would
        // otherwise persist a USD->USD rate that latest-rate selection
        // could apply instead of the identity rate.
        if from_currency == to_currency {
            return Err(CurrencyError::validation(
                "to_currency",
                "from_currency and to_currency must differ",
            ));
        }
        // Source is stored trimmed like the codes, and the date in
        // canonical zero-padded form: a padded or non-padded date
        // would evade the (from, to, effective_date) uniqueness
        // rule and sort away from its chronological place.
        let source = source.trim();
        let effective_date = canonical_effective_date(effective_date)?;
        // MSL-49: refuse an unknown code here, naming the field, rather than
        // letting the FK surface it as an opaque storage failure.
        for (field, code) in [
            ("from_currency", &from_currency),
            ("to_currency", &to_currency),
        ] {
            if !self.currency_exists(code)? {
                return Err(CurrencyError::validation(
                    field,
                    format!("{field} must be an ISO-4217 code present in currencies; got {code:?}"),
                ));
            }
        }
        // F-022: the INSERT and its read-back SELECT run inside one
        // transaction so the returned row is a consistent snapshot of
        // exactly what was committed (never write outside a transaction).
        let tx = self.conn.unchecked_transaction()?;
        // A duplicate (pair, effective_date) is a caller error, not a
        // storage fault: map SQLITE_CONSTRAINT_UNIQUE (2067) to the
        // Validation the caller can act on, mirroring the PG twin's
        // unique-violation -> 409 and the unknown-currency check above
        // (MSL-49). Only the unique code maps — an FK/CHECK failure
        // stays a Db error. The transaction drops uncommitted, so the
        // original row is untouched.
        tx.execute(
            "INSERT INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![id, from_currency, to_currency, rate_millionths, source, effective_date],
        )
        .map_err(|e| match e {
            rusqlite::Error::SqliteFailure(ref err, _) if err.extended_code.get() == 2067 => {
                CurrencyError::validation(
                    "effective_date",
                    format!(
                        "an exchange rate for {from_currency}->{to_currency} already \
                         exists on {effective_date}; delete it or upsert to replace it"
                    ),
                )
            }
            other => other.into(),
        })?;
        let row = {
            let mut stmt = tx.prepare(
                "SELECT id, from_currency, to_currency, rate_millionths, source, effective_date, created_at FROM exchange_rates WHERE id = ?1"
            )?;
            stmt.query_row(rusqlite::params![id], |row| {
                Ok(ExchangeRateRow {
                    id: row.get(0)?,
                    from_currency: row.get(1)?,
                    to_currency: row.get(2)?,
                    rate_millionths: row.get(3)?,
                    source: row.get(4)?,
                    effective_date: row.get(5)?,
                    created_at: row.get(6)?,
                })
            })?
        };
        tx.commit()?;
        Ok(row)
    }

    /// Insert or replace an exchange rate.
    ///
    /// Uses `INSERT OR REPLACE` so that a rate with the same
    /// `(from_currency, to_currency, effective_date)` is replaced
    /// with a new row and a fresh id. `rate_millionths` is at the 6-decimal
    /// scale. Zero and negative rates are rejected.
    pub fn upsert_exchange_rate(
        &self,
        from_currency: &str,
        to_currency: &str,
        rate_millionths: i64,
        source: &str,
        effective_date: &str,
    ) -> Result<ExchangeRateRow, CurrencyError> {
        if rate_millionths <= 0 {
            return Err(CurrencyError::validation(
                "rate_millionths",
                "rate must be strictly positive; zero and negative exchange rates are not valid",
            ));
        }
        if from_currency.trim().is_empty() {
            return Err(CurrencyError::validation(
                "from_currency",
                "from_currency must not be empty",
            ));
        }
        if to_currency.trim().is_empty() {
            return Err(CurrencyError::validation(
                "to_currency",
                "to_currency must not be empty",
            ));
        }
        if source.trim().is_empty() {
            return Err(CurrencyError::validation(
                "source",
                "source must not be empty",
            ));
        }
        if effective_date.trim().is_empty() {
            return Err(CurrencyError::validation(
                "effective_date",
                "effective_date must not be empty",
            ));
        }
        let id = uuid::Uuid::now_v7().to_string();
        // Normalize currency codes (same as create): "USD " / "usd" must be
        // stored as "USD" so lookups by the trimmed uppercase code match.
        let from_currency = normalize_currency_code(from_currency);
        let to_currency = normalize_currency_code(to_currency);
        // A same-currency pair is refused after normalization, not only
        // by exact string compare at the bridge: "USD" -> "usd" would
        // otherwise persist a USD->USD rate that latest-rate selection
        // could apply instead of the identity rate.
        if from_currency == to_currency {
            return Err(CurrencyError::validation(
                "to_currency",
                "from_currency and to_currency must differ",
            ));
        }
        // Source is stored trimmed like the codes, and the date in
        // canonical zero-padded form: a padded or non-padded date
        // would evade the (from, to, effective_date) uniqueness
        // rule and sort away from its chronological place.
        let source = source.trim();
        let effective_date = canonical_effective_date(effective_date)?;
        // MSL-49: same membership check as create — see `currency_exists`.
        for (field, code) in [
            ("from_currency", &from_currency),
            ("to_currency", &to_currency),
        ] {
            if !self.currency_exists(code)? {
                return Err(CurrencyError::validation(
                    field,
                    format!("{field} must be an ISO-4217 code present in currencies; got {code:?}"),
                ));
            }
        }
        // F-022: same transactional write + read-back as create.
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT OR REPLACE INTO exchange_rates (id, from_currency, to_currency, rate_millionths, source, effective_date) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![id, from_currency, to_currency, rate_millionths, source, effective_date],
        )?;
        let row = {
            let mut stmt = tx.prepare(
                "SELECT id, from_currency, to_currency, rate_millionths, source, effective_date, created_at FROM exchange_rates WHERE id = ?1"
            )?;
            stmt.query_row(rusqlite::params![id], |row| {
                Ok(ExchangeRateRow {
                    id: row.get(0)?,
                    from_currency: row.get(1)?,
                    to_currency: row.get(2)?,
                    rate_millionths: row.get(3)?,
                    source: row.get(4)?,
                    effective_date: row.get(5)?,
                    created_at: row.get(6)?,
                })
            })?
        };
        tx.commit()?;
        Ok(row)
    }

    /// Delete an exchange rate by ID.
    pub fn delete_exchange_rate(&self, id: &str) -> Result<(), CurrencyError> {
        // F-022: single-statement write, still wrapped per the
        // never-write-outside-a-transaction rule.
        let tx = self.conn.unchecked_transaction()?;
        let affected = tx.execute(
            "DELETE FROM exchange_rates WHERE id = ?1",
            rusqlite::params![id],
        )?;
        tx.commit()?;
        if affected == 0 {
            return Err(CurrencyError::NotFound {
                entity: "exchange_rate",
                id: id.to_string(),
            });
        }
        Ok(())
    }

    // ── Currency-format settings (R2 Phase 5) ────────────────────────────

    /// Get the default currency code (ISO-4217), if set.
    ///
    /// Canonicalised on read: a value stored before write-side
    /// canonicalisation (or by another writer) can hold `" idr "`,
    /// and exact-match money consumers -- the receivables summary
    /// totals map, EOD currency slices -- would miss the store's own
    /// bucket and report another currency's money. A stored value
    /// that is not a three-letter code at all is returned verbatim:
    /// silently substituting a fallback currency would re-denominate
    /// the store, so the malformed value stays visible to the
    /// caller's own validation.
    pub fn get_default_currency(&self) -> Result<Option<String>, CurrencyError> {
        let val = platform_core::settings::Settings::get_default_currency(self.conn)?;
        Ok(val.map(|code| {
            let canonical = normalize_currency_code(&code);
            if canonical.len() == 3 && canonical.bytes().all(|b| b.is_ascii_alphabetic()) {
                canonical
            } else {
                code
            }
        }))
    }

    /// Set the default currency code.
    ///
    /// Stored in canonical form (trimmed, uppercased) like every
    /// exchange-rate code in this repository: the scoped bridge door
    /// validates with `Currency::from_str`, which accepts `"idr"`
    /// and normalises it, so storing the argument verbatim split
    /// one currency into two exact-match buckets. A malformed code
    /// is refused here, naming the field, instead of surfacing at
    /// checkout as an invalid default far from the write; the
    /// previous value is left untouched.
    pub fn set_default_currency(&self, code: &str) -> Result<(), CurrencyError> {
        let canonical = normalize_currency_code(code);
        if canonical.len() != 3 || !canonical.bytes().all(|b| b.is_ascii_alphabetic()) {
            return Err(CurrencyError::validation(
                "code",
                format!("code must be a three-letter ISO-4217 currency code; got {code:?}"),
            ));
        }
        platform_core::settings::Settings::set_default_currency(self.conn, &canonical)?;
        Ok(())
    }

    /// Get the currency display format: `"symbol"` or `"code"`.
    pub fn get_currency_format(&self) -> Result<String, CurrencyError> {
        stored_format_setting(
            self.conn,
            platform_core::settings::keys::CURRENCY_FORMAT,
            "currency_format",
            "symbol",
            &["symbol", "code"],
        )
    }

    /// Set the currency display format.
    pub fn set_currency_format(&self, fmt: &str) -> Result<(), CurrencyError> {
        let fmt = canonical_format_setting("currency_format", fmt, &["symbol", "code"])?;
        platform_core::settings::Settings::set_currency_format(self.conn, &fmt)?;
        Ok(())
    }

    /// Get the currency symbol position: `"prefix"` or `"suffix"`.
    pub fn get_currency_symbol_position(&self) -> Result<String, CurrencyError> {
        stored_format_setting(
            self.conn,
            platform_core::settings::keys::CURRENCY_SYMBOL_POSITION,
            "currency_symbol_position",
            "prefix",
            &["prefix", "suffix"],
        )
    }

    /// Set the currency symbol position.
    pub fn set_currency_symbol_position(&self, pos: &str) -> Result<(), CurrencyError> {
        let pos = canonical_format_setting("currency_symbol_position", pos, &["prefix", "suffix"])?;
        platform_core::settings::Settings::set_currency_symbol_position(self.conn, &pos)?;
        Ok(())
    }

    /// Get the decimal separator: `"dot"` or `"comma"`.
    pub fn get_currency_decimal_separator(&self) -> Result<String, CurrencyError> {
        stored_format_setting(
            self.conn,
            platform_core::settings::keys::CURRENCY_DECIMAL_SEPARATOR,
            "currency_decimal_separator",
            "dot",
            &["dot", "comma"],
        )
    }

    /// Set the decimal separator.
    pub fn set_currency_decimal_separator(&self, sep: &str) -> Result<(), CurrencyError> {
        let sep = canonical_format_setting("currency_decimal_separator", sep, &["dot", "comma"])?;
        platform_core::settings::Settings::set_currency_decimal_separator(self.conn, &sep)?;
        Ok(())
    }

    /// Get the thousands separator: `"comma"`, `"dot"`, `"space"`, or `"none"`.
    pub fn get_currency_thousands_separator(&self) -> Result<String, CurrencyError> {
        stored_format_setting(
            self.conn,
            platform_core::settings::keys::CURRENCY_THOUSANDS_SEPARATOR,
            "currency_thousands_separator",
            "comma",
            &["comma", "dot", "space", "none"],
        )
    }

    /// Set the thousands separator.
    pub fn set_currency_thousands_separator(&self, sep: &str) -> Result<(), CurrencyError> {
        let sep = canonical_format_setting(
            "currency_thousands_separator",
            sep,
            &["comma", "dot", "space", "none"],
        )?;
        platform_core::settings::Settings::set_currency_thousands_separator(self.conn, &sep)?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
