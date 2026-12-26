//! Category serving layer for the cloud Postgres replica.

use deadpool_postgres::Pool;

use kasirmu_core::Category;

use super::PgError;

/// List all categories, ordered by name.
pub async fn list_categories(pool: &Pool) -> Result<Vec<Category>, PgError> {
    let client = pool
        .get()
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    let rows = client
        .query(
            "SELECT id, name, colour, icon FROM categories ORDER BY name",
            &[],
        )
        .await
        .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?;
    rows.iter()
        .map(|r| {
            Ok(Category {
                id: r
                    .try_get("id")
                    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
                name: r
                    .try_get("name")
                    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
                colour: r
                    .try_get("colour")
                    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
                icon: r
                    .try_get("icon")
                    .map_err(|e| PgError::Db(crate::pg::error::db_detail(&e)))?,
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "categories_tests.rs"]
mod tests;
