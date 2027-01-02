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
fn the_repository_is_scoped_to_its_own_namespace_and_two_grants() {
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

    // The granted cross-vertical reads: ReadOnly handles on giftcards
    // (card balance) and crm (holder-erasure judgement).
    ns.read(ModuleId("giftcards"))
        .expect("giftcards is granted")
        .query("SELECT 1 FROM gift_cards", [], |row| row.get::<_, i64>(0))
        .expect("a granted read must work");
    ns.read(ModuleId("crm"))
        .expect("crm is granted")
        .query("SELECT 1 FROM customers", [], |row| row.get::<_, i64>(0))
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

// ── Mutation pins: full projection, exact identity, error propagation ──
//
// A mutation sweep found survivors the roundtrips above could not see:
// swapping updated_at/created_at (account) or issued_to/issue_date (gift
// card) passed because no test asserted those fields with distinct
// values; dropping trim() from the blank guards passed because the
// stored blank row was keyed by '' while the whitespace probes matched
// no row anyway; and trimming the lookup parameter passed because no
// probe presented a padded real identity.

#[test]
fn account_projection_maps_every_column_to_its_own_field() {
    let conn = fresh();
    seed_customer(&conn, "cust-proj", "Projection");
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points, tier_id, updated_at, created_at)
         VALUES ('acct-proj', 'cust-proj', 111, 2222, NULL, '2026-02-02T00:00:00Z', '2025-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    let repo = LoyaltyRepository::new(&conn);
    let acct = repo.get_account_by_customer("cust-proj").unwrap().unwrap();
    assert_eq!(acct.id, "acct-proj");
    assert_eq!(acct.customer_id, "cust-proj");
    assert_eq!(acct.points, 111);
    assert_eq!(acct.lifetime_points, 2222);
    assert_eq!(acct.tier_id, None);
    assert_eq!(acct.updated_at, "2026-02-02T00:00:00Z");
    assert_eq!(acct.created_at, "2025-01-01T00:00:00Z");
}

#[test]
fn gift_card_projection_maps_every_column_to_its_own_field() {
    let conn = fresh();
    // A real creator row: with created_by seeded NULL, a projection that
    // hardcoded None survived mutation, silently dropping who issued the
    // card (the audit trail for a bearer balance).
    conn.execute(
        "INSERT INTO roles (id, name) VALUES ('role-proj', 'Projection')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id)
         VALUES ('user-proj', 'proj', 'not-used', 'Projection User', 'role-proj')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, expiry_date, created_by, updated_at)
         VALUES ('gc-proj', 'GC-PROJ', 9000, 4000, 'IDR', 'frozen', 'Projection Holder', '2025-03-03', '2027-04-04', 'user-proj', '2026-05-05T00:00:00Z')",
        [],
    )
    .unwrap();
    let repo = LoyaltyRepository::new(&conn);
    let card = repo.get_gift_card_by_number("GC-PROJ").unwrap().unwrap();
    assert_eq!(card.id, "gc-proj");
    assert_eq!(card.card_number, "GC-PROJ");
    assert_eq!(card.initial_balance_minor, 9000);
    assert_eq!(card.current_balance_minor, 4000);
    assert_eq!(card.currency, "IDR");
    assert_eq!(card.status, "frozen");
    assert_eq!(card.issued_to, "Projection Holder");
    assert_eq!(card.issue_date, "2025-03-03");
    assert_eq!(card.expiry_date.as_deref(), Some("2027-04-04"));
    assert_eq!(card.created_by.as_deref(), Some("user-proj"));
    assert_eq!(card.updated_at, "2026-05-05T00:00:00Z");
}

// The blank guard must refuse whitespace identities even when a stored
// row is itself keyed by whitespace (sync/import corruption): for a gift
// card the number is the bearer credential, so resolving a whitespace
// number would project a spendable balance to a caller who presented
// effectively nothing.
#[test]
fn whitespace_keyed_rows_never_resolve() {
    let conn = fresh();
    seed_customer(&conn, "   ", "Whitespace");
    seed_loyalty_account(&conn, "acct-ws", "   ", 888, 888);
    seed_gift_card(&conn, "gc-ws", "   ", 60_000, "IDR");
    let repo = LoyaltyRepository::new(&conn);
    assert!(repo.get_account_by_customer("   ").unwrap().is_none());
    assert!(repo.get_gift_card_by_number("   ").unwrap().is_none());
}

// Lookup is by exact identity: a padded presentation of a real customer
// id or card number is a different identity and must not resolve, so a
// caller cannot reach an account or a bearer balance through a
// whitespace-wrapped credential the issuer never issued.
#[test]
fn padded_identity_never_resolves_the_real_row() {
    let conn = fresh();
    seed_customer(&conn, "cust-exact", "Exact");
    seed_loyalty_account(&conn, "acct-exact", "cust-exact", 500, 2000);
    seed_gift_card(&conn, "gc-exact", "GC-EXACT", 50_000, "IDR");
    let repo = LoyaltyRepository::new(&conn);
    for probe in [" cust-exact", "cust-exact ", " cust-exact "] {
        assert!(
            repo.get_account_by_customer(probe).unwrap().is_none(),
            "padded probe {probe:?} must not resolve the account"
        );
    }
    for probe in [" GC-EXACT", "GC-EXACT ", " GC-EXACT "] {
        assert!(
            repo.get_gift_card_by_number(probe).unwrap().is_none(),
            "padded probe {probe:?} must not resolve the card"
        );
    }
}

// A stored value that cannot be read as its column type is corruption
// the caller must see as an error, never as "no account/card" — a
// swallowed error would present a real balance as absent.
#[test]
fn unreadable_stored_value_propagates_as_error() {
    let conn = fresh();
    seed_customer(&conn, "cust-corrupt", "Corrupt");
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points) VALUES ('acct-corrupt', 'cust-corrupt', 'not-a-number', 10)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-corrupt', 'GC-CORRUPT', 1000, 'not-a-number', 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();
    let repo = LoyaltyRepository::new(&conn);
    assert!(matches!(
        repo.get_account_by_customer("cust-corrupt"),
        Err(LoyaltyError::Db(_))
    ));
    assert!(matches!(
        repo.get_gift_card_by_number("GC-CORRUPT"),
        Err(LoyaltyError::Db(_))
    ));
}

// ── Property/invariant: balance projection over the full stored range ──
//
// Earn/redeem/expire maintain the stored balance in core; this module's
// read door is where that balance is projected to callers. Conservation
// at this seam: a non-negative stored balance projects exactly (no points
// or minor units created or lost in projection, including at i64::MAX),
// and a corrupt negative stored balance projects as zero — never negative
// (a negative projection would let a later redeem check compare against
// a balance below zero) and never wrapped (i64::MIN must not become a
// large positive balance). The seeded population above only samples
// small non-negative values and the negative pin a single -500, so the
// extremes and the negative half of the range were unpinned.

fn full_range_values() -> Vec<i64> {
    let mut values = vec![
        i64::MIN,
        i64::MIN + 1,
        -1_000_000,
        -1,
        0,
        1,
        1_000_000,
        i64::MAX - 1,
        i64::MAX,
    ];
    let mut state = 0xba1a_u64;
    for _ in 0..32 {
        // Two 31-bit draws combined give a full-range i64, sign included.
        let bits = (seeded(&mut state) << 33) | seeded(&mut state);
        values.push(bits as i64);
    }
    values
}

#[test]
fn account_balance_projection_conserves_and_never_goes_negative_over_full_range() {
    let conn = fresh();
    let values = full_range_values();
    for (i, value) in values.iter().enumerate() {
        let customer = format!("cust-range-{i}");
        seed_customer(&conn, &customer, "Range");
        // Points and lifetime carry opposite signs (except at the
        // extremes, where negation would overflow) so each column's
        // projection is pinned independently of the other.
        let lifetime = value.checked_neg().unwrap_or(*value);
        seed_loyalty_account(
            &conn,
            &format!("acct-range-{i}"),
            &customer,
            *value,
            lifetime,
        );
    }
    let repo = LoyaltyRepository::new(&conn);
    for (i, value) in values.iter().enumerate() {
        let lifetime = value.checked_neg().unwrap_or(*value);
        // Opposite signs put half the rows over the earned ceiling:
        // clamped points above clamped lifetime refuse as unearned,
        // the rest conserve each column's clamped projection.
        if (*value).max(0) > lifetime.max(0) {
            let err = repo
                .get_account_by_customer(&format!("cust-range-{i}"))
                .unwrap_err();
            assert!(
                matches!(err, LoyaltyError::Validation { field, .. } if field == "points"),
                "unearned points for stored {value}/{lifetime} must refuse, got {err:?}"
            );
            continue;
        }
        let acct = repo
            .get_account_by_customer(&format!("cust-range-{i}"))
            .unwrap()
            .unwrap_or_else(|| panic!("seeded customer cust-range-{i} must resolve"));
        assert_eq!(acct.points, (*value).max(0), "points for stored {value}");
        assert_eq!(
            acct.lifetime_points,
            lifetime.max(0),
            "lifetime for stored {lifetime}"
        );
        assert!(acct.points >= 0 && acct.lifetime_points >= 0);
    }
}

#[test]
fn gift_card_balance_projection_conserves_and_never_goes_negative_over_full_range() {
    let conn = fresh();
    let values = full_range_values();
    for (i, value) in values.iter().enumerate() {
        let initial = value.checked_neg().unwrap_or(*value);
        conn.execute(
            "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
            rusqlite::params![format!("gc-range-{i}"), format!("GC-RANGE-{i}"), initial, value],
        )
        .unwrap();
    }
    let repo = LoyaltyRepository::new(&conn);
    for (i, value) in values.iter().enumerate() {
        let card = repo
            .get_gift_card_by_number(&format!("GC-RANGE-{i}"))
            .unwrap()
            .unwrap_or_else(|| panic!("seeded card GC-RANGE-{i} must resolve"));
        let initial = value.checked_neg().unwrap_or(*value);
        assert_eq!(
            card.current_balance_minor,
            (*value).max(0),
            "current for stored {value}"
        );
        assert_eq!(
            card.initial_balance_minor,
            initial.max(0),
            "initial for stored {initial}"
        );
        assert!(card.current_balance_minor >= 0 && card.initial_balance_minor >= 0);
    }
}

// ── Mutation pins: guard boundary and Unicode blank identities ─────────
//
// A mutation sweep found survivors in the blank-identity guards:
// widening the guard to `trim().len() <= 1` passed because no test
// presented a single-character identity, and narrowing it to
// `trim_matches(' ')` or `trim_ascii()` passed because the stored
// whitespace-keyed rows were keyed by ASCII spaces, which every
// variant trims. A one-character customer id or card number is a real
// identity and must resolve its own balance; a row keyed by Unicode
// whitespace (sync/import corruption) is still keyed by nothing and
// must never resolve — for a gift card the number is the bearer
// credential, so resolving it would project a spendable balance to a
// caller who presented effectively nothing.
#[test]
fn single_character_identity_resolves_its_own_balance() {
    let conn = fresh();
    seed_customer(&conn, "x", "Single");
    seed_loyalty_account(&conn, "acct-x", "x", 42, 4242);
    seed_gift_card(&conn, "gc-7", "7", 7000, "IDR");
    let repo = LoyaltyRepository::new(&conn);
    let acct = repo.get_account_by_customer("x").unwrap().unwrap();
    assert_eq!(acct.points, 42);
    assert_eq!(acct.lifetime_points, 4242);
    let card = repo.get_gift_card_by_number("7").unwrap().unwrap();
    assert_eq!(card.current_balance_minor, 7000);
}

#[test]
fn unicode_whitespace_keyed_rows_never_resolve() {
    let conn = fresh();
    // U+00A0 NO-BREAK SPACE and U+2003 EM SPACE: whitespace to
    // `str::trim`, invisible to an ASCII-only or space-only guard.
    for (i, blank) in ["\u{00a0}", "\u{2003}", "\u{00a0}\u{2003}"]
        .iter()
        .enumerate()
    {
        seed_customer(&conn, blank, "Unicode Blank");
        seed_loyalty_account(&conn, &format!("acct-ublank-{i}"), blank, 999, 999);
        seed_gift_card(&conn, &format!("gc-ublank-{i}"), blank, 90_000, "IDR");
    }
    let repo = LoyaltyRepository::new(&conn);
    for blank in ["\u{00a0}", "\u{2003}", "\u{00a0}\u{2003}"] {
        assert!(
            repo.get_account_by_customer(blank).unwrap().is_none(),
            "unicode-blank probe {blank:?} must not resolve an account"
        );
        assert!(
            repo.get_gift_card_by_number(blank).unwrap().is_none(),
            "unicode-blank probe {blank:?} must not resolve a gift card"
        );
    }
}

// ── Failure injection / replay: exact identity, purity, error surface ──
//
// The identity pins above cover blank, padded, case and near-miss
// probes, but not pattern or injection probes: a lookup that matched
// with LIKE (or interpolated the identity into SQL) would resolve a
// real balance for "%" or "' OR '1'='1" — for a gift card that is a
// bearer credential nobody issued. Repeated lookups must also be
// pure replay: reading a balance never moves it, even when the stored
// value is corrupt-negative and the projection clamps it. And a
// storage failure (table gone) must surface as an error, never as
// Ok(None) presenting a real balance as absent.

#[test]
fn wildcard_and_injection_identities_never_resolve() {
    let conn = fresh();
    seed_customer(&conn, "cust-real", "Real");
    seed_loyalty_account(&conn, "acct-real", "cust-real", 500, 2000);
    seed_gift_card(&conn, "gc-real", "GC-REAL", 50_000, "IDR");
    let repo = LoyaltyRepository::new(&conn);
    for probe in [
        "%",
        "_",
        "cust-%",
        "cust-rea_",
        "' OR '1'='1",
        "cust-real'--",
        "cust-real\0junk",
    ] {
        assert!(
            repo.get_account_by_customer(probe).unwrap().is_none(),
            "pattern/injection probe {probe:?} must not resolve an account"
        );
    }
    for probe in ["%", "_", "GC-%", "GC-REA_", "' OR '1'='1", "GC-REAL\0junk"] {
        assert!(
            repo.get_gift_card_by_number(probe).unwrap().is_none(),
            "pattern/injection probe {probe:?} must not resolve a gift card"
        );
    }
    // The exact identities still resolve after the hostile probes.
    assert_eq!(
        repo.get_account_by_customer("cust-real")
            .unwrap()
            .unwrap()
            .points,
        500
    );
    assert_eq!(
        repo.get_gift_card_by_number("GC-REAL")
            .unwrap()
            .unwrap()
            .current_balance_minor,
        50_000
    );
}

#[test]
fn repeated_lookups_are_pure_and_idempotent() {
    let conn = fresh();
    seed_customer(&conn, "cust-pure", "Pure");
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points, updated_at, created_at)
         VALUES ('acct-pure', 'cust-pure', -500, 2000, '2026-01-01T00:00:00Z', '2025-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-pure', 'GC-PURE', 9000, 4000, 'IDR', 'active', '', '2025-01-01', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    let repo = LoyaltyRepository::new(&conn);

    for _ in 0..3 {
        // Interleave refused probes: a refused lookup must not move
        // anything either.
        assert!(repo.get_account_by_customer("%").unwrap().is_none());
        assert!(repo.get_gift_card_by_number("").unwrap().is_none());
        let acct = repo.get_account_by_customer("cust-pure").unwrap().unwrap();
        assert_eq!(acct.points, 0, "corrupt negative projects as zero");
        assert_eq!(acct.lifetime_points, 2000);
        let card = repo.get_gift_card_by_number("GC-PURE").unwrap().unwrap();
        assert_eq!(card.current_balance_minor, 4000);
        assert_eq!(card.initial_balance_minor, 9000);
    }

    // Stored rows are byte-identical after the replays: the read door
    // neither repairs the corrupt value in place nor stamps it.
    let (points, updated_at): (i64, String) = conn
        .query_row(
            "SELECT points, updated_at FROM loyalty_accounts WHERE id = 'acct-pure'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(points, -500);
    assert_eq!(updated_at, "2026-01-01T00:00:00Z");
    let (current, card_updated_at): (i64, String) = conn
        .query_row(
            "SELECT current_balance_minor, updated_at FROM gift_cards WHERE id = 'gc-pure'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(current, 4000);
    assert_eq!(card_updated_at, "2026-01-01T00:00:00Z");
}

#[test]
fn missing_table_propagates_as_error_not_absence() {
    let conn = fresh();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE loyalty_accounts;")
        .unwrap();
    let repo = LoyaltyRepository::new(&conn);
    assert!(
        matches!(
            repo.get_account_by_customer("cust-any"),
            Err(LoyaltyError::Db(_))
        ),
        "a gone loyalty_accounts table is an error, not no account"
    );

    let conn = fresh();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE gift_cards;")
        .unwrap();
    let repo = LoyaltyRepository::new(&conn);
    assert!(
        matches!(
            repo.get_gift_card_by_number("GC-ANY"),
            Err(LoyaltyError::Db(_))
        ),
        "a gone gift_cards table is an error, not no card"
    );
}

#[test]
fn lookup_reflects_transaction_commit_and_rollback() {
    let conn = fresh();
    let repo = LoyaltyRepository::new(&conn);

    // An earn-side insert that rolls back must leave no resolvable
    // balance behind; the same insert committed resolves, and replay
    // of the lookup after commit is stable.
    conn.execute_batch("BEGIN").unwrap();
    seed_customer(&conn, "cust-tx", "Tx");
    seed_loyalty_account(&conn, "acct-tx", "cust-tx", 700, 700);
    assert_eq!(
        repo.get_account_by_customer("cust-tx")
            .unwrap()
            .unwrap()
            .points,
        700
    );
    conn.execute_batch("ROLLBACK").unwrap();
    assert!(
        repo.get_account_by_customer("cust-tx").unwrap().is_none(),
        "rolled-back account must not resolve"
    );

    conn.execute_batch("BEGIN").unwrap();
    seed_customer(&conn, "cust-tx", "Tx");
    seed_loyalty_account(&conn, "acct-tx", "cust-tx", 700, 700);
    conn.execute_batch("COMMIT").unwrap();
    for _ in 0..2 {
        assert_eq!(
            repo.get_account_by_customer("cust-tx")
                .unwrap()
                .unwrap()
                .points,
            700
        );
    }
}

// ── Invariant: identity is exact and unambiguous ────────────────────────
//
// The padded/wildcard pins above cover whitespace-wrapped and pattern
// probes, but not case: a lookup that folded case (COLLATE NOCASE, or
// upper-casing the presented identity) would resolve a bearer gift card
// for a credential variant the issuer never issued, and would conflate
// two stored identities that differ only by case into whichever row the
// scan hits first — projecting one holder's balance to another. The
// schema's UNIQUE(customer_id) / UNIQUE(card_number) is the other half:
// a replayed account/card creation must be refused by the database so
// the lookup can never become ambiguous, and the refused replay must
// leave the original balance untouched.
#[test]
fn case_distinct_identities_resolve_only_their_own_balance() {
    let conn = fresh();
    seed_customer(&conn, "cust-Case", "Upper");
    seed_customer(&conn, "cust-case", "Lower");
    seed_loyalty_account(&conn, "acct-upper", "cust-Case", 111, 1111);
    seed_loyalty_account(&conn, "acct-lower", "cust-case", 222, 2222);
    seed_gift_card(&conn, "gc-upper", "GC-Case", 11_100, "IDR");
    seed_gift_card(&conn, "gc-lower", "gc-case", 22_200, "IDR");
    let repo = LoyaltyRepository::new(&conn);

    let upper = repo.get_account_by_customer("cust-Case").unwrap().unwrap();
    assert_eq!(upper.id, "acct-upper");
    assert_eq!(upper.points, 111);
    let lower = repo.get_account_by_customer("cust-case").unwrap().unwrap();
    assert_eq!(lower.id, "acct-lower");
    assert_eq!(lower.points, 222);
    // A case variant that was never issued resolves nothing.
    assert!(repo.get_account_by_customer("CUST-CASE").unwrap().is_none());
    assert!(repo.get_account_by_customer("Cust-Case").unwrap().is_none());

    let card_upper = repo.get_gift_card_by_number("GC-Case").unwrap().unwrap();
    assert_eq!(card_upper.id, "gc-upper");
    assert_eq!(card_upper.current_balance_minor, 11_100);
    let card_lower = repo.get_gift_card_by_number("gc-case").unwrap().unwrap();
    assert_eq!(card_lower.id, "gc-lower");
    assert_eq!(card_lower.current_balance_minor, 22_200);
    assert!(repo.get_gift_card_by_number("GC-CASE").unwrap().is_none());
    assert!(repo.get_gift_card_by_number("Gc-Case").unwrap().is_none());
}

#[test]
fn duplicate_identity_replay_is_refused_and_balance_unchanged() {
    let conn = fresh();
    seed_customer(&conn, "cust-dup", "Dup");
    seed_loyalty_account(&conn, "acct-dup", "cust-dup", 500, 2000);
    seed_gift_card(&conn, "gc-dup", "GC-DUP", 50_000, "IDR");

    // Replayed creation under a fresh row id but the same identity: the
    // UNIQUE constraint must refuse it, or the exact-identity lookup
    // above would silently pick an arbitrary one of two balances.
    let account_replay = conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points) VALUES ('acct-dup-2', 'cust-dup', 999_999, 999_999)",
        [],
    );
    assert!(
        matches!(
            account_replay,
            Err(rusqlite::Error::SqliteFailure(ref e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation
        ),
        "duplicate customer_id must be a constraint violation, got {account_replay:?}"
    );
    let card_replay = conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-dup-2', 'GC-DUP', 999_999, 999_999, 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    );
    assert!(
        matches!(
            card_replay,
            Err(rusqlite::Error::SqliteFailure(ref e, _))
                if e.code == rusqlite::ErrorCode::ConstraintViolation
        ),
        "duplicate card_number must be a constraint violation, got {card_replay:?}"
    );

    // The refused replays created no points or minor units: the original
    // balances still project exactly.
    let repo = LoyaltyRepository::new(&conn);
    let acct = repo.get_account_by_customer("cust-dup").unwrap().unwrap();
    assert_eq!(acct.id, "acct-dup");
    assert_eq!(acct.points, 500);
    assert_eq!(acct.lifetime_points, 2000);
    let card = repo.get_gift_card_by_number("GC-DUP").unwrap().unwrap();
    assert_eq!(card.id, "gc-dup");
    assert_eq!(card.current_balance_minor, 50_000);
    assert_eq!(card.initial_balance_minor, 50_000);
}

// ── Invariant: credential namespace is not the row-id namespace ────────
//
// The account lookup keys on customer_id and the gift-card lookup on
// card_number (the bearer credential). A WHERE widened to also match the
// row id -- the shape the core gift-card door uses -- would resolve a
// balance to whoever presents an internal id (ids leak into logs,
// receipts and sync payloads; the card number is the secret), and when
// one holder's id equals another holder's credential it would project
// whichever row the scan hits first: one holder's points/minor units
// spendable by another. No earlier probe ever equalled a stored id, so
// that mutant survived. Seed the collision directly: the first row's id
// is the second holder's credential, and only the credential match may
// resolve.
#[test]
fn row_id_never_resolves_another_holders_balance() {
    let conn = fresh();
    seed_customer(&conn, "cust-a", "A");
    seed_customer(&conn, "cust-b", "B");
    // Account A's row id is customer B's id; B's own account holds 222.
    seed_loyalty_account(&conn, "cust-b", "cust-a", 111, 1111);
    seed_loyalty_account(&conn, "acct-b", "cust-b", 222, 2222);
    // Card A's row id is card B's number; B's card holds 22_200.
    seed_gift_card(&conn, "GC-B", "GC-A", 11_100, "IDR");
    seed_gift_card(&conn, "gc-b", "GC-B", 22_200, "IDR");
    let repo = LoyaltyRepository::new(&conn);

    let acct = repo.get_account_by_customer("cust-b").unwrap().unwrap();
    assert_eq!(acct.id, "acct-b", "customer_id match, never the id match");
    assert_eq!(acct.points, 222);
    assert_eq!(acct.lifetime_points, 2222);

    let card = repo.get_gift_card_by_number("GC-B").unwrap().unwrap();
    assert_eq!(card.id, "gc-b", "card_number match, never the id match");
    assert_eq!(card.current_balance_minor, 22_200);

    // A bare row id with no credential twin resolves nothing at all.
    assert!(repo.get_account_by_customer("acct-b").unwrap().is_none());
    assert!(repo.get_gift_card_by_number("gc-b").unwrap().is_none());
}

// ── Invariant: terminal-state cards still report their balance ─────────
//
// Expiry and redemption are spend-side refusals, enforced where value
// leaves the card; this read door is how an operator sees what value a
// card still carries. A lookup that filtered to spendable statuses, or
// zeroed the balance of a non-active card, would make the remaining
// minor units on an expired or redeemed card vanish from view — the
// exact figure a refund, reissue or breakage decision is made from.
// The frozen-card projection above cannot kill that mutant class: no
// test seeded an `expired` or `redeemed` row, and the only past-expiry
// seed carries status `active` with no balance assertion. Seed all
// three shapes with distinct remaining balances and assert the door
// reports each one exactly, status and expiry included.
#[test]
fn terminal_state_cards_still_report_their_remaining_balance() {
    let conn = fresh();
    for (id, number, initial, current, status, expiry) in [
        (
            "gc-expired",
            "GC-EXPIRED",
            9_000,
            4_000,
            "expired",
            Some("2020-01-01"),
        ),
        ("gc-redeemed", "GC-REDEEMED", 7_000, 1_500, "redeemed", None),
        // Past its expiry date but never transitioned: the stored status
        // and date project verbatim; judging expiry is the spend door's
        // job, not a reason for the balance to disappear here.
        (
            "gc-stale-active",
            "GC-STALE",
            5_000,
            2_500,
            "active",
            Some("2020-06-01"),
        ),
    ] {
        conn.execute(
            "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, expiry_date, updated_at)
             VALUES (?1, ?2, ?3, ?4, 'IDR', ?5, '', '2019-01-01', ?6, '2026-01-01')",
            rusqlite::params![id, number, initial, current, status, expiry],
        )
        .unwrap();
    }
    let repo = LoyaltyRepository::new(&conn);

    let expired = repo.get_gift_card_by_number("GC-EXPIRED").unwrap().unwrap();
    assert_eq!(expired.id, "gc-expired");
    assert_eq!(expired.status, "expired");
    assert_eq!(expired.initial_balance_minor, 9_000);
    assert_eq!(expired.current_balance_minor, 4_000);
    assert_eq!(expired.expiry_date.as_deref(), Some("2020-01-01"));

    let redeemed = repo
        .get_gift_card_by_number("GC-REDEEMED")
        .unwrap()
        .unwrap();
    assert_eq!(redeemed.id, "gc-redeemed");
    assert_eq!(redeemed.status, "redeemed");
    assert_eq!(redeemed.initial_balance_minor, 7_000);
    assert_eq!(redeemed.current_balance_minor, 1_500);
    assert_eq!(redeemed.expiry_date, None);

    let stale = repo.get_gift_card_by_number("GC-STALE").unwrap().unwrap();
    assert_eq!(stale.id, "gc-stale-active");
    assert_eq!(stale.status, "active");
    assert_eq!(stale.current_balance_minor, 2_500);
    assert_eq!(stale.expiry_date.as_deref(), Some("2020-06-01"));
}

// ── Invariant: a non-integer stored balance is corruption, not a balance ─
//
// The columns are INTEGER but the table is not STRICT and carries no
// typeof CHECK, so sync/import corruption can store a REAL in a balance
// column (INTEGER affinity only converts values that convert losslessly).
// A REAL balance has no exact points/minor-unit meaning: projecting it
// through an i64 read would silently truncate 500.9 to 500, and a huge
// REAL (1e30) would saturate to i64::MAX — minting a spendable balance
// out of corrupt storage. Like the unreadable-text pin above, every
// balance column must surface this as an error, never as a number.
#[test]
fn non_integer_stored_balance_propagates_as_error() {
    let conn = fresh();
    seed_customer(&conn, "cust-real-points", "Real Points");
    seed_customer(&conn, "cust-real-lifetime", "Real Lifetime");
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points)
         VALUES ('acct-real-points', 'cust-real-points', 500.9, 2000)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points)
         VALUES ('acct-real-lifetime', 'cust-real-lifetime', 500, 2000.9)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-real-initial', 'GC-REAL-INITIAL', 9000.9, 4000, 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-real-current', 'GC-REAL-CURRENT', 9000, 1e30, 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();

    // The seeds really are stored as REAL, or this test proves nothing.
    for (table, column, id) in [
        ("loyalty_accounts", "points", "acct-real-points"),
        ("loyalty_accounts", "lifetime_points", "acct-real-lifetime"),
        ("gift_cards", "initial_balance_minor", "gc-real-initial"),
        ("gift_cards", "current_balance_minor", "gc-real-current"),
    ] {
        let stored_type: String = conn
            .query_row(
                &format!("SELECT typeof({column}) FROM {table} WHERE id = ?1"),
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored_type, "real", "{table}.{column} seed must store REAL");
    }

    let repo = LoyaltyRepository::new(&conn);
    assert!(
        matches!(
            repo.get_account_by_customer("cust-real-points"),
            Err(LoyaltyError::Db(_))
        ),
        "REAL points must error, not truncate to a balance"
    );
    assert!(
        matches!(
            repo.get_account_by_customer("cust-real-lifetime"),
            Err(LoyaltyError::Db(_))
        ),
        "REAL lifetime_points must error, not truncate to a balance"
    );
    assert!(
        matches!(
            repo.get_gift_card_by_number("GC-REAL-INITIAL"),
            Err(LoyaltyError::Db(_))
        ),
        "REAL initial balance must error, not truncate to a balance"
    );
    assert!(
        matches!(
            repo.get_gift_card_by_number("GC-REAL-CURRENT"),
            Err(LoyaltyError::Db(_))
        ),
        "huge REAL current balance must error, not saturate to i64::MAX"
    );
}

// ── Mutation pin: identity is byte-exact, never NUL-truncated ──────────
//
// The exact-identity pins above cover blank, padded, case, wildcard and
// row-id probes, but none carries an embedded NUL. A lookup that treated
// the presented identity as a C string (truncating at the first NUL, as
// a CString/FFI-shaped refactor would) passed every existing test, yet
// it widens a bearer credential: presenting "GC-NUL\0junk" — a number
// the issuer never issued — would resolve the real card's spendable
// balance, and a customer probe with a NUL suffix would resolve another
// holder's points. Identity comparison must stay byte-exact over the
// whole string: the NUL-bearing twin row resolves only to itself, and
// NUL-suffixed probes of the plain row resolve to nothing.

#[test]
fn nul_suffix_never_truncates_identity_to_the_real_row() {
    let conn = fresh();
    seed_customer(&conn, "cust-nul", "Plain");
    seed_customer(&conn, "cust-nul\u{0}twin", "Nul Twin");
    seed_loyalty_account(&conn, "acct-nul", "cust-nul", 1_111, 1_111);
    seed_loyalty_account(&conn, "acct-nul-twin", "cust-nul\u{0}twin", 2_222, 2_222);
    seed_gift_card(&conn, "gc-nul", "GC-NUL", 11_100, "IDR");
    seed_gift_card(&conn, "gc-nul-twin", "GC-NUL\u{0}TWIN", 22_200, "IDR");

    let repo = LoyaltyRepository::new(&conn);

    // Each stored identity resolves to its own balance, byte-exact.
    let plain = repo.get_account_by_customer("cust-nul").unwrap().unwrap();
    assert_eq!(plain.id, "acct-nul");
    assert_eq!(plain.points, 1_111);
    let twin = repo
        .get_account_by_customer("cust-nul\u{0}twin")
        .unwrap()
        .unwrap();
    assert_eq!(twin.id, "acct-nul-twin");
    assert_eq!(twin.points, 2_222);
    let card = repo.get_gift_card_by_number("GC-NUL").unwrap().unwrap();
    assert_eq!(card.id, "gc-nul");
    assert_eq!(card.current_balance_minor, 11_100);
    let card_twin = repo
        .get_gift_card_by_number("GC-NUL\u{0}TWIN")
        .unwrap()
        .unwrap();
    assert_eq!(card_twin.id, "gc-nul-twin");
    assert_eq!(card_twin.current_balance_minor, 22_200);

    // A NUL suffix on the plain identity is a different, unissued
    // identity: it must not truncate onto the plain row's balance.
    for probe in ["cust-nul\u{0}", "cust-nul\u{0}junk"] {
        assert!(
            repo.get_account_by_customer(probe).unwrap().is_none(),
            "NUL-suffixed probe {probe:?} must not resolve the plain account"
        );
    }
    for probe in ["GC-NUL\u{0}", "GC-NUL\u{0}junk"] {
        assert!(
            repo.get_gift_card_by_number(probe).unwrap().is_none(),
            "NUL-suffixed probe {probe:?} must not resolve the plain gift card"
        );
    }
}

// ── Invariant: BLOB-typed stored balances are corruption, never a number ──
//
// SQLite storage classes: the TEXT pin above covers unreadable text and
// the REAL pin covers non-integer reals, but a BLOB in an INTEGER column
// (INTEGER affinity never converts a blob) was the unpinned class. Blob
// bytes that spell a number ("500") or encode one big-endian must not be
// coerced into a spendable balance by any read-door refactor (CAST,
// Value matching, byte parsing): like every other corrupt storage class,
// each balance column surfaces Err(Db), never a projected number and
// never absence.
#[test]
fn blob_stored_balance_propagates_as_error() {
    let conn = fresh();
    seed_customer(&conn, "cust-blob-points", "Blob Points");
    seed_customer(&conn, "cust-blob-lifetime", "Blob Lifetime");
    // x'353030' is the ASCII bytes of "500"; x'000001f4' is 500 big-endian.
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points)
         VALUES ('acct-blob-points', 'cust-blob-points', x'353030', 2000)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points)
         VALUES ('acct-blob-lifetime', 'cust-blob-lifetime', 500, x'000001f4')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-blob-initial', 'GC-BLOB-INITIAL', x'39303030', 4000, 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-blob-current', 'GC-BLOB-CURRENT', 9000, x'353030', 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();

    // The seeds really are stored as BLOB, or this test proves nothing.
    for (table, column, id) in [
        ("loyalty_accounts", "points", "acct-blob-points"),
        ("loyalty_accounts", "lifetime_points", "acct-blob-lifetime"),
        ("gift_cards", "initial_balance_minor", "gc-blob-initial"),
        ("gift_cards", "current_balance_minor", "gc-blob-current"),
    ] {
        let stored_type: String = conn
            .query_row(
                &format!("SELECT typeof({column}) FROM {table} WHERE id = ?1"),
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored_type, "blob", "{table}.{column} seed must store BLOB");
    }

    let repo = LoyaltyRepository::new(&conn);
    assert!(
        matches!(
            repo.get_account_by_customer("cust-blob-points"),
            Err(LoyaltyError::Db(_))
        ),
        "BLOB points must error, not coerce to a balance"
    );
    assert!(
        matches!(
            repo.get_account_by_customer("cust-blob-lifetime"),
            Err(LoyaltyError::Db(_))
        ),
        "BLOB lifetime_points must error, not coerce to a balance"
    );
    assert!(
        matches!(
            repo.get_gift_card_by_number("GC-BLOB-INITIAL"),
            Err(LoyaltyError::Db(_))
        ),
        "BLOB initial balance must error, not coerce to a balance"
    );
    assert!(
        matches!(
            repo.get_gift_card_by_number("GC-BLOB-CURRENT"),
            Err(LoyaltyError::Db(_))
        ),
        "BLOB current balance must error, not coerce to a balance"
    );
}

// ── Invariant: an invisible-only identity is still no identity ─────────
//
// The blank guards above key on `str::trim`, which only removes Unicode
// whitespace. Format characters (the set the QRIS notification parser
// already treats as invisible: U+00AD, U+200B..U+200D, U+2060, U+FEFF)
// and control characters are not whitespace, so a row keyed by nothing
// but invisible characters — sync/import corruption, the same source
// as the whitespace-keyed rows — passes the guard and resolves its
// balance to whoever presents that invisible string. For a gift card
// the number is the bearer credential: an effectively blank credential
// must never project a spendable balance, and the same holds for a
// customer's points. An identity carrying a visible character alongside
// a format character stays a real, byte-exact identity.
#[test]
fn invisible_only_identity_never_resolves_a_balance() {
    let conn = fresh();
    let invisibles = [
        "\u{00ad}",
        "\u{200b}",
        "\u{200c}",
        "\u{200d}",
        "\u{2060}",
        "\u{feff}",
        "\u{0001}",
        " \u{200b}\u{feff} ",
    ];
    for (i, blank) in invisibles.iter().enumerate() {
        seed_customer(&conn, blank, "Invisible Blank");
        seed_loyalty_account(&conn, &format!("acct-iblank-{i}"), blank, 999, 999);
        seed_gift_card(&conn, &format!("gc-iblank-{i}"), blank, 90_000, "IDR");
    }
    // Visible character plus a format character: a real identity that
    // must still resolve byte-exactly, never stripped onto a twin.
    seed_customer(&conn, "cust-\u{200b}vis", "Visible");
    seed_loyalty_account(&conn, "acct-vis", "cust-\u{200b}vis", 321, 4321);
    seed_gift_card(&conn, "gc-vis", "GC-\u{200b}VIS", 12_300, "IDR");

    let repo = LoyaltyRepository::new(&conn);
    for blank in invisibles {
        assert!(
            repo.get_account_by_customer(blank).unwrap().is_none(),
            "invisible-only probe {blank:?} must not resolve an account"
        );
        assert!(
            repo.get_gift_card_by_number(blank).unwrap().is_none(),
            "invisible-only probe {blank:?} must not resolve a gift card"
        );
    }
    let acct = repo
        .get_account_by_customer("cust-\u{200b}vis")
        .unwrap()
        .unwrap();
    assert_eq!(acct.id, "acct-vis");
    assert_eq!(acct.points, 321);
    let card = repo
        .get_gift_card_by_number("GC-\u{200b}VIS")
        .unwrap()
        .unwrap();
    assert_eq!(card.id, "gc-vis");
    assert_eq!(card.current_balance_minor, 12_300);
}

// ── Invariant: BLOB-typed spend-decision text is corruption, not a card ──
//
// The balance columns already refuse BLOB storage (above), but the text
// columns that decide spendability were never probed: a gift card's
// `currency` and an account's `tier_id` (the earning
// multiplier key). The tables are not STRICT, so sync/import corruption
// can store BLOB bytes in those TEXT columns — x'494452' is the
// ASCII bytes of "IDR". (The third spend-decision column, `status`,
// carries a CHECK vocabulary, so BLOB storage there is refused by the
// schema itself and needs no pin.) A projection that coerced or
// defaulted such a value instead of erroring would present a card
// whose currency was never established as an ordinary card,
// and an account under a tier it may not hold. Like the balance pins,
// every such column must surface as an error, never as a value.
#[test]
fn blob_stored_spend_decision_text_propagates_as_error() {
    let conn = fresh();
    seed_customer(&conn, "cust-blob-tier", "Blob Tier");
    // FK enforcement would refuse the corrupt tier reference at insert;
    // the corruption this pins arrives through paths that bypass it.
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points, tier_id)
         VALUES ('acct-blob-tier', 'cust-blob-tier', 500, 2000, x'746965722d676f6c64')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-blob-currency', 'GC-BLOB-CURRENCY', 9000, 9000, x'494452', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();

    // The seeds really are stored as BLOB, or this test proves nothing.
    for (table, column, id) in [
        ("loyalty_accounts", "tier_id", "acct-blob-tier"),
        ("gift_cards", "currency", "gc-blob-currency"),
    ] {
        let stored_type: String = conn
            .query_row(
                &format!("SELECT typeof({column}) FROM {table} WHERE id = ?1"),
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored_type, "blob", "{table}.{column} seed must store BLOB");
    }

    let repo = LoyaltyRepository::new(&conn);
    assert!(
        matches!(
            repo.get_account_by_customer("cust-blob-tier"),
            Err(LoyaltyError::Db(_))
        ),
        "BLOB tier_id must error, not project an account under a coerced tier"
    );
    assert!(
        matches!(
            repo.get_gift_card_by_number("GC-BLOB-CURRENCY"),
            Err(LoyaltyError::Db(_))
        ),
        "BLOB currency must error, not project a card in a coerced currency"
    );
}

// ── Invariant: a BLOB-keyed identity row never resolves or poisons ────
//
// The BLOB pins above cover balance and spend-decision columns, but not
// the identity columns themselves. The tables are not STRICT, so
// sync/import corruption can store the credential as BLOB bytes
// (x'637573742d...' is the ASCII spelling of the text identity).
// SQLite equality is storage-class exact, so today a text probe never
// matches a blob-keyed row — but UNIQUE(customer_id) /
// UNIQUE(card_number) also treat the two storage classes as distinct
// values, so a blob-keyed twin carrying a huge balance can coexist
// with the legitimate text-keyed row. A lookup refactor that coerced
// the stored identity (CAST(customer_id AS TEXT) = ?1, the shape a
// numeric-card-number fix would take) would then match both rows and
// project whichever the scan hits first — one holder's points or
// minor units spendable by another, or a corruption error poisoning
// the legitimate holder's lookup. The text identity must resolve only
// its own row, and a blob-only identity must resolve nothing.
#[test]
fn blob_keyed_identity_never_resolves_or_poisons_the_text_twin() {
    let conn = fresh();
    seed_customer(&conn, "cust-blobid", "Text Twin");
    seed_loyalty_account(&conn, "acct-text", "cust-blobid", 500, 2000);
    seed_gift_card(&conn, "gc-text", "GC-BLOBID", 50_000, "IDR");
    // FK enforcement would refuse the blob customer reference at
    // insert; the corruption this pins arrives through paths that
    // bypass it, as in the BLOB tier pin above.
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    // x'637573742d626c6f626964' is "cust-blobid"; x'47432d424c4f424944'
    // is "GC-BLOBID"; the blob-only twins spell "cust-blobonly" and
    // "GC-BLOBONLY".
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points)
         VALUES ('acct-blob', x'637573742d626c6f626964', 999999, 999999)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points)
         VALUES ('acct-blobonly', x'637573742d626c6f626f6e6c79', 888888, 888888)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-blob', x'47432d424c4f424944', 999999, 999999, 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-blobonly', x'47432d424c4f424f4e4c59', 888888, 888888, 'IDR', 'active', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();

    // The seeds really are stored as BLOB, or this test proves nothing.
    for (table, column, id) in [
        ("loyalty_accounts", "customer_id", "acct-blob"),
        ("loyalty_accounts", "customer_id", "acct-blobonly"),
        ("gift_cards", "card_number", "gc-blob"),
        ("gift_cards", "card_number", "gc-blobonly"),
    ] {
        let stored_type: String = conn
            .query_row(
                &format!("SELECT typeof({column}) FROM {table} WHERE id = ?1"),
                [id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored_type, "blob", "{table}.{column} seed must store BLOB");
    }

    let repo = LoyaltyRepository::new(&conn);
    // The legitimate text holder resolves exactly its own balance,
    // unpoisoned by the coexisting blob twin.
    let acct = repo
        .get_account_by_customer("cust-blobid")
        .unwrap()
        .unwrap();
    assert_eq!(acct.id, "acct-text");
    assert_eq!(acct.points, 500);
    assert_eq!(acct.lifetime_points, 2000);
    let card = repo.get_gift_card_by_number("GC-BLOBID").unwrap().unwrap();
    assert_eq!(card.id, "gc-text");
    assert_eq!(card.current_balance_minor, 50_000);

    // A blob-only identity is no credential: the text spelling of its
    // bytes resolves nothing.
    assert!(
        repo.get_account_by_customer("cust-blobonly")
            .unwrap()
            .is_none(),
        "blob-keyed account must not resolve to its text spelling"
    );
    assert!(
        repo.get_gift_card_by_number("GC-BLOBONLY")
            .unwrap()
            .is_none(),
        "blob-keyed gift card must not resolve to its text spelling"
    );
}

// ── Invariant: remaining invisible-only identities never resolve ─────
//
// The invisible pin above covers the format characters
// `foundation::identity::is_blank_identity` already names (soft hyphen,
// zero-width space/joiners, word joiner, BOM, controls). It does not
// name the other characters that render as nothing: braille blank
// (U+2800), Hangul fillers (U+115F/U+1160/U+3164/U+FFA0), combining
// grapheme joiner (U+034F), Arabic letter mark (U+061C), Mongolian
// vowel separator (U+180E), invisible operators and deprecated format
// controls (U+2061..=U+2064, U+206A..=U+206F), Khmer inherent vowels
// (U+17B4/U+17B5), interlinear annotation anchors (U+FFF9..=U+FFFB),
// variation selectors (U+FE00..=U+FE0F, U+E0100..=U+E01EF) and tag
// characters (U+E0001, U+E0020..=U+E007F). None is whitespace or a
// control in Rust, so an identity built only from them passed the
// guard and resolved its stored balance: for a gift card the number is
// the bearer credential, so an effectively blank credential must never
// project a spendable balance, and the same holds for points. A
// visible character alongside such a character stays a real,
// byte-exact identity.
#[test]
fn remaining_invisible_only_identities_never_resolve_a_balance() {
    let conn = fresh();
    let invisibles = [
        "\u{2800}",
        "\u{3164}",
        "\u{115f}\u{1160}",
        "\u{ffa0}",
        "\u{034f}",
        "\u{061c}",
        "\u{180e}",
        "\u{2061}",
        "\u{2064}",
        "\u{206a}",
        "\u{206f}",
        "\u{17b4}",
        "\u{17b5}",
        "\u{fff9}",
        "\u{fffb}",
        "\u{fe0f}",
        "\u{e0100}",
        "\u{e0001}",
        "\u{e0041}",
        " \u{2800}\u{3164}\u{fe0f} ",
        "\u{200b}\u{2800}",
    ];
    for (i, blank) in invisibles.iter().enumerate() {
        seed_customer(&conn, blank, "Invisible Blank");
        seed_loyalty_account(&conn, &format!("acct-rblank-{i}"), blank, 999, 999);
        seed_gift_card(&conn, &format!("gc-rblank-{i}"), blank, 90_000, "IDR");
    }
    // Visible character plus a braille blank: a real identity that must
    // still resolve byte-exactly, never stripped onto a twin.
    seed_customer(&conn, "cust-\u{2800}vis", "Visible");
    seed_loyalty_account(&conn, "acct-rvis", "cust-\u{2800}vis", 321, 4321);
    seed_gift_card(&conn, "gc-rvis", "GC-\u{2800}VIS", 12_300, "IDR");

    let repo = LoyaltyRepository::new(&conn);
    for blank in invisibles {
        assert!(
            repo.get_account_by_customer(blank).unwrap().is_none(),
            "invisible-only probe {blank:?} must not resolve an account"
        );
        assert!(
            repo.get_gift_card_by_number(blank).unwrap().is_none(),
            "invisible-only probe {blank:?} must not resolve a gift card"
        );
    }
    let acct = repo
        .get_account_by_customer("cust-\u{2800}vis")
        .unwrap()
        .unwrap();
    assert_eq!(acct.id, "acct-rvis");
    assert_eq!(acct.points, 321);
    let card = repo
        .get_gift_card_by_number("GC-\u{2800}VIS")
        .unwrap()
        .unwrap();
    assert_eq!(card.id, "gc-rvis");
    assert_eq!(card.current_balance_minor, 12_300);
}

// ── Invariant: non-canonical spend-decision text is never laundered ──
//
// The BLOB pin above covers currency/tier_id stored in the wrong
// storage class. The same columns can also hold corrupt TEXT: a gift
// card whose currency is ' idr ', 'usd' or '' was never established
// as an IDR/USD card, and an account whose tier_id is ' tier-gold '
// or '' was never established as holding that tier (the earning
// multiplier key). This read door must project those values verbatim
// so the spend/earn doors downstream see the corruption and fail
// closed on their exact-match checks. A projection that trimmed,
// case-folded or blank-filtered them would launder a corrupt row
// into a valid-looking one: minor units priced in a currency (and
// exponent) the card was never issued in, or points earned at a
// tier multiplier the account may not hold. Every seed elsewhere in
// this file uses canonical 'IDR'/'USD'/'tier-gold', so such a
// normalization mutant survives the whole suite today.
#[test]
fn noncanonical_spend_decision_text_projects_verbatim_never_laundered() {
    let conn = fresh();
    seed_customer(&conn, "cust-tier-pad", "Padded Tier");
    seed_customer(&conn, "cust-tier-blank", "Blank Tier");
    // FK enforcement would refuse the corrupt tier references at
    // insert; the corruption this pins arrives through paths that
    // bypass it, as in the BLOB tier pin above.
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points, tier_id)
         VALUES ('acct-tier-pad', 'cust-tier-pad', 500, 2000, ' tier-gold ')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO loyalty_accounts (id, customer_id, points, lifetime_points, tier_id)
         VALUES ('acct-tier-blank', 'cust-tier-blank', 500, 2000, '')",
        [],
    )
    .unwrap();
    seed_gift_card(&conn, "gc-cur-pad", "GC-CUR-PAD", 90_000, " idr ");
    seed_gift_card(&conn, "gc-cur-lower", "GC-CUR-LOWER", 80_000, "usd");
    seed_gift_card(&conn, "gc-cur-blank", "GC-CUR-BLANK", 70_000, "");

    let repo = LoyaltyRepository::new(&conn);
    let padded = repo
        .get_account_by_customer("cust-tier-pad")
        .unwrap()
        .unwrap();
    assert_eq!(
        padded.tier_id.as_deref(),
        Some(" tier-gold "),
        "padded tier_id must project verbatim, not trimmed onto a real tier"
    );
    let blank = repo
        .get_account_by_customer("cust-tier-blank")
        .unwrap()
        .unwrap();
    assert_eq!(
        blank.tier_id.as_deref(),
        Some(""),
        "blank tier_id must project verbatim, not filtered to no-tier"
    );
    for (number, currency, balance) in [
        ("GC-CUR-PAD", " idr ", 90_000),
        ("GC-CUR-LOWER", "usd", 80_000),
        ("GC-CUR-BLANK", "", 70_000),
    ] {
        let card = repo.get_gift_card_by_number(number).unwrap().unwrap();
        assert_eq!(
            card.currency, currency,
            "currency for {number} must project verbatim, never normalized"
        );
        assert_eq!(card.current_balance_minor, balance);
    }
}

// ── Invariant: corrupt expiry_date is never laundered to no-expiry ────
//
// The non-canonical-text pin above covers currency/tier_id, but the
// other spend-decision text on the card, `expiry_date`, was only ever
// seeded canonical or NULL. Downstream, foundation's
// `refuse_expired_card` answers the two shapes oppositely: `None`
// means the card never expires and stays spendable, while
// `Some(unparseable)` is treated as already expired (fail-safe epoch
// fallback) and redemption/top-up refuse. A read-door refactor that
// blank-filtered or trimmed the optional expiry — the plausible
// "clean the optional text" shape — would launder a corrupt-expiry
// card into a never-expiring spendable balance, and every existing
// seed (canonical date or NULL) would still pass. Corrupt expiry text
// must project verbatim as `Some(..)` so the spend door keeps
// refusing; a BLOB-stored expiry must error like the other
// spend-decision columns, never coerce or vanish.
#[test]
fn corrupt_expiry_date_projects_verbatim_never_as_no_expiry() {
    let conn = fresh();
    for (id, number, expiry) in [
        ("gc-expiry-blank", "GC-EXPIRY-BLANK", ""),
        ("gc-expiry-space", "GC-EXPIRY-SPACE", " "),
        ("gc-expiry-garbage", "GC-EXPIRY-GARBAGE", "not-a-date"),
        // Padded but otherwise a future RFC3339 instant: verbatim it
        // is unparseable downstream and refused; trimmed it would
        // become a live expiry the stored row never validly carried.
        (
            "gc-expiry-padded",
            "GC-EXPIRY-PADDED",
            " 2999-01-01T00:00:00Z ",
        ),
    ] {
        conn.execute(
            "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, expiry_date, updated_at)
             VALUES (?1, ?2, 9000, 9000, 'IDR', 'active', '', '2025-01-01', ?3, '2025-01-01')",
            rusqlite::params![id, number, expiry],
        )
        .unwrap();
    }
    // x'323939392d30312d3031' is the ASCII spelling of "2999-01-01".
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, expiry_date, updated_at)
         VALUES ('gc-expiry-blob', 'GC-EXPIRY-BLOB', 9000, 9000, 'IDR', 'active', '', '2025-01-01', x'323939392d30312d3031', '2025-01-01')",
        [],
    )
    .unwrap();
    let stored_type: String = conn
        .query_row(
            "SELECT typeof(expiry_date) FROM gift_cards WHERE id = 'gc-expiry-blob'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_type, "blob", "expiry seed must store BLOB");

    let repo = LoyaltyRepository::new(&conn);
    for (number, expiry) in [
        ("GC-EXPIRY-BLANK", ""),
        ("GC-EXPIRY-SPACE", " "),
        ("GC-EXPIRY-GARBAGE", "not-a-date"),
        ("GC-EXPIRY-PADDED", " 2999-01-01T00:00:00Z "),
    ] {
        let card = repo.get_gift_card_by_number(number).unwrap().unwrap();
        assert_eq!(
            card.expiry_date.as_deref(),
            Some(expiry),
            "corrupt expiry for {number} must project verbatim, never as no-expiry"
        );
        assert_eq!(card.current_balance_minor, 9_000);
    }
    assert!(
        matches!(
            repo.get_gift_card_by_number("GC-EXPIRY-BLOB"),
            Err(LoyaltyError::Db(_))
        ),
        "BLOB expiry_date must error, not project a card with a coerced or dropped expiry"
    );
}

// ── Invariant: bidi/format-control-only identities never resolve ────
//
// The invisible-only pins above cover the format characters the
// foundation predicate and this module's supplement already name, but
// the supplement jumps U+2064 -> U+206A and neither set names the
// bidirectional format controls at all: LRM/RLM (U+200E/U+200F),
// embeddings and overrides (U+202A..=U+202E) and isolates
// (U+2066..=U+2069) are default-ignorable format characters that
// render as nothing, as are the Mongolian free variation selectors
// (U+180B..=U+180D, U+180F), shorthand format controls
// (U+1BCA0..=U+1BCA3) and musical format controls
// (U+1D173..=U+1D17A). An identity built only from them passed the
// blank guard and resolved its stored balance: for a gift card the
// number is the bearer credential, so an effectively blank credential
// must never project a spendable balance, and the same holds for a
// customer's points. A visible character alongside one stays a real,
// byte-exact identity.
#[test]
fn bidi_and_format_control_only_identities_never_resolve_a_balance() {
    let conn = fresh();
    let invisibles = [
        "\u{200e}",
        "\u{200f}",
        "\u{202a}",
        "\u{202b}",
        "\u{202c}",
        "\u{202d}",
        "\u{202e}",
        "\u{2066}",
        "\u{2067}",
        "\u{2068}",
        "\u{2069}",
        "\u{180b}",
        "\u{180c}",
        "\u{180d}",
        "\u{180f}",
        "\u{1bca0}",
        "\u{1bca3}",
        "\u{1d173}",
        "\u{1d17a}",
        " \u{202e}\u{200e} ",
        "\u{200b}\u{2066}",
    ];
    for (i, blank) in invisibles.iter().enumerate() {
        seed_customer(&conn, blank, "Format Blank");
        seed_loyalty_account(&conn, &format!("acct-fblank-{i}"), blank, 999, 999);
        seed_gift_card(&conn, &format!("gc-fblank-{i}"), blank, 90_000, "IDR");
    }
    // Visible character plus a bidi override: a real identity that
    // must still resolve byte-exactly, never stripped onto a twin.
    seed_customer(&conn, "cust-\u{202e}vis", "Visible");
    seed_loyalty_account(&conn, "acct-fvis", "cust-\u{202e}vis", 321, 4321);
    seed_gift_card(&conn, "gc-fvis", "GC-\u{202e}VIS", 12_300, "IDR");

    let repo = LoyaltyRepository::new(&conn);
    for blank in invisibles {
        assert!(
            repo.get_account_by_customer(blank).unwrap().is_none(),
            "format-control-only probe {blank:?} must not resolve an account"
        );
        assert!(
            repo.get_gift_card_by_number(blank).unwrap().is_none(),
            "format-control-only probe {blank:?} must not resolve a gift card"
        );
    }
    let acct = repo
        .get_account_by_customer("cust-\u{202e}vis")
        .unwrap()
        .unwrap();
    assert_eq!(acct.id, "acct-fvis");
    assert_eq!(acct.points, 321);
    let card = repo
        .get_gift_card_by_number("GC-\u{202e}VIS")
        .unwrap()
        .unwrap();
    assert_eq!(card.id, "gc-fvis");
    assert_eq!(card.current_balance_minor, 12_300);
}

// ── Failure injection: a locked database is an error, never absence ────
//
// Both balance doors answer `Ok(None)` for "no such holder". A caller
// that reads absence as a zero balance — or, worse, as licence to
// create a fresh account/card — must never be handed that answer for a
// holder who exists merely because another terminal holds the write
// lock mid-earn/redeem. The missing-table pin covers a gone table; a
// contended lock is the everyday fault (concurrent terminals), and it
// arrives through a different SQLite result (locked/busy, at prepare or
// step). The failed lookup must also consume nothing: once the writer
// rolls back, replaying the same lookup resolves the exact original
// balance, twice, unchanged.
#[test]
fn locked_database_lookup_errors_never_reports_absence_and_replay_recovers() {
    // Shared-cache in-memory database so a second connection contends
    // for the same tables; the name is process-unique so parallel test
    // processes never share it (shared cache is per-process anyway).
    let uri = format!(
        "file:loyalty-locked-{}?mode=memory&cache=shared",
        std::process::id()
    );
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
        | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
        | rusqlite::OpenFlags::SQLITE_OPEN_URI;
    let mut writer = Connection::open_with_flags(&uri, flags).unwrap();
    kasirmu_core::migrations::run(&mut writer).unwrap();
    seed_customer(&writer, "cust-locked", "Locked");
    seed_loyalty_account(&writer, "acct-locked", "cust-locked", 500, 2_000);
    seed_gift_card(&writer, "gc-locked", "GC-LOCKED", 50_000, "IDR");

    let reader = Connection::open_with_flags(&uri, flags).unwrap();
    reader.pragma_update(None, "busy_timeout", "0").unwrap();
    let repo = LoyaltyRepository::new(&reader);
    assert_eq!(
        repo.get_account_by_customer("cust-locked")
            .unwrap()
            .unwrap()
            .points,
        500
    );

    // Another terminal mid-write on both balance tables.
    writer.execute_batch("BEGIN EXCLUSIVE").unwrap();
    writer
        .execute(
            "UPDATE loyalty_accounts SET points = 499 WHERE id = 'acct-locked'",
            [],
        )
        .unwrap();
    writer
        .execute(
            "UPDATE gift_cards SET current_balance_minor = 49_999 WHERE id = 'gc-locked'",
            [],
        )
        .unwrap();

    assert!(
        matches!(
            repo.get_account_by_customer("cust-locked"),
            Err(LoyaltyError::Db(_))
        ),
        "a locked loyalty_accounts must error, never report no account"
    );
    assert!(
        matches!(
            repo.get_gift_card_by_number("GC-LOCKED"),
            Err(LoyaltyError::Db(_))
        ),
        "a locked gift_cards must error, never report no card"
    );

    // The writer aborts; replaying the identical lookups recovers the
    // exact original balances — the failed attempts consumed nothing
    // and the aborted debit never landed.
    writer.execute_batch("ROLLBACK").unwrap();
    for _ in 0..2 {
        let acct = repo
            .get_account_by_customer("cust-locked")
            .unwrap()
            .unwrap();
        assert_eq!(acct.points, 500);
        assert_eq!(acct.lifetime_points, 2_000);
        let card = repo.get_gift_card_by_number("GC-LOCKED").unwrap().unwrap();
        assert_eq!(card.current_balance_minor, 50_000);
        assert_eq!(card.initial_balance_minor, 50_000);
    }
}

// ── Invariant: non-canonical status is never laundered to spendable ──
//
// `status` is the third spend-decision column beside currency and
// expiry_date, and the one the pins above never probed: the schema
// CHECK vocabulary refuses non-canonical values at insert, so seeding
// one needs `ignore_check_constraints` — the shape a row restored
// with checks ignored, or written before the CHECK existed, would
// carry. Downstream, foundation's `validate_card_for_redemption`
// requires status == "active" exactly and `validate_card_for_top_up`
// admits only "active"/"frozen" (a frozen card reactivates on
// top-up), so a read door that trimmed or case-folded the stored
// status would launder 'ACTIVE' / ' active ' into a spendable card
// and ' frozen ' into a reactivatable one, while every canonical
// seed still passed. Corrupt status text must project verbatim so
// the spend doors keep refusing; a BLOB status must error like the
// other spend-decision columns, never coerce to "active".
#[test]
fn noncanonical_status_projects_verbatim_never_as_spendable() {
    let conn = fresh();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for (id, number, status) in [
        ("gc-status-upper", "GC-STATUS-UPPER", "ACTIVE"),
        ("gc-status-padded", "GC-STATUS-PADDED", " active "),
        ("gc-status-blank", "GC-STATUS-BLANK", ""),
        ("gc-status-frozen-pad", "GC-STATUS-FROZEN-PAD", " frozen "),
    ] {
        conn.execute(
            "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
             VALUES (?1, ?2, 9000, 9000, 'IDR', ?3, '', '2025-01-01', '2025-01-01')",
            rusqlite::params![id, number, status],
        )
        .unwrap();
    }
    // x'616374697665' is the ASCII spelling of "active".
    conn.execute(
        "INSERT INTO gift_cards (id, card_number, initial_balance_minor, current_balance_minor, currency, status, issued_to, issue_date, updated_at)
         VALUES ('gc-status-blob', 'GC-STATUS-BLOB', 9000, 9000, 'IDR', x'616374697665', '', '2025-01-01', '2025-01-01')",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    let stored_type: String = conn
        .query_row(
            "SELECT typeof(status) FROM gift_cards WHERE id = 'gc-status-blob'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_type, "blob", "status seed must store BLOB");

    let repo = LoyaltyRepository::new(&conn);
    for (number, status) in [
        ("GC-STATUS-UPPER", "ACTIVE"),
        ("GC-STATUS-PADDED", " active "),
        ("GC-STATUS-BLANK", ""),
        ("GC-STATUS-FROZEN-PAD", " frozen "),
    ] {
        let card = repo.get_gift_card_by_number(number).unwrap().unwrap();
        assert_eq!(
            card.status, status,
            "corrupt status for {number} must project verbatim, never normalized"
        );
        assert_ne!(
            card.status, "active",
            "corrupt status for {number} must never project as spendable"
        );
        assert_eq!(card.current_balance_minor, 9_000);
    }
    assert!(
        matches!(
            repo.get_gift_card_by_number("GC-STATUS-BLOB"),
            Err(LoyaltyError::Db(_))
        ),
        "BLOB status must error, not project a card with a coerced status"
    );
}

/// Two rows carrying one identity is an ambiguous balance, never a
/// first-row-wins lookup, the twin of the CRM/terminal duplicate-id
/// refusals: the schema declares `customer_id`/`card_number` UNIQUE,
/// so duplicates mean the table was rebuilt/restored outside the
/// writers, and the rows can disagree on exactly the figure a caller
/// trusts — one account with 500 points, its twin with 999,999; one
/// card with 5,000 minor units, its twin with 999,999. Answering
/// with whichever row scans first would present an arbitrary balance
/// as spendable. Identical duplicates refuse too: the identity is
/// ambiguous even when today's rows happen to agree. A single row on
/// the same rebuilt schema still resolves, so the refusal is the
/// multiplicity, not the schema.
#[test]
fn duplicate_identity_rows_refuse_at_both_balance_doors() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE loyalty_accounts;
         CREATE TABLE loyalty_accounts (
             id TEXT, customer_id TEXT,
             points INTEGER NOT NULL DEFAULT 0,
             lifetime_points INTEGER NOT NULL DEFAULT 0,
             tier_id TEXT,
             updated_at TEXT NOT NULL, created_at TEXT NOT NULL
         );
         INSERT INTO loyalty_accounts
             (id, customer_id, points, lifetime_points, updated_at, created_at)
         VALUES
             ('acct-dup-a', 'cust-dup', 500, 2000, '2025-01-01', '2025-01-01'),
             ('acct-dup-b', 'cust-dup', 999999, 999999, '2025-01-01', '2025-01-01'),
             ('acct-same-a', 'cust-same', 500, 2000, '2025-01-01', '2025-01-01'),
             ('acct-same-b', 'cust-same', 500, 2000, '2025-01-01', '2025-01-01'),
             ('acct-single', 'cust-single', 700, 2100, '2025-01-01', '2025-01-01');
         DROP TABLE gift_cards;
         CREATE TABLE gift_cards (
             id TEXT, card_number TEXT,
             initial_balance_minor INTEGER NOT NULL DEFAULT 0,
             current_balance_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'IDR',
             status TEXT NOT NULL DEFAULT 'active',
             issued_to TEXT NOT NULL DEFAULT '',
             issue_date TEXT NOT NULL, expiry_date TEXT,
             created_by TEXT, updated_at TEXT NOT NULL
         );
         INSERT INTO gift_cards
             (id, card_number, initial_balance_minor, current_balance_minor,
              currency, status, issued_to, issue_date, updated_at)
         VALUES
             ('gc-dup-a', 'GC-DUP', 5000, 5000, 'IDR', 'active', '', '2025-01-01', '2025-01-01'),
             ('gc-dup-b', 'GC-DUP', 999999, 999999, 'IDR', 'active', '', '2025-01-01', '2025-01-01'),
             ('gc-same-a', 'GC-SAME', 5000, 5000, 'IDR', 'active', '', '2025-01-01', '2025-01-01'),
             ('gc-same-b', 'GC-SAME', 5000, 5000, 'IDR', 'active', '', '2025-01-01', '2025-01-01'),
             ('gc-single', 'GC-SINGLE', 7000, 7000, 'IDR', 'active', '', '2025-01-01', '2025-01-01');",
    )
    .unwrap();
    seed_customer(&conn, "cust-single", "Holder");
    let repo = LoyaltyRepository::new(&conn);

    for customer_id in ["cust-dup", "cust-same"] {
        let err = repo.get_account_by_customer(customer_id).unwrap_err();
        assert!(
            matches!(err, LoyaltyError::Validation { field, .. } if field == "customer_id"),
            "{customer_id}: duplicate account rows must refuse as ambiguous identity, got {err:?}"
        );
    }
    for card_number in ["GC-DUP", "GC-SAME"] {
        let err = repo.get_gift_card_by_number(card_number).unwrap_err();
        assert!(
            matches!(err, LoyaltyError::Validation { field, .. } if field == "card_number"),
            "{card_number}: duplicate card rows must refuse as ambiguous identity, got {err:?}"
        );
    }

    let single = repo
        .get_account_by_customer("cust-single")
        .unwrap()
        .unwrap();
    assert_eq!(single.points, 700);
    assert_eq!(single.lifetime_points, 2100);
    let card = repo.get_gift_card_by_number("GC-SINGLE").unwrap().unwrap();
    assert_eq!(card.current_balance_minor, 7_000);
    assert_eq!(card.initial_balance_minor, 7_000);
}

// ── Bug: the duplicate-card refusal echoed the bearer credential ─────
//
// `card_number` is the sole bearer credential (foundation's GiftCard
// Debug redacts it for exactly this reason), yet the ambiguous-identity
// refusal at this door embedded the presented number verbatim in the
// error message — so any caller logging or reporting the error with
// `{}` or `{:?}` wrote a spendable credential to the log, readable by
// anyone with log access who never held the card. The refusal must
// name the field, never the credential.
#[test]
fn duplicate_card_refusal_never_echoes_the_card_number() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF; DROP TABLE gift_cards;
         CREATE TABLE gift_cards (
             id TEXT, card_number TEXT,
             initial_balance_minor INTEGER NOT NULL DEFAULT 0,
             current_balance_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'IDR',
             status TEXT NOT NULL DEFAULT 'active',
             issued_to TEXT NOT NULL DEFAULT '',
             issue_date TEXT NOT NULL, expiry_date TEXT,
             created_by TEXT, updated_at TEXT NOT NULL
         );
         INSERT INTO gift_cards
             (id, card_number, initial_balance_minor, current_balance_minor,
              currency, status, issued_to, issue_date, updated_at)
         VALUES
             ('gc-secret-a', 'GC-SECRET-CREDENTIAL-4242', 5000, 5000, 'IDR', 'active', '', '2025-01-01', '2025-01-01'),
             ('gc-secret-b', 'GC-SECRET-CREDENTIAL-4242', 999999, 999999, 'IDR', 'active', '', '2025-01-01', '2025-01-01');",
    )
    .unwrap();
    let repo = LoyaltyRepository::new(&conn);
    let err = repo
        .get_gift_card_by_number("GC-SECRET-CREDENTIAL-4242")
        .unwrap_err();
    assert!(
        matches!(err, LoyaltyError::Validation { field, .. } if field == "card_number"),
        "duplicate card rows must refuse as ambiguous identity, got {err:?}"
    );
    assert!(
        !format!("{err}").contains("GC-SECRET-CREDENTIAL-4242"),
        "error Display must never echo the bearer card number"
    );
    assert!(
        !format!("{err:?}").contains("GC-SECRET-CREDENTIAL-4242"),
        "error Debug must never echo the bearer card number"
    );
}

// ── Bug: identity match inherited the column collation ─────────────────
//
// Both balance doors compared the presented identity with a bare `=`,
// so the comparison took whatever collation the column declares. The
// shipped schema declares none (BINARY), but a rebuilt/restored table
// declaring `COLLATE NOCASE` on `customer_id`/`card_number` loosened
// the match: a case-variant spelling resolved the stored row — for a
// gift card, a spendable balance for a credential variant the issuer
// never issued, since the card number is the sole bearer credential.
// `COLLATE RTRIM` likewise let the unpadded spelling resolve a
// trailing-space stored identity. The crm/terminal/inventory/topology
// exact-id doors already pin `COLLATE BINARY`; loyalty was the twin
// left unpinned. Exact spellings must still resolve on the same
// rebuilt schema, so the refusal is the variant, not the schema.
#[test]
fn exact_match_ignores_column_collation_at_both_balance_doors() {
    for collation in ["NOCASE", "RTRIM"] {
        let conn = fresh();
        conn.execute_batch(&format!(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE loyalty_accounts;
             CREATE TABLE loyalty_accounts (
                 id TEXT, customer_id TEXT COLLATE {collation},
                 points INTEGER NOT NULL DEFAULT 0,
                 lifetime_points INTEGER NOT NULL DEFAULT 0,
                 tier_id TEXT,
                 updated_at TEXT NOT NULL, created_at TEXT NOT NULL
             );
             INSERT INTO loyalty_accounts
                 (id, customer_id, points, lifetime_points, updated_at, created_at)
             VALUES
                 ('acct-coll', 'cust-Coll', 500, 2000, '2025-01-01', '2025-01-01'),
                 ('acct-pad', 'cust-pad ', 700, 2100, '2025-01-01', '2025-01-01');
             DROP TABLE gift_cards;
             CREATE TABLE gift_cards (
                 id TEXT, card_number TEXT COLLATE {collation},
                 initial_balance_minor INTEGER NOT NULL DEFAULT 0,
                 current_balance_minor INTEGER NOT NULL DEFAULT 0,
                 currency TEXT NOT NULL DEFAULT 'IDR',
                 status TEXT NOT NULL DEFAULT 'active',
                 issued_to TEXT NOT NULL DEFAULT '',
                 issue_date TEXT NOT NULL, expiry_date TEXT,
                 created_by TEXT, updated_at TEXT NOT NULL
             );
             INSERT INTO gift_cards
                 (id, card_number, initial_balance_minor, current_balance_minor,
                  currency, status, issued_to, issue_date, updated_at)
             VALUES
                 ('gc-coll', 'GC-Coll', 5000, 5000, 'IDR', 'active', '', '2025-01-01', '2025-01-01'),
                 ('gc-pad', 'GC-PAD ', 7000, 7000, 'IDR', 'active', '', '2025-01-01', '2025-01-01');"
        ))
        .unwrap();
        seed_customer(&conn, "cust-Coll", "Holder");
        let repo = LoyaltyRepository::new(&conn);

        // Exact spellings still resolve their own balances.
        let acct = repo.get_account_by_customer("cust-Coll").unwrap().unwrap();
        assert_eq!(acct.points, 500, "{collation}: exact customer_id resolves");
        let card = repo.get_gift_card_by_number("GC-Coll").unwrap().unwrap();
        assert_eq!(
            card.current_balance_minor, 5_000,
            "{collation}: exact card_number resolves"
        );

        if collation == "NOCASE" {
            assert!(
                repo.get_account_by_customer("CUST-COLL").unwrap().is_none(),
                "case-variant customer_id must resolve nothing even under COLLATE NOCASE"
            );
            assert!(
                repo.get_gift_card_by_number("gc-coll").unwrap().is_none(),
                "case-variant card_number must resolve no balance even under COLLATE NOCASE"
            );
        } else {
            assert!(
                repo.get_account_by_customer("cust-pad").unwrap().is_none(),
                "unpadded spelling must not resolve a trailing-space customer_id under COLLATE RTRIM"
            );
            assert!(
                repo.get_gift_card_by_number("GC-PAD").unwrap().is_none(),
                "unpadded spelling must not resolve a trailing-space card_number under COLLATE RTRIM"
            );
        }
    }
}

// ── Bug: identity match inherited the column affinity ──────────────────
//
// The collation pin above closed one rebuilt-schema loosening vector;
// column affinity is the next. A rebuilt/restored table declaring
// `customer_id`/`card_number` with NUMERIC (or INTEGER) affinity stores
// a numeric-looking identity as an integer — '001234' becomes 1234 —
// and SQLite then applies that affinity to the presented text operand,
// so spellings the issuer never issued ('1234', '+1234', '1234.0',
// '1.234e3', even padded ' 1234 ') all compare equal to the stored row
// at both balance doors. For a gift card the number is the sole bearer
// credential, so a variant spelling must never reach the stored row:
// the BLOB-keyed pin already establishes that a non-TEXT stored
// identity simply does not resolve (and does not poison the text
// twin); an integer-stored identity must behave the same. Exact TEXT
// identities on the same rebuilt schema still resolve, so the refusal
// is the storage class, not the schema.
#[test]
fn numeric_affinity_identity_never_resolves_a_balance() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE loyalty_accounts;
         CREATE TABLE loyalty_accounts (
             id TEXT, customer_id NUMERIC,
             points INTEGER NOT NULL DEFAULT 0,
             lifetime_points INTEGER NOT NULL DEFAULT 0,
             tier_id TEXT,
             updated_at TEXT NOT NULL, created_at TEXT NOT NULL
         );
         INSERT INTO loyalty_accounts
             (id, customer_id, points, lifetime_points, updated_at, created_at)
         VALUES
             ('acct-num', '001234', 500, 2000, '2025-01-01', '2025-01-01'),
             ('acct-text', 'cust-text', 700, 2100, '2025-01-01', '2025-01-01');
         DROP TABLE gift_cards;
         CREATE TABLE gift_cards (
             id TEXT, card_number NUMERIC,
             initial_balance_minor INTEGER NOT NULL DEFAULT 0,
             current_balance_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'IDR',
             status TEXT NOT NULL DEFAULT 'active',
             issued_to TEXT NOT NULL DEFAULT '',
             issue_date TEXT NOT NULL, expiry_date TEXT,
             created_by TEXT, updated_at TEXT NOT NULL
         );
         INSERT INTO gift_cards
             (id, card_number, initial_balance_minor, current_balance_minor,
              currency, status, issued_to, issue_date, updated_at)
         VALUES
             ('gc-num', '001234', 5000, 5000, 'IDR', 'active', '', '2025-01-01', '2025-01-01'),
             ('gc-text', 'GC-TEXT', 7000, 7000, 'IDR', 'active', '', '2025-01-01', '2025-01-01');",
    )
    .unwrap();
    // The numeric seeds really are stored as integers, or this test
    // proves nothing.
    for (table, column, id) in [
        ("loyalty_accounts", "customer_id", "acct-num"),
        ("gift_cards", "card_number", "gc-num"),
    ] {
        let stored_type: String = conn
            .query_row(
                &format!("SELECT typeof({column}) FROM {table} WHERE id = ?1"),
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            stored_type, "integer",
            "{table}.{column} seed must store INTEGER under NUMERIC affinity"
        );
    }

    seed_customer(&conn, "cust-text", "Holder");
    let repo = LoyaltyRepository::new(&conn);
    // Neither the issued spelling nor any numeric variant of it may
    // reach the integer-stored row's balance.
    for probe in ["001234", "1234", "+1234", "1234.0", "1.234e3", " 1234 "] {
        assert!(
            repo.get_account_by_customer(probe).unwrap().is_none(),
            "numeric-variant customer id {probe:?} must resolve no account"
        );
        assert!(
            repo.get_gift_card_by_number(probe).unwrap().is_none(),
            "numeric-variant card number {probe:?} must resolve no gift card"
        );
    }

    // Exact TEXT identities on the same rebuilt schema still resolve
    // their own balances.
    let acct = repo.get_account_by_customer("cust-text").unwrap().unwrap();
    assert_eq!(acct.points, 700);
    assert_eq!(acct.lifetime_points, 2100);
    let card = repo.get_gift_card_by_number("GC-TEXT").unwrap().unwrap();
    assert_eq!(card.current_balance_minor, 7_000);
    assert_eq!(card.initial_balance_minor, 7_000);
}

// ── Bug: a duplicated row id resolved as an unambiguous handle ─────────
//
// The duplicate-identity pin above covers two rows carrying one
// customer_id/card_number. The mirror multiplicity was unguarded: two
// rows carrying one `id` under different identities, the shape a
// rebuilt/restored table that lost its PRIMARY KEY can hold. Each
// identity is unique, so both doors resolved and handed the caller a
// balance keyed by a handle that names two holders. Every downstream
// id-keyed write then acts on both rows: core earn and refund-reversal
// UPDATE loyalty_accounts WHERE id = ? with no row-count guard, so one
// customer's earn credits the twin account too; gift-card freeze,
// status flips and the transaction history/idempotency keys are all
// id-keyed the same way. A balance whose handle is ambiguous must
// refuse at the door that presents it, exactly like an ambiguous
// identity; a single row on the same rebuilt schema still resolves.
#[test]
fn duplicate_row_id_refuses_at_both_balance_doors() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE loyalty_accounts;
         CREATE TABLE loyalty_accounts (
             id TEXT, customer_id TEXT,
             points INTEGER NOT NULL DEFAULT 0,
             lifetime_points INTEGER NOT NULL DEFAULT 0,
             tier_id TEXT,
             updated_at TEXT NOT NULL, created_at TEXT NOT NULL
         );
         INSERT INTO loyalty_accounts
             (id, customer_id, points, lifetime_points, updated_at, created_at)
         VALUES
             ('acct-shared', 'cust-id-a', 500, 2000, '2025-01-01', '2025-01-01'),
             ('acct-shared', 'cust-id-b', 999999, 999999, '2025-01-01', '2025-01-01'),
             ('acct-lone', 'cust-id-lone', 700, 2100, '2025-01-01', '2025-01-01');
         DROP TABLE gift_cards;
         CREATE TABLE gift_cards (
             id TEXT, card_number TEXT,
             initial_balance_minor INTEGER NOT NULL DEFAULT 0,
             current_balance_minor INTEGER NOT NULL DEFAULT 0,
             currency TEXT NOT NULL DEFAULT 'IDR',
             status TEXT NOT NULL DEFAULT 'active',
             issued_to TEXT NOT NULL DEFAULT '',
             issue_date TEXT NOT NULL, expiry_date TEXT,
             created_by TEXT, updated_at TEXT NOT NULL
         );
         INSERT INTO gift_cards
             (id, card_number, initial_balance_minor, current_balance_minor,
              currency, status, issued_to, issue_date, updated_at)
         VALUES
             ('gc-shared', 'GC-ID-A', 5000, 5000, 'IDR', 'active', '', '2025-01-01', '2025-01-01'),
             ('gc-shared', 'GC-ID-B', 999999, 999999, 'IDR', 'active', '', '2025-01-01', '2025-01-01'),
             ('gc-lone', 'GC-ID-LONE', 7000, 7000, 'IDR', 'active', '', '2025-01-01', '2025-01-01');",
    )
    .unwrap();
    seed_customer(&conn, "cust-id-lone", "Holder");
    let repo = LoyaltyRepository::new(&conn);

    for customer_id in ["cust-id-a", "cust-id-b"] {
        let err = repo.get_account_by_customer(customer_id).unwrap_err();
        assert!(
            matches!(err, LoyaltyError::Validation { field, .. } if field == "id"),
            "{customer_id}: an account id shared with another holder must refuse, got {err:?}"
        );
    }
    for card_number in ["GC-ID-A", "GC-ID-B"] {
        let err = repo.get_gift_card_by_number(card_number).unwrap_err();
        assert!(
            matches!(err, LoyaltyError::Validation { field, .. } if field == "id"),
            "{card_number}: a card id shared with another holder must refuse, got {err:?}"
        );
        // The id is itself accepted as a credential by the core spend
        // door (id OR card_number), so the refusal must not echo it,
        // and must not echo the presented number either.
        assert!(
            !format!("{err}").contains("gc-shared")
                && !format!("{err:?}").contains("gc-shared")
                && !format!("{err}").contains(card_number),
            "duplicate-id refusal must echo neither credential, got {err:?}"
        );
    }

    // A lone row on the same rebuilt schema still resolves, so the
    // refusal is the multiplicity, not the schema.
    let lone = repo
        .get_account_by_customer("cust-id-lone")
        .unwrap()
        .unwrap();
    assert_eq!(lone.id, "acct-lone");
    assert_eq!(lone.points, 700);
    let card = repo.get_gift_card_by_number("GC-ID-LONE").unwrap().unwrap();
    assert_eq!(card.id, "gc-lone");
    assert_eq!(card.current_balance_minor, 7_000);
}

// ── Invariant: a blank row id is no handle at either balance door ────
//
// The duplicate-id pin above refuses a handle shared by two rows, but
// a row whose own `id` is blank was never seeded: `id TEXT PRIMARY
// KEY` admits '' (and whitespace / invisible-only spellings), so a
// sync/import/restore-corrupt row can carry a real customer_id or
// card_number under an effectively blank handle, and both doors
// projected its balance keyed by that handle. That handle is not
// inert downstream: earn and refund-reversal UPDATE ... WHERE id,
// and the core gift-card spend door accepts the id itself as a
// credential (id OR card_number) behind only a trim-blank guard —
// an invisible-only id is a guessable blank credential that
// resolves a spendable balance there, while a whitespace id
// presents a balance the id-keyed doors then refuse to act on.
// The presented identity is already blank-guarded at both doors;
// the stored handle must meet the same bar. A visible character
// alongside an invisible one stays a real, byte-exact handle.
#[test]
fn blank_row_id_refuses_at_both_balance_doors() {
    let conn = fresh();
    for (i, blank_id) in ["", " ", "\u{2800}", "\u{200b}\u{feff}"]
        .into_iter()
        .enumerate()
    {
        let customer = format!("cust-blank-id-{i}");
        seed_customer(&conn, &customer, "Blank Id");
        seed_loyalty_account(&conn, blank_id, &customer, 500, 2000);
        seed_gift_card(&conn, blank_id, &format!("GC-BLANK-ID-{i}"), 5_000, "IDR");
        // Each blank spelling is a distinct PRIMARY KEY value, so
        // the corrupt rows coexist under the real schema.
        let repo = LoyaltyRepository::new(&conn);
        let err = repo.get_account_by_customer(&customer).unwrap_err();
        assert!(
            matches!(err, LoyaltyError::Validation { field, .. } if field == "id"),
            "blank account id {blank_id:?} must refuse, got {err:?}"
        );
        let err = repo
            .get_gift_card_by_number(&format!("GC-BLANK-ID-{i}"))
            .unwrap_err();
        assert!(
            matches!(err, LoyaltyError::Validation { field, .. } if field == "id"),
            "blank card id {blank_id:?} must refuse, got {err:?}"
        );
        assert!(
            !format!("{err}").contains(&format!("GC-BLANK-ID-{i}")),
            "blank-id refusal must not echo the card number, got {err:?}"
        );
    }

    // Boundary: a visible character alongside an invisible one is a
    // real handle and still resolves its own balance at both doors.
    seed_customer(&conn, "cust-visible-id", "Visible Id");
    seed_loyalty_account(&conn, "acct-\u{2800}", "cust-visible-id", 700, 2100);
    seed_gift_card(&conn, "gc-\u{2800}", "GC-VISIBLE-ID", 7_000, "IDR");
    let repo = LoyaltyRepository::new(&conn);
    let acct = repo
        .get_account_by_customer("cust-visible-id")
        .unwrap()
        .unwrap();
    assert_eq!(acct.id, "acct-\u{2800}");
    assert_eq!(acct.points, 700);
    let card = repo
        .get_gift_card_by_number("GC-VISIBLE-ID")
        .unwrap()
        .unwrap();
    assert_eq!(card.id, "gc-\u{2800}");
    assert_eq!(card.current_balance_minor, 7_000);
}

// ── Invariant: the duplicate-handle count uses the column's equality ──
//
// The duplicate-id pin above seeds byte-identical ids on a plain TEXT
// column, so it cannot tell WHICH equality the twin count uses. That
// choice is load-bearing and deliberately asymmetric with the lookup:
// the presented identity pins COLLATE BINARY (exact spelling only),
// but the handle count must use the id column's own equality, because
// that is the match every downstream id-keyed write makes — core earn
// and refund-reversal UPDATE loyalty_accounts ... WHERE id = ? and
// the gift-card status flips carry no COLLATE, so under a rebuilt
// table declaring id COLLATE NOCASE (or RTRIM) one write acts on both
// the 'acct-shared' and the 'ACCT-SHARED' (or trailing-space) row.
// A consistency refactor that pinned COLLATE BINARY on the twin count
// too — mirroring the lookup — would count one twin, present the
// balance as unambiguous, and reopen exactly that double-credit /
// double-flip, while every existing test stayed green. The count
// must also be no WIDER than equality: a stored id carrying LIKE
// wildcards ('acct-%') is one handle, not a pattern matching its
// neighbours, so it resolves its own balance beside 'acct-xyz'.
#[test]
fn duplicate_handle_count_uses_column_equality_at_both_balance_doors() {
    for (collation, twin_id) in [("NOCASE", "ACCT-SHARED"), ("RTRIM", "acct-shared ")] {
        let conn = fresh();
        conn.execute_batch(&format!(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE loyalty_accounts;
             CREATE TABLE loyalty_accounts (
                 id TEXT COLLATE {collation}, customer_id TEXT,
                 points INTEGER NOT NULL DEFAULT 0,
                 lifetime_points INTEGER NOT NULL DEFAULT 0,
                 tier_id TEXT,
                 updated_at TEXT NOT NULL, created_at TEXT NOT NULL
             );
             INSERT INTO loyalty_accounts
                 (id, customer_id, points, lifetime_points, updated_at, created_at)
             VALUES
                 ('acct-shared', 'cust-eq-a', 500, 2000, '2025-01-01', '2025-01-01'),
                 ('{twin_id}', 'cust-eq-b', 999999, 999999, '2025-01-01', '2025-01-01'),
                 ('acct-lone', 'cust-eq-lone', 700, 2100, '2025-01-01', '2025-01-01');
             DROP TABLE gift_cards;
             CREATE TABLE gift_cards (
                 id TEXT COLLATE {collation}, card_number TEXT,
                 initial_balance_minor INTEGER NOT NULL DEFAULT 0,
                 current_balance_minor INTEGER NOT NULL DEFAULT 0,
                 currency TEXT NOT NULL DEFAULT 'IDR',
                 status TEXT NOT NULL DEFAULT 'active',
                 issued_to TEXT NOT NULL DEFAULT '',
                 issue_date TEXT NOT NULL, expiry_date TEXT,
                 created_by TEXT, updated_at TEXT NOT NULL
             );
             INSERT INTO gift_cards
                 (id, card_number, initial_balance_minor, current_balance_minor,
                  currency, status, issued_to, issue_date, updated_at)
             VALUES
                 ('gc-shared', 'GC-EQ-A', 5000, 5000, 'IDR', 'active', '', '2025-01-01', '2025-01-01'),
                 ('{card_twin_id}', 'GC-EQ-B', 999999, 999999, 'IDR', 'active', '', '2025-01-01', '2025-01-01'),
                 ('gc-lone', 'GC-EQ-LONE', 7000, 7000, 'IDR', 'active', '', '2025-01-01', '2025-01-01');",
            card_twin_id = if collation == "NOCASE" {
                "GC-SHARED"
            } else {
                "gc-shared "
            },
        ))
        .unwrap();
        seed_customer(&conn, "cust-eq-lone", "Holder");
        let repo = LoyaltyRepository::new(&conn);

        // Both spellings name a handle the id-keyed writes cannot tell
        // apart under this column, so both doors refuse for either
        // holder — the refusal is the shared handle, not the spelling
        // that happened to be looked up.
        for customer_id in ["cust-eq-a", "cust-eq-b"] {
            let err = repo.get_account_by_customer(customer_id).unwrap_err();
            assert!(
                matches!(err, LoyaltyError::Validation { field, .. } if field == "id"),
                "{collation}: {customer_id} handle shared under column equality must refuse, got {err:?}"
            );
        }
        for card_number in ["GC-EQ-A", "GC-EQ-B"] {
            let err = repo.get_gift_card_by_number(card_number).unwrap_err();
            assert!(
                matches!(err, LoyaltyError::Validation { field, .. } if field == "id"),
                "{collation}: {card_number} handle shared under column equality must refuse, got {err:?}"
            );
            assert!(
                !format!("{err}").contains("gc-shared")
                    && !format!("{err:?}").contains("GC-SHARED")
                    && !format!("{err}").contains(card_number),
                "{collation}: duplicate-handle refusal must echo neither credential, got {err:?}"
            );
        }

        // A lone handle on the same rebuilt schema still resolves, so
        // the refusal is the multiplicity under column equality, not
        // the collation itself.
        let lone = repo
            .get_account_by_customer("cust-eq-lone")
            .unwrap()
            .unwrap();
        assert_eq!(lone.id, "acct-lone", "{collation}: lone account resolves");
        assert_eq!(lone.points, 700);
        let card = repo.get_gift_card_by_number("GC-EQ-LONE").unwrap().unwrap();
        assert_eq!(card.id, "gc-lone", "{collation}: lone card resolves");
        assert_eq!(card.current_balance_minor, 7_000);
    }
}

// The twin count must also be no WIDER than equality: wildcard
// characters inside a stored id are literal handle bytes. 'acct-%'
// beside 'acct-xyz' is a single handle and resolves only its own
// balance; a twin count widened to LIKE would match the neighbour
// and refuse a legitimate row at both doors.
#[test]
fn wildcard_stored_handle_resolves_only_its_own_balance() {
    let conn = fresh();
    seed_customer(&conn, "cust-wild-id", "Wildcard Id");
    seed_customer(&conn, "cust-plain-id", "Plain Id");
    seed_loyalty_account(&conn, "acct-%", "cust-wild-id", 500, 2000);
    seed_loyalty_account(&conn, "acct-xyz", "cust-plain-id", 700, 2100);
    seed_gift_card(&conn, "gc-%", "GC-WILD-ID", 5_000, "IDR");
    seed_gift_card(&conn, "gc-xyz", "GC-PLAIN-ID", 7_000, "IDR");
    let repo = LoyaltyRepository::new(&conn);
    let acct = repo
        .get_account_by_customer("cust-wild-id")
        .unwrap()
        .unwrap();
    assert_eq!(acct.id, "acct-%");
    assert_eq!(acct.points, 500);
    let card = repo.get_gift_card_by_number("GC-WILD-ID").unwrap().unwrap();
    assert_eq!(card.id, "gc-%");
    assert_eq!(card.current_balance_minor, 5_000);
}

// ── Invariant: points that survived erasure never project as spendable ──
//
// Erasure forfeits the points balance: the core scrub zeroes
// `loyalty_accounts.points` in the same transaction that stamps
// `customers.erased_at`, and every core earn/redeem door refuses an
// erased holder. A spendable balance beside an erased holder can
// therefore only arrive by bypassing that scrub — a restore, a raw
// writer, a sync receiver that applied the tombstone without the
// forfeit. Projecting it here would present forfeited points as a
// live balance. The refusal is scoped to the forfeit itself: an
// erased holder whose points are already zero still projects,
// because lifetime_points is aggregate accounting the erasure
// deliberately keeps, and a live holder resolves as before.
#[test]
fn spendable_points_beside_an_erased_holder_refuse_as_forfeited() {
    let conn = fresh();
    seed_customer(&conn, "cust-erased", "Erased");
    seed_loyalty_account(&conn, "acct-erased", "cust-erased", 500, 2000);
    seed_customer(&conn, "cust-erased-zero", "Erased Zero");
    seed_loyalty_account(&conn, "acct-erased-zero", "cust-erased-zero", 0, 2000);
    seed_customer(&conn, "cust-live", "Live");
    seed_loyalty_account(&conn, "acct-live", "cust-live", 500, 2000);
    conn.execute(
        "UPDATE customers SET erased_at = '2026-01-01T00:00:00.000Z'
         WHERE id IN ('cust-erased', 'cust-erased-zero')",
        [],
    )
    .unwrap();
    let repo = LoyaltyRepository::new(&conn);

    let err = repo.get_account_by_customer("cust-erased").unwrap_err();
    assert!(
        matches!(err, LoyaltyError::Validation { field, .. } if field == "customer_id"),
        "forfeited points beside an erased holder must refuse, got {err:?}"
    );

    let zeroed = repo
        .get_account_by_customer("cust-erased-zero")
        .unwrap()
        .unwrap();
    assert_eq!(zeroed.points, 0);
    assert_eq!(zeroed.lifetime_points, 2000);

    let live = repo.get_account_by_customer("cust-live").unwrap().unwrap();
    assert_eq!(live.points, 500);
}

// -- Bug: a type-variant erased holder escaped the forfeit check --------
//
// The erased-holder refusal above matches the holder with a TEXT-only
// exact comparison, so an erased row whose id wears a non-text SQLite
// type -- a BLOB in the TEXT primary key, or an INTEGER / integral REAL
// in a rebuilt customers table whose id column lost its type name --
// never matched, and spendable points beside the tombstone projected
// as a live balance. That is the same rendered identity the CRM door
// already judges a type variant of (an erased variant retires the
// identity there); erasure forfeits the points whatever type the
// tombstone's id is stored as. A live variant holder and a zero
// balance beside a variant tombstone still project, and a fractional
// REAL id is a different identity that matches nothing.
#[test]
fn type_variant_erased_holder_forfeits_spendable_points() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (id, name TEXT, erased_at TEXT);
         INSERT INTO customers (id, name, erased_at) VALUES
             (CAST('cust-blob-erased' AS BLOB), 'Blob', '2026-01-01T00:00:00.000Z'),
             (1234, 'Int', '2026-01-01T00:00:00.000Z'),
             (5678.0, 'Real', '2026-01-01T00:00:00.000Z'),
             (CAST('cust-blob-live' AS BLOB), 'Live', NULL),
             (CAST('cust-blob-zero' AS BLOB), 'Zero', '2026-01-01T00:00:00.000Z'),
             (9999.5, 'Fraction', '2026-01-01T00:00:00.000Z'),
             ('9999', 'Fraction Live', NULL);",
    )
    .unwrap();
    // The variant seeds really are stored non-text, or this proves nothing.
    for (probe, expected) in [
        ("cust-blob-erased", "blob"),
        ("1234", "integer"),
        ("5678", "real"),
    ] {
        let stored_type: String = conn
            .query_row(
                "SELECT typeof(id) FROM customers WHERE CAST(id AS TEXT) = ?1 \
                 OR (typeof(id) = 'real' AND CAST(CAST(id AS INTEGER) AS TEXT) = ?1)",
                rusqlite::params![probe],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(
            stored_type, expected,
            "seed for {probe} must store {expected}"
        );
    }
    seed_loyalty_account(&conn, "acct-blob-erased", "cust-blob-erased", 500, 2000);
    seed_loyalty_account(&conn, "acct-int-erased", "1234", 500, 2000);
    seed_loyalty_account(&conn, "acct-real-erased", "5678", 500, 2000);
    seed_loyalty_account(&conn, "acct-blob-live", "cust-blob-live", 500, 2000);
    seed_loyalty_account(&conn, "acct-blob-zero", "cust-blob-zero", 0, 2000);
    seed_loyalty_account(&conn, "acct-fraction", "9999", 500, 2000);
    let repo = LoyaltyRepository::new(&conn);

    for customer_id in ["cust-blob-erased", "1234", "5678"] {
        let err = repo.get_account_by_customer(customer_id).unwrap_err();
        assert!(
            matches!(err, LoyaltyError::Validation { field, .. } if field == "customer_id"),
            "forfeited points beside a type-variant erased holder {customer_id} \
             must refuse, got {err:?}"
        );
    }

    let live = repo
        .get_account_by_customer("cust-blob-live")
        .unwrap()
        .unwrap();
    assert_eq!(live.points, 500);
    let zeroed = repo
        .get_account_by_customer("cust-blob-zero")
        .unwrap()
        .unwrap();
    assert_eq!(zeroed.points, 0);
    assert_eq!(zeroed.lifetime_points, 2000);
    let fraction = repo.get_account_by_customer("9999").unwrap().unwrap();
    assert_eq!(fraction.points, 500);
}

// -- Bug: spendable points with no holder row projected as live -------
//
// The erased-holder refusal above only fires when a tombstone row
// exists. An account whose holder row is gone entirely -- hard-deleted
// or lost in an FK-off restore, the same rebuilt-table premise as the
// duplicate-row refusals (`customer_id` REFERENCES customers(id)) --
// projected its points as a spendable balance for a customer who does
// not exist. The core doors already judge this state: `require_unerased`
// refuses a missing customer as NotFound before crediting or spending,
// so this door must not present the orphaned balance as live. Scoped
// to the spendable balance like the erasure forfeit: a zero balance
// still projects its lifetime accounting, and a live holder is
// unaffected.
#[test]
fn spendable_points_without_a_holder_row_refuse_as_orphaned() {
    let conn = fresh();
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    seed_loyalty_account(&conn, "acct-orphan", "cust-orphan", 500, 2000);
    seed_loyalty_account(&conn, "acct-orphan-zero", "cust-orphan-zero", 0, 2000);
    seed_customer(&conn, "cust-held", "Held");
    seed_loyalty_account(&conn, "acct-held", "cust-held", 500, 2000);
    let repo = LoyaltyRepository::new(&conn);

    let err = repo.get_account_by_customer("cust-orphan").unwrap_err();
    assert!(
        matches!(
            err,
            LoyaltyError::NotFound { entity, ref id }
                if entity == "customer" && id == "cust-orphan"
        ),
        "spendable points without a holder row must refuse, got {err:?}"
    );

    let zeroed = repo
        .get_account_by_customer("cust-orphan-zero")
        .unwrap()
        .unwrap();
    assert_eq!(zeroed.points, 0);
    assert_eq!(zeroed.lifetime_points, 2000);

    let held = repo.get_account_by_customer("cust-held").unwrap().unwrap();
    assert_eq!(held.points, 500);
}

// -- Bug: spendable points above lifetime-earned projected as live ----
//
// Every writer maintains points <= lifetime_points: earn credits both
// columns by the same amount, redeem debits only points behind a
// points >= amount guard, refund reversal debits both floored at
// zero, and erasure zeroes points. A row whose spendable balance
// exceeds everything the holder ever earned therefore arrived by
// bypassing those writers (direct write, FK-off restore, partial
// sync), and the excess is un-earned value this door must not
// project as spendable -- the same corrupt-balance refusal as the
// erased/orphaned holder above. The comparison runs on the clamped
// projection, so a negative stored lifetime (clamped to zero) beside
// positive points refuses too, while a zero balance still projects
// its lifetime accounting and equality -- earned, never redeemed --
// is the legitimate boundary.
#[test]
fn spendable_points_above_lifetime_earned_refuse_as_unearned() {
    let conn = fresh();
    seed_customer(&conn, "cust-over", "Over");
    seed_loyalty_account(&conn, "acct-over", "cust-over", 500, 200);
    seed_customer(&conn, "cust-over-neg", "Over Negative");
    seed_loyalty_account(&conn, "acct-over-neg", "cust-over-neg", 1, -5);
    seed_customer(&conn, "cust-equal", "Equal");
    seed_loyalty_account(&conn, "acct-equal", "cust-equal", 500, 500);
    seed_customer(&conn, "cust-under", "Under");
    seed_loyalty_account(&conn, "acct-under", "cust-under", 200, 500);
    seed_customer(&conn, "cust-zero-over", "Zero Over");
    seed_loyalty_account(&conn, "acct-zero-over", "cust-zero-over", 0, -5);
    let repo = LoyaltyRepository::new(&conn);

    for customer_id in ["cust-over", "cust-over-neg"] {
        let err = repo.get_account_by_customer(customer_id).unwrap_err();
        assert!(
            matches!(err, LoyaltyError::Validation { field, .. } if field == "points"),
            "unearned spendable points for {customer_id} must refuse, got {err:?}"
        );
        // Replay refuses identically and the stored row is untouched:
        // the refusal is a projection verdict, not a repair.
        let err = repo.get_account_by_customer(customer_id).unwrap_err();
        assert!(
            matches!(err, LoyaltyError::Validation { field, .. } if field == "points"),
            "replayed lookup for {customer_id} must refuse again, got {err:?}"
        );
    }
    let stored: (i64, i64) = conn
        .query_row(
            "SELECT points, lifetime_points FROM loyalty_accounts WHERE id = 'acct-over'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored, (500, 200), "refusal must not rewrite the row");

    let equal = repo.get_account_by_customer("cust-equal").unwrap().unwrap();
    assert_eq!(equal.points, 500);
    assert_eq!(equal.lifetime_points, 500);
    let under = repo.get_account_by_customer("cust-under").unwrap().unwrap();
    assert_eq!(under.points, 200);
    assert_eq!(under.lifetime_points, 500);
    let zeroed = repo
        .get_account_by_customer("cust-zero-over")
        .unwrap()
        .unwrap();
    assert_eq!(zeroed.points, 0);
    assert_eq!(zeroed.lifetime_points, 0);
}

// -- Bug: spendable points beside duplicate live holders projected ----
//
// The holder check above counts matching holder rows but only refuses
// an erased or a missing holder. Two live rows carrying the same
// customer id -- the primary key lost in a rebuilt/restored customers
// table, the same premise as the duplicate-account refusal -- still
// projected the points as a live balance, although the CRM door
// refuses that exact state as an ambiguous identity because the rows
// can disagree on who the holder is. Points presented for an
// ambiguous holder can be spent for whichever duplicate presents the
// id. A type-variant twin (TEXT beside BLOB, same rendered identity)
// is the same ambiguity the erased check already judges. Scoped to
// the spendable balance like the erasure/orphan refusals: a zero
// balance beside duplicate holders still projects its lifetime
// accounting, and a single live holder is unaffected.
#[test]
fn spendable_points_beside_duplicate_live_holders_refuse_as_ambiguous() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE customers;
         CREATE TABLE customers (id, name TEXT, erased_at TEXT);
         INSERT INTO customers (id, name, erased_at) VALUES
             ('cust-dup', 'First', NULL),
             ('cust-dup', 'Second', NULL),
             ('cust-dup-variant', 'Text', NULL),
             (CAST('cust-dup-variant' AS BLOB), 'Blob', NULL),
             ('cust-dup-zero', 'Zero First', NULL),
             ('cust-dup-zero', 'Zero Second', NULL),
             ('cust-single', 'Single', NULL);",
    )
    .unwrap();
    seed_loyalty_account(&conn, "acct-dup", "cust-dup", 500, 2000);
    seed_loyalty_account(&conn, "acct-dup-variant", "cust-dup-variant", 500, 2000);
    seed_loyalty_account(&conn, "acct-dup-zero", "cust-dup-zero", 0, 2000);
    seed_loyalty_account(&conn, "acct-single", "cust-single", 500, 2000);
    let repo = LoyaltyRepository::new(&conn);

    for customer_id in ["cust-dup", "cust-dup-variant"] {
        let err = repo.get_account_by_customer(customer_id).unwrap_err();
        assert!(
            matches!(err, LoyaltyError::Validation { field, .. } if field == "customer_id"),
            "spendable points beside duplicate live holders {customer_id} \
             must refuse, got {err:?}"
        );
        // Replay refuses identically: a projection verdict, not a repair.
        let err = repo.get_account_by_customer(customer_id).unwrap_err();
        assert!(
            matches!(err, LoyaltyError::Validation { field, .. } if field == "customer_id"),
            "replayed lookup for {customer_id} must refuse again, got {err:?}"
        );
    }

    let zeroed = repo
        .get_account_by_customer("cust-dup-zero")
        .unwrap()
        .unwrap();
    assert_eq!(zeroed.points, 0);
    assert_eq!(zeroed.lifetime_points, 2000);
    let single = repo
        .get_account_by_customer("cust-single")
        .unwrap()
        .unwrap();
    assert_eq!(single.points, 500);
}
