//! Category CRUD.
//!
//! Key functions: `list_categories`, `create_category`,
//! `update_category`, `delete_category`, `delete_category_with_unlink`
//! (unlinks products before delete), `get_category`.
//!
//! Invariants: category names are unique per tenant; deletes either
//! refuse when products reference the category or unlink first via the
//! explicit `delete_category_with_unlink` API.
use super::*;
use crate::Category;
use crate::db::webhook_capture::capture_product_field_in_tx;

// ── Category CRUD ─────────────────────────────────────────────────────

/// SQLite extended result code for a PRIMARY KEY violation
/// (`SQLITE_CONSTRAINT_PRIMARYKEY`). Spelled out rather than imported so the
/// check reads the same in every crate that needs it.
const SQLITE_CONSTRAINT_PRIMARYKEY: i32 = 1555;

/// Whether `colour` is a CSS hex colour the category UI can render: `#RGB`
/// or `#RRGGBB` (the short form is what every test fixture and the old
/// palette use). The loyalty tier validator (`loyalty.rs`) uses the same
/// shape, but it requires six digits; categories have always accepted `#fff`.
fn validate_category_colour(colour: &str) -> Result<(), CoreError> {
    let hex = colour.strip_prefix('#');
    let digits = hex.map(str::len);
    let valid = matches!(digits, Some(3 | 6))
        && hex.is_some_and(|h| h.chars().all(|c| c.is_ascii_hexdigit()));
    if !valid {
        return Err(CoreError::Validation {
            field: "colour",
            message: format!("colour must be a hex colour like #RGB or #RRGGBB, got '{colour}'"),
        });
    }
    Ok(())
}

impl Store<'_> {
    /// List all categories, ordered by name.
    pub fn list_categories(&self) -> Result<Vec<Category>, CoreError> {
        self.list_categories_page(-1, 0)
    }

    /// List one page of categories, ordered by name.
    ///
    /// `limit` is a SQL `LIMIT` (a negative value means "no limit") and
    /// `offset` skips that many rows. Bounds are validated at the CLI
    /// boundary.
    pub fn list_categories_bounded(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Category>, CoreError> {
        self.list_categories_page(limit, offset)
    }

    /// Shared category page query; `limit < 0` means every row.
    fn list_categories_page(&self, limit: i64, offset: i64) -> Result<Vec<Category>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, colour, icon FROM categories ORDER BY name LIMIT ?1 OFFSET ?2",
        )?;
        let rows = stmt.query_map(rusqlite::params![limit, offset], |row| {
            Ok(Category {
                id: row.get("id")?,
                name: row.get("name")?,
                colour: row.get("colour")?,
                icon: row.get("icon")?,
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Insert a new category.
    pub fn create_category(
        &self,
        id: &str,
        name: &str,
        colour: &str,
        icon: &str,
    ) -> Result<Category, CoreError> {
        if id.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "id",
                message: "category id must not be empty".into(),
            });
        }
        if name.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "name",
                message: "category name must not be empty".into(),
            });
        }
        validate_category_colour(colour)?;

        let result = self.conn.execute(
            "INSERT INTO categories (id, name, colour, icon) VALUES (?1, ?2, ?3, ?4)",
            params![id, name.trim(), colour, icon],
        );

        match result {
            // CLI-CATEGORY-CONFLICT-FIELD-01: BOTH unique keys on this table
            // (`id` PRIMARY KEY and `name` UNIQUE) raise ConstraintViolation,
            // and the retired arm reported every one as a `name` conflict —
            // `category create dup First` then `category create dup Second`
            // told the operator "category already exists (name)" when the id
            // was the duplicate and the name was free. Distinguish by
            // SQLite's extended result code.
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                let field = if e.extended_code.get() == SQLITE_CONSTRAINT_PRIMARYKEY {
                    "id"
                } else {
                    "name"
                };
                return Err(CoreError::Conflict {
                    entity: "category",
                    field,
                });
            }
            Err(e) => return Err(e.into()),
            Ok(_) => {}
        }

        Ok(Category::new(id, name, colour, icon))
    }

    /// Update an existing category's name, colour, and icon.
    ///
    /// Returns [`CoreError::NotFound`] if no category with `id` exists.
    pub fn update_category(
        &self,
        id: &str,
        name: &str,
        colour: &str,
        icon: &str,
    ) -> Result<Category, CoreError> {
        if name.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "name",
                message: "category name must not be empty".into(),
            });
        }
        validate_category_colour(colour)?;

        let result = self.conn.execute(
            "UPDATE categories SET name = ?1, colour = ?2, icon = ?3 WHERE id = ?4",
            params![name.trim(), colour, icon, id],
        );

        let rows = match result {
            Err(rusqlite::Error::SqliteFailure(e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                return Err(CoreError::Conflict {
                    entity: "category",
                    field: "name",
                });
            }
            Err(e) => return Err(e.into()),
            Ok(r) => r,
        };

        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "category",
                id: id.to_owned(),
            });
        }

        Ok(Category::new(id, name, colour, icon))
    }

    /// Delete a category by id.
    ///
    /// Refuses while products still reference the category: `products.category_id`
    /// is a foreign key, so the raw DELETE used to surface as a storage-level
    /// `Db("FOREIGN KEY constraint failed")` — the caller could not tell a
    /// stale reference from an I/O fault. Callers that mean to unlink first
    /// use [`delete_category_with_unlink`](Self::delete_category_with_unlink).
    pub fn delete_category(&self, id: &str) -> Result<(), CoreError> {
        let referencing: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM products WHERE category_id = ?1",
            params![id],
            |row| row.get(0),
        )?;
        if referencing > 0 {
            return Err(CoreError::Validation {
                field: "id",
                message: format!(
                    "category {id} is still referenced by {referencing} product(s); unlink them first (the CLI `category delete` refuses rather than silently clearing products' category)"
                ),
            });
        }
        let rows = self
            .conn
            .execute("DELETE FROM categories WHERE id = ?1", params![id])?;
        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "category",
                id: id.to_owned(),
            });
        }
        Ok(())
    }

    /// Delete a category, explicitly unlinking its products first (CAT-02).
    ///
    /// The relationship policy is made explicit in one transaction: products
    /// referencing this category are set to `category_id = NULL`, then the
    /// category row is deleted. Returns the number of products that were
    /// unlinked so the UI can show the consequence — replacing the implicit
    /// FK-dependent behavior of [`Store::delete_category`] for the
    /// management screen.
    ///
    /// ADR-89 section 9: each unlinked product captures
    /// `product.updated` with `changed_fields: ["category_id"]`
    /// inside the same transaction — the bulk unlink is a real
    /// category change per product, not a suppressed side effect.
    /// A missing category refuses before any capture.
    pub fn delete_category_with_unlink(&self, id: &str) -> Result<i64, CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let unlinked_skus: Vec<String> = {
            let mut stmt = tx.prepare("SELECT sku FROM products WHERE category_id = ?1")?;
            let skus = stmt
                .query_map(params![id], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            skus
        };
        let unlinked = tx.execute(
            "UPDATE products SET category_id = NULL WHERE category_id = ?1",
            params![id],
        )?;
        let deleted = tx.execute("DELETE FROM categories WHERE id = ?1", params![id])?;
        if deleted == 0 {
            return Err(CoreError::NotFound {
                entity: "category",
                id: id.to_owned(),
            });
        }
        for sku in &unlinked_skus {
            capture_product_field_in_tx(&tx, sku, "category_id")?;
        }
        tx.commit()?;
        // `try_from` rather than `as i64`: `tx.execute` returns a row count
        // as `usize`, and a count beyond `i64` means the DELETE touched more
        // rows than this table can hold — worth an error, not a wrapped one.
        i64::try_from(unlinked).map_err(|_| CoreError::Validation {
            field: "unlinked",
            message: format!("unlinked row count {unlinked} exceeds i64"),
        })
    }

    /// Look up a category by id.
    pub fn get_category(&self, id: &str) -> Result<Option<Category>, CoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, name, colour, icon FROM categories WHERE id = ?1")?;
        let result = stmt.query_row(params![id], |row| {
            Ok(Category {
                id: row.get("id")?,
                name: row.get("name")?,
                colour: row.get("colour")?,
                icon: row.get("icon")?,
            })
        });
        match result {
            Ok(c) => Ok(Some(c)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
#[path = "products_categories_tests.rs"]
mod tests;
