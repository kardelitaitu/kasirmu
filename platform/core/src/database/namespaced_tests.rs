//! Statement-checker tests for the extracted namespace governance.
//!
//! The `Store`-bound handles in kasirmu-core exercise the happy
//! paths through real queries; these cases pin the scanner arms a
//! real query rarely reaches — escaped quotes inside literals,
//! comma-joined and parenthesised FROM clauses, recursive CTEs,
//! `TABLE IF NOT EXISTS` qualifiers — because each one is a place
//! where a foreign table could otherwise hide from extraction, or
//! a legitimate statement could be refused by mistake.

use super::*;

const SALES: ModuleId = ModuleId("sales");
const INVENTORY: ModuleId = ModuleId("inventory");

fn owner_of(table: &str) -> Option<&'static str> {
    match table {
        "sales" | "sale_lines" => Some("sales"),
        "products" | "categories" => Some("inventory"),
        _ => None,
    }
}

fn check(sql: &str) -> Result<(), NamespaceError> {
    check_statement_with_owner(SALES, &Grants::none(), sql, Posture::ReadWrite, owner_of)
}

#[test]
fn an_unknown_table_is_refused_and_named_in_the_message() {
    let err = check("select * from mystery_table").expect_err("unmapped table must refuse");
    assert_eq!(
        err,
        NamespaceError::UnknownTable {
            table: "mystery_table".to_owned()
        }
    );
    assert_eq!(
        err.to_string(),
        "namespace violation: table 'mystery_table' is not in the ownership map"
    );
}

#[test]
fn a_not_granted_module_names_itself_in_the_message() {
    let err = NamespaceError::NotGranted { module: INVENTORY };
    assert_eq!(
        err.to_string(),
        "namespace violation: no read grant for module 'inventory'"
    );
}

#[test]
fn an_escaped_quote_inside_a_literal_does_not_end_the_string() {
    // `''` is an escaped quote, so the double quote after it is
    // still literal text, not a quoted identifier. A scanner that
    // ended the string at the escape would refuse this legitimate
    // statement — or worse, read the rest of the literal as SQL.
    check("select * from sales where note = 'it''s \"fine\", really'")
        .expect("escaped quote inside a literal must stay a literal");
}

#[test]
fn an_unterminated_string_literal_is_refused() {
    let err = check("select * from sales where note = 'oops")
        .expect_err("unterminated literal must refuse");
    assert_eq!(
        err,
        NamespaceError::Sql("unterminated string literal".to_owned())
    );
}

#[test]
fn create_table_if_not_exists_names_the_table_after_the_qualifiers() {
    check("create table if not exists sales (id integer primary key)")
        .expect("own table with qualifiers must pass");
    // The qualifier skip must not swallow a foreign table either:
    // the name after IF NOT EXISTS is still extracted and judged.
    let err = check("create table if not exists products (id integer primary key)")
        .expect_err("foreign table behind qualifiers must refuse");
    assert!(matches!(
        err,
        NamespaceError::Foreign { ref table, .. } if table == "products"
    ));
}

#[test]
fn a_parenthesised_from_subquery_fails_closed_as_unknown() {
    // No bare name follows FROM, so extraction keeps the empty name
    // and the check refuses instead of waving the statement
    // through unnamed — even though the inner table is its own.
    let err =
        check("select * from (select * from sales)").expect_err("unnamed FROM must fail closed");
    assert_eq!(
        err,
        NamespaceError::UnknownTable {
            table: String::default()
        }
    );
}

#[test]
fn a_comma_joined_foreign_table_after_a_string_literal_is_still_seen() {
    // The comma inside the literal is text, not a table separator;
    // the comma after it is. A scanner confused by the literal
    // would either invent a table from the literal or miss the
    // foreign `products` that follows it.
    let err = check("select * from sales join sale_lines on sale_lines.note = 'a,b', products")
        .expect_err("comma-joined foreign table must refuse");
    assert!(matches!(
        err,
        NamespaceError::Foreign { ref table, .. } if table == "products"
    ));
}

#[test]
fn a_parenthesised_join_after_a_comma_is_scanned_past_not_named() {
    // The subquery after the comma names no bare table itself; its
    // inner FROM is judged by the main pass. Parentheses inside
    // the FROM clause must not end the comma scan early either.
    check("select * from sales, (select * from sale_lines)")
        .expect("comma subquery over own tables must pass");
    check("(select * from sales)").expect("parenthesised own select must pass");
}

#[test]
fn a_recursive_cte_name_is_not_an_unknown_table() {
    check("with recursive tree as (select * from sales) select * from tree")
        .expect("recursive CTE over own table must pass");
}

#[test]
fn drop_table_if_exists_and_a_table_named_exists_read_correctly() {
    check("drop table if exists sales").expect("own table behind IF EXISTS must pass");
    // Without IF there is no qualifier sequence to skip, so
    // `exists` is the table name itself — and an unknown one.
    let err = check("create table exists (id integer)")
        .expect_err("a table named exists is not a qualifier");
    assert_eq!(
        err,
        NamespaceError::UnknownTable {
            table: "exists".to_owned()
        }
    );
}
