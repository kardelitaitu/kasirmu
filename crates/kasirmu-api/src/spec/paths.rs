//! Base path items of the shared OpenAPI document — the
//! `x-oz-scope: "both"` surface served by both the cloud server and
//! the desktop local API. Owned by the `spec` module (see `mod.rs`).

use serde_json::{Value, json};

// ── Base paths (the `x-oz-scope: "both"` surface) ──────────────

pub(super) fn build_base_paths() -> Value {
    merge_json_objects(vec![
        base_paths_part_1(),
        base_paths_part_2(),
        base_paths_part_3(),
        base_paths_part_4(),
        base_paths_part_5(),
        base_paths_part_6(),
        base_paths_part_7(),
        base_paths_part_8(),
        base_paths_part_9(),
        base_paths_part_10(),
        base_paths_part_11(),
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

fn base_paths_part_1() -> Value {
    json!({
        "/api/v1/health": {
            "get": {
                "tags": ["Health"],
                "summary": "API health check",
                "description": "Lightweight health check returning status and version. Public — no authentication required. Simpler than /health (no DB ping).",
                "operationId": "apiHealthCheck",
                "responses": {
                    "200": { "description": "Server is healthy", "content": { "application/json": { "schema": { "type": "object", "required": ["status", "version"], "properties": { "status": { "type": "string", "example": "ok" },                 "version": { "type": "string", "example": env!("CARGO_PKG_VERSION") } } } } } }
                }
            }
        },

        // ── Auth (Tokens) ───────────────────────────────────────────
        "/api/v1/tokens": {
            "post": {
                "tags": ["Auth"],
                "summary": "Create a new API token",
                "description": "Generates a signed JWT (HS256, default expiry 24 h). The server enforces the lifetime ceiling per token class rather than trusting the caller: a web token is clamped to 24 h, a terminal (client-credentials) token to 168 h (7 days, enough for an offline-first tablet to survive a weekend; this REPLACED a one-year bound). Every token can be ended early through the revocation endpoints below — the server checks the revocation record on every authenticated request, so there is now a revocation path, not just an expiry. Two mint paths: (1) **admin-key path** — requires the `X-Admin-Key` header when the server has an admin key configured (open in dev mode); scope is chosen with exactly one of `preset`, `permissions`, or `full_access: true` (the explicit legacy opt-in; `read_preset`/`read_permissions` are deprecated aliases that must agree with their primary field). With no scope field the mint defaults to the `dashboard` preset (ADR-87 D9 Stage A), not legacy full access. (2) **terminal client-credentials path** — `client_id` + `client_secret` from a registered terminal (ADR sync-auth-hardening P3); no admin key, tenant taken from the registration, reads bound to the `terminal` preset server-side (spec 0047).",
                "operationId": "createToken",
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CreateTokenRequest" }, "example": { "label": "kitchen-display-1", "expiry_hours": 24, "tenant_id": "store-nyc" } } }
                },
                "responses": {
                    "200": { "description": "Token created successfully", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CreateTokenResponse" }, "example": { "token": { "token": "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJraXRjaGVuLWRpc3BsYXktMSIsImV4cCI6MTc1MDAwMDAwMH0.abc123", "expires_at": "2026-08-13T00:00:00Z", "token_id": "550e8400-e29b-41d4-a716-446655440000" } } } } },
                    "400": { "description": "Invalid JSON body, a blank `label` (`invalid_label`), or a blank/padded/invalid admin-mint `tenant_id` (`invalid_tenant`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Admin key configured but missing/mismatched (`invalid_admin_key`), or terminal client credentials rejected (`invalid_credentials`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "415": { "description": "Unsupported content type", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "422": { "description": "Missing required field (label), unknown `preset` (`unknown_preset`), non-allowlisted `permissions` key (`unknown_permission`, rejected keys named), empty `permissions` (`empty_permissions`), or conflicting scope fields (`conflicting_scope_fields`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "500": { "description": "JWT encoding failed", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        // ── Terminals ──────────────────────────────────────────────
        "/api/v1/terminals": {
            "post": {
                "tags": ["Terminals"],
                "summary": "Register a new terminal",
                "description": "Registers a terminal for client-credential token minting (ADR sync-auth-hardening P3). Returns a `device_secret` that must be stored securely — it is shown exactly once (only its SHA-256 hash is persisted). Re-registering an existing `terminal_id` ROTATES the secret (upsert; old credentials stop working immediately — there is no 409). Gated by the server's admin key (X-Admin-Key header); open in dev mode.",
                "operationId": "registerTerminal",
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/TerminalRegistrationRequest" } } }
                },
                "responses": {
                    "200": { "description": "Terminal registered (or re-registered — secret rotated)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/TerminalRegistrationResponse" } } } },
                    "400": { "description": "Blank terminal_id", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Admin key configured but missing/mismatched (`invalid_admin_key`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "500": { "description": "Registration persistence failed", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        // ── Revocation (M3) ────────────────────────────────────────
        "/api/v1/tokens/revoke": {
            "post": {
                "tags": ["Auth"],
                "summary": "Revoke one API token",
                "description": "Denies exactly one token id (`jti`). Takes effect on that token's NEXT authenticated request — the server reads the revocation record at validation time, so a valid signature and a live `exp` are not enough. Idempotent. `exp` (optional, Unix epoch seconds) is only the pruning horizon: the denial is kept until then and forgotten afterwards; omitting it keeps the denial for the longest lifetime the server can mint. Admin-key gated like minting (`X-Admin-Key` header). The operator procedure is in the `revocation` module docs.",
                "operationId": "revokeToken",
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "type": "object", "required": ["jti"], "properties": { "jti": { "type": "string", "description": "Token id (`token_id` from the mint response, the JWT `jti` claim)" }, "exp": { "type": "integer", "format": "int64", "description": "Token expiry, Unix epoch seconds (pruning horizon)" } } } } }
                },
                "responses": {
                    "200": { "description": "Revocation recorded", "content": { "application/json": { "schema": { "type": "object", "properties": { "revoked": { "type": "string" }, "cutoff": { "type": "integer" }, "terminal_id": { "type": ["string", "null"] }, "jti": { "type": ["string", "null"] } } } } } },
                    "400": { "description": "Blank or over-long `jti` (`invalid_jti`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Admin key configured but missing/mismatched (`invalid_admin_key`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "500": { "description": "The record could not be persisted (`revocation_failed`) — the token is still live", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

    })
}

fn base_paths_part_2() -> Value {
    json!({
        "/api/v1/tokens/revoke-all": {
            "post": {
                "tags": ["Auth"],
                "summary": "Revoke every outstanding API token",
                "description": "Stamps a server-wide cutoff: every token minted up to now (web and terminal alike) is refused from its next authenticated request, while a token minted one second later keeps working. This is the signing-secret-compromised path — rotate `OZ_API_SECRET` as well, since a stolen secret can mint fresh tokens past any cutoff. Idempotent (a second call only moves the cutoff). Admin-key gated (`X-Admin-Key` header).",
                "operationId": "revokeAllTokens",
                "responses": {
                    "200": { "description": "Global revocation recorded", "content": { "application/json": { "schema": { "type": "object", "properties": { "revoked": { "type": "string" }, "cutoff": { "type": "integer" } } } } } },
                    "401": { "description": "Admin key configured but missing/mismatched (`invalid_admin_key`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "500": { "description": "The record could not be persisted (`revocation_failed`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        "/api/v1/terminals/{terminal_id}/revoke": {
            "post": {
                "tags": ["Terminals"],
                "summary": "Revoke one terminal's tokens",
                "description": "Revokes every token minted for one device, leaving every other device untouched. Outstanding tokens die at their next authenticated request. To stop the device's own `device_secret` from minting fresh tokens past the cutoff, re-register the terminal afterwards (`POST /api/v1/terminals` rotates the secret) — the revoke ends issued tokens, the rotation removes the ability to obtain more. Idempotent. Admin-key gated (`X-Admin-Key` header).",
                "operationId": "revokeTerminal",
                "parameters": [
                    { "name": "terminal_id", "in": "path", "required": true, "schema": { "type": "string" }, "description": "Terminal id (1-64 chars, `[A-Za-z0-9_-]`)" }
                ],
                "responses": {
                    "200": { "description": "Terminal revocation recorded", "content": { "application/json": { "schema": { "type": "object", "properties": { "revoked": { "type": "string" }, "terminal_id": { "type": "string" }, "cutoff": { "type": "integer" } } } } } },
                    "400": { "description": "Invalid terminal id (`invalid_terminal_id`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Admin key configured but missing/mismatched (`invalid_admin_key`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "500": { "description": "The record could not be persisted (`revocation_failed`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        // ── Products ────────────────────────────────────────────────
        "/api/v1/products": {
            "get": {
                "tags": ["Products"],
                "summary": "List products (keyset-paged)",
                "description": "Returns ONE PAGE of the tenant's products, ordered by `(name, sku)`, including category name and stock quantity, wrapped in a `ListProductsResponse` envelope (`products` + `missing_hashes` + `has_more` + `next_after`). Requires JWT auth. Keyset paging, not OFFSET: pass the previous response's `next_after` as `after` and stop when `has_more` is `false`. `limit` defaults to 100 and is clamped to 500, so the response is always bounded; `has_more` states whether the catalogue continues, so a bounded reply is never mistaken for a complete one. The local (SQLite) API answers the whole catalogue in one page with `has_more: false`.",
                "operationId": "listProducts",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "$ref": "#/components/parameters/PaginationLimit" },
                    { "$ref": "#/components/parameters/PaginationCursor" }
                ],
                "responses": {
                    "200": { "description": "Product page envelope (products may be empty; has_more and next_after are always present)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ListProductsResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `products:read` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            },
            "post": {
                "tags": ["Products"],
                "summary": "Create a new product",
                "description": "Creates a product with optional category, barcode, and initial stock. SKU must be unique. Tenant ID is stamped from JWT claims. **Scoped write (ADR-87):** a scoped credential holding `products:create` (plus `inventory:adjust` when `initial_stock > 0`) writes with no admin key; a legacy token (loopback mount) needs the `X-Admin-Key` header when the server has an admin key configured. Terminal-scoped tokens are rejected.",
                "operationId": "createProduct",
                "security": [{ "bearerAuth": [] }],
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CreateProductRequest" } } }
                },
                "responses": {
                    "201": { "description": "Product created", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ProductDetail" } } } },
                    "400": { "description": "Validation error (empty SKU, empty name, negative price)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT, or a legacy token with missing/invalid `X-Admin-Key` when configured (scoped credentials need no admin key)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Terminal-scoped token cannot write master data, or scoped credential lacks the required write key (`insufficient_scope`, missing keys named in `required`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } },
                    "409": { "description": "SKU already exists", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "500": { "description": "Internal server error", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },
    })
}

fn base_paths_part_3() -> Value {
    json!({
        "/api/v1/products/{sku}": {
            "get": {
                "tags": ["Products"],
                "summary": "Get product by SKU",
                "description": "Returns full product detail including stock quantity. Returns JSON null when the SKU is not found (status 200).",
                "operationId": "getProduct",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "sku", "in": "path", "required": true, "schema": { "type": "string" }, "description": "Product SKU to look up" }
                ],
                "responses": {
                    "200": { "description": "Product detail, or null if not found", "content": { "application/json": { "schema": { "oneOf": [{ "$ref": "#/components/schemas/ProductDetail" }, { "type": "null" }] } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `products:read` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            }
        },
        "/api/v1/products/{sku}/stock": {
            "patch": {
                "tags": ["Products"],
                "summary": "Adjust stock quantity",
                "description": "Positive delta restocks, negative delta sells. The Store enforces non-negative stock with an atomic checked operation. **Scoped write (ADR-87):** a scoped credential holding `inventory:adjust` writes with no admin key; a legacy token (loopback mount) needs the `X-Admin-Key` header when the server has an admin key configured. Terminal-scoped tokens are rejected.",
                "operationId": "patchStock",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "sku", "in": "path", "required": true, "schema": { "type": "string" }, "description": "Product SKU to adjust" }
                ],
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PatchStockRequest" } } }
                },
                "responses": {
                    "200": { "description": "Stock adjusted successfully", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PatchStockResponse" } } } },
                    "401": { "description": "Missing or invalid JWT, or a legacy token with missing/invalid `X-Admin-Key` when configured (scoped credentials need no admin key)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Terminal-scoped token cannot write master data, or scoped credential lacks the required write key (`insufficient_scope`, missing keys named in `required`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } },
                    "404": { "description": "Product not found", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "422": { "description": "Adjustment would cause negative stock", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        // ── Images (product/menu-item content store — spec 0046b) ──
        "/api/v1/images": {
            "put": {
                "tags": ["Images"],
                "summary": "Upload a single product image",
                "description": "Body is the raw WebP bytes (max 32 KB). The server re-verifies magic bytes + size and recomputes sha-256 before storing atomically on the volume. Returns the 16-hex content hash — the filename, ETag, and cache key in one.",
                "operationId": "putImage",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "hash", "in": "query", "required": false, "schema": { "type": "string" }, "description": "Optional client-computed hash; if present it must match the server's (409 otherwise)." }
                ],
                "requestBody": {
                    "required": true,
                    "content": { "application/octet-stream": { "schema": { "type": "string", "format": "binary" } } }
                },
                "responses": {
                    "201": { "description": "Image stored (or already present as a content-addressed duplicate)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PutImageResponse" } } } },
                    "400": { "description": "Not a valid WebP or exceeds 32 KB", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "409": { "description": "Client-supplied hash does not match the computed hash", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            },
            "post": {
                "tags": ["Images"],
                "summary": "Upload a batch of product images",
                "description": "Body is length-prefixed binary frames (big-endian u32 length + bytes) for up to 16 images / 512 KB. The server re-verifies each file and answers per-hash `stored|duplicate|rejected` in the same order.",
                "operationId": "putImageBatch",
                "security": [{ "bearerAuth": [] }],
                "requestBody": {
                    "required": true,
                    "content": { "application/octet-stream": { "schema": { "type": "string", "format": "binary" } } }
                },
                "responses": {
                    "201": { "description": "Batch processed (per-hash outcomes)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/BatchPutResponse" } } } },
                    "400": { "description": "Malformed frames or all images rejected", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "413": { "description": "Batch exceeds limits (16 images / 512 KB)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },
    })
}

fn base_paths_part_4() -> Value {
    json!({
        "/api/v1/images:batch": {
            "post": {
                "tags": ["Images"],
                "summary": "Upload a batch of product images (client alias)",
                "description": "Alias of `POST /api/v1/images` — the path the desktop image-push client posts to (ADR-87 D8); same handler. Body is length-prefixed binary frames (big-endian u32 length + bytes) for up to 16 images / 512 KB. The server re-verifies each file and answers per-hash `stored|duplicate|rejected` in the same order. A scoped credential needs `products:upload_images` (the `terminal` preset carries it, so a paired terminal can push).",
                "operationId": "putImageBatchAlias",
                "security": [{ "bearerAuth": [] }],
                "requestBody": {
                    "required": true,
                    "content": { "application/octet-stream": { "schema": { "type": "string", "format": "binary" } } }
                },
                "responses": {
                    "201": { "description": "Batch processed (per-hash outcomes)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/BatchPutResponse" } } } },
                    "400": { "description": "Malformed frames or all images rejected", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Scoped credential lacks `products:upload_images` (`insufficient_scope`, missing keys named in `required`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } },
                    "413": { "description": "Batch exceeds limits (16 images / 512 KB)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },
        "/api/v1/images:pack": {
            "get": {
                "tags": ["Images"],
                "summary": "Cold-start pack of images",
                "description": "Returns up to 64 files / 2 MB as length-prefixed frames for the given comma-separated hashes. Missing or unreferenced hashes are silently skipped. Used by fresh tablet provisioning instead of thousands of per-hash GETs.",
                "operationId": "getImagePack",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "hashes", "in": "query", "required": true, "schema": { "type": "string" }, "description": "Comma-separated list of content hashes" }
                ],
                "responses": {
                    "200": { "description": "Length-prefixed image frames (may be empty)", "content": { "application/octet-stream": { "schema": { "type": "string", "format": "binary" } } } },
                    "400": { "description": "No valid hashes or more than 64 requested", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `products:read` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            }
        },
        "/api/v1/images:missing": {
            "get": {
                "tags": ["Images"],
                "summary": "Server-side missing-hash nudge",
                "description": "Given comma-separated candidate hashes, returns the subset the tenant has no active `image_refs` row for. The desktop push scheduler calls this before a batch upload so it pushes exactly what the cloud lacks first (spec 0046b §3.6).",
                "operationId": "getImageMissing",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "hashes", "in": "query", "required": true, "schema": { "type": "string" }, "description": "Comma-separated list of candidate content hashes" }
                ],
                "responses": {
                    "200": { "description": "The missing subset", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/MissingHashesResponse" } } } },
                    "400": { "description": "No valid hashes", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `products:read` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            }
        },
        "/api/v1/images/{hash16}": {
            "get": {
                "tags": ["Images"],
                "summary": "Fetch an image by content hash",
                "description": "Returns the immutable WebP bytes for a content-addressed hash the tenant references. `Cache-Control: max-age=31536000, immutable` and `ETag: \"<hash>\"` — every cache layer between the tablet and the volume can treat it as a static asset. Unknown or un-hashed files return 404.",
                "operationId": "getImage",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "hash16", "in": "path", "required": true, "schema": { "type": "string", "minLength": 16, "maxLength": 16 }, "description": "16-hex content hash" }
                ],
                "responses": {
                    "200": { "description": "Immutable WebP bytes", "content": { "image/webp": { "schema": { "type": "string", "format": "binary" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `products:read` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } },
                    "404": { "description": "Invalid hash grammar, unknown hash, or tenant has no active reference", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        // ── Plans (tenant sync plan — ADR sync-plan-gating) ────────
    })
}

fn base_paths_part_5() -> Value {
    json!({
        "/api/v1/tenants/me/plan": {            "get": {
                "tags": ["Plans"],
                "summary": "Get the caller's sync plan",
                "description": "Returns the tenant's cloud sync plan (free or pro) resolved from the JWT claims — a missing plan row reports free (fail closed). Unlike the sync router this endpoint is not plan-gated, so a free tenant can read its own plan to render the upgrade prompt.",
                "operationId": "getMyPlan",
                "security": [{ "bearerAuth": [] }],
                "responses": {
                    "200": { "description": "Effective plan for the authenticated tenant", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PlanResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `plan:read` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            }
        },
        "/api/v1/tenants/{tenant_id}/plan": {
            "put": {
                "tags": ["Plans"],
                "summary": "Set a tenant's sync plan (admin)",
                "description": "Assigns free or pro to a tenant. Requires the X-Admin-Key header when the server has an admin key configured; open in dev mode.",
                "operationId": "setTenantPlan",
                "parameters": [{ "name": "tenant_id", "in": "path", "required": true, "schema": { "type": "string" } }],
                "requestBody": {
                    "content": { "application/json": { "schema": { "type": "object", "properties": { "plan": { "type": "string", "enum": ["free", "pro"] } }, "required": ["plan"] } } }
                },
                "responses": {
                    "200": { "description": "Plan updated", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PlanResponse" } } } },
                    "400": { "description": "Unknown plan name", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid admin key", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        // ── Settings ────────────────────────────────────────────────
        "/api/v1/settings": {
            "get": {
                "tags": ["Settings"],
                "summary": "Read a tenant's effective cloud settings",
                "description": "Returns the tenant's effective settings exactly as the cloud report loop resolves them: scoped key `{base}:{tenant}` first, bare-key fallback. Includes `store_name`, `smtp_config` (password DECRYPTED for lossless admin round-trips — API-2 tradeoff, safe only while the admin-key gate + mandatory production key hold), `report_schedule`, and `last_report_sent_at`. Gated by the server's admin key (X-Admin-Key header); open in dev mode. No JWT.",
                "operationId": "getSettings",
                "parameters": [
                    { "name": "tenant", "in": "query", "required": false, "schema": { "type": "string", "default": "default" }, "description": "Tenant to read; `[a-zA-Z0-9_-]`, max 64 chars" }
                ],
                "responses": {
                    "200": { "description": "Effective settings for the tenant", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/SettingsView" } } } },
                    "400": { "description": "Invalid tenant id charset (`invalid_tenant`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Admin key configured but missing/mismatched (`invalid_admin_key`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "500": { "description": "Settings read failed (`settings_read_failed`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            },
            "put": {
                "tags": ["Settings"],
                "summary": "Write a tenant's scoped settings",
                "description": "Field-level upsert of the tenant's scoped keys (`store.name:{tenant}`, `smtp_config:{tenant}`, `report_schedule:{tenant}`). A field that is ABSENT is left untouched; an explicit `null` deletes the scoped override so the bare key applies again. Every provided field is validated and canonicalized BEFORE any write, so a bad request never leaves a half-applied config. SMTP passwords are encrypted at rest on write. Same admin-key gate as GET.",
                "operationId": "putSettings",
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/PutSettingsRequest" } } }
                },
                "responses": {
                    "200": { "description": "Effective settings after the write", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/SettingsView" } } } },
                    "400": { "description": "Validation failure (`invalid_tenant`, `invalid_store_name`, `invalid_smtp_config`, `invalid_report_schedule`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Admin key configured but missing/mismatched (`invalid_admin_key`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "500": { "description": "Write or re-read failed (`settings_write_failed` / `settings_read_failed`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        // ── Categories ──────────────────────────────────────────────
    })
}

fn base_paths_part_6() -> Value {
    json!({
        "/api/v1/categories": {
            "get": {
                "tags": ["Categories"],
                "summary": "List all categories",
                "description": "Returns all product categories with ID, name, colour, and timestamps. Requires JWT auth. Returns a flat array today; will adopt `PaginatedResponse` envelope when pagination support lands.",
                "operationId": "listCategories",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "$ref": "#/components/parameters/PaginationLimit" },
                    { "$ref": "#/components/parameters/PaginationOffset" },
                    { "$ref": "#/components/parameters/PaginationSort" },
                    { "$ref": "#/components/parameters/PaginationOrder" },
                ],
                "responses": {
                    "200": { "description": "List of categories (may be empty)", "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/CategoryDto" } } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `categories:read` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            }
        },

        // ── Tax Rates ───────────────────────────────────────────────
        "/api/v1/tax-rates": {
            "post": {
                "tags": ["Tax Rates"],
                "summary": "Create a new tax rate",
                "description": "Creates a tax rate with basis-point precision (e.g., 1000 = 10%). Can be set as default and/or tax-inclusive. **Scoped write (ADR-87):** a scoped credential holding `reference:write` writes with no admin key; a legacy token (loopback mount) needs the `X-Admin-Key` header when the server has an admin key configured. Terminal-scoped tokens are rejected.",
                "operationId": "createTaxRate",
                "security": [{ "bearerAuth": [] }],
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CreateTaxRateRequest" } } }
                },
                "responses": {
                    "201": { "description": "Tax rate created", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/TaxRateResponse" } } } },
                    "401": { "description": "Missing or invalid JWT, or a legacy token with missing/invalid `X-Admin-Key` when configured (scoped credentials need no admin key)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Terminal-scoped token cannot write master data, or scoped credential lacks the required write key (`insufficient_scope`, missing keys named in `required`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            }
        },

        // ── Exchange Rates ──────────────────────────────────────────
        "/api/v1/exchange-rates": {
            "get": {
                "tags": ["Exchange Rates"],
                "summary": "List exchange rate history",
                "description": "Full rate history ordered pair-major with newest effective date first within each pair (CUR-04). Rates are global reference data.",
                "operationId": "listExchangeRates",
                "security": [{ "bearerAuth": [] }],
                "responses": {
                    "200": { "description": "Rate history (may be empty)", "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/ExchangeRateResponse" } } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `reference:read` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            },
            "post": {
                "tags": ["Exchange Rates"],
                "summary": "Create an exchange rate",
                "description": "Creates a rate with 6-decimal fixed-point precision. Rejects non-positive rates, identical pairs, non-ISO codes, and malformed effective dates (CUR-05). Duplicate (pair, date) returns 409. **Scoped write (ADR-87):** a scoped credential holding `reference:write` writes with no admin key; a legacy token (loopback mount) needs the `X-Admin-Key` header when the server has an admin key configured. Terminal-scoped tokens are rejected.",
                "operationId": "createExchangeRate",
                "security": [{ "bearerAuth": [] }],
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CreateExchangeRateRequest" } } }
                },
                "responses": {
                    "201": { "description": "Rate created", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ExchangeRateResponse" } } } },
                    "400": { "description": "Validation error", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT, or a legacy token with missing/invalid `X-Admin-Key` when configured (scoped credentials need no admin key)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Terminal-scoped token cannot write master data, or scoped credential lacks the required write key (`insufficient_scope`, missing keys named in `required`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } },
                    "409": { "description": "Rate already exists for this pair and effective date", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },
    })
}

fn base_paths_part_7() -> Value {
    json!({
        "/api/v1/exchange-rates/latest": {
            "get": {
                "tags": ["Exchange Rates"],
                "summary": "List the current rate for every pair",
                "description": "One row per (from_currency, to_currency) pair — the newest effective date (CUR-11 bounded listing).",
                "operationId": "listLatestExchangeRates",
                "security": [{ "bearerAuth": [] }],
                "responses": {
                    "200": { "description": "Current rates (may be empty)", "content": { "application/json": { "schema": { "type": "array", "items": { "$ref": "#/components/schemas/ExchangeRateResponse" } } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `reference:read` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            }
        },
        "/api/v1/exchange-rates/latest/{from}/{to}": {
            "get": {
                "tags": ["Exchange Rates"],
                "summary": "Get the newest rate for one pair",
                "description": "Path codes are case-insensitive; 404 when the pair has no rates.",
                "operationId": "getLatestExchangeRate",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "from", "in": "path", "required": true, "schema": { "type": "string" }, "description": "Source currency code" },
                    { "name": "to", "in": "path", "required": true, "schema": { "type": "string" }, "description": "Target currency code" }
                ],
                "responses": {
                    "200": { "description": "Newest rate for the pair", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ExchangeRateResponse" } } } },
                    "400": { "description": "Invalid ISO-4217 code", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `reference:read` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } },
                    "404": { "description": "No rate for this pair", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },
        "/api/v1/exchange-rates/{id}": {
            "delete": {
                "tags": ["Exchange Rates"],
                "summary": "Delete an exchange rate",
                "description": "Removes a rate row by id. **Scoped write (ADR-87):** a scoped credential holding `reference:write` writes with no admin key; a legacy token (loopback mount) needs the `X-Admin-Key` header when the server has an admin key configured. Terminal-scoped tokens are rejected.",
                "operationId": "deleteExchangeRate",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "id", "in": "path", "required": true, "schema": { "type": "string" }, "description": "Rate row id" }
                ],
                "responses": {
                    "204": { "description": "Rate deleted" },
                    "401": { "description": "Missing or invalid JWT, or a legacy token with missing/invalid `X-Admin-Key` when configured (scoped credentials need no admin key)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Terminal-scoped token cannot write master data, or scoped credential lacks the required write key (`insufficient_scope`, missing keys named in `required`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } },
                    "404": { "description": "Rate not found", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        // ── Users ───────────────────────────────────────────────────
        "/api/v1/users": {
            "post": {
                "tags": ["Users"],
                "summary": "Create a new user account",
                "description": "Creates a staff user with a PIN hash and role assignment. Requires seeded roles (role-staff, role-manager, role-owner). Requires an admin-minted token: a token scoped to a registered terminal is rejected with 403, since user management is an admin-tier operation.",
                "operationId": "createUser",
                "security": [{ "bearerAuth": [] }],
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CreateUserRequest" } } }
                },
                "responses": {
                    "201": { "description": "User created", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/UserResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token is scoped to a registered terminal and may not manage users", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        // ── Sales ───────────────────────────────────────────────────
    })
}

fn base_paths_part_8() -> Value {
    json!({
        "/api/v1/sales": {
            "get": {
                "tags": ["Sales"],
                "summary": "List sales (keyset-paged)",
                "description": "Returns ONE PAGE of the tenant's sales with lines, ordered by `(updated_at, id)` ascending, in a `ListSalesResponse` envelope (`sales` + `has_more` + `next_after`). Requires the `sales:view` read-tier permission (PII-flagged). `since`/`until` are RFC3339 bounds on `updated_at` as `[since, until)`; `status` is a comma-separated list of RAW stored status values to match (including `refunded` and any value this build does not model — status is served verbatim, never remapped). `limit` defaults to 100 and is clamped to 1..=500. Keyset paging, not OFFSET: pass the previous response's opaque `next_after` as `after` and stop when `has_more` is `false`; never parse or construct a cursor. At-least-once contract: `updated_at` is app-maintained and some writers do not bump it, so restart each poll slightly before your watermark and upsert by `id`. Malformed `since`/`until`/`status`/`limit`/`after` values answer 400.",
                "operationId": "listSales",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "since", "in": "query", "required": false, "schema": { "type": "string", "format": "date-time" }, "description": "Inclusive RFC3339 lower bound on updated_at" },
                    { "name": "until", "in": "query", "required": false, "schema": { "type": "string", "format": "date-time" }, "description": "Exclusive RFC3339 upper bound on updated_at" },
                    { "name": "status", "in": "query", "required": false, "schema": { "type": "string" }, "description": "Comma-separated raw stored status values to match, e.g. completed,refunded" },
                    { "$ref": "#/components/parameters/PaginationLimit" },
                    { "$ref": "#/components/parameters/PaginationCursor" }
                ],
                "responses": {
                    "200": { "description": "Sale page envelope (sales may be empty; has_more and next_after are always present)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ListSalesResponse" } } } },
                    "400": { "description": "Malformed since/until/status/limit/after", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `sales:view` read-tier permission (PII-flagged route)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            },
            "post": {
                "tags": ["Sales"],
                "summary": "Create a new sale",
                "description": "Creates a sale in 'pending' status with the given line items. Each line item specifies SKU, quantity, and unit price. At least one line item is required. The body is the published content contract and carries NO idempotency field: retry protection rides the optional Idempotency-Key header. That key is an opaque client-supplied string, matched by exact equality within the caller's tenant, never parsed and never minted server-side; two requests with the same (tenant, key) produce ONE sale — the first answers 201, any retry answers 200 with the original sale body. Absent, empty or whitespace-only means unguarded: a new sale and a 201 every time, so clients that never send the header are unaffected. Identical baskets under different keys are identical-but-separate sales; content is never a deduplication input.",
                "operationId": "createSale",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "Idempotency-Key", "in": "header", "required": false, "schema": { "type": "string", "maxLength": 200 }, "description": "Opaque retry key, at most 200 characters of [A-Za-z0-9._:-]. Scope is (tenant, key): the same key from two tenants is two separate sales, and no tenant can resolve or block another's key. Send a fresh key per attempt you want distinguished; reuse it only to retry a request whose response you did not get. Omit it (or send blank) for an unguarded create. Send it at most once: duplicate fields refuse 400 even when identical or when the first value is blank." }
                ],
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/CreateSaleRequest" }, "example": { "lines": [{ "sku": "COFFEE-001", "qty": 2, "unit_price": { "minor_units": 350, "currency": "USD" } }, { "sku": "MUFFIN-001", "qty": 1, "unit_price": { "minor_units": 425, "currency": "USD" } }] } } }
                },
                "responses": {
                    "201": { "description": "Sale created (status: pending)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/SaleDetail" }, "example": { "id": "sale-abc123", "status": "pending", "lines": [{ "sku": "COFFEE-001", "qty": 2, "unit_price": { "minor_units": 350, "currency": "USD" } }], "total": { "minor_units": 1125, "currency": "USD" }, "created_at": "2026-08-12T10:30:00Z" } } } },
                    "200": { "description": "Idempotent replay: the ORIGINAL sale created by an earlier request carrying the same Idempotency-Key. Same schema and same sale id as the 201 — a receipt, not an error, and never a second sale.", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/SaleDetail" } } } },
                    "400": { "description": "Idempotency-Key sent more than once, or present but unstorable (over 200 bytes or outside the opaque-token charset); the key is rejected rather than silently ignored, narrowed to its first value, or replaced, and no sale or receipt is written", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "422": { "description": "Empty lines array, a non-positive line quantity, a blank line SKU (a padded SKU is trimmed and accepted), or another cart validation failure", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },
        "/api/v1/refunds": {
            "get": {
                "tags": ["Sales"],
                "summary": "List refunds (keyset-paged)",
                "description": "Returns ONE PAGE of the tenant's refunds with lines, ordered by `(created_at, id)` ascending, in a `ListRefundsResponse` envelope (`refunds` + `has_more` + `next_after`). Requires the `sales:view` read-tier permission (PII-flagged: reason/note are cashier free text). Refunds do not bump the sale's `updated_at`, so this list is the only feed that sees them. Refunds have no status and no `updated_at` — they are append-only, so `created_at` is the ordering and cursor key, and a `status` parameter is refused with 400 rather than silently ignored. `since`/`until` are RFC3339 bounds on `created_at` as `[since, until)`; `limit` defaults to 100 and is clamped to 1..=500. Keyset paging, not OFFSET: pass the previous response's opaque `next_after` as `after` and stop when `has_more` is `false`; never parse or construct a cursor. At-least-once contract: overlap your watermark on each poll and upsert by `id`. Malformed `since`/`until`/`limit`/`after` values answer 400.",
                "operationId": "listRefunds",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "since", "in": "query", "required": false, "schema": { "type": "string", "format": "date-time" }, "description": "Inclusive RFC3339 lower bound on created_at" },
                    { "name": "until", "in": "query", "required": false, "schema": { "type": "string", "format": "date-time" }, "description": "Exclusive RFC3339 upper bound on created_at" },
                    { "$ref": "#/components/parameters/PaginationLimit" },
                    { "$ref": "#/components/parameters/PaginationCursor" }
                ],
                "responses": {
                    "200": { "description": "Refund page envelope (refunds may be empty; has_more and next_after are always present)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ListRefundsResponse" } } } },
                    "400": { "description": "Malformed since/until/limit/after, or a status parameter (refunds have no status)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `sales:view` read-tier permission (PII-flagged route)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            }
        },
        "/api/v1/inventory/stock": {
            "get": {
                "tags": ["Inventory"],
                "summary": "Stock snapshot with per-location breakdown (keyset-paged)",
                "description": "Returns ONE PAGE of the tenant's products — every product, untracked and inactive included — ordered by `sku` ascending, in a `StockSnapshotResponse` envelope (`stock` + `has_more` + `next_after` + `as_of`). Requires the `inventory:view` read-tier permission (non-PII; the `dashboard` preset carries it). `stock_qty` is the exact existing aggregate: SUM of per-location quantities across ALL locations (inactive locations included and flagged `is_active: false` in the breakdown, because the aggregate has no active filter) when location rows exist; the legacy single-row inventory quantity when none do (`locations` is then empty); `null` when the product is untracked. `locations` is the per-location breakdown behind the sum, ordered by `location_id`. `location_id` narrows only the breakdown — `stock_qty` stays the total aggregate so filtered pages still reconcile, and an unknown `location_id` yields empty breakdowns rather than a 404. `limit` defaults to 100 and is clamped to 1..=500. Keyset paging, not OFFSET: pass the previous response's `next_after` (the plain last `sku`, not an opaque cursor) as `after` and stop when `has_more` is `false`. `as_of` is the server timestamp when the page was assembled. Malformed `limit`/`after`/`location_id` values (non-integer limit, empty after or location_id) answer 400.",
                "operationId": "getStockSnapshot",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "$ref": "#/components/parameters/PaginationLimit" },
                    { "name": "after", "in": "query", "required": false, "schema": { "type": "string" }, "description": "Plain sku keyset: the next_after (last sku) a previous response returned. Omit to start from the first product." },
                    { "name": "location_id", "in": "query", "required": false, "schema": { "type": "string" }, "description": "Narrow each entry's locations breakdown to this location only; stock_qty remains the total aggregate" }
                ],
                "responses": {
                    "200": { "description": "Stock snapshot page envelope (stock may be empty; has_more, next_after and as_of are always present)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/StockSnapshotResponse" } } } },
                    "400": { "description": "Malformed limit (non-integer), empty after, or empty location_id", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `inventory:view` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            }
        },
    })
}

fn base_paths_part_9() -> Value {
    json!({
        "/api/v1/sales/{id}": {
            "get": {
                "tags": ["Sales"],
                "summary": "Get sale by ID",
                "description": "Returns full sale detail including line items and computed totals. Status is the raw stored string, verbatim. Returns JSON null when the sale ID is not found (status 200).",
                "operationId": "getSale",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "id", "in": "path", "required": true, "schema": { "type": "string" }, "description": "Sale ID to retrieve" }
                ],
                "responses": {
                    "200": { "description": "Sale detail, or null if not found", "content": { "application/json": { "schema": { "oneOf": [{ "$ref": "#/components/schemas/SaleDetail" }, { "type": "null" }] } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `sales:view` read-tier permission (PII-flagged route)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            }
        },
        "/api/v1/sales/{id}/status": {
            "patch": {
                "tags": ["Sales"],
                "summary": "Update sale status",
                "description": "Transitions a sale through its lifecycle: pending→active (cart being processed), active→completed (payment received), active→voided (sale cancelled). Invalid transitions (e.g., pending→completed) return 422.",
                "operationId": "updateSaleStatus",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "id", "in": "path", "required": true, "schema": { "type": "string" }, "description": "Sale ID to update" }
                ],
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/UpdateSaleStatusRequest" } } }
                },
                "responses": {
                    "200": { "description": "Status updated", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/SaleStatusResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "404": { "description": "Sale not found", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "422": { "description": "Invalid status transition", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        // ── Memos (cloud-read serving layer, 2026-09-07 ruling) ───
        "/api/v1/memos/sync": {
            "post": {
                "tags": ["Memos"],
                "summary": "Reconcile the tenant's memo state (desktop push)",
                "description": "The desktop pushes its DATABASE's complete non-deleted memo state (memos + memo_locations + memo_recipients) and the server reconciles cloud Postgres with it in one transaction: upsert rows ON CONFLICT (id), replace targeting and recipient rows wholesale, and delete any tenant memo absent from the snapshot (desktop-side retention deletes propagate by omission). Tenant scope rides the JWT claims — never the body; a terminal-scoped token may only sync its own registration's tenant, and an admin-minted token additionally needs the X-Admin-Key header when one is configured. Requires JWT auth.",
                "operationId": "syncMemos",
                "security": [{ "bearerAuth": [] }],
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/MemoSyncEnvelope" } } }
                },
                "responses": {
                    "200": { "description": "Reconciled", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/MemoSyncResult" } } } },
                    "401": { "description": "Missing/invalid JWT or admin key (`invalid_token` / `invalid_admin_key`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Terminal-scoped token syncing another registration's tenant", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "503": { "description": "No Postgres backend (`pg_unavailable`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },
        "/api/v1/memos/active": {
            "get": {
                "tags": ["Memos"],
                "summary": "List the memos a terminal should currently display",
                "description": "The terminal's active memos (status 'published', not expired, addressed to the terminal via its recipient rows), Location-stacked above Organization, newest-published first, with the server-issued poll cadence (base interval and the KDS 2× derivative from kasirmu_core::memo — one source of truth). Tenant comes from the JWT claims; when the token is terminal-scoped the query's terminal_id must equal the claim (403 terminal_mismatch otherwise). The wire is snake_case, mirroring the desktop IPC DTO's fields. Requires JWT auth.",
                "operationId": "listActiveMemos",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "terminal_id", "in": "query", "required": true, "schema": { "type": "string" }, "description": "The asking terminal; must match a terminal-scoped token's claim" }
                ],
                "responses": {
                    "200": { "description": "Active memos + cadence", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/MemoDisplayEnvelope" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "terminal_mismatch — the query names another terminal than the token's claim", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "503": { "description": "No Postgres backend (`pg_unavailable`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

    })
}

fn base_paths_part_10() -> Value {
    json!({
        "/api/v1/memos/{memo_id}/ack": {
            "post": {
                "tags": ["Memos"],
                "summary": "Acknowledge a memo (terminal)",
                "description": "The upstream half of the cloud-read path: a terminal acknowledges a memo it received, moving its own recipient row (keyed by the token's terminal_id claim — the caller cannot name another terminal) to `acknowledged` directly in cloud Postgres. An ack proves receipt, so `delivered_at` is backfilled when the row was still `pending`; a second ack is a no-op success (`changed: false`); an unknown recipient is 404. The desktop's next push merges delivery state monotonically (pending < delivered < acknowledged), so the ack survives stale pushes. Terminal-scoped tokens only. Requires JWT auth.",
                "operationId": "ackMemo",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "memo_id", "in": "path", "required": true, "schema": { "type": "string" }, "description": "Memo id (desktop-minted UUID v7)" }
                ],
                "requestBody": {
                    "required": false,
                    "content": { "application/json": { "schema": { "$ref": "#/components/schemas/MemoAckRequest" } } }
                },
                "responses": {
                    "200": { "description": "Acknowledged (or already acknowledged)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/MemoAckResult" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "`not_terminal_token` — the token carries no terminal identity", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "404": { "description": "`recipient_not_found` — no recipient row for this memo + terminal", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "503": { "description": "No Postgres backend (`pg_unavailable`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },

        // ── Topology (centralised authoring, Phase 2) ───────────────
        // Added 2026-10-23. These three routes were registered by d83614830 and
        // documented nowhere: every_registered_route_is_documented was red because
        // the router sources name them and this file did not. All three require the
        // `topology:write` key -- including the pull, which is a READ: the
        // registry's `topology:read` (2026-12-28) gates the bridge read doors,
        // while this pull stays on the write key its replication tokens carry
        // (crates/kasirmu-api/src/read_tiers.rs).
        "/api/v1/topology/plan": {
            "post": {
                "tags": ["Topology"],
                "summary": "Validate a desired-state topology and preview the diff",
                "description": "Validates the submitted desired state and returns the diff preview against the current published revision WITHOUT publishing anything. Refused with 503 while the administrative kill switch is active, and with 403 when the tenant plan does not include multi-store authoring (ADR-66 D2/T11).",
                "operationId": "postTopologyPlan",
                "security": [{ "bearerAuth": [] }],
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "type": "object" } } }
                },
                "responses": {
                    "200": { "description": "Plan computed; the diff preview is in the body", "content": { "application/json": { "schema": { "type": "object" } } } },
                    "400": { "description": "Malformed desired state (`invalid_topology`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid bearer token", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Plan does not include multi-store authoring (`plan_gate_exceeded`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "500": { "description": "A rollout control could not be read (`rollout_control_check_failed`); the request is refused rather than treated as switched off", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "503": { "description": "Administrative kill switch active (`kill_switch_active`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },
        "/api/v1/topology/publish": {
            "post": {
                "tags": ["Topology"],
                "summary": "Sign and publish an immutable topology revision",
                "description": "Commits the validated desired state as a signed, immutable revision. A published revision is never rewritten; later changes arrive as a new revision that a terminal pulls and applies.",
                "operationId": "postTopologyPublish",
                "security": [{ "bearerAuth": [] }],
                "requestBody": {
                    "required": true,
                    "content": { "application/json": { "schema": { "type": "object" } } }
                },
                "responses": {
                    "200": { "description": "Revision signed and published", "content": { "application/json": { "schema": { "type": "object" } } } },
                    "400": { "description": "Malformed desired state (`invalid_topology`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid bearer token", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "409": { "description": "The revision base is stale; re-plan before publishing", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "500": { "description": "A rollout control could not be read (`rollout_control_check_failed`); the request is refused rather than treated as switched off", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "503": { "description": "Administrative kill switch active (`kill_switch_active`)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },
    })
}

fn base_paths_part_11() -> Value {
    json!({
        "/api/v1/topology/revisions/pull": {
            "get": {
                "tags": ["Topology"],
                "summary": "Pull a topology revision by watermark",
                "description": "Terminal-side replication pull: returns the revision a terminal should apply given the watermark it already holds. Requires the `topology:write` key for terminal replication; `topology:read` gates the bridge read doors and does not open this pull.",
                "operationId": "getTopologyRevisionsPull",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "branch_id", "in": "query", "required": true, "schema": { "type": "string" }, "description": "Branch whose revision should be pulled" },
                    { "name": "since_revision", "in": "query", "required": false, "schema": { "type": "integer" }, "description": "Watermark the caller already holds; 0 (or absent) means from the beginning" }
                ],
                "responses": {
                    "200": { "description": "The revision to apply, if any", "content": { "application/json": { "schema": { "type": "object" } } } },
                    "401": { "description": "Missing or invalid bearer token", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Caller lacks `topology:write`", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "500": { "description": "The shadow-mode control could not be read (`rollout_control_check_failed`), or a revision row could not be decoded (`database_error`); the pull is refused in full rather than handing out a partial revision list that leaves a permanent watermark gap", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } }
                }
            }
        },
        // ── Docs ────────────────────────────────────────────────────
        "/api/openapi.json": {
            "get": {
                "tags": ["Docs"],
                "summary": "OpenAPI 3.1 specification",
                "description": "This document. Public — no authentication required.",
                "operationId": "openapiJson",
                "responses": {
                    "200": { "description": "OpenAPI 3.1 document", "content": { "application/json": { "schema": { "type": "object" } } } }
                }
            }
        },
    })
}

// ── Local paths (the `x-oz-scope: "local"` surface, ADR-87 D3) ──

/// Path items served ONLY by the desktop local API. Merged into
/// [`super::local_spec`] and nowhere else: the base document (and
/// therefore the cloud server's merged document) must not contain
/// them, matching the router, which registers these routes only on
/// the single-tenant mount. `super::LOCAL_ONLY_OPERATIONS` is the
/// census list of exactly this set.
pub(super) fn build_local_paths() -> Value {
    json!({
        "/api/v1/reports/daily": {
            "get": {
                "tags": ["Reports"],
                "summary": "Daily summary (local API only)",
                "description": "Local-only (`x-oz-scope: \"local\"`): served by the desktop app's loopback local API, absent from the cloud server (404 there). Returns store-local daily revenue plus the whole-range payment-method breakdown in a `DailySummaryResponse` envelope. Requires the `reports:view` read-tier permission (non-PII aggregates; the `dashboard` and `audit` presets carry it). `from` and `to` are both required store-local calendar dates (YYYY-MM-DD), inclusive, spanning at most 366 days; missing, malformed, non-calendar, inverted, or over-cap ranges answer 400. Days bucket by the primary location's fixed UTC offset, reported as `utc_offset` (`±HH:MM`, the offset actually applied). `days` carries activity days only — one row per (day, currency) with completed sales and/or refunds, date ascending; a refund-only day appears with zero sales and negative `net_revenue_minor` (refunds attribute to the refund's own day), and a day with neither has no row. `payment_methods` decomposes split-tender sales per rail from their payment legs, so the rows sum to completed revenue and `split` appears only for a marker sale whose legs are missing.",
                "operationId": "getDailySummary",
                "security": [{ "bearerAuth": [] }],
                "parameters": [
                    { "name": "from", "in": "query", "required": true, "schema": { "type": "string", "format": "date" }, "description": "Inclusive store-local start date, YYYY-MM-DD" },
                    { "name": "to", "in": "query", "required": true, "schema": { "type": "string", "format": "date" }, "description": "Inclusive store-local end date, YYYY-MM-DD; the range may span at most 366 days inclusive" }
                ],
                "responses": {
                    "200": { "description": "Daily summary envelope (days and payment_methods may be empty; from, to and utc_offset are always present)", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/DailySummaryResponse" } } } },
                    "400": { "description": "Missing, empty, malformed or non-calendar from/to, an inverted range, or a range over the 366-day inclusive cap", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "401": { "description": "Missing or invalid JWT", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" } } } },
                    "403": { "description": "Token lacks the `reports:view` read-tier permission", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/ErrorResponse" }, "example": { "error": "insufficient_scope" } } } }
                }
            }
        }
    })
}
