//! Receipt formats (regional receipt-format axis — the LAST missing axis of
//! saas-2 L167).
//!
//! Owns `receipt_formats` (`20260925_receipt_formats.sql`): ONE closed
//! record per scope, split by owner exactly as the design maps them —
//!
//! * **content** on the legal entity: what MUST appear on a receipt in this
//!   market (a closed element-code enum, footer text, display flags, decimal
//!   separator). Statutory — NOT overridable downstream; a site cannot
//!   silently drop a market-mandated element.
//! * **layout** on workspace/terminal: presentational (paper width, margins,
//!   print copies, logo, footer note). Terminal overrides workspace per
//!   field (deep-merge, terminal wins) — the slice-6 override rule,
//!   presentational edition.
//!
//! Verdict B (supervisor-ratified): a dedicated table, NOT a generic
//! `regional_settings` KV — a closed 10-field record split by owner is
//! resource language a KV expresses only as untyped key-prefix soup, and
//! building a second generic KV beside `settings` for a single consumer is
//! the smell the slice-6 ruling rejected. One row per scope (UNIQUE
//! (scope_type, scope_id)) vs payments' rail list is the deliberate
//! distinction: this axis is a record, not a list.
//!
//! Legacy compat (ratified, pinned): the read falls back to the TEN
//! org-global `settings` keys listed in [`LEGACY_RECEIPT_KEYS`] when no
//! scoped row exists — the exact literal list is pinned by test so the
//! fallback cannot drift when the settings-rebuild stream retires keys. A
//! scoped row OVERRIDES the legacy key for the same concern (also pinned).
//! No data migration, no dual write.
//!
//! `paper_width_mm` is a dedicated INTEGER column with a DB-layer CHECK
//! (BETWEEN 20 AND 120 — supervisor addition 3) so nonsense widths fail at
//! the DB too; the write boundary validates the same range.
//!
//! RLS posture: tenant_id stamped from birth, RLS_EXEMPT like slices 5-6
//! (desktop-local writes; parents already exempt).

use crate::error::CoreError;
pub use foundation::receipt_format::*;
use rusqlite::OptionalExtension;
use rusqlite::params;

impl crate::db::Store<'_> {
    /// Replace the legal entity's statutory content record (upsert).
    ///
    /// Validates against the closed element enum before the transaction
    /// opens. There is exactly one content row per entity.
    pub fn set_receipt_content_for_entity(
        &self,
        entity_id: &str,
        content: &ReceiptContent,
        now: &str,
    ) -> Result<(), CoreError> {
        validate_content(content)?;
        let mut config_map = serde_json::json!({
            "required_fields": content.required_fields,
            "footer_text": content.footer_text,
            "show_tax": content.show_tax,
            "show_currency": content.show_currency,
            "decimal_separator": content.decimal_separator,
        });
        if let Some(ref l) = content.tax_id_label {
            config_map["tax_id_label"] = serde_json::Value::String(l.clone());
        }
        if let Some(ref r) = content.tax_regime {
            config_map["tax_regime"] = serde_json::Value::String(r.clone());
        }
        let config = config_map;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM receipt_formats WHERE scope_type = 'legal_entity' AND scope_id = ?1",
            params![entity_id],
        )?;
        tx.execute(
            "INSERT INTO receipt_formats
                 (id, tenant_id, scope_type, scope_id, config, paper_width_mm, created_at, updated_at)
             VALUES (?1, 'default', 'legal_entity', ?2, ?3, NULL, ?4, ?4)",
            params![uuid::Uuid::now_v7().to_string(), entity_id, config.to_string(), now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Replace a workspace's or terminal's layout record (upsert).
    pub fn set_receipt_layout_for_scope(
        &self,
        scope_type: &str,
        scope_id: &str,
        layout: &ReceiptLayout,
        now: &str,
    ) -> Result<(), CoreError> {
        validate_layout(scope_type, layout)?;
        let config = serde_json::json!({
            "margin_top_mm": layout.margin_top_mm,
            "margin_bottom_mm": layout.margin_bottom_mm,
            "margin_left_mm": layout.margin_left_mm,
            "margin_right_mm": layout.margin_right_mm,
            "show_logo": layout.show_logo,
            "print_copies": layout.print_copies,
            "show_table_number": layout.show_table_number,
            "footer_note": layout.footer_note,
        });
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM receipt_formats WHERE scope_type = ?1 AND scope_id = ?2",
            params![scope_type, scope_id],
        )?;
        tx.execute(
            "INSERT INTO receipt_formats
                 (id, tenant_id, scope_type, scope_id, config, paper_width_mm, created_at, updated_at)
             VALUES (?1, 'default', ?2, ?3, ?4, ?5, ?6, ?6)",
            params![
                uuid::Uuid::now_v7().to_string(),
                scope_type,
                scope_id,
                config.to_string(),
                layout.paper_width_mm,
                now,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The effective receipt format: content from the store's primary legal
    /// entity as-is (statutory, never overridden downstream); layout merged
    /// terminal → workspace → legacy (each layer only fills fields the
    /// higher layer left unset). Legacy = the ten pinned org-global
    /// `settings` keys, consulted only for fields no scoped row supplied.
    ///
    /// `workspace_id` (when the caller already knows the workspace scope,
    /// e.g. the card that just wrote it) wins over the terminal binding and
    /// the primary-location fallbacks.
    pub fn effective_receipt_format(
        &self,
        terminal_id: Option<&str>,
        workspace_id: Option<&str>,
    ) -> Result<EffectiveReceiptFormat, CoreError> {
        // ── content: the primary entity's row, or legacy, or unset ──
        let mut entity_id: Option<String> = None;
        if let Some(t_id) = terminal_id {
            entity_id = self
                .conn
                .query_row(
                    "SELECT l.legal_entity_id
                     FROM terminals t
                     JOIN locations l ON l.id = t.bound_location_id
                     WHERE t.id = ?1 AND l.legal_entity_id IS NOT NULL",
                    params![t_id],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten();
        }
        if entity_id.is_none() {
            entity_id = self.conn
                .query_row(
                    "SELECT legal_entity_id FROM locations WHERE is_primary = 1 AND legal_entity_id IS NOT NULL LIMIT 1",
                    [],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten();
        }

        let country_code: Option<String> = if let Some(ref eid) = entity_id {
            self.conn
                .query_row(
                    "SELECT country_code FROM legal_entities WHERE id = ?1",
                    params![eid],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten()
        } else {
            None
        };

        let derived_label = match country_code.as_deref() {
            Some("ID") => Some("NPWP".to_string()),
            Some("SG") => Some("GST Reg No".to_string()),
            Some("MY") => Some("SST ID".to_string()),
            Some("AU") => Some("ABN".to_string()),
            Some("GB") => Some("VAT Reg No".to_string()),
            Some("US") => Some("EIN".to_string()),
            Some(_) => Some("Tax ID".to_string()),
            None => None,
        };

        let mut content = None;
        let mut content_source = ReceiptSource::Unset;
        if let Some(entity_id) = entity_id {
            let raw: Option<String> = self.conn
                .query_row(
                    "SELECT config FROM receipt_formats WHERE scope_type = 'legal_entity' AND scope_id = ?1",
                    params![entity_id],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(raw) = raw {
                let map = parse_json_object(&raw, "config")?;
                let get_bool = |key: &str| map.get(key).and_then(serde_json::Value::as_bool);
                let custom_label = map
                    .get("tax_id_label")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string);
                let tax_regime = map
                    .get("tax_regime")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        country_code.as_ref().map(|cc| {
                            if cc.eq_ignore_ascii_case("ID") {
                                "PB1".to_string()
                            } else {
                                format!("LOCAL/{cc}")
                            }
                        })
                    });
                content = Some(ReceiptContent {
                    required_fields: map
                        .get("required_fields")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|v| v.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default(),
                    footer_text: map
                        .get("footer_text")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    show_tax: get_bool("show_tax").unwrap_or(true),
                    show_currency: get_bool("show_currency").unwrap_or(false),
                    decimal_separator: map
                        .get("decimal_separator")
                        .and_then(|v| v.as_str())
                        .unwrap_or("dot")
                        .to_string(),
                    tax_id_label: custom_label.or(derived_label.clone()),
                    tax_regime,
                });
                content_source = ReceiptSource::Entity;
            }
        }
        if content.is_none() {
            // Legacy fallback: the ten pinned org-global keys.
            //
            // The probe PROPAGATES a read failure instead of folding it into
            // `false`. `is_ok_and(|v| v.is_some())` made an unreadable
            // `settings` table (SQLITE_BUSY, corrupt, locked) answer "no" for
            // every key, so `has_any` was false and this function reported
            // `ReceiptSource::Unset` -- the same answer as a register that has
            // genuinely never been configured. An operator's saved receipt
            // settings would silently stop applying, with no error reaching
            // the print path. A probe that cannot run is not a negative probe.
            let mut has_any = false;
            for key in LEGACY_RECEIPT_KEYS {
                if platform_core::settings::Settings::get(self.conn, key)?.is_some() {
                    has_any = true;
                    break;
                }
            }
            if has_any {
                // The typed getters already carry their own documented
                // defaults for an ABSENT key (empty footer, tax on, currency
                // off, dot separator), so the outer `unwrap_or*` only ever
                // fired on a real error -- absorbing it. `?` keeps the
                // defaults that belong to absence and drops the swallow.
                content = Some(ReceiptContent {
                    required_fields: Vec::new(),
                    footer_text: platform_core::settings::Settings::get_receipt_footer(self.conn)?,
                    show_tax: platform_core::settings::Settings::get_receipt_show_tax(self.conn)?,
                    show_currency: platform_core::settings::Settings::get_receipt_show_currency(
                        self.conn,
                    )?,
                    decimal_separator:
                        platform_core::settings::Settings::get_receipt_decimal_separator(self.conn)?,
                    tax_id_label: derived_label,
                    tax_regime: None,
                });
                content_source = ReceiptSource::Legacy;
            }
        }

        // ── layout: terminal → workspace → legacy (deep merge) ──
        let mut layout = ReceiptLayout {
            paper_width_mm: None,
            margin_top_mm: None,
            margin_bottom_mm: None,
            margin_left_mm: None,
            margin_right_mm: None,
            show_logo: None,
            print_copies: None,
            show_table_number: None,
            footer_note: None,
        };
        let mut layout_source = ReceiptSource::Unset;

        let load_layout = |scope_type: &str,
                           scope_id: &str|
         -> Result<Option<ReceiptLayout>, CoreError> {
            let row: Option<(Option<String>, Option<i64>)> = self.conn
                .query_row(
                    "SELECT config, paper_width_mm FROM receipt_formats WHERE scope_type = ?1 AND scope_id = ?2",
                    params![scope_type, scope_id],
                    |row| {
                        Ok((
                            row.get::<_, Option<String>>(0)?,
                            row.get::<_, Option<i64>>(1)?,
                        ))
                    },
                )
                .optional()?;
            let Some((raw, width)) = row else {
                return Ok(None);
            };
            let map = parse_json_object(raw.as_deref().unwrap_or("{}"), "config")?;
            let get_i64 = |key: &str| map.get(key).and_then(serde_json::Value::as_i64);
            let get_bool = |key: &str| map.get(key).and_then(serde_json::Value::as_bool);
            Ok(Some(ReceiptLayout {
                paper_width_mm: width,
                margin_top_mm: get_i64("margin_top_mm"),
                margin_bottom_mm: get_i64("margin_bottom_mm"),
                margin_left_mm: get_i64("margin_left_mm"),
                margin_right_mm: get_i64("margin_right_mm"),
                show_logo: get_bool("show_logo"),
                print_copies: get_i64("print_copies"),
                show_table_number: get_bool("show_table_number"),
                footer_note: map
                    .get("footer_note")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
            }))
        };

        // Terminal layer (highest).
        if let Some(terminal_id) = terminal_id
            && let Some(terminal) = load_layout("terminal", terminal_id)?
        {
            layout = terminal;
            layout_source = ReceiptSource::Terminal;
        }
        // Workspace layer: the caller's explicit scope wins (the card that
        // just wrote it), then the terminal's bound location, then the
        // primary location.
        let mut resolved_workspace = workspace_id.map(str::to_string);
        if resolved_workspace.is_none()
            && let Some(id) = terminal_id
        {
            resolved_workspace = self
                .conn
                .query_row(
                    "SELECT bound_location_id FROM terminals WHERE id = ?1",
                    params![id],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten();
        }
        if resolved_workspace.is_none() {
            resolved_workspace = self
                .conn
                .query_row(
                    "SELECT id FROM locations WHERE is_primary = 1 LIMIT 1",
                    [],
                    |row| row.get::<_, Option<String>>(0),
                )
                .optional()?
                .flatten();
        }
        let workspace_id = resolved_workspace;
        if let Some(workspace_id) = workspace_id
            && let Some(workspace) = load_layout("workspace", &workspace_id)?
        {
            // Deep merge: the terminal row only fills what it unset.
            if layout.paper_width_mm.is_none() {
                layout.paper_width_mm = workspace.paper_width_mm;
            }
            if layout.margin_top_mm.is_none() {
                layout.margin_top_mm = workspace.margin_top_mm;
            }
            if layout.margin_bottom_mm.is_none() {
                layout.margin_bottom_mm = workspace.margin_bottom_mm;
            }
            if layout.margin_left_mm.is_none() {
                layout.margin_left_mm = workspace.margin_left_mm;
            }
            if layout.margin_right_mm.is_none() {
                layout.margin_right_mm = workspace.margin_right_mm;
            }
            if layout.show_logo.is_none() {
                layout.show_logo = workspace.show_logo;
            }
            if layout.print_copies.is_none() {
                layout.print_copies = workspace.print_copies;
            }
            if layout.show_table_number.is_none() {
                layout.show_table_number = workspace.show_table_number;
            }
            if layout.footer_note.is_none() {
                layout.footer_note = workspace.footer_note;
            }
            if layout_source == ReceiptSource::Unset {
                layout_source = ReceiptSource::Workspace;
            }
        }
        // Legacy layout keys fill whatever no scoped row supplied — but only
        // when a legacy key is ACTUALLY set; otherwise the values below are
        // the renderer's BUILT-IN defaults, and the honest source is Unset,
        // not Legacy (a default is not a configuration).
        // Same rule as the content probe above: a probe that cannot RUN is not
        // a negative probe, and a fill that cannot READ is not an absence. The
        // `is_ok_and` form made an unreadable `settings` table answer "not
        // set" for every key (so the honest-source check below reported Unset
        // for a configured register), and each `unwrap_or*` then absorbed the
        // same failure into a renderer default. The typed getters already
        // supply those defaults for an ABSENT key, so `?` keeps them where
        // they belong and surfaces the error where one occurred.
        let mut legacy_layout_keys_set = false;
        for key in [
            platform_core::settings::keys::RECEIPT_PAPER_WIDTH,
            platform_core::settings::keys::RECEIPT_MARGIN_TOP,
            platform_core::settings::keys::RECEIPT_MARGIN_BOTTOM,
            platform_core::settings::keys::RECEIPT_MARGIN_LEFT,
            platform_core::settings::keys::RECEIPT_MARGIN_RIGHT,
            platform_core::settings::keys::RECEIPT_SHOW_TABLE_NUMBER,
        ] {
            if platform_core::settings::Settings::get(self.conn, key)?.is_some() {
                legacy_layout_keys_set = true;
                break;
            }
        }
        if layout.paper_width_mm.is_none() {
            let width = platform_core::settings::Settings::get_receipt_paper_width(self.conn)?;
            layout.paper_width_mm = match width.as_str() {
                "narrow" => Some(58),
                "standard" => Some(80),
                _ => None,
            };
        }
        if layout.margin_top_mm.is_none() {
            layout.margin_top_mm = Some(platform_core::settings::Settings::get_receipt_margin_top(
                self.conn,
            )?);
        }
        if layout.margin_bottom_mm.is_none() {
            layout.margin_bottom_mm =
                Some(platform_core::settings::Settings::get_receipt_margin_bottom(self.conn)?);
        }
        if layout.margin_left_mm.is_none() {
            layout.margin_left_mm = Some(
                platform_core::settings::Settings::get_receipt_margin_left(self.conn)?,
            );
        }
        if layout.margin_right_mm.is_none() {
            layout.margin_right_mm = Some(
                platform_core::settings::Settings::get_receipt_margin_right(self.conn)?,
            );
        }
        if layout.show_table_number.is_none() {
            layout.show_table_number =
                Some(platform_core::settings::Settings::get_receipt_show_table_number(self.conn)?);
        }
        if layout_source == ReceiptSource::Unset && legacy_layout_keys_set {
            layout_source = ReceiptSource::Legacy;
        }

        Ok(EffectiveReceiptFormat {
            content,
            content_source,
            layout,
            layout_source,
        })
    }
}

#[cfg(test)]
#[path = "receipt_formats_tests.rs"]
mod tests;
