//! Tests for the two skip proofs.
//!
//! A wrong skip applies nothing while reporting success — so every refusal
//! below is asserted together with the control that shows the same statement
//! *is* provable when the proof's conditions hold. A negative test without its
//! control would pass just as happily against a proof that refused everything.
//! The statement layer's own tests live in `statements_tests.rs`.

//! statement *is* provable when the proof's conditions hold. A negative test
//! without its control would pass just as happily against a proof that refused
//! everything.

use super::*;

fn fresh() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    conn
}

/// Ask the proof the way the runner does.
fn satisfied(conn: &Connection, statement: &str, error_message: &str) -> bool {
    already_satisfied(conn, statement, error_message).unwrap()
}

fn count(conn: &Connection, sql: &str) -> i64 {
    conn.query_row(sql, [], |row| row.get(0)).unwrap()
}

/// The error SQLite raises for the init script's seed on a database where
/// `20260831_loyalty_multiplier_fixedpoint.sql` has already run.
const ABSENT_COLUMN_ERROR: &str = "table loyalty_tiers has no column named earn_multiplier";

/// The schema that migration leaves behind: the column the seed names is gone,
/// replaced by the millionths one.
fn loyalty_after_the_fixedpoint_migration() -> Connection {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE loyalty_tiers (\
             id TEXT PRIMARY KEY,\
             name TEXT NOT NULL,\
             earn_multiplier_millionths INTEGER NOT NULL\
         );\
         INSERT INTO loyalty_tiers (id, name, earn_multiplier_millionths) VALUES\
             ('tier-bronze', 'Bronze', 1000000),\
             ('tier-silver', 'Silver', 1250000),\
             ('tier-gold', 'Gold', 1500000),\
             ('tier-platinum', 'Platinum', 2000000);",
    )
    .unwrap();
    conn
}

/// The init script's seed, verbatim in shape: `earn_multiplier` is absent,
/// `id` and `name` are present, and `id` is the whole primary key.
const LOYALTY_SEED: &str = "INSERT OR IGNORE INTO loyalty_tiers \
     (id, name, min_points, points_per_unit, earn_multiplier, colour, sort_order) VALUES \
     ('tier-bronze', 'Bronze', 0, 10, 1.0, '#cd7f32', 1), \
     ('tier-gold', 'Gold', 500, 10, 1.5, '#ffd700', 3);";

#[test]
fn a_seed_whose_rows_are_all_present_is_skipped() {
    let conn = loyalty_after_the_fixedpoint_migration();
    assert!(satisfied(&conn, LOYALTY_SEED, ABSENT_COLUMN_ERROR));
}

#[test]
fn a_seed_with_a_missing_row_is_never_skipped() {
    let conn = loyalty_after_the_fixedpoint_migration();
    // Control: on this schema the same statement is provable…
    assert!(satisfied(&conn, LOYALTY_SEED, ABSENT_COLUMN_ERROR));
    // …and taking away a row the seed asks for takes the proof away with it.
    conn.execute("DELETE FROM loyalty_tiers WHERE id = 'tier-gold'", [])
        .unwrap();
    assert_eq!(
        count(
            &conn,
            "SELECT COUNT(*) FROM loyalty_tiers WHERE id = 'tier-gold'"
        ),
        0
    );
    assert!(!satisfied(&conn, LOYALTY_SEED, ABSENT_COLUMN_ERROR));
}

#[test]
fn a_seed_without_or_ignore_is_never_skipped() {
    let conn = loyalty_after_the_fixedpoint_migration();
    assert!(satisfied(&conn, LOYALTY_SEED, ABSENT_COLUMN_ERROR));
    // Without `OR IGNORE` the same statement is not a no-op, so "every row is
    // already there" stops being a proof of anything.
    let plain = LOYALTY_SEED.replace("INSERT OR IGNORE", "INSERT");
    assert!(!satisfied(&conn, &plain, ABSENT_COLUMN_ERROR));
}

#[test]
fn a_seed_is_never_skipped_when_the_error_names_no_absent_column() {
    let conn = loyalty_after_the_fixedpoint_migration();
    assert!(satisfied(&conn, LOYALTY_SEED, ABSENT_COLUMN_ERROR));
    // A failure that the absence of `earn_multiplier` does not explain must not
    // be excused by it.
    assert!(!satisfied(
        &conn,
        LOYALTY_SEED,
        "table loyalty_tiers has no column named something_else"
    ));
}

#[test]
fn a_seed_that_omits_part_of_the_primary_key_is_never_skipped() {
    let conn = loyalty_after_the_fixedpoint_migration();
    assert!(satisfied(&conn, LOYALTY_SEED, ABSENT_COLUMN_ERROR));
    // The same rows, addressed by nothing: the proof cannot identify them.
    let keyless = "INSERT OR IGNORE INTO loyalty_tiers \
         (name, min_points, earn_multiplier) VALUES ('Bronze', 0, 1.0)";
    assert!(!satisfied(&conn, keyless, ABSENT_COLUMN_ERROR));
}

#[test]
fn a_seed_with_a_computed_key_value_is_never_skipped() {
    let conn = loyalty_after_the_fixedpoint_migration();
    assert!(satisfied(&conn, LOYALTY_SEED, ABSENT_COLUMN_ERROR));
    // The key's value has to be read from the statement, not evaluated.
    let computed = "INSERT OR IGNORE INTO loyalty_tiers \
         (id, name, min_points, earn_multiplier) VALUES (lower('Bronze'), 'Bronze', 0, 1.0)";
    assert!(!satisfied(&conn, computed, ABSENT_COLUMN_ERROR));
}

#[test]
fn a_seed_against_a_table_that_does_not_exist_is_never_skipped() {
    let conn = loyalty_after_the_fixedpoint_migration();
    assert!(satisfied(&conn, LOYALTY_SEED, ABSENT_COLUMN_ERROR));
    // A dropped or renamed table has no primary key to prove rows against,
    // which is exactly the case the absent-column half must not swallow.
    let dropped = LOYALTY_SEED.replace("loyalty_tiers", "loyalty_tiers_gone");
    assert!(!satisfied(
        &conn,
        &dropped,
        "table loyalty_tiers_gone has no column named earn_multiplier"
    ));
}

// ── Pre-execution proof: a seed that would insert nothing ────────

/// Ask the pre-execution proof the way the runner does.
fn would_insert_nothing(conn: &Connection, statement: &str) -> bool {
    insert_would_insert_nothing(conn, statement).unwrap()
}

/// The shape `20260813_init.sql` uses for `workspace_screens`: an
/// `AUTOINCREMENT` rowid key the seed does **not** name, plus a `UNIQUE`
/// constraint over columns the seed does name.
fn screens_like_the_init_script() -> Connection {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE screens (\
             id INTEGER PRIMARY KEY AUTOINCREMENT,\
             workspace_key TEXT NOT NULL,\
             screen_key TEXT NOT NULL,\
             sort_order INTEGER NOT NULL DEFAULT 0,\
             UNIQUE (workspace_key, screen_key)\
         );\
         INSERT INTO screens (workspace_key, screen_key, sort_order)\
             VALUES ('pos', 'grid', 1), ('pos', 'cart', 2);",
    )
    .unwrap();
    conn
}

const SCREENS_SEED: &str = "INSERT OR IGNORE INTO screens (workspace_key, screen_key, sort_order)\
     VALUES ('pos', 'grid', 1), ('pos', 'cart', 2)";

#[test]
fn a_seed_whose_rows_are_already_there_would_insert_nothing() {
    let conn = screens_like_the_init_script();
    // Control: every row the seed offers is already in the table, so running it
    // would insert nothing.
    assert!(would_insert_nothing(&conn, SCREENS_SEED));

    // An `AUTOINCREMENT` rowid the statement never names is not the only key
    // that can reject a row: the primary key works the same way.
    conn.execute_batch(
        "CREATE TABLE codes (code TEXT PRIMARY KEY, name TEXT NOT NULL);\
         INSERT INTO codes (code, name) VALUES ('IDR', 'Rupiah');",
    )
    .unwrap();
    assert!(would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO codes (code, name) VALUES ('IDR', 'Rupiah')"
    ));

    // Taking away a row the seed offers takes the proof away with it.
    conn.execute(
        "DELETE FROM screens WHERE workspace_key = 'pos' AND screen_key = 'cart'",
        [],
    )
    .unwrap();
    assert!(!would_insert_nothing(&conn, SCREENS_SEED));
}

#[test]
fn a_seed_over_a_table_with_an_insert_trigger_is_never_skipped() {
    let conn = screens_like_the_init_script();
    assert!(would_insert_nothing(&conn, SCREENS_SEED));
    // SQLite fires a BEFORE INSERT trigger even for a row `OR IGNORE` then
    // discards, so on a table that carries one the statement can have an effect
    // beyond the rows it does not insert — and is therefore run as before.
    conn.execute_batch(
        "CREATE TRIGGER screens_validate BEFORE INSERT ON screens \
         BEGIN SELECT RAISE(ABORT, 'bad screen'); END;",
    )
    .unwrap();
    assert!(!would_insert_nothing(&conn, SCREENS_SEED));
}

#[test]
fn a_partial_unique_index_is_not_evidence() {
    let conn = fresh();
    // Two tables with the same row and the same index over `code` — one partial,
    // one not. The partial index does not cover the row that is there, so the
    // attempt really would insert, and the proof must agree with the database
    // rather than with the index's column list.
    conn.execute_batch(
        "CREATE TABLE partials (id INTEGER PRIMARY KEY, code TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 1);\
         CREATE UNIQUE INDEX idx_partials_code ON partials (code) WHERE active = 1;\
         INSERT INTO partials (code, active) VALUES ('x', 0);\
         CREATE TABLE plains (id INTEGER PRIMARY KEY, code TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 1);\
         CREATE UNIQUE INDEX idx_plains_code ON plains (code);\
         INSERT INTO plains (code, active) VALUES ('x', 0);",
    )
    .unwrap();

    assert!(!would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO partials (code) VALUES ('x')"
    ));
    // Control: the same statement, the same row, an index that is not partial.
    assert!(would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO plains (code) VALUES ('x')"
    ));

    // …and both verdicts match what the database actually does.
    conn.execute_batch("INSERT OR IGNORE INTO partials (code) VALUES ('x')")
        .unwrap();
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM partials"), 2);
    conn.execute_batch("INSERT OR IGNORE INTO plains (code) VALUES ('x')")
        .unwrap();
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM plains"), 1);
}

#[test]
fn a_seed_that_names_no_unique_column_is_never_skipped() {
    let conn = screens_like_the_init_script();
    assert!(would_insert_nothing(&conn, SCREENS_SEED));
    // `workspace_key` and `sort_order` are not unique on their own, so a row
    // matching on them is not a row already there.
    assert!(!would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO screens (workspace_key, sort_order) VALUES ('pos', 1)"
    ));
}

#[test]
fn a_null_in_a_unique_column_is_not_evidence() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE nullables (id INTEGER PRIMARY KEY, tag TEXT UNIQUE);\
         INSERT INTO nullables (tag) VALUES (NULL);",
    )
    .unwrap();
    // SQLite treats NULLs as distinct, so the second NULL is inserted rather
    // than ignored — and a `NULL` literal never matches `column = ?` anyway.
    assert!(!would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO nullables (tag) VALUES (NULL)"
    ));
    conn.execute_batch("INSERT OR IGNORE INTO nullables (tag) VALUES (NULL)")
        .unwrap();
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM nullables"), 2);
}

#[test]
fn only_the_plain_seed_shape_is_skipped_before_execution() {
    let conn = screens_like_the_init_script();
    assert!(would_insert_nothing(&conn, SCREENS_SEED));
    // Without `OR IGNORE` the statement is not a no-op.
    assert!(!would_insert_nothing(
        &conn,
        &SCREENS_SEED.replacen("INSERT OR IGNORE", "INSERT", 1)
    ));
    // A `SELECT` source offers rows the proof cannot read.
    assert!(!would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO screens (workspace_key, screen_key) SELECT 'pos', 'grid'"
    ));
    // Anything following the rows means this is not the shape the proof read.
    let mut trailing = SCREENS_SEED.to_string();
    trailing.push_str(" RETURNING id");
    assert!(!would_insert_nothing(&conn, &trailing));
    // And a statement whose rows are malformed is not a skip either.
    assert!(!would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO screens (workspace_key, screen_key) VALUES ('pos')"
    ));
}

#[test]
fn create_table_is_never_skipped() {
    let conn = loyalty_after_the_fixedpoint_migration();
    // `sqlite_master.sql` is not a record of the statement that created the
    // table, so agreement there would prove nothing.
    assert!(!satisfied(
        &conn,
        "CREATE TABLE loyalty_tiers (id TEXT PRIMARY KEY, name TEXT NOT NULL)",
        "table loyalty_tiers already exists"
    ));
}

#[test]
fn a_statement_kind_the_proof_cannot_read_is_never_skipped() {
    let conn = loyalty_after_the_fixedpoint_migration();
    assert!(!satisfied(
        &conn,
        "UPDATE loyalty_tiers SET name = name, earn_multiplier = 1.0",
        ABSENT_COLUMN_ERROR
    ));
}

#[test]
fn add_column_proof_compares_the_whole_declaration() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE products (id TEXT PRIMARY KEY, sku TEXT NOT NULL DEFAULT 'x')",
    )
    .unwrap();

    let matching = "ALTER TABLE products ADD COLUMN sku TEXT NOT NULL DEFAULT 'x'";
    assert!(satisfied(&conn, matching, "duplicate column name: sku"));
    // Control: the same column, a different default.
    assert!(!satisfied(
        &conn,
        "ALTER TABLE products ADD COLUMN sku TEXT NOT NULL DEFAULT 'y'",
        "duplicate column name: sku"
    ));
    // Control: the same column, nullability dropped.
    assert!(!satisfied(
        &conn,
        "ALTER TABLE products ADD COLUMN sku TEXT DEFAULT 'x'",
        "duplicate column name: sku"
    ));
    // A different column entirely.
    assert!(!satisfied(
        &conn,
        "ALTER TABLE products ADD COLUMN missing TEXT",
        "duplicate column name: sku"
    ));
}

#[test]
fn add_column_with_a_constraint_the_catalogue_does_not_record_is_never_skipped() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE parents (id TEXT PRIMARY KEY);\
         CREATE TABLE products (id TEXT PRIMARY KEY, sku TEXT NOT NULL DEFAULT 'x');\
         CREATE TABLE plain (id TEXT PRIMARY KEY, sku TEXT);",
    )
    .unwrap();
    // Control: the exact declaration the catalogue records is provable.
    assert!(satisfied(
        &conn,
        "ALTER TABLE products ADD COLUMN sku TEXT NOT NULL DEFAULT 'x'",
        "duplicate column name: sku"
    ));
    // `pragma_table_info` records type, nullability and default — nothing
    // else. A declaration carrying any further constraint asks for more
    // than the existing column is proved to have, so agreement on the
    // recorded three must not skip it.
    for statement in [
        "ALTER TABLE products ADD COLUMN sku TEXT NOT NULL DEFAULT 'x' CHECK (sku <> '')",
        "ALTER TABLE products ADD COLUMN sku TEXT NOT NULL DEFAULT 'x' \
         CONSTRAINT sku_nonempty CHECK (sku <> '')",
        "ALTER TABLE products ADD COLUMN sku TEXT NOT NULL DEFAULT 'x' REFERENCES parents (id)",
        "ALTER TABLE products ADD COLUMN sku TEXT NOT NULL DEFAULT 'x' \
         REFERENCES parents (id) ON DELETE CASCADE",
        "ALTER TABLE products ADD COLUMN sku TEXT NOT NULL DEFAULT 'x' COLLATE NOCASE",
        "ALTER TABLE products ADD COLUMN sku TEXT NOT NULL DEFAULT 'x' UNIQUE",
        "ALTER TABLE products ADD COLUMN sku TEXT NOT NULL DEFAULT 'x' PRIMARY KEY",
        "ALTER TABLE plain ADD COLUMN sku TEXT GENERATED ALWAYS AS ('x') VIRTUAL",
        "ALTER TABLE plain ADD COLUMN sku TEXT GENERATED ALWAYS AS ('x') STORED",
    ] {
        assert!(
            !satisfied(&conn, statement, "duplicate column name: sku"),
            "must not skip: {statement}"
        );
    }
}

#[test]
fn a_seed_key_with_an_escaped_quote_is_proved_present() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE people (id TEXT PRIMARY KEY, name TEXT NOT NULL);\
         INSERT INTO people (id, name) VALUES ('o''brien', 'O''Brien');",
    )
    .unwrap();
    // The doubled quote in the statement is one quote in the value, so
    // both proofs must look the row up under `o'brien`, not `o''brien`.
    assert!(would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO people (id, name) VALUES ('o''brien', 'O''Brien')"
    ));
    assert!(satisfied(
        &conn,
        "INSERT OR IGNORE INTO people (id, name, legacy_name) \
         VALUES ('o''brien', 'O''Brien', 'legacy')",
        "table people has no column named legacy_name"
    ));
}

#[test]
fn a_seed_naming_a_generated_or_absent_column_is_never_skipped_before_execution() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE codes (\
             id TEXT PRIMARY KEY,\
             label TEXT GENERATED ALWAYS AS (id || '-label') STORED\
         );\
         INSERT INTO codes (id) VALUES ('a');",
    )
    .unwrap();
    // Control: the plain seed over the same row is provable.
    assert!(would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO codes (id) VALUES ('a')"
    ));
    // Executing either of these raises — a generated column cannot be
    // inserted into and `legacy` does not exist — and `OR IGNORE` does
    // not swallow either error. A duplicate key must not turn that
    // failure into a silent skip.
    assert!(!would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO codes (id, label) VALUES ('a', 'a-label')"
    ));
    assert!(!would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO codes (id, legacy) VALUES ('a', 'x')"
    ));
    // The post-error proof excuses an absent column, never a generated
    // one: the generated column is present, and naming it is the error.
    assert!(!satisfied(
        &conn,
        "INSERT OR IGNORE INTO codes (id, label, legacy) VALUES ('a', 'a-label', 'x')",
        "table codes has no column named legacy"
    ));
}

#[test]
fn a_seed_with_anything_after_its_rows_is_never_skipped_after_an_error() {
    let conn = loyalty_after_the_fixedpoint_migration();
    assert!(satisfied(&conn, LOYALTY_SEED, ABSENT_COLUMN_ERROR));
    // An upsert tail asks for an update the rows being present does not
    // prove, and a `RETURNING` tail is not the plain seed shape either:
    // the pre-execution proof already refuses both, and the post-error
    // proof must not be the laxer of the two.
    for tail in [
        " ON CONFLICT (id) DO UPDATE SET name = excluded.name",
        " RETURNING id",
    ] {
        let statement = format!("{}{tail}", LOYALTY_SEED.trim_end_matches(';'));
        assert!(
            !satisfied(&conn, &statement, ABSENT_COLUMN_ERROR),
            "must not skip: {statement}"
        );
    }
}

#[test]
fn create_index_view_and_trigger_skip_only_the_exact_stored_body() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE t (id TEXT PRIMARY KEY, code TEXT NOT NULL, name TEXT);\
         CREATE UNIQUE INDEX idx_t_code ON t (code);\
         CREATE VIEW v_t AS SELECT id, code FROM t WHERE name = 'x';\
         CREATE TRIGGER trg AFTER INSERT ON t BEGIN UPDATE t SET name = 'x'; END;\
         CREATE TEMP VIEW v_temp AS SELECT id FROM t;\
         CREATE TEMP TRIGGER trg_temp AFTER INSERT ON t BEGIN SELECT 1; END;",
    )
    .unwrap();

    // The exact stored body, modulo the case, spacing, comments and
    // `IF NOT EXISTS` SQLite itself does not preserve, is provable.
    for (statement, error) in [
        (
            "create unique index if not exists idx_t_code on t(code);",
            "index idx_t_code already exists",
        ),
        (
            "CREATE UNIQUE INDEX \"idx_t_code\" ON t (code) -- the code index\n",
            "index idx_t_code already exists",
        ),
        (
            "CREATE VIEW IF NOT EXISTS v_t AS select id, code from t where name = 'x'",
            "view v_t already exists",
        ),
        (
            "create trigger if not exists trg after insert on t \
             begin update t set name = 'x'; end;",
            "trigger trg already exists",
        ),
    ] {
        assert!(satisfied(&conn, statement, error), "must skip: {statement}");
    }

    // Any change to the body — or to what kind of object it is — is a
    // different statement wearing an existing name, and is surfaced.
    for (statement, error) in [
        (
            "CREATE UNIQUE INDEX idx_t_code ON t (code, name)",
            "index idx_t_code already exists",
        ),
        (
            "CREATE UNIQUE INDEX idx_t_code ON t (code) WHERE code IS NOT NULL",
            "index idx_t_code already exists",
        ),
        (
            "CREATE INDEX idx_t_code ON t (code)",
            "index idx_t_code already exists",
        ),
        (
            "CREATE VIEW v_t AS SELECT id FROM t WHERE name = 'x'",
            "view v_t already exists",
        ),
        (
            // A string literal's case is part of the body.
            "CREATE VIEW v_t AS SELECT id, code FROM t WHERE name = 'X'",
            "view v_t already exists",
        ),
        (
            "CREATE TRIGGER trg BEFORE INSERT ON t BEGIN UPDATE t SET name = 'x'; END",
            "trigger trg already exists",
        ),
        (
            "CREATE TRIGGER trg AFTER INSERT ON t BEGIN UPDATE t SET name = 'y'; END",
            "trigger trg already exists",
        ),
        (
            "CREATE TRIGGER trg AFTER INSERT ON t BEGIN DELETE FROM t; END",
            "trigger trg already exists",
        ),
        // The error must name this object, and the object must be stored.
        (
            "CREATE UNIQUE INDEX idx_t_code ON t (code)",
            "index idx_other already exists",
        ),
        (
            "CREATE INDEX idx_missing ON t (code)",
            "index idx_missing already exists",
        ),
        (
            // An autoindex has no stored SQL to compare against.
            "CREATE INDEX sqlite_autoindex_t_1 ON t (code)",
            "index sqlite_autoindex_t_1 already exists",
        ),
        // Schema-qualified names are not the plain shape the proof reads.
        (
            "CREATE UNIQUE INDEX main.idx_t_code ON t (code)",
            "index idx_t_code already exists",
        ),
        (
            "CREATE VIEW main.v_t AS SELECT id, code FROM t WHERE name = 'x'",
            "view v_t already exists",
        ),
        (
            "CREATE TRIGGER main.trg AFTER INSERT ON t BEGIN UPDATE t SET name = 'x'; END",
            "trigger trg already exists",
        ),
        // Temporary objects live in `sqlite_temp_master`, which the proof
        // does not read, and a virtual table is a table: never skipped.
        (
            "CREATE TEMP VIEW v_temp AS SELECT id FROM t",
            "view v_temp already exists",
        ),
        (
            "CREATE TEMP TRIGGER trg_temp AFTER INSERT ON t BEGIN SELECT 1; END",
            "trigger trg_temp already exists",
        ),
        (
            "CREATE VIRTUAL TABLE vt USING fts5 (x)",
            "table vt already exists",
        ),
    ] {
        assert!(
            !satisfied(&conn, statement, error),
            "must not skip: {statement}"
        );
    }
}

#[test]
fn add_column_proves_only_the_exact_recorded_declaration() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE a (id TEXT PRIMARY KEY, sku VARCHAR(255) NOT NULL DEFAULT 'x');\
         CREATE TABLE b (id TEXT PRIMARY KEY, n INTEGER NOT NULL DEFAULT -1);\
         CREATE TABLE c (id TEXT PRIMARY KEY, x INTEGER DEFAULT (1 + 2));\
         CREATE TABLE d (id TEXT PRIMARY KEY, ts TEXT DEFAULT (strftime('%s', 'now')));\
         CREATE TABLE e (id TEXT PRIMARY KEY, sku TEXT DEFAULT 'CHECK');\
         CREATE TABLE f (id TEXT PRIMARY KEY, x INTEGER DEFAULT (CASE WHEN 1 THEN 2 ELSE 3 END));\
         CREATE TABLE g (id TEXT PRIMARY KEY, sku TEXT DEFAULT 'x');\
         CREATE TABLE h (id TEXT PRIMARY KEY, sku TEXT GENERATED ALWAYS AS ('x') VIRTUAL);",
    )
    .unwrap();

    for statement in [
        // Without the optional COLUMN keyword, quoted, lower-case, and
        // with NOT NULL after the default: the same declaration.
        "alter table \"a\" add \"sku\" varchar(255) default 'x' not null",
        "ALTER TABLE b ADD COLUMN n INTEGER NOT NULL DEFAULT -1",
        "ALTER TABLE b ADD COLUMN n INTEGER NOT NULL DEFAULT (-1)",
        // Parentheses SQLite strips from the stored default, however
        // many layers the statement wraps it in.
        "ALTER TABLE c ADD COLUMN x INTEGER DEFAULT ((1 + 2))",
        "ALTER TABLE d ADD COLUMN ts TEXT DEFAULT (strftime('%s', 'now'))",
        // A constraint keyword inside a string literal is not a constraint.
        "ALTER TABLE e ADD COLUMN sku TEXT DEFAULT 'CHECK'",
        // Nor is one inside a parenthesised default expression.
        "ALTER TABLE f ADD COLUMN x INTEGER DEFAULT (CASE WHEN 1 THEN 2 ELSE 3 END)",
        // Explicit NULL is the nullability the catalogue records.
        "ALTER TABLE g ADD COLUMN sku TEXT NULL DEFAULT 'x'",
    ] {
        let column = if statement.contains("sku") {
            "sku"
        } else if statement.contains(" ts ") {
            "ts"
        } else if statement.contains(" n ") {
            "n"
        } else {
            "x"
        };
        assert!(
            satisfied(
                &conn,
                statement,
                &format!("duplicate column name: {column}")
            ),
            "must skip: {statement}"
        );
    }

    for (statement, error) in [
        // A different recorded declaration.
        (
            "ALTER TABLE a ADD COLUMN sku VARCHAR(100) NOT NULL DEFAULT 'x'",
            "duplicate column name: sku",
        ),
        (
            "ALTER TABLE c ADD COLUMN x INTEGER DEFAULT (1) + (2)",
            "duplicate column name: x",
        ),
        // The error must be the duplicate-column error for this column.
        (
            "ALTER TABLE a ADD COLUMN sku VARCHAR(255) NOT NULL DEFAULT 'x'",
            "duplicate column name: other",
        ),
        (
            "ALTER TABLE a ADD COLUMN sku VARCHAR(255) NOT NULL DEFAULT 'x'",
            "table a already exists",
        ),
        // No such table, no such column, a schema-qualified table, and a
        // generated column `pragma_table_info` does not report.
        (
            "ALTER TABLE missing ADD COLUMN sku TEXT",
            "duplicate column name: sku",
        ),
        (
            "ALTER TABLE a ADD COLUMN missing TEXT",
            "duplicate column name: missing",
        ),
        (
            "ALTER TABLE main.a ADD COLUMN sku VARCHAR(255) NOT NULL DEFAULT 'x'",
            "duplicate column name: sku",
        ),
        (
            "ALTER TABLE h ADD COLUMN sku TEXT",
            "duplicate column name: sku",
        ),
        // Not an ADD COLUMN at all.
        (
            "ALTER TABLE a DROP COLUMN sku",
            "duplicate column name: sku",
        ),
        (
            "ALTER INDEX a ADD COLUMN sku TEXT",
            "duplicate column name: sku",
        ),
    ] {
        assert!(
            !satisfied(&conn, statement, error),
            "must not skip: {statement}"
        );
    }
}

#[test]
fn a_seed_after_an_error_needs_both_halves_of_the_proof() {
    let conn = loyalty_after_the_fixedpoint_migration();
    assert!(satisfied(&conn, LOYALTY_SEED, ABSENT_COLUMN_ERROR));

    // Every named column present: nothing explains the failure.
    assert!(!satisfied(
        &conn,
        "INSERT OR IGNORE INTO loyalty_tiers (id, name) VALUES ('tier-bronze', 'Bronze')",
        ABSENT_COLUMN_ERROR
    ));
    // No named column present: a stale table reference, not a stale column.
    assert!(!satisfied(
        &conn,
        "INSERT OR IGNORE INTO loyalty_tiers (legacy_a, legacy_b) VALUES ('a', 'b')",
        "table loyalty_tiers has no column named legacy_a"
    ));
    // Quoted identifiers are the same seed; a schema-qualified table is
    // not the plain shape.
    assert!(satisfied(
        &conn,
        "INSERT OR IGNORE INTO \"loyalty_tiers\" (\"id\", \"name\", \"earn_multiplier\") \
         VALUES ('tier-bronze', 'Bronze', 1.0)",
        ABSENT_COLUMN_ERROR
    ));
    assert!(!satisfied(
        &conn,
        "INSERT OR IGNORE INTO main.loyalty_tiers (id, name, earn_multiplier) \
         VALUES ('tier-bronze', 'Bronze', 1.0)",
        ABSENT_COLUMN_ERROR
    ));

    // A composite primary key must be named in full and matched in full.
    conn.execute_batch(
        "CREATE TABLE pair (a TEXT, b TEXT, name TEXT, PRIMARY KEY (a, b));\
         INSERT INTO pair (a, b, name) VALUES ('x', 'y', 'one'), ('x', 'z', 'two');",
    )
    .unwrap();
    assert!(satisfied(
        &conn,
        "INSERT OR IGNORE INTO pair (a, b, legacy) VALUES ('x', 'y', 1), ('x', 'z', 2)",
        "table pair has no column named legacy"
    ));
    assert!(!satisfied(
        &conn,
        "INSERT OR IGNORE INTO pair (a, legacy) VALUES ('x', 1)",
        "table pair has no column named legacy"
    ));
    assert!(!satisfied(
        &conn,
        "INSERT OR IGNORE INTO pair (a, b, legacy) VALUES ('x', 'missing', 1)",
        "table pair has no column named legacy"
    ));
}

#[test]
fn seed_literal_shapes_that_are_not_plain_literals_are_never_proved() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE nums (code INTEGER PRIMARY KEY, label TEXT);\
         INSERT INTO nums (code) VALUES (-5), (0), (5), (9223372036854775807);\
         CREATE TABLE texts (code TEXT PRIMARY KEY);\
         INSERT INTO texts (code) VALUES ('5'), (''), ('x');\
         CREATE TABLE reals (code REAL PRIMARY KEY);\
         INSERT INTO reals (code) VALUES (1.5);\
         CREATE TABLE keyless (code TEXT);\
         INSERT INTO keyless (code) VALUES ('x');",
    )
    .unwrap();

    // Plain literals the proof can read: signed and unsigned integers,
    // the empty string, and — through column affinity, exactly as the
    // probe query compares them — a text literal against an integer key
    // and an integer literal against a text key.
    for statement in [
        "INSERT OR IGNORE INTO nums (code) VALUES (-5)",
        "INSERT OR IGNORE INTO nums (code) VALUES (0)",
        "INSERT OR IGNORE INTO nums (code) VALUES (9223372036854775807)",
        "INSERT OR IGNORE INTO nums (code) VALUES ('5')",
        "INSERT OR IGNORE INTO texts (code) VALUES (5)",
        "INSERT OR IGNORE INTO texts (code) VALUES ('')",
    ] {
        assert!(
            would_insert_nothing(&conn, statement),
            "must skip: {statement}"
        );
    }

    // Everything the proof would have to evaluate, guess, or read as a
    // different type than it is: refused, and therefore executed as
    // before — including shapes SQLite would in fact discard.
    for statement in [
        "INSERT OR IGNORE INTO nums (code) VALUES (+5)",
        "INSERT OR IGNORE INTO nums (code) VALUES (5.0)",
        "INSERT OR IGNORE INTO reals (code) VALUES (1.5)",
        "INSERT OR IGNORE INTO nums (code) VALUES (0x5)",
        "INSERT OR IGNORE INTO nums (code) VALUES (TRUE)",
        "INSERT OR IGNORE INTO nums (code) VALUES (X'35')",
        "INSERT OR IGNORE INTO nums (code) VALUES (\"5\")",
        "INSERT OR IGNORE INTO nums (code) VALUES (('5'))",
        "INSERT OR IGNORE INTO nums (code) VALUES (-'5')",
        "INSERT OR IGNORE INTO nums (code) VALUES (9223372036854775808)",
        "INSERT OR IGNORE INTO texts (code) VALUES (lower('X'))",
        "INSERT OR IGNORE INTO texts (code) VALUES (lower('X', 'Y'))",
        // Not the plain seed shape at all.
        "INSERT OR IGNORE INTO nums VALUES (5, 'five')",
        "INSERT OR IGNORE INTO nums () VALUES ()",
        "INSERT OR IGNORE INTO nums (code) VALUES (5),",
        "INSERT OR IGNORE nums (code) VALUES (5)",
        "INSERT OR REPLACE INTO nums (code) VALUES (5)",
        "INSERT OR IGNORE INTO nums (code || '') VALUES ('5')",
        "INSERT OR IGNORE INTO main.nums (code) VALUES (5)",
        "INSERT OR IGNORE INTO missing (code) VALUES (5)",
        "INSERT OR IGNORE INTO nums (rowid, code) VALUES (1, 5)",
        // A row that is there, but no uniqueness constraint to reject it.
        "INSERT OR IGNORE INTO keyless (code) VALUES ('x')",
    ] {
        assert!(
            !would_insert_nothing(&conn, statement),
            "must not skip: {statement}"
        );
    }
}

#[test]
fn an_expression_index_is_not_evidence_but_a_plain_unique_index_is() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE exprs (id INTEGER PRIMARY KEY, code TEXT NOT NULL);\
         CREATE UNIQUE INDEX idx_exprs_lower_code ON exprs (lower(code));\
         INSERT INTO exprs (code) VALUES ('X');\
         CREATE TABLE mixed (id INTEGER PRIMARY KEY, code TEXT NOT NULL);\
         CREATE UNIQUE INDEX idx_mixed_lower_code ON mixed (lower(code));\
         CREATE UNIQUE INDEX idx_mixed_code ON mixed (code);\
         INSERT INTO mixed (code) VALUES ('X');",
    )
    .unwrap();

    // Executing this seed would in fact insert nothing — the expression
    // index rejects 'x' — but the proof cannot compare an expression
    // against the statement's literals, so it refuses and the statement
    // runs as before.
    assert!(!would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO exprs (code) VALUES ('x')"
    ));
    conn.execute_batch("INSERT OR IGNORE INTO exprs (code) VALUES ('x')")
        .unwrap();
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM exprs"), 1);

    // The same seed is provable through a plain unique index beside the
    // expression one, and through the primary key alone.
    assert!(would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO mixed (code) VALUES ('X')"
    ));
    assert!(would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO exprs (id, code) VALUES (1, 'anything')"
    ));
}

#[test]
fn insert_trigger_detection_is_conservative_about_the_word_insert() {
    // The detection is textual (`upper(sql) LIKE '%INSERT%'`), so a
    // trigger that can never fire on INSERT still blocks the skip when
    // its body merely mentions the word. That costs a skip, never a
    // wrong one — pinned so the conservatism is a decision, not a drift.
    for trigger in [
        "CREATE TABLE audit (note TEXT);\
         CREATE TRIGGER screens_audit AFTER UPDATE ON screens \
         BEGIN INSERT INTO audit (note) VALUES ('updated'); END;",
        "CREATE TRIGGER screens_audit AFTER DELETE ON screens \
         BEGIN UPDATE screens SET sort_order = sort_order + insert_count; END;",
        "CREATE TRIGGER screens_audit AFTER UPDATE ON screens \
         BEGIN SELECT 'insert'; END;",
    ] {
        let conn = screens_like_the_init_script();
        assert!(would_insert_nothing(&conn, SCREENS_SEED));
        // `insert_count` need not exist for the trigger to be created;
        // the text is what the detection reads.
        conn.execute_batch(trigger).unwrap();
        assert!(
            !would_insert_nothing(&conn, SCREENS_SEED),
            "must not skip with trigger: {trigger}"
        );
    }

    // A trigger on another table, however it is worded, does not block.
    let conn = screens_like_the_init_script();
    conn.execute_batch(
        "CREATE TABLE other (id INTEGER PRIMARY KEY);\
         CREATE TRIGGER other_validate BEFORE INSERT ON other \
         BEGIN SELECT RAISE(ABORT, 'bad'); END;",
    )
    .unwrap();
    assert!(would_insert_nothing(&conn, SCREENS_SEED));
}

#[test]
fn a_duplicate_seed_row_is_proved_even_if_its_other_values_would_fail() {
    // The pre-execution question is whether executing inserts nothing.
    // A duplicate key makes `OR IGNORE` discard the row before its
    // CHECK or REFERENCES value is ever judged — measured against
    // SQLite, both statements below insert nothing — so proving the
    // skip is faithful to execution, unlike an ADD COLUMN declaration
    // carrying those constraints, which asks for more than exists.
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE parents (id TEXT PRIMARY KEY);\
         INSERT INTO parents (id) VALUES ('p1');\
         CREATE TABLE checked (id TEXT PRIMARY KEY, x INTEGER CHECK (x > 0));\
         INSERT INTO checked (id, x) VALUES ('a', 5);\
         CREATE TABLE referencing (id TEXT PRIMARY KEY, parent TEXT REFERENCES parents (id));\
         INSERT INTO referencing (id, parent) VALUES ('a', 'p1');",
    )
    .unwrap();
    assert!(would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO checked (id, x) VALUES ('a', -5)"
    ));
    assert!(would_insert_nothing(
        &conn,
        "INSERT OR IGNORE INTO referencing (id, parent) VALUES ('a', 'missing')"
    ));
    conn.execute_batch(
        "INSERT OR IGNORE INTO checked (id, x) VALUES ('a', -5);\
         INSERT OR IGNORE INTO referencing (id, parent) VALUES ('a', 'missing');",
    )
    .unwrap();
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM checked"), 1);
    assert_eq!(count(&conn, "SELECT COUNT(*) FROM referencing"), 1);
}
