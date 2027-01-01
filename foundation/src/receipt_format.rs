//! Receipt-format record types and their write-boundary validation:
//! statutory content, presentational layout and the effective merged
//! format.
//!
//! Pure types and validation only — persistence stays in
//! `kasirmu_core::db::receipt_formats`, which re-exports this surface so
//! existing paths resolve unchanged.

use serde::Serialize;

use crate::ValidationError;

/// The closed receipt element-code enum (supervisor addition 2): the only
/// element codes `required_fields` may name. Mirrors the sections the
/// receipt renderer actually consumes (kasirmu-hal `SalesReceipt` /
/// `ReceiptConfig`): store identity, tax registration, date, number,
/// items, money lines, payments. Writes are validated against this list;
/// unknown codes are rejected at the write boundary.
pub const RECEIPT_ELEMENT_CODES: &[&str] = &[
    "store_name",
    "store_address",
    "tax_id",
    "date",
    "receipt_number",
    "items",
    "subtotal",
    "tax",
    "total",
    "payments",
];

/// The TEN legacy org-global `settings` keys the read falls back to when
/// no scoped row exists — pinned verbatim by test
/// (`legacy_fallback_reads_exactly_the_pinned_keys`). Do not rename:
/// platform/core `keys.rs` owns the canonical spellings.
pub const LEGACY_RECEIPT_KEYS: &[&str] = &[
    "receipt.footer",
    "receipt.paper_width",
    "receipt.show_tax",
    "receipt.show_currency",
    "receipt.decimal_separator",
    "receipt.show_table_number",
    "receipt.margin_top",
    "receipt.margin_bottom",
    "receipt.margin_left",
    "receipt.margin_right",
];

/// Who answered for a receipt-format group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ReceiptSource {
    /// The legal entity's content row (statutory).
    Entity,
    /// The terminal's layout row (presentational, highest layout layer).
    Terminal,
    /// The workspace's layout row (presentational, terminal's fallback).
    Workspace,
    /// The legacy org-global `settings` keys.
    Legacy,
    /// Nothing configured — the renderer's built-in default applies.
    Unset,
}

impl ReceiptSource {
    /// Stable wire name, mirroring the serde representation.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Entity => "entity",
            Self::Terminal => "terminal",
            Self::Workspace => "workspace",
            Self::Legacy => "legacy",
            Self::Unset => "unset",
        }
    }
}

/// The statutory content half of the receipt format (legal-entity scope).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptContent {
    /// Which receipt elements are market-mandatory — every code is a member
    /// of [`RECEIPT_ELEMENT_CODES`] (validated at the write boundary).
    pub required_fields: Vec<String>,
    /// Footer text (empty = none; ≤ 500 chars, matching the legacy UI cap).
    pub footer_text: String,
    /// Whether the tax line prints.
    pub show_tax: bool,
    /// Whether amounts carry the currency symbol prefix.
    pub show_currency: bool,
    /// `dot` | `comma` | `none`.
    pub decimal_separator: String,
    /// Market-specific tax identifier label (e.g. `NPWP`, `GST Reg No`, `Tax ID`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_id_label: Option<String>,
    /// Statutory tax regime descriptor (e.g. `PB1`, `PPN`, `LOCAL/SG`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tax_regime: Option<String>,
    // No `statutory_rounding` declaration (Phase 0 7B): no receipt total
    // is rounded by a statutory mode. A legacy stored config carrying the
    // key is read past (unknown keys are ignored) and dropped on the next
    // whole-record write.
}

/// The presentational layout half (workspace/terminal scope). `None` fields
/// fall through to the next layer (terminal → workspace → legacy →
/// renderer default).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptLayout {
    /// Paper width in mm (20–120; DB-layer CHECK mirrors this).
    pub paper_width_mm: Option<i64>,
    /// Margins in mm (≥ 0).
    pub margin_top_mm: Option<i64>,
    /// Bottom margin in mm (≥ 0).
    pub margin_bottom_mm: Option<i64>,
    /// Left margin in mm (≥ 0).
    pub margin_left_mm: Option<i64>,
    /// Right margin in mm (≥ 0).
    pub margin_right_mm: Option<i64>,
    /// Whether the store logo prints.
    pub show_logo: Option<bool>,
    /// How many copies to print (≥ 0).
    pub print_copies: Option<i64>,
    /// Whether the table number line prints.
    pub show_table_number: Option<bool>,
    /// Optional presentational footer note (≤ 500 chars).
    pub footer_note: Option<String>,
}

/// The effective receipt format for one terminal: statutory content from
/// the store's primary legal entity as-is, layout deep-merged
/// terminal → workspace → legacy, with group-level provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveReceiptFormat {
    /// The market-mandated content, or `None` when neither a scoped row nor
    /// legacy keys exist.
    pub content: Option<ReceiptContent>,
    /// Who answered for the content group.
    pub content_source: ReceiptSource,
    /// The merged presentational layout.
    pub layout: ReceiptLayout,
    /// Who answered for the layout group (highest layer that set anything).
    pub layout_source: ReceiptSource,
}

/// Parse a stored JSON object column, refusing non-object shapes.
pub fn parse_json_object(
    raw: &str,
    field: &'static str,
) -> Result<serde_json::Map<String, serde_json::Value>, ValidationError> {
    let value: serde_json::Value = serde_json::from_str(raw).map_err(|err| ValidationError {
        field,
        message: format!("{field} must be a JSON object: {err}"),
    })?;
    let serde_json::Value::Object(map) = value else {
        return Err(ValidationError {
            field,
            message: format!("{field} must be a JSON object"),
        });
    };
    Ok(map)
}

/// Validate statutory receipt content against the closed element enum.
pub fn validate_content(content: &ReceiptContent) -> Result<(), ValidationError> {
    let mut seen = std::collections::HashSet::new();
    for code in &content.required_fields {
        if !RECEIPT_ELEMENT_CODES.contains(&code.as_str()) {
            return Err(ValidationError {
                field: "required_fields",
                message: format!(
                    "unknown receipt element code {code:?} — the closed enum is {RECEIPT_ELEMENT_CODES:?}"
                ),
            });
        }
        if !seen.insert(code.as_str()) {
            return Err(ValidationError {
                field: "required_fields",
                message: format!("duplicate receipt element code {code:?}"),
            });
        }
    }
    if content.footer_text.chars().count() > 500 {
        return Err(ValidationError {
            field: "footer_text",
            message: "footer_text must be at most 500 characters".into(),
        });
    }
    if !matches!(content.decimal_separator.as_str(), "dot" | "comma" | "none") {
        return Err(ValidationError {
            field: "decimal_separator",
            message: "decimal_separator must be dot, comma, or none".into(),
        });
    }
    Ok(())
}

/// Validate a presentational receipt layout for its scope.
pub fn validate_layout(scope_type: &str, layout: &ReceiptLayout) -> Result<(), ValidationError> {
    if scope_type != "workspace" && scope_type != "terminal" {
        return Err(ValidationError {
            field: "scope_type",
            message: format!("layout scope must be workspace or terminal; got {scope_type:?}"),
        });
    }
    if let Some(width) = layout.paper_width_mm
        && !(20..=120).contains(&width)
    {
        return Err(ValidationError {
            field: "paper_width_mm",
            message: format!("paper_width_mm must be between 20 and 120; got {width}"),
        });
    }
    for (name, mm) in [
        ("margin_top_mm", layout.margin_top_mm),
        ("margin_bottom_mm", layout.margin_bottom_mm),
        ("margin_left_mm", layout.margin_left_mm),
        ("margin_right_mm", layout.margin_right_mm),
    ] {
        if let Some(v) = mm
            && v < 0
        {
            return Err(ValidationError {
                field: name,
                message: format!("{name} must not be negative"),
            });
        }
    }
    if let Some(copies) = layout.print_copies
        && copies < 0
    {
        return Err(ValidationError {
            field: "print_copies",
            message: "print_copies must not be negative".into(),
        });
    }
    if let Some(note) = &layout.footer_note
        && note.chars().count() > 500
    {
        return Err(ValidationError {
            field: "footer_note",
            message: "footer_note must be at most 500 characters".into(),
        });
    }
    Ok(())
}

/// One layout submission from the card (all fields optional — the card
/// edits the whole record).
#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptLayoutArgs {
    /// Paper width in mm (20–120).
    pub paper_width_mm: Option<i64>,
    /// Margins in mm (≥ 0).
    pub margin_top_mm: Option<i64>,
    /// Bottom margin in mm (≥ 0).
    pub margin_bottom_mm: Option<i64>,
    /// Left margin in mm (≥ 0).
    pub margin_left_mm: Option<i64>,
    /// Right margin in mm (≥ 0).
    pub margin_right_mm: Option<i64>,
    /// Whether the store logo prints.
    pub show_logo: Option<bool>,
    /// How many copies to print (≥ 0).
    pub print_copies: Option<i64>,
    /// Whether the table number line prints.
    pub show_table_number: Option<bool>,
    /// Optional presentational footer note (≤ 500 chars).
    pub footer_note: Option<String>,
}

/// One statutory-content submission from the card (whole-record write;
/// `required_fields` is validated against the closed element enum in core).
#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ReceiptContentArgs {
    /// Market-mandated element codes (closed enum).
    pub required_fields: Vec<String>,
    /// Footer text (empty = none).
    pub footer_text: String,
    /// Whether the tax line prints.
    pub show_tax: bool,
    /// Whether amounts carry the currency symbol prefix.
    pub show_currency: bool,
    /// `dot` | `comma` | `none`.
    pub decimal_separator: String,
    #[serde(default)]
    /// Market-specific tax identifier label (e.g. `NPWP`, `GST Reg No`, `Tax ID`).
    pub tax_id_label: Option<String>,
    #[serde(default)]
    /// Statutory tax regime descriptor (e.g. `PB1`, `PPN`, `LOCAL/SG`).
    pub tax_regime: Option<String>,
    // No `statutoryRounding` submission field (Phase 0 7B); a legacy
    // client still sending it is accepted and the key is dropped.
}

#[cfg(test)]
#[path = "receipt_format_tests.rs"]
mod tests;
