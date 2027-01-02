use super::*;
use rusqlite::Connection;

fn fresh() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn seed_terminal(conn: &Connection, id: &str, name: &str, device_id: &str, is_active: bool) {
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, is_active) VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![id, name, device_id, is_active as i64],
    )
    .unwrap();
}

#[test]
fn get_terminal_returns_none_for_missing() {
    let conn = fresh();
    let repo = TerminalRepository::new(&conn);
    assert!(repo.get_terminal("nope").unwrap().is_none());
}

#[test]
fn get_terminal_roundtrip() {
    let conn = fresh();
    seed_terminal(&conn, "t-1", "POS-1", "dev-abc", true);
    let repo = TerminalRepository::new(&conn);

    let t = repo.get_terminal("t-1").unwrap().unwrap();
    assert_eq!(t.id, "t-1");
    assert_eq!(t.name, "POS-1");
    assert_eq!(t.device_id, "dev-abc");
    assert!(t.is_active);
}

#[test]
fn get_terminal_inactive() {
    let conn = fresh();
    seed_terminal(&conn, "t-1", "Offline", "dev-xyz", false);
    let repo = TerminalRepository::new(&conn);

    let t = repo.get_terminal("t-1").unwrap().unwrap();
    assert!(!t.is_active);
}

#[test]
fn get_terminal_with_optional_fields() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active, last_seen_at, metadata, created_at, updated_at)
         VALUES ('t-2', 'POS-2', 'dev-2', 's3cret', 1, '2026-01-02T03:04:05Z', '{\"version\":2}', '2025-06-07T08:09:10Z', '2026-03-04T05:06:07Z')",
        [],
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    let t = repo.get_terminal("t-2").unwrap().unwrap();
    assert_eq!(t.terminal_secret.as_deref(), Some("s3cret"));
    assert_eq!(t.metadata.as_deref(), Some("{\"version\":2}"));
    // Each timestamp column projects to its own field: a swapped
    // projection would present created_at as the heartbeat time a
    // staleness check reads, or vice versa.
    assert_eq!(t.last_seen_at.as_deref(), Some("2026-01-02T03:04:05Z"));
    assert_eq!(t.created_at, "2025-06-07T08:09:10Z");
    assert_eq!(t.updated_at, "2026-03-04T05:06:07Z");
}

// ── P3.2/P3.5: the repository is namespace-checked ──────────────────────

/// The wrap must not have widened the module's reach: its own table passes the
/// ownership check, a foreign table through the same handle is refused.
#[test]
fn the_repository_is_scoped_to_its_own_namespace() {
    use kasirmu_core::db::Store;
    use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespaceError, NamespacedStore};

    let conn = fresh();
    let ns = NamespacedStore::new(Store::new(&conn), ModuleId("terminal"), Grants::none());

    ns.own()
        .query(
            "SELECT id FROM terminals WHERE id = ?1",
            rusqlite::params!["t"],
            |row| row.get::<_, String>(0),
        )
        .expect("terminal must be allowed to read its own table");

    let err = ns
        .own()
        .query("SELECT id FROM sales", [], |row| row.get::<_, String>(0))
        .unwrap_err();
    assert!(
        matches!(err, NamespaceError::Foreign { ref table, .. } if table == "sales"),
        "expected Foreign on sales, got {err:?}"
    );
}

/// A blank/padded/control id must refuse, never resolve: mint doors
/// refuse such identities, so a row carrying one is legacy/mirrored
/// material — answering it hands every blank-id caller the same
/// shared terminal identity, secret included. Interior plain space
/// stays exact-matchable for a legacy id that carries one.
#[test]
fn get_terminal_refuses_inexact_identity() {
    let conn = fresh();
    for (id, name, device, secret) in [
        ("", "POS-blank", "dev-blank", Some("shared-secret")),
        (" t-1", "POS-padded", "dev-padded", Some("padded-secret")),
        ("t 1", "POS-legacy", "dev-legacy", None),
    ] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, ?2, ?3, ?4, 1)",
            rusqlite::params![id, name, device, secret],
        )
        .unwrap();
    }
    let repo = TerminalRepository::new(&conn);

    for id in ["", "   ", " t-1", "t-1 ", "t\u{1}1"] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "id"),
            "id {id:?}: expected Validation on id, got {err:?}"
        );
    }
    // Interior-space legacy id still exact-matches.
    assert_eq!(
        repo.get_terminal("t 1").unwrap().unwrap().name,
        "POS-legacy"
    );
}

/// A blank stored secret is no secret: the core register/update doors
/// land a blank `terminal_secret` as NULL, so such a row is
/// legacy/mirrored material, and answering `Some("")` presents the
/// terminal as credentialed with
/// an empty credential any blank presentation matches. Blank means
/// absent (the stored-secret seam shape); a padded real secret is an
/// exact credential and must round-trip verbatim, never trimmed.
#[test]
fn get_terminal_blank_stored_secret_reads_as_absent() {
    let conn = fresh();
    for (id, secret) in [
        ("t-empty", ""),
        ("t-spaces", "   "),
        ("t-tabs", "\t\n"),
        ("t-nbsp", "\u{a0}\u{a0}"),
        ("t-padded", " s3cret "),
        ("t-single", "x"),
    ] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, 'POS', ?2, ?3, 1)",
            rusqlite::params![id, format!("dev-{id}"), secret],
        )
        .unwrap();
    }
    let repo = TerminalRepository::new(&conn);

    for id in ["t-empty", "t-spaces", "t-tabs", "t-nbsp"] {
        assert_eq!(
            repo.get_terminal(id).unwrap().unwrap().terminal_secret,
            None,
            "blank stored secret for {id} must read as absent"
        );
    }
    assert_eq!(
        repo.get_terminal("t-padded")
            .unwrap()
            .unwrap()
            .terminal_secret
            .as_deref(),
        Some(" s3cret "),
        "a padded real secret is exact credential material, kept verbatim"
    );
    assert_eq!(
        repo.get_terminal("t-single")
            .unwrap()
            .unwrap()
            .terminal_secret
            .as_deref(),
        Some("x"),
        "a single-character secret is still credential material, never absent"
    );
}

/// A stored inexact `device_id` must refuse, never resolve: the core
/// mint doors refuse blank/padded/control device identities, so a row
/// carrying one is legacy/mirrored material — answering it by id hands
/// the caller a terminal whose device identity is the shared blank
/// spelling every unprovisioned device presents, secret and active
/// flag included, so a binding check against a blank device id passes
/// for anyone. Interior plain space stays exact-matchable for a
/// legacy hostname-style device id that carries one.
#[test]
fn get_terminal_refuses_stored_inexact_device_id() {
    let conn = fresh();
    for (id, device) in [
        ("t-blank-device", ""),
        ("t-spaces-device", "   "),
        ("t-padded-device", " dev-1"),
        ("t-trailing-device", "dev-2 "),
        ("t-control-device", "dev\u{1}3"),
        ("t-legacy-device", "POS host 1"),
    ] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, 'POS', ?2, 'shared-secret', 1)",
            rusqlite::params![id, device],
        )
        .unwrap();
    }
    let repo = TerminalRepository::new(&conn);

    for id in [
        "t-blank-device",
        "t-spaces-device",
        "t-padded-device",
        "t-trailing-device",
        "t-control-device",
    ] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "device_id"),
            "{id}: expected Validation on device_id, got {err:?}"
        );
    }
    // Interior-space legacy device id still resolves.
    assert_eq!(
        repo.get_terminal("t-legacy-device")
            .unwrap()
            .unwrap()
            .device_id,
        "POS host 1"
    );
}

/// A stored `is_active` outside {0, 1} must refuse, never read as
/// active: every writer lands `i64::from(bool)` and the 20261229
/// CHECK refuses such a row at write, so a 2 / -1 row is
/// tampered/restored material. Reading
/// any nonzero as active presents a terminal the exact-match
/// eligibility gates (`is_active = 1`, e.g. stock-transfer
/// destination) treat as inactive as live — secret included — so
/// the two doors disagree about whether the terminal may act.
#[test]
fn get_terminal_refuses_stored_non_boolean_is_active() {
    let conn = fresh();
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for (id, is_active) in [("t-two", 2_i64), ("t-negative", -1_i64)] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, 'POS', ?2, 'shared-secret', ?3)",
            rusqlite::params![id, format!("dev-{id}"), is_active],
        )
        .unwrap();
    }
    let repo = TerminalRepository::new(&conn);

    for id in ["t-two", "t-negative"] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "is_active"),
            "{id}: expected Validation on is_active, got {err:?}"
        );
    }
    // A non-integer stored form is the same tampered material in a
    // different spelling: it must refuse outright, never be cast to a
    // boolean (`CAST('true' AS INTEGER)` reads inactive and would
    // present the secret for a terminal no writer produced).
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES ('t-text', 'POS', 'dev-t-text', 'shared-secret', 'true')",
        [],
    )
    .unwrap();
    let err = repo.get_terminal("t-text").unwrap_err();
    assert!(
        matches!(err, TerminalError::Namespace(_)) && format!("{err}").contains("is_active"),
        "text is_active must refuse naming the column, got {err:?}"
    );
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
}

/// A refusal must name its reason, not just its field: the message is
/// what an operator (or a log reader) acts on when a legacy/mirrored
/// row is refused, and an empty message leaves a blank-identity or
/// corrupt-flag refusal indistinguishable from a bug in the lookup
/// itself. Each refusal door keeps its specific reason, including
/// the offending stored `is_active` value.
#[test]
fn get_terminal_refusal_messages_name_the_reason() {
    let conn = fresh();
    // Boolean CHECK refuses planting is_active = 2; bypass it to
    // prove the refusal message on a tampered/restored row.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, is_active) VALUES ('t-blank-device', 'POS', '', 1), ('t-two', 'POS', 'dev-two', 2)",
        [],
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    let message_of = |err: TerminalError| match err {
        TerminalError::Validation { message, .. } => message,
        other => panic!("expected Validation, got {other:?}"),
    };
    let id_message = message_of(repo.get_terminal("").unwrap_err());
    assert!(
        id_message.starts_with("terminal ") && id_message.contains("must not be blank"),
        "blank id refusal must name the terminal domain and the reason, got {id_message:?}"
    );
    let device_message = message_of(repo.get_terminal("t-blank-device").unwrap_err());
    assert!(
        device_message.contains("must not be blank"),
        "blank device_id refusal must name the reason, got {device_message:?}"
    );
    let active_message = message_of(repo.get_terminal("t-two").unwrap_err());
    assert!(
        active_message.contains("must be 0 or 1") && active_message.contains("got 2"),
        "non-boolean is_active refusal must name the rule and the stored value, got {active_message:?}"
    );
}

/// A database failure must surface as an error, never as `Ok(None)`:
/// "no such terminal" and "the lookup could not run" demand opposite
/// caller behaviour — a caller treating `None` as safe to provision
/// would mint a fresh terminal identity over a store it merely
/// failed to read.
#[test]
fn get_terminal_surfaces_database_failure() {
    let conn = fresh();
    conn.execute_batch("DROP TABLE terminals;").unwrap();
    let repo = TerminalRepository::new(&conn);

    let err = repo.get_terminal("t-1").unwrap_err();
    assert!(
        matches!(err, TerminalError::Db(_) | TerminalError::Namespace(_)),
        "dropped table must surface as a database/namespace error, got {err:?}"
    );
}

/// The id match is exact, never a pattern or a case variant: this
/// lookup presents the terminal secret, so a spelling that merely
/// pattern-matches a stored id (`%`, `_` for one character, or the
/// ASCII case variant a `LIKE` / `COLLATE NOCASE` comparison would
/// accept) must resolve nothing, while a stored id that itself
/// carries a `%` still exact-matches only itself. The core twin
/// (`Store::get_terminal`) matches with `=` under the column's
/// BINARY collation; this door must not be looser. The id is a bound
/// parameter, never interpolated into the statement: a quote-bearing
/// spelling that would widen an interpolated `WHERE` clause to every
/// row resolves nothing either.
#[test]
fn get_terminal_matches_id_exactly_never_as_pattern() {
    let conn = fresh();
    for (id, name, device, secret) in [
        ("t-1", "POS-1", "dev-1", "secret-one"),
        ("a", "POS-single", "dev-a", "secret-single"),
        ("t%1", "POS-percent", "dev-pct", "secret-percent"),
    ] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, ?2, ?3, ?4, 1)",
            rusqlite::params![id, name, device, secret],
        )
        .unwrap();
    }
    let repo = TerminalRepository::new(&conn);

    for pattern in [
        "%",
        "_",
        "t_1",
        "t%",
        "T-1",
        "A",
        "' OR '1'='1",
        "t-1' OR '1'='1' --",
    ] {
        assert!(
            repo.get_terminal(pattern).unwrap().is_none(),
            "pattern/case-variant id {pattern:?} must resolve no terminal"
        );
    }
    // The literal spellings still resolve, each to its own row only.
    assert_eq!(repo.get_terminal("t-1").unwrap().unwrap().name, "POS-1");
    let percent = repo.get_terminal("t%1").unwrap().unwrap();
    assert_eq!(percent.name, "POS-percent");
    assert_eq!(percent.terminal_secret.as_deref(), Some("secret-percent"));
}

/// A stored inexact name must refuse, never resolve: the core
/// create/update doors refuse a blank, padded, or control-bearing
/// terminal name, so a row carrying one is legacy/mirrored material.
/// The name is how an operator tells registers apart, and this lookup
/// presents the secret alongside it — answering a blank or garbled
/// name hands out a credentialed terminal no report can attribute to
/// a named register. Interior plain space stays allowed: display
/// names such as a numbered counter carry one legitimately.
#[test]
fn get_terminal_refuses_stored_inexact_name() {
    let conn = fresh();
    for (id, name) in [
        ("t-blank-name", ""),
        ("t-spaces-name", "   "),
        ("t-padded-name", " POS-1"),
        ("t-trailing-name", "POS-2 "),
        ("t-control-name", "POS\u{1}3"),
        ("t-legacy-name", "POS 1"),
    ] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, ?2, ?3, ?4, 1)",
            rusqlite::params![id, name, format!("dev-{id}"), "shared-secret"],
        )
        .unwrap();
    }
    let repo = TerminalRepository::new(&conn);

    for id in [
        "t-blank-name",
        "t-spaces-name",
        "t-padded-name",
        "t-trailing-name",
        "t-control-name",
    ] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "name"),
            "{id}: expected Validation on name, got {err:?}"
        );
    }
    // Interior-space display name still resolves.
    assert_eq!(
        repo.get_terminal("t-legacy-name").unwrap().unwrap().name,
        "POS 1"
    );
}

/// Absent and empty are different stored states for the optional
/// projections, and only the secret collapses blank to absent: a NULL
/// `metadata`/`last_seen_at` must read `None` (never `Some("")`, which
/// a caller would try to parse as JSON / a heartbeat time), while a
/// stored empty or whitespace `metadata`/`last_seen_at` is present
/// material presented verbatim — silently reading it as absent would
/// hide a garbled heartbeat behind "never seen" and an empty metadata
/// payload behind "no metadata". The secret keeps its own seam: blank
/// reads absent, NULL reads absent.
#[test]
fn get_terminal_optional_fields_distinguish_absent_from_empty() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active, last_seen_at, metadata)
         VALUES ('t-null', 'POS', 'dev-null', NULL, 1, NULL, NULL),
                ('t-empty', 'POS', 'dev-empty', '', 1, '', ''),
                ('t-blankish', 'POS', 'dev-blankish', 's3cret', 1, '   ', '  ')",
        [],
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    let null = repo.get_terminal("t-null").unwrap().unwrap();
    assert_eq!(null.terminal_secret, None);
    assert_eq!(
        null.last_seen_at, None,
        "NULL last_seen_at is absent, not empty"
    );
    assert_eq!(null.metadata, None, "NULL metadata is absent, not empty");
    assert!(
        !null.created_at.is_empty(),
        "created_at default must project"
    );
    assert!(
        !null.updated_at.is_empty(),
        "updated_at default must project"
    );

    let empty = repo.get_terminal("t-empty").unwrap().unwrap();
    assert_eq!(
        empty.terminal_secret, None,
        "blank secret still reads absent"
    );
    assert_eq!(empty.last_seen_at.as_deref(), Some(""));
    assert_eq!(empty.metadata.as_deref(), Some(""));

    let blankish = repo.get_terminal("t-blankish").unwrap().unwrap();
    assert_eq!(blankish.last_seen_at.as_deref(), Some("   "));
    assert_eq!(blankish.metadata.as_deref(), Some("  "));
}

/// When several refusal doors trip on one row, the first offender in
/// name -> device_id -> is_active order is the one named: an operator
/// repairing a legacy/mirrored row acts on the field the error names,
/// so a reordered check would send them to fix the device identity
/// while the name (or the corrupt flag) is what the door actually
/// judged first. The id argument is judged before the database is
/// touched at all, so a blank id refuses as validation even when the
/// store itself cannot answer.
#[test]
fn get_terminal_refusal_precedence_names_first_offender() {
    let conn = fresh();
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active)
         VALUES ('t-all-bad', '', '', 'shared-secret', 2),
                ('t-device-active-bad', 'POS', ' dev-1', 'shared-secret', 2),
                ('t-name-active-bad', ' POS', 'dev-2', 'shared-secret', 2)",
        [],
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    for (id, field) in [
        ("t-all-bad", "name"),
        ("t-device-active-bad", "device_id"),
        ("t-name-active-bad", "name"),
    ] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field: got, .. } if got == field),
            "{id}: expected first offender {field}, got {err:?}"
        );
    }

    let broken = fresh();
    broken.execute_batch("DROP TABLE terminals;").unwrap();
    let repo = TerminalRepository::new(&broken);
    let err = repo.get_terminal("").unwrap_err();
    assert!(
        matches!(err, TerminalError::Validation { field, .. } if field == "id"),
        "blank id must refuse as validation before the store is read, got {err:?}"
    );
}

/// The embedded manifest is the declaration the runtime grant set is
/// derived from: it must name this module and declare only its own
/// namespace, so the derived foreign-read grants are empty by
/// declaration — not by an emptied or swapped manifest silently
/// dropping a grant a future foreign read would rely on, and never
/// by a manifest that grants another module's data unreviewed.
#[test]
fn embedded_manifest_declares_only_the_terminal_namespace() {
    use kasirmu_core::db::namespaced::Grants;

    let manifest: serde_json::Value = serde_json::from_str(MANIFEST).unwrap();
    // The whole declaration is pinned, not just the grant-bearing
    // fields: permissions and dependencies are governance surface too,
    // and a silent edit there must be a deliberate, reviewed change.
    assert_eq!(
        manifest,
        serde_json::json!({
            "id": "terminal",
            "name": "Terminal",
            "version": "1.0.0",
            "description": "Terminal management module: POS device registration, heartbeat/ping tracking, device configuration.",
            "dependencies": [],
            "permissions": ["terminal:view", "terminal:edit"],
            "capabilities": ["read:terminal", "write:terminal"],
        })
    );
    assert!(
        Grants::from_manifest_json(OWNER, MANIFEST)
            .modules()
            .is_empty(),
        "own-namespace capabilities must derive no foreign grants"
    );

    let conn = fresh();
    let repo = TerminalRepository::new(&conn);
    assert_eq!(repo.ns.owner(), OWNER);
    assert!(repo.ns.grants().modules().is_empty());
}

/// The secret projection is exact for every stored row the door
/// answers, active or not: a deactivated terminal still projects its
/// stored secret alongside `is_active = false` (the core twin
/// projects the full row the same way), so a caller checking a
/// presented credential can tell "deactivated terminal, correct
/// secret" from "unknown or uncredentialed terminal" instead of
/// treating a switched-off register as safe to reprovision. And a
/// symbol-only secret is credential material, not absence: the core
/// create/update doors land any non-blank secret verbatim, so
/// reading one back as `None` would present a credentialed terminal
/// as uncredentialed, where a blank presentation could match.
#[test]
fn get_terminal_projects_secret_exactly_inactive_and_symbol_only() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active)
         VALUES ('t-inactive', 'POS-off', 'dev-off', 'off-secret', 0),
                ('t-symbols', 'POS-sym', 'dev-sym', '!!-??', 1)",
        [],
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    let inactive = repo.get_terminal("t-inactive").unwrap().unwrap();
    assert!(!inactive.is_active);
    assert_eq!(
        inactive.terminal_secret.as_deref(),
        Some("off-secret"),
        "a deactivated terminal still projects its stored secret"
    );
    assert_eq!(
        repo.get_terminal("t-symbols")
            .unwrap()
            .unwrap()
            .terminal_secret
            .as_deref(),
        Some("!!-??"),
        "a symbol-only secret is credential material, kept verbatim"
    );
}

/// A stored value of the wrong SQLite type is tampered/restored
/// material in every projected column, not just `is_active`: a REAL
/// flag, or a BLOB where the writers land TEXT (name, device
/// identity, secret, metadata, timestamps), must refuse outright
/// naming the column, never be cast into a plausible terminal — a
/// cast secret presents a garbled credential as the stored one, and
/// a cast name/device identity attributes the secret to a register
/// no writer produced. Same refusal shape as the text `is_active`
/// pin above.
#[test]
fn get_terminal_refuses_mistyped_stored_columns() {
    let conn = fresh();
    // The boolean CHECK refuses planting is_active = 1.5; bypass it
    // to prove the read door still refuses a tampered/restored row.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    conn.execute_batch(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active)
         VALUES ('t-real-flag', 'POS', 'dev-real', 'shared-secret', 1.5);
         INSERT INTO terminals (id, name, device_id, terminal_secret, is_active)
         VALUES ('t-blob-name', x'504f53', 'dev-blob-name', 'shared-secret', 1);
         INSERT INTO terminals (id, name, device_id, terminal_secret, is_active)
         VALUES ('t-blob-device', 'POS', x'6465762d31', 'shared-secret', 1);
         INSERT INTO terminals (id, name, device_id, terminal_secret, is_active)
         VALUES ('t-blob-secret', 'POS', 'dev-blob-secret', x'733363726574', 1);
         INSERT INTO terminals (id, name, device_id, terminal_secret, is_active, metadata)
         VALUES ('t-blob-metadata', 'POS', 'dev-blob-meta', 'shared-secret', 1, x'7b7d');
         INSERT INTO terminals (id, name, device_id, terminal_secret, is_active, created_at)
         VALUES ('t-blob-created', 'POS', 'dev-blob-created', 'shared-secret', 1, x'32303236');
         INSERT INTO terminals (id, name, device_id, terminal_secret, is_active, last_seen_at)
         VALUES ('t-blob-last-seen', 'POS', 'dev-blob-last-seen', 'shared-secret', 1, x'32303236');
         INSERT INTO terminals (id, name, device_id, terminal_secret, is_active, updated_at)
         VALUES ('t-blob-updated', 'POS', 'dev-blob-updated', 'shared-secret', 1, x'32303236');",
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    for (id, column) in [
        ("t-real-flag", "is_active"),
        ("t-blob-name", "name"),
        ("t-blob-device", "device_id"),
        ("t-blob-secret", "terminal_secret"),
        ("t-blob-metadata", "metadata"),
        ("t-blob-created", "created_at"),
        // The heartbeat and updated projections refuse the same way:
        // swallowing a mistyped heartbeat as absent would present a
        // garbled last-seen as "never seen", and defaulting a mistyped
        // updated_at would present an empty stamp as the row's age.
        ("t-blob-last-seen", "last_seen_at"),
        ("t-blob-updated", "updated_at"),
    ] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Namespace(_) | TerminalError::Db(_))
                && format!("{err}").contains(column),
            "{id}: mistyped {column} must refuse naming the column, got {err:?}"
        );
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
}

/// A NULL in a required column is tampered/restored material, never
/// a default: every writer lands name/device identity, an exact
/// boolean flag, and both stamps, and the schema declares them NOT
/// NULL, so a NULL here means the row (or the schema carrying it)
/// was rebuilt outside the writers. Defaulting one would present
/// the secret beside an empty name/device identity the stored-
/// identity refusals exist to withhold, an inactive flag no writer
/// chose, or empty stamps a staleness check reads as epoch. The
/// optional columns keep their own seam: NULL secret/last-seen/
/// metadata still read absent on the same rebuilt schema.
#[test]
fn get_terminal_refuses_null_required_columns() {
    let conn = fresh();
    // Rebuild the table without its NOT NULL declarations, the
    // tampered/restored shape that can carry a NULL required value.
    conn.execute_batch(
        "DROP TABLE terminals;
         CREATE TABLE terminals (
             id TEXT PRIMARY KEY, name TEXT, device_id TEXT,
             terminal_secret TEXT, is_active INTEGER,
             last_seen_at TEXT, metadata TEXT,
             created_at TEXT, updated_at TEXT
         );
         INSERT INTO terminals VALUES
             ('t-null-name', NULL, 'dev-a', 'shared-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-null-device', 'POS', NULL, 'shared-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-null-active', 'POS', 'dev-c', 'shared-secret', NULL, NULL, NULL, 'c', 'u'),
             ('t-null-created', 'POS', 'dev-d', 'shared-secret', 1, NULL, NULL, NULL, 'u'),
             ('t-null-updated', 'POS', 'dev-e', 'shared-secret', 1, NULL, NULL, 'c', NULL),
             ('t-null-optional', 'POS', 'dev-f', NULL, 1, NULL, NULL, 'c', 'u');",
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    for (id, column) in [
        ("t-null-name", "name"),
        ("t-null-device", "device_id"),
        ("t-null-active", "is_active"),
        ("t-null-created", "created_at"),
        ("t-null-updated", "updated_at"),
    ] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Namespace(_) | TerminalError::Db(_))
                && format!("{err}").contains(column),
            "{id}: NULL {column} must refuse naming the column, got {err:?}"
        );
    }

    let optional = repo.get_terminal("t-null-optional").unwrap().unwrap();
    assert_eq!(optional.terminal_secret, None);
    assert_eq!(optional.last_seen_at, None);
    assert_eq!(optional.metadata, None);
    assert!(optional.is_active);
}

/// Two rows carrying one id is an ambiguous identity, never a
/// first-row-wins lookup: the schema declares `id` the primary key,
/// so duplicates mean the table was rebuilt/restored outside the
/// writers, and the rows can disagree on exactly the fields a caller
/// trusts — one active with one secret, its twin deactivated with
/// another. Picking whichever row the scan returns first would
/// present a deactivated register as active (secret included) or
/// withhold a live one, nondeterministically. Identical duplicates
/// refuse too: the identity is ambiguous even when today's rows
/// happen to agree. A single row on the same rebuilt schema still
/// resolves, so the refusal is the multiplicity, not the schema.
#[test]
fn get_terminal_refuses_duplicate_id_rows() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE terminals;
         CREATE TABLE terminals (
             id TEXT, name TEXT, device_id TEXT,
             terminal_secret TEXT, is_active INTEGER,
             last_seen_at TEXT, metadata TEXT,
             created_at TEXT, updated_at TEXT
         );
         INSERT INTO terminals VALUES
             ('t-dup', 'POS', 'dev-a', 'live-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-dup', 'POS', 'dev-b', 'dead-secret', 0, NULL, NULL, 'c', 'u'),
             ('t-same', 'POS', 'dev-c', 'same-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-same', 'POS', 'dev-c', 'same-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-single', 'POS', 'dev-d', 'only-secret', 1, NULL, NULL, 'c', 'u');",
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    for id in ["t-dup", "t-same"] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "id"),
            "{id}: duplicate id rows must refuse as ambiguous identity, got {err:?}"
        );
    }

    let single = repo.get_terminal("t-single").unwrap().unwrap();
    assert!(single.is_active);
    assert_eq!(single.terminal_secret.as_deref(), Some("only-secret"));
}

/// The exact-id match must not depend on the column collation a
/// rebuilt/restored table happens to declare: under `COLLATE NOCASE`
/// a case-variant spelling would otherwise resolve the row (secret
/// included), and under `COLLATE RTRIM` a trailing-space stored id
/// would resolve for the unpadded spelling — both spellings the
/// exact-match pin above says resolve nothing, and the padded row is
/// material the mint doors refuse. The exact spelling still resolves
/// on the same rebuilt schema, so the refusal is the spelling, not
/// the schema.
#[test]
fn get_terminal_exact_match_ignores_column_collation() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE terminals;
         CREATE TABLE terminals (
             id TEXT COLLATE NOCASE, name TEXT, device_id TEXT,
             terminal_secret TEXT, is_active INTEGER,
             last_seen_at TEXT, metadata TEXT,
             created_at TEXT, updated_at TEXT
         );
         INSERT INTO terminals VALUES
             ('t-1', 'POS', 'dev-a', 'case-secret', 1, NULL, NULL, 'c', 'u');",
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    assert!(
        repo.get_terminal("T-1").unwrap().is_none(),
        "case-variant id must resolve nothing even under COLLATE NOCASE"
    );
    let exact = repo.get_terminal("t-1").unwrap().unwrap();
    assert_eq!(exact.terminal_secret.as_deref(), Some("case-secret"));

    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE terminals;
         CREATE TABLE terminals (
             id TEXT COLLATE RTRIM, name TEXT, device_id TEXT,
             terminal_secret TEXT, is_active INTEGER,
             last_seen_at TEXT, metadata TEXT,
             created_at TEXT, updated_at TEXT
         );
         INSERT INTO terminals VALUES
             ('t-2 ', 'POS', 'dev-b', 'padded-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-3', 'POS', 'dev-c', 'exact-secret', 1, NULL, NULL, 'c', 'u');",
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    assert!(
        repo.get_terminal("t-2").unwrap().is_none(),
        "unpadded spelling must not resolve a trailing-space stored id under COLLATE RTRIM"
    );
    let exact = repo.get_terminal("t-3").unwrap().unwrap();
    assert_eq!(exact.terminal_secret.as_deref(), Some("exact-secret"));
}

/// The exact-id match must not loosen through column affinity
/// either, the twin of the collation pin above: a rebuilt/restored
/// table declaring `id NUMERIC` stores a minted `00123` as the
/// integer 123, after which BOTH spellings match the row in SQL —
/// `COLLATE BINARY` pins the comparison, not the affinity that
/// converted the stored value or the bound spelling. What withholds
/// the secret is the projection refusing a non-TEXT stored id
/// naming the column; casting or stringifying the id projection
/// would present the credential to the `123` spelling, a terminal
/// the row never named. A text id on the same rebuilt schema still
/// resolves, so the refusal is the stored type, not the schema. A
/// no-affinity column storing the integer 123 resolves for no text
/// spelling at all.
#[test]
fn get_terminal_exact_match_ignores_column_affinity() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE terminals;
         CREATE TABLE terminals (
             id NUMERIC, name TEXT, device_id TEXT,
             terminal_secret TEXT, is_active INTEGER,
             last_seen_at TEXT, metadata TEXT,
             created_at TEXT, updated_at TEXT
         );
         INSERT INTO terminals VALUES
             ('00123', 'POS', 'dev-a', 'numeric-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-9', 'POS', 'dev-b', 'text-secret', 1, NULL, NULL, 'c', 'u');",
    )
    .unwrap();
    // Setup proof, so the pin cannot pass vacuously: affinity really
    // converted the minted spelling to an integer at rest.
    let stored_type: String = conn
        .query_row(
            "SELECT typeof(id) FROM terminals WHERE device_id = 'dev-a'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored_type, "integer");
    let repo = TerminalRepository::new(&conn);

    for spelling in ["123", "00123"] {
        let err = repo.get_terminal(spelling).unwrap_err();
        assert!(
            matches!(err, TerminalError::Namespace(_) | TerminalError::Db(_))
                && format!("{err}").contains("id"),
            "{spelling}: numeric-stored id must refuse naming the column, got {err:?}"
        );
    }
    let exact = repo.get_terminal("t-9").unwrap().unwrap();
    assert_eq!(exact.terminal_secret.as_deref(), Some("text-secret"));

    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE terminals;
         CREATE TABLE terminals (
             id, name TEXT, device_id TEXT,
             terminal_secret TEXT, is_active INTEGER,
             last_seen_at TEXT, metadata TEXT,
             created_at TEXT, updated_at TEXT
         );
         INSERT INTO terminals VALUES
             (123, 'POS', 'dev-a', 'integer-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-9', 'POS', 'dev-b', 'text-secret', 1, NULL, NULL, 'c', 'u');",
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    assert!(
        repo.get_terminal("123").unwrap().is_none(),
        "an integer-stored id must resolve for no text spelling"
    );
    let exact = repo.get_terminal("t-9").unwrap().unwrap();
    assert_eq!(exact.terminal_secret.as_deref(), Some("text-secret"));
}

/// An invisible-only identity is a blank identity in another
/// spelling: format characters (zero-width space, BOM, word joiner)
/// are neither Unicode whitespace nor control, so they survive the
/// exact-identity seam, yet a caller presenting one presents nothing
/// visible — resolving a stored row keyed by them hands the shared
/// blank identity, secret included, to whoever sends the invisible
/// spelling, exactly what the blank refusal above withholds. The
/// loyalty balance doors refuse this spelling via the foundation
/// `is_blank_identity` seam; this door must not be looser. Stored
/// name/device identities made only of invisible characters refuse
/// the same way, an invisible-only stored secret reads absent like
/// a blank one, and a spelling with any visible character stays a
/// real identity that exact-matches verbatim.
#[test]
fn get_terminal_refuses_invisible_only_identity() {
    let conn = fresh();
    for (id, name, device, secret) in [
        ("\u{200b}", "POS-invisible-id", "dev-a", "shared-secret"),
        ("t-invisible-name", "\u{feff}", "dev-b", "shared-secret"),
        (
            "t-invisible-device",
            "POS",
            "\u{2060}\u{200d}",
            "shared-secret",
        ),
        ("t-invisible-secret", "POS", "dev-d", "\u{200b} \u{feff}"),
        ("t\u{200b}1", "POS-visible", "dev-e", "visible-secret"),
    ] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, ?2, ?3, ?4, 1)",
            rusqlite::params![id, name, device, secret],
        )
        .unwrap();
    }
    let repo = TerminalRepository::new(&conn);

    for id in ["\u{200b}", "\u{feff}", " \u{200b}"] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "id"),
            "invisible-only id {id:?}: expected Validation on id, got {err:?}"
        );
    }
    for (id, field) in [
        ("t-invisible-name", "name"),
        ("t-invisible-device", "device_id"),
    ] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field: got, .. } if got == field),
            "{id}: expected Validation on {field}, got {err:?}"
        );
    }

    let no_secret = repo.get_terminal("t-invisible-secret").unwrap().unwrap();
    assert_eq!(
        no_secret.terminal_secret, None,
        "an invisible-only stored secret is no credential, reads absent"
    );
    assert!(no_secret.is_active);

    // Any visible character makes it a real identity again, matched
    // byte-exactly as spelled.
    let visible = repo.get_terminal("t\u{200b}1").unwrap().unwrap();
    assert_eq!(visible.name, "POS-visible");
    assert_eq!(visible.terminal_secret.as_deref(), Some("visible-secret"));
}

/// Bidirectional and format-control characters render as nothing
/// too: bidi marks, embeddings, overrides and isolates
/// (U+200E/U+200F, U+202A..U+202E, U+2066..U+2069), Mongolian free
/// variation selectors (U+180B..U+180D, U+180F), shorthand format
/// controls (U+1BCA0..U+1BCA3) and musical format controls
/// (U+1D173..U+1D17A) are neither whitespace nor control, so they
/// survive the exact-identity seam and the foundation blank set.
/// The loyalty balance doors widened their renders-as-nothing
/// supplement to name them (a64f54e99); this door kept the narrower
/// set, so a terminal keyed by a bidi-only id resolved — secret
/// included — to whoever presented the invisible spelling, a
/// stored bidi-only name/device projected the same shared blank
/// identity, and a format-control-only stored secret read as a
/// present credential any blank presentation could match. Any
/// visible character stays a real identity, matched byte-exactly.
#[test]
fn get_terminal_refuses_bidi_and_format_control_only_identity() {
    let conn = fresh();
    for (id, name, device, secret) in [
        ("\u{202e}", "POS-bidi-id", "dev-a", "shared-secret"),
        ("t-bidi-name", "\u{200e}\u{2066}", "dev-b", "shared-secret"),
        ("t-bidi-device", "POS", "\u{2069}\u{202a}", "shared-secret"),
        (
            "t-format-secret",
            "POS",
            "dev-d",
            "\u{1bca0}\u{1d173}\u{180b}",
        ),
        ("t\u{202e}1", "POS-visible", "dev-e", "visible-secret"),
    ] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, ?2, ?3, ?4, 1)",
            rusqlite::params![id, name, device, secret],
        )
        .unwrap();
    }
    let repo = TerminalRepository::new(&conn);

    for id in [
        "\u{202e}",
        "\u{200f}",
        "\u{202a}",
        "\u{2067}",
        "\u{180d}",
        "\u{180f}",
        "\u{1bca3}",
        "\u{1d17a}",
    ] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "id"),
            "bidi/format-control-only id {id:?}: expected Validation on id, got {err:?}"
        );
    }
    for (id, field) in [("t-bidi-name", "name"), ("t-bidi-device", "device_id")] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field: got, .. } if got == field),
            "{id}: expected Validation on {field}, got {err:?}"
        );
    }

    let no_secret = repo.get_terminal("t-format-secret").unwrap().unwrap();
    assert_eq!(
        no_secret.terminal_secret, None,
        "a format-control-only stored secret is no credential, reads absent"
    );
    assert!(no_secret.is_active);

    // Any visible character makes it a real identity again, matched
    // byte-exactly as spelled.
    let visible = repo.get_terminal("t\u{202e}1").unwrap().unwrap();
    assert_eq!(visible.name, "POS-visible");
    assert_eq!(visible.terminal_secret.as_deref(), Some("visible-secret"));
}

/// A refusal must never disclose the stored secret: this lookup
/// withholds the credential on every refusal door, but an error
/// that embedded the row (or the secret) for operator context
/// would hand it straight back through any log line that prints
/// the error — the leak the redacting `Terminal` Debug impl
/// (MSL-9) exists to prevent on the success path. Each door names
/// its field or column and nothing more, in Display and Debug
/// alike. The healthy row proves the secret really is stored, so
/// the absence assertions cannot pass vacuously.
#[test]
fn get_terminal_refusals_never_disclose_the_stored_secret() {
    const SECRET: &str = "do-not-leak-this-secret";

    let assert_no_secret = |err: &TerminalError, door: &str| {
        assert!(
            !format!("{err}").contains(SECRET),
            "{door}: refusal Display must not carry the stored secret, got {err}"
        );
        assert!(
            !format!("{err:?}").contains(SECRET),
            "{door}: refusal Debug must not carry the stored secret, got {err:?}"
        );
    };

    let conn = fresh();
    // The boolean CHECK refuses planting is_active = 2; bypass it
    // to prove the corrupt-flag door on a tampered/restored row.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for (id, name, device, is_active) in [
        ("t-healthy", "POS", "dev-healthy", 1_i64),
        ("t-blank-name", "", "dev-a", 1),
        ("t-blank-device", "POS", "", 1),
        ("t-two", "POS", "dev-c", 2),
    ] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![id, name, device, SECRET, is_active],
        )
        .unwrap();
    }
    // A mistyped (BLOB) secret refuses naming the column; the
    // refusal must not echo the blob's bytes back either.
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES ('t-blob-secret', 'POS', 'dev-d', CAST(?1 AS BLOB), 1)",
        rusqlite::params![SECRET],
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    // Setup proof: the secret is stored and projects on the
    // healthy row, so its absence from refusals is meaningful.
    assert_eq!(
        repo.get_terminal("t-healthy")
            .unwrap()
            .unwrap()
            .terminal_secret
            .as_deref(),
        Some(SECRET)
    );

    for (id, field) in [
        ("t-blank-name", "name"),
        ("t-blank-device", "device_id"),
        ("t-two", "is_active"),
    ] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field: got, .. } if got == field),
            "{id}: expected Validation on {field}, got {err:?}"
        );
        assert_no_secret(&err, id);
    }

    let err = repo.get_terminal("t-blob-secret").unwrap_err();
    assert!(
        matches!(err, TerminalError::Namespace(_) | TerminalError::Db(_)),
        "mistyped secret must refuse, got {err:?}"
    );
    assert_no_secret(&err, "t-blob-secret");

    // The duplicate-identity door refuses two rows that can
    // disagree on the secret; naming the ambiguity must not name
    // either row's credential.
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE terminals;
         CREATE TABLE terminals (
             id TEXT, name TEXT, device_id TEXT,
             terminal_secret TEXT, is_active INTEGER,
             last_seen_at TEXT, metadata TEXT,
             created_at TEXT, updated_at TEXT
         );",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO terminals VALUES
             ('t-dup', 'POS', 'dev-a', ?1, 1, NULL, NULL, 'c', 'u'),
             ('t-dup', 'POS', 'dev-b', ?1, 0, NULL, NULL, 'c', 'u')",
        rusqlite::params![SECRET],
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);
    let err = repo.get_terminal("t-dup").unwrap_err();
    assert!(
        matches!(err, TerminalError::Validation { field, .. } if field == "id"),
        "duplicate id rows must refuse as ambiguous identity, got {err:?}"
    );
    assert_no_secret(&err, "t-dup");
}

/// `device_id` is UNIQUE in the schema and is the identity a physical
/// device presents to bind to a terminal row, so two rows carrying
/// the same exact `device_id` are rebuilt/restored material whose
/// device binding is ambiguous: the rows can disagree on the secret
/// and active flag, and a device presenting that id matches both.
/// Answering either row by id would present a secret and active flag
/// for a device identity two registers claim — a deactivated
/// register's device could bind through the live row, or the live
/// device through the dead one. Both rows refuse, naming
/// `device_id` and neither secret. The ambiguity is exact-match
/// only: a case-variant `device_id` is a distinct identity under the
/// schema's BINARY unique index and still resolves, as does a
/// singly-claimed device on the same rebuilt schema.
#[test]
fn get_terminal_refuses_duplicate_device_id_rows() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE terminals;
         CREATE TABLE terminals (
             id TEXT, name TEXT, device_id TEXT,
             terminal_secret TEXT, is_active INTEGER,
             last_seen_at TEXT, metadata TEXT,
             created_at TEXT, updated_at TEXT
         );
         INSERT INTO terminals VALUES
             ('t-live', 'POS', 'dev-shared', 'live-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-dead', 'POS', 'dev-shared', 'dead-secret', 0, NULL, NULL, 'c', 'u'),
             ('t-case', 'POS', 'DEV-SHARED', 'case-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-single', 'POS', 'dev-only', 'only-secret', 1, NULL, NULL, 'c', 'u');",
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    for id in ["t-live", "t-dead"] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "device_id"),
            "{id}: duplicate device_id rows must refuse as ambiguous binding, got {err:?}"
        );
        assert!(
            !format!("{err} {err:?}").contains("live-secret")
                && !format!("{err} {err:?}").contains("dead-secret"),
            "{id}: refusal must not disclose either secret, got {err:?}"
        );
    }

    let case = repo.get_terminal("t-case").unwrap().unwrap();
    assert_eq!(case.terminal_secret.as_deref(), Some("case-secret"));
    let single = repo.get_terminal("t-single").unwrap().unwrap();
    assert_eq!(single.terminal_secret.as_deref(), Some("only-secret"));
}

/// A lookup is a read, never a heartbeat: `get_terminal` must not
/// refresh `last_seen_at`/`updated_at`, rewrite the secret or active
/// flag, or delete/quarantine a row it refuses. The heartbeat stamp
/// is how staleness checks tell a live register from a dead one, so
/// a read door that touched it would keep a decommissioned terminal
/// looking alive to every caller that merely inspected it — and a
/// refusal that mutated the offending row would destroy the very
/// legacy/mirrored material an operator needs to repair. Success,
/// miss, and both refusal shapes (inexact argument, stored inexact
/// device identity) all leave every row byte-identical and the
/// connection's change counter unmoved.
#[test]
fn get_terminal_lookup_mutates_nothing() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active, last_seen_at, metadata, created_at, updated_at)
         VALUES ('t-live', 'POS-live', 'dev-live', 'live-secret', 1, '2026-01-02T03:04:05Z', '{\"version\":2}', '2025-06-07T08:09:10Z', '2026-03-04T05:06:07Z'),
                ('t-bad-device', 'POS-bad', '', 'bad-secret', 0, NULL, NULL, '2025-01-01T00:00:00Z', '2025-01-01T00:00:00Z');",
    )
    .unwrap();

    type Row = (
        String,
        String,
        String,
        Option<String>,
        i64,
        Option<String>,
        Option<String>,
        String,
        String,
    );
    let snapshot = |conn: &Connection| -> Vec<Row> {
        let mut stmt = conn
            .prepare(
                "SELECT id, name, device_id, terminal_secret, is_active,
                        last_seen_at, metadata, created_at, updated_at
                 FROM terminals ORDER BY id",
            )
            .unwrap();
        stmt.query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
                row.get(7)?,
                row.get(8)?,
            ))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
    };

    let before = snapshot(&conn);
    let changes_before = conn.total_changes();
    let repo = TerminalRepository::new(&conn);

    let live = repo.get_terminal("t-live").unwrap().unwrap();
    assert_eq!(live.last_seen_at.as_deref(), Some("2026-01-02T03:04:05Z"));
    assert!(repo.get_terminal("t-missing").unwrap().is_none());
    assert!(matches!(
        repo.get_terminal(""),
        Err(TerminalError::Validation { field, .. }) if field == "id"
    ));
    assert!(matches!(
        repo.get_terminal("t-bad-device"),
        Err(TerminalError::Validation { field, .. }) if field == "device_id"
    ));

    assert_eq!(
        snapshot(&conn),
        before,
        "a lookup must leave every stored row byte-identical"
    );
    assert_eq!(
        conn.total_changes(),
        changes_before,
        "a lookup must issue no INSERT/UPDATE/DELETE on the connection"
    );
}

/// The remaining renders-as-nothing spellings are blank identities
/// too, the twin of the loyalty balance doors: braille blank, Hangul
/// fillers, combining grapheme joiner, Arabic letter mark, Mongolian
/// vowel separator, invisible operators, deprecated format controls,
/// Khmer inherent vowels, interlinear annotation anchors, variation
/// selectors and tag characters are neither whitespace nor control,
/// so they survive both the exact-identity seam and the foundation
/// blank set. A terminal id, stored name, or stored device identity
/// built only from them presents nothing visible, yet resolving it
/// hands the shared blank identity — secret and active flag
/// included — to whoever sends the invisible spelling, and a secret
/// built only from them is no credential. Any visible character
/// alongside them stays a real, byte-exact identity.
#[test]
fn get_terminal_refuses_remaining_renders_as_nothing_identity() {
    let conn = fresh();
    let invisible_ids = [
        "\u{034f}",
        "\u{061c}",
        "\u{115f}",
        "\u{1160}",
        "\u{17b4}",
        "\u{17b5}",
        "\u{180e}",
        "\u{2061}",
        "\u{2064}",
        "\u{206a}",
        "\u{206f}",
        "\u{2800}",
        "\u{3164}",
        "\u{fe00}",
        "\u{fe0f}",
        "\u{ffa0}",
        "\u{fff9}",
        "\u{fffb}",
        "\u{e0001}",
        "\u{e0020}",
        "\u{e007f}",
        "\u{e0100}",
        "\u{e01ef}",
    ];
    for (index, id) in invisible_ids.iter().enumerate() {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, 'POS', ?2, 'shared-secret', 1)",
            rusqlite::params![id, format!("dev-invisible-{index}")],
        )
        .unwrap();
    }
    conn.execute_batch(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES
             ('t-invisible-name', '\u{2800}', 'dev-name', 'shared-secret', 1),
             ('t-invisible-device', 'POS', '\u{fe0f}', 'shared-secret', 1),
             ('t-invisible-secret', 'POS', 'dev-secret', '\u{2800}\u{fe0f}', 1),
             ('t\u{2800}1', 'POS-visible', 'dev-visible', 'visible-secret', 1),
             ('t-visible-secret', 'POS', 'dev-visible-secret', 's\u{2800}', 1);",
    )
    .unwrap();
    let repo = TerminalRepository::new(&conn);

    for id in invisible_ids {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "id"),
            "renders-as-nothing id {id:?}: expected Validation on id, got {err:?}"
        );
        assert!(
            !format!("{err} {err:?}").contains("shared-secret"),
            "refusal must not disclose the stored secret, got {err:?}"
        );
    }
    for (id, field) in [
        ("t-invisible-name", "name"),
        ("t-invisible-device", "device_id"),
    ] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field: got, .. } if got == field),
            "{id}: expected Validation on {field}, got {err:?}"
        );
    }

    let no_secret = repo.get_terminal("t-invisible-secret").unwrap().unwrap();
    assert_eq!(
        no_secret.terminal_secret, None,
        "a renders-as-nothing stored secret is no credential, reads absent"
    );
    assert!(no_secret.is_active);

    // Any visible character makes it a real identity again, matched
    // byte-exactly as spelled, and a visible secret carrying an
    // invisible character is exact credential material.
    let visible = repo.get_terminal("t\u{2800}1").unwrap().unwrap();
    assert_eq!(visible.name, "POS-visible");
    assert_eq!(visible.terminal_secret.as_deref(), Some("visible-secret"));
    assert_eq!(
        repo.get_terminal("t-visible-secret")
            .unwrap()
            .unwrap()
            .terminal_secret
            .as_deref(),
        Some("s\u{2800}")
    );
}

/// A locked database is an error, never absence: `Ok(None)` means "no
/// such terminal", and a caller that reads absence as licence to
/// provision would mint a fresh terminal identity over a register
/// that exists merely because another terminal holds the write lock
/// (heartbeat, registration) at lookup time. The dropped-table pin
/// covers a gone table; a contended lock is the everyday fault with
/// concurrent terminals and arrives through a different SQLite
/// result (locked/busy, at prepare or step), for a missing id just
/// as much as an existing one — the existence check before minting
/// is exactly the lookup that must not answer `None` under lock.
/// The failed lookups must also consume nothing: once the writer
/// rolls back, replaying the same lookups resolves the exact
/// original row (secret included) and the missing id is absent
/// again, unchanged on replay.
#[test]
fn get_terminal_locked_database_errors_never_reports_absence_and_replay_recovers() {
    // Shared-cache in-memory database so a second connection
    // contends for the same table; the name is process-unique so
    // parallel test processes never share it (shared cache is
    // per-process anyway).
    let uri = format!(
        "file:terminal-locked-{}?mode=memory&cache=shared",
        std::process::id()
    );
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
        | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
        | rusqlite::OpenFlags::SQLITE_OPEN_URI;
    let mut writer = Connection::open_with_flags(&uri, flags).unwrap();
    kasirmu_core::migrations::run(&mut writer).unwrap();
    writer
        .execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active)
             VALUES ('t-locked', 'POS-locked', 'dev-locked', 'locked-secret', 1)",
            [],
        )
        .unwrap();

    let reader = Connection::open_with_flags(&uri, flags).unwrap();
    reader.pragma_update(None, "busy_timeout", "0").unwrap();
    let repo = TerminalRepository::new(&reader);
    assert_eq!(
        repo.get_terminal("t-locked")
            .unwrap()
            .unwrap()
            .terminal_secret
            .as_deref(),
        Some("locked-secret")
    );
    assert!(repo.get_terminal("t-new").unwrap().is_none());

    // Another terminal mid-write on the terminals table.
    writer.execute_batch("BEGIN EXCLUSIVE").unwrap();
    writer
        .execute(
            "UPDATE terminals SET name = 'POS-renamed' WHERE id = 't-locked'",
            [],
        )
        .unwrap();

    for id in ["t-locked", "t-new"] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Db(_) | TerminalError::Namespace(_))
                && format!("{err}").contains("locked"),
            "{id}: a locked terminals table must error as locked, never report absence, got {err:?}"
        );
        assert!(
            !format!("{err} {err:?}").contains("locked-secret"),
            "{id}: locked refusal must not disclose the stored secret, got {err:?}"
        );
    }

    // The writer aborts; replaying the identical lookups recovers
    // the exact original row — the failed attempts consumed
    // nothing and the aborted rename never landed.
    writer.execute_batch("ROLLBACK").unwrap();
    for _ in 0..2 {
        let terminal = repo.get_terminal("t-locked").unwrap().unwrap();
        assert_eq!(terminal.name, "POS-locked");
        assert_eq!(terminal.device_id, "dev-locked");
        assert!(terminal.is_active);
        assert_eq!(terminal.terminal_secret.as_deref(), Some("locked-secret"));
        assert!(repo.get_terminal("t-new").unwrap().is_none());
    }
}

/// The duplicate-`device_id` claimant check is exact-match, never
/// loosened by the column collation a rebuilt/restored table
/// declares: under `COLLATE NOCASE` on `device_id`, a case-variant
/// device identity is still a distinct identity (the schema's BINARY
/// unique index admits both spellings), so counting it as a second
/// claimant would refuse a singly-claimed register — secret withheld,
/// device unable to bind — for a collision that does not exist.
/// Exact duplicates on the same rebuilt schema still refuse, so the
/// refusal is the multiplicity, not the schema. Twin of the id-match
/// collation pin above, for the second query this door runs.
#[test]
fn get_terminal_device_claimant_match_ignores_column_collation() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE terminals;
         CREATE TABLE terminals (
             id TEXT, name TEXT, device_id TEXT COLLATE NOCASE,
             terminal_secret TEXT, is_active INTEGER,
             last_seen_at TEXT, metadata TEXT,
             created_at TEXT, updated_at TEXT
         );
         INSERT INTO terminals VALUES
             ('t-live', 'POS', 'dev-shared', 'live-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-dead', 'POS', 'dev-shared', 'dead-secret', 0, NULL, NULL, 'c', 'u'),
             ('t-case', 'POS', 'DEV-SHARED', 'case-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-single', 'POS', 'dev-only', 'only-secret', 1, NULL, NULL, 'c', 'u');",
    )
    .unwrap();
    // Setup proof, so the pin cannot pass vacuously: the declared
    // collation really does merge the case-variant spelling into the
    // exact-duplicate pair when a comparison lets it.
    let merged: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM terminals WHERE device_id = 'DEV-SHARED'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(merged, 3, "declared NOCASE collation must merge spellings");
    let repo = TerminalRepository::new(&conn);

    let case = repo.get_terminal("t-case").unwrap().unwrap();
    assert_eq!(case.device_id, "DEV-SHARED");
    assert!(case.is_active);
    assert_eq!(
        case.terminal_secret.as_deref(),
        Some("case-secret"),
        "a case-variant device_id is a distinct identity, not a second claimant"
    );

    for id in ["t-live", "t-dead"] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "device_id"),
            "{id}: exact duplicate device_id rows must still refuse, got {err:?}"
        );
        assert!(
            !format!("{err} {err:?}").contains("live-secret")
                && !format!("{err} {err:?}").contains("dead-secret")
                && !format!("{err} {err:?}").contains("case-secret"),
            "{id}: refusal must not disclose any secret, got {err:?}"
        );
    }

    let single = repo.get_terminal("t-single").unwrap().unwrap();
    assert_eq!(single.terminal_secret.as_deref(), Some("only-secret"));
}

/// A second claimant stored under a different SQLite type still
/// claims the device: text equality never matches a BLOB twin
/// carrying the same device bytes, nor an integer/real twin whose
/// cast spelling is the device identity, so a claimant check that
/// only compares text presents the secret for a device two rows
/// claim — the duplicate-`device_id` refusal above, bypassed by
/// storage type alone. Rebuilt/restored tables are exactly where
/// the UNIQUE declaration that would have prevented the twin is
/// gone and a no-affinity `device_id` column can hold the variant.
/// A type-variant row claiming a different device is no claimant,
/// and a singly-claimed register on the same schema still resolves.
#[test]
fn get_terminal_refuses_type_variant_device_claimants() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE terminals;
         CREATE TABLE terminals (
             id TEXT, name TEXT, device_id,
             terminal_secret TEXT, is_active INTEGER,
             last_seen_at TEXT, metadata TEXT,
             created_at TEXT, updated_at TEXT
         );
         INSERT INTO terminals VALUES
             ('t-blob-main', 'POS', 'dev-blob', 'blob-live-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-blob-twin', 'POS', x'6465762d626c6f62', 'blob-dead-secret', 0, NULL, NULL, 'c', 'u'),
             ('t-num-main', 'POS', '12345', 'num-live-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-num-twin', 'POS', 12345, 'num-dead-secret', 0, NULL, NULL, 'c', 'u'),
             ('t-real-main', 'POS', '678.0', 'real-live-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-real-twin', 'POS', 678.0, 'real-dead-secret', 0, NULL, NULL, 'c', 'u'),
             ('t-single', 'POS', 'dev-only', 'only-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-decoy-blob', 'POS', x'6465762d6f74686572', 'decoy-secret', 1, NULL, NULL, 'c', 'u'),
             ('t-decoy-num', 'POS', 99999, 'decoy-secret', 1, NULL, NULL, 'c', 'u');",
    )
    .unwrap();
    // Setup proof, so the test cannot pass vacuously: the twins
    // really are stored under other types, and plain text equality
    // really does miss every one of them.
    for (id, stored_type) in [
        ("t-blob-twin", "blob"),
        ("t-num-twin", "integer"),
        ("t-real-twin", "real"),
    ] {
        let got: String = conn
            .query_row(
                "SELECT typeof(device_id) FROM terminals WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(got, stored_type, "{id} must be stored as {stored_type}");
    }
    let repo = TerminalRepository::new(&conn);

    for (id, secrets) in [
        ("t-blob-main", ["blob-live-secret", "blob-dead-secret"]),
        ("t-num-main", ["num-live-secret", "num-dead-secret"]),
        ("t-real-main", ["real-live-secret", "real-dead-secret"]),
    ] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "device_id"),
            "{id}: a type-variant second claimant must refuse as ambiguous binding, got {err:?}"
        );
        for secret in secrets {
            assert!(
                !format!("{err} {err:?}").contains(secret),
                "{id}: refusal must not disclose {secret}, got {err:?}"
            );
        }
    }

    let single = repo.get_terminal("t-single").unwrap().unwrap();
    assert_eq!(single.terminal_secret.as_deref(), Some("only-secret"));
}

/// A second row claiming the same terminal id under a different
/// SQLite type still makes the identity ambiguous: the duplicate-id
/// refusal above only sees rows the text equality returns, so a BLOB
/// twin carrying the id bytes, or an integer/real twin whose cast
/// spelling is the id, sat beside the text row unseen and the lookup
/// presented that row — secret and active flag included — while its
/// twin could be the deactivated register carrying another secret.
/// The device-claimant check already names these type-variant
/// spellings; the id identity itself must not be looser. A
/// type-variant row with no text twin still resolves for no spelling
/// (the affinity pin above), and a singly-claimed register on the
/// same rebuilt schema still resolves.
#[test]
fn get_terminal_refuses_type_variant_id_rows() {
    let conn = fresh();
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         DROP TABLE terminals;
         CREATE TABLE terminals (
             id, name TEXT, device_id TEXT,
             terminal_secret TEXT, is_active INTEGER,
             last_seen_at TEXT, metadata TEXT,
             created_at TEXT, updated_at TEXT
         );
         INSERT INTO terminals VALUES
             ('t-blob', 'POS', 'dev-a', 'blob-live-secret', 1, NULL, NULL, 'c', 'u'),
             (x'742d626c6f62', 'POS', 'dev-b', 'blob-dead-secret', 0, NULL, NULL, 'c', 'u'),
             ('12345', 'POS', 'dev-c', 'num-live-secret', 1, NULL, NULL, 'c', 'u'),
             (12345, 'POS', 'dev-d', 'num-dead-secret', 0, NULL, NULL, 'c', 'u'),
             ('678.0', 'POS', 'dev-e', 'real-live-secret', 1, NULL, NULL, 'c', 'u'),
             (678.0, 'POS', 'dev-f', 'real-dead-secret', 0, NULL, NULL, 'c', 'u'),
             ('t-single', 'POS', 'dev-g', 'only-secret', 1, NULL, NULL, 'c', 'u'),
             (x'742d6465636f79', 'POS', 'dev-h', 'decoy-secret', 1, NULL, NULL, 'c', 'u'),
             (99999, 'POS', 'dev-i', 'decoy-secret', 1, NULL, NULL, 'c', 'u'),
             (555.0, 'POS', 'dev-j', 'decoy-secret', 1, NULL, NULL, 'c', 'u');",
    )
    .unwrap();
    // Setup proof, so the test cannot pass vacuously: the twins
    // really are stored under other types, and plain text equality
    // really does return only the text row for each claimed id.
    for (device, stored_type) in [("dev-b", "blob"), ("dev-d", "integer"), ("dev-f", "real")] {
        let got: String = conn
            .query_row(
                "SELECT typeof(id) FROM terminals WHERE device_id = ?1",
                rusqlite::params![device],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(got, stored_type, "{device} must be stored as {stored_type}");
    }
    for id in ["t-blob", "12345", "678.0"] {
        let text_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM terminals WHERE id = ?1",
                rusqlite::params![id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(text_rows, 1, "text equality must miss the {id} twin");
    }
    let repo = TerminalRepository::new(&conn);

    for (id, secrets) in [
        ("t-blob", ["blob-live-secret", "blob-dead-secret"]),
        ("12345", ["num-live-secret", "num-dead-secret"]),
        ("678.0", ["real-live-secret", "real-dead-secret"]),
    ] {
        let err = repo.get_terminal(id).unwrap_err();
        assert!(
            matches!(err, TerminalError::Validation { field, .. } if field == "id"),
            "{id}: a type-variant second id row must refuse as ambiguous identity, got {err:?}"
        );
        for secret in secrets {
            assert!(
                !format!("{err} {err:?}").contains(secret),
                "{id}: refusal must not disclose {secret}, got {err:?}"
            );
        }
    }

    let single = repo.get_terminal("t-single").unwrap().unwrap();
    assert_eq!(single.terminal_secret.as_deref(), Some("only-secret"));
    for spelling in ["t-decoy", "99999", "555.0"] {
        assert!(
            repo.get_terminal(spelling).unwrap().is_none(),
            "a lone type-variant id must resolve for no spelling: {spelling}"
        );
    }
}
