//! Recipe / BOM queries — composite product ingredient lookups.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: single parameterized query; correct
next: none | perf: N/A
*/
//!
//! When a composite menu item is sold, the system needs to know which
//! raw ingredients to deduct from inventory rather than (or in addition
//! to) deducting the composite item's own stock level.

use rusqlite::OptionalExtension;
use rusqlite::params;

use crate::error::CoreError;
use crate::recipe::{RecipeIngredientInput, RecipeItem, RecipeItemDetails};

use super::Store;

impl Store<'_> {
    /// Look up all ingredient rows for a composite product.
    ///
    /// Returns an empty vec if the product has no recipe (i.e. it is a
    /// simple product that should be deducted directly).
    pub fn get_recipe_ingredients(
        &self,
        parent_product_id: &str,
    ) -> Result<Vec<RecipeItem>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, parent_product_id, ingredient_product_id, quantity_required, unit
             FROM product_recipes
             WHERE parent_product_id = ?1
             ORDER BY id ASC",
        )?;
        let rows = stmt.query_map(params![parent_product_id], |row| {
            Ok(RecipeItem {
                id: row.get("id")?,
                parent_product_id: row.get("parent_product_id")?,
                ingredient_product_id: row.get("ingredient_product_id")?,
                quantity_required: row.get("quantity_required")?,
                unit: row.get("unit")?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Look up all recipe ingredients for a composite product with joined product details.
    ///
    /// Returns a list of [`RecipeItemDetails`] containing ingredient SKU, name,
    /// quantity, unit, and cost for dish margin calculation. Returns an empty vec
    /// if the product has no recipe.
    pub fn get_recipe_details(
        &self,
        parent_product_id: &str,
    ) -> Result<Vec<RecipeItemDetails>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT r.id, r.parent_product_id, r.ingredient_product_id,
                    p.sku AS ingredient_sku, p.name AS ingredient_name,
                    r.quantity_required, r.unit, COALESCE(p.cost_minor, 0) AS cost_minor
             FROM product_recipes r
             JOIN products p ON r.ingredient_product_id = p.id
             WHERE r.parent_product_id = ?1
             ORDER BY r.id ASC",
        )?;
        let rows = stmt.query_map(params![parent_product_id], |row| {
            Ok(RecipeItemDetails {
                id: row.get("id")?,
                parent_product_id: row.get("parent_product_id")?,
                ingredient_product_id: row.get("ingredient_product_id")?,
                ingredient_sku: row.get("ingredient_sku")?,
                ingredient_name: row.get("ingredient_name")?,
                quantity_required: row.get("quantity_required")?,
                unit: row.get("unit")?,
                cost_minor: row.get("cost_minor")?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Author or replace the recipe for a parent product.
    ///
    /// Atomically validates that the parent product exists, that each ingredient
    /// exists, that no self-references, cycles, or duplicates exist, and replaces existing
    /// recipe rows with the new ingredients list in a single transaction.
    ///
    /// If `ingredients` is empty, existing recipe rows are deleted.
    pub fn set_recipe(
        &self,
        parent_product_id: &str,
        ingredients: &[RecipeIngredientInput],
    ) -> Result<Vec<RecipeItemDetails>, CoreError> {
        if parent_product_id.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "parent_product_id",
                message: "parent_product_id must not be empty".into(),
            });
        }

        let tx = self.conn.unchecked_transaction()?;

        // 1. Verify parent product exists
        // LOYALTY-READ-FAULT-AS-NOTFOUND-01, second door: a read failure here
        // became `NotFound { entity: "product" }`, and the caller's next move
        // after "product missing" is to CREATE it — the worst possible response
        // to a broken store. Only `QueryReturnedNoRows` means absence.
        tx.query_row(
            "SELECT 1 FROM products WHERE id = ?1",
            params![parent_product_id],
            |_| Ok(()),
        )
        .optional()?
        .ok_or_else(|| CoreError::NotFound {
            entity: "product",
            id: parent_product_id.to_string(),
        })?;

        // 2. Validate ingredients
        let mut seen = std::collections::HashSet::new();
        for item in ingredients {
            if item.ingredient_product_id == parent_product_id {
                return Err(CoreError::Validation {
                    field: "ingredient_product_id",
                    message: "a product cannot be an ingredient of itself".into(),
                });
            }
            if !seen.insert(&item.ingredient_product_id) {
                return Err(CoreError::Validation {
                    field: "ingredient_product_id",
                    message: format!(
                        "duplicate ingredient product ID in recipe: {}",
                        item.ingredient_product_id
                    ),
                });
            }
            if item.quantity_required <= 0 {
                return Err(CoreError::Validation {
                    field: "quantity_required",
                    message: format!(
                        "quantity_required must be > 0, got {}",
                        item.quantity_required
                    ),
                });
            }

            // Only a missing row is NotFound; a read fault stays a
            // storage error, as at the parent probe above. Checkout
            // deducts an ingredient only when its type tracks stock
            // (retail): a nested restaurant dish or a service named
            // here would be skipped silently -- neither it nor its
            // leaves move -- while availability reads 0 servings and
            // costing reads 0. Refuse at authoring; a stocked retail
            // sub-assembly stays legal.
            // The same query probes for a transitive cycle
            // (cheese -> bun -> patty -> cheese), self-reference one
            // hop out: availability is bounded round the ring and
            // selling a member deducts the next member as its own
            // sub-assembly. UNION (not UNION ALL) dedupes the
            // reachable set, so the probe terminates even when the
            // stored graph already contains a planted cycle, and
            // rewriting a member to a leaf stays open as the repair.
            let (ing_type, cyclic): (Option<String>, bool) = tx.query_row(
                "WITH RECURSIVE reach(id) AS (SELECT ?1 UNION SELECT r.ingredient_product_id \
                 FROM product_recipes r JOIN reach ON r.parent_product_id = reach.id) \
                 SELECT (SELECT product_type FROM products WHERE id = ?1), \
                 EXISTS(SELECT 1 FROM reach WHERE id = ?2)",
                params![item.ingredient_product_id, parent_product_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            let ing_type = ing_type.ok_or_else(|| CoreError::NotFound {
                entity: "product",
                id: item.ingredient_product_id.clone(),
            })?;
            if matches!(ing_type.as_str(), "restaurant" | "service") {
                return Err(CoreError::Validation {
                    field: "ingredient_product_id",
                    message: format!(
                        "ingredient {} is a {} product and tracks no stock checkout can deduct; recipe ingredients must be retail products",
                        item.ingredient_product_id, ing_type
                    ),
                });
            }
            if cyclic {
                return Err(CoreError::Validation {
                    field: "ingredient_product_id",
                    message: format!(
                        "ingredient {} would create a recipe cycle back to {}",
                        item.ingredient_product_id, parent_product_id
                    ),
                });
            }
        }

        // 3. Delete existing recipe rows
        tx.execute(
            "DELETE FROM product_recipes WHERE parent_product_id = ?1",
            params![parent_product_id],
        )?;

        // 4. Insert new recipe rows
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        for item in ingredients {
            tx.execute(
                "INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required, unit, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![
                    uuid::Uuid::now_v7().to_string(),
                    parent_product_id,
                    item.ingredient_product_id,
                    item.quantity_required,
                    match item.unit.trim() { "" => "pcs", trimmed => trimmed },
                    now,
                ],
            )?;
        }

        tx.commit()?;

        self.get_recipe_details(parent_product_id)
    }

    /// Delete a recipe for a product.
    ///
    /// Deletes all ingredient rows for parent_product_id (one atomic statement).
    /// Returns the number of recipe rows removed.
    pub fn delete_recipe(&self, parent_product_id: &str) -> Result<usize, CoreError> {
        Ok(self.conn.execute(
            "DELETE FROM product_recipes WHERE parent_product_id = ?1",
            params![parent_product_id],
        )?)
    }
}

#[cfg(test)]
#[path = "recipes_tests.rs"]
mod tests;
