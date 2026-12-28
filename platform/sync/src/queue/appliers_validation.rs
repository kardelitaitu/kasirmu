//! Ingest gates for the remote-effect appliers: the remote-sync settings
//! policy check plus the identity, timestamp, settings-value and currency
//! refusals every pull arm runs before applying, split out of `appliers.rs`
//! (2026-12-25, per-file size budget). Behaviour-preserving move only; the
//! four formerly-private currency helpers are now `pub(super)` because the
//! refund and sale/payment families call them — still no wider than `queue`.

use foundation::identity::{trimmed_identity, trimmed_identity_strict_control};
use kasirmu_core::error::CoreError;
use kasirmu_core::settings::Settings;
// `IngestPolicyKind` is the TRAIT that provides `admits()`; importing only the
// `IngestPolicy` enum gives `E0599: no method named 'admits'`.
use kasirmu_core::settings::{IngestPolicy, IngestPolicyKind};
use rusqlite::OptionalExtension;

use super::appliers_payloads::{PaymentPayload, RefundPayload, SalePayload, SettingsUpdatePayload};

/// The ONE remote-ingest gate for the sync lane.
///
/// Delegates to the sealed [`IngestPolicy::RemoteSync`] policy owned by
/// platform-core (re-exported through `kasirmu_core::settings`), which refuses every
/// credential in `SECRET_KEY_DENY_LIST`, every device-bound identity in
/// `NON_EXPORTABLE_DEVICE_KEYS` (`machine_id`, `sync_terminal_id`) and every
/// lifecycle-manager prefix (`local_api.*`, `lan_server.*`). This lane owns no
/// key list of its own.
///
/// Both dispatchers now WRITE through the funnel accessor
/// `Settings::set_with_policy(..., IngestPolicy::RemoteSync)`, which decides and
/// warns in one place (delegated to platform-core through the `kasirmu_core::Settings`
/// facade, so this crate needs no `platform-core` dependency edge). This
/// boundary remains for the one place that must ask the question WITHOUT
/// writing: [`crate::queue::settings_change_of`], which must not report a refused key as a
/// change. It is the same predicate the accessor applies, so the two cannot
/// disagree.
///
/// A refusal is warn-and-continue, never an error: the precedent is the
/// unsupported-action arm at the foot of `apply_remote` and the non-fatal delta
/// write in both settings arms. Aborting a pull over one disallowed key would
/// let the server deny service to the whole tenant.
pub(super) fn remote_sync_admits(key: &str) -> bool {
    IngestPolicy::RemoteSync.admits(key)
}

/// Payload for the `finalize_sale` sync action — the cloud webhook path
/// enqueues `{"sale_id": …}` after payment capture so the pending sale
/// An empty/whitespace or whitespace-padded sale_id names no sale:
/// both sale arms would match zero rows and read that as "already satisfied", receipting a malformed
/// payload as applied. Refuse permanently instead (same class as the
/// empty-SKU product.deleted fix).
pub(super) fn refuse_empty_sale_id(sale_id: &str) -> Result<(), CoreError> {
    refuse_empty_identity("sale_id", sale_id)
}

/// An empty/whitespace identity field names nothing, and a
/// whitespace-PADDED one names a row that does not exist: refund/payment
/// arms read the resulting zero-row probe as "absent sale / already
/// applied" and receipt a malformed payload as applied (the refund arm
/// even credits stock), a padded settings key writes a row no reader
/// exact-matches, and a padded sku deducts/adjusts nothing. A
/// control-bearing identity is the same drift one byte deeper: it
/// exact-matches nothing a producer minted, and an interior tab or DEL
/// survives the trim test. No producer pads or embeds controls in an
/// identity it minted, so both shapes are payload drift, exactly like
/// the padded tombstone identities `product_delete_sku` and
/// `customer_erasure_identity` already refuse. Refuse permanently,
/// naming the field.
///
/// The verdicts are the foundation identity seam's trimmed forms,
/// used as verdicts only -- an accepted value is stored verbatim,
/// never repaired into its trimmed spelling. This gate deliberately
/// does NOT take the seam's strict classification: it also serves
/// fields whose producer values may carry an interior space (a
/// spaced SKU is mintable at the product door, the settings
/// namespace is open, an idempotency key is opaque), and refusing
/// every interior whitespace would quarantine legitimate payloads.
/// The truth table is therefore unchanged: blank is "empty",
/// padding is "whitespace-padded", an interior control (tab
/// included) is "control characters", and an interior space is
/// accepted. The check order is load-bearing for the message: a
/// padded control-bearing value reads "whitespace-padded", exactly
/// as before.
pub(super) fn refuse_empty_identity(field: &'static str, value: &str) -> Result<(), CoreError> {
    let Some(normalised) = trimmed_identity(Some(value.to_string())) else {
        return Err(CoreError::Validation {
            field,
            message: format!("{field} must not be empty"),
        });
    };
    if normalised != value {
        return Err(CoreError::Validation {
            field,
            message: format!("{field} must not be whitespace-padded"),
        });
    }
    if trimmed_identity_strict_control(Some(normalised)).is_none() {
        return Err(CoreError::Validation {
            field,
            message: format!("{field} must not contain control characters"),
        });
    }
    Ok(())
}

/// Identity gate for `refund_sale`: its own id, the sale it names, the
/// staff identity it attributes the refund to, and every line identity
/// (line id, sale line, sku and, when present, the location the stock
/// credit lands at). Header-only gating let a padded line sku/location
/// credit stock no reader exact-matches and booked lines under ids
/// nothing can join to; all lines are checked before any credit moves.
/// An absent `location_id` stays legitimate (older senders, legacy
/// sales — the credit lands at the canonical default).
pub(super) fn refuse_empty_refund_identity(payload: &RefundPayload) -> Result<(), CoreError> {
    refuse_empty_identity("id", &payload.id)?;
    refuse_empty_sale_id(&payload.sale_id)?;
    refuse_empty_identity("processed_by", &payload.processed_by)?;
    for line in &payload.lines {
        refuse_empty_identity("refund_line.id", &line.id)?;
        refuse_empty_identity("refund_line.sale_line_id", &line.sale_line_id)?;
        refuse_empty_identity("refund_line.sku", &line.sku)?;
        if let Some(location_id) = &line.location_id {
            refuse_empty_identity("refund_line.location_id", location_id)?;
        }
    }
    Ok(())
}

/// Identity gate for `payment.recorded`: its own id, the sale it names,
/// and the idempotency key when present (an empty key would probe and
/// dedupe against every other empty-key tender).
pub(super) fn refuse_empty_payment_identity(payload: &PaymentPayload) -> Result<(), CoreError> {
    refuse_empty_identity("id", &payload.id)?;
    refuse_empty_sale_id(&payload.sale_id)?;
    if let Some(key) = &payload.idempotency_key {
        refuse_empty_identity("idempotency_key", key)?;
    }
    Ok(())
}

/// Env var overriding the future clock-skew tolerance, in whole
/// hours. Follows the sync lane's existing tunable convention
/// (`OZ_IMG_PUSH_JITTER_MIN`/`MAX` in `image_push.rs`): read at the
/// gate, parse-or-default, no settings row a remote item could
/// itself rewrite to widen its own tolerance.
pub(super) const MAX_FUTURE_SKEW_ENV: &str = "OZ_SYNC_MAX_FUTURE_SKEW_HOURS";

/// Owner-approved default tolerance (2026-12-25): a producer clock
/// may run up to 24h ahead of this terminal before its stamps
/// quarantine.
const DEFAULT_MAX_FUTURE_SKEW_HOURS: i64 = 24;

/// Parse the configured tolerance. Absent, unparseable or negative
/// values fall back to the default — a misconfiguration must
/// neither quarantine every legitimate item nor silently disable
/// the bound. An explicit `0` is honoured (strict: no future
/// stamp applies).
pub(super) fn parse_max_future_skew_hours(raw: Option<&str>) -> i64 {
    raw.and_then(|value| value.trim().parse::<i64>().ok())
        .filter(|hours| *hours >= 0)
        .unwrap_or(DEFAULT_MAX_FUTURE_SKEW_HOURS)
}

fn max_future_skew_hours() -> i64 {
    parse_max_future_skew_hours(std::env::var(MAX_FUTURE_SKEW_ENV).ok().as_deref())
}

/// Parse a producer `created_at` to an instant: RFC3339 with any
/// offset/fractional precision, or the legacy SQLite
/// space-separated naive form read as UTC. `None` is a shape no
/// legitimate producer emits.
fn parse_created_at(created_at: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let trimmed = created_at.trim();
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Some(parsed.with_timezone(&chrono::Utc));
    }
    ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S"]
        .iter()
        .find_map(|fmt| chrono::NaiveDateTime::parse_from_str(trimmed, fmt).ok())
        .map(|parsed| parsed.and_utc())
}

/// Refuse a `created_at` beyond the future clock-skew tolerance.
///
/// Producer evidence (2026-12-25): originators mint `now()` —
/// `Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)` in
/// core, SQLite `strftime('%Y-%m-%dT%H:%M:%fZ', 'now')` column
/// defaults, JS `Date.toISOString()`. A stamp further ahead than
/// the tolerance is a broken or hostile clock: applied verbatim
/// it wins every `(created_at, id)` ordering and LWW comparison
/// forever (a year-9999 settings stamp could never be overwritten
/// by a legitimate write). Refusing permanently (Validation
/// naming `created_at`) quarantines the item in the dead-letter
/// queue on first failure — operator-visible, payload retained,
/// recoverable by requeue once the producer clock is fixed or
/// [`MAX_FUTURE_SKEW_ENV`] is raised. Past skew is deliberately
/// unbounded: an old stamp loses LWW on its own and harms nothing.
/// An unparseable stamp is not this gate's refusal (it cannot be
/// proven future); [`refuse_implausible_created_at`] owns that
/// where the payload carries the stamp, and the settings stamp
/// normaliser refuses it on its own path.
pub(super) fn refuse_far_future_created_at_at(
    created_at: &str,
    now: chrono::DateTime<chrono::Utc>,
    tolerance_hours: i64,
) -> Result<(), CoreError> {
    let Some(parsed) = parse_created_at(created_at) else {
        return Ok(());
    };
    let tolerance_hours = tolerance_hours.max(0);
    // An unrepresentable bound (absurd configured tolerance) is
    // effectively no bound, which is what the operator asked for.
    let Some(bound) = chrono::Duration::try_hours(tolerance_hours)
        .and_then(|tolerance| now.checked_add_signed(tolerance))
    else {
        return Ok(());
    };
    if parsed > bound {
        return Err(CoreError::Validation {
            field: "created_at",
            message: format!(
                "created_at {created_at:?} is more than {tolerance_hours}h in the                  future (clock-skew tolerance, {MAX_FUTURE_SKEW_ENV}); quarantining                  for operator requeue after the producer clock or tolerance is fixed"
            ),
        });
    }
    Ok(())
}

/// [`refuse_far_future_created_at_at`] against this terminal's
/// clock and the configured tolerance.
pub(super) fn refuse_far_future_created_at(created_at: &str) -> Result<(), CoreError> {
    refuse_far_future_created_at_at(created_at, chrono::Utc::now(), max_future_skew_hours())
}

/// Refuse a `created_at` no legitimate producer emits, or one
/// beyond the future clock-skew tolerance.
///
/// The payload carries the originator's stamp verbatim into
/// ledger/payment/refund rows ordered by `(created_at, id)`.
/// Garbage inserted verbatim is an unorderable row receipted as
/// applied; a far-future stamp is an orderable row that wins
/// forever. Both refuse permanently, naming the field.
/// Conservative on shape, because refusing a real producer format
/// would quarantine real sync: every shape [`parse_created_at`]
/// accepts passes the shape gate.
pub(super) fn refuse_implausible_created_at(created_at: &str) -> Result<(), CoreError> {
    if parse_created_at(created_at).is_none() {
        return Err(CoreError::Validation {
            field: "created_at",
            message: format!("created_at is not a producer timestamp: {created_at:?}"),
        });
    }
    refuse_far_future_created_at(created_at)
}

/// Timestamp gate for `refund_sale`: header and every line, checked
/// before any stock credit moves.
pub(super) fn refuse_implausible_refund_created_at(
    payload: &RefundPayload,
) -> Result<(), CoreError> {
    refuse_implausible_created_at(&payload.created_at)?;
    for line in &payload.lines {
        refuse_implausible_created_at(&line.created_at)?;
    }
    Ok(())
}

/// Identity gate for `settings.update`/`settings.change`: an empty key
/// writes a settings row naming nothing and reports a change for it.
pub(super) fn refuse_empty_settings_key(payload: &SettingsUpdatePayload) -> Result<(), CoreError> {
    refuse_empty_identity("key", &payload.key)
}

/// Value gate for an ADMITTED `settings.update`/`settings.change`,
/// returning the value to store (canonicalised where the typed reader
/// re-parses it). Callers run this only when the ingest policy admits
/// the key, so a refused hazard/credential key keeps its established
/// warn-and-consume semantics instead of quarantining.
///
/// The rule itself lives in platform-core
/// (`Settings::validated_value`, asked here through the `kasirmu_core`
/// facade — this crate has no platform-core edge) and is the SAME
/// gate the local tracked funnel enforces, so the writing door and
/// the receiving door cannot drift: since 2026-12-25 a generic local
/// batch can no longer write garbage typed values that peers would
/// refuse while local readers saw them. Producer evidence and the
/// open-namespace / no-size-cap reasoning live with the rule.
pub(super) fn validated_settings_value(
    payload: &SettingsUpdatePayload,
) -> Result<String, CoreError> {
    Settings::validated_value(&payload.key, &payload.value, &payload.terminal_id)
}

/// Identity gate for `complete_sale`: a present-but-empty sale_id keys
/// the receipt on `sale::deduct` (every such sale dedupes against the
/// others) and an empty line sku deducts against no product. Absent
/// sale_id stays legitimate (pre-field payloads). All lines checked
/// before any deduction moves.
pub(super) fn refuse_empty_complete_sale_identity(payload: &SalePayload) -> Result<(), CoreError> {
    if let Some(sale_id) = &payload.sale_id {
        refuse_empty_sale_id(sale_id)?;
    }
    for line in &payload.line_items {
        refuse_empty_identity("sku", &line.sku)?;
    }
    Ok(())
}

/// Parse a pull payload's currency into the typed [`foundation::Currency`],
/// whose `FromStr` accepts any three ASCII letters and normalizes to
/// uppercase — the same acceptance every producer door applies
/// (`args.currency.parse()` in the bridge, typed `Money` everywhere
/// else), so no legitimate payload is refused for its spelling, and
/// no non-ISO-list code a producer minted (`XXX` and friends, which
/// foundation deliberately admits) is quarantined here either.
/// Trimming mirrors the payment arm's existing leniency: a local row
/// spelled with padding must not dead-letter money denominated in
/// the same currency. The PARSED value is what callers store, so
/// the canonical code — never the payload bytes — reaches rows that
/// exact-match SQL reads back.
pub(super) fn parse_pull_currency(
    field: &'static str,
    raw: &str,
) -> Result<foundation::Currency, CoreError> {
    raw.trim()
        .parse::<foundation::Currency>()
        .map_err(|_| CoreError::Validation {
            field,
            message: format!("{field} {raw:?} is not an ISO-4217 code"),
        })
}

/// Currency gate for `complete_sale`: a present currency must parse
/// and, where the sale row exists here, be the sale's own currency
/// (spelling variants accepted). Absent currency or absent sale
/// applies exactly as before — the deduction is units, and only a
/// proven divergence refuses.
pub(super) fn refuse_mismatched_complete_sale_currency(
    conn: &rusqlite::Connection,
    payload: &SalePayload,
) -> Result<(), CoreError> {
    let Some(raw) = &payload.currency else {
        return Ok(());
    };
    let parsed = parse_pull_currency("currency", raw)?;
    let Some(sale_id) = &payload.sale_id else {
        return Ok(());
    };
    let sale_currency: Option<String> = conn
        .query_row(
            "SELECT currency FROM sales WHERE id = ?1",
            rusqlite::params![sale_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(sale_currency) = sale_currency
        && sale_currency.trim().parse::<foundation::Currency>().ok() != Some(parsed)
    {
        return Err(CoreError::CurrencyMismatch(sale_currency, raw.clone()));
    }
    Ok(())
}

/// Currency gate for `payment.recorded`, run by both dispatchers
/// BEFORE the sale-present branch: a tender whose sale is absent
/// here is consumed without a row, but a garbage currency is not a
/// topology fact — it is a payload no producer mints (the outbox
/// carries the sale's typed `Currency` bytes), and receipting it as
/// applied is the silent acceptance the garbage-`created_at` gate
/// already refuses for this arm.
pub(super) fn refuse_unparseable_payment_currency(
    payload: &PaymentPayload,
) -> Result<(), CoreError> {
    parse_pull_currency("currency", &payload.currency)?;
    Ok(())
}

/// Validate a refund's header AND line currencies, returning the
/// header's canonical code for storage.
///
/// The header alone was checked against the sale; a line's currency
/// was never read, so a USD refund whose line claimed EUR inserted
/// that line verbatim and measured its `line_minor` against the USD
/// per-line ceiling as if the units were comparable. The producer
/// cannot mint the divergence: the bridge folds every line's parsed
/// currency into the sale-currency total (`checked_add` refuses a
/// mismatch) and the outbox carries those same bytes for header and
/// lines. Runs on BOTH apply paths — absent-sale there is no row to
/// constrain, only stock to credit, and a corrupt payload must not
/// credit it.
pub(super) fn validated_refund_currency(
    payload: &RefundPayload,
) -> Result<foundation::Currency, CoreError> {
    let header = parse_pull_currency("currency", &payload.currency)?;
    for line in &payload.lines {
        parse_pull_currency("refund_line.currency", &line.currency)?;
    }
    Ok(header)
}

/// The line-vs-header half of [`validated_refund_currency`], split
/// out so the sale-present path can report a foreign HEADER against
/// the sale first (the established `CurrencyMismatch(sale, got)`
/// direction) and only then a line denominated unlike its header.
pub(super) fn refuse_refund_line_currency_mismatch(
    payload: &RefundPayload,
    header: foundation::Currency,
) -> Result<(), CoreError> {
    for line in &payload.lines {
        if parse_pull_currency("refund_line.currency", &line.currency)? != header {
            return Err(CoreError::CurrencyMismatch(
                header.to_string(),
                line.currency.clone(),
            ));
        }
    }
    Ok(())
}

/// Currency spelling variants (` usd ` vs stored canonical `USD`) are
/// the same money; compare normalised, as the payment/refund arms
/// already accept both spellings at ingest.
pub(super) fn normalised_currency(currency: &str) -> String {
    currency.trim().to_ascii_uppercase()
}
