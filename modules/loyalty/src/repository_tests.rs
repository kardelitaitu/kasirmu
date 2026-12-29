use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn seed_customer(conn: &Connection, id: &str, name: &str) {
    conn.execute(
        "INSERT INTO customers (id, name) VALUES (?1, ?2)",
        rusqlite::params![id, name],
    )
    .unwrap();
}

fn seed_loyalty_account(
    conn: &Connection,
    id: &str,
    customer_id: &str,
    points: i64,
    lifetime: i64,
) {
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![id, customer_id, points, lifetime],
    )
    .unwrap();
}

fn seed_gift_card(conn: &Connection, id: &str, card_number: &str, balance: i64, currency: &str) {
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES (?1, ?2, ?3, ?3, ?4, 'active', '', '2025-01-01', '2025-01-01')",
        rusqlite::params![id, card_number, balance, currency],
    )
    .unwrap();
}

#[test]
fn get_account_by_customer_returns_none_for_missing() {
    let conn = fresh();
    let repo = LoyaltyRepository::new(&conn);
    assert!(repo.get_account_by_customer("nope").unwrap().is_none());
}

#[test]
fn get_account_by_customer_roundtrip() {
    let conn = fresh();
    seed_customer(&conn, "cust-1", "Alice");
    seed_loyalty_account(&conn, "acct-1", "cust-1", 500, 2000);
    let repo = LoyaltyRepository::new(&conn);

    let acct = repo.get_account_by_customer("cust-1").unwrap().unwrap();
    assert_eq!(acct.id, "acct-1");
    assert_eq!(acct.customer_id, "cust-1");
    assert_eq!(acct.points, 500);
    assert_eq!(acct.lifetime_points, 2000);
}

#[test]
fn get_account_by_customer_with_tier() {
    let conn = fresh();
    seed_customer(&conn, "cust-2", "Bob");
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points, tier_id) VALUES ('acct-2', 'cust-2', 100, 1000, 'tier-gold')",
        [],
    )
    .unwrap();
    let repo = LoyaltyRepository::new(&conn);
    let acct = repo.get_account_by_customer("cust-2").unwrap().unwrap();
    assert_eq!(acct.tier_id.as_deref(), Some("tier-gold"));
}

#[test]
fn get_gift_card_by_number_returns_none_for_missing() {
    let conn = fresh();
    let repo = LoyaltyRepository::new(&conn);
    assert!(repo.get_gift_card_by_number("0000-0000").unwrap().is_none());
}

#[test]
fn get_gift_card_by_number_roundtrip() {
    let conn = fresh();
    seed_gift_card(&conn, "gc-1", "1234-5678", 50000, "IDR");
    let repo = LoyaltyRepository::new(&conn);

    let card = repo.get_gift_card_by_number("1234-5678").unwrap().unwrap();
    assert_eq!(card.id, "gc-1");
    assert_eq!(card.card_number, "1234-5678");
    assert_eq!(card.current_balance_minor, 50000);
    assert_eq!(card.currency, "IDR");
    assert_eq!(card.status, "active");
}

#[test]
fn get_gift_card_by_number_with_expiry() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, expiry_date, updated_at)
         VALUES ('gc-2', '9999', 10000, 5000, 'USD', 'active', 'John', '2025-01-01', '2026-01-01', '2025-06-01')",
        [],
    )
    .unwrap();
    let repo = LoyaltyRepository::new(&conn);
    let card = repo.get_gift_card_by_number("9999").unwrap().unwrap();
    assert_eq!(card.expiry_date.as_deref(), Some("2026-01-01"));
}

// ── P3.2/P3.3: the repository is namespace-checked ──────────────────────

/// The wrap must not widen the module's reach: loyalty reads its own table
/// ungranted, reads gift_cards only through a granted read handle, and is
/// refused every other foreign table.
#[test]
fn the_repository_is_scoped_to_its_own_namespace_and_one_grant() {
    use kasirmu_core::db::Store;
    use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};

    let conn = fresh();
    // Phase 4 P4.1: the grant is derived from the real embedded manifest, not
    // hardcoded here, so this test fails if the manifest stops declaring the
    // giftcards capability the repository depends on.
    let ns = NamespacedStore::new(
        Store::new(&conn),
        ModuleId("loyalty"),
        Grants::from_manifest_json(ModuleId("loyalty"), include_str!("../manifest.json")),
    );

    // Own table: no grant needed.
    ns.own()
        .query("SELECT 1 FROM loyalty_accounts", [], |row| {
            row.get::<_, i64>(0)
        })
        .expect("loyalty must read its own table");

    // The one granted cross-vertical read: a ReadOnly handle on giftcards.
    ns.read(ModuleId("giftcards"))
        .expect("giftcards is granted")
        .query("SELECT 1 FROM gift_cards", [], |row| row.get::<_, i64>(0))
        .expect("a granted read must work");

    // A write through the granted read handle is refused (ReadOnly posture).
    let err = ns
        .read(ModuleId("giftcards"))
        .expect("giftcards is granted")
        .execute("DELETE FROM gift_cards", [])
        .unwrap_err();
    assert!(
        matches!(err, NamespaceError::Sql(_)),
        "a granted read must not write, got {err:?}"
    );

    // An ungranted foreign table is refused outright.
    let err = ns
        .own()
        .query("SELECT 1 FROM sales", [], |row| row.get::<_, i64>(0))
        .unwrap_err();
    assert!(
        matches!(err, NamespaceError::Foreign { ref table, .. } if table == "sales"),
        "expected Foreign on sales, got {err:?}"
    );
}

// ── Property/invariant: per-identity isolation over a seeded population ──
//
// The roundtrip tests above seed a single row, so a lookup that dropped its
// WHERE clause (returning the first account/card for every identity) or
// swapped the points/lifetime (or initial/current balance) columns would
// still pass. These seeded populations pin exact per-customer / per-card
// projection and aggregate conservation: every lookup returns that
// identity's own figures, the projected sums equal the seeded sums, and
// near-miss identities resolve to nothing.

fn seeded(state: &mut u64) -> u64 {
    // Deterministic LCG; no proptest dev-dependency in this package.
    *state = state
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *state >> 33
}

#[test]
fn account_lookup_is_isolated_per_customer_over_seeded_population() {
    let conn = fresh();
    let mut state = 0x107a_u64;
    let mut expected: Vec<(String, i64, i64)> = Vec::new();
    for i in 0..24 {
        let points = (seeded(&mut state) % 100_000) as i64;
        // Lifetime strictly above points so a column swap cannot pass.
        let lifetime = points + 1 + (seeded(&mut state) % 50_000) as i64;
        let customer = format!("cust-{i}");
        seed_customer(&conn, &customer, "Seeded");
        seed_loyalty_account(&conn, &format!("acct-{i}"), &customer, points, lifetime);
        expected.push((customer, points, lifetime));
    }
    seed_customer(&conn, "cust-no-account", "No Account");
    let repo = LoyaltyRepository::new(&conn);

    let mut projected_total = 0_i64;
    for (customer, points, lifetime) in expected.iter().rev() {
        let acct = repo
            .get_account_by_customer(customer)
            .unwrap()
            .unwrap_or_else(|| panic!("seeded customer {customer} must resolve"));
        assert_eq!(&acct.customer_id, customer);
        assert_eq!(acct.points, *points, "points for {customer}");
        assert_eq!(acct.lifetime_points, *lifetime, "lifetime for {customer}");
        projected_total += acct.points;
    }
    assert_eq!(
        projected_total,
        expected.iter().map(|(_, points, _)| points).sum::<i64>(),
        "projected points must conserve the seeded aggregate"
    );
    // A customer without an account, and near-miss identities, resolve to
    // nothing even though other accounts exist.
    for probe in ["cust-no-account", "cust-", "cust-0-extra", "CUST-0"] {
        assert!(
            repo.get_account_by_customer(probe).unwrap().is_none(),
            "probe {probe:?} must not resolve another customer's account"
        );
    }
}

#[test]
fn gift_card_lookup_is_isolated_per_card_over_seeded_population() {
    let conn = fresh();
    let mut state = 0x61f7_u64;
    let mut expected: Vec<(String, i64, i64, &'static str)> = Vec::new();
    for i in 0..24 {
        let current = (seeded(&mut state) % 90_000) as i64;
        // Initial strictly above current so a column swap cannot pass.
        let initial = current + 1 + (seeded(&mut state) % 10_000) as i64;
        let currency = if i % 2 == 0 { "IDR" } else { "USD" };
        let number = format!("GC-{i:04}");
        conn.execute(
            "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 'active', '', '2025-01-01', '2025-01-01')",
            rusqlite::params![format!("gc-{i}"), number, initial, current, currency],
        )
        .unwrap();
        expected.push((number, initial, current, currency));
    }
    let repo = LoyaltyRepository::new(&conn);

    let mut projected_total = 0_i64;
    for (number, initial, current, currency) in expected.iter().rev() {
        let card = repo
            .get_gift_card_by_number(number)
            .unwrap()
            .unwrap_or_else(|| panic!("seeded card {number} must resolve"));
        assert_eq!(&card.card_number, number);
        assert_eq!(card.initial_balance_minor, *initial, "initial for {number}");
        assert_eq!(card.current_balance_minor, *current, "current for {number}");
        assert_eq!(card.currency, *currency, "currency for {number}");
        projected_total += card.current_balance_minor;
    }
    assert_eq!(
        projected_total,
        expected
            .iter()
            .map(|(_, _, current, _)| current)
            .sum::<i64>(),
        "projected balances must conserve the seeded aggregate"
    );
    for probe in ["GC-", "GC-0000-extra", "gc-0000", "GC-9999"] {
        assert!(
            repo.get_gift_card_by_number(probe).unwrap().is_none(),
            "probe {probe:?} must not resolve another card's balance"
        );
    }
}

// A blank identity is no identity: a stored row keyed by '' (sync/import or
// corruption) must not be resolvable by presenting nothing. For a gift card
// the number is the bearer credential, so resolving '' would project a
// spendable balance to a caller who presented no credential at all.
#[test]
fn blank_customer_identity_never_resolves_an_account() {
    let conn = fresh();
    seed_customer(&conn, "", "Blank");
    seed_loyalty_account(&conn, "acct-blank", "", 777, 777);
    let repo = LoyaltyRepository::new(&conn);
    for probe in ["", "   ", "\t"] {
        assert!(
            repo.get_account_by_customer(probe).unwrap().is_none(),
            "blank probe {probe:?} must not resolve the blank-keyed account"
        );
    }
}

#[test]
fn blank_card_number_never_resolves_a_gift_card() {
    let conn = fresh();
    seed_gift_card(&conn, "gc-blank", "", 50_000, "IDR");
    let repo = LoyaltyRepository::new(&conn);
    for probe in ["", "   ", "\t"] {
        assert!(
            repo.get_gift_card_by_number(probe).unwrap().is_none(),
            "blank probe {probe:?} must not resolve the blank-numbered card"
        );
    }
}

#[test]
fn stored_negative_value_never_projects() {
    let conn = fresh();
    seed_customer(&conn, "cust-neg", "Negative");
    seed_loyalty_account(&conn, "acct-neg", "cust-neg", -500, -500);
    seed_gift_card(&conn, "gc-neg", "GC-NEG", -5000, "USD");
    let repo = LoyaltyRepository::new(&conn);
    // Twin of the core loyalty/gift-card read doors: corrupt stored
    // negative value projects as zero, never as a negative balance.
    let acct = repo.get_account_by_customer("cust-neg").unwrap().unwrap();
    assert_eq!(acct.points, 0);
    assert_eq!(acct.lifetime_points, 0);
    let card = repo.get_gift_card_by_number("GC-NEG").unwrap().unwrap();
    assert_eq!(card.initial_balance_minor, 0);
    assert_eq!(card.current_balance_minor, 0);
}
