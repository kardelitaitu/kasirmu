//! KDS order-routing service: resolve which devices receive an
//! order, and manage the per-restaurant routing rule sets, over a
//! caller-opened store connection.
//!
//! Moved from `kasirmu_bridge::kds_routing` (2026-12-30). Resolution
//! is read-only and emits nothing: the caller pushes to the returned
//! device ids itself. CONTRACT — callers must gate: nothing here
//! resolves a session or checks a permission; the bridge doors run
//! `kds:view` / `kds:update` first and resolve the restaurant scope
//! from the session. The pure 3-phase router stays in
//! `kasirmu_core::kds`.

use std::collections::HashMap;

use kasirmu_core::db::Store;
use kasirmu_core::kds::{
    KdsDevice, KdsLineItem, KdsRoutingRule, KdsRoutingRuleInput, KdsRuleMatcher,
};
use rusqlite::Connection;

use crate::error::KitchenError;

/// Invisible format characters (the set
/// `foundation::identity::is_blank_identity` names): neither
/// whitespace nor control, so the exact-identity gate cannot see
/// them, yet an identity edged with one matches nothing verbatim
/// downstream — the padded-spelling failure with no visible
/// padding. Interior occurrences are part of a spelling and stay
/// legitimate; only the edges are paste-noise twins.
fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{00ad}' | '\u{200b}'..='\u{200d}' | '\u{2060}' | '\u{feff}'
    )
}

pub(crate) fn has_invisible_edge(value: &str) -> bool {
    value.chars().next().is_some_and(is_invisible_format)
        || value.chars().last().is_some_and(is_invisible_format)
}

/// Inexact for routing: blank/padded/control-bearing under the
/// foundation gate, or invisible-edged (which also covers
/// invisible-only, whose every character is an edge).
fn identity_is_inexact(field: &'static str, value: &str) -> bool {
    has_invisible_edge(value)
        || foundation::identity::validate_identity_exact(field, value).is_err()
}

/// Bearing core for stored-spelling comparisons: the foundation
/// core plus invisible format characters at the edges, so an
/// invisible-edged spelling is judged against the identity it
/// almost names instead of silently missing it.
fn bearing_core(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || c.is_control() || is_invisible_format(c))
}

/// Resolve which KDS device IDs should receive an order based on its
/// line items, the restaurant's active routing rules, and the
/// registered device station bindings.
///
/// Rules supply the station for the lines they match — highest-ranked
/// active rule wins per line — and everything else falls back to the
/// product `kitchen_zone`. An empty rule set leaves routing identical
/// to the frozen 3-phase algorithm of
/// `kasirmu_core::kds::resolve_kds_targets`:
/// 1. Station-based targeting — match line item -> (rule station | zone) -> device
/// 2. Broadcast fallback — devices with empty station_ids get everything
/// 3. Catch-all — if any station has no claiming device, broadcast to all
///
/// The returned device ids are sorted, so resolving the same order
/// twice yields the identical list. A terminal (served/cancelled)
/// ticket resolves to no devices: it must not be re-fired. The
/// same holds per line — served/cancelled lines of an active
/// ticket do not route to their station, and a ticket whose
/// lines are all terminal resolves to no devices either.
///
/// # Errors
///
/// Returns [`KitchenError::Validation`] when `restaurant_pos_id`
/// is blank, padded, control-bearing, invisible-only or
/// invisible-edged — it names
/// no restaurant, so the device/rule lookups would miss and the
/// caller would push the paid ticket to nobody without an error —
/// [`KitchenError::OrderNotFound`] when the order does not
/// exist, [`KitchenError::Validation`] when stored active rules
/// contradict at equal rank for a line of this order, or carry a
/// padded/control matcher or station spelling that bears on a line
/// of this order, when a line's stored product `category_id` is
/// padded/control-bearing and an active category rule naming its
/// bearing core would win or tie-break the line if it were
/// exact, when a line's stored SKU is padded/control-bearing
/// and an active SKU rule names its bearing core, when the
/// product `kitchen_zone` a line falls
/// back to is blank-but-present or padded/control-bearing, or when
/// an active device's stored `station_ids`
/// carry a padded/control spelling of a station a line resolves
/// to without also claiming it exactly (registration refuses that
/// shape, but a row stored before that gate or written by another
/// path must not silently miss its ticket or broadcast it to
/// every display through the unclaimed-station catch-all), and
/// propagates [`KitchenError::Core`] from the store reads.
pub fn resolve_targets(
    conn: &Connection,
    restaurant_pos_id: &str,
    order_id: &str,
) -> Result<Vec<String>, KitchenError> {
    // Scope gate, twin of the save door below: devices and rules
    // are matched verbatim against this scope, so an inexact
    // spelling resolves to no devices instead of refusing.
    // `validate_identity_exact` refuses blank/padded/control
    // spellings; the invisible supplement covers format
    // characters it cannot see, alone or edging a visible scope.
    if identity_is_inexact("restaurant_pos_id", restaurant_pos_id) {
        return Err(KitchenError::Validation {
            field: "restaurant_pos_id",
            message:
                "restaurant_pos_id must not be blank, padded, control-bearing, invisible-only or invisible-edged"
                    .to_owned(),
        });
    }
    let store = Store::new(conn);

    // Validate the order exists and get its line items.
    let order = store
        .get_kds_order(order_id)?
        .ok_or_else(|| KitchenError::OrderNotFound(order_id.to_owned()))?;
    // A terminal ticket receives nothing: resolution names the
    // devices the caller pushes the order to, so resolving a served
    // or cancelled ticket to its station would re-fire food already
    // served (or never to be cooked) on every replay — the same
    // reason chit auto-print skips terminal tickets. An unknown
    // stored status is not active either, so it routes nowhere
    // rather than broadcasting a ticket nobody can classify.
    if !matches!(order.status.as_str(), "pending" | "preparing" | "ready") {
        return Ok(Vec::new());
    }
    let line_items = store.get_kds_order_lines(order_id)?;
    // The line-level twin of the terminal-ticket skip above: line
    // bumps do not derive the order status, so an active ticket can
    // carry lines already served or cancelled. Routing by a done
    // line would re-fire food already served (or never to be
    // cooked) at its station on every replay, so only active lines
    // bear on resolution — including the stored-identity gates
    // below, which a done line must not trip for the lines still
    // cooking. A ticket whose lines are all done reaches nobody,
    // not even a broadcast display (the pure router adds those
    // unconditionally); a ticket with no lines at all keeps its
    // previous broadcast-only resolution.
    let had_lines = !line_items.is_empty();
    let line_items: Vec<_> = line_items
        .into_iter()
        .filter(|item| matches!(item.item_status.as_str(), "pending" | "preparing" | "ready"))
        .collect();
    if had_lines && line_items.is_empty() {
        return Ok(Vec::new());
    }

    let devices = store.list_kds_devices_for_restaurant(restaurant_pos_id)?;

    // Filter to active only.
    let active_devices: Vec<KdsDevice> = devices.into_iter().filter(|d| d.is_active).collect();

    // Explicit per-line station assignment composed over the zone
    // default. Empty rule set (the common case) keeps the outcome
    // identical to the frozen zone-only routing.
    let rules = store.list_kds_routing_rules(restaurant_pos_id)?;

    let sku_to_station = build_sku_to_station(&store, &line_items)?;
    let sku_to_category = build_sku_to_category(&store, &line_items, &rules)?;
    let needed_stations =
        collect_needed_stations(&line_items, &rules, &sku_to_station, &sku_to_category)?;
    validate_device_station_claims(&active_devices, &needed_stations)?;

    // Use the pure routing function with the real lookups. The pure
    // router collects into a HashSet, so sort here: the same order
    // must resolve to the same device order on every call, or sync
    // payloads churn and consumers diffing two resolutions see
    // phantom changes.
    let mut targets = kasirmu_core::kds::resolve_kds_targets_with_rules(
        &line_items,
        &active_devices,
        &rules,
        |sku| sku_to_station.get(sku).cloned().flatten(),
        |sku| sku_to_category.get(sku).cloned().flatten(),
    );
    targets.sort_unstable();

    Ok(targets)
}

/// Per-SKU catalog fact (`kitchen_zone` or `category_id`) for the
/// SKUs on one order; `None` is a SKU with no such fact stored.
type SkuFactMap = HashMap<String, Option<String>>;

/// Build a SKU -> kitchen_zone map from the product catalog. The
/// product `kitchen_zone` field serves as the "station" for
/// routing; devices declare which zones they handle via
/// `station_ids`.
fn build_sku_to_station(
    store: &Store<'_>,
    line_items: &[KdsLineItem],
) -> Result<SkuFactMap, KitchenError> {
    let mut sku_to_station: SkuFactMap = HashMap::new();
    for item in line_items {
        if !sku_to_station.contains_key(&item.sku) {
            // An empty zone is the legitimate unzoned spelling the
            // fanout and queue doors already honour, not a station
            // named "": passing it through would leave it unclaimed
            // and broadcast the ticket to every display.
            let zone = store
                .product_kitchen_zone_by_sku(&item.sku)?
                .filter(|zone| !zone.is_empty());
            sku_to_station.insert(item.sku.clone(), zone);
        }
    }
    Ok(sku_to_station)
}

/// The category-matcher's fact source, built only when a live
/// category rule exists — `Tag` rules never match while tags are
/// unmodeled, and `Sku` rules need no catalog lookup at all.
fn build_sku_to_category(
    store: &Store<'_>,
    line_items: &[KdsLineItem],
    rules: &[KdsRoutingRule],
) -> Result<SkuFactMap, KitchenError> {
    let needs_categories = rules
        .iter()
        .any(|r| r.is_active && matches!(r.matcher, KdsRuleMatcher::Category));
    let mut sku_to_category: SkuFactMap = HashMap::new();
    if needs_categories {
        for item in line_items {
            if !sku_to_category.contains_key(&item.sku) {
                let category = store.product_category_id_by_sku(&item.sku)?;
                sku_to_category.insert(item.sku.clone(), category);
            }
        }
    }
    Ok(sku_to_category)
}

/// Stored-set gates, mirroring the save door for sets already
/// in the table. Two shapes must not reach the pure router when
/// they bear on a line of this order:
///
/// 1. An inexact (padded/control) matcher spelling whose bearing
///    core names this line's SKU or category. It never matches
///    verbatim, so the line would silently fall back to the zone
///    default and the station the operator named never sees the
///    ticket. A matcher that matches nothing on this order, an
///    inactive one, and a Tag rule (never matches while tags are
///    unmodeled) stay legitimate.
/// 2. Contradictory or inexact-station winners: per line, the
///    top-ranked active matching rules (priority, then matcher
///    specificity — the pure router's ranking) must agree on the
///    station, and that station must be spelled exactly. On a
///    contradiction the router's remaining tie-break is list
///    order over created_at and the id tail, so the same stored
///    set could send the line to either station and the loser
///    never sees it; an inexact station matches no device, so
///    the unclaimed-station catch-all would broadcast the ticket
///    to every display instead of the named station. A
///    lower-ranked disagreement or inexact station stays
///    legitimate because it cannot win the line.
/// 3. The fact-side twin of (1) for SKUs: a stored inexact
///    line SKU whose bearing core an active SKU rule names.
///    It never matches that rule verbatim (and the catalog
///    lookups keyed by the inexact spelling miss too), so the
///    line silently falls back to the zone or to nobody and
///    the named station never sees the ticket. An inactive,
///    unrelated or Tag rule does not bear. Unlike the category
///    gate below there is no rank exemption: a current winner
///    matched or looked up through the inexact spelling, so
///    its win cannot be trusted to survive correcting it.
/// 4. The fact-side twin of (1) for categories: a stored inexact
///    product `category_id` whose bearing core an active
///    category rule names. It never matches that rule verbatim,
///    so the line silently falls back to the zone (or a
///    lower-ranked rule) and the named station never sees the
///    ticket. It bears only when that rule would win or
///    tie-break the line if the category were exact; an
///    inactive/unrelated rule and a rule outranked by the
///    current winner stay legitimate.
///
/// The stations lines actually resolve to are collected along
/// the way for the device-side twin gate
/// ([`validate_device_station_claims`]).
fn collect_needed_stations(
    line_items: &[KdsLineItem],
    rules: &[KdsRoutingRule],
    sku_to_station: &SkuFactMap,
    sku_to_category: &SkuFactMap,
) -> Result<Vec<String>, KitchenError> {
    let mut needed_stations: Vec<String> = Vec::new();
    for item in line_items {
        if let Some(station) = validate_line_routing(item, rules, sku_to_station, sku_to_category)?
            && !needed_stations.contains(&station)
        {
            needed_stations.push(station);
        }
    }
    Ok(needed_stations)
}

/// Run the stored-set gates for one line (see
/// [`collect_needed_stations`]) in their original order and return
/// the station the line resolves to, if any: the winning rule's
/// station, or the product `kitchen_zone` when no rule wins.
fn validate_line_routing(
    item: &KdsLineItem,
    rules: &[KdsRoutingRule],
    sku_to_station: &SkuFactMap,
    sku_to_category: &SkuFactMap,
) -> Result<Option<String>, KitchenError> {
    validate_matcher_spellings(item, rules, sku_to_category)?;
    // Gate (3): a stored inexact line SKU whose bearing core an
    // active SKU rule names (see [`collect_needed_stations`]).
    let sku_core = bearing_core(&item.sku);
    if !sku_core.is_empty()
        && identity_is_inexact("sku", &item.sku)
        && rules.iter().any(|rule| {
            rule.is_active
                && matches!(rule.matcher, KdsRuleMatcher::Sku)
                && rule.matcher_value == sku_core
        })
    {
        return Err(KitchenError::Validation {
            field: "sku",
            message: format!(
                "stored KDS line sku {:?} is padded, control-bearing or invisible-edged and matches no SKU rule; correct the line sku to the exact spelling",
                item.sku
            ),
        });
    }
    let matching = matching_rules(item, rules, sku_to_category);
    validate_padded_category(item, rules, &matching, sku_to_category)?;
    let Some(top) = matching.iter().map(|rule| rule_rank(rule)).min() else {
        return zone_station(item, sku_to_station);
    };
    validate_top_station_spelling(item, &matching, top)?;
    // `matching` is non-empty (the top rank came from it), so a
    // missing agreed station can only be a contradiction.
    agreed_top_station(&matching, Some(top))
        .map(|station| Some(station.to_owned()))
        .ok_or_else(|| KitchenError::Validation {
            field: "priority",
            message: format!(
                "stored routing rules contradict at the same priority for {}; re-save the rule set with distinct priorities",
                item.sku
            ),
        })
}

/// Gate (1) of [`collect_needed_stations`]: an active rule whose
/// inexact matcher spelling's bearing core names this line's SKU
/// or category.
fn validate_matcher_spellings(
    item: &KdsLineItem,
    rules: &[KdsRoutingRule],
    sku_to_category: &SkuFactMap,
) -> Result<(), KitchenError> {
    for rule in rules.iter().filter(|rule| rule.is_active) {
        let fact = match rule.matcher {
            KdsRuleMatcher::Sku => Some(item.sku.as_str()),
            KdsRuleMatcher::Category => sku_to_category
                .get(&item.sku)
                .and_then(|category| category.as_deref()),
            KdsRuleMatcher::Tag => None,
        };
        if let Some(fact) = fact
            && bearing_core(&rule.matcher_value) == fact
            && identity_is_inexact("matcher_value", &rule.matcher_value)
        {
            return Err(KitchenError::Validation {
                field: "matcher_value",
                message: format!(
                    "stored routing rule matcher for {} is padded, control-bearing or invisible-edged and can never match; re-save the rule set with the exact spelling",
                    item.sku
                ),
            });
        }
    }
    Ok(())
}

/// The active rules matching this line verbatim, in stored order.
/// Tags are not modeled in the catalog yet, exactly as in the pure
/// router: a Tag rule never matches.
fn matching_rules<'a>(
    item: &KdsLineItem,
    rules: &'a [KdsRoutingRule],
    sku_to_category: &SkuFactMap,
) -> Vec<&'a KdsRoutingRule> {
    rules
        .iter()
        .filter(|rule| rule.is_active)
        .filter(|rule| match rule.matcher {
            KdsRuleMatcher::Sku => rule.matcher_value == item.sku,
            KdsRuleMatcher::Category => sku_to_category
                .get(&item.sku)
                .cloned()
                .flatten()
                .is_some_and(|category| category == rule.matcher_value),
            KdsRuleMatcher::Tag => false,
        })
        .collect()
}

/// The pure router's ranking: priority, then matcher specificity.
fn rule_rank(rule: &KdsRoutingRule) -> (i64, u8) {
    (
        rule.priority,
        match rule.matcher {
            KdsRuleMatcher::Sku => 0,
            KdsRuleMatcher::Category => 1,
            KdsRuleMatcher::Tag => 2,
        },
    )
}

/// Gate (4) of [`collect_needed_stations`]: a stored inexact
/// product `category_id` that an active category rule would win
/// or tie-break the line with if the category were exact.
fn validate_padded_category(
    item: &KdsLineItem,
    rules: &[KdsRoutingRule],
    matching: &[&KdsRoutingRule],
    sku_to_category: &SkuFactMap,
) -> Result<(), KitchenError> {
    let Some(category) = padded_category(item, sku_to_category) else {
        return Ok(());
    };
    if category_rule_bears(rules, matching, bearing_core(&category)) {
        return Err(KitchenError::Validation {
            field: "category_id",
            message: format!(
                "stored product category_id {category:?} for {} is padded, control-bearing or invisible-edged and matches no category rule; correct the product category to the exact spelling",
                item.sku
            ),
        });
    }
    Ok(())
}

/// This line's stored category when it is present, non-blank and
/// padded/control-bearing; `None` for every spelling that either
/// matches verbatim or names no category at all.
fn padded_category(item: &KdsLineItem, sku_to_category: &SkuFactMap) -> Option<String> {
    let category = sku_to_category.get(&item.sku).cloned().flatten()?;
    (!bearing_core(&category).is_empty() && identity_is_inexact("category_id", &category))
        .then_some(category)
}

/// Whether an active category rule naming `core` would win or
/// tie-break the line if the stored category were exact, against
/// the line's current top-ranked matching rules.
fn category_rule_bears(rules: &[KdsRoutingRule], matching: &[&KdsRoutingRule], core: &str) -> bool {
    let top = matching.iter().map(|rule| rule_rank(rule)).min();
    let top_station = agreed_top_station(matching, top);
    rules
        .iter()
        .filter(|rule| {
            rule.is_active
                && matches!(rule.matcher, KdsRuleMatcher::Category)
                && rule.matcher_value == core
        })
        .any(|rule| match top {
            None => true,
            Some(top) => {
                rule_rank(rule) < top
                    || (rule_rank(rule) == top
                        && top_station.is_some_and(|station| station != rule.target_station))
            }
        })
}

/// The station the top-ranked matching rules agree on, or `None`
/// when there is no top rank or they contradict each other.
fn agreed_top_station<'a>(
    matching: &[&'a KdsRoutingRule],
    top: Option<(i64, u8)>,
) -> Option<&'a str> {
    let top = top?;
    let mut stations = matching
        .iter()
        .filter(|rule| rule_rank(rule) == top)
        .map(|rule| rule.target_station.as_str());
    let first = stations.next()?;
    stations.all(|station| station == first).then_some(first)
}

/// No rule wins, so the product `kitchen_zone` is the station —
/// the third station source, gated like the rule station and the
/// device claims. A stored blank-but-present or padded/control
/// zone matches no device verbatim, so the unclaimed-station
/// catch-all would broadcast the ticket to every display instead
/// of the named station. Refuse; a winning rule makes the zone
/// not bear at all (the caller only reaches here with no winner).
fn zone_station(
    item: &KdsLineItem,
    sku_to_station: &SkuFactMap,
) -> Result<Option<String>, KitchenError> {
    let Some(zone) = sku_to_station.get(&item.sku).cloned().flatten() else {
        return Ok(None);
    };
    if identity_is_inexact("kitchen_zone", &zone) {
        return Err(KitchenError::Validation {
            field: "kitchen_zone",
            message: format!(
                "stored product kitchen_zone {zone:?} for {} is blank, padded, control-bearing or invisible-edged and matches no device; correct the product zone to the exact spelling",
                item.sku
            ),
        });
    }
    Ok(Some(zone))
}

/// Gate (2)'s spelling half: a top-ranked winner whose station is
/// blank, padded or control-bearing matches no device.
fn validate_top_station_spelling(
    item: &KdsLineItem,
    matching: &[&KdsRoutingRule],
    top: (i64, u8),
) -> Result<(), KitchenError> {
    if matching
        .iter()
        .filter(|rule| rule_rank(rule) == top)
        .any(|rule| identity_is_inexact("target_station", &rule.target_station))
    {
        return Err(KitchenError::Validation {
            field: "target_station",
            message: format!(
                "stored routing rule station for {} is blank, padded, control-bearing or invisible-edged and matches no device; re-save the rule set with the exact spelling",
                item.sku
            ),
        });
    }
    Ok(())
}

/// Device-side twin of the stored-rule gates: an active device
/// whose stored `station_ids` spell a needed station inexactly
/// (padded/control) without also claiming it exactly claims
/// nothing verbatim, so the ticket either broadcasts to every
/// display through the unclaimed-station catch-all or never
/// reaches the display bound to that station. Refuse instead.
/// An unrelated inexact entry, an inactive device, and an
/// inexact entry shadowed by an exact claim on the same device
/// stay legitimate because none of them misroutes this order.
fn validate_device_station_claims(
    active_devices: &[KdsDevice],
    needed_stations: &[String],
) -> Result<(), KitchenError> {
    for device in active_devices {
        for station_id in &device.station_ids {
            let trimmed = bearing_core(station_id);
            if needed_stations.iter().any(|station| station == trimmed)
                && !device.station_ids.iter().any(|claim| claim == trimmed)
                && identity_is_inexact("station_ids", station_id)
            {
                return Err(KitchenError::Validation {
                    field: "station_ids",
                    message: format!(
                        "stored KDS device station {station_id:?} is padded, control-bearing or invisible-edged and claims no station; re-register the device with the exact spelling"
                    ),
                });
            }
        }
    }
    Ok(())
}

/// List the KDS routing rules of one restaurant, highest priority
/// first (lower number = higher priority).
///
/// # Errors
///
/// Propagates [`KitchenError::Core`] from the store query.
pub fn list_rules(
    conn: &Connection,
    restaurant_pos_id: &str,
) -> Result<Vec<KdsRoutingRule>, KitchenError> {
    Ok(Store::new(conn).list_kds_routing_rules(restaurant_pos_id)?)
}

/// Replace the complete KDS routing rule set of one restaurant. The
/// submitted list is the new truth (saving `[]` clears the scope);
/// ids and timestamps are server-assigned and the whole replace runs
/// in one store transaction. Returns the persisted rules as listed
/// afterwards.
///
/// # Errors
///
/// Returns [`KitchenError::Validation`] when two active rules
/// contradict at equal rank (same priority, matcher and matcher
/// value, different target stations — the router cannot rank them,
/// so the winner would be decided by list order over identical
/// batch timestamps and random id tails), or when the scope, a
/// matcher value or a target station is padded, control-bearing
/// or invisible-only
/// — every
/// one is matched verbatim downstream (scope against the session,
/// matcher against the line SKU / product category, station
/// against device `station_ids`), so such a spelling would save
/// successfully and then never match, silently leaving routing on
/// the zone default. Blank spellings keep the store's typed
/// [`KitchenError::Core`] refusal, as does any store fault.
pub fn save_rules(
    conn: &Connection,
    restaurant_pos_id: &str,
    rules: &[KdsRoutingRuleInput],
) -> Result<Vec<KdsRoutingRule>, KitchenError> {
    // Exact-spelling gate for the non-blank cases the store's
    // blank check lets through. Interior whitespace is part of a
    // spelling (a SKU may carry it) and stays legitimate.
    let exact = |field: &'static str, value: &str| -> Result<(), KitchenError> {
        if value.trim().is_empty() {
            return Ok(());
        }
        // Invisible supplement, as at the resolve scope gate:
        // a zero-width spelling is neither whitespace nor control,
        // so the exact gate alone would save an identity that
        // matches nothing downstream, alone or edging a visible one.
        if foundation::identity::is_blank_identity(value) || has_invisible_edge(value) {
            return Err(KitchenError::Validation {
                field,
                message: format!("{field} must not be invisible-only or invisible-edged"),
            });
        }
        foundation::identity::validate_identity_exact(field, value).map_err(|e| {
            KitchenError::Validation {
                field: e.field,
                message: e.message,
            }
        })
    };
    exact("restaurant_pos_id", restaurant_pos_id)?;
    for rule in rules {
        exact("matcher_value", &rule.matcher_value)?;
        exact("target_station", &rule.target_station)?;
    }
    // Equal-rank contradiction gate: priority and matcher
    // specificity are the only ranks the router has, so two active rules
    // tying on both while naming different stations leave the
    // winner to list order — identical batch created_at, then
    // the random tail of the server-assigned ids. Refuse the set
    // instead of routing by coin flip; an inactive twin never
    // routes and an exact duplicate agrees with itself.
    for (i, rule) in rules.iter().enumerate() {
        if !rule.is_active {
            continue;
        }
        let contradicts = rules[..i].iter().any(|earlier| {
            earlier.is_active
                && earlier.priority == rule.priority
                && earlier.matcher == rule.matcher
                && earlier.matcher_value == rule.matcher_value
                && earlier.target_station != rule.target_station
        });
        if contradicts {
            return Err(KitchenError::Validation {
                field: "priority",
                message: format!(
                    "rule at index {i} contradicts an earlier active rule at the same priority for the same matcher value; give one a different priority"
                ),
            });
        }
    }
    Ok(Store::new(conn).save_kds_routing_rules(restaurant_pos_id, rules)?)
}

#[cfg(test)]
#[path = "routing_tests.rs"]
mod tests;
