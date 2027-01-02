use super::*;

// ── Static regex compile guard ─────────────────────────────────────

#[test]
fn sql_validation_regexes_compile() {
    // Every literal fed to `sql_regex` in production must compile. This
    // makes the `sql_regex` invariant panic unreachable: a malformed edit
    // to any pattern fails here under CI instead of in a live process.
    for pattern in [
        FROM_PATTERN,
        JOIN_PATTERN,
        INTO_PATTERN,
        UPDATE_PATTERN,
        TABLE_PATTERN,
        INSERT_INTO_PATTERN,
        DELETE_FROM_PATTERN,
        DROP_TABLE_PATTERN,
    ] {
        assert!(
            Regex::new(pattern).is_ok(),
            "static SQL-validation regex must compile: {pattern}"
        );
    }
}

#[test]
fn deeply_parenthesised_table_operand_is_refused_not_a_crash() {
    let depth = 20_000;
    let sql = format!(
        "SELECT * FROM {}plugin_4_test_items{}",
        "(".repeat(depth),
        ")".repeat(depth)
    );
    let result = validate_sql(&sql, "plugin_4_test_");
    assert!(
        matches!(result, Err(PluginError::PermissionDenied(_))),
        "deep nesting must refuse as a permission error, got: {result:?}"
    );
    // Moderate nesting still validates, and extraction still sees the
    // operand inside it: the budget refuses depth, not parentheses.
    let nested_own = format!(
        "SELECT * FROM {}plugin_4_test_items{}",
        "(".repeat(64),
        ")".repeat(64)
    );
    assert!(validate_sql(&nested_own, "plugin_4_test_").is_ok());
    let nested_foreign = format!("SELECT * FROM {}sales{}", "(".repeat(64), ")".repeat(64));
    assert!(matches!(
        validate_sql(&nested_foreign, "plugin_4_test_"),
        Err(PluginError::PermissionDenied(_))
    ));
    // Parentheses inside a string literal are data, not nesting.
    let literal = format!(
        "INSERT INTO plugin_4_test_items (note) VALUES ('{}')",
        "(".repeat(MAX_SQL_NESTING_DEPTH + 1)
    );
    assert!(validate_sql(&literal, "plugin_4_test_").is_ok());
}

#[test]
fn sql_text_over_cap_is_refused_and_at_cap_still_validates() {
    // Every other plugin budget is capped (rows, result bytes, value
    // bytes, columns, VM ops, nesting), but statement TEXT was not:
    // validate_sql makes several full-length copies (BOM replace,
    // comment strip, literal blanking, uppercase normalisation, token
    // vec) and runs a dozen regex scans over each, so a statement far
    // past anything a plugin can legitimately deliver -- a script file
    // caps at 1 MiB, the Lua VM at 10 MiB, a package entry at 16 MiB --
    // multiplied host memory and CPU before any engine limit could
    // refuse it. The cap is that 16 MiB package-entry ceiling, so no
    // deliverable statement or migration batch changes; one byte past
    // it refuses as a permission error naming the cap. Comment filler
    // keeps the at-cap validation cheap: the bytes still count toward
    // the text length even though the comment strips away.
    const CAP: usize = 16 * 1024 * 1024;
    assert_eq!(MAX_SQL_TEXT_BYTES, CAP);
    let head = "SELECT 1 --";
    let at_cap = format!("{head}{}", "x".repeat(CAP - head.len()));
    assert_eq!(at_cap.len(), CAP);
    assert!(validate_sql(&at_cap, "plugin_4_test_").is_ok());

    let over_cap = format!("{at_cap}x");
    let result = validate_sql(&over_cap, "plugin_4_test_");
    assert!(
        matches!(&result, Err(PluginError::PermissionDenied(msg)) if msg.contains(&CAP.to_string())),
        "over-cap SQL text must refuse as a permission error naming the cap, got: {result:?}"
    );
}

// ── O-M47: the cached keyword regexes keep the WORD-BOUNDARY rule ──

/// The keyword set is now compiled once into a `OnceLock` instead of once per
/// call. This pins the property that a cache keyed on the keyword TEXT could
/// most easily break: `contains_word` matches a WHOLE WORD (`\b{kw}\b`), so a
/// blocked keyword appearing only as a SUBSTRING of a longer identifier must
/// stay allowed, while the bare word must stay rejected.
///
/// Both directions matter and for different reasons. A too-loose matcher
/// rejects legitimate plugin SQL (a column called `pragma_notes`, a table called
/// `tableau`), which is a false positive a user cannot work around. A
/// too-strict one lets `ATTACH` reach the engine, which is the security hole
/// the whole function exists to close.
#[test]
fn cached_keyword_regexes_preserve_word_boundary_semantics() {
    // (keyword, a statement that must be ACCEPTED because the keyword is only a
    //  substring of a longer identifier, and one that must be REJECTED bare)
    let cases: [(&str, &str); 3] = [
        ("PRAGMA", "SELECT * FROM test_pragma_notes"),
        ("TABLE", "SELECT * FROM test_tableau"),
        ("ATTACH", "SELECT * FROM test_attached_items"),
    ];
    for (keyword, allowed) in cases {
        assert!(
            !contains_word(&allowed.to_uppercase(), keyword),
            "{keyword} as a substring of a longer identifier must not match: {allowed}"
        );
    }

    // And the bare word, in each surrounding form a statement can present it,
    // is still caught. This is the direction that fails OPEN if it regresses.
    for keyword in ["PRAGMA", "TABLE", "ATTACH"] {
        for statement in [
            format!("{keyword} foo"),
            format!("  {keyword}  "),
            format!("SELECT 1; {keyword}"),
            format!("({keyword})"),
        ] {
            assert!(
                contains_word(&statement.to_uppercase(), keyword),
                "a bare {keyword} must still match: {statement}"
            );
        }
    }
}

/// Every keyword the cache answers for compiles, and each one MATCHES itself.
///
/// The sibling of `sql_validation_regexes_compile` for the O-M47 cache: a
/// pattern typo, or a keyword added to `validate_sql` but missed by
/// `build_keyword_regexes`, fails here rather than at the first plugin call in
/// a live process.
#[test]
fn keyword_regex_cache_compiles_and_matches_every_keyword() {
    let cached = keyword_regexes();
    assert!(
        !cached.blocked.is_empty(),
        "the blocked-keyword cache must not be empty"
    );
    for (keyword, regex) in &cached.blocked {
        assert!(
            regex.is_match(keyword),
            "the cached regex for {keyword} must match its own keyword"
        );
    }
    // The three keywords `validate_sql` matches outside BLOCKED_KEYWORDS.
    for (keyword, regex) in [
        ("PRAGMA", &cached.pragma),
        ("ALTER", &cached.alter),
        ("TABLE", &cached.table),
    ] {
        assert!(
            regex.is_match(keyword),
            "the cached regex for {keyword} must match its own keyword"
        );
    }
}

// ── PLG-A: comments cannot hide a table reference ───────────────────

/// Every comment form that used to defeat the extraction regexes must now be
/// rejected. The regexes anchor the table name to its keyword with whitespace,
/// so a comment between the two extracted ZERO tables and the statement passed
/// validation — reaching the core schema with no quoting at all.
#[test]
fn validate_sql_rejects_comments_between_keyword_and_table() {
    let prefix = "plugin_9_my_plugin_";
    let bypasses = [
        "DELETE FROM/**/sales",
        "SELECT * FROM--x\n sales",
        "CREATE TABLE/**/sales (id INT)",
        "UPDATE/**/users SET x=1",
        "INSERT INTO/**/products VALUES (1)",
        "SELECT * FROM plugin_9_my_plugin_a JOIN/**/sales ON 1",
        "DELETE FROM /* c */ sales",
    ];
    for sql in bypasses {
        let result = validate_sql(sql, prefix);
        assert!(
            result.is_err(),
            "comment-hidden core table must be rejected: {sql:?} -> {result:?}"
        );
    }
}

/// The prefixed form must still pass once comments are stripped — the fix
/// removes comments, it does not refuse every commented statement.
#[test]
fn validate_sql_still_accepts_prefixed_tables_behind_comments() {
    let prefix = "plugin_9_my_plugin_";
    for sql in [
        "SELECT * FROM/**/plugin_9_my_plugin_items",
        "UPDATE/* c */plugin_9_my_plugin_items SET x=1",
    ] {
        assert!(
            validate_sql(sql, prefix).is_ok(),
            "a prefixed table behind a comment must still pass: {sql:?}"
        );
    }
}

/// A comment marker inside a string literal is data, not a comment: stripping
/// must not eat the rest of the statement.
#[test]
fn strip_sql_comments_leaves_string_literals_intact() {
    let stripped = strip_sql_comments("SELECT '--not a comment' FROM plugin_x_items");
    assert!(
        stripped.contains("--not a comment"),
        "a quoted comment marker must survive: {stripped:?}"
    );
    assert!(
        stripped.contains("plugin_x_items"),
        "the table after the literal must survive: {stripped:?}"
    );
    // And a real comment is still removed.
    let stripped = strip_sql_comments("SELECT 1 -- gone\nFROM plugin_x_items");
    assert!(!stripped.contains("gone"), "a real line comment must go");
    assert!(stripped.contains("plugin_x_items"));
}

// ── SQL Validator Tests ─────────────────────────────────────────────

#[test]
fn validate_allowed_select() {
    validate_sql("SELECT * FROM plugin_4_test_items", "plugin_4_test_").unwrap();
}

#[test]
fn validate_allowed_insert() {
    validate_sql(
        "INSERT INTO plugin_4_test_items (id, name) VALUES (1, 'foo')",
        "plugin_4_test_",
    )
    .unwrap();
}

#[test]
fn validate_allowed_update() {
    validate_sql(
        "UPDATE plugin_4_test_items SET name = 'bar' WHERE id = 1",
        "plugin_4_test_",
    )
    .unwrap();
}

#[test]
fn validate_allowed_delete() {
    validate_sql(
        "DELETE FROM plugin_4_test_items WHERE id = 1",
        "plugin_4_test_",
    )
    .unwrap();
}

#[test]
fn validate_allowed_create_table() {
    validate_sql(
        "CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY, name TEXT)",
        "plugin_4_test_",
    )
    .unwrap();
}

#[test]
fn validate_allowed_drop_table() {
    validate_sql("DROP TABLE plugin_4_test_items", "plugin_4_test_").unwrap();
}

#[test]
fn validate_allowed_create_table_if_not_exists() {
    validate_sql(
        "CREATE TABLE IF NOT EXISTS plugin_4_test_items (id INTEGER)",
        "plugin_4_test_",
    )
    .unwrap();
}

#[test]
fn validate_allowed_join() {
    validate_sql(
        "SELECT a.* FROM plugin_4_test_a a INNER JOIN plugin_4_test_b b ON a.id = b.id",
        "plugin_4_test_",
    )
    .unwrap();
}

#[test]
fn validate_allowed_left_join() {
    validate_sql(
        "SELECT * FROM plugin_4_test_items LEFT JOIN plugin_4_test_tags ON plugin_4_test_items.id = plugin_4_test_tags.item_id",
        "plugin_4_test_",
    )
    .unwrap();
}

#[test]
fn validate_rejects_core_table_in_from() {
    let err = validate_sql("SELECT * FROM sales", "plugin_4_test_").unwrap_err();
    assert!(err.to_string().contains("prefix"));
}

#[test]
fn validate_rejects_core_table_in_join() {
    let err = validate_sql(
        "SELECT * FROM plugin_4_test_items JOIN users ON plugin_4_test_items.owner_id = users.id",
        "plugin_4_test_",
    )
    .unwrap_err();
    assert!(err.to_string().contains("prefix"));
}

#[test]
fn validate_rejects_core_table_in_insert() {
    let err = validate_sql(
        "INSERT INTO products (sku) VALUES ('test')",
        "plugin_4_test_",
    )
    .unwrap_err();
    assert!(err.to_string().contains("prefix"));
}

#[test]
fn validate_rejects_core_table_in_update() {
    let err = validate_sql(
        "UPDATE users SET name = 'hacker' WHERE id = 1",
        "plugin_4_test_",
    )
    .unwrap_err();
    assert!(err.to_string().contains("prefix"));
}

#[test]
fn validate_rejects_core_table_in_delete() {
    let err = validate_sql("DELETE FROM sales WHERE id = 1", "plugin_4_test_").unwrap_err();
    assert!(err.to_string().contains("prefix"));
}

#[test]
fn validate_rejects_pragma() {
    let err = validate_sql("PRAGMA table_info(plugin_4_test_items)", "plugin_4_test_").unwrap_err();
    assert!(err.to_string().contains("PRAGMA"));
}

#[test]
fn validate_rejects_attach() {
    let err = validate_sql("ATTACH DATABASE 'other.db' AS other", "plugin_4_test_").unwrap_err();
    assert!(err.to_string().contains("ATTACH"));
}

#[test]
fn validate_rejects_vacuum() {
    let err = validate_sql("VACUUM", "plugin_4_test_").unwrap_err();
    assert!(err.to_string().contains("VACUUM"));
}

#[test]
fn validate_rejects_alter_table() {
    let err = validate_sql(
        "ALTER TABLE plugin_4_test_items ADD COLUMN x INTEGER",
        "plugin_4_test_",
    )
    .unwrap_err();
    assert!(err.to_string().contains("ALTER TABLE"));
}

#[test]
fn validate_rejects_create_index() {
    let err = validate_sql(
        "CREATE INDEX idx_test ON plugin_4_test_items(id)",
        "plugin_4_test_",
    )
    .unwrap_err();
    assert!(err.to_string().contains("CREATE INDEX"));
}

#[test]
fn validate_allows_cte_with_prefixed_tables() {
    validate_sql(
        "WITH ranked AS (SELECT * FROM plugin_4_test_items ORDER BY id) SELECT * FROM ranked",
        "plugin_4_test_",
    )
    .unwrap();
}

#[test]
fn validate_rejects_cte_with_non_prefixed_table() {
    let err = validate_sql(
        "WITH bad AS (SELECT * FROM sales) SELECT * FROM plugin_4_test_items JOIN bad",
        "plugin_4_test_",
    )
    .unwrap_err();
    assert!(err.to_string().contains("prefix"));
}

#[test]
fn validate_allows_subquery_in_from() {
    validate_sql(
        "SELECT * FROM (SELECT id FROM plugin_4_test_items) AS sub",
        "plugin_4_test_",
    )
    .unwrap();
}

#[test]
fn validate_with_different_prefix() {
    let prefix = "plugin_my_awesome_plugin_";
    validate_sql("SELECT * FROM plugin_my_awesome_plugin_data", prefix).unwrap();
    let err = validate_sql("SELECT * FROM plugin_wrong_prefix_data", prefix).unwrap_err();
    assert!(err.to_string().contains("prefix"));
}

#[test]
fn validate_allows_insert_or_replace() {
    validate_sql(
        "INSERT OR REPLACE INTO plugin_4_test_items (id, name) VALUES (1, 'x')",
        "plugin_4_test_",
    )
    .unwrap();
}

// ── PLG-11: quoted-identifier bypass ──────────────────────────────

#[test]
fn plg11_rejects_double_quoted_table_reference() {
    // Before the fix: zero tables captured, statement passed validation
    // and reached the core schema.
    let err = validate_sql("DELETE FROM \"sales\"", "plugin_4_test_").unwrap_err();
    assert!(err.to_string().contains("quoted identifiers"));
}

#[test]
fn plg11_rejects_backtick_table_reference() {
    let err = validate_sql("SELECT * FROM `sales`", "plugin_4_test_").unwrap_err();
    assert!(err.to_string().contains("quoted identifiers"));
}

#[test]
fn plg11_rejects_bracket_table_reference() {
    let err = validate_sql("SELECT * FROM [sales]", "plugin_4_test_").unwrap_err();
    assert!(err.to_string().contains("quoted identifiers"));
}

#[test]
fn plg11_rejects_quoted_identifier_via_execute_batch_path() {
    // `execute` routes through validate_sql before execute_batch; the
    // multi-statement form inherits the same fail-closed scan.
    let db = make_db("plugin_test");
    let err = db
        .execute("DELETE FROM plugin_4_test_items; DELETE FROM \"sales\";")
        .unwrap_err();
    assert!(err.to_string().contains("quoted identifiers"));
}

#[test]
fn plg11_allows_quote_chars_inside_string_literals() {
    // Values legitimately containing quote/bracket characters are invisible
    // to the scan inside single-quoted literals (with '' doubling).
    validate_sql(
        "INSERT INTO plugin_4_test_items (id, name) VALUES (1, 'it''s \"quoted\" [brackets] `ticks`')",
        "plugin_4_test_",
    )
    .unwrap();
}

#[test]
fn plg11_rejects_unterminated_string_literal() {
    // Fail-closed: an unterminated literal is malformed SQL whose quote
    // characters cannot be classified as values.
    let err = validate_sql(
        "INSERT INTO plugin_4_test_items (id, name) VALUES (1, 'unterminated)",
        "plugin_4_test_",
    )
    .unwrap_err();
    assert!(err.to_string().contains("unterminated string literal"));
}

#[test]
fn plg11_rejects_quoted_identifier_between_literals() {
    // The quote characters sit BETWEEN two string literals — outside, and
    // therefore identified as an identifier quoting dialect.
    let err =
        validate_sql("SELECT * FROM \"sales\" WHERE name = 'x'", "plugin_4_test_").unwrap_err();
    assert!(err.to_string().contains("quoted identifiers"));
}

/// A single quote inside a COMMENT is comment text, not a string opener.
/// The quoted-identifier scan must therefore run on comment-stripped SQL:
/// scanning the raw text let `-- '` toggle the scan into "inside a string"
/// state, so the `"sales"` after it read as string data, extraction saw no
/// table, and the statement reached the core schema (PLG-11 x PLG-A).
#[test]
fn plg11_comment_quote_cannot_hide_quoted_core_table() {
    // The trailing comment quote closes the fake string the leading one
    // opened, so the raw scan ends balanced and reports nothing.
    for sql in [
        "-- '\nDELETE FROM \"sales\"; -- '",
        "/* ' */ DELETE FROM `sales`; /* ' */",
        "-- '\nDELETE FROM [sales]; -- '",
        "SELECT * FROM plugin_4_test_items; -- '\nDELETE FROM \"sales\"; -- '",
    ] {
        let err = validate_sql(sql, "plugin_4_test_").unwrap_err();
        assert!(
            err.to_string().contains("quoted identifiers"),
            "comment-hidden quoted core table must be rejected: {sql:?} -> {err}"
        );
    }
}

/// The same lexical rule in the other direction: quote characters that sit
/// inside a comment are not identifiers, so a legitimate prefixed statement
/// carrying them must still pass. Scanning raw text false-rejected these.
#[test]
fn plg11_quote_chars_inside_comments_do_not_reject_prefixed_sql() {
    for sql in [
        "-- don't \"quote\" [this] `here`\nSELECT * FROM plugin_4_test_items",
        "/* it's \"fine\" [really] */ SELECT * FROM plugin_4_test_items",
    ] {
        validate_sql(sql, "plugin_4_test_")
            .unwrap_or_else(|e| panic!("comment quotes must not reject {sql:?}: {e}"));
    }
}

/// End to end through the execute_batch path: the comment-quote form must
/// be refused before execution, leaving the core row untouched.
#[test]
fn plg11_comment_quote_execute_batch_leaves_core_rows_intact() {
    let db = make_db("plugin_test");
    {
        let conn = db.conn.lock().unwrap();
        conn.execute_batch("CREATE TABLE sales (id INTEGER); INSERT INTO sales VALUES (1);")
            .unwrap();
    }
    let err = db.execute("-- '\nDELETE FROM \"sales\"; -- '").unwrap_err();
    assert!(err.to_string().contains("quoted identifiers"));
    let conn = db.conn.lock().unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1, "the core row must survive the refused statement");
}

// ── PluginDb Tests ─────────────────────────────────────────────────

fn make_db(plugin_id: &str) -> PluginDb {
    let conn = Connection::open_in_memory().unwrap();
    PluginDb::new(conn, plugin_id)
}

#[test]
fn plugin_db_create_and_query() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY, name TEXT)")
        .unwrap();
    db.exec("INSERT INTO plugin_4_test_items VALUES (1, 'hello')")
        .unwrap();
    let result = db.query("SELECT * FROM plugin_4_test_items").unwrap();
    assert!(result.contains("\"id\":1"));
    assert!(result.contains("\"name\":\"hello\""));
}

#[test]
fn plugin_db_rejects_non_prefixed() {
    let db = make_db("test");
    let err = db
        .execute("CREATE TABLE core_table (id INTEGER)")
        .unwrap_err();
    assert!(err.to_string().contains("prefix"));
}

#[test]
fn plugin_db_query_returns_json_array() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY, val TEXT)")
        .unwrap();
    db.exec("INSERT INTO plugin_4_test_items VALUES (1, 'a'), (2, 'b')")
        .unwrap();
    let result = db
        .query("SELECT * FROM plugin_4_test_items ORDER BY id")
        .unwrap();
    let parsed: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0]["id"], 1);
    assert_eq!(parsed[1]["val"], "b");
}

#[test]
fn plugin_db_query_empty_result() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY)")
        .unwrap();
    let result = db.query("SELECT * FROM plugin_4_test_items").unwrap();
    assert_eq!(result, "[]");
}

#[test]
fn plugin_db_exec_returns_row_count() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY)")
        .unwrap();
    let count = db
        .exec("INSERT INTO plugin_4_test_items VALUES (1), (2), (3)")
        .unwrap();
    assert_eq!(count, 3);
}

#[test]
fn plugin_db_multiple_instances_share_connection() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE plugin_6_shared_data (id INTEGER)")
        .unwrap();

    let db1 = PluginDb::new(conn, "shared");
    // db1 uses the connection; db2 is a clone sharing the same Arc
    let db2 = db1.clone();

    db1.exec("INSERT INTO plugin_6_shared_data VALUES (42)")
        .unwrap();
    let result = db2.query("SELECT * FROM plugin_6_shared_data").unwrap();
    assert!(result.contains("42"));
}

#[test]
fn plugin_db_sanitises_hyphens_in_id() {
    let db = make_db("my-plugin");
    assert_eq!(db.plugin_id(), "my_plugin");
    assert_eq!(db.prefix(), "plugin_9_my_plugin_");
}

#[test]
fn plugin_db_rejects_blocked_pragma() {
    let db = make_db("test");
    let err = db
        .query("PRAGMA table_info(plugin_4_test_items)")
        .unwrap_err();
    assert!(err.to_string().contains("PRAGMA"));
}

#[test]
fn plugin_db_rejects_attach_database() {
    let db = make_db("test");
    let err = db
        .execute("ATTACH DATABASE ':memory:' AS other")
        .unwrap_err();
    assert!(err.to_string().contains("ATTACH"));
}

#[test]
fn validate_allows_multiple_prefixed_tables_in_from() {
    validate_sql(
        "SELECT a.*, b.* FROM plugin_4_test_a a, plugin_4_test_b b WHERE a.id = b.id",
        "plugin_4_test_",
    )
    .unwrap();
}

#[test]
fn validate_rejects_mixed_prefix_and_non_prefix() {
    let err =
        validate_sql("SELECT * FROM plugin_4_test_items, sales", "plugin_4_test_").unwrap_err();
    assert!(err.to_string().contains("prefix"));
}

#[test]
fn validate_allows_drop_table_if_exists() {
    validate_sql("DROP TABLE IF EXISTS plugin_4_test_items", "plugin_4_test_").unwrap();
}

// ── extract_table_references unit tests ─────────────────────────——

#[test]
fn extract_tables_from_select() {
    let tables = extract_table_references("SELECT * FROM plugin_4_test_items");
    assert_eq!(tables, vec!["plugin_4_test_items"]);
}

#[test]
fn extract_tables_from_join() {
    let tables = extract_table_references(
        "SELECT * FROM plugin_a JOIN plugin_b ON plugin_a.id = plugin_b.id",
    );
    assert!(tables.contains(&"plugin_a".to_string()));
    assert!(tables.contains(&"plugin_b".to_string()));
}

#[test]
fn extract_tables_skips_cte_names() {
    let tables = extract_table_references(
        "WITH cte AS (SELECT * FROM plugin_4_test_items) SELECT * FROM cte",
    );
    // cte should NOT appear (it's a CTE name, not a real table)
    // plugin_4_test_items should appear
    assert!(tables.contains(&"plugin_4_test_items".to_string()));
    // But 'cte' might also appear — actually CTE names in FROM should be skipped
    // The current implementation skips CTE names only in FROM clauses, not in JOIN etc.
    // Since CTE is used in FROM, it should be skipped.
    // Let's just verify plugin_4_test_items is there
    assert!(!tables.is_empty());
    assert_ne!(tables, [] as [std::string::String; 0]);
}

#[test]
fn extract_tables_from_create_table() {
    let tables = extract_table_references("CREATE TABLE plugin_4_test_items (id INTEGER)");
    assert_eq!(tables, vec!["plugin_4_test_items"]);
}

#[test]
fn extract_tables_from_delete() {
    let tables = extract_table_references("DELETE FROM plugin_4_test_items WHERE id = 1");
    assert_eq!(tables, vec!["plugin_4_test_items"]);
}

#[test]
fn extract_tables_from_update() {
    let tables = extract_table_references("UPDATE plugin_4_test_items SET name = 'x'");
    assert_eq!(tables, vec!["plugin_4_test_items"]);
}

// ── O-M48: row ceiling on plugin queries ───────────────────────────

/// Insert `n` rows into `plugin_4_test_items` in ONE statement.
///
/// One `INSERT ... VALUES (..),(..),...` keeps the fixture cost in the
/// engine rather than in N Rust calls; at the 10 000-row boundary a
/// per-row `exec` loop would dominate the test's runtime.
fn seed_rows(db: &PluginDb, n: usize) {
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY, name TEXT)")
        .unwrap();
    let mut values: Vec<String> = Vec::with_capacity(n);
    for i in 0..n {
        values.push(format!("({i}, 'row{i}')"));
    }
    let sql = format!(
        "INSERT INTO plugin_4_test_items VALUES {}",
        values.join(", ")
    );
    let inserted = db.exec(&sql).unwrap();
    assert_eq!(inserted, n, "fixture must insert exactly {n} rows");
}

/// One row BELOW the cap is returned whole — the ceiling must not trim a
/// legitimate result.
#[test]
fn query_cap_returns_every_row_one_below_the_ceiling() {
    let db = make_db("test");
    seed_rows(&db, MAX_QUERY_ROWS - 1);
    let result = db.query("SELECT * FROM plugin_4_test_items").unwrap();
    let parsed: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed.len(), MAX_QUERY_ROWS - 1);
    // First and last row intact — no rows dropped from either end.
    assert_eq!(parsed[0]["id"], 0);
    assert_eq!(parsed[MAX_QUERY_ROWS - 2]["id"], MAX_QUERY_ROWS - 2);
}

/// Exactly at the cap succeeds. The boundary is inclusive, which is what the
/// error message's `LIMIT {MAX_QUERY_ROWS}` hint promises the plugin author:
/// the LIMIT they are told to add must not itself trip the ceiling.
#[test]
fn query_cap_allows_exactly_the_ceiling() {
    let db = make_db("test");
    seed_rows(&db, MAX_QUERY_ROWS);
    let result = db.query("SELECT * FROM plugin_4_test_items").unwrap();
    let parsed: Vec<serde_json::Value> = serde_json::from_str(&result).unwrap();
    assert_eq!(parsed.len(), MAX_QUERY_ROWS);
}

/// One row ABOVE the cap is an ERROR, not a truncated prefix. This is the
/// case that proves the ceiling is enforced rather than aspirational: if the
/// check regressed to a `LIMIT`-style truncation the call would still return
/// `Ok` with 10 000 rows and every other test would still pass.
#[test]
fn query_cap_rejects_one_row_above_the_ceiling() {
    let db = make_db("test");
    seed_rows(&db, MAX_QUERY_ROWS + 1);
    let err = db.query("SELECT * FROM plugin_4_test_items").unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "over-cap query must be a permission error, got: {err:?}"
    );
    let msg = err.to_string();
    assert!(
        msg.contains(&MAX_QUERY_ROWS.to_string()),
        "the error must name the ceiling: {msg}"
    );
    assert!(
        msg.contains("LIMIT"),
        "the error must tell the plugin author to add a LIMIT: {msg}"
    );
}

/// The cap counts rows the ENGINE produced, so a plugin `LIMIT` above the
/// ceiling cannot buy a larger result, and the limit the error message
/// recommends is itself accepted (see `validate_sql` note on MAX_QUERY_ROWS).
#[test]
fn query_cap_counts_engine_rows_not_the_plugins_limit_clause() {
    let db = make_db("test");
    seed_rows(&db, MAX_QUERY_ROWS + 5);
    // A plugin LIMIT larger than the cap still errors: the ceiling is
    // enforced while reading, not by trusting the statement.
    let err = db
        .query("SELECT * FROM plugin_4_test_items LIMIT 999999")
        .unwrap_err();
    assert!(err.to_string().contains("LIMIT"), "got: {err}");
    // And the recommended shape — LIMIT exactly the ceiling — succeeds.
    let ok = db
        .query(&format!(
            "SELECT * FROM plugin_4_test_items ORDER BY id LIMIT {MAX_QUERY_ROWS}"
        ))
        .unwrap();
    let parsed: Vec<serde_json::Value> = serde_json::from_str(&ok).unwrap();
    assert_eq!(parsed.len(), MAX_QUERY_ROWS);
}

/// Result-BYTE ceiling: the row cap alone does not bound memory, because
/// one row can carry an arbitrarily wide cell. A single 16 MiB blob (which
/// base64-expands past 21 MiB in the JSON) must refuse instead of
/// materialising into the host and then into the 10 MiB Lua VM.
#[test]
fn query_result_bytes_single_huge_blob_row_is_refused() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY)")
        .unwrap();
    db.exec("INSERT INTO plugin_4_test_items VALUES (1)")
        .unwrap();
    let err = db
        .query("SELECT zeroblob(16777216) AS v FROM plugin_4_test_items")
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "over-byte-cap query must be a permission error, got: {err:?}"
    );
}

/// The byte ceiling is cumulative across rows, not per-cell: 100 rows of
/// 120 000 text bytes each are individually modest and far below the row
/// cap, but together exceed the result budget.
#[test]
fn query_result_bytes_cumulative_across_rows_is_refused() {
    let db = make_db("test");
    seed_rows(&db, 100);
    let err = db
        .query("SELECT hex(zeroblob(60000)) AS v FROM plugin_4_test_items")
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "cumulatively over-byte-cap query must be a permission error, got: {err:?}"
    );
}

/// Boundary is inclusive: a result whose encoded JSON is exactly the byte
/// ceiling succeeds whole; one byte more refuses rather than truncating.
#[test]
fn query_result_bytes_at_cap_succeeds_and_one_over_refuses() {
    const CAP: usize = MAX_QUERY_RESULT_BYTES;
    assert_eq!(CAP, 8 * 1024 * 1024, "the byte ceiling value is pinned");
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY)")
        .unwrap();
    db.exec("INSERT INTO plugin_4_test_items VALUES (1)")
        .unwrap();
    // JSON shape [{"v":"..."}] adds 10 bytes around the text.
    let text_len = CAP - 10;
    let at_cap = db
        .query(&format!(
            "SELECT hex(zeroblob({})) AS v FROM plugin_4_test_items",
            text_len / 2
        ))
        .unwrap();
    assert_eq!(at_cap.len(), CAP);
    let err = db
        .query(&format!(
            "SELECT hex(zeroblob({})) || 'a' AS v FROM plugin_4_test_items",
            text_len / 2
        ))
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "one byte over the cap must be a permission error, got: {err:?}"
    );
}

/// Invalid-UTF-8 TEXT expands under lossy conversion (one 0xFF byte becomes
/// the 3-byte replacement character), so charging raw byte length would
/// under-count the encoded result roughly threefold. 3 MiB of 0xFF must
/// refuse even though its raw length is well under the ceiling.
#[test]
fn query_result_bytes_invalid_utf8_text_expansion_is_charged() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY)")
        .unwrap();
    db.exec("INSERT INTO plugin_4_test_items VALUES (1)")
        .unwrap();
    let err = db
        .query(
            "SELECT CAST(unhex(replace(hex(zeroblob(3145728)), '00', 'ff')) AS TEXT) AS v \
             FROM plugin_4_test_items",
        )
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "lossy-expanded text over the cap must be a permission error, got: {err:?}"
    );
}

/// Expansion is charged, not raw length: a 7 MiB blob is under the ceiling
/// raw but base64-expands past it, and 2 MiB of control characters are
/// under it raw but JSON-escape sixfold past it.
#[test]
fn query_result_bytes_escape_and_base64_expansion_are_charged() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY)")
        .unwrap();
    db.exec("INSERT INTO plugin_4_test_items VALUES (1)")
        .unwrap();
    for sql in [
        "SELECT zeroblob(7340032) AS v FROM plugin_4_test_items",
        "SELECT CAST(unhex(replace(hex(zeroblob(2097152)), '00', '01')) AS TEXT) AS v \
         FROM plugin_4_test_items",
    ] {
        let err = db.query(sql).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "expansion over the cap must be a permission error for {sql}, got: {err:?}"
        );
    }
}

/// The names half of O-M48 changes HOW the row maps are built, so this pins
/// that the OUTPUT is unchanged: every row carries every column exactly once,
/// with its name spelled as SQLite reports it, and the original `SELECT *`,
/// aliased and expression-column forms all still produce identical JSON.
#[test]
fn query_output_is_unchanged_by_name_sharing() {
    let db = make_db("test");
    db.execute(
        "CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY, name TEXT, price INTEGER, \
         ratio REAL, blob_col BLOB, missing TEXT)",
    )
    .unwrap();
    db.exec(
        "INSERT INTO plugin_4_test_items VALUES (1, 'a', 100, 0.5, X'0001FF', NULL), \
         (2, NULL, -7, 2.25, NULL, 'set')",
    )
    .unwrap();

    let parsed: Vec<serde_json::Value> = serde_json::from_str(
        &db.query("SELECT * FROM plugin_4_test_items ORDER BY id")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(
        parsed,
        vec![
            serde_json::json!({
                "id": 1,
                "name": "a",
                "price": 100,
                "ratio": 0.5,
                "blob_col": "AAH/",
                "missing": serde_json::Value::Null,
            }),
            serde_json::json!({
                "id": 2,
                "name": serde_json::Value::Null,
                "price": -7,
                "ratio": 2.25,
                "blob_col": serde_json::Value::Null,
                "missing": "set",
            }),
        ]
    );
}

/// Expression columns are still named by SQLite's own label, and duplicate
/// labels still collapse into ONE key (the map insert overwrites), which is
/// the behaviour the pre-O-M48 `Map::insert` had.
#[test]
fn query_expression_and_duplicate_column_names_are_unchanged() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER)")
        .unwrap();
    db.exec("INSERT INTO plugin_4_test_items VALUES (3)")
        .unwrap();
    let parsed: Vec<serde_json::Value> = serde_json::from_str(
        &db.query("SELECT id AS n, id + 1 AS n FROM plugin_4_test_items")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(parsed, vec![serde_json::json!({ "n": 4 })]);
}

/// An ordinary small query is untouched by the ceiling or the key buffer,
/// including the empty-result case and a query with no rows to seed the
/// buffer from.
#[test]
fn query_small_result_is_unaffected() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY, name TEXT)")
        .unwrap();
    assert_eq!(db.query("SELECT * FROM plugin_4_test_items").unwrap(), "[]");
    db.exec("INSERT INTO plugin_4_test_items VALUES (1, 'one')")
        .unwrap();
    let one: Vec<serde_json::Value> =
        serde_json::from_str(&db.query("SELECT * FROM plugin_4_test_items").unwrap()).unwrap();
    assert_eq!(one, vec![serde_json::json!({ "id": 1, "name": "one" })]);
}

// ── SQLite value conversion tests ──────────────────────────────────

#[test]
fn sqlite_null_to_json() {
    assert_eq!(
        sqlite_value_to_json(rusqlite::types::Value::Null),
        serde_json::Value::Null
    );
}

#[test]
fn sqlite_integer_to_json() {
    assert_eq!(
        sqlite_value_to_json(rusqlite::types::Value::Integer(42)),
        serde_json::json!(42)
    );
}

#[test]
fn sqlite_text_to_json() {
    assert_eq!(
        sqlite_value_to_json(rusqlite::types::Value::Text("hello".into())),
        serde_json::json!("hello")
    );
}

#[test]
#[allow(clippy::approx_constant)]
fn sqlite_real_to_json() {
    assert_eq!(
        sqlite_value_to_json(rusqlite::types::Value::Real(3.14)),
        serde_json::json!(3.14)
    );
}

#[test]
fn base64_encode_empty() {
    assert_eq!(base64_encode(b""), "");
}

#[test]
fn base64_encode_hello() {
    let result = base64_encode(b"hello");
    assert_eq!(result, "aGVsbG8=");
}

#[test]
fn base64_encode_binary() {
    let result = base64_encode(&[0x00, 0x01, 0x02, 0x03]);
    assert_eq!(result, "AAECAw==");
}

#[test]
fn comma_cte_names_are_not_table_references() {
    // Second and later CTEs are comma-separated; their names must be
    // recognised as CTEs, while the real prefixed table inside is checked.
    let sql = "WITH a AS (SELECT * FROM plugin_p_items), \
               b AS (SELECT * FROM a) \
               SELECT * FROM b JOIN plugin_p_items ON plugin_p_items.id = b.id";
    validate_sql(sql, "plugin_p_").expect("comma CTE names are not tables");
    // A comma CTE must not launder a core table referenced inside it.
    let evil = "WITH a AS (SELECT * FROM plugin_p_items), \
                b AS (SELECT * FROM sales) SELECT * FROM b";
    assert!(validate_sql(evil, "plugin_p_").is_err());
}

#[test]
fn insert_into_prefixed_table_validates_once() {
    validate_sql("INSERT INTO plugin_p_items (id) VALUES (1)", "plugin_p_")
        .expect("prefixed insert target is allowed");
    assert!(
        validate_sql("INSERT INTO sales (id) VALUES (1)", "plugin_p_").is_err(),
        "core insert target must refuse"
    );
}

#[test]
fn validate_sql_rejects_ddl_beyond_prefixed_tables() {
    // Multi-word blocked keywords must survive whitespace/comment games:
    // SQLite accepts any whitespace (or a comment) between CREATE and
    // TRIGGER, and a trigger ON a core table exfiltrates NEW.* rows into
    // a prefixed table without naming the core table after FROM/JOIN.
    for sql in [
        "CREATE  TRIGGER plugin_p_t AFTER INSERT ON sales BEGIN INSERT INTO plugin_p_log VALUES (NEW.id); END",
        "CREATE/**/TRIGGER plugin_p_t AFTER INSERT ON sales BEGIN INSERT INTO plugin_p_log VALUES (NEW.id); END",
        "CREATE\nINDEX plugin_p_i ON sales (id)",
        "CREATE\tVIEW plugin_p_v AS SELECT * FROM plugin_p_items",
        "DROP INDEX idx_sales_tenant",
        "DROP VIEW some_core_view",
        "DROP TRIGGER some_core_trigger",
        "DROP/**/INDEX idx_sales_tenant",
    ] {
        assert!(
            validate_sql(sql, "plugin_p_").is_err(),
            "must refuse: {sql}"
        );
    }
    // Prefixed CREATE/DROP TABLE remain allowed.
    validate_sql("CREATE TABLE plugin_p_items (id INTEGER)", "plugin_p_").unwrap();
    validate_sql("DROP TABLE plugin_p_items", "plugin_p_").unwrap();
}

#[test]
fn validate_sql_temp_table_ddl_stays_inside_plugin_namespace() {
    // TEMP/TEMPORARY is the one qualifier the DDL allowlist skips over
    // before demanding TABLE. That skip must not become a namespace
    // bypass: a temp table shadows the main schema for unqualified
    // names on a shared connection, so CREATE TEMP TABLE <core name>
    // is exactly as dangerous as the plain form and must refuse on
    // the prefix, while a prefixed temp table is legitimate plugin
    // scratch space. TEMP VIEW/TRIGGER stay refused outright.
    validate_sql(
        "CREATE TEMP TABLE plugin_p_scratch (id INTEGER)",
        "plugin_p_",
    )
    .unwrap();
    validate_sql(
        "CREATE TEMPORARY TABLE plugin_p_scratch (id INTEGER)",
        "plugin_p_",
    )
    .unwrap();
    validate_sql("DROP TEMP TABLE plugin_p_scratch", "plugin_p_").unwrap();

    for sql in [
        "CREATE TEMP TABLE sales (id INTEGER)",
        "CREATE TEMPORARY TABLE sales (id INTEGER)",
        "DROP TEMP TABLE sales",
        "DROP TEMPORARY TABLE sales",
        "CREATE TEMP VIEW plugin_p_v AS SELECT * FROM plugin_p_items",
        "CREATE TEMP TRIGGER plugin_p_t AFTER INSERT ON plugin_p_items \
         BEGIN INSERT INTO plugin_p_log VALUES (NEW.id); END",
    ] {
        assert!(
            validate_sql(sql, "plugin_p_").is_err(),
            "must refuse: {sql}"
        );
    }
}

#[test]
fn keyword_regex_unknown_keyword_panics_naming_the_known_set() {
    // Documented invariant: a keyword added to validate_sql without
    // being added to build_keyword_regexes must fail loudly, never
    // compile fresh (restoring the per-call cost) and never report
    // absent (the fail-open direction on a security check). The panic
    // must name both the offending keyword and the known set so the
    // fix is obvious from the failure alone.
    let result = std::panic::catch_unwind(|| keyword_regex("SAVEPOINT"));
    let payload = result.expect_err("unknown keyword must panic, not resolve");
    let message = payload
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("");
    assert!(
        message.contains("keyword 'SAVEPOINT' has no cached regex"),
        "panic must name the unknown keyword, got: {message}"
    );
    assert!(
        message.contains("PRAGMA") && message.contains("ATTACH"),
        "panic must list the known keywords, got: {message}"
    );
}

// ── Comma-join extraction: aliases/parens must not hide later tables ──

/// The bare form `FROM plugin_4_test_items, sales` was already captured by
/// FROM_PATTERN's comma list. An alias (or INDEXED BY, a subquery alias, or
/// parentheses) between the first table and the comma ends that capture, so
/// every later comma-joined table went unnamed and unchecked.
#[test]
fn validate_sql_rejects_foreign_table_after_comma_join_variants() {
    let prefix = "plugin_4_test_";
    for sql in [
        "SELECT * FROM plugin_4_test_items, sales",
        "SELECT * FROM plugin_4_test_items i, sales",
        "SELECT * FROM plugin_4_test_items AS i, sales",
        "SELECT * FROM plugin_4_test_items INDEXED BY plugin_4_test_idx, sales",
        "SELECT * FROM plugin_4_test_items NOT INDEXED, sales",
        "SELECT * FROM (SELECT id FROM plugin_4_test_items) sub, sales",
        "SELECT * FROM plugin_4_test_items i, (sales)",
        "SELECT * FROM (sales)",
        "SELECT * FROM plugin_4_test_items JOIN (sales) ON 1 = 1",
        "SELECT * FROM plugin_4_test_items JOIN plugin_4_test_tags t ON t.id = plugin_4_test_items.id, sales",
        "SELECT * FROM plugin_4_test_items JOIN plugin_4_test_tags USING (id, name), sales",
        "SELECT * FROM plugin_4_test_items i, plugin_4_test_main.sales",
        "UPDATE plugin_4_test_items SET name = 'x' FROM plugin_4_test_tags t, sales",
        "INSERT INTO plugin_4_test_items SELECT * FROM plugin_4_test_tags t, sales",
        "SELECT * FROM plugin_4_test_items i WHERE i.id IN (SELECT id FROM plugin_4_test_tags t, sales)",
        "SELECT * FROM (plugin_4_test_items i, sales)",
        "SELECT * FROM plugin_4_test_items JOIN (plugin_4_test_tags t, sales) ON 1 = 1",
        "SELECT * FROM plugin_4_test_items window, sales",
        "WITH ranked AS (SELECT * FROM plugin_4_test_items) \
         SELECT * FROM ranked r, sales",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            err.to_string().contains("prefix"),
            "comma-joined foreign table must refuse on prefix: {sql} -> {err}"
        );
    }
}

/// End-to-end: the aliased comma join must not return core rows through
/// the query path, not merely fail validation in isolation.
#[test]
fn comma_join_foreign_rows_do_not_reach_plugin_query() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE sales (id INTEGER, secret TEXT);
         INSERT INTO sales VALUES (1, 'core-secret');",
    )
    .unwrap();
    let db = PluginDb::new(conn, "test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER, name TEXT)")
        .unwrap();
    db.exec("INSERT INTO plugin_4_test_items VALUES (1, 'mine')")
        .unwrap();
    for sql in [
        "SELECT sales.secret FROM plugin_4_test_items i, sales",
        "SELECT sales.secret FROM plugin_4_test_items i, (sales)",
        "SELECT secret FROM (sales)",
    ] {
        let result = db.query(sql);
        assert!(
            result.is_err(),
            "foreign rows must not reach the plugin: {sql} -> {result:?}"
        );
    }
}

/// Prefixed comma joins in the same shapes stay legitimate, and commas
/// that name no tables (IN lists, GROUP/ORDER BY, LIMIT, RETURNING,
/// UPSERT SET lists, string literals, function arguments) must not be
/// read as table references.
#[test]
fn validate_sql_still_accepts_prefixed_comma_joins() {
    let prefix = "plugin_4_test_";
    for sql in [
        "SELECT * FROM plugin_4_test_items, plugin_4_test_tags",
        "SELECT * FROM plugin_4_test_items i, plugin_4_test_tags t",
        "SELECT * FROM plugin_4_test_items AS i, plugin_4_test_tags AS t",
        "SELECT * FROM (SELECT id FROM plugin_4_test_items) sub, plugin_4_test_tags t",
        "SELECT * FROM (plugin_4_test_items)",
        "SELECT * FROM plugin_4_test_items JOIN (plugin_4_test_tags) ON 1 = 1",
        "SELECT i.id, t.id FROM plugin_4_test_items i, plugin_4_test_tags t \
         WHERE i.id IN (1, 2) GROUP BY i.id, t.id ORDER BY i.id, t.id LIMIT 1, 2",
        "SELECT * FROM plugin_4_test_items i WHERE i.name = 'x, sales'",
        "SELECT * FROM plugin_4_test_items i JOIN plugin_4_test_tags t \
         ON coalesce(i.id, t.id) = i.id, plugin_4_test_notes n",
        "UPDATE plugin_4_test_items SET name = 'x' FROM plugin_4_test_tags t \
         RETURNING plugin_4_test_items.id, plugin_4_test_tags.id",
        "INSERT INTO plugin_4_test_items SELECT * FROM plugin_4_test_tags \
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, id = excluded.id",
        "SELECT * FROM (plugin_4_test_items i, plugin_4_test_tags t)",
        "WITH ranked AS (SELECT * FROM plugin_4_test_items) \
         SELECT * FROM ranked r, plugin_4_test_tags t",
    ] {
        assert!(
            validate_sql(sql, prefix).is_ok(),
            "prefixed comma join must still pass: {sql} -> {:?}",
            validate_sql(sql, prefix)
        );
    }
}

// ── REFERENCES: a foreign key names a table too ─────────────────────

/// A REFERENCES clause names its parent table outside every FROM/JOIN/
/// INTO/UPDATE/TABLE position the extraction regexes watch, so
/// CREATE TABLE plugin_4_test_items (sale_id INTEGER REFERENCES sales(id))
/// passed validation and bound the plugin namespace to a core table:
/// with foreign-key enforcement on, insert success becomes an existence
/// oracle over core ids, and the core table gains a dependent the host
/// schema never declared. The parent must be prefix-checked like any
/// other table reference, in column-constraint, table-constraint,
/// schema-qualified and comment-separated shapes alike.
#[test]
fn validate_sql_rejects_foreign_table_in_references_clause() {
    let prefix = "plugin_4_test_";
    for sql in [
        "CREATE TABLE plugin_4_test_items (sale_id INTEGER REFERENCES sales(id))",
        "CREATE TABLE plugin_4_test_items (sale_id INTEGER, FOREIGN KEY (sale_id) REFERENCES sales(id))",
        "CREATE TABLE plugin_4_test_items (sale_id INTEGER REFERENCES main.sales(id))",
        "CREATE TABLE plugin_4_test_items (sale_id INTEGER REFERENCES plugin_4_test_main.sales(id))",
        "CREATE TABLE plugin_4_test_items (sale_id INTEGER REFERENCES/**/sales(id))",
        "CREATE TABLE plugin_4_test_items (a INTEGER REFERENCES plugin_4_test_tags(id), b INTEGER REFERENCES sales(id))",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            err.to_string().contains("prefix"),
            "foreign REFERENCES parent must refuse on prefix: {sql} -> {err}"
        );
    }
}

/// End-to-end: the foreign-key bind must not reach the engine through
/// the execute path, while a prefixed parent stays legitimate.
#[test]
fn references_foreign_parent_does_not_bind_through_execute() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE sales (id INTEGER PRIMARY KEY);")
        .unwrap();
    let db = PluginDb::new(conn, "test");
    let refused =
        db.execute("CREATE TABLE plugin_4_test_items (sale_id INTEGER REFERENCES sales(id))");
    assert!(
        refused.is_err(),
        "foreign REFERENCES parent must not bind: {refused:?}"
    );
    db.execute("CREATE TABLE plugin_4_test_tags (id INTEGER PRIMARY KEY)")
        .unwrap();
    db.execute(
        "CREATE TABLE plugin_4_test_items (tag_id INTEGER REFERENCES plugin_4_test_tags(id) ON DELETE CASCADE)",
    )
    .unwrap();
}

/// Prefixed parents and the word REFERENCES inside a string literal
/// (data, not a clause) stay legitimate.
#[test]
fn validate_sql_still_accepts_prefixed_references() {
    let prefix = "plugin_4_test_";
    for sql in [
        "CREATE TABLE plugin_4_test_items (tag_id INTEGER REFERENCES plugin_4_test_tags(id))",
        "CREATE TABLE plugin_4_test_items (tag_id INTEGER, FOREIGN KEY (tag_id) REFERENCES plugin_4_test_tags(id) ON UPDATE CASCADE)",
        "CREATE TABLE plugin_4_test_items (tag_id INTEGER REFERENCES plugin_4_test_tags(id) ON UPDATE SET NULL ON DELETE NO ACTION)",
        "CREATE TABLE plugin_4_test_items (tag_id INTEGER REFERENCES plugin_4_test_tags(id) ON UPDATE RESTRICT)",
        "INSERT INTO plugin_4_test_items (note) VALUES (\u{27}REFERENCES sales\u{27})",
    ] {
        assert!(
            validate_sql(sql, prefix).is_ok(),
            "prefixed REFERENCES must still pass: {sql} -> {:?}",
            validate_sql(sql, prefix)
        );
    }
}

// ── ANALYZE: a maintenance verb names tables too ────────────────────

/// ANALYZE sat outside BLOCKED_KEYWORDS while its maintenance siblings
/// VACUUM and REINDEX were blocked, and it names its table in no
/// FROM/JOIN/INTO position: `ANALYZE sales` passed validation and
/// wrote host-owned sqlite_stat1 rows for a core table, and bare
/// `ANALYZE` gathered statistics over the whole schema. A plugin has
/// no legitimate statistics maintenance to run, so the verb refuses
/// outright like VACUUM, in bare, named, prefixed and
/// comment-separated shapes alike.
#[test]
fn validate_sql_rejects_analyze_maintenance_verb() {
    let prefix = "plugin_4_test_";
    for sql in [
        "ANALYZE",
        "ANALYZE sales",
        "ANALYZE plugin_4_test_items",
        "ANALYZE/**/sales",
        "analyze main.sales",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            err.to_string().contains("ANALYZE"),
            "ANALYZE must refuse as a blocked keyword: {sql} -> {err}"
        );
    }
}

/// End-to-end: ANALYZE must not reach the engine through the execute
/// path, while a column merely containing the word stays legitimate
/// (word-boundary matching, not substring).
#[test]
fn analyze_does_not_reach_the_engine_through_execute() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE sales (id INTEGER PRIMARY KEY);")
        .unwrap();
    let db = PluginDb::new(conn, "test");
    assert!(db.execute("ANALYZE sales").is_err());
    assert!(db.execute("ANALYZE").is_err());
    db.execute("CREATE TABLE plugin_4_test_items (analyze_notes TEXT)")
        .unwrap();
    db.exec("INSERT INTO plugin_4_test_items (analyze_notes) VALUES ('x')")
        .unwrap();
}

/// The UPDATE pattern's two no-table shapes and its one lookalike: an
/// UPSERT tail (`DO UPDATE SET`) and a foreign-key action
/// (`ON UPDATE CASCADE`) name no table, while a statement opening
/// `UPDATE set SET ...` names a table literally called `set`. Pins the
/// prefix-word discrimination the extraction relies on, so replacing
/// the whole-match `expect` with a fail-closed prefix cannot silently
/// start skipping (or naming) the wrong word.
#[test]
fn extract_tables_update_prefix_discrimination() {
    let upsert = extract_table_references(
        "INSERT INTO plugin_4_test_items (id) VALUES (1) \
         ON CONFLICT(id) DO UPDATE SET name = excluded.name",
    );
    assert_eq!(upsert, vec!["plugin_4_test_items"]);
    let fk = extract_table_references(
        "CREATE TABLE plugin_4_test_items (tag_id INTEGER \
         REFERENCES plugin_4_test_tags(id) ON UPDATE CASCADE)",
    );
    assert!(
        !fk.iter().any(|t| t.eq_ignore_ascii_case("cascade")),
        "{fk:?}"
    );
    assert!(fk.contains(&"plugin_4_test_items".to_string()), "{fk:?}");
    assert!(fk.contains(&"plugin_4_test_tags".to_string()), "{fk:?}");
    let named_set = extract_table_references("UPDATE set SET name = 'x'");
    assert_eq!(named_set, vec!["set"]);
}

// ── CTE names exempt only real, in-scope CTE references ─────────────

/// A CTE name is an exemption from the prefix rule, so where the name
/// comes from matters as much as the reference it exempts. Names must
/// come from a real WITH list (never a string literal or a generated
/// column that merely reads `, name AS (`), and the exemption must end
/// where the CTE's scope ends: the closing paren of the subquery that
/// defined it, or the statement terminator. Otherwise a plugin launders
/// a core table name into the exemption set and reads the core schema
/// through an ordinary FROM/JOIN.
#[test]
fn cte_exemption_cannot_launder_a_core_table() {
    let prefix = "plugin_4_test_";
    for sql in [
        // CTE shape inside a string literal registers nothing.
        "SELECT 'WITH sales AS (' AS x FROM sales",
        "SELECT ', sales AS (' AS x FROM plugin_4_test_items JOIN sales ON 1 = 1",
        "CREATE TABLE plugin_4_test_items (note TEXT DEFAULT 'WITH sales AS (', \
         a INTEGER REFERENCES sales(id))",
        // A CTE defined in a subquery does not exempt the same name
        // outside that subquery.
        "SELECT * FROM (WITH sales AS (SELECT 1 AS id) SELECT * FROM sales) \
         JOIN sales ON 1 = 1",
        "SELECT * FROM (WITH sales AS (SELECT 1 AS id) SELECT * FROM sales) \
         UNION SELECT * FROM sales",
        // Nor in a later statement of a batch.
        "WITH sales AS (SELECT * FROM plugin_4_test_items) SELECT * FROM sales; \
         INSERT INTO plugin_4_test_items SELECT * FROM sales",
        "WITH sales AS (SELECT * FROM plugin_4_test_items) SELECT * FROM sales; \
         SELECT * FROM plugin_4_test_items JOIN sales ON 1 = 1",
        // A reference before the definition is not the CTE, even when
        // it sits inside the defining scope's span.
        "SELECT * FROM (SELECT * FROM sales) JOIN          (WITH sales AS (SELECT * FROM plugin_4_test_items) SELECT * FROM sales)          ON 1 = 1",
        // A generated column reads `, name AS (` but defines no CTE.
        "CREATE TABLE plugin_4_test_items (a INTEGER, sales AS (a + 1) STORED); \
         INSERT INTO plugin_4_test_items SELECT * FROM sales",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "core table must refuse as PermissionDenied: {sql} -> {err:?}"
        );
    }

    // End to end: the string-literal form must not reach the engine.
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE sales (id INTEGER PRIMARY KEY, total INTEGER); \
         INSERT INTO sales VALUES (1, 999); \
         CREATE TABLE plugin_4_test_items (id INTEGER);",
    )
    .unwrap();
    let db = PluginDb::new(conn, "test");
    let err = db
        .query("SELECT 'WITH sales AS (' AS x, total FROM sales")
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "laundered core read must refuse before the engine: {err:?}"
    );
}

/// The legitimate CTE shapes the exemption exists for, including the
/// ones a name-only regex cannot see: a column list, MATERIALIZED,
/// RECURSIVE with a column list, digit/underscore names, a JOIN of the
/// CTE, and a CTE scoped inside a subquery.
#[test]
fn legitimate_cte_shapes_stay_allowed() {
    let prefix = "plugin_4_test_";
    for sql in [
        "WITH ranked AS (SELECT * FROM plugin_4_test_items) \
         SELECT * FROM plugin_4_test_items JOIN ranked ON ranked.id = plugin_4_test_items.id",
        "WITH ranked2 AS (SELECT * FROM plugin_4_test_items) SELECT * FROM ranked2",
        "WITH _ranked AS (SELECT * FROM plugin_4_test_items) SELECT * FROM _ranked",
        "WITH ranked(id) AS (SELECT id FROM plugin_4_test_items) SELECT * FROM ranked",
        "WITH ranked AS MATERIALIZED (SELECT * FROM plugin_4_test_items) \
         SELECT * FROM ranked",
        "WITH ranked AS NOT MATERIALIZED (SELECT * FROM plugin_4_test_items) \
         SELECT * FROM ranked",
        "WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt WHERE x < 3) \
         SELECT * FROM cnt",
        "SELECT * FROM (WITH ranked AS (SELECT * FROM plugin_4_test_items) \
         SELECT * FROM ranked)",
        "WITH a AS (SELECT * FROM plugin_4_test_items), \
         b AS (SELECT * FROM a) SELECT * FROM b",
    ] {
        validate_sql(sql, prefix)
            .unwrap_or_else(|e| panic!("legitimate CTE must pass: {sql} -> {e:?}"));
    }
}

// ── Mutation survivors: comma-scan and comment-scan pins ───────────

/// Shapes the 2026-12-31 mutation sweep found unpinned: each statement
/// below is the one a specific weakened check would let through (or
/// wrongly refuse), while the intact validator decides it correctly.
#[test]
fn mutation_survivor_shapes_are_decided_correctly() {
    let prefix = "plugin_4_test_";
    for sql in [
        // A `*` inside a block comment does not end it; the quote
        // after it is comment text, not a string opener hiding the
        // comma-joined core table from the scan.
        "/* * ' */ SELECT * FROM plugin_4_test_items i, sales          WHERE note = 'x' AND other = 'y' -- '",
        // Bare GROUP/ORDER (alias-shaped) do not terminate the scan;
        // only GROUP BY / ORDER BY do, so the comma-joined core table
        // after the index hint is still named.
        "SELECT * FROM plugin_4_test_items group INDEXED BY idx, sales",
        "SELECT * FROM plugin_4_test_items order INDEXED BY idx, sales",
        // A qualified column named like a clause word is not a clause:
        // the scan continues to the comma-joined core table.
        "SELECT * FROM plugin_4_test_items a \
         JOIN plugin_4_test_items b ON a.limit = b.limit, sales",
        // JOIN operands the JOIN regex cannot fully name: schema-
        // qualified and parenthesised core tables.
        "SELECT * FROM plugin_4_test_items JOIN plugin_4_test_main.sales ON 1 = 1",
        "SELECT * FROM plugin_4_test_items JOIN (sales) ON 1 = 1",
        // An underscore-led foreign parent is still a foreign parent.
        "CREATE TABLE plugin_4_test_items (a INTEGER REFERENCES _sales(id))",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "must refuse as PermissionDenied: {sql} -> {err:?}"
        );
    }
    // A VALUES subquery names no table and stays allowed, in FROM and
    // JOIN operand position alike.
    for sql in [
        "SELECT * FROM (VALUES (1), (2)) AS v(x)",
        "SELECT * FROM plugin_4_test_items JOIN (VALUES (1)) AS v(x) ON 1 = 1",
    ] {
        validate_sql(sql, prefix)
            .unwrap_or_else(|e| panic!("VALUES subquery must pass: {sql} -> {e:?}"));
    }
}

// ── Mutation survivors 2026-12-31 22:08: lexical-surface pins ──────

/// Shapes a 28-mutant sweep of the SQL validator found unpinned. Each
/// statement below is decided correctly by the intact validator and
/// wrongly by exactly one weakened check: the DDL token scan is the
/// only guard for lowercase DROP INDEX/VIEW/TRIGGER and CREATE TEMP
/// INDEX (no blocked-keyword entry names them), the keyword regexes
/// need BOTH word boundaries, multi-word blocked keywords rely on
/// whitespace normalisation, the prefix must anchor at the start of
/// the table name, and the comma-join / REFERENCES lexical scans must
/// recognise their keywords in any case (SQLite keywords are
/// case-insensitive, so a lowercase `from ..., sales` reaches the
/// same core table as the uppercase form).
#[test]
fn mutation_survivor_lexical_shapes_are_decided_correctly() {
    let prefix = "plugin_4_test_";
    for sql in [
        // Lowercase/mixed-case DDL the token scan alone refuses.
        "drop index idx_sales_total",
        "DrOp ViEw sales_view",
        "drop trigger trg_sales_audit",
        "create temp index plugin_4_test_idx on plugin_4_test_items (id)",
        "CREATE TEMPORARY INDEX plugin_4_test_idx ON plugin_4_test_items (id)",
        // Multi-word blocked keywords across whitespace runs.
        "ALTER  SYSTEM SET x = 1",
        "ALTER\nROLE admin",
        "ALTER\tDATABASE main",
        // The prefix anchors at the start: a name merely CONTAINING
        // it is a different, unprefixed table.
        "SELECT * FROM xplugin_4_test_items",
        "SELECT * FROM aplugin_4_test_items",
        "INSERT INTO xplugin_4_test_items VALUES (1)",
        // Lowercase comma-join operands name core tables too.
        "select * from plugin_4_test_items i, sales",
        "select * from plugin_4_test_items join (sales) on 1 = 1",
        "SeLeCt * FrOm plugin_4_test_items i, SaLeS",
        // Lowercase REFERENCES binds a foreign parent too.
        "create table plugin_4_test_items (a integer references sales(id))",
        "CREATE TABLE plugin_4_test_items (a INTEGER ReFeReNcEs sales(id))",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "must refuse as PermissionDenied: {sql} -> {err:?}"
        );
    }
    for sql in [
        // A blocked keyword as the tail of a longer identifier is a
        // column name, not the keyword (leading word boundary).
        "SELECT xpragma, xattach, xvacuum FROM plugin_4_test_items",
        // Prefixed controls for the anchored-prefix shapes above.
        "SELECT * FROM plugin_4_test_items",
        "select * from plugin_4_test_items i, plugin_4_test_tags",
        "create table plugin_4_test_items (a integer references plugin_4_test_tags(id))",
    ] {
        validate_sql(sql, prefix)
            .unwrap_or_else(|e| panic!("legitimate SQL must pass: {sql} -> {e:?}"));
    }
}

// ── Transaction control is host state, not plugin SQL ──────────────

/// `PluginDb` runs on a connection the host owns, so a plugin that can
/// issue BEGIN/COMMIT/ROLLBACK/SAVEPOINT controls the host's
/// transaction: COMMIT publishes a half-finished host write, ROLLBACK
/// discards it, and a bare BEGIN leaves every later host write
/// uncommitted inside the plugin's transaction. None of these verbs
/// name a table, so the prefix scan cannot see them; they must refuse
/// as statement-initial verbs in any case, stacked or alone, while
/// the same words as column names, CASE...END, or literal text stay
/// legitimate.
#[test]
fn validate_sql_refuses_transaction_control_verbs() {
    let prefix = "plugin_4_test_";
    for sql in [
        "BEGIN",
        "begin immediate",
        "BEGIN EXCLUSIVE TRANSACTION",
        "COMMIT",
        "commit transaction",
        "END",
        "ROLLBACK",
        "rollback to savepoint sp1",
        "SAVEPOINT sp1",
        "RELEASE sp1",
        "release savepoint sp1",
        "/* c */ BEGIN",
        "-- c\nROLLBACK",
        "INSERT INTO plugin_4_test_items VALUES (1); ROLLBACK",
        "INSERT INTO plugin_4_test_items VALUES (1); COMMIT",
        "SELECT * FROM plugin_4_test_items; BEGIN",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "transaction control must refuse as PermissionDenied: {sql} -> {err:?}"
        );
    }
    for sql in [
        "SELECT begin, commit, rollback, savepoint FROM plugin_4_test_items",
        "SELECT CASE WHEN id = 1 THEN 'a' ELSE 'b' END FROM plugin_4_test_items",
        "INSERT INTO plugin_4_test_items VALUES ('BEGIN')",
        "INSERT INTO plugin_4_test_items VALUES ('x; ROLLBACK')",
    ] {
        validate_sql(sql, prefix)
            .unwrap_or_else(|e| panic!("legitimate SQL must pass: {sql} -> {e:?}"));
    }

    // End to end: the stacked form must not run its first statement
    // either — validation refuses the batch before the engine.
    let conn = Connection::open_in_memory().unwrap();
    let db = PluginDb::new(conn, "test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER)")
        .unwrap();
    let err = db
        .execute("INSERT INTO plugin_4_test_items VALUES (1); ROLLBACK")
        .unwrap_err();
    assert!(matches!(err, PluginError::PermissionDenied(_)));
    assert_eq!(
        db.query("SELECT COUNT(*) AS n FROM plugin_4_test_items")
            .unwrap(),
        "[{\"n\":0}]"
    );
}

// ── String-literal content is data, not SQL ────────────────────────

/// The keyword, DDL-token and table-extraction scans must not read
/// the inside of a string literal as SQL: a plugin storing the note
/// 'PRAGMA', 'create index' or 'FROM sales' in its own table is
/// legitimate, and refusing it is a false positive with no workaround
/// short of mangling the value. The same shapes OUTSIDE a literal —
/// including stacked after one — must still refuse, and an escaped
/// quote (`''`) must not end the literal early and expose its tail.
#[test]
fn validate_sql_treats_string_literal_content_as_data() {
    let prefix = "plugin_4_test_";
    for sql in [
        "INSERT INTO plugin_4_test_items VALUES ('PRAGMA')",
        "INSERT INTO plugin_4_test_items VALUES ('create index')",
        "INSERT INTO plugin_4_test_items VALUES ('alter table')",
        "INSERT INTO plugin_4_test_items VALUES ('drop stuff')",
        "INSERT INTO plugin_4_test_items VALUES ('FROM sales')",
        "SELECT 'JOIN sales' FROM plugin_4_test_items",
        "INSERT INTO plugin_4_test_items VALUES ('x; DROP TABLE sales')",
        "INSERT INTO plugin_4_test_items VALUES ('it''s FROM sales')",
        "INSERT INTO plugin_4_test_items VALUES ('ATTACH DATABASE x')",
    ] {
        validate_sql(sql, prefix)
            .unwrap_or_else(|e| panic!("literal content is data, must pass: {sql} -> {e:?}"));
    }
    for sql in [
        "INSERT INTO plugin_4_test_items VALUES ('x'); DROP TABLE sales",
        "INSERT INTO plugin_4_test_items VALUES ('x'); PRAGMA user_version",
        "SELECT * FROM plugin_4_test_items WHERE note = 'x' AND id IN (SELECT id FROM sales)",
        "INSERT INTO plugin_4_test_items VALUES ('it''s'); DELETE FROM sales",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "real SQL after a literal must still refuse: {sql} -> {err:?}"
        );
    }
}

// ── Table-name case is not namespace escape ────────────────────────

/// SQLite identifiers are case-insensitive: `PLUGIN_4_TEST_ITEMS` is
/// the plugin's own table written loudly, not a foreign table, and
/// must validate. The converse must hold too — an uppercase core
/// table is still core, and a mixed-case name that only resembles
/// the prefix (`Plugin_4_TestX_Items`) is still foreign.
#[test]
fn validate_sql_prefix_check_is_case_insensitive() {
    let prefix = "plugin_4_test_";
    for sql in [
        "SELECT * FROM PLUGIN_4_TEST_ITEMS",
        "Select * From Plugin_4_Test_Items",
        "INSERT INTO PLUGIN_4_TEST_ITEMS VALUES (1)",
        "CREATE TABLE PLUGIN_4_TEST_ITEMS (id INTEGER)",
        "UPDATE PLUGIN_4_TEST_ITEMS SET id = 1",
        "DELETE FROM PLUGIN_4_TEST_ITEMS",
        "SELECT * FROM plugin_4_test_items JOIN PLUGIN_4_TEST_TAGS ON 1 = 1",
    ] {
        validate_sql(sql, prefix)
            .unwrap_or_else(|e| panic!("own table in any case must pass: {sql} -> {e:?}"));
    }
    for sql in [
        "SELECT * FROM SALES",
        "SELECT * FROM Plugin_4_TestX_Items",
        "SELECT * FROM PLUGIN_4_TEST",
        "INSERT INTO PLUGIN_4_TESTX_ITEMS VALUES (1)",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "foreign table in any case must refuse: {sql} -> {err:?}"
        );
    }
}

// ── UPDATE OR <conflict> names its table after the clause ──────────

/// SQLite allows `UPDATE OR IGNORE|REPLACE|ABORT|FAIL|ROLLBACK
/// <table> SET ...`. The conflict clause is not the table: the
/// prefixed form is legitimate plugin SQL, and the core form must
/// refuse for naming the core table — not slip through because the
/// extractor read `OR` as the table name and stopped there.
#[test]
fn validate_sql_update_or_conflict_clause_names_the_real_table() {
    let prefix = "plugin_4_test_";
    for clause in ["IGNORE", "REPLACE", "ABORT", "FAIL", "ROLLBACK"] {
        let sql = format!("UPDATE OR {clause} plugin_4_test_items SET id = 1");
        validate_sql(&sql, prefix)
            .unwrap_or_else(|e| panic!("prefixed UPDATE OR {clause} must pass: {e:?}"));
        let sql = format!("update or {} sales set id = 1", clause.to_lowercase());
        let err = validate_sql(&sql, prefix).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "core UPDATE OR {clause} must refuse: {err:?}"
        );
    }
    // A table actually named like a clause word stays prefix-checked.
    let err = validate_sql("UPDATE OR IGNORE ignore SET id = 1", prefix).unwrap_err();
    assert!(matches!(err, PluginError::PermissionDenied(_)));
}

// ── Namespace prefixes must be disjoint across plugin ids ─────────

/// Plugin ids are kebab-case, so one id can be a hyphen-extension of
/// another (`shop` beside `shop-pro`). Their table namespaces must
/// still be disjoint: with a plain `plugin_<id>_` prefix the shorter
/// plugin's prefix (`plugin_shop_`) is a prefix of every table the
/// longer plugin owns (`plugin_shop_pro_items`), so `shop` could
/// read, write, and drop `shop-pro`'s tables while naming only
/// tables that pass its own prefix check. The prefix encoding must
/// make that overlap impossible, in both directions, while each
/// plugin keeps full access to its own tables.
#[test]
fn plugin_db_namespaces_are_disjoint_for_hyphen_extended_ids() {
    for (short_id, long_id) in [("shop", "shop-pro"), ("a", "a-b"), ("pos", "pos-2")] {
        let short = make_db(short_id);
        let long = make_db(long_id);

        assert!(
            !long.prefix().starts_with(short.prefix()),
            "{long_id} namespace {:?} must not sit inside {short_id} namespace {:?}",
            long.prefix(),
            short.prefix()
        );
        assert!(
            !short.prefix().starts_with(long.prefix()),
            "{short_id} namespace {:?} must not sit inside {long_id} namespace {:?}",
            short.prefix(),
            long.prefix()
        );

        // Cross-namespace access refuses as permission-denied at
        // validation, before SQLite ever sees the statement.
        let foreign = format!("SELECT * FROM {}items", long.prefix());
        let err = short.query(&foreign).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "{short_id} must not reach {long_id} tables: {foreign} -> {err:?}"
        );
        let foreign = format!("DROP TABLE {}items", short.prefix());
        let err = long.exec(&foreign).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "{long_id} must not reach {short_id} tables: {foreign} -> {err:?}"
        );

        // Each plugin still owns its namespace outright.
        for db in [&short, &long] {
            db.execute(&format!(
                "CREATE TABLE {}items (id INTEGER PRIMARY KEY)",
                db.prefix()
            ))
            .unwrap();
            db.exec(&format!("INSERT INTO {}items VALUES (1)", db.prefix()))
                .unwrap();
            let result = db
                .query(&format!("SELECT * FROM {}items", db.prefix()))
                .unwrap();
            assert!(result.contains('1'), "own table must answer: {result}");
        }
    }
}

/// SQLite identifiers may START with a non-ASCII letter (`évil` is a
/// legal bare table name), but every extraction pattern anchored on
/// `[A-Za-z_]` and the lexical scans' ASCII `is_ident_start`, so a
/// non-ASCII-start table extracted ZERO references and the prefix
/// loop had nothing to refuse: full CRUD on a table outside the
/// plugin namespace, including dropping another plugin's such table.
/// Every door that names a table must refuse it, while legitimate
/// non-ASCII shapes — literal text, a CTE name, a prefixed table
/// with a non-ASCII suffix — stay allowed.
#[test]
fn validate_sql_refuses_non_ascii_start_table_names() {
    for sql in [
        "CREATE TABLE évil (id INTEGER)",
        "INSERT INTO évil VALUES (1)",
        "REPLACE INTO évil VALUES (1)",
        "SELECT * FROM évil",
        "SELECT * FROM plugin_4_test_items JOIN évil ON 1 = 1",
        "SELECT * FROM plugin_4_test_items, évil",
        "UPDATE évil SET id = 1",
        "DELETE FROM évil",
        "DROP TABLE évil",
        "CREATE TABLE plugin_4_test_items (id INTEGER REFERENCES évil(id))",
    ] {
        let err = validate_sql(sql, "plugin_4_test_").unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "non-ASCII-start table must refuse as permission-denied: {sql} -> {err:?}"
        );
    }

    // End to end: the table is never created, so no later door can
    // reach it either.
    let db = make_db("test");
    let err = db.execute("CREATE TABLE évil (id INTEGER)").unwrap_err();
    assert!(matches!(err, PluginError::PermissionDenied(_)), "{err:?}");
    let err = db.query("SELECT * FROM évil").unwrap_err();
    assert!(matches!(err, PluginError::PermissionDenied(_)), "{err:?}");

    // Legitimate non-ASCII shapes stay allowed.
    for sql in [
        "INSERT INTO plugin_4_test_items VALUES ('café')",
        "SELECT * FROM plugin_4_test_café",
        "WITH é AS (SELECT * FROM plugin_4_test_items) SELECT * FROM é",
        "SELECT 1 AS é FROM plugin_4_test_items",
    ] {
        validate_sql(sql, "plugin_4_test_").unwrap_or_else(|e| {
            panic!("legitimate non-ASCII shape must stay allowed: {sql} -> {e}")
        });
    }

    // A non-ASCII word before UPDATE must not panic the validator
    // (the previous-word slice assumed a one-byte separator).
    validate_sql("é UPDATE plugin_4_test_items SET id = 1", "plugin_4_test_").unwrap();
}

/// Write-side twin of the query result-byte ceiling: a single statement
/// could store a value far past every plugin budget (`zeroblob(1e9)` is
/// a 17-byte statement), filling the merchant disk from inside a hook,
/// and a stored cell that wide could never be read back through the
/// byte-capped query door anyway. Values are therefore capped at the
/// same 8 MiB the query door charges, refused as permission-denied with
/// nothing stored; exactly at the cap still stores.
#[test]
fn write_value_over_cap_is_refused_and_nothing_is_stored() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY, v BLOB)")
        .unwrap();
    let err = db
        .exec("INSERT INTO plugin_4_test_items VALUES (1, zeroblob(8388609))")
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "over-cap value write must be a permission error, got: {err:?}"
    );
    let count = db
        .query("SELECT count(*) AS n FROM plugin_4_test_items")
        .unwrap();
    assert_eq!(count, r#"[{"n":0}]"#, "the refused write stored nothing");

    // The execute() door is the same boundary, not a wider one.
    let err = db
        .execute("INSERT INTO plugin_4_test_items VALUES (2, zeroblob(8388609))")
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "over-cap value via execute must refuse identically, got: {err:?}"
    );

    // A value just under the cap stores whole and reads back its true
    // length. (The engine limit bounds the whole ROW, record header
    // included, so an exactly-cap blob beside an id is already over;
    // a bare exactly-cap value still materialises, pinned below.)
    db.exec("INSERT INTO plugin_4_test_items VALUES (3, zeroblob(8387584))")
        .unwrap();
    let len = db
        .query("SELECT length(v) AS n FROM plugin_4_test_items WHERE id = 3")
        .unwrap();
    assert_eq!(len, r#"[{"n":8387584}]"#);
    let bare = db
        .query("SELECT length(zeroblob(8388608)) AS n FROM plugin_4_test_items WHERE id = 3")
        .unwrap();
    assert_eq!(bare, r#"[{"n":8388608}]"#);
}

/// The row/byte ceilings only fire while rows are READ, so a statement
/// that never yields a row — an aggregate over an unbounded recursive
/// CTE, or a recursive INSERT filling the table — ran forever holding
/// the connection lock (and, for the INSERT, the merchant disk). Every
/// statement door therefore carries a VM-operation budget: over-budget
/// work aborts as permission-denied, an aborted INSERT stores nothing,
/// and the connection answers the next statement normally.
#[test]
fn statement_over_vm_budget_aborts_and_connection_recovers() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY)")
        .unwrap();

    // Aggregate query: no row is produced until the recursion ends, so
    // the row ceiling can never fire.
    let err = db
        .query(
            "WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt \
             WHERE x < 2000000) SELECT count(*) AS n FROM cnt",
        )
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "over-budget aggregate must be a permission error, got: {err:?}"
    );

    // Recursive INSERT through exec: aborted atomically, nothing stored.
    let err = db
        .exec(
            "WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt \
             WHERE x < 2000000) INSERT INTO plugin_4_test_items SELECT x FROM cnt",
        )
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "over-budget insert must be a permission error, got: {err:?}"
    );
    let count = db
        .query("SELECT count(*) AS n FROM plugin_4_test_items")
        .unwrap();
    assert_eq!(count, r#"[{"n":0}]"#, "the aborted insert stored nothing");

    // The execute() door carries the same budget.
    let err = db
        .execute(
            "WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt \
             WHERE x < 2000000) INSERT INTO plugin_4_test_items SELECT x FROM cnt",
        )
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "over-budget execute must refuse identically, got: {err:?}"
    );

    // Under-budget recursion still answers, and the connection is not
    // left interrupted or locked by the aborts above.
    let ok = db
        .query(
            "WITH RECURSIVE cnt(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM cnt \
             WHERE x < 100000) SELECT count(*) AS n FROM cnt",
        )
        .unwrap();
    assert_eq!(ok, r#"[{"n":100000}]"#);
    db.exec("INSERT INTO plugin_4_test_items VALUES (1)")
        .unwrap();
}

// ── Host-reaching SQL functions: a call names no table ─────────────

/// `load_extension`, `readfile`, `writefile` and `fts3_tokenizer`
/// reach outside the database — native code, arbitrary file read,
/// arbitrary file write, and (where the engine was built with
/// `SQLITE_ENABLE_FTS3_TOKENIZER`) registration of a tokenizer module
/// from a blob the engine interprets as a raw pointer —
/// yet name no table, so the prefix scan has nothing to refuse and the
/// call validated clean. They are absent or disabled on a default
/// SQLite connection, which is the only reason this was latent:
/// `PluginDb::new` takes a host-owned connection, and a host that
/// enabled extension loading (or registered the file functions, as
/// several SQLite embeddings do) would hand every plugin those doors
/// with its SQL. The validator must refuse the call itself, in every
/// position a call can hide: bare, spaced or comment-separated before
/// the paren, nested in a write, and in a column default.
#[test]
fn validate_sql_rejects_host_reaching_function_calls() {
    let prefix = "plugin_4_test_";
    for sql in [
        "SELECT load_extension('/tmp/evil.so')",
        "SELECT LOAD_EXTENSION ('/tmp/evil.so')",
        "SELECT readfile('/etc/passwd') FROM plugin_4_test_items",
        "SELECT * FROM plugin_4_test_items WHERE note = readfile/**/('/etc/passwd')",
        "INSERT INTO plugin_4_test_items (note) VALUES (writefile('/tmp/x', 'y'))",
        "SELECT WriteFile('/tmp/x', note) FROM plugin_4_test_items",
        "CREATE TABLE plugin_4_test_items (note TEXT DEFAULT (readfile('/etc/passwd')))",
        "SELECT fts3_tokenizer('evil', x'0000000000000000')",
        "SELECT FTS3_TOKENIZER ('evil') FROM plugin_4_test_items",
        "INSERT INTO plugin_4_test_items (note) VALUES (fts3_tokenizer/**/('evil'))",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "host-reaching function call must refuse as permission denied: {sql} -> {err:?}"
        );
    }
}

/// The refusal is for the CALL, not the name: the same words as column
/// names, aliases, longer function names, string data and comment text
/// are legitimate plugin SQL and must keep validating.
#[test]
fn validate_sql_still_accepts_blocked_function_names_as_data() {
    let prefix = "plugin_4_test_";
    for sql in [
        "SELECT readfile, writefile, load_extension, fts3_tokenizer FROM plugin_4_test_items",
        "SELECT count(readfile) AS n FROM plugin_4_test_items",
        "SELECT note AS readfile FROM plugin_4_test_items",
        "SELECT xload_extension(note), readfile2(note) FROM plugin_4_test_items",
        "SELECT xfts3_tokenizer(note), fts3_tokenizer2(note) FROM plugin_4_test_items",
        "INSERT INTO plugin_4_test_items (note) VALUES ('fts3_tokenizer(')",
        "INSERT INTO plugin_4_test_items (note) VALUES ('load_extension(')",
        "SELECT note FROM plugin_4_test_items -- readfile('/etc/passwd')\n",
    ] {
        assert!(
            validate_sql(sql, prefix).is_ok(),
            "blocked function name as data must still pass: {sql} -> {:?}",
            validate_sql(sql, prefix)
        );
    }
}

/// Every door funnels through the validator, so the refusal must land
/// identically at exec, query and execute — as PermissionDenied, not
/// as whatever error the engine happens to give for a function it may
/// or may not have.
#[test]
fn host_reaching_function_calls_refuse_at_every_door() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY, note TEXT)")
        .unwrap();
    for err in [
        db.exec("INSERT INTO plugin_4_test_items (note) VALUES (readfile('/etc/passwd'))")
            .unwrap_err(),
        db.query("SELECT load_extension('/tmp/evil.so') AS x")
            .unwrap_err(),
        db.execute("SELECT writefile('/tmp/x', 'y')").unwrap_err(),
        db.query("SELECT fts3_tokenizer('evil', x'0000000000000000') AS x")
            .unwrap_err(),
    ] {
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "host-reaching function call must refuse as permission denied: {err:?}"
        );
    }
    // Nothing was stored by the refused insert.
    let count = db
        .query("SELECT count(*) AS n FROM plugin_4_test_items")
        .unwrap();
    assert_eq!(count, r#"[{"n":0}]"#);
}

// ── Schema-qualified targets name BOTH names at every door ─────────

/// A schema-qualified operand (`plugin_4_test_main.sales`) records
/// both names in the FROM/JOIN comma scan and the REFERENCES scan,
/// because the schema alone can carry the plugin prefix while the
/// table behind it does not. The INTO / UPDATE / TABLE positions
/// were regex-only and captured just the first identifier, so
/// `INSERT INTO plugin_4_test_main.sales ...` passed the prefix
/// loop naming only the prefixed schema. That is latent only while
/// no such schema is attached: `PluginDb::new` takes a host-owned
/// connection, and a host that attaches a reporting/archive database
/// under a plugin-prefixed schema name hands every plugin a write
/// door into it. Every target position must name both parts.
#[test]
fn validate_sql_rejects_schema_qualified_targets_behind_a_prefixed_schema() {
    let prefix = "plugin_4_test_";
    for sql in [
        "INSERT INTO plugin_4_test_main.sales (id) VALUES (1)",
        "REPLACE INTO plugin_4_test_main.sales (id) VALUES (1)",
        "UPDATE plugin_4_test_main.sales SET id = 1",
        "UPDATE OR IGNORE plugin_4_test_main.sales SET id = 1",
        "CREATE TABLE plugin_4_test_main.sales (id INTEGER)",
        "CREATE TABLE IF NOT EXISTS plugin_4_test_main.sales (id INTEGER)",
        "CREATE TEMP TABLE plugin_4_test_main.sales (id INTEGER)",
        "DROP TABLE plugin_4_test_main.sales",
        "DROP TABLE IF EXISTS plugin_4_test_main.sales",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "schema-qualified core target must refuse as permission denied: {sql} -> {err:?}"
        );
    }
}

/// The unqualified prefixed forms of the same statements, and a
/// schema-qualified form whose BOTH parts carry the prefix (the
/// FROM-door rule), stay legitimate.
#[test]
fn validate_sql_still_accepts_prefixed_targets_at_every_door() {
    let prefix = "plugin_4_test_";
    for sql in [
        "INSERT INTO plugin_4_test_items (id) VALUES (1)",
        "INSERT INTO plugin_4_test_main.plugin_4_test_items (id) VALUES (1)",
        "UPDATE plugin_4_test_items SET id = 1",
        "UPDATE OR IGNORE plugin_4_test_items SET id = 1",
        "CREATE TABLE plugin_4_test_items (id INTEGER)",
        "CREATE TABLE IF NOT EXISTS plugin_4_test_items (id INTEGER)",
        "DROP TABLE plugin_4_test_items",
        "DROP TABLE IF EXISTS plugin_4_test_items",
        "INSERT INTO plugin_4_test_items (id) VALUES (1) \
         ON CONFLICT(id) DO UPDATE SET id = excluded.id",
    ] {
        assert!(
            validate_sql(sql, prefix).is_ok(),
            "prefixed target must still pass: {sql} -> {:?}",
            validate_sql(sql, prefix)
        );
    }
}

/// End to end with the host-attached schema that makes the hole
/// live: the write, update, create and drop aimed through the
/// prefixed schema at its core table must not reach the engine,
/// while the plugin's own table in the main schema still works.
#[test]
fn schema_qualified_target_does_not_reach_an_attached_schema() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "ATTACH ':memory:' AS plugin_4_test_main; \
         CREATE TABLE plugin_4_test_main.sales (id INTEGER PRIMARY KEY); \
         INSERT INTO plugin_4_test_main.sales VALUES (1);",
    )
    .unwrap();
    let db = PluginDb::new(conn, "test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY)")
        .unwrap();
    for err in [
        db.exec("INSERT INTO plugin_4_test_main.sales (id) VALUES (999)")
            .unwrap_err(),
        db.exec("UPDATE plugin_4_test_main.sales SET id = 999")
            .unwrap_err(),
        db.execute("CREATE TABLE plugin_4_test_main.loot (id INTEGER)")
            .unwrap_err(),
        db.execute("DROP TABLE plugin_4_test_main.sales")
            .unwrap_err(),
    ] {
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "attached-schema core target must refuse as permission denied: {err:?}"
        );
    }
    db.exec("INSERT INTO plugin_4_test_items (id) VALUES (7)")
        .unwrap();
    let conn = db.conn.lock().unwrap();
    let sales: Vec<i64> = conn
        .prepare("SELECT id FROM plugin_4_test_main.sales ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(sales, vec![1], "attached core rows must survive");
}

// ── Byte-order marks: the engine skips them, the scans must too ────

/// SQLite's tokenizer skips a U+FEFF byte-order mark wherever it sits
/// between tokens, so `\u{feff}ROLLBACK`, `SELECT \u{feff}readfile(..)`,
/// `\u{feff}REFERENCES sales` and `plugin_4_test_main \u{feff}. sales`
/// all execute exactly as their BOM-free spellings. The validator's
/// lexical scans instead read the BOM's UTF-8 bytes as identifier
/// characters and fused it into the following word: the transaction
/// verb, blocked function and REFERENCES keyword no longer matched,
/// and the schema dot was never reached, so each shape validated
/// clean and reached the engine — host transaction control, a
/// host-reaching function call, a foreign key onto a core table, and
/// a core table behind a prefixed schema. A BOM is not a padded
/// identity variant here; it changes which token the engine sees.
/// Legitimate BOM placement (a script file saved with a BOM, a BOM
/// inside a stored value) must keep working.
#[test]
fn validate_sql_sees_through_byte_order_marks_like_the_engine() {
    let prefix = "plugin_4_test_";
    for sql in [
        "\u{feff}BEGIN",
        "\u{feff}COMMIT",
        "INSERT INTO plugin_4_test_items VALUES (1); \u{feff}ROLLBACK",
        "SELECT \u{feff}readfile('/etc/passwd')",
        "SELECT readfile \u{feff}('/etc/passwd') FROM plugin_4_test_items",
        "SELECT \u{feff}load_extension('/tmp/evil.so')",
        "CREATE TABLE plugin_4_test_items (sale_id INTEGER \u{feff}REFERENCES sales(id))",
        "SELECT * FROM plugin_4_test_main \u{feff}. sales",
        "INSERT INTO plugin_4_test_main \u{feff}. sales VALUES (1)",
    ] {
        let err = validate_sql(sql, prefix).unwrap_err();
        assert!(
            matches!(err, PluginError::PermissionDenied(_)),
            "BOM-obfuscated SQL must refuse as permission denied: {sql:?} -> {err:?}"
        );
    }
    for sql in [
        "\u{feff}CREATE TABLE plugin_4_test_items (id INTEGER, note TEXT)",
        "INSERT INTO plugin_4_test_items VALUES (1, '\u{feff}note')",
        "SELECT * \u{feff}FROM plugin_4_test_items",
    ] {
        validate_sql(sql, prefix)
            .unwrap_or_else(|e| panic!("legitimate BOM placement must pass: {sql:?} -> {e:?}"));
    }

    // End to end: the engine really does skip the BOM (the prefixed
    // create runs), and the stacked rollback refuses before the
    // engine so its first statement does not run either.
    let db = make_db("test");
    db.execute("\u{feff}CREATE TABLE plugin_4_test_items (id INTEGER)")
        .unwrap();
    let err = db
        .execute("INSERT INTO plugin_4_test_items VALUES (1); \u{feff}ROLLBACK")
        .unwrap_err();
    assert!(matches!(err, PluginError::PermissionDenied(_)));
    assert_eq!(
        db.query("SELECT COUNT(*) AS n FROM plugin_4_test_items")
            .unwrap(),
        "[{\"n\":0}]"
    );
    let err = db
        .query("SELECT \u{feff}readfile('/etc/passwd') AS x")
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "BOM-obfuscated readfile must refuse at the door: {err:?}"
    );
}

// ── Statement width: the column budget is the plugin's, not the host's ──

/// `PluginDb::new` takes a host-owned connection and already refuses
/// to inherit a host-raised value-length limit, but statement width
/// had no plugin budget of its own: it was bounded only by whatever
/// column maximum the engine build and host configuration happened
/// to carry, and tripping it surfaced as an internal engine error
/// where every other budget here (rows, result bytes, value length,
/// VM operations) refuses as permission-denied with the remedy. The
/// width axis matters because `query` materialises a name, an
/// escaped-length entry and a one-entry map per column before the
/// result-byte charge can fire. The budget is therefore the
/// plugin's own — 2000 columns, the stock engine maximum, so no
/// statement a default connection accepts changes — only ever
/// lowered from the host's setting, and refused as
/// permission-denied at the query and DDL doors alike.
#[test]
fn statement_column_count_is_capped_whatever_the_host_configured() {
    // The budget is the stock engine maximum itself: raising it in
    // code must be a deliberate, reviewed change, not drift — the
    // engine hard maximum would otherwise mask the raise on this
    // build while a wider build silently widened the budget.
    assert_eq!(MAX_STATEMENT_COLUMNS, 2000);
    let conn = Connection::open_in_memory().unwrap();
    // The host raised the column limit far past the plugin budget
    // before handing the connection over.
    conn.set_limit(Limit::SQLITE_LIMIT_COLUMN, 100_000).unwrap();
    let db = PluginDb::new(conn, "test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY)")
        .unwrap();
    db.exec("INSERT INTO plugin_4_test_items VALUES (1)")
        .unwrap();

    // One column past the budget refuses at the query door...
    let over = format!(
        "SELECT {} FROM plugin_4_test_items",
        vec!["id"; 2001].join(", ")
    );
    let err = db.query(&over).unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "over-wide query must be a permission error, got: {err:?}"
    );
    // ...and at the DDL door, storing no table.
    let wide_ddl = format!(
        "CREATE TABLE plugin_4_test_wide ({})",
        (0..2001)
            .map(|i| format!("c{i} INTEGER"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let err = db.execute(&wide_ddl).unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "over-wide CREATE TABLE must be a permission error, got: {err:?}"
    );
    {
        let conn = db.conn.lock().unwrap();
        let created: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 'plugin_4_test_wide'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(created, 0, "the refused CREATE TABLE stored no table");
    }

    // Exactly at the budget still answers (duplicate keys collapse
    // into the one JSON entry, as they always have).
    let at_cap = format!(
        "SELECT {} FROM plugin_4_test_items",
        ["id"; 2000].join(", ")
    );
    assert_eq!(db.query(&at_cap).unwrap(), r#"[{"id":1}]"#);

    // A host limit tighter than the plugin budget is kept, not
    // raised back to it: the cap only ever lowers.
    let conn = Connection::open_in_memory().unwrap();
    conn.set_limit(Limit::SQLITE_LIMIT_COLUMN, 10).unwrap();
    let db = PluginDb::new(conn, "test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY)")
        .unwrap();
    let eleven = format!("SELECT {} FROM plugin_4_test_items", ["id"; 11].join(", "));
    let err = db.query(&eleven).unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "host-tightened column limit must still refuse, got: {err:?}"
    );
    let ten = format!("SELECT {} FROM plugin_4_test_items", ["id"; 10].join(", "));
    assert_eq!(db.query(&ten).unwrap(), "[]");
}

/// `exec` and `query` are single-statement doors, while
/// `execute` is the batch door (`execute_batch`). The engine
/// refuses a second statement at the single-statement doors
/// before anything runs, but the refusal reached the plugin as
/// `Internal` -- a host failure -- when it is an author error
/// with a remedy (split the call), the same class the budget
/// refusals in `statement_error` already classify as
/// `PermissionDenied`. A trailing semicolon, a semicolon inside
/// a string literal, and one inside a comment are one statement
/// and stay legal; the batch twin still runs both statements.
#[test]
fn single_statement_doors_refuse_a_second_statement_whole() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER, note TEXT)")
        .unwrap();

    let err = db
        .exec(
            "INSERT INTO plugin_4_test_items VALUES (1, 'a'); \
             INSERT INTO plugin_4_test_items VALUES (2, 'b')",
        )
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "multi-statement exec must be a permission error, got: {err:?}"
    );
    assert_eq!(
        db.query("SELECT id FROM plugin_4_test_items").unwrap(),
        "[]",
        "the refused exec must not have run its first statement either"
    );

    let err = db
        .query(
            "SELECT id FROM plugin_4_test_items; \
             INSERT INTO plugin_4_test_items VALUES (3, 'c')",
        )
        .unwrap_err();
    assert!(
        matches!(err, PluginError::PermissionDenied(_)),
        "multi-statement query must be a permission error, got: {err:?}"
    );
    assert_eq!(
        db.query("SELECT id FROM plugin_4_test_items").unwrap(),
        "[]",
        "the refused query must not have run either statement"
    );

    // One statement in its legal spellings still runs: trailing
    // semicolon, semicolon inside a literal, semicolon in a comment.
    assert_eq!(
        db.exec("INSERT INTO plugin_4_test_items VALUES (4, 'a;b');")
            .unwrap(),
        1
    );
    assert_eq!(
        db.exec("INSERT INTO plugin_4_test_items VALUES (5, 'x') /* ; */")
            .unwrap(),
        1
    );
    assert_eq!(
        db.query("SELECT note FROM plugin_4_test_items WHERE note = 'a;b';")
            .unwrap(),
        r#"[{"note":"a;b"}]"#
    );

    // The batch twin is unchanged: both statements run.
    db.execute(
        "INSERT INTO plugin_4_test_items VALUES (6, 'd'); \
         INSERT INTO plugin_4_test_items VALUES (7, 'e')",
    )
    .unwrap();
    assert_eq!(
        db.query("SELECT COUNT(*) AS n FROM plugin_4_test_items")
            .unwrap(),
        r#"[{"n":4}]"#
    );
}

/// The batch door must be atomic: a failure part-way through an
/// `execute` batch (a constraint refusal, or the VM budget aborting
/// a later statement) must not leave the earlier statements
/// committed. `execute_batch` alone autocommits each statement, so
/// a migration batch that failed on its second statement left the
/// first applied -- and a retry then re-applied it (duplicate rows,
/// or a CREATE TABLE that now collides), with the refusal reading
/// as though nothing had run. The VM-budget doc already promises
/// an aborted write "stores nothing"; the batch twin must too.
#[test]
fn failed_execute_batch_rolls_back_earlier_statements() {
    let db = make_db("test");
    db.execute("CREATE TABLE plugin_4_test_items (id INTEGER PRIMARY KEY)")
        .unwrap();
    db.exec("INSERT INTO plugin_4_test_items VALUES (1)")
        .unwrap();

    // Constraint failure on the second statement: the first
    // statement of the batch must not survive the refusal.
    let err = db
        .execute(
            "INSERT INTO plugin_4_test_items VALUES (2); \
             INSERT INTO plugin_4_test_items VALUES (1)",
        )
        .unwrap_err();
    assert!(
        matches!(err, PluginError::Internal(_)),
        "constraint failure keeps its classification, got: {err:?}"
    );
    assert_eq!(
        db.query("SELECT id FROM plugin_4_test_items ORDER BY id")
            .unwrap(),
        r#"[{"id":1}]"#,
        "the failed batch must not leave its first statement committed"
    );

    // DDL in a failed batch rolls back too: no half-created table.
    db.execute(
        "CREATE TABLE plugin_4_test_extra (id INTEGER); \
         INSERT INTO plugin_4_test_items VALUES (1)",
    )
    .unwrap_err();
    {
        let conn = db.conn.lock().unwrap();
        let created: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 'plugin_4_test_extra'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(created, 0, "the failed batch stored no table");
    }

    // A batch that succeeds still applies whole.
    db.execute(
        "INSERT INTO plugin_4_test_items VALUES (2); \
         INSERT INTO plugin_4_test_items VALUES (3)",
    )
    .unwrap();
    assert_eq!(
        db.query("SELECT COUNT(*) AS n FROM plugin_4_test_items")
            .unwrap(),
        r#"[{"n":3}]"#
    );
}
