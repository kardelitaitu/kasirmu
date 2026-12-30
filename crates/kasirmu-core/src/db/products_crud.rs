//! Product CRUD - list/get/create/update/delete.
//!
//! Key functions: `list_products` (plus store/warehouse/location
//! scopes), `get_product`, barcode lookup with details, `create_product`
//! (idempotent-with-payload-compare for sync replay) and
//! `create_product_with_attributes`, `update_product` (version CAS),
//! `update_product_attributes`, `set_product_track_serial`,
//! `delete_product`.
//!
//! Invariants: SKU uniqueness per tenant; money fields are i64 minor
//! units; writes run inside transactions; version CAS returns Conflict.
use super::products_capture::{
    capture_initial_stock_in_tx, capture_product_attributes_in_tx, capture_product_deleted_in_tx,
    capture_product_update_in_tx, normalise_barcode, product_id_for_sku,
    read_product_attribute_pre_image, read_product_pre_image,
};
use super::*;
use rusqlite::{Transaction, TransactionBehavior, params};

use crate::downgrade::QuotaDimension;
use crate::subscription::SubscriptionTier;

// ── Product CRUD ─────────────────────────────────────────────────────

/// SQLite extended result code for a foreign-key violation
/// (`SQLITE_CONSTRAINT_FOREIGNKEY`). Spelled out rather than imported so the
/// check reads the same in every crate that needs it (CATFK-01).
const SQLITE_CONSTRAINT_FOREIGNKEY: i32 = 787;

/// SQLite extended result code for a UNIQUE violation
/// (`SQLITE_CONSTRAINT_UNIQUE`). The update path maps a duplicate barcode to
/// the same `Conflict { entity: "product", field: "sku or barcode" }` the
/// create path already returns (COR-UPDATE-BARCODE-CONFLICT-01).
const SQLITE_CONSTRAINT_UNIQUE: i32 = 2067;
impl Store<'_> {
    /// List all products, ordered by name, with category and stock.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_products(&self) -> Result<Vec<ProductWithDetails>, CoreError> {
        self.list_products_page(-1, 0)
    }

    /// List one page of products, ordered by name.
    ///
    /// `limit` is a SQL `LIMIT` (a negative value means "no limit") and
    /// `offset` skips that many rows. Bounds are validated at the CLI
    /// boundary; this method passes them to SQLite unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_products_bounded(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ProductWithDetails>, CoreError> {
        self.list_products_page(limit, offset)
    }

    /// Shared product page query; `limit < 0` means every row.
    fn list_products_page(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<ProductWithDetails>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.sku, p.name, p.price_minor, p.currency,
                     p.category_id, p.barcode, p.created_at, p.updated_at, p.price_updated_at,
                     p.track_serial, p.product_type, p.version,
                     p.cost_minor, p.brand, p.rack_location, p.notes, p.unit,
                     p.is_active, p.default_supplier_id, p.popularity_score,
                     p.image_hash,
                     c.name AS category_name,
                     COALESCE((SELECT SUM(ss.qty) FROM stock_summary ss WHERE ss.item_id = p.id), i.qty) AS stock_qty
             FROM products p
             LEFT JOIN categories c ON p.category_id = c.id
             LEFT JOIN inventory i ON p.id = i.product_id
             ORDER BY p.name
             LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(params![limit, offset], row_to_product_with_details)?;
        let mut products = rows
            .map(|r| exact_stored_product(r?))
            .collect::<Result<Vec<_>, _>>()?;
        self.attach_images(&mut products)?;
        self.attach_recipe_stock(&mut products)?;
        Ok(products)
    }

    /// List products visible to one store (soft-scoping layer, migration
    /// 069/117), ordered by name, with category and stock.
    ///
    /// A store sees the shared global catalog (`store_id IS NULL`) plus its
    /// own tagged rows — never another store's rows. In the per-store
    /// database model every row is NULL, so this degenerates to the global
    /// catalog; it is the enforcement surface for shared/cloud databases
    /// where `store_id` is the soft-scoping column. The strict
    /// `store_id = ?1` predicate would return nothing there (all rows are
    /// NULL), which is why the NULL arm is included.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_products_for_store(
        &self,
        store_id: &str,
    ) -> Result<Vec<ProductWithDetails>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.sku, p.name, p.price_minor, p.currency,
                     p.category_id, p.barcode, p.created_at, p.updated_at, p.price_updated_at,
                     p.track_serial, p.product_type, p.version,
                     p.cost_minor, p.brand, p.rack_location, p.notes, p.unit,
                     p.is_active, p.default_supplier_id, p.popularity_score,
                     p.image_hash,
                     c.name AS category_name,
                     COALESCE((SELECT SUM(ss.qty) FROM stock_summary ss WHERE ss.item_id = p.id), i.qty) AS stock_qty
             FROM products p
             LEFT JOIN categories c ON p.category_id = c.id
             LEFT JOIN inventory i ON p.id = i.product_id
             WHERE p.store_id IS NULL OR p.store_id = ?1
             ORDER BY p.name",
        )?;
        let rows = stmt.query_map(params![store_id], row_to_product_with_details)?;
        let mut products = rows
            .map(|r| exact_stored_product(r?))
            .collect::<Result<Vec<_>, _>>()?;
        self.attach_images(&mut products)?;
        self.attach_recipe_stock(&mut products)?;
        Ok(products)
    }

    /// List inventory-tracked products only, ordered by name, with category
    /// and stock. Excludes service-type products (e.g. "car wash") that have
    /// no physical stock. Used by the warehouse/inventory workspace.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_warehouse_products(&self) -> Result<Vec<ProductWithDetails>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.sku, p.name, p.price_minor, p.currency,
                     p.category_id, p.barcode, p.created_at, p.updated_at, p.price_updated_at,
                     p.track_serial, p.product_type, p.version,
                     p.cost_minor, p.brand, p.rack_location, p.notes, p.unit,
                     p.is_active, p.default_supplier_id, p.popularity_score,
                     p.image_hash,
                     c.name AS category_name,
                     COALESCE((SELECT SUM(ss.qty) FROM stock_summary ss WHERE ss.item_id = p.id), i.qty) AS stock_qty
             FROM products p
             LEFT JOIN categories c ON p.category_id = c.id
             LEFT JOIN inventory i ON p.id = i.product_id
             WHERE p.product_type = 'retail'
             ORDER BY p.name",
        )?;
        let rows = stmt.query_map([], row_to_product_with_details)?;
        let mut products = rows
            .map(|r| exact_stored_product(r?))
            .collect::<Result<Vec<_>, _>>()?;
        self.attach_images(&mut products)?;
        Ok(products)
    }

    /// List inventory-tracked products with stock at a specific location.
    ///
    /// Like [`list_warehouse_products`](Self::list_warehouse_products) but reads `stock_summary.qty` for
    /// the given `location_id` instead of summing across all locations.
    /// Returns 0 for products with no stock row at this location.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn list_warehouse_products_at_location(
        &self,
        location_id: &str,
    ) -> Result<Vec<ProductWithDetails>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.sku, p.name, p.price_minor, p.currency,
                     p.category_id, p.barcode, p.created_at, p.updated_at, p.price_updated_at,
                     p.track_serial, p.product_type, p.version,
                     p.cost_minor, p.brand, p.rack_location, p.notes, p.unit,
                     p.is_active, p.default_supplier_id, p.popularity_score,
                     p.image_hash,
                     c.name AS category_name,
                     COALESCE((SELECT ss.qty FROM stock_summary ss WHERE ss.item_id = p.id AND ss.location_id = ?1), 0) AS stock_qty
             FROM products p
             LEFT JOIN categories c ON p.category_id = c.id
             WHERE p.product_type = 'retail'
             ORDER BY p.name",
        )?;
        let rows = stmt.query_map(params![location_id], row_to_product_with_details)?;
        rows.map(|r| exact_stored_product(r?)).collect()
    }

    /// Look up a single product by SKU, including category and stock.
    ///
    /// Checks the cache first; on cache miss, queries the database and
    /// populates the cache.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_product(&self, sku: &str) -> Result<Option<ProductWithDetails>, CoreError> {
        if let Some(cache) = &self.cache
            && let Some(product) = cache.get_product(sku)
        {
            return Ok(Some(product));
        }

        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.sku, p.name, p.price_minor, p.currency,
                     p.category_id, p.barcode, p.created_at, p.updated_at, p.price_updated_at,
                     p.track_serial, p.product_type, p.version,
                     p.cost_minor, p.brand, p.rack_location, p.notes, p.unit,
                     p.is_active, p.default_supplier_id, p.popularity_score,
                     p.image_hash,
                     c.name AS category_name,
                     COALESCE((SELECT SUM(ss.qty) FROM stock_summary ss WHERE ss.item_id = p.id), i.qty) AS stock_qty
             FROM products p
             LEFT JOIN categories c ON p.category_id = c.id
             LEFT JOIN inventory i ON p.id = i.product_id
             WHERE p.sku = ?1",
        )?;
        let result = stmt.query_row(params![sku], row_to_product_with_details);
        let mut product = match result {
            Ok(p) => Some(exact_stored_product(p)?),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(e) => return Err(e.into()),
        };

        // Attach the product's image assignments (spec 0046b §3.4) and recipe stock (Track 3).
        if let Some(p) = &mut product {
            self.attach_images(std::slice::from_mut(p))?;
            self.attach_recipe_stock(std::slice::from_mut(p))?;
        }

        if let (Some(cache), Some(p)) = (&self.cache, &product) {
            cache.set_product(sku, p);
        }

        Ok(product)
    }

    /// Look up a single product by barcode, including category and stock.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn lookup_product_with_details_by_barcode(
        &self,
        barcode: &str,
    ) -> Result<Option<ProductWithDetails>, CoreError> {
        if barcode.trim().is_empty() {
            return Ok(None);
        }
        let mut stmt = self.conn.prepare(
            "SELECT p.id, p.sku, p.name, p.price_minor, p.currency,
                     p.category_id, p.barcode, p.created_at, p.updated_at, p.price_updated_at,
                     p.track_serial, p.product_type, p.version,
                     p.cost_minor, p.brand, p.rack_location, p.notes, p.unit,
                     p.is_active, p.default_supplier_id, p.popularity_score,
                     p.image_hash,
                     c.name AS category_name,
                     COALESCE((SELECT SUM(ss.qty) FROM stock_summary ss WHERE ss.item_id = p.id), i.qty) AS stock_qty
             FROM products p
             LEFT JOIN categories c ON p.category_id = c.id
             LEFT JOIN inventory i ON p.id = i.product_id
             WHERE p.barcode = ?1",
        )?;
        let result = stmt.query_row(params![barcode.trim()], row_to_product_with_details);
        let mut product = match result {
            Ok(p) => Some(exact_stored_product(p)?),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(e) => return Err(e.into()),
        };
        if let Some(p) = &mut product {
            self.attach_images(std::slice::from_mut(p))?;
            self.attach_recipe_stock(std::slice::from_mut(p))?;
        }
        Ok(product)
    }

    /// Enforce the subscription tier's product/menu-item limit before
    /// creating a product (subscription-tiers.md §Numeric Limits —
    /// Free 200 / Plus 500 / Pro 1,000 / Premium 10,000 / Enterprise
    /// unlimited). The count runs against the products table of the
    /// database this [`Store`] wraps (per-location catalog).
    ///
    /// When the tier's `max_products()` cap is reached, returns
    /// [`QuotaError::ProductLimit`](crate::subscription::QuotaError::ProductLimit) (surfaced as
    /// `SubscriptionLimitExceeded`, which the UI maps to an upgrade CTA).
    /// Unlimited tiers (`None`) pass.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::SubscriptionLimitExceeded`] when the tier's
    /// product cap would be exceeded, and [`CoreError::Db`] if a database
    /// query fails.
    pub fn enforce_product_quota(&self, tier: &SubscriptionTier) -> Result<(), CoreError> {
        // W4-S1: decision centralized in `quota_gate`; same limit source
        // (`max_products`), same products count (`count_products`), same
        // `ProductLimit` error.
        self.enforce_creation_quota(QuotaDimension::Products, tier)
    }

    /// Insert a new product and optionally an inventory row.
    /// `product_type` defaults to `"retail"` when `None`.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::create_product_with_attributes`]:
    /// [`CoreError::Validation`] for invalid input, [`CoreError::Conflict`]
    /// for a duplicate SKU or barcode,
    /// [`CoreError::SubscriptionLimitExceeded`] when an armed product
    /// quota cap is exceeded, and [`CoreError::Db`] on database failure.
    #[allow(clippy::too_many_arguments)]
    pub fn create_product(
        &self,
        sku: &str,
        name: &str,
        price: Money,
        category_id: Option<&str>,
        barcode: Option<&str>,
        initial_stock: i64,
        product_type: Option<&str>,
    ) -> Result<Product, CoreError> {
        self.create_product_with_attributes(
            sku,
            name,
            price,
            category_id,
            barcode,
            initial_stock,
            product_type,
            &CreateProductAttributes::default(),
        )
    }

    /// Create a product with the ADR #36 attributes.
    ///
    /// [`Store::create_product`] delegates here with default attributes so the
    /// ~100 legacy call sites are untouched.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if the SKU or name is empty or
    /// overlong, the price or initial stock is negative, the currency bytes
    /// are not valid UTF-8, or `category_id` names no existing category;
    /// [`CoreError::Conflict`] if the SKU or barcode is already taken;
    /// [`CoreError::SubscriptionLimitExceeded`] if an armed product quota
    /// cap is exceeded; and [`CoreError::Db`] on database failure.
    #[allow(clippy::too_many_arguments)]
    pub fn create_product_with_attributes(
        &self,
        sku: &str,
        name: &str,
        price: Money,
        category_id: Option<&str>,
        barcode: Option<&str>,
        initial_stock: i64,
        product_type: Option<&str>,
        attrs: &CreateProductAttributes,
    ) -> Result<Product, CoreError> {
        // ADR-89 section 9: the originator door. Positive opening
        // stock announces `stock.changed` (there is no
        // `product.created` webhook in v1.1).
        self.create_product_with_attributes_origin(
            sku,
            name,
            price,
            category_id,
            barcode,
            initial_stock,
            product_type,
            attrs,
            true,
        )
    }

    /// [`Self::create_product`] for a sync applier: identical write,
    /// but capture-suppressed (ADR-89 section 9) — a product created
    /// on another terminal must not re-announce its opening stock
    /// from this one. The atomic applier already has its own
    /// suppressed door (`create_product_if_absent_with_tx`); this is
    /// the legacy dispatcher's.
    #[allow(clippy::too_many_arguments)]
    pub fn create_product_suppressed(
        &self,
        sku: &str,
        name: &str,
        price: Money,
        category_id: Option<&str>,
        barcode: Option<&str>,
        initial_stock: i64,
        product_type: Option<&str>,
    ) -> Result<Product, CoreError> {
        self.create_product_with_attributes_origin(
            sku,
            name,
            price,
            category_id,
            barcode,
            initial_stock,
            product_type,
            &CreateProductAttributes::default(),
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn create_product_with_attributes_origin(
        &self,
        sku: &str,
        name: &str,
        price: Money,
        category_id: Option<&str>,
        barcode: Option<&str>,
        initial_stock: i64,
        product_type: Option<&str>,
        attrs: &CreateProductAttributes,
        capture_initial_stock: bool,
    ) -> Result<Product, CoreError> {
        if sku.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "sku",
                message: "SKU must not be empty".into(),
            });
        }
        if sku.chars().count() > 50 {
            return Err(CoreError::Validation {
                field: "sku",
                message: format!(
                    "SKU must not exceed 50 characters, got {}",
                    sku.chars().count()
                ),
            });
        }
        if name.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "name",
                message: "name must not be empty".into(),
            });
        }
        if name.chars().count() > 255 {
            return Err(CoreError::Validation {
                field: "name",
                message: format!(
                    "name must not exceed 255 characters, got {}",
                    name.chars().count()
                ),
            });
        }
        if price.minor_units < 0 {
            return Err(CoreError::Validation {
                field: "price",
                message: "price must be ≥ 0".into(),
            });
        }
        // MONEY-BOUNDS: ceiling as well as sign — a crafted catalog price
        // at i64::MAX poisons every later qty multiplication and report.
        if !price.within_ceiling() {
            return Err(CoreError::Validation {
                field: "price",
                message: format!(
                    "price {} exceeds the maximum of {} minor units",
                    price.minor_units,
                    foundation::money::MAX_MINOR_UNITS
                ),
            });
        }
        if initial_stock < 0 {
            return Err(CoreError::Validation {
                field: "initial_stock",
                message: "initial_stock must be ≥ 0".into(),
            });
        }
        // COST-SIGN-01: `cost_minor` had no guard on either door and the column has
        // no CHECK (`20260813_init.sql:452`, rebuilt by `20261020_product_type_check.sql`),
        // so a negative cost was persisted and then FROZEN into
        // `sale_lines.cost_minor` at checkout — the value COGS and profit read.
        // `price` and `initial_stock` are validated right here; cost is the same
        // kind of money field and was the one that got missed.
        if attrs.cost_minor < 0 {
            return Err(CoreError::Validation {
                field: "cost_minor",
                message: format!("cost must be non-negative, got {}", attrs.cost_minor),
            });
        }

        let product_type = product_type.unwrap_or("retail");
        let id = uuid::Uuid::now_v7().to_string();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let cur_str = std::str::from_utf8(&price.currency.0)
            .map_err(|e| CoreError::Validation {
                field: "currency",
                message: format!("invalid UTF-8 in currency bytes: {e}"),
            })?
            .to_owned();

        // MSL-45: bind what the API reports, so a blank value cannot occupy the
        // UNIQUE barcode slot while reading back as absent.
        let barcode = normalise_barcode(barcode);

        let tx = self.conn.unchecked_transaction()?;

        let result = tx.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at, price_updated_at, track_serial, product_type, version, cost_minor, brand, rack_location, notes, unit, is_active, default_supplier_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 1, ?13, ?14, ?15, ?16, ?17, ?18, ?19)",
            params![id, sku.trim(), name.trim(), price.minor_units, cur_str, category_id,
                barcode, now, now, now, 0i32, product_type, attrs.cost_minor, attrs.brand,
                attrs.rack_location, attrs.notes, attrs.unit, i64::from(attrs.is_active),
                attrs.default_supplier_id],
        );

        match result {
            // CATFK-01: `category_id` is `REFERENCES categories(id)` and
            // `foreign_keys` is ON on every connection path, so a category
            // deleted in another session fails this INSERT with
            // SQLITE_CONSTRAINT_FOREIGNKEY. Mapping EVERY constraint
            // violation to a SKU/barcode conflict told the caller the wrong
            // thing entirely -- the CUST-11 shape, in a second table.
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation
                    && e.extended_code.get() == SQLITE_CONSTRAINT_FOREIGNKEY =>
            {
                return Err(CoreError::Validation {
                    field: "category_id",
                    message: "no category exists with that id".into(),
                });
            }
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                return Err(CoreError::Conflict {
                    entity: "product",
                    field: "sku or barcode",
                });
            }
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }

        // W4-S4: authoritative in-tx quota re-check. The row above is visible
        // to this same connection inside the transaction, so `current >
        // limit` is exactly the legacy `pre-insert current >= limit`
        // predicate — and the write lock is already held, which is what
        // closes the TOCTOU the pre-tx fast-path gate cannot (under WAL a
        // pre-insert count would read only its snapshot). The tier is the one
        // the caller's pre-tx gate armed on this Store — a core-side
        // re-resolution could diverge (desktop dev Free→Premium shim).
        let tier = self.take_armed_quota(QuotaDimension::Products);
        if let Some(limit) = tier
            .as_ref()
            .and_then(|t| QuotaDimension::Products.limit_for(t))
        {
            let current: i64 = tx.query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))?;
            if current > limit {
                // Rollback belongs to whoever opened the transaction (sync applier or wrapper).
                return Err(crate::subscription::QuotaError::ProductLimit {
                    tier: tier.as_ref().map(|t| t.name().into()).unwrap_or_default(),
                    limit,
                    current: current - 1,
                }
                .into());
            }
        }

        // Parse product type using the canonical helper.
        let parsed_pt = crate::ProductType::parse_stored_or_default(
            Some(product_type),
            sku.trim(),
            "Store::create_product_with_attributes",
        );

        // Physical inventory-tracked products (retail) always get an initial stock row,
        // even when initial_stock == 0, so stock_summary has an authoritative ledger row
        // and stock_qty returns 0 rather than NULL.
        // Untracked products (restaurant, service) never get inventory rows.
        if parsed_pt.tracks_inventory() {
            tx.execute(
                "INSERT INTO inventory (product_id, qty, updated_at) VALUES (?1, ?2, ?3)",
                params![id, initial_stock, now],
            )?;
            // ADR #6: Record initial stock in the delta ledger.
            let movement_id = uuid::Uuid::now_v7().to_string();
            tx.execute(
                "INSERT INTO stock_movements (id, item_id, delta, reason,
                                              source_terminal_id, source_user_id, created_at)
                 VALUES (?1, ?2, ?3, 'initial-stock', NULL, NULL, ?4)",
                params![movement_id, id, initial_stock, now],
            )?;
            upsert_stock_summary_in_tx(
                &tx,
                &id,
                crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
                initial_stock,
                &now,
            )?;
            capture_initial_stock_in_tx(
                &tx,
                &id,
                sku.trim(),
                initial_stock,
                capture_initial_stock,
            )?;
        }

        // Audit log entry (P1.2).
        let audit = crate::AuditEntry::new(
            "system",
            "product.create",
            Some("product"),
            Some(sku.trim()),
            Some(
                serde_json::json!({
                    "id": id,
                    "sku": sku.trim(),
                    "name": name.trim(),
                    "price_minor": price.minor_units,
                    "category_id": category_id,
                    "initial_stock": initial_stock,
                    "product_type": product_type,
                })
                .to_string(),
            ),
            "success",
        );
        Self::log_audit_in_tx(&tx, &audit)?;

        tx.commit()?;

        if let Some(cache) = &self.cache {
            cache.invalidate_product(sku.trim());
        }

        Ok(Product {
            id,
            sku: Sku::new(sku.trim()),
            name: name.trim().to_owned(),
            price,
            category_id: category_id.map(std::borrow::ToOwned::to_owned),
            barcode: barcode.and_then(|s| foundation::Barcode::new(s).ok()),
            created_at: now.clone(),
            updated_at: now.clone(),
            price_updated_at: now,
            track_serial: false,
            product_type: parsed_pt,
            version: 1,
            cost_minor: attrs.cost_minor,
            brand: attrs.brand.clone(),
            rack_location: attrs.rack_location.clone(),
            notes: attrs.notes.clone(),
            unit: attrs.unit.clone(),
            is_active: attrs.is_active,
            default_supplier_id: attrs.default_supplier_id.clone(),
            image_hash: None,
        })
    }

    /// Apply ADR #36 attribute changes to a product identified by SKU.
    ///
    /// PATCH semantics (see [`UpdateProductAttributes`]). Records an edit
    /// activity event and refreshes the popularity score in the same
    /// transaction (ADR #37 D2/D3). Returns [`CoreError::NotFound`] when the
    /// SKU does not exist and no-op when the patch is empty.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no product has `sku`, and
    /// [`CoreError::Db`] on database failure. An empty patch is a no-op.
    pub fn update_product_attributes(
        &self,
        sku: &str,
        attrs: &UpdateProductAttributes,
    ) -> Result<(), CoreError> {
        let mut sets: Vec<String> = Vec::new();
        let mut values: Vec<Box<dyn rusqlite::ToSql>> = Vec::new();

        // Set-or-clear helper for clearable text columns.
        macro_rules! set_clearable {
            ($col:expr, $opt:expr) => {
                match &$opt {
                    Some(Some(val)) => {
                        sets.push(format!("{} = ?", $col));
                        values.push(Box::new(val.clone()));
                    }
                    Some(None) => sets.push(format!("{} = NULL", $col)),
                    None => {}
                }
            };
        }

        if let Some(cost) = attrs.cost_minor {
            // COST-SIGN-01: the same rule as the create door. This is the door the
            // product form saves through, so it is the one an operator edits.
            if cost < 0 {
                return Err(CoreError::Validation {
                    field: "cost_minor",
                    message: format!("cost must be non-negative, got {cost}"),
                });
            }
            sets.push("cost_minor = ?".into());
            values.push(Box::new(cost));
        }
        set_clearable!("brand", attrs.brand);
        set_clearable!("rack_location", attrs.rack_location);
        set_clearable!("notes", attrs.notes);
        set_clearable!("unit", attrs.unit);
        set_clearable!("default_supplier_id", attrs.default_supplier_id);
        if let Some(active) = attrs.is_active {
            sets.push("is_active = ?".into());
            values.push(Box::new(i64::from(active)));
        }

        if sets.is_empty() {
            return Ok(());
        }

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        // ADR-89 section 9: Immediate so the pre-read below, the
        // UPDATE and the capture are one unit — the diff must
        // describe the row this call actually replaced.
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let pre = read_product_attribute_pre_image(&tx, sku)?;

        sets.push("updated_at = ?".into());
        values.push(Box::new(now.clone()));
        let sql = format!("UPDATE products SET {} WHERE sku = ?", sets.join(", "));
        values.push(Box::new(sku.to_string()));

        let rows = tx.execute(&sql, rusqlite::params_from_iter(values))?;
        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "product",
                id: sku.to_owned(),
            });
        }

        // ADR #37 D2: every product update is an edit signal.
        tx.execute(
            "INSERT INTO product_activity (id, sku, event_type) VALUES (?1, ?2, 'edit')",
            params![crate::new_id(), sku],
        )?;

        // Audit log entry (P1.2).
        let audit = crate::AuditEntry::new(
            "system",
            "product.update",
            Some("product"),
            Some(sku),
            Some(
                serde_json::json!({
                    "sku": sku,
                    "updated_fields": sets,
                })
                .to_string(),
            ),
            "success",
        );
        Self::log_audit_in_tx(&tx, &audit)?;

        capture_product_attributes_in_tx(&tx, sku, &pre, attrs)?;

        tx.commit()?;

        self.recompute_popularity(sku)?;
        if let Some(cache) = &self.cache {
            cache.invalidate_product(sku);
        }
        Ok(())
    }

    /// Update an existing product identified by SKU.
    ///
    /// Uses optimistic concurrency (ADR #6): when `expected_version` is
    /// `Some`, includes `version` in the WHERE clause and increments it
    /// on success. Returns [`CoreError::Conflict`] if another process
    /// modified the product concurrently. When `None`, the update is
    /// performed unconditionally (backward-compat for callers that do
    /// not track versions).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if the name is empty or overlong,
    /// the price is negative, the currency bytes are not valid UTF-8, or
    /// `category_id` names no existing category; [`CoreError::Conflict`]
    /// if `expected_version` does not match the stored version;
    /// [`CoreError::NotFound`] if no product has `sku`; and
    /// [`CoreError::Db`] on database failure.
    #[allow(clippy::too_many_arguments)]
    pub fn update_product(
        &self,
        sku: &str,
        name: &str,
        price: Money,
        category_id: Option<&str>,
        barcode: Option<&str>,
        product_type: Option<&str>,
        expected_version: Option<i64>,
    ) -> Result<Product, CoreError> {
        if name.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "name",
                message: "name must not be empty".into(),
            });
        }
        // COR-12: the SAME 255-char ceiling `create_product_with_attributes`
        // applies, and the one every sibling module already applies on both
        // doors (customers, suppliers, staff, promotions). Without it the
        // create path refused a long name that the update path then accepted,
        // so the rule held only on the way in. The column is plain TEXT with no
        // CHECK, so this guard is the whole rule.
        // COR-12: the SAME 255-char ceiling `create_product_with_attributes`
        // applies, and the one every sibling module already applies on both
        // doors (customers, suppliers, staff, promotions). Without it the
        // create path refused a long name that the update path then accepted,
        // so the rule held only on the way in. The column is plain TEXT with no
        // CHECK, so this guard is the whole rule.
        if name.chars().count() > 255 {
            return Err(CoreError::Validation {
                field: "name",
                message: format!(
                    "name must not exceed 255 characters, got {}",
                    name.chars().count()
                ),
            });
        }
        if price.minor_units < 0 {
            return Err(CoreError::Validation {
                field: "price",
                message: "price must be ≥ 0".into(),
            });
        }
        // MONEY-BOUNDS: ceiling as well as sign — a crafted catalog price
        // at i64::MAX poisons every later qty multiplication and report.
        if !price.within_ceiling() {
            return Err(CoreError::Validation {
                field: "price",
                message: format!(
                    "price {} exceeds the maximum of {} minor units",
                    price.minor_units,
                    foundation::money::MAX_MINOR_UNITS
                ),
            });
        }

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let cur_str = std::str::from_utf8(&price.currency.0)
            .map_err(|e| CoreError::Validation {
                field: "currency",
                message: format!("invalid UTF-8 in currency bytes: {e}"),
            })?
            .to_owned();

        // C18 (slice P1.8): the CAS predicate, the UPDATE and the zero-row
        // diagnosis are ONE unit. Before this, the UPDATE was a bare
        // autocommit statement and the "conflict or not-found?" read ran on a
        // different snapshot, so the error the caller got could describe a row
        // state that no longer existed. `BEGIN IMMEDIATE` takes the write lock
        // before the UPDATE runs, so a competing writer cannot land inside the
        // window, and the row left behind is always one caller's intent in
        // full — never a blend of two.
        let tx = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;

        // CLI-PRODUCT-TYPE-SWITCH-STOCK-01: the UPDATE below changed only
        // `product_type`, leaving the stock tables in whatever shape the old
        // type required. A retail product switched to service/restaurant kept
        // its inventory/stock_summary/stock_movements rows — `product get`
        // still printed `Stock: 5` for a service item, and a zero-stock retail
        // row made `is_in_stock()` read "sold out" for something that is
        // orderable by default once untracked. A service/restaurant product
        // switched to retail got no authoritative zero-stock row at all
        // (`stock_qty = None`), breaking the rule `create_product` states: a
        // retail product always has a stock row, even at zero. Read the
        // current type and id inside the same transaction so the check, the
        // UPDATE and the row moves are one unit.
        // ADR-89 section 9: the pre-image for the `changed_fields`
        // diff, read inside the same Immediate transaction.
        let pre = read_product_pre_image(&tx, sku)?;
        let product_id = pre.product_id.clone();
        let current_type = crate::ProductType::parse_stored_or_default(
            Some(pre.product_type.as_str()),
            sku,
            "Store::update_product:current_type",
        );
        let new_type = match product_type {
            Some(raw) => crate::ProductType::parse_stored_or_default(
                Some(raw),
                sku,
                "Store::update_product:new_type",
            ),
            None => current_type,
        };

        // MSL-45: same normalisation as the create path (see `normalise_barcode`),
        // so an update cannot install the blank value the create path now refuses
        // to leave behind.
        let barcode = normalise_barcode(barcode);

        // One statement, not two mutually exclusive arms: a NULL
        // `expected_version` disables the CAS predicate, a value turns it into
        // `version = ?9`. Same semantics, one SQL path to keep atomic.
        // CATFK-01: the UPDATE writes `category_id` too, so an edit that
        // points at a category deleted in another session fails with
        // SQLITE_CONSTRAINT_FOREIGNKEY. Left on the `?`, that surfaced as a
        // raw `Db("FOREIGN KEY constraint failed")` -- a storage fault for a
        // stale form value, in the same shape the create arm had.
        let rows = match tx.execute(
            "UPDATE products
             SET name = ?1, price_minor = ?2, currency = ?3,
                 category_id = ?4, barcode = ?5, updated_at = ?6,
                 product_type = COALESCE(?7, product_type),
                 price_updated_at = CASE WHEN price_minor <> ?2 OR currency <> ?3 THEN ?6 ELSE price_updated_at END,
                 version = version + 1
             WHERE sku = ?8 AND (?9 IS NULL OR version = ?9)",
            params![
                name.trim(),
                price.minor_units,
                cur_str,
                category_id,
                barcode,
                now,
                product_type,
                sku,
                expected_version,
            ],
        ) {
            Ok(rows) => rows,
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation
                    && e.extended_code.get() == SQLITE_CONSTRAINT_FOREIGNKEY =>
            {
                // Rollback belongs to whoever opened the transaction (sync applier or wrapper).
                return Err(CoreError::Validation {
                    field: "category_id",
                    message: "no category exists with that id".into(),
                });
            }
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation
                    && e.extended_code.get() == SQLITE_CONSTRAINT_UNIQUE =>
            {
                // Rollback belongs to whoever opened the transaction (sync applier or wrapper).
                return Err(CoreError::Conflict {
                    entity: "product",
                    field: "sku or barcode",
                });
            }
            Err(e) => return Err(e.into()),
        };
        if rows == 0 {
            // Nothing was written on this path — both arms are the single
            // UPDATE above — so the rollback only releases the write lock now
            // instead of at drop.
            if expected_version.is_some() {
                let exists: bool = tx.query_row(
                    "SELECT COUNT(*) > 0 FROM products WHERE sku = ?1",
                    params![sku],
                    |r| r.get(0),
                )?;
                if exists {
                    // Rollback belongs to whoever opened the transaction (sync applier or wrapper).
                    return Err(CoreError::Conflict {
                        entity: "product",
                        field: "version",
                    });
                }
            }
            // Rollback belongs to whoever opened the transaction (sync applier or wrapper).
            return Err(CoreError::NotFound {
                entity: "product",
                id: sku.to_owned(),
            });
        }

        // The read-back belongs inside the transaction too: outside it, a
        // competing writer could land between the UPDATE and this SELECT and
        // the caller would be handed a row this call did not write. Inside,
        // the returned `Product` is provably the one committed above.
        let product = {
            let mut stmt = tx.prepare(
                "SELECT id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at, price_updated_at, track_serial, product_type, version, cost_minor, brand, rack_location, notes, unit, is_active, default_supplier_id, popularity_score, image_hash
                 FROM products WHERE sku = ?1",
            )?;
            exact_stored_product(stmt.query_row(params![sku], row_to_product)?)?
        };

        // CLI-PRODUCT-TYPE-SWITCH-STOCK-01: reconcile stock rows with the new
        // type, in the SAME transaction as the UPDATE.
        if current_type != new_type {
            let old_tracks = current_type.tracks_inventory();
            let new_tracks = new_type.tracks_inventory();
            if old_tracks && !new_tracks {
                // The product's finished-goods stock is about to become
                // untracked: any non-zero quantity would be frozen and
                // invisible to the sale deduction path, so refuse instead of
                // silently stranding units. Zero stock is the clean case:
                // move the movements to the archive and drop the live rows,
                // mirroring what `create_product` never creates for an
                // untracked type.
                // Held quantity: stock_summary is the authoritative
                // per-location aggregate; inventory.qty is the legacy
                // single-location fallback for a ledger-less row.
                let held: i64 = tx.query_row(
                    "SELECT COALESCE( \
                         (SELECT SUM(qty) FROM stock_summary WHERE item_id = ?1), \
                         (SELECT qty FROM inventory WHERE product_id = ?1), \
                         0)",
                    params![product_id],
                    |r| r.get(0),
                )?;
                if held != 0 {
                    // Rollback belongs to whoever opened the transaction (sync applier or wrapper).
                    return Err(CoreError::Validation {
                        field: "product_type",
                        message: format!(
                            "cannot switch {sku} from '{}' to '{}' while it holds {held} \
                             unit(s) of finished-goods stock: a non-stock product type does \
                             not deduct or display stock. Adjust the stock to 0 first \
                             (e.g. inventory adjust {sku} {}) — nothing was changed.",
                            current_type.as_str(),
                            new_type.as_str(),
                            -held
                        ),
                    });
                }
                tx.execute(
                    "INSERT OR IGNORE INTO stock_movements_archive
                         (id, item_id, delta, reason, source_terminal_id, source_user_id,
                          store_id, created_at, location_id, inventory_transaction_id)
                     SELECT id, item_id, delta, reason, source_terminal_id, source_user_id,
                            store_id, created_at, location_id, inventory_transaction_id
                       FROM stock_movements
                      WHERE item_id = ?1",
                    params![product_id],
                )?;
                tx.execute(
                    "DELETE FROM stock_movements WHERE item_id = ?1",
                    params![product_id],
                )?;
                tx.execute(
                    "DELETE FROM stock_summary WHERE item_id = ?1",
                    params![product_id],
                )?;
                tx.execute(
                    "DELETE FROM inventory WHERE product_id = ?1",
                    params![product_id],
                )?;
            } else if !old_tracks && new_tracks {
                // Retail always carries an authoritative stock row, even at
                // zero, exactly as `create_product` does. If a legacy row
                // survives from an older version (before the type switch was
                // refused / cleaned up), leave it alone rather than inserting
                // a zero movement that would disagree with its quantity.
                let has_rows: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM stock_summary WHERE item_id = ?1) \
                             OR EXISTS(SELECT 1 FROM inventory WHERE product_id = ?1)",
                    params![product_id],
                    |r| r.get(0),
                )?;
                if !has_rows {
                    tx.execute(
                        "INSERT INTO inventory (product_id, qty, updated_at) \
                         VALUES (?1, 0, ?2)",
                        params![product_id, now],
                    )?;
                    tx.execute(
                        "INSERT INTO stock_summary (item_id, location_id, qty, updated_at) \
                         VALUES (?1, ?2, 0, ?3)",
                        params![
                            product_id,
                            crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
                            now
                        ],
                    )?;
                    tx.execute(
                        "INSERT INTO stock_movements (id, item_id, delta, reason, \
                                                      source_terminal_id, source_user_id, created_at) \
                         VALUES (?1, ?2, 0, 'initial-stock', NULL, NULL, ?3)",
                        params![uuid::Uuid::now_v7().to_string(), product_id, now],
                    )?;
                }
            }
        }

        // Audit log entry (P1.2).
        let audit = crate::AuditEntry::new(
            "system",
            "product.update",
            Some("product"),
            Some(sku),
            Some(
                serde_json::json!({
                    "sku": sku,
                    "name": product.name,
                    "price_minor": product.price.minor_units,
                    "category_id": product.category_id,
                    "version": product.version,
                })
                .to_string(),
            ),
            "success",
        );
        Self::log_audit_in_tx(&tx, &audit)?;

        // ADR-89 section 9: captured last, after every refusal
        // above, inside the mutation transaction.
        capture_product_update_in_tx(
            &tx,
            sku,
            &pre,
            &product,
            &cur_str,
            category_id,
            barcode.as_deref(),
            current_type,
            new_type,
        )?;

        tx.commit()?;

        if let Some(cache) = &self.cache {
            cache.invalidate_product(sku);
        }

        Ok(product)
    }

    /// Look up a product by barcode (without enrichment).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_product_by_barcode(&self, barcode: &str) -> Result<Option<Product>, CoreError> {
        if barcode.trim().is_empty() {
            return Ok(None);
        }
        let mut stmt = self.conn.prepare(
            "SELECT id, sku, name, price_minor, currency, category_id, barcode, created_at, updated_at, price_updated_at, track_serial, product_type, version, cost_minor, brand, rack_location, notes, unit, is_active, default_supplier_id, popularity_score, image_hash
             FROM products WHERE barcode = ?1",
        )?;
        let result = stmt.query_row(params![barcode.trim()], row_to_product);
        match result {
            Ok(p) => Ok(Some(exact_stored_product(p)?)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Set the `track_serial` flag for a product identified by SKU.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no product has `sku`, and
    /// [`CoreError::Db`] on database failure.
    pub fn set_product_track_serial(&self, sku: &str, track_serial: bool) -> Result<(), CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let rows = tx.execute(
            "UPDATE products SET track_serial = ?1 WHERE sku = ?2",
            params![i64::from(track_serial), sku],
        )?;
        if rows == 0 {
            // Rollback belongs to whoever opened the transaction (sync applier or wrapper).
            return Err(CoreError::NotFound {
                entity: "product",
                id: sku.to_owned(),
            });
        }
        let audit = crate::AuditEntry::new(
            "system",
            "product.update",
            Some("product"),
            Some(sku),
            Some(serde_json::json!({ "sku": sku, "track_serial": track_serial }).to_string()),
            "success",
        );
        Self::log_audit_in_tx(&tx, &audit)?;
        tx.commit()?;

        if let Some(cache) = &self.cache {
            cache.invalidate_product(sku);
        }
        Ok(())
    }

    /// Look up the `track_serial` flag for a single SKU directly without wide joins.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_product_track_serial(&self, sku: &str) -> Result<Option<bool>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT track_serial FROM products WHERE sku = ?1")?;
        let mut rows = stmt.query(params![sku])?;
        if let Some(row) = rows.next()? {
            Ok(Some(super::super::exact_bool("track_serial", row.get(0)?)?))
        } else {
            Ok(None)
        }
    }

    /// Look up the `track_serial` flags for a batch of SKUs in batched queries.
    ///
    /// Avoids executing full multi-table joins per SKU. Batches queries in chunks of 200
    /// to stay comfortably below SQLite parameter limits (O-H08 / O-M29).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_products_track_serial_batch(
        &self,
        skus: &[String],
    ) -> Result<std::collections::HashMap<String, bool>, CoreError> {
        if skus.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let mut result = std::collections::HashMap::with_capacity(skus.len());
        for chunk in skus.chunks(200) {
            let placeholders = chunk
                .iter()
                .enumerate()
                .map(|(i, _)| format!("?{}", i + 1))
                .collect::<Vec<_>>()
                .join(",");
            let sql =
                format!("SELECT sku, track_serial FROM products WHERE sku IN ({placeholders})");
            let mut stmt = self.conn.prepare(&sql)?;
            let params = rusqlite::params_from_iter(chunk.iter().map(String::as_str));
            let mut rows = stmt.query(params)?;
            while let Some(row) = rows.next()? {
                let sku: String = row.get(0)?;
                result.insert(sku, super::super::exact_bool("track_serial", row.get(1)?)?);
            }
        }
        Ok(result)
    }

    /// Look up the category IDs for a batch of SKUs in batched queries (O-M08).
    ///
    /// Avoids executing full multi-table joins per SKU. Batches queries in chunks of 200
    /// to stay comfortably below SQLite parameter limits. Also validates `price_minor` to
    /// preserve DB error propagation on corrupted table rows.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn get_products_category_batch(
        &self,
        skus: &[&str],
    ) -> Result<std::collections::HashMap<String, Option<String>>, CoreError> {
        if skus.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let mut result = std::collections::HashMap::with_capacity(skus.len());
        for chunk in skus.chunks(200) {
            let placeholders = chunk
                .iter()
                .enumerate()
                .map(|(i, _)| format!("?{}", i + 1))
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!(
                "SELECT sku, category_id, price_minor FROM products WHERE sku IN ({placeholders})"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let params = rusqlite::params_from_iter(chunk.iter().copied());
            let mut rows = stmt.query(params)?;
            while let Some(row) = rows.next()? {
                let sku: String = row.get(0)?;
                let cat: Option<String> = row.get(1)?;
                let _price: i64 = row.get(2)?;
                result.insert(sku, cat);
            }
        }
        for sku in skus {
            result.entry((*sku).to_string()).or_insert(None);
        }
        Ok(result)
    }

    /// Delete a product by SKU.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no product has `sku`, and
    /// [`CoreError::Db`] on database failure.
    pub fn delete_product(&self, sku: &str) -> Result<(), CoreError> {
        self.delete_product_versioned(sku).map(|_| ())
    }

    /// Delete a product by SKU, returning the deleted row's version + 1.
    ///
    /// Sync producers must emit that value as the `product.deleted`
    /// payload version: at the row's own version a remote
    /// `product.updated` ties in conflict resolution and wins,
    /// resurrecting the product. The version is read inside the delete
    /// transaction, so it is the version of the row actually deleted.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::NotFound`] if no product has `sku`, and
    /// [`CoreError::Db`] on database failure.
    pub fn delete_product_versioned(&self, sku: &str) -> Result<i64, CoreError> {
        self.delete_product_versioned_origin(sku, true)
    }

    /// [`Self::delete_product_versioned`] for a sync applier:
    /// identical write, but capture-suppressed (ADR-89 section 9) —
    /// a product deleted on another terminal must not re-announce
    /// `product.deleted` from this one. The atomic applier already
    /// routes through the suppressed [`Self::delete_product_in_tx`];
    /// this is the legacy dispatcher's door.
    pub fn delete_product_suppressed(&self, sku: &str) -> Result<i64, CoreError> {
        self.delete_product_versioned_origin(sku, false)
    }

    fn delete_product_versioned_origin(&self, sku: &str, capture: bool) -> Result<i64, CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let product_id = product_id_for_sku(&tx, sku)?;
        let delete_version = self.delete_product_in_tx(&tx, sku)?;
        capture_product_deleted_in_tx(&tx, sku, product_id, delete_version, capture)?;
        tx.commit()?;

        if let Some(cache) = &self.cache {
            cache.invalidate_product(sku);
        }

        self.persist_over_quota_markers()?;
        Ok(delete_version)
    }

    /// Delete a product by SKU inside the caller's transaction.
    ///
    /// The body of [`delete_product`](Self::delete_product), split out because the
    /// sync applier already owns a transaction (SQLite has no nested `BEGIN`) and
    /// must write the deletion and the queue receipt together. Everything the
    /// wrapper does *outside* the transaction (cache invalidation, quota markers)
    /// stays with the wrapper — the applier's receipt is the durable record, and
    /// the cache is invalidated by the next read.
    pub fn delete_product_in_tx(
        &self,
        tx: &rusqlite::Transaction<'_>,
        sku: &str,
    ) -> Result<i64, CoreError> {
        // CLI-PRODUCT-DELETE-ORPHAN-LEDGER-01: `stock_movements` is the one
        // stock table whose item_id carries NO foreign key to products
        // (stock_summary/inventory both CASCADE, the append-only ledger does
        // not). A DELETE of the product therefore left its movement rows
        // behind as orphans: the ledger still summed to N for an item that no
        // longer existed, `stock-variance` reported the deleted product as a
        // permanent divergent (stored 0 vs ledger N) pair, and the sync
        // daemon's `rebuild_stock_summary()` — whose scope is every DISTINCT
        // item_id in the ledger — re-inserted stock_summary for the ghost and
        // hit the stock_summary.item_id FK, leaving the pull anchor stuck on
        // the same failing page for every later pull. Move the product's
        // movement rows to the audit archive (their purpose: the immutable
        // ledger for audit/sync) and delete them from the live table in the
        // same transaction so the ledger never outlives its product.
        let (product_id, deleted_version): (String, i64) = match tx.query_row(
            "SELECT id, version FROM products WHERE sku = ?1",
            params![sku],
            |row| Ok((row.get(0)?, row.get(1)?)),
        ) {
            Ok(pair) => pair,
            Err(rusqlite::Error::QueryReturnedNoRows) => {
                // Rollback belongs to whoever opened the transaction (sync applier or wrapper).
                return Err(CoreError::NotFound {
                    entity: "product",
                    id: sku.to_owned(),
                });
            }
            Err(e) => return Err(e.into()),
        };
        // CATFK-02 (COR-23's shape, second door). `bundle_items.sku` and
        // `product_bundles.bundle_sku` reference `products(sku)` with NO
        // ACTION, so a product that is a bundle component — or is itself a
        // bundle — cannot be deleted, and the bare DELETE below reached the
        // client as `CoreError::Db("FOREIGN KEY constraint failed")`: a storage
        // fault naming neither the product nor the bundle holding it. Customer
        // deletion already maps its FK refusal to a named `Validation`
        // (COR-23); this is the products path it was never applied to here.
        // Refused rather than auto-unbundled: silently dropping a component
        // would change what the bundle sells, and a bundle row left without its
        // product row is the ghost this module's other guards exist to prevent.
        let component_of: Vec<String> = {
            let mut stmt = tx.prepare(
                "SELECT DISTINCT b.bundle_sku
                   FROM bundle_items i
                   JOIN product_bundles b ON b.id = i.bundle_id
                  WHERE i.sku = ?1
                  ORDER BY b.bundle_sku",
            )?;
            let rows = stmt.query_map(params![sku], |row| row.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let is_bundle: Option<String> = {
            let mut stmt =
                tx.prepare("SELECT bundle_sku FROM product_bundles WHERE bundle_sku = ?1")?;
            let mut rows = stmt.query_map(params![sku], |row| row.get::<_, String>(0))?;
            rows.next().transpose()?
        };
        if !component_of.is_empty() || is_bundle.is_some() {
            let held_by = if let Some(own) = is_bundle.as_deref() {
                format!("it is the bundle {own} itself; delete that bundle first")
            } else {
                format!("it is a component of bundle(s) {}", component_of.join(", "))
            };
            return Err(CoreError::Validation {
                field: "sku",
                message: format!(
                    "product {sku} cannot be deleted: {held_by}. The bundle rows reference it, so remove it from the bundle(s) or delete the bundle first"
                ),
            });
        }
        tx.execute(
            "INSERT OR IGNORE INTO stock_movements_archive
                 (id, item_id, delta, reason, source_terminal_id, source_user_id,
                  store_id, created_at, location_id, inventory_transaction_id)
             SELECT id, item_id, delta, reason, source_terminal_id, source_user_id,
                    store_id, created_at, location_id, inventory_transaction_id
               FROM stock_movements
              WHERE item_id = ?1",
            params![product_id],
        )?;
        tx.execute(
            "DELETE FROM stock_movements WHERE item_id = ?1",
            params![product_id],
        )?;
        let rows = tx.execute("DELETE FROM products WHERE sku = ?1", params![sku])?;
        if rows == 0 {
            // Rollback belongs to whoever opened the transaction (sync applier or wrapper).
            return Err(CoreError::NotFound {
                entity: "product",
                id: sku.to_owned(),
            });
        }

        let audit = crate::AuditEntry::new(
            "system",
            "product.delete",
            Some("product"),
            Some(sku),
            Some(serde_json::json!({ "sku": sku }).to_string()),
            "success",
        );
        Self::log_audit_in_tx(tx, &audit)?;
        Ok(deleted_version.saturating_add(1))
    }

    /// Load all product images for the given product IDs and attach them
    /// to the respective `ProductWithDetails` (in place).
    pub(crate) fn attach_images(
        &self,
        products: &mut [ProductWithDetails],
    ) -> Result<(), CoreError> {
        let ids: Vec<&str> = products.iter().map(|p| p.product.id.as_str()).collect();
        if ids.is_empty() {
            return Ok(());
        }

        // O-H02: Chunk image lookups into batches of 250 to prevent SQLite variable number
        // overflow and unbounded query strings on large catalogs.
        const BATCH_SIZE: usize = 250;
        let mut by_product: std::collections::HashMap<
            String,
            Vec<crate::db::products::ProductImage>,
        > = std::collections::HashMap::new();

        for chunk in ids.chunks(BATCH_SIZE) {
            let placeholders: Vec<String> = (1..=chunk.len()).map(|i| format!("?{i}")).collect();
            let sql = format!(
                "SELECT product_id, slot, hash, position FROM product_images \
                 WHERE product_id IN ({}) ORDER BY slot ASC",
                placeholders.join(", ")
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let param_refs: Vec<&dyn rusqlite::types::ToSql> = chunk
                .iter()
                .map(|id| id as &dyn rusqlite::types::ToSql)
                .collect();
            let rows = stmt.query_map(param_refs.as_slice(), |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, i32>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i32>(3)?,
                ))
            })?;
            for row in rows {
                let (product_id, slot, hash, position) = row?;
                by_product
                    .entry(product_id)
                    .or_default()
                    .push(crate::db::products::ProductImage {
                        slot,
                        hash,
                        position,
                    });
            }
        }

        for p in products.iter_mut() {
            if let Some(imgs) = by_product.remove(&p.product.id) {
                p.images = imgs;
            }
        }
        Ok(())
    }

    /// Calculate recipe bottleneck stock for composite products (ADR #47 / Track 3).
    ///
    /// For any product that has ingredients defined in `product_recipes`, computes:
    /// max_servings = MIN(ingredient_stock / quantity_required).
    /// Overwrites `stock_qty` with `Some(max_servings)`.
    /// Products without recipe rows retain their existing `stock_qty`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Db`] if the database query fails.
    pub fn attach_recipe_stock(
        &self,
        products: &mut [ProductWithDetails],
    ) -> Result<(), CoreError> {
        let ids: Vec<&str> = products.iter().map(|p| p.product.id.as_str()).collect();
        if ids.is_empty() {
            return Ok(());
        }
        let mut by_parent: std::collections::HashMap<String, i64> =
            std::collections::HashMap::new();
        for chunk in ids.chunks(500) {
            let placeholders: Vec<String> = (1..=chunk.len()).map(|i| format!("?{i}")).collect();
            let sql = format!(
                "SELECT r.parent_product_id, \
                 MIN(MAX(0, COALESCE( \
                     (SELECT SUM(ss.qty) FROM stock_summary ss WHERE ss.item_id = r.ingredient_product_id), \
                     (SELECT inv.qty FROM inventory inv WHERE inv.product_id = r.ingredient_product_id), \
                     0 \
                 )) / r.quantity_required) AS max_servings \
                 FROM product_recipes r \
                 WHERE r.parent_product_id IN ({}) \
                 GROUP BY r.parent_product_id",
                placeholders.join(", ")
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let mut param_refs: Vec<&dyn rusqlite::types::ToSql> = Vec::new();
            for id in chunk {
                param_refs.push(id);
            }
            let rows = stmt.query_map(param_refs.as_slice(), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?;
            for row in rows {
                let (parent_id, max_servings) = row?;
                by_parent.insert(parent_id, max_servings);
            }
        }
        for p in products.iter_mut() {
            if let Some(servings) = by_parent.get(&p.product.id) {
                p.stock_qty = Some(*servings);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "products_crud_tests.rs"]
mod tests;
