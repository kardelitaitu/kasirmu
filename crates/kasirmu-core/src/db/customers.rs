//! Customer CRUD — list, get, create, update, delete, erase.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5 part 3)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: clean CRUD; PII-bounded search per CUST-06 (server-side LIKE with ESCAPE, clamped page [1,100], count for pagination); store soft-scoping documented (migration 069/117); single-statement writes rely on SQLite statement atomicity (crate-wide RUST-08 convention); COR-23 CLOSED 26-09-26 — and one correction to how it was first stated: it read "hard-deletes regardless of sales history / loyalty account — dangling references possible", which is NOT what happens. `sales.customer_id` and `loyalty_accounts.customer_id` are NO ACTION and `foreign_keys` is ON on every connection path, so the FK rejects the delete outright and a dangling reference is impossible (CUST-11 intends exactly that). The real gap was reporting, not safety: the refusal reached the client as `CoreError::Db` with a raw "FOREIGN KEY constraint failed", naming neither the customer nor the blocker, so a UI could only show a storage fault. Now mapped to `Validation { field: "customer_id", .. }` with a message that says what holds the row and what to do
next: none | perf: N/A
*/

use rusqlite::params;

use foundation::{Email, Phone};

use crate::Customer;
use crate::error::CoreError;

use super::Store;

/// Normalise the optional contact fields of a customer row to what the API
/// reports (MSL-44).
///
/// An unparseable address becomes `None` — the same answer the read path
/// (`row_to_customer`) and the return-value builders already give, via
/// `Email::new(..).ok()`. The bug was that the WRITE disagreed with both: it
/// bound the caller's raw string straight into the INSERT/UPDATE, so the column
/// held `Some("not-an-email")` while every API surface reported `email: None`.
/// Measured before the fix:
///
/// ```text
/// create returns        = None
/// stored in the column  = Some("not-an-email")     <- the disagreement
/// read-back returns     = None
/// ```
///
/// The value was therefore invisible through the type system and permanent in
/// storage: `create_customer_invalid_email_saved_as_none` names the intended
/// behaviour precisely, and it is the COLUMN that was not honouring it. Any
/// future reader of the raw column — a report, an export, a sync push — would
/// have picked up what every caller believed was absent.
///
/// Returning `None` here (rather than rejecting) keeps the contract the suite
/// already pins, so callers that validate first are unaffected either way.
fn normalise_contact_field(raw: Option<&str>, valid: impl Fn(&str) -> bool) -> Option<String> {
    let trimmed = raw?.trim();
    if trimmed.is_empty() || !valid(trimmed) {
        return None;
    }
    Some(trimmed.to_owned())
}

/// The `customers` columns every read door selects, in the one order
/// [`row_to_customer`] expects.
///
/// Four doors used to repeat this list AND the fifteen-line mapping closure below
/// (`list_customers`, `list_customers_for_store`, `search_customers`, `get_customer`).
/// The copies agreed, but they were four places to forget a new column — the same
/// duplication shape the assignment INSERT had.
const CUSTOMER_COLUMNS: &str = "id, name, email, phone, loyalty_points, total_spent_minor, \
     currency, notes, created_at, updated_at";

/// Map one `customers` row to a [`Customer`], shared by every read door.
///
/// `email`/`phone` are stored as free text and projected through [`Email`]/[`Phone`],
/// so a value that stopped parsing reads as absent rather than failing the whole list —
/// the contract [`normalise_contact_field`] documents on the write side.
fn row_to_customer(row: &rusqlite::Row<'_>) -> rusqlite::Result<Customer> {
    let email_raw: Option<String> = row.get("email")?;
    let phone_raw: Option<String> = row.get("phone")?;
    Ok(Customer {
        id: row.get("id")?,
        name: row.get("name")?,
        email: email_raw.and_then(|s| Email::new(&s).ok()),
        phone: phone_raw.and_then(|s| Phone::new(&s).ok()),
        loyalty_points: row.get::<_, i64>("loyalty_points")?.max(0),
        total_spent_minor: row.get::<_, i64>("total_spent_minor")?.max(0),
        currency: row.get("currency")?,
        notes: row.get("notes")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// Outcome of [`Store::erase_customer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomerErasure {
    /// This call scrubbed the row and stamped `erased_at`.
    Erased,
    /// The row was already a tombstone; the scrub re-ran as a no-op and
    /// no second sync tombstone was enqueued.
    AlreadyErased,
}

/// Outcome of [`Store::delete_customer`]: hard delete when nothing
/// references the row, erasure in place when the ledger does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CustomerDeletion {
    /// The row is gone.
    Deleted,
    /// References blocked the hard delete, so the row was anonymised.
    Erased,
    /// References blocked the hard delete and the row was already an
    /// erased tombstone — an idempotent repeat of an earlier delete.
    AlreadyErased,
}

impl Store<'_> {
    /// List all customers, ordered by name.
    pub fn list_customers(&self) -> Result<Vec<Customer>, CoreError> {
        self.list_customers_page(-1, 0)
    }

    /// List one page of customers, ordered by name.
    ///
    /// `limit` is a SQL `LIMIT` (a negative value means "no limit") and
    /// `offset` skips that many rows. Bounds are validated at the CLI
    /// boundary.
    pub fn list_customers_bounded(
        &self,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<Customer>, CoreError> {
        self.list_customers_page(limit, offset)
    }

    /// Shared customer page query; `limit < 0` means every row.
    fn list_customers_page(&self, limit: i64, offset: i64) -> Result<Vec<Customer>, CoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {CUSTOMER_COLUMNS} FROM customers
             WHERE erased_at IS NULL ORDER BY name LIMIT ?1 OFFSET ?2"
        ))?;
        let rows = stmt.query_map(params![limit, offset], row_to_customer)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// List customers visible to one store (soft-scoping layer, migration
    /// 069/117), ordered by name.
    ///
    /// A store sees the shared global customer base (`store_id IS NULL`)
    /// plus its own tagged rows — never another store's rows. In the
    /// per-store database model every row is NULL, so this degenerates to
    /// the global list; it is the enforcement surface for shared/cloud
    /// databases where `store_id` is the soft-scoping column.
    pub fn list_customers_for_store(&self, store_id: &str) -> Result<Vec<Customer>, CoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {CUSTOMER_COLUMNS} FROM customers
             WHERE erased_at IS NULL AND (store_id IS NULL OR store_id = ?1)
             ORDER BY name"
        ))?;
        let rows = stmt.query_map(params![store_id], row_to_customer)?;
        rows.map(|r| Ok(r?)).collect()
    }

    /// Search customers by name, email, or phone with a bounded page.
    ///
    /// CUST-06: keeps the PII surface delivered to the renderer bounded —
    /// the query runs server-side with an explicit sort order and a caller-
    /// supplied page size (clamped to `[1, 100]`). Returns the matching
    /// rows plus the total match count for pagination.
    pub fn search_customers(
        &self,
        query: &str,
        limit: u64,
        offset: u64,
    ) -> Result<(Vec<Customer>, u64), CoreError> {
        let trimmed = query.trim();
        let bounded = i64::try_from(limit.clamp(1, 100)).unwrap_or(i64::MAX);
        let offset = i64::try_from(offset).unwrap_or(i64::MAX);
        // Escape the LIKE wildcards so user input with literal % or _ does
        // not broaden the match beyond intent (e.g. searching "50%" must not
        // match every row).
        let escaped = trimmed
            .replace('\\', "\\\\")
            .replace('%', "\\%")
            .replace('_', "\\_");
        let pattern = format!("%{escaped}%");
        // ESCAPE '\' so user input with literal % or _ does not broaden the
        // match beyond intent.
        let filter = "erased_at IS NULL AND (name LIKE ?1 ESCAPE '\\' OR COALESCE(email, '') LIKE ?1 ESCAPE '\\' OR COALESCE(phone, '') LIKE ?1 ESCAPE '\\')";

        let total: i64 = self.conn.query_row(
            &format!("SELECT COUNT(*) FROM customers WHERE {filter}"),
            params![pattern],
            |row| row.get(0),
        )?;

        let mut stmt = self.conn.prepare(&format!(
            "SELECT {CUSTOMER_COLUMNS}
             -- CUSTOMER-PAGE-ORDER-01: `name` is not unique, and ties have no
             -- guaranteed physical order, so paging by OFFSET can repeat a customer
             -- on one page and skip another. `id` makes the order total.
             FROM customers WHERE {filter} ORDER BY name, id LIMIT ?2 OFFSET ?3"
        ))?;
        let rows = stmt.query_map(params![pattern, bounded, offset], row_to_customer)?;
        let items = rows
            .map(|r| Ok(r?))
            .collect::<Result<Vec<_>, CoreError>>()?;
        Ok((items, u64::try_from(total).unwrap_or(0)))
    }

    /// Look up a single customer by id.
    pub fn get_customer(&self, id: &str) -> Result<Option<Customer>, CoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {CUSTOMER_COLUMNS} FROM customers WHERE id = ?1"
        ))?;
        let result = stmt.query_row(params![id], row_to_customer);
        match result {
            Ok(c) => Ok(Some(c)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Insert a new customer.
    pub fn create_customer(
        &self,
        name: &str,
        email: Option<&str>,
        phone: Option<&str>,
        notes: Option<&str>,
    ) -> Result<Customer, CoreError> {
        if name.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "name",
                message: "customer name must not be empty".into(),
            });
        }
        if name.chars().count() > 255 {
            return Err(CoreError::Validation {
                field: "name",
                message: format!(
                    "customer name must not exceed 255 characters, got {}",
                    name.chars().count()
                ),
            });
        }
        // MSL-44: bind what the API reports, not the raw caller string.
        let email = normalise_contact_field(email, |s| Email::new(s).is_ok());
        let phone = normalise_contact_field(phone, |s| Phone::new(s).is_ok());

        let id = uuid::Uuid::now_v7().to_string();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        // CLI-CUSTOMER-CURRENCY-DEFAULT-01: `customers.currency` labels
        // `total_spent_minor`, and the store's base currency is
        // `currency.default`. This INSERT omitted the column (so the schema
        // default 'USD' won) and the returned struct hardcoded "USD" as well,
        // so a customer created in an IDR/KWD/EUR store carried the wrong
        // currency and every spend readout used the wrong exponent. Resolve
        // from the store default, normalising it to the canonical uppercase
        // code; an unset or unparseable setting falls back to the historical
        // 'USD' rather than refusing the customer.
        let currency = match crate::Settings::get_default_currency(self.conn)? {
            Some(code) => match code.trim().parse::<foundation::Currency>() {
                Ok(parsed) => parsed.to_string(),
                Err(_) => "USD".to_owned(),
            },
            None => "USD".to_owned(),
        };

        self.conn.execute(
            "INSERT INTO customers (id, name, email, phone, notes, currency, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                name.trim(),
                email,
                phone,
                notes.unwrap_or_default(),
                currency,
                now,
                now
            ],
        )?;

        Ok(Customer {
            id,
            name: name.trim().to_owned(),
            email: email.and_then(|s| Email::new(s).ok()),
            phone: phone.and_then(|s| Phone::new(s).ok()),
            loyalty_points: 0,
            total_spent_minor: 0,
            currency,
            notes: notes.unwrap_or_default().to_owned(),
            created_at: now.clone(),
            updated_at: now,
        })
    }

    /// Update an existing customer.
    pub fn update_customer(
        &self,
        id: &str,
        name: &str,
        email: Option<&str>,
        phone: Option<&str>,
        notes: Option<&str>,
    ) -> Result<Customer, CoreError> {
        if name.trim().is_empty() {
            return Err(CoreError::Validation {
                field: "name",
                message: "customer name must not be empty".into(),
            });
        }
        if name.chars().count() > 255 {
            return Err(CoreError::Validation {
                field: "name",
                message: format!(
                    "customer name must not exceed 255 characters, got {}",
                    name.chars().count()
                ),
            });
        }

        // MSL-44: bind what the API reports, not the raw caller string.
        let email = normalise_contact_field(email, |s| Email::new(s).is_ok());
        let phone = normalise_contact_field(phone, |s| Phone::new(s).is_ok());

        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let rows = self.conn.execute(
            "UPDATE customers SET name = ?1, email = ?2, phone = ?3, notes = ?4, updated_at = ?5
             WHERE id = ?6 AND erased_at IS NULL",
            params![
                name.trim(),
                email,
                phone,
                notes.unwrap_or_default(),
                now,
                id
            ],
        )?;

        if rows == 0 {
            // Zero rows is either no such customer or an erased
            // tombstone, which must not be editable back into a person.
            let erased: Option<bool> = self
                .conn
                .query_row(
                    "SELECT erased_at IS NOT NULL FROM customers WHERE id = ?1",
                    params![id],
                    |row| row.get(0),
                )
                .ok();
            if erased == Some(true) {
                return Err(CoreError::Validation {
                    field: "customer_id",
                    message: "this customer has been erased and cannot be edited".to_owned(),
                });
            }
            return Err(CoreError::NotFound {
                entity: "customer",
                id: id.to_owned(),
            });
        }

        self.get_customer(id)?.ok_or(CoreError::NotFound {
            entity: "customer",
            id: id.to_owned(),
        })
    }

    /// Accrue a completed sale's base-currency total into the customer's
    /// lifetime spend, inside the caller's transaction (Phase 5 P5.3).
    ///
    /// `customers` is owned by the `crm` module (`modules/ownership.json`); this
    /// is the core-owned surface that module's data is written through, and the
    /// single writer of `total_spent_minor`. The sale lifecycle calls it instead
    /// of issuing the `UPDATE` itself, so the column has one entry point.
    ///
    /// Statement-level atomic increment (no read-modify-write race): SQLite
    /// raises on i64 overflow, which the caller logs non-fatal. Returns the
    /// number of rows touched (0 when the customer vanished).
    ///
    /// # Errors
    ///
    /// Returns `CoreError::Db` when the statement itself fails.
    pub fn accrue_lifetime_spend_in_tx(
        tx: &rusqlite::Connection,
        customer_id: &str,
        amount_minor: i64,
    ) -> Result<usize, CoreError> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let rows = tx.execute(
            "UPDATE customers SET total_spent_minor = total_spent_minor + ?1, updated_at = ?2 \
             WHERE id = ?3",
            params![amount_minor, now, customer_id],
        )?;
        Ok(rows)
    }

    /// Project the authoritative `loyalty_accounts.points` balance onto
    /// `customers.loyalty_points`, inside the caller's transaction (Phase 5
    /// P5.3, MSL-4).
    ///
    /// `customers` is crm-owned; this is the second core-owned writer of a
    /// `customers` column, paired with [`Self::accrue_lifetime_spend_in_tx`], so
    /// all core writes to the table live here rather than in the loyalty ledger.
    ///
    /// # Errors
    ///
    /// Returns `CoreError::Db` when the statement fails.
    pub fn project_loyalty_points_in_tx(
        tx: &rusqlite::Connection,
        customer_id: &str,
    ) -> Result<usize, CoreError> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let rows = tx.execute(
            "UPDATE customers SET loyalty_points = \
                (SELECT MAX(points, 0) FROM loyalty_accounts WHERE customer_id = ?1), \
             updated_at = ?2 WHERE id = ?1 AND erased_at IS NULL",
            params![customer_id, now],
        )?;
        Ok(rows)
    }

    /// Project the ledger balance onto `customers.loyalty_points`, resolving the
    /// customer from the loyalty ACCOUNT id (Phase 5 P5.3, MSL-4 refund-reversal
    /// shape). Same single-writer contract as
    /// [`Self::project_loyalty_points_in_tx`], for the path that has no customer
    /// id in hand.
    ///
    /// # Errors
    ///
    /// Returns `CoreError::Db` when the statement fails.
    pub fn project_loyalty_points_for_account_in_tx(
        conn: &rusqlite::Connection,
        account_id: &str,
    ) -> Result<usize, CoreError> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let rows = conn.execute(
            "UPDATE customers SET loyalty_points = \
                (SELECT MAX(points, 0) FROM loyalty_accounts WHERE id = ?1), \
             updated_at = ?2 WHERE id = (SELECT customer_id FROM loyalty_accounts WHERE id = ?1) AND erased_at IS NULL",
            params![account_id, now],
        )?;
        Ok(rows)
    }

    /// Reverse part of a customer's lifetime spend on refund, inside the caller's
    /// transaction (Phase 5 P5.3). The mirror of
    /// [`Self::accrue_lifetime_spend_in_tx`]: clamps at zero (`MAX(..., 0)`) so a
    /// refund can never drive the lifetime total negative, and takes the timestamp
    /// so the caller's existing clock is used.
    ///
    /// # Errors
    ///
    /// Returns `CoreError::Db` when the statement fails.
    pub fn reverse_lifetime_spend_in_tx(
        conn: &rusqlite::Connection,
        customer_id: &str,
        amount_minor: i64,
        at: &str,
    ) -> Result<usize, CoreError> {
        let rows = conn.execute(
            "UPDATE customers SET total_spent_minor = MAX(total_spent_minor - ?1, 0), \
             updated_at = ?2 WHERE id = ?3",
            params![amount_minor, at, customer_id],
        )?;
        Ok(rows)
    }

    /// Erase a customer's personal data in place, keeping the row.
    ///
    /// The staff-trash purge shape (`purge_expired_users`) applied to
    /// customers: `sales.customer_id`, `loyalty_accounts.customer_id`
    /// and `receivables.customer_id` reference this row with no
    /// cascade, so deleting the row would orphan the ledger and
    /// deleting the ledger would take the books with it. What goes is
    /// the person — name, email, phone, notes, credit limit, the
    /// free-text receivable notes that can carry contact details, the
    /// held-cart name copy, and the loyalty points balance (forfeited,
    /// owner ruling 2026-12-26: points are personal data, and keeping
    /// them on a nameless row is a re-identification hint). What stays
    /// is the money: id, `total_spent_minor`, lifetime points,
    /// currency, and every referencing row untouched.
    ///
    /// Idempotent: erasing a tombstone re-runs the scrub (defence in
    /// depth against a raw-SQL writer) but keeps the original
    /// `erased_at` stamp and enqueues no second tombstone.
    ///
    /// The scrub and its `customer.erased` sync tombstone commit in one
    /// transaction (the outbox shape): a crash cannot leave a locally
    /// erased customer whose erasure never reaches the other
    /// terminals. The payload carries the id and the stamp only —
    /// never the identity being erased. Customers otherwise do not
    /// sync (no create/update action exists), so the tombstone is the
    /// one customer fact that propagates; a peer with no such row
    /// treats it as already satisfied.
    ///
    /// # Errors
    ///
    /// [`CoreError::NotFound`] when no row has this id;
    /// [`CoreError::Db`] on a failed statement.
    pub fn erase_customer(&self, id: &str) -> Result<CustomerErasure, CoreError> {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let tx = self.conn.unchecked_transaction()?;
        let outcome = Self::erase_customer_in_tx(&tx, id, &now)?;
        if outcome == CustomerErasure::Erased {
            let payload = serde_json::json!({
                "customer_id": id,
                "erased_at": now,
            });
            Self::enqueue_offline_in_tx(
                &tx,
                "customer.erased",
                &payload.to_string(),
                "default",
                crate::offline::SyncPriority::Normal,
            )?;
        }
        tx.commit()?;
        Ok(outcome)
    }

    /// The scrub itself, inside the caller's transaction — the sync
    /// receiver's door, which must not re-enqueue the tombstone it is
    /// applying (no echo loop). `erased_at` is the producer's stamp so
    /// every terminal's tombstone agrees; an already-erased row keeps
    /// its original stamp.
    ///
    /// # Errors
    ///
    /// [`CoreError::NotFound`] when no row has this id (the receiver
    /// treats that as already satisfied); [`CoreError::Db`] on a
    /// failed statement.
    pub fn erase_customer_in_tx(
        tx: &rusqlite::Connection,
        id: &str,
        erased_at: &str,
    ) -> Result<CustomerErasure, CoreError> {
        let existing: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT name, erased_at FROM customers WHERE id = ?1",
                params![id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map(Some)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                other => Err(CoreError::from(other)),
            })?;
        let Some((previous_name, previous_stamp)) = existing else {
            return Err(CoreError::NotFound {
                entity: "customer",
                id: id.to_owned(),
            });
        };
        tx.execute(
            "UPDATE customers SET name = 'Erased customer', email = NULL, phone = NULL, \
                 notes = '', credit_limit_minor = NULL, loyalty_points = 0, \
                 erased_at = COALESCE(erased_at, ?1), updated_at = ?1 \
             WHERE id = ?2",
            params![erased_at, id],
        )?;
        // The one PII copy outside the customer row: free-text notes on
        // the customer's receivables and their payments can carry a
        // name or phone number. Amounts, status and references — the
        // ledger — are untouched. (Sales and loyalty rows carry no
        // name snapshot; receivables contact fields are join-derived
        // from the row scrubbed above.)
        tx.execute(
            "UPDATE receivables SET note = '' WHERE customer_id = ?1 AND note <> ''",
            params![id],
        )?;
        // Loyalty forfeit: the spendable balance goes with the person;
        // lifetime_points is aggregate accounting and stays. The sync
        // receiver runs this same scrub, so the tombstone carries the
        // forfeit to every terminal without a payload change.
        tx.execute(
            "UPDATE loyalty_accounts SET points = 0 WHERE customer_id = ?1 AND points <> 0",
            params![id],
        )?;
        // `held_carts.customer_name` is a free-text copy with no
        // customer FK; match the name being erased. An already-erased
        // row's name is the tombstone label, which matches nothing a
        // cart should carry — the repeat scrub stays harmless.
        if previous_name != "Erased customer" {
            tx.execute(
                "UPDATE held_carts SET customer_name = NULL WHERE customer_name = ?1",
                params![previous_name],
            )?;
        }
        tx.execute(
            "UPDATE receivable_payments SET note = '' \
             WHERE note <> '' AND receivable_id IN \
                 (SELECT id FROM receivables WHERE customer_id = ?1)",
            params![id],
        )?;
        Ok(if previous_stamp.is_some() {
            CustomerErasure::AlreadyErased
        } else {
            CustomerErasure::Erased
        })
    }

    /// Whether deleting this customer would erase rather than
    /// hard-delete — i.e. a ledger row (sales, loyalty account,
    /// receivables, the three NO ACTION FK referrers) still points at
    /// it. The shells gate that outcome owner-only (ruling
    /// 2026-12-26): plain delete of a never-transacted customer stays
    /// `customers:delete`, irreversible erasure does not. An erased
    /// tombstone with references reports `true` (the repeat scrub is
    /// owner-only too); once the references vanish it reports
    /// `false` and the tombstone hard-deletes like any plain row.
    ///
    /// # Errors
    ///
    /// [`CoreError::NotFound`] when no row has this id;
    /// [`CoreError::Db`] on a failed statement.
    pub fn customer_erasure_required(&self, id: &str) -> Result<bool, CoreError> {
        let exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM customers WHERE id = ?1)",
            params![id],
            |row| row.get(0),
        )?;
        if !exists {
            return Err(CoreError::NotFound {
                entity: "customer",
                id: id.to_owned(),
            });
        }
        let referenced: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sales WHERE customer_id = ?1)
                  OR EXISTS(SELECT 1 FROM loyalty_accounts WHERE customer_id = ?1)
                  OR EXISTS(SELECT 1 FROM receivables WHERE customer_id = ?1)",
            params![id],
            |row| row.get(0),
        )?;
        Ok(referenced)
    }

    /// Delete a customer by id.
    ///
    /// Unreferenced rows are hard-deleted. A row the ledger references
    /// (sales, a loyalty account, receivables — all NO ACTION FKs, the
    /// CUST-11 guard) is erased in place instead of refused: the
    /// caller asked for the person to be gone, and anonymising the
    /// tombstone is the strongest form of that the books allow. The
    /// outcome says which happened so the caller can audit it.
    ///
    /// # Errors
    ///
    /// [`CoreError::NotFound`] when no row has this id;
    /// [`CoreError::Db`] on a failed statement.
    pub fn delete_customer(&self, id: &str) -> Result<CustomerDeletion, CoreError> {
        let deleted = self
            .conn
            .execute("DELETE FROM customers WHERE id = ?1", params![id]);
        if let Err(rusqlite::Error::SqliteFailure(e, _)) = &deleted
            && e.code == rusqlite::ErrorCode::ConstraintViolation
        {
            return Ok(match self.erase_customer(id)? {
                CustomerErasure::Erased => CustomerDeletion::Erased,
                CustomerErasure::AlreadyErased => CustomerDeletion::AlreadyErased,
            });
        }
        let rows = deleted?;
        if rows == 0 {
            return Err(CoreError::NotFound {
                entity: "customer",
                id: id.to_owned(),
            });
        }
        Ok(CustomerDeletion::Deleted)
    }
}

// ── Tests ─────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "customers_tests.rs"]
mod tests;
