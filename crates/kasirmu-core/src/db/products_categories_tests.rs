use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn seed_categories(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO categories (id, name, colour, icon) VALUES
            ('cat-1', 'Alpha', '#111111', ''),
            ('cat-2', 'Bravo', '#222222', ''),
            ('cat-3', 'Charlie', '#333333', '');",
    )
    .unwrap();
}

#[test]
fn list_categories_bounded_pages_without_gaps() {
    let conn = fresh();
    seed_categories(&conn);
    let store = Store::new(&conn);

    let full = store.list_categories().unwrap();
    assert_eq!(full.len(), 3);

    let mut paged: Vec<String> = store
        .list_categories_bounded(2, 0)
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    paged.extend(
        store
            .list_categories_bounded(2, 2)
            .unwrap()
            .into_iter()
            .map(|c| c.name),
    );
    assert_eq!(
        paged,
        full.iter().map(|c| c.name.clone()).collect::<Vec<_>>()
    );
    assert_eq!(paged, ["Alpha", "Bravo", "Charlie"]);
}
