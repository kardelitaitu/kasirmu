//! Tests for the SQL statement layer — splitting, tokenizing, comparing.
//!
//! The splitter's contract is losslessness and the four hiding places of a
//! `;`; the canonical form's contract is that the text SQLite stores and the
//! text a migration declares compare equal once `IF NOT EXISTS` and comments
//! are out of the way. The proofs that decide to skip a statement have their
//! own file: `proofs_tests.rs`.

use super::*;

#[test]
fn split_statements_ignores_semicolons_in_comments_literals_and_trigger_bodies() {
    let sql = "\
-- a line comment with a ; semicolon\n\
CREATE TABLE t (a TEXT DEFAULT 'x;y');\n\
/* a block comment with a ; semicolon */\n\
CREATE TRIGGER trg AFTER INSERT ON t BEGIN\n\
    UPDATE t SET a = CASE WHEN a IS NULL THEN 'none' ELSE a END;\n\
    DELETE FROM t WHERE a = 'gone;';\n\
END;\n\
CREATE INDEX idx_t_a ON t(a);\n";

    let statements = split_statements(sql);

    // Lossless: no fragment can be dropped without changing the script.
    assert_eq!(statements.concat(), sql);

    let significant: Vec<&str> = statements
        .iter()
        .copied()
        .filter(|statement| !canonical_ddl(statement).is_empty())
        .collect();
    assert_eq!(significant.len(), 3, "got: {significant:#?}");
    assert!(
        significant[0].contains("CREATE TABLE t"),
        "{}",
        significant[0]
    );
    assert!(
        significant[1].contains("CREATE TRIGGER trg"),
        "{}",
        significant[1]
    );
    // The body's own `;` separators and the `CASE … END` inside it must
    // not split the statement.
    assert!(
        significant[1].trim_end().ends_with("END;"),
        "the trigger body must stay one statement: {}",
        significant[1]
    );
    assert!(
        significant[2].contains("CREATE INDEX idx_t_a"),
        "{}",
        significant[2]
    );
}

#[test]
fn canonical_ddl_ignores_if_not_exists_and_comments() {
    // SQLite stores a table's DDL without the `IF NOT EXISTS` clause it
    // was created with, so the two forms must compare equal.
    let stored = "CREATE TABLE product_images (product_id TEXT NOT NULL)";
    let statement = "CREATE TABLE IF NOT EXISTS product_images (\n\
                     product_id TEXT NOT NULL  -- the owning product\n\
                     );";
    assert_eq!(canonical_ddl(stored), canonical_ddl(statement));
}

#[test]
fn only_a_real_statement_is_significant() {
    // The fragments the splitter returns that have no effect: nothing at all,
    // whitespace, and nothing but comments. The comment case is covered
    // indirectly by `split_statements_ignores_semicolons_…`, through its count of
    // significant fragments; the empty and whitespace-only cases are asserted
    // nowhere else.
    assert!(!is_significant(""));
    assert!(!is_significant("   \n\t  "));
    assert!(!is_significant("-- just a comment\n"));
    assert!(!is_significant("/* just a block comment */"));
    // A real statement is significant, however it is padded.
    assert!(is_significant("CREATE TABLE t (a TEXT);"));
    assert!(is_significant("  \nCREATE TABLE t (a TEXT);  "));
}

#[test]
fn bare_end_and_begin_columns_do_not_close_or_extend_a_trigger_body() {
    // `end` and `begin` are ordinary column names in SQLite. A bare `end`
    // in the body must not be read as the `END` that closes the trigger
    // (which would split the body at the next `;`), and a bare `begin`
    // must not open a level the real `END` then fails to close (which
    // would swallow the statement after the trigger).
    for body in [
        "UPDATE t SET end = 1; UPDATE t SET x = 2;",
        "UPDATE t SET begin = 1;",
        "UPDATE t SET x = end; UPDATE t SET x = begin;",
        "SELECT end, begin FROM t;",
    ] {
        let sql = format!("CREATE TRIGGER trg AFTER INSERT ON t BEGIN {body} END; SELECT 1;");
        let statements = split_statements(&sql);
        assert_eq!(statements.concat(), sql, "lossless for {body}");
        assert_eq!(
            statements.len(),
            2,
            "body {body:?} split as {statements:#?}"
        );
        assert!(
            statements[0].trim_end().ends_with("END;"),
            "trigger must stay one statement: {}",
            statements[0]
        );
        assert_eq!(statements[1].trim(), "SELECT 1;");
    }

    // The same names qualified in the `WHEN` clause, before the body's
    // `BEGIN` is ever reached.
    let sql = "CREATE TRIGGER trg AFTER INSERT ON t \
               WHEN NEW.end > 0 AND NEW.begin > 0 \
               BEGIN UPDATE t SET x = 1; END; SELECT 1;";
    let statements = split_statements(sql);
    assert_eq!(statements.concat(), sql);
    assert_eq!(statements.len(), 2, "split as {statements:#?}");
}

#[test]
fn split_is_lossless_and_exact_for_plain_scripts() {
    let cases: &[(&str, &[&str])] = &[
        ("", &[]),
        ("   \n", &["   \n"]),
        (";", &[";"]),
        (";;", &[";", ";"]),
        ("SELECT 1", &["SELECT 1"]),
        ("SELECT 1;SELECT 2", &["SELECT 1;", "SELECT 2"]),
        ("SELECT 1;; SELECT 2;", &["SELECT 1;", ";", " SELECT 2;"]),
        ("-- only a comment", &["-- only a comment"]),
        ("/* only a comment */;", &["/* only a comment */;"]),
        // The cut is at the `;`: trailing whitespace opens the next
        // fragment, and a trailing fragment of nothing but whitespace
        // is kept rather than dropped.
        (
            "SELECT 1;\r\nSELECT 2;\r\n",
            &["SELECT 1;", "\r\nSELECT 2;", "\r\n"],
        ),
    ];
    for (sql, expected) in cases {
        let statements = split_statements(sql);
        assert_eq!(statements.concat(), *sql, "lossless for {sql:?}");
        assert_eq!(&statements, expected, "split of {sql:?}");
    }
}

#[test]
fn semicolons_and_end_hide_in_every_quote_and_comment_form() {
    // Every hiding place at once, inside and outside a trigger body: a
    // `;` or an `END` in a string, a double-quoted, backticked or
    // bracketed identifier, or either comment form is not syntax.
    let sql = "\
CREATE TABLE t (\"a;b\" TEXT, `c;d` TEXT, [e;f] TEXT, g TEXT DEFAULT 'h;i');\n\
CREATE TRIGGER trg AFTER INSERT ON t BEGIN\n\
    UPDATE t SET g = 'END; BEGIN;';\n\
    UPDATE t SET \"a;b\" = 'x', `c;d` = 'y', [END;] = 'z'; -- END;\n\
    /* END; BEGIN; */ UPDATE t SET g = 'w';\n\
END;\n\
SELECT 'it''s; END', \"q\"\";END\", `r``;END`;\n";
    let statements = split_statements(sql);
    assert_eq!(statements.concat(), sql);
    let significant: Vec<&str> = statements
        .iter()
        .copied()
        .filter(|statement| is_significant(statement))
        .collect();
    assert_eq!(significant.len(), 3, "split as {statements:#?}");
    assert!(
        significant[1].trim_end().ends_with("END;"),
        "{}",
        significant[1]
    );
}

#[test]
fn escaped_quotes_do_not_end_a_literal_or_identifier() {
    // A doubled quote is an escaped quote, so the `;` after it is still
    // inside the literal or identifier.
    for sql in [
        "SELECT 'a'';b'; SELECT 2;",
        "SELECT \"a\"\";b\"; SELECT 2;",
        "SELECT `a``;b`; SELECT 2;",
    ] {
        let statements = split_statements(sql);
        assert_eq!(statements.concat(), sql);
        assert_eq!(statements.len(), 2, "split of {sql:?}: {statements:#?}");
    }

    let tokens = tokenize("'a''b' \"c\"\"d\" `e``f` [g]");
    let kinds: Vec<(TokenKind, &str)> = tokens.iter().map(|t| (t.kind, t.value)).collect();
    assert_eq!(
        kinds,
        [
            (TokenKind::Str, "a''b"),
            (TokenKind::Quoted, "c\"\"d"),
            (TokenKind::Quoted, "e``f"),
            (TokenKind::Quoted, "g"),
        ]
    );
}

#[test]
fn unterminated_constructs_run_to_the_end_without_panicking() {
    // A truncated script is still split losslessly: whatever construct
    // was left open swallows the rest as one fragment rather than
    // panicking or inventing a boundary inside it.
    for sql in [
        "SELECT 'abc; SELECT 2",
        "SELECT \"abc; SELECT 2",
        "SELECT `abc; SELECT 2",
        "SELECT [abc; SELECT 2",
        "-- a comment; with no newline",
        "/* a comment; with no close",
        "CREATE TRIGGER trg AFTER INSERT ON t BEGIN UPDATE t SET a = 1;",
        "CREATE TRIGGER trg AFTER INSERT ON t BEGIN \
         UPDATE t SET a = CASE WHEN a IS NULL THEN 1 END;",
    ] {
        let statements = split_statements(sql);
        assert_eq!(statements.concat(), sql, "lossless for {sql:?}");
        assert_eq!(statements.len(), 1, "split of {sql:?}: {statements:#?}");
        // The consumers of the fragments must not panic on them either.
        let _ = canonical_ddl(sql);
        let _ = is_significant(sql);
        let _ = tokenize(sql);
    }
    // Outside a trigger, a `CASE` with no `END` hides nothing: the `;`
    // still ends the statement.
    let statements = split_statements("SELECT CASE WHEN 1 THEN 2; SELECT 3;");
    assert_eq!(statements.len(), 2, "split as {statements:#?}");
}

#[test]
fn nested_case_and_temp_trigger_forms_stay_one_statement() {
    for sql in [
        // Nested CASE … END inside the body, and a CASE in the WHEN clause.
        "CREATE TRIGGER trg AFTER INSERT ON t \
         WHEN CASE WHEN NEW.a IS NULL THEN 0 ELSE 1 END = 1 \
         BEGIN UPDATE t SET a = CASE WHEN a IS NULL \
             THEN CASE WHEN b IS NULL THEN 1 ELSE 2 END ELSE 3 END; END; SELECT 1;",
        "CREATE TEMP TRIGGER trg AFTER INSERT ON t BEGIN SELECT 1; END; SELECT 2;",
        "CREATE TEMPORARY TRIGGER trg AFTER INSERT ON t BEGIN SELECT 1; END; SELECT 2;",
        "create trigger trg after insert on t begin select 1; end; select 2;",
        // Comments between the lead words, before the closing END, and
        // between END and its semicolon.
        "CREATE /* lead */ TRIGGER trg AFTER INSERT ON t BEGIN SELECT 1; \
         -- closing next\n END /* done */; SELECT 2;",
        "-- heading;\nCREATE TRIGGER \"trg;END\" AFTER INSERT ON t \
         BEGIN SELECT 1; END; SELECT 2;",
    ] {
        let statements = split_statements(sql);
        assert_eq!(statements.concat(), sql, "lossless for {sql:?}");
        assert_eq!(statements.len(), 2, "split of {sql:?}: {statements:#?}");
    }
}

#[test]
fn canonical_form_folds_case_except_inside_string_literals() {
    // Keywords, bare identifiers and quoted identifiers are
    // case-insensitive and interchangeable.
    assert_eq!(
        canonical_ddl("create table \"Foo\" (`Bar` text, [Baz] int)"),
        canonical_ddl("CREATE TABLE foo (bar TEXT, baz INT)")
    );
    // String literals are case-sensitive, and never a bare or quoted word.
    assert_ne!(
        canonical_ddl("CREATE TABLE t (a TEXT DEFAULT 'x')"),
        canonical_ddl("CREATE TABLE t (a TEXT DEFAULT 'X')")
    );
    assert_ne!(canonical_ddl("SELECT 'a'"), canonical_ddl("SELECT \"a\""));
    assert_ne!(canonical_ddl("SELECT 'A'"), canonical_ddl("SELECT a"));
    assert_ne!(
        canonical_ddl("SELECT 'a''b'"),
        canonical_ddl("SELECT 'a''B'")
    );
    // Spacing, comments and the terminator carry no meaning.
    assert_eq!(
        canonical_ddl("CREATE TABLE t(a TEXT,b INT);"),
        canonical_ddl("CREATE TABLE t ( a TEXT , b INT ) -- trailing\n")
    );
    // `IF NOT EXISTS` is dropped only as that exact clause.
    assert_eq!(
        canonical_ddl("CREATE TABLE IF NOT EXISTS t (a TEXT)"),
        canonical_ddl("CREATE TABLE t (a TEXT)")
    );
    assert_ne!(
        canonical_ddl("CREATE TABLE IF EXISTS t (a TEXT)"),
        canonical_ddl("CREATE TABLE t (a TEXT)")
    );
    assert_ne!(
        canonical_ddl("CREATE TABLE t (if_not_exists TEXT)"),
        canonical_ddl("CREATE TABLE t (TEXT)")
    );
    // Punctuation and numbers still distinguish statements.
    assert_ne!(
        canonical_ddl("CREATE TABLE t (a INT DEFAULT 1)"),
        canonical_ddl("CREATE TABLE t (a INT DEFAULT 2)")
    );
    assert_ne!(
        canonical_ddl("CREATE TABLE t (a INT DEFAULT -1)"),
        canonical_ddl("CREATE TABLE t (a INT DEFAULT 1)")
    );
}

#[test]
fn identifier_and_word_predicates_reject_literals_and_punctuation() {
    let tokens = tokenize("name \"quoted\" `tick` [bracket] 'literal' ; (");
    let identifiers: Vec<Option<String>> = tokens.iter().map(identifier).collect();
    assert_eq!(
        identifiers,
        [
            Some("name".to_string()),
            Some("quoted".to_string()),
            Some("tick".to_string()),
            Some("bracket".to_string()),
            None,
            None,
            None,
        ]
    );

    // A quoted or literal `CREATE` is not the keyword, and a quoted `;`
    // is not a terminator.
    let tokens = tokenize("create \"CREATE\" 'CREATE' ; \";\"");
    assert!(is_word(&tokens[0], "CREATE"));
    assert!(!is_word(&tokens[1], "CREATE"));
    assert!(!is_word(&tokens[2], "CREATE"));
    assert!(is_terminator(&tokens[3]));
    assert!(!is_terminator(&tokens[0]));
    assert!(!is_terminator(&tokens[4]));

    // `$` and `_` belong to bare words; digits do too.
    let tokens = tokenize("a$b _c 123");
    let values: Vec<&str> = tokens.iter().map(|t| t.value).collect();
    assert_eq!(values, ["a$b", "_c", "123"]);
    assert!(tokens.iter().all(|t| t.kind == TokenKind::Word));

    assert!(!is_significant(";"));
    assert!(!is_significant("/* comment */;"));
    assert!(!is_significant("-- comment\n;"));
    assert!(is_significant("'a literal'"));
}
