//! Base schema components of the shared OpenAPI document.
//!
//! Owned by the `spec` module — `mod.rs` assembles them into
//! `base_spec()` and owns the scope semantics. Pure builders:
//! no state, no IO.

use serde_json::{Value, json};

// ── Base schemas (shared surface) ────────────────────────────────────

pub(super) fn build_base_schemas() -> Value {
    merge_json_objects(vec![
        base_schemas_part_1(),
        base_schemas_part_2(),
        base_schemas_part_3(),
        base_schemas_part_4(),
        base_schemas_part_5(),
        base_schemas_part_6(),
        base_schemas_part_7(),
        base_schemas_part_8(),
    ])
}

fn merge_json_objects(parts: Vec<Value>) -> Value {
    let mut merged = serde_json::Map::new();
    for part in parts {
        if let Value::Object(map) = part {
            merged.extend(map);
        }
    }
    Value::Object(merged)
}

fn base_schemas_part_1() -> Value {
    json!({
        "ErrorResponse": {
            "type": "object",
            "required": ["error"],
            "properties": {
                "error": { "type": "string", "description": "Human-readable error description" }
            },
            "deprecated": true,
            "description": "Legacy flat error format. New code should use `ErrorEnvelope`."
        },
        "ErrorEnvelope": {
            "type": "object",
            "required": ["error"],
            "properties": {
                "error": {
                    "type": "object",
                    "required": ["code", "message"],
                    "properties": {
                        "code": { "type": "string", "description": "Machine-readable error code (stable across versions)", "example": "invalid_status_transition" },
                        "message": { "type": "string", "description": "Human-readable description", "example": "Cannot transition from pending to completed" },
                        "details": { "type": "array", "items": { "type": "object" }, "description": "Optional per-field validation details" }
                    }
                }
            },
            "description": "Standard error envelope for all 4xx/5xx responses. The `code` field is the stable contract — use it for programmatic handling."
        },
        "PaginatedResponse": {
            "type": "object",
            "required": ["data", "total", "limit", "offset"],
            "properties": {
                "data": { "type": "array", "items": {}, "description": "Page of results (item schema varies by endpoint)" },
                "total": { "type": "integer", "format": "int64", "description": "Total number of items matching the query (across all pages)" },
                "limit": { "type": "integer", "format": "int64", "description": "Requested page size (max 200)" },
                "offset": { "type": "integer", "format": "int64", "description": "Zero-based offset of the current page" }
            },
            "description": "Standard pagination envelope. All list endpoints will adopt this when pagination support lands."
        },
        "Money": {
            "type": "object",
            "required": ["minor_units", "currency"],
            "properties": {
                "minor_units": { "type": "integer", "format": "int64", "description": "Amount in minor units (e.g., 199 = $1.99)", "example": 199 },
                "currency": { "type": "string", "description": "ISO 4217 currency code", "example": "USD" }
            }
        },
        "MemoSyncEnvelope": {
            "type": "object",
            "required": ["memos"],
            "properties": {
                "memos": { "type": "array", "items": { "$ref": "#/components/schemas/MemoSyncRow" }, "description": "The pushing database's complete non-deleted memo state; absence from the array deletes the memo" }
            }
        },
        "MemoSyncRow": {
            "type": "object",
            "required": ["id", "author_user_id", "author_role", "title", "body", "status", "duration", "revision", "created_at", "updated_at"],
            "properties": {
                "id": { "type": "string", "description": "Memo id (UUID v7, desktop-minted) — the cloud's primary key" },
                "author_user_id": { "type": "string" },
                "author_role": { "type": "string", "description": "Author's role snapshot at publish time" },
                "title": { "type": "string" },
                "body": { "type": "string" },
                "status": { "type": "string", "enum": ["draft", "published", "expired", "stopped", "archived"] },
                "duration": { "type": "string", "enum": ["12h", "24h", "3d", "7d", "30d"] },
                "revision": { "type": "integer", "format": "int64" },
                "published_at": { "type": ["string", "null"], "format": "date-time" },
                "expires_at": { "type": ["string", "null"], "format": "date-time" },
                "stopped_at": { "type": ["string", "null"], "format": "date-time" },
                "stopped_by": { "type": ["string", "null"] },
                "archived_at": { "type": ["string", "null"], "format": "date-time", "description": "The retention-deletion clock" },
                "created_at": { "type": "string", "format": "date-time" },
                "updated_at": { "type": "string", "format": "date-time" },
                "location_ids": { "type": "array", "items": { "type": "string" }, "description": "Targeted locations; empty = Organization Memo" },
                "recipients": { "type": "array", "items": { "$ref": "#/components/schemas/MemoRecipientSyncRow" } }
            }
        },
    })
}

fn base_schemas_part_2() -> Value {
    json!({
        "MemoRecipientSyncRow": {
            "type": "object",
            "required": ["id", "terminal_id", "delivery_status"],
            "properties": {
                "id": { "type": "string", "description": "Recipient row id (desktop-minted)" },
                "terminal_id": { "type": "string", "description": "The addressed terminal" },
                "delivery_status": { "type": "string", "enum": ["pending", "delivered", "acknowledged"] },
                "delivered_at": { "type": ["string", "null"], "format": "date-time" },
                "acknowledged_at": { "type": ["string", "null"], "format": "date-time" },
                "acknowledged_by": { "type": ["string", "null"] }
            }
        },
        "MemoSyncResult": {
            "type": "object",
            "required": ["upserted", "deleted"],
            "properties": {
                "upserted": { "type": "integer", "format": "int64", "description": "Memos upserted (the snapshot size)" },
                "deleted": { "type": "integer", "format": "int64", "description": "Memos deleted because the desktop no longer has them" }
            }
        },
        "MemoDisplayEnvelope": {
            "type": "object",
            "required": ["memos", "cadence"],
            "properties": {
                "memos": { "type": "array", "items": { "$ref": "#/components/schemas/MemoActive" }, "description": "Location memos stacked above Organization memos, newest-published first" },
                "cadence": { "$ref": "#/components/schemas/MemoCadence" }
            }
        },
        "MemoActive": {
            "type": "object",
            "required": ["id", "location_ids", "author_user_id", "author_role", "title", "body", "duration", "revision", "created_at", "delivery_status"],
            "properties": {
                "id": { "type": "string" },
                "location_ids": { "type": "array", "items": { "type": "string" }, "description": "Targeted locations; empty = Organization Memo" },
                "author_user_id": { "type": "string" },
                "author_role": { "type": "string" },
                "title": { "type": "string" },
                "body": { "type": "string" },
                "duration": { "type": "string", "enum": ["12h", "24h", "3d", "7d", "30d"] },
                "revision": { "type": "integer", "format": "int64" },
                "published_at": { "type": ["string", "null"], "format": "date-time" },
                "expires_at": { "type": ["string", "null"], "format": "date-time" },
                "created_at": { "type": "string", "format": "date-time" },
                "delivery_status": { "type": "string", "enum": ["pending", "delivered", "acknowledged"], "description": "The asking terminal's delivery state for this memo" }
            }
        },
        "MemoCadence": {
            "type": "object",
            "required": ["base_interval_secs", "kds_interval_secs"],
            "properties": {
                "base_interval_secs": { "type": "integer", "format": "int64", "description": "Base notification interval in seconds" },
                "kds_interval_secs": { "type": "integer", "format": "int64", "description": "KDS interval — derived as 2 × base" }
            }
        },
        "MemoAckRequest": {
            "type": "object",
            "properties": {
                "acknowledged_by": { "type": ["string", "null"], "description": "The staff user at the terminal who acknowledged — informational only (terminal tokens carry no user identity)" }
            }
        },
        "MemoAckResult": {
            "type": "object",
            "required": ["memo_id", "terminal_id", "delivery_status", "acknowledged_at", "changed"],
            "properties": {
                "memo_id": { "type": "string" },
                "terminal_id": { "type": "string", "description": "The terminal whose recipient row moved (from the token claim)" },
                "delivery_status": { "type": "string", "enum": ["acknowledged"] },
                "acknowledged_at": { "type": "string", "format": "date-time" },
                "changed": { "type": "boolean", "description": "True when THIS call moved the row; false on an idempotent re-ack" }
            }
        },
    })
}

fn base_schemas_part_3() -> Value {
    json!({
        "CreateTokenRequest": {
            "type": "object",
            "required": ["label"],
            "properties": {
                "label": { "type": "string", "description": "Human-readable label for the token", "example": "kitchen-display-1" },
                "expiry_hours": { "type": "integer", "format": "int64", "description": "Expiry in hours. Default 24. Clamped to the ceiling of the token's class: 24 h for a web/script token, 168 h (7 days) for a client-credentials terminal token — the server applies the bound, so an over-long request is shortened rather than honoured (M3 replaced the previous one-year ceiling). Clamping is documented here because a silently-shortened token is otherwise indistinguishable from a bug, and every token can now be ended early through the revocation endpoints.", "default": 24, "example": 24 },
                "tenant_id": { "type": "string", "description": "Optional tenant/store ID for multi-tenant isolation (admin-key path only — the client-credentials path takes the tenant from the terminal's registration, never the body)" },
                "client_id": { "type": "string", "description": "Registered terminal ID — client-credentials mint path (ADR sync-auth-hardening P3); paired with client_secret, no admin key needed" },
                "client_secret": { "type": "string", "description": "Device secret from terminal registration (verified against the stored SHA-256 hash)" },
                "preset": { "type": "string", "enum": ["terminal", "dashboard", "audit", "accounting", "inventory-sync", "catalog-sync", "ecommerce-sync"], "description": "Scope preset (ADR-87 D8; `accounting` is PII-bearing) — admin-key mint path only; terminal client-credentials always bind `terminal` server-side. Mutually exclusive with `permissions` and `full_access: true`" },
                "permissions": { "type": "array", "items": { "type": "string" }, "minItems": 1, "description": "Explicit scope keys from the mint allowlist (read keys, grantable write keys, pending-read exceptions; anything else is a 422 naming the rejected keys) — admin-key path only. Mutually exclusive with `preset` and `full_access: true`" },
                "full_access": { "type": "boolean", "description": "Explicit legacy full-access opt-in (ADR-87 D9 Stage A): `true` alone mints a token with no permissions claim; combined with any scope field it is a 422. With no scope field and no opt-in, the mint defaults to the `dashboard` preset" },
                "read_preset": { "type": "string", "enum": ["terminal", "dashboard", "audit", "accounting", "inventory-sync", "catalog-sync", "ecommerce-sync"], "deprecated": true, "description": "Deprecated alias of `preset`; may repeat it only with the identical value" },
                "read_permissions": { "type": "array", "items": { "type": "string" }, "deprecated": true, "description": "Deprecated alias of `permissions`; may repeat it only with the identical list" }
            }
        },
        "CreateProductRequest": {
            "type": "object",
            "required": ["sku", "name", "price"],
            "properties": {
                "sku": { "type": "string", "description": "Unique product SKU", "example": "COFFEE-001" },
                "name": { "type": "string", "description": "Display name", "example": "Espresso" },
                "price": { "$ref": "#/components/schemas/Money" },
                "category_id": { "type": "string", "description": "Optional category ID" },
                "barcode": { "type": "string", "description": "Optional barcode (EAN-13, UPC-A, etc.)" },
                "initial_stock": { "type": "integer", "format": "int64", "description": "Initial stock quantity (0 or omitted = no inventory row)", "default": 0 }
            }
        },
        "ProductDetail": {
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "Internal product ID" },
                "sku": { "type": "string" },
                "name": { "type": "string" },
                "price": { "$ref": "#/components/schemas/Money" },
                "category_id": { "type": ["string", "null"] },
                "category_name": { "type": ["string", "null"] },
                "barcode": { "type": ["string", "null"] },
                "stock_qty": { "type": ["integer", "null"], "format": "int64" },
                "created_at": { "type": "string", "format": "date-time" },
                "updated_at": { "type": "string", "format": "date-time" },
                "image_hash": { "type": ["string", "null"], "description": "Slot-1 primary image content hash (spec 0046b)" },
                "images": { "type": "array", "items": { "$ref": "#/components/schemas/ProductImage" }, "description": "Content-addressed image assignments (slots 1..5)" }
            }
        },
        "ProductImage": {
            "type": "object",
            "properties": {
                "slot": { "type": "integer", "description": "1 = primary, 2..5 = alternatives" },
                "hash": { "type": "string", "description": "16-hex content hash" },
                "position": { "type": "integer", "description": "Display order of alternatives (0-based)" }
            }
        },
        "PutImageResponse": {
            "type": "object",
            "required": ["hash16"],
            "properties": {
                "hash16": { "type": "string", "description": "16-hex content hash of the stored image" }
            }
        },
        "BatchImageResult": {
            "type": "object",
            "properties": {
                "hash": { "type": ["string", "null"], "description": "Content hash when accepted; null when rejected" },
                "status": { "type": "string", "enum": ["stored", "duplicate", "rejected"], "description": "Per-hash outcome" }
            }
        },
        "BatchPutResponse": {
            "type": "object",
            "properties": {
                "results": { "type": "array", "items": { "$ref": "#/components/schemas/BatchImageResult" }, "description": "Per-hash outcomes, in the same order as the request frames" }
            }
        },
        "MissingHashesResponse": {
            "type": "object",
            "properties": {
                "missing_hashes": { "type": "array", "items": { "type": "string" }, "description": "Candidate hashes the tenant has no active image_refs row for" }
            }
        },
    })
}

fn base_schemas_part_4() -> Value {
    json!({
        "PatchStockRequest": {
            "type": "object",
            "required": ["delta"],
            "properties": {
                "delta": { "type": "integer", "format": "int64", "description": "Positive to restock, negative to sell", "example": -10 }
            }
        },
        "PatchStockResponse": {
            "type": "object",
            "properties": {
                "sku": { "type": "string" },
                "previous_qty": { "type": "integer", "format": "int64" },
                "new_qty": { "type": "integer", "format": "int64" }
            }
        },
        "ListProductsResponse": {
            "type": "object",
            "description": "Envelope for the product list. `missing_hashes` lists content hashes referenced by product image assignments whose files are not present in the server's image store — clients can fetch them via the image endpoints (spec 0046b).",
            "properties": {
                "products": { "type": "array", "items": { "$ref": "#/components/schemas/ProductDetail" } },
                "missing_hashes": { "type": "array", "items": { "type": "string" }, "description": "Content hashes referenced by products but absent from the image store" },
                "has_more": { "type": "boolean", "description": "Whether the catalogue continues past this page. ALWAYS present, so a bounded reply is never confused with a complete one." },
                "next_after": { "type": ["string", "null"], "description": "The `after` value that fetches the next page; null on the last page. Always present." }
            }
        },
        "CategoryDto": {
            "type": "object",
            "required": ["id", "name", "colour", "icon"],
            "description": "A product category, exactly as `modules_inventory::Category` serializes. Every field is required because the struct has no optional members.",
            "properties": {
                "id": { "type": "string" },
                "name": { "type": "string", "example": "Drinks" },
                "colour": { "type": "string", "description": "Hex colour code", "example": "#06b6d4" },
                "icon": { "type": "string", "description": "Display icon name", "example": "cup" }
            }
        },
        "CreateTaxRateRequest": {
            "type": "object",
            "required": ["name", "rate_bps", "is_default", "is_inclusive"],
            "properties": {
                "name": { "type": "string", "description": "Display name", "example": "VAT 10%" },
                "rate_bps": { "type": "integer", "format": "int64", "description": "Rate in basis points (1000 = 10%)", "example": 1000 },
                "is_default": { "type": "boolean", "description": "Whether this is the default rate" },
                "is_inclusive": { "type": "boolean", "description": "Whether the rate is tax-inclusive" }
            }
        },
        "CreateExchangeRateRequest": {
            "type": "object",
            "required": ["from_currency", "to_currency", "rate_millionths"],
            "properties": {
                "from_currency": { "type": "string", "description": "ISO-4217 alpha-3 source currency code", "example": "USD" },
                "to_currency": { "type": "string", "description": "ISO-4217 alpha-3 target currency code", "example": "IDR" },
                "rate_millionths": { "type": "integer", "format": "int64", "description": "Fixed-point rate at 6-decimal scale (16000000 = 16.0), strictly positive", "example": 16000000 },
                "source": { "type": "string", "description": "Provenance label; defaults to 'manual'", "example": "manual" },
                "effective_date": { "type": "string", "description": "YYYY-MM-DD; defaults to today (UTC)", "example": "2026-08-31" }
            }
        },
        "ExchangeRateResponse": {
            "type": "object",
            "required": ["id", "from_currency", "to_currency", "rate_millionths", "source", "effective_date", "created_at"],
            "properties": {
                "id": { "type": "string", "description": "Row id (UUID v7)" },
                "from_currency": { "type": "string", "example": "USD" },
                "to_currency": { "type": "string", "example": "IDR" },
                "rate_millionths": { "type": "integer", "format": "int64", "example": 16000000 },
                "source": { "type": "string", "example": "manual" },
                "effective_date": { "type": "string", "example": "2026-08-31" },
                "created_at": { "type": "string", "description": "RFC-3339 creation timestamp" }
            }
        },
        "CreateUserRequest": {
            "type": "object",
            "required": ["username", "pin_hash", "display_name", "role_id"],
            "properties": {
                "username": { "type": "string", "description": "Unique username for login" },
                "pin_hash": { "type": "string", "description": "PIN hash for authentication" },
                "display_name": { "type": "string", "description": "Display name shown in the UI" },
                "role_id": { "type": "string", "description": "Role ID (must reference an existing role)", "example": "role-staff" }
            }
        },
    })
}

fn base_schemas_part_5() -> Value {
    json!({
        "SaleLineItem": {
            "type": "object",
            "required": ["sku", "qty", "unit_price"],
            "properties": {
                "sku": { "type": "string" },
                "qty": { "type": "integer", "format": "int64" },
                "unit_price": { "$ref": "#/components/schemas/Money" }
            }
        },
        "CreateSaleRequest": {
            "type": "object",
            "required": ["lines"],
            "properties": {
                "lines": {
                    "type": "array",
                    "items": { "$ref": "#/components/schemas/SaleLineItem" },
                    "minItems": 1,
                    "description": "Line items (at least one required)"
                }
            }
        },
        "UpdateSaleStatusRequest": {
            "type": "object",
            "required": ["status"],
            "properties": {
                "status": { "type": "string", "description": "New status: 'pending', 'active', 'completed', or 'voided'", "enum": ["pending", "active", "completed", "voided"] }
            }
        },
        "TokenResponse": {
            "type": "object",
            "required": ["token", "expires_at", "token_id"],
            "properties": {
                "token": { "type": "string", "description": "Signed JWT string", "example": "eyJhbGciOiJIUzI1NiJ9.eyJ..." },
                "expires_at": { "type": "string", "format": "date-time", "description": "ISO-8601 expiry timestamp" },
                "token_id": { "type": "string", "format": "uuid", "description": "Unique token identifier" }
            }
        },
        "CreateTokenResponse": {
            "type": "object",
            "required": ["token"],
            "properties": {
                "token": { "$ref": "#/components/schemas/TokenResponse" }
            }
        },
        "TaxRateResponse": {
            "type": "object",
            "required": ["id", "name", "rate_bps", "is_default", "is_inclusive", "created_at", "updated_at"],
            "description": "A tax rate, exactly as `modules_tax::TaxRate` serializes. Every field is required because the struct has no optional members.",
            "properties": {
                "id": { "type": "string", "description": "Unique tax rate ID" },
                "name": { "type": "string", "description": "Display name", "example": "VAT 10%" },
                "rate_bps": { "type": "integer", "format": "int64", "description": "Rate in basis points", "example": 1000 },
                "is_default": { "type": "boolean", "description": "Whether this is the default rate" },
                "is_inclusive": { "type": "boolean", "description": "Whether tax is inclusive of price" },
                "created_at": { "type": "string", "format": "date-time", "description": "ISO-8601 creation timestamp" },
                "updated_at": { "type": "string", "format": "date-time", "description": "ISO-8601 last-update timestamp" }
            }
        },
        "UserResponse": {
            "type": "object",
            "required": ["id", "username", "display_name", "role_id", "is_active", "created_at", "updated_at"],
            "description": "The created user, as returned by `POST /api/v1/users`. Deliberately NOT the domain `kasirmu_core::User`: the credential verifier (`pin_hash`) is withheld — a response DTO is the boundary, exactly as `StaffMemberDto` does for the staff IPC surface.",
            "properties": {
                "id": { "type": "string", "description": "Unique user ID" },
                "username": { "type": "string", "description": "Login username (trimmed + lowercased by the store)" },
                "display_name": { "type": "string", "description": "Display name in UI" },
                "role_id": { "type": "string", "description": "Assigned role ID", "example": "role-staff" },
                "is_active": { "type": "boolean", "description": "Whether the account may log in (always true at creation)" },
                "created_at": { "type": "string", "format": "date-time", "description": "ISO-8601 creation timestamp" },
                "updated_at": { "type": "string", "format": "date-time", "description": "ISO-8601 last-update timestamp" }
            }
        },
    })
}

fn base_schemas_part_6() -> Value {
    json!({
        "SaleLineDetail": {
            "type": "object",
            "description": "A sale line as served on SaleDetail (the request-side SaleLineItem is the narrower create shape).",
            "required": ["id", "sale_id", "sku", "qty", "unit_price", "line_total", "line_position", "tax_amount", "tax_rate_id", "tax_breakdown_json", "serial_number", "course", "modifiers_json"],
            "properties": {
                "id": { "type": "string", "description": "Line row ID" },
                "sale_id": { "type": "string", "description": "Owning sale ID" },
                "sku": { "type": "string" },
                "qty": { "type": "integer", "format": "int64" },
                "unit_price": { "$ref": "#/components/schemas/Money" },
                "line_total": { "$ref": "#/components/schemas/Money" },
                "line_position": { "type": "integer", "format": "int64", "description": "1-indexed position within the sale" },
                "tax_amount": { "$ref": "#/components/schemas/Money" },
                "tax_rate_id": { "type": ["string", "null"] },
                "tax_breakdown_json": { "type": ["string", "null"], "description": "Per-rate tax breakdown as a JSON array string" },
                "serial_number": { "type": ["string", "null"] },
                "course": { "type": ["string", "null"] },
                "modifiers_json": { "type": ["string", "null"], "description": "Modifier choices as a JSON array string" }
            }
        },
        "SaleDetail": {
            "type": "object",
            "description": "Full sale detail. Every property is always present; nullable fields are null when unrecorded. `status` is the RAW stored string (ADR-87 D1): known values include pending/active/completed/voided/refunded, and a value this build does not model is surfaced verbatim, never remapped — clients must tolerate unknown statuses.",
            "required": ["id", "status", "total", "line_count", "currency", "payment_method", "tendered_minor", "user_id", "created_at", "updated_at", "lines", "discount_percent", "discount_label", "subtotal", "tax_total", "customer_id", "base_currency", "base_total_minor", "tender_rate_millionths", "tip_minor", "service_charge_minor", "version"],
            "properties": {
                "id": { "type": "string", "description": "Unique sale ID" },
                "status": { "type": "string", "description": "Raw stored status string, verbatim (see schema description)" },
                "total": { "$ref": "#/components/schemas/Money" },
                "line_count": { "type": "integer", "format": "int64" },
                "currency": { "type": "string", "description": "ISO 4217 currency code for all monetary values in this sale" },
                "payment_method": { "type": ["string", "null"], "description": "Payment method used (cash, card, other), or null" },
                "tendered_minor": { "type": ["integer", "null"], "format": "int64", "description": "Amount tendered in minor units, or null" },
                "user_id": { "type": ["string", "null"], "description": "Cashier user ID, or null" },
                "created_at": { "type": "string", "format": "date-time" },
                "updated_at": { "type": "string", "format": "date-time", "description": "Last update; the sales-list ordering and cursor key" },
                "lines": { "type": "array", "items": { "$ref": "#/components/schemas/SaleLineDetail" }, "description": "Line items in positional order" },
                "discount_percent": { "type": "integer", "format": "int64" },
                "discount_label": { "type": ["string", "null"] },
                "subtotal": { "$ref": "#/components/schemas/Money" },
                "tax_total": { "$ref": "#/components/schemas/Money" },
                "customer_id": { "type": ["string", "null"], "description": "Linked customer ID, or null" },
                "base_currency": { "type": ["string", "null"], "description": "Original tender currency (multi-currency sales only)" },
                "base_total_minor": { "type": ["integer", "null"], "format": "int64" },
                "tender_rate_millionths": { "type": ["integer", "null"], "format": "int64" },
                "tip_minor": { "type": "integer", "format": "int64" },
                "service_charge_minor": { "type": "integer", "format": "int64" },
                "version": { "type": "integer", "format": "int64", "description": "Optimistic concurrency version" }
            }
        },
        "ListSalesResponse": {
            "type": "object",
            "description": "One keyset page of GET /api/v1/sales, (updated_at, id) ascending. At-least-once contract: updated_at is app-maintained and a row can move between polls, so restart each poll slightly before your watermark and upsert by id. `next_after` is an opaque cursor — pass it back verbatim as `after`; never parse or construct one.",
            "required": ["sales", "has_more", "next_after"],
            "properties": {
                "sales": { "type": "array", "items": { "$ref": "#/components/schemas/SaleDetail" } },
                "has_more": { "type": "boolean", "description": "Whether another page follows. Always present." },
                "next_after": { "type": ["string", "null"], "description": "Opaque cursor for the next page; null on the last page. Always present." }
            }
        },
        "RefundLineDetail": {
            "type": "object",
            "required": ["id", "refund_id", "sale_line_id", "sku", "qty", "unit_price", "line_total", "created_at"],
            "properties": {
                "id": { "type": "string", "description": "Line row ID" },
                "refund_id": { "type": "string", "description": "Owning refund ID" },
                "sale_line_id": { "type": "string", "description": "Original sale line ID" },
                "sku": { "type": "string" },
                "qty": { "type": "integer", "format": "int64" },
                "unit_price": { "$ref": "#/components/schemas/Money" },
                "line_total": { "$ref": "#/components/schemas/Money" },
                "created_at": { "type": "string", "format": "date-time" }
            }
        },
    })
}

fn base_schemas_part_7() -> Value {
    json!({
        "RefundDetail": {
            "type": "object",
            "description": "One refund with its lines. Refunds have no status and no updated_at: they are append-only, so created_at is the feed order. reason/note are cashier free text (PII-flagged route).",
            "required": ["id", "sale_id", "total", "reason", "note", "processed_by", "created_at", "lines"],
            "properties": {
                "id": { "type": "string", "description": "Unique refund ID" },
                "sale_id": { "type": "string", "description": "Original sale ID" },
                "total": { "$ref": "#/components/schemas/Money" },
                "reason": { "type": "string" },
                "note": { "type": "string" },
                "processed_by": { "type": "string", "description": "Staff user ID who processed the refund" },
                "created_at": { "type": "string", "format": "date-time", "description": "Creation time; the refunds-list ordering and cursor key" },
                "lines": { "type": "array", "items": { "$ref": "#/components/schemas/RefundLineDetail" } }
            }
        },
        "ListRefundsResponse": {
            "type": "object",
            "description": "One keyset page of GET /api/v1/refunds, (created_at, id) ascending. At-least-once contract: overlap your watermark on each poll and upsert by id. `next_after` is an opaque cursor — pass it back verbatim as `after`; never parse or construct one.",
            "required": ["refunds", "has_more", "next_after"],
            "properties": {
                "refunds": { "type": "array", "items": { "$ref": "#/components/schemas/RefundDetail" } },
                "has_more": { "type": "boolean", "description": "Whether another page follows. Always present." },
                "next_after": { "type": ["string", "null"], "description": "Opaque cursor for the next page; null on the last page. Always present." }
            }
        },
        "StockLocationEntry": {
            "type": "object",
            "description": "One location's stock for one product (a stock_summary row joined to its inventory location). Inactive locations are included, flagged is_active false, and their qty counts in the entry's stock_qty — the aggregate SUM has no is_active filter.",
            "required": ["location_id", "location_name", "location_type", "is_active", "qty", "updated_at"],
            "properties": {
                "location_id": { "type": "string", "description": "Inventory location ID" },
                "location_name": { "type": "string", "description": "Location display name" },
                "location_type": { "type": "string", "description": "Stored location type, verbatim: store, warehouse, transit, damaged, or virtual" },
                "is_active": { "type": "boolean", "description": "Whether the location is active; inactive rows are still served and counted" },
                "qty": { "type": "integer", "format": "int64", "description": "Quantity at this location" },
                "updated_at": { "type": "string", "format": "date-time", "description": "Last update of this location's stock row" }
            }
        },
        "StockSnapshotEntry": {
            "type": "object",
            "description": "One product in the stock snapshot. stock_qty is the exact existing aggregate: SUM of per-location quantities across ALL locations (inactive included) when location rows exist, the legacy single-row inventory quantity when none do (locations is then empty), and null when the product is untracked (unknown, not zero). A location row at qty 0 yields stock_qty 0, never null.",
            "required": ["sku", "name", "stock_qty", "locations"],
            "properties": {
                "sku": { "type": "string", "description": "Product SKU; the paging key" },
                "name": { "type": "string", "description": "Product display name" },
                "stock_qty": { "type": ["integer", "null"], "format": "int64", "description": "Total stock aggregate (see schema description); unaffected by the location_id filter; null when untracked" },
                "locations": { "type": "array", "items": { "$ref": "#/components/schemas/StockLocationEntry" }, "description": "Per-location breakdown ordered by location_id; empty for the legacy fallback and untracked products; narrowed to one location by the location_id filter" }
            }
        },
        "StockSnapshotResponse": {
            "type": "object",
            "description": "One keyset page of GET /api/v1/inventory/stock, sku ascending. next_after is the plain sku of the last entry (not an opaque cursor) — pass it back as after. as_of is the server timestamp when this page was assembled, a snapshot label rather than a watermark.",
            "required": ["stock", "has_more", "next_after", "as_of"],
            "properties": {
                "stock": { "type": "array", "items": { "$ref": "#/components/schemas/StockSnapshotEntry" } },
                "has_more": { "type": "boolean", "description": "Whether another page follows. Always present." },
                "next_after": { "type": ["string", "null"], "description": "Plain sku keyset for the next page; null on the last page. Always present." },
                "as_of": { "type": "string", "format": "date-time", "description": "Server timestamp (RFC3339 UTC) when this page was assembled" }
            }
        },
        "SaleStatusResponse": {
            "type": "object",
            "required": ["id", "status", "updated_at"],
            "properties": {
                "id": { "type": "string", "description": "Sale ID" },
                "status": { "type": "string", "enum": ["pending", "active", "completed", "voided"], "description": "Updated sale status" },
                "updated_at": { "type": "string", "format": "date-time", "description": "ISO-8601 timestamp of the update" }
            }
        },
        "PlanResponse": {
            "type": "object",
            "required": ["tenant_id", "plan"],
            "properties": {
                "tenant_id": { "type": "string", "description": "Tenant/store identifier" },
                "plan": { "type": "string", "enum": ["free", "pro"], "description": "Current sync plan" }
            }
        },
    })
}

fn base_schemas_part_8() -> Value {
    json!({
        "TerminalRegistrationRequest": {
            "type": "object",
            "required": ["terminal_id"],
            "properties": {
                "terminal_id": { "type": "string", "description": "Unique terminal identifier", "example": "pos-terminal-1" },
                "label": { "type": "string", "description": "Human-readable label (optional; stored as empty string when omitted)", "example": "Front Counter" },
                "tenant_id": { "type": "string", "description": "Optional tenant/store ID" }
            }
        },
        "TerminalRegistrationResponse": {
            "type": "object",
            "required": ["terminal_id", "device_secret"],
            "properties": {
                "terminal_id": { "type": "string", "description": "Registered terminal ID (also the `client_id` for token minting)" },
                "device_secret": { "type": "string", "description": "Device secret — store securely; shown exactly once, never retrievable. Only its SHA-256 hash is persisted. Re-registering the same terminal_id ROTATES this secret (old credentials stop working immediately)." }
            }
        },
        "SmtpConfig": {
            "type": "object",
            "required": ["host", "port", "from", "use_tls"],
            "properties": {
                "host": { "type": "string", "description": "SMTP server hostname" },
                "port": { "type": "integer", "description": "SMTP port (25, 465, 587, …)", "example": 587 },
                "username": { "type": ["string", "null"], "description": "Optional authenticated-relay username" },
                "password": { "type": ["string", "null"], "description": "Relay password — encrypted at rest server-side; returned DECRYPTED by GET (admin round-trip, API-2 tradeoff)" },
                "from": { "type": "string", "description": "From-address for outgoing emails" },
                "use_tls": { "type": "boolean", "description": "STARTTLS (true) or plaintext (false); port 465 uses implicit TLS" }
            }
        },
        "ReportScheduleConfig": {
            "type": "object",
            "required": ["enabled", "cadence", "report_types", "recipients", "send_at_time", "timezone", "lookback_days"],
            "properties": {
                "enabled": { "type": "boolean", "description": "Whether scheduled delivery is on" },
                "cadence": { "type": "string", "description": "\"daily\", \"weekly\", \"monthly\", or a cron expression", "example": "daily" },
                "report_types": { "type": "array", "items": { "type": "string" }, "description": "Report types to include", "example": ["daily_revenue", "top_products"] },
                "recipients": { "type": "array", "items": { "type": "string" }, "description": "Recipient email addresses" },
                "send_at_time": { "type": "string", "description": "Time of day to send", "example": "08:00" },
                "timezone": { "type": "string", "description": "IANA timezone for scheduling", "example": "Asia/Jakarta" },
                "lookback_days": { "type": "integer", "description": "Date-range window in days", "example": 7 }
            }
        },
        "SettingsView": {
            "type": "object",
            "required": ["tenant"],
            "description": "Effective per-tenant settings (scoped key first, bare-key fallback). Returned by GET and after a successful PUT.",
            "properties": {
                "tenant": { "type": "string", "description": "Tenant these settings belong to" },
                "store_name": { "type": ["string", "null"], "description": "Effective store display name" },
                "smtp_config": { "type": ["object", "null"], "description": "Effective SMTP config (password decrypted), or null", "additionalProperties": true },
                "report_schedule": { "type": ["object", "null"], "description": "Effective report schedule, or null", "additionalProperties": true },
                "last_report_sent_at": { "type": ["string", "null"], "description": "Last-sent dedup timestamp, or null" }
            }
        },
        "PutSettingsRequest": {
            "type": "object",
            "description": "Field-level upsert: an ABSENT field is left untouched, an explicit `null` deletes the tenant's scoped override (bare key applies again), a value writes the scoped key.",
            "properties": {
                "tenant": { "type": "string", "default": "default", "description": "Tenant to write; `[a-zA-Z0-9_-]`, max 64 chars" },
                "store_name": { "type": ["string", "null"], "description": "Store display name override (null = delete)" },
                "smtp_config": { "type": ["object", "null"], "description": "SMTP config override validated against SmtpConfig (null = delete); password encrypted at rest on write", "additionalProperties": true },
                "report_schedule": { "type": ["object", "null"], "description": "Report schedule override validated against ReportScheduleConfig (null = delete)", "additionalProperties": true }
            }
        }
    })
}

/// Reusable query parameters for the forward-declared pagination/search
/// surface (`limit`/`offset`/`sort`/`order`/`q`), referenced from list
/// operations as `#/components/parameters/Pagination*`.
///
/// These live under `components/parameters` because each entry is a
/// Parameter Object, not a Schema Object — the previous nesting under
/// `schemas` (moved verbatim from the cloud builder) was not
/// OpenAPI-conformant even though JSON-Pointer `$ref`s still resolve.
pub(super) fn build_base_parameters() -> Value {
    json!({
        "PaginationLimit": {
            "name": "limit",
            "in": "query",
            "required": false,
            "schema": { "type": "integer", "format": "int64", "default": 100, "maximum": 500 },
            "description": "Maximum items per page (default 100, max 500). A larger value is clamped, not rejected."
        },
        "PaginationCursor": {
            "name": "after",
            "in": "query",
            "required": false,
            "schema": { "type": "string" },
            "description": "Opaque keyset cursor: the next_after value a previous response returned. Pass it back verbatim; never parse or construct one. Omit it to start from the first page."
        },
        "PaginationOffset": {
            "name": "offset",
            "in": "query",
            "required": false,
            "schema": { "type": "integer", "format": "int64", "default": 0 },
            "description": "Zero-based page offset"
        },
        "PaginationSort": {
            "name": "sort",
            "in": "query",
            "required": false,
            "schema": { "type": "string" },
            "description": "Field to sort by (endpoint-specific)"
        },
        "PaginationOrder": {
            "name": "order",
            "in": "query",
            "required": false,
            "schema": { "type": "string", "enum": ["asc", "desc"], "default": "asc" },
            "description": "Sort order"
        },
        "PaginationQ": {
            "name": "q",
            "in": "query",
            "required": false,
            "schema": { "type": "string" },
            "description": "Free-text search across name/SKU/barcode fields"
        }
    })
}

/// Component schemas for the local-only (`x-oz-scope: "local"`)
/// operations. Merged into [`super::local_spec`] only — the base
/// document must not carry them (ADR-87 D3).
pub(super) fn build_local_schemas() -> Value {
    json!({
        "DailyRevenueRow": {
            "type": "object",
            "description": "One store-local day's revenue for one currency. Refunds attribute to the refund's own day, so a refund-only day has total_minor 0, sale_count 0 and negative net_revenue_minor. cogs_minor uses current product costs (reporting-layer semantics), net of refunded goods; gross_profit_minor and gross_margin_percent are measured against net revenue.",
            "required": ["date", "total_minor", "currency", "sale_count", "cogs_minor", "gross_profit_minor", "gross_margin_percent", "refund_minor", "net_revenue_minor"],
            "properties": {
                "date": { "type": "string", "format": "date", "description": "Store-local calendar date, YYYY-MM-DD" },
                "total_minor": { "type": "integer", "format": "int64", "description": "Gross completed-sale revenue in minor units" },
                "currency": { "type": "string", "description": "ISO-4217 currency code; one row per day AND currency" },
                "sale_count": { "type": "integer", "format": "int64", "description": "Completed sales bucketed on this store-local day" },
                "cogs_minor": { "type": "integer", "format": "int64", "description": "Cost of goods sold in minor units, net of refunded goods" },
                "gross_profit_minor": { "type": "integer", "format": "int64", "description": "Net revenue minus COGS, in minor units" },
                "gross_margin_percent": { "type": "number", "description": "Gross profit as a percentage of net revenue; 0.0 when net revenue is not positive" },
                "refund_minor": { "type": "integer", "format": "int64", "description": "Refunds processed on this store-local day, in minor units" },
                "net_revenue_minor": { "type": "integer", "format": "int64", "description": "Gross revenue minus refunds; negative on a refund-only day" }
            }
        },
        "PaymentMethodRow": {
            "type": "object",
            "description": "One tender's takings over the whole range, per currency. Split-tender sales decompose per rail from their payment legs (a split sale counts once in each rail it used, cash change netted off the cash leg), so the rows sum to completed revenue; `split` appears only for a marker sale whose legs are missing.",
            "required": ["currency", "payment_method", "total_minor", "sale_count"],
            "properties": {
                "currency": { "type": "string", "description": "ISO-4217 currency code; one row per method AND currency" },
                "payment_method": { "type": "string", "description": "Payment method key (cash, card, qris, ewallet, … or other)" },
                "total_minor": { "type": "integer", "format": "int64", "description": "Revenue in minor units attributed to this rail" },
                "sale_count": { "type": "integer", "format": "int64", "description": "Completed sales paid in whole or part this way" }
            }
        },
        "DailySummaryResponse": {
            "type": "object",
            "description": "GET /api/v1/reports/daily envelope (local API only). days carries activity days only, date ascending — a day with no sales and no refunds has no row. utc_offset is the fixed offset actually applied to store-local bucketing.",
            "required": ["from", "to", "utc_offset", "days", "payment_methods"],
            "properties": {
                "from": { "type": "string", "format": "date", "description": "Inclusive store-local start date echoed from the query" },
                "to": { "type": "string", "format": "date", "description": "Inclusive store-local end date echoed from the query" },
                "utc_offset": { "type": "string", "description": "Fixed UTC offset applied to bucketing, ±HH:MM (from the primary location's timezone; +00:00 when unresolvable)" },
                "days": { "type": "array", "items": { "$ref": "#/components/schemas/DailyRevenueRow" } },
                "payment_methods": { "type": "array", "items": { "$ref": "#/components/schemas/PaymentMethodRow" } }
            }
        }
    })
}
