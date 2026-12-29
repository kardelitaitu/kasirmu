//! Stock crediting on refund: where a returned unit goes back to (ADR-19 §5.3).
//!
//! Split out of `db/refunds.rs` on 2026-09-28. A refund must put stock back where
//! it was DEDUCTED FROM, not wherever the line happens to be now, so these two
//! helpers read the sale line own `deduction_locations` record and credit it
//! FIFO; the fallback credits the canonical default location when a line carries
//! no deduction record at all.
//!
//! Invariant: the FIFO direction depends on whether the refund is FULL or
//! PARTIAL - a full refund walks deductions oldest-first, a partial refund walks
//! them in REVERSE (most recent first), crediting `min(entry.qty, remaining)`
//! until satisfied. Crediting the wrong end silently corrupts stock attribution.
//!
//! Composition (VALUATION-COMPOSITION-01): a sequence of partial refunds
//! must TELESCOPE to the full credit per location. Each partial therefore
//! continues the reverse walk at the offset of units already credited
//! (prior refunds plus earlier lines of this refund for the same sale
//! line), instead of restarting at the most-recent deduction - restarting
//! credited the last location beyond what it deducted and starved the
//! first, while the total unit count stayed deceptively exact. The
//! forward full-refund walk applies only when nothing was credited yet.

use crate::audit::AuditEntry;
use crate::db::Store;
use crate::error::CoreError;

use super::Refund;

impl Store<'_> {
    /// Credit stock back to original deduction sources per ADR-19 §5.3 FIFO.
    ///
    /// For each refund line:
    /// - Matches `sale_line_id` in the `deduction_locations` JSON.
    /// - If the refund qty equals or exceeds the original line qty (full
    ///   refund), iterates deductions forward — oldest deduction first.
    /// - If the refund qty is less than the original line qty (partial
    ///   refund), iterates deductions in REVERSE — most recent deduction
    ///   first — crediting `min(entry.qty, remaining)` until satisfied.
    pub(super) fn credit_refund_from_deduction_locations(
        &self,
        tx: &rusqlite::Transaction<'_>,
        refund: &Refund,
        deduction_locations_json: &str,
    ) -> Result<(), CoreError> {
        let v: serde_json::Value =
            serde_json::from_str(deduction_locations_json).map_err(|e| CoreError::Validation {
                field: "deduction_locations",
                message: e.to_string(),
            })?;

        let lines_array = v["lines"].as_array().ok_or_else(|| CoreError::Validation {
            field: "deduction_locations.lines",
            message: "expected an array".into(),
        })?;

        // Units credited by earlier lines of THIS refund, per sale line:
        // the bound aggregates duplicate lines, so the credit walk must
        // too, or two lines for one sale line each restart the walk.
        let mut credited_this_call: std::collections::HashMap<&str, i64> =
            std::collections::HashMap::new();
        for refund_line in &refund.lines {
            // Find the matching line in deduction_locations by sale_line_id.
            let dl_line = lines_array
                .iter()
                .find(|l| l["sale_line_id"].as_str() == Some(&refund_line.sale_line_id))
                .ok_or_else(|| CoreError::Validation {
                    field: "deduction_locations",
                    message: format!(
                        "sale_line_id {} not found in deduction_locations",
                        refund_line.sale_line_id
                    ),
                })?;

            let deductions =
                dl_line["deductions"]
                    .as_array()
                    .ok_or_else(|| CoreError::Validation {
                        field: "deduction_locations.deductions",
                        message: "expected an array".into(),
                    })?;

            // Determine if this is a full or partial refund of the line.
            // Every entry must carry an integer qty. `filter_map(..).sum()`
            // silently DROPPED an entry it could not read, so a malformed entry
            // made the bound below too LOW -- the dangerous direction, since
            // `credit_after > total_deducted` is what stops the credit at the
            // amount actually deducted (see the COR-25 comment below).
            //
            // MEASURED (verified RED with the sum restored): with a non-integer
            // qty the old code did not credit bad stock silently -- the bound came
            // out wrong, and the refund then failed LATER at the crediting loop
            // (:147), which reads the same entries and refuses a bad qty. So the
            // old behaviour was a late, MISATTRIBUTED error on data the bound had
            // already mispriced, not a silent over-credit. Refusing here is both
            // correct and earlier, and it makes this reader agree with the two
            // others on the same shape (:147, :175).
            let mut total_deducted: i64 = 0;
            for d in deductions {
                let qty = d["qty"].as_i64().ok_or_else(|| CoreError::Validation {
                    field: "deduction_locations.qty",
                    message: "deduction entry records no integer qty, so the ".to_string()
                        + "deductible bound cannot be computed",
                })?;
                if qty < 0 {
                    return Err(CoreError::Validation {
                        field: "deduction_locations.qty",
                        message: "deduction entry records a negative qty".to_string(),
                    });
                }
                total_deducted =
                    total_deducted
                        .checked_add(qty)
                        .ok_or_else(|| CoreError::Validation {
                            field: "deduction_locations.qty",
                            message: "deducted quantity overflow".to_string(),
                        })?;
            }
            let refund_qty = refund_line.qty;

            if refund_qty <= 0 {
                continue;
            }

            // COR-25 shape for units: this bound is CUMULATIVE, so a
            // repeat refund of the same line only gets the units that are
            // still outstanding against what was deducted here. Without
            // the sum, two refunds that each fit inside total_deducted
            // credit more stock than the line ever sold.
            let (already_credited, _) = Self::refunded_qty_for_sale_line_in_tx(
                tx,
                &refund.sale_id,
                &refund_line.sale_line_id,
                &refund.id,
                "", // claimed value unused on the credit path
            )?;
            let already_credited = already_credited
                .checked_add(
                    credited_this_call
                        .get(refund_line.sale_line_id.as_str())
                        .copied()
                        .unwrap_or(0),
                )
                .ok_or_else(|| CoreError::Validation {
                    field: "refund_line.qty",
                    message: "refund quantity overflow".into(),
                })?;
            // checked_add, not +: a quantity near i64::MAX must be rejected,
            // not wrapped. A wrapping add underflows to a negative number in
            // release, the comparison passes, and stock is credited for a
            // quantity that never existed.
            let credit_after =
                already_credited
                    .checked_add(refund_qty)
                    .ok_or_else(|| CoreError::Validation {
                        field: "refund_line.qty",
                        message: "refund quantity overflow".into(),
                    })?;
            if credit_after > total_deducted {
                return Err(CoreError::Validation {
                    field: "refund_line.qty",
                    message: format!(
                        "refund qty {} exceeds remaining deductible qty {} for line {} ({} of {} already credited)",
                        refund_qty,
                        total_deducted - already_credited,
                        refund_line.sale_line_id,
                        already_credited,
                        total_deducted
                    ),
                });
            }

            // ── Credit stock per ADR-19 §5.3 FIFO ─────────────
            //
            // The recorded JSON names the product; a line that names none is a
            // REJECTION, not a licence to fall back to the caller's sku. Same
            // rule as the void path over this very json
            // (sales_lifecycle.rs:556-564, "missing sku in deduction_locations")
            // and the empty-recorded-sku identity rule in create_refund. The old
            // `unwrap_or(&refund_line.sku)` re-derived identity from caller
            // input: inert TODAY only because that guard pins refund_line.sku to
            // sale_lines.sku before this runs, and a mint the moment the guard is
            // reordered or a second caller appears. Credit must not depend on
            // check ordering.
            let sku = dl_line["sku"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| CoreError::Validation {
                    field: "deduction_locations.sku",
                    message: format!(
                        "deduction_locations for sale line {} records no sku, so its units cannot be credited to any product",
                        refund_line.sale_line_id
                    ),
                })?;
            // 1. Credit recipe ingredients if present
            if let Some(ingredients) = dl_line["ingredients"].as_array() {
                for ing in ingredients {
                    let ing_sku = ing["sku"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(|| CoreError::Validation {
                            field: "deduction_locations.ingredients.sku",
                            message: format!(
                                "deduction_locations for line {} ingredient records no sku",
                                refund_line.sale_line_id
                            ),
                        })?;
                    let qty_per_unit = ing["qty_per_unit"].as_i64().unwrap_or(1);
                    if qty_per_unit <= 0 {
                        return Err(CoreError::Validation {
                            field: "deduction_locations.ingredients.qty_per_unit",
                            message: "ingredient qty_per_unit must be positive".into(),
                        });
                    }
                    if let Some(ing_deductions) = ing["deductions"].as_array() {
                        let ing_credit_qty =
                            refund_qty.checked_mul(qty_per_unit).ok_or_else(|| {
                                CoreError::Validation {
                                    field: "qty",
                                    message: "ingredient refund quantity overflow".into(),
                                }
                            })?;

                        if already_credited == 0 && refund_qty >= total_deducted {
                            // Full refund: restore all ingredient deductions forward
                            for d in ing_deductions {
                                let loc_id = d["location_id"].as_str().ok_or_else(|| {
                                    CoreError::Validation {
                                        field: "location_id",
                                        message: "missing location_id in deductions".into(),
                                    }
                                })?;
                                let qty =
                                    d["qty"].as_i64().ok_or_else(|| CoreError::Validation {
                                        field: "qty",
                                        message: "missing qty in deductions".into(),
                                    })?;
                                if qty < 0 {
                                    return Err(CoreError::Validation {
                                        field: "qty",
                                        message: "negative qty in deductions".into(),
                                    });
                                }
                                self.adjust_stock_at_location_with_reason(
                                    tx,
                                    ing_sku,
                                    qty,
                                    &crate::inventory::LocationId::from(loc_id),
                                    Some("refund"),
                                    None,
                                    None,
                                    None,
                                )?;
                            }
                        } else {
                            // Partial refund: iterate reverse, continuing
                            // past the ingredient units prior partials
                            // already credited (offset in ingredient
                            // units), so partials telescope to the full
                            // per-location credit. When actual deductions
                            // fell short of required (kitchen shortfall),
                            // the walk simply exhausts the entries.
                            let mut ing_remaining = ing_credit_qty;
                            let mut ing_skip = already_credited
                                .checked_mul(qty_per_unit)
                                .ok_or_else(|| CoreError::Validation {
                                    field: "qty",
                                    message: "ingredient refund quantity overflow".into(),
                                })?;
                            for d in ing_deductions.iter().rev() {
                                if ing_remaining <= 0 {
                                    break;
                                }
                                let loc_id = d["location_id"].as_str().ok_or_else(|| {
                                    CoreError::Validation {
                                        field: "location_id",
                                        message: "missing location_id in deductions".into(),
                                    }
                                })?;
                                let entry_qty =
                                    d["qty"].as_i64().ok_or_else(|| CoreError::Validation {
                                        field: "qty",
                                        message: "missing qty in deductions".into(),
                                    })?;
                                if entry_qty < 0 {
                                    return Err(CoreError::Validation {
                                        field: "qty",
                                        message: "negative qty in deductions".into(),
                                    });
                                }
                                if ing_skip >= entry_qty {
                                    ing_skip -= entry_qty;
                                    continue;
                                }
                                let credit = (entry_qty - ing_skip).min(ing_remaining);
                                ing_skip = 0;
                                self.adjust_stock_at_location_with_reason(
                                    tx,
                                    ing_sku,
                                    credit,
                                    &crate::inventory::LocationId::from(loc_id),
                                    Some("refund"),
                                    None,
                                    None,
                                    None,
                                )?;
                                ing_remaining -= credit;
                            }
                        }
                    }
                }
            }

            // 2. Credit the dish itself ONLY IF tracks_inventory is true
            let tracks_inv = dl_line["tracks_inventory"].as_bool().unwrap_or(true);
            if tracks_inv {
                let mut remaining = refund_qty;

                if already_credited == 0 && refund_qty >= total_deducted {
                    // Full refund: iterate forward (oldest deduction first).
                    for d in deductions {
                        let loc_id =
                            d["location_id"]
                                .as_str()
                                .ok_or_else(|| CoreError::Validation {
                                    field: "location_id",
                                    message: "missing location_id in deductions".into(),
                                })?;
                        let qty = d["qty"].as_i64().ok_or_else(|| CoreError::Validation {
                            field: "qty",
                            message: "missing qty in deductions".into(),
                        })?;
                        self.adjust_stock_at_location_with_reason(
                            tx,
                            sku,
                            qty,
                            &crate::inventory::LocationId::from(loc_id),
                            Some("refund"),
                            None,
                            None,
                            None,
                        )?;
                    }
                } else {
                    // Partial refund: iterate REVERSE (most recent deduction
                    // first), skipping the units prior partials already
                    // credited so the sequence telescopes per location.
                    let mut skip = already_credited;
                    for d in deductions.iter().rev() {
                        if remaining <= 0 {
                            break;
                        }
                        let loc_id =
                            d["location_id"]
                                .as_str()
                                .ok_or_else(|| CoreError::Validation {
                                    field: "location_id",
                                    message: "missing location_id in deductions".into(),
                                })?;
                        let entry_qty = d["qty"].as_i64().ok_or_else(|| CoreError::Validation {
                            field: "qty",
                            message: "missing qty in deductions".into(),
                        })?;
                        if skip >= entry_qty {
                            skip -= entry_qty;
                            continue;
                        }
                        let credit = (entry_qty - skip).min(remaining);
                        skip = 0;
                        self.adjust_stock_at_location_with_reason(
                            tx,
                            sku,
                            credit,
                            &crate::inventory::LocationId::from(loc_id),
                            Some("refund"),
                            None,
                            None,
                            None,
                        )?;
                        remaining -= credit;
                    }
                }
            }
            *credited_this_call
                .entry(refund_line.sale_line_id.as_str())
                .or_insert(0) += refund_qty;
        }

        Ok(())
    }

    /// Fallback for pre-093 legacy sales (NULL / empty / literal `null`
    /// `deduction_locations`): credit refund qty to the canonical default
    /// location and emit a warning audit log entry.
    ///
    /// Every unit credited here is bounded by the sold quantity of the line it
    /// names, CUMULATIVELY across prior refunds — this path has no
    /// deduction_locations to lean on, so without this bound an unknown or
    /// repeated line would mint stock. Lines naming a `sale_line_id` that is
    /// not one of the sale's are rejected by `create_refund`'s quantity guard
    /// and again here.
    pub(super) fn credit_refund_to_default_location(
        &self,
        tx: &rusqlite::Transaction<'_>,
        refund: &Refund,
    ) -> Result<(), CoreError> {
        let default_loc =
            crate::inventory::LocationId::from("01926b3a-0000-7000-8000-000000000001");

        for refund_line in &refund.lines {
            if refund_line.qty <= 0 {
                continue;
            }
            // BOUND THIS PATH TOO. A legacy / imported sale reaches here with
            // no deduction_locations, so the deducted-quantity bound on the
            // other path never runs; the units this loop credits are bounded
            // only by what sale_lines says the line sold, CUMULATIVELY across
            // every earlier refund of it, so repeated partial refunds cannot
            // each look plausible and together return more stock than was
            // sold. checked_add, not +: a near-i64::MAX quantity must be
            // rejected rather than wrapped negative past the comparison.
            let (sold_qty, _, recorded_sku) = Self::sold_line_for_sale_line_in_tx(
                tx,
                &refund.sale_id,
                &refund_line.sale_line_id,
            )?;
            let (already_credited, _) = Self::refunded_qty_for_sale_line_in_tx(
                tx,
                &refund.sale_id,
                &refund_line.sale_line_id,
                &refund.id,
                "", // claimed value unused on the credit path
            )?;
            let credit_after = already_credited
                .checked_add(refund_line.qty)
                .ok_or_else(|| CoreError::Validation {
                    field: "refund_line.qty",
                    message: "refund quantity overflow".into(),
                })?;
            if credit_after > sold_qty {
                return Err(CoreError::Validation {
                    field: "refund_line.qty",
                    message: format!(
                        "refund qty {} exceeds refundable quantity {} for line {} of sale {} ({} of {} units already credited)",
                        refund_line.qty,
                        sold_qty - already_credited,
                        refund_line.sale_line_id,
                        refund.sale_id,
                        already_credited,
                        sold_qty
                    ),
                });
            }
            // Credit the RECORDED sku, not the caller's copy of it - the same
            // property the deduction arm already has, where the sku comes from
            // the recorded JSON. create_refund's identity guard has proved the
            // two agree once trimmed, so this only stops a padded caller string
            // (" TEA3 ") from reaching the product lookup as its own id and
            // failing there with NotFound after the guard said it was fine.
            self.adjust_stock_at_location_with_reason(
                tx,
                &recorded_sku,
                refund_line.qty,
                &default_loc,
                Some("refund"),
                None,
                None,
                None,
            )?;
        }

        // Emit a warning audit entry for the legacy fallback. This targets
        // the refund (not the sale) so it does not shadow the primary
        // `sale.refund` audit entry written by `create_refund`.
        // REFUND-AUDIT-UNCHAINED-01: the legacy-fallback warning joins the hash
        // chain like the primary row. An unchained row is not a weaker record —
        // it is an INVISIBLE one: `VERIFY_AUDIT_CHAIN_SQL` skips `hash = ''`, so
        // deleting it leaves the chain reporting a clean log. `AuditEntry::new`
        // stamps the write moment, keeping this row last in `(created_at, id)`
        // order as the chain requires.
        Store::log_audit_in_tx(
            tx,
            &AuditEntry::new(
                refund.processed_by.clone(),
                "sale.refund.legacy",
                Some("refund"),
                Some(refund.id.clone()),
                Some(
                    serde_json::json!({
                        "refund_id": refund.id,
                        "note": "deduction_locations was NULL; credited to default location",
                    })
                    .to_string(),
                ),
                "warn",
            ),
        )?;

        Ok(())
    }
}

#[cfg(test)]
#[path = "credit_tests.rs"]
mod tests;
