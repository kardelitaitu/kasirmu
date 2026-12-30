//! Product/category ↔ tax-rate junction assignments.
//!
//! Which rates a product or a category carries: the `product_taxes` /
//! `category_taxes` junction tables' whole read/write surface, including the
//! TAX-03 active-rate guard every assignment passes through and the PROD-12
//! batch read the catalog list endpoints use. Rate records themselves are in
//! [`super::rates`]; whether a rate may price a sale at a scope is decided by
//! [`super::scopes`].
//!
//! Split from `db/tax.rs` 13-09-26, behaviour unchanged — pure module
//! decomposition, no logic edits.

use rusqlite::params;

use crate::db::Store;
use crate::db::webhook_capture::capture_product_field_in_tx;
use crate::error::CoreError;

impl Store<'_> {
    /// Validate that every id in `tax_rate_ids` resolves to an active
    /// (`is_active = 1`) tax rate.
    ///
    /// TAX-03: archived rates are immutable and hidden — an assignment
    /// must not silently point a product/category at one. Unknown ids are
    /// rejected with the same structured `NotFound` so a stale/malformed
    /// payload cannot wedge a junction row against a missing rate.
    ///
    /// Uses a single batched `IN (...)` validation query to eliminate sequential
    /// per-id database round trips (O-M05).
    fn ensure_active_tax_rate_ids(&self, tax_rate_ids: &[String]) -> Result<(), CoreError> {
        if tax_rate_ids.is_empty() {
            return Ok(());
        }
        if tax_rate_ids.len() == 1 {
            let id = &tax_rate_ids[0];
            if self.get_tax_rate(id)?.is_none() {
                return Err(CoreError::NotFound {
                    entity: "tax_rate",
                    id: id.clone(),
                });
            }
            return Ok(());
        }

        use std::collections::HashSet;
        let placeholders: Vec<String> = (1..=tax_rate_ids.len()).map(|i| format!("?{i}")).collect();
        let sql = format!(
            "SELECT id FROM tax_rates WHERE is_active = 1 AND id IN ({})",
            placeholders.join(", ")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let found: HashSet<String> = stmt
            .query_map(rusqlite::params_from_iter(tax_rate_ids.iter()), |r| {
                r.get::<_, String>(0)
            })?
            .collect::<Result<_, _>>()?;

        for id in tax_rate_ids {
            if !found.contains(id) {
                return Err(CoreError::NotFound {
                    entity: "tax_rate",
                    id: id.clone(),
                });
            }
        }
        Ok(())
    }

    /// Assign tax rates to a product.
    ///
    /// TAX-03: every id must resolve to an active rate — archived or
    /// unknown ids are rejected up front so the junction can never point
    /// at a hidden/immutable rate (defense-in-depth on top of the UI only
    /// listing active rates).
    ///
    /// ADR-89 section 9: a real assignment change captures
    /// `product.updated` with `changed_fields: ["tax_rate_ids"]`
    /// (names only) inside the same transaction, so a tax-rate-only
    /// save announces like any other product change and coalesces
    /// with the save's update/attributes captures. The comparison is
    /// set equality: reordering or duplicating the same ids is no
    /// change and captures nothing. The create door rides this same
    /// seat, so a product created with rates announces its opening
    /// assignment, as opening stock announces via `stock.changed`.
    pub fn set_product_tax_rates(
        &self,
        sku: &str,
        tax_rate_ids: &[String],
    ) -> Result<(), CoreError> {
        self.ensure_active_tax_rate_ids(tax_rate_ids)?;
        let tx = self.conn.unchecked_transaction()?;
        let mut old_ids: Vec<String> = {
            let mut stmt =
                tx.prepare("SELECT tax_rate_id FROM product_taxes WHERE product_sku = ?1")?;
            let ids = stmt
                .query_map(params![sku], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            ids
        };
        old_ids.sort();
        old_ids.dedup();
        tx.execute(
            "DELETE FROM product_taxes WHERE product_sku = ?1",
            params![sku],
        )?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO product_taxes (product_sku, tax_rate_id) VALUES (?1, ?2)",
            )?;
            for id in tax_rate_ids {
                stmt.execute(params![sku, id])?;
            }
        }
        let mut new_ids = tax_rate_ids.to_vec();
        new_ids.sort();
        new_ids.dedup();
        if old_ids != new_ids {
            capture_product_field_in_tx(&tx, sku, "tax_rate_ids")?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Get all tax rate IDs assigned to a product.
    pub fn get_product_tax_rates(&self, sku: &str) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT tax_rate_id FROM product_taxes WHERE product_sku = ?1 ORDER BY created_at",
        )?;
        let ids = stmt
            .query_map(params![sku], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Get tax rate IDs for many products in one query (PROD-12).
    ///
    /// Returns a map of `product_sku -> [tax_rate_id, ...]` ordered by
    /// `created_at`. This replaces the per-product `get_product_tax_rates`
    /// loop in list endpoints, removing the N+1 database pattern for
    /// catalog loads. Products with no assignments are absent from the map.
    ///
    /// Bounds: the `IN (...)` clause binds one parameter per SKU, so very
    /// large catalogs are capped by SQLite's `SQLITE_MAX_VARIABLE_NUMBER`
    /// (999 in common builds). Callers with larger catalogs should chunk
    /// the SKU list; the current list endpoint stays well under this limit.
    pub fn get_product_tax_rates_batch(
        &self,
        skus: &[String],
    ) -> Result<std::collections::HashMap<String, Vec<String>>, CoreError> {
        use std::collections::HashMap;

        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        if skus.is_empty() {
            return Ok(map);
        }
        let placeholders: Vec<String> = (1..=skus.len()).map(|i| format!("?{i}")).collect();
        let sql = format!(
            "SELECT product_sku, tax_rate_id FROM product_taxes \
             WHERE product_sku IN ({}) ORDER BY created_at",
            placeholders.join(", ")
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(skus.iter()), |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (sku, rate_id) = row?;
            map.entry(sku).or_default().push(rate_id);
        }
        Ok(map)
    }

    /// Assign tax rates to a category.
    ///
    /// TAX-03: every id must resolve to an active rate — archived or
    /// unknown ids are rejected up front (see
    /// `Self::ensure_active_tax_rate_ids`).
    pub fn set_category_tax_rates(
        &self,
        category_id: &str,
        tax_rate_ids: &[String],
    ) -> Result<(), CoreError> {
        self.ensure_active_tax_rate_ids(tax_rate_ids)?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM category_taxes WHERE category_id = ?1",
            params![category_id],
        )?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO category_taxes (category_id, tax_rate_id) VALUES (?1, ?2)",
            )?;
            for id in tax_rate_ids {
                stmt.execute(params![category_id, id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Get all tax rate IDs assigned to a category.
    pub fn get_category_tax_rates(&self, category_id: &str) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT tax_rate_id FROM category_taxes WHERE category_id = ?1 ORDER BY created_at",
        )?;
        let ids = stmt
            .query_map(params![category_id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Get all tax rate IDs assigned to categories in a single batched query (O-M17).
    ///
    /// Avoids executing $N$ queries across categories. Batches queries in chunks of 200
    /// to stay comfortably below SQLite parameter limits.
    pub fn get_category_tax_rates_batch(
        &self,
        category_ids: &[String],
    ) -> Result<std::collections::HashMap<String, Vec<String>>, CoreError> {
        use std::collections::HashMap;

        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        if category_ids.is_empty() {
            return Ok(map);
        }
        for chunk in category_ids.chunks(200) {
            let placeholders: Vec<String> = (1..=chunk.len()).map(|i| format!("?{i}")).collect();
            let sql = format!(
                "SELECT category_id, tax_rate_id FROM category_taxes \
                 WHERE category_id IN ({}) ORDER BY created_at",
                placeholders.join(", ")
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (cat_id, rate_id) = row?;
                map.entry(cat_id).or_default().push(rate_id);
            }
        }
        Ok(map)
    }
}
