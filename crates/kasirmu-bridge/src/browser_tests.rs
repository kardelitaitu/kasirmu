//! Relocated browser-command tests (Wave-F test relocation: moved out of
//! `apps/desktop-client/src/commands/browser_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `browser.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the percent-encoder `urlencoding` (defined in
//! this module) exactly as the desktop re-export did. Pure-encoder cases:
//! no context, no harness, assertions unchanged.

use super::*;

#[test]
fn urlencoding_encodes_query() {
    assert_eq!(urlencoding("Coca Cola"), "Coca+Cola");
    assert_eq!(urlencoding("Indomie&Co"), "Indomie%26Co");
    assert_eq!(urlencoding("Bakso 100%"), "Bakso+100%25");
    assert_eq!(urlencoding("日本語"), "%E6%97%A5%E6%9C%AC%E8%AA%9E");
}

#[test]
fn urlencoding_keeps_unreserved_chars() {
    assert_eq!(urlencoding("a-z_A.Z~0"), "a-z_A.Z~0");
}

#[tokio::test]
async fn product_image_search_url_refuses_session_lacking_products_read() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::CUSTOMERS_VIEW).await;
    let ctx = bridge.ctx();

    let err = product_image_search_url(&ctx, &token, "SKU-123")
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "expected PermissionDenied, got: {err:?}"
    );
}

#[tokio::test]
async fn product_image_search_url_accepts_session_with_products_read() {
    let bridge = crate::testing::TestBridge::new();
    let token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();

    // Past permission gate, but product does not exist -> NotFound
    let err = product_image_search_url(&ctx, &token, "SKU-NOTFOUND")
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            }
        ),
        "expected NotFound core error past permission gate, got: {err:?}"
    );
}

// ── Slice 26b: browser doors ────────────────────────────────────────

/// Seed one product row into the store the pin session resolves to
/// (`store-pin`, see `TestBridge::token_granting`), or into `store` when
/// the isolation door needs a row the session must NOT see.
fn s26b_seed_product(
    bridge: &crate::testing::TestBridge,
    store: &str,
    sku: &str,
    name: &str,
    brand: Option<&str>,
) {
    let conn = bridge
        .db_manager()
        .open_store(store)
        .expect("open seed store");
    let db = conn.lock().expect("seed store lock");
    db.execute(
        "INSERT INTO products (id, sku, name, brand, price_minor, currency, \
         created_at, updated_at, price_updated_at) \
         VALUES (?1, ?2, ?3, ?4, 1000, 'IDR', \
         '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', \
         '2026-01-01T00:00:00.000Z')",
        rusqlite::params![format!("p-{sku}"), sku, name, brand],
    )
    .expect("seed product row");
}

#[tokio::test]
async fn slice26b_image_url_carries_name_and_brand_encoded() {
    // The success door: the query is the trimmed product name plus the
    // trimmed brand, percent-encoded so catalog text can never break
    // out of `q=` and smuggle a second query parameter into the URL
    // handed to the OS browser.
    let bridge = crate::testing::TestBridge::new();
    s26b_seed_product(
        &bridge,
        "store-pin",
        "SKU-KOPI",
        "  Kopi & Susu 100% #1  ",
        Some("  A+B/C?D=E  "),
    );
    let token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();

    let url = product_image_search_url(&ctx, &token, "SKU-KOPI")
        .await
        .expect("a seeded product must produce a search URL");
    assert_eq!(
        url,
        "https://www.google.com/search?tbm=isch&q=\
         Kopi+%26+Susu+100%25+%231+A%2BB%2FC%3FD%3DE"
    );
    assert_eq!(
        url.matches('&').count(),
        1,
        "only the tbm/q separator may appear raw: {url}"
    );
    assert!(!url.contains('#'), "no fragment may be smuggled: {url}");
}

#[tokio::test]
async fn slice26b_image_url_without_a_usable_brand_is_name_only() {
    // Brand absent, empty and whitespace-only are the same door: the
    // query is the name alone, with no trailing separator for the
    // encoder to turn into a dangling `+`.
    let bridge = crate::testing::TestBridge::new();
    s26b_seed_product(&bridge, "store-pin", "SKU-NONE", "Teh Melati", None);
    s26b_seed_product(&bridge, "store-pin", "SKU-EMPTY", "Teh Melati", Some(""));
    s26b_seed_product(
        &bridge,
        "store-pin",
        "SKU-BLANK",
        "  Teh Melati  ",
        Some("   "),
    );
    let token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();

    for sku in ["SKU-NONE", "SKU-EMPTY", "SKU-BLANK"] {
        let url = product_image_search_url(&ctx, &token, sku)
            .await
            .expect("seeded product");
        assert_eq!(
            url, "https://www.google.com/search?tbm=isch&q=Teh+Melati",
            "{sku}"
        );
    }
}

#[tokio::test]
async fn slice26b_image_url_blank_name_uses_brand_alone() {
    // A row whose name is blank (a synced or imported catalog can carry
    // one even though the create door refuses it) must not produce a
    // query with a leading separator: `q=+Brand` searches for a
    // different string than the brand the merchant set.
    let bridge = crate::testing::TestBridge::new();
    s26b_seed_product(
        &bridge,
        "store-pin",
        "SKU-BLANKNAME",
        "   ",
        Some("SariWangi"),
    );
    let token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();

    let url = product_image_search_url(&ctx, &token, "SKU-BLANKNAME")
        .await
        .expect("seeded product");
    assert_eq!(url, "https://www.google.com/search?tbm=isch&q=SariWangi");
}

#[tokio::test]
async fn slice26b_image_url_refuses_unknown_and_empty_sessions() {
    // Session resolution is the first gate: a forged or empty token is
    // InvalidSession, never a permission answer that would confirm the
    // door exists for a caller with no session at all.
    let bridge = crate::testing::TestBridge::new();
    s26b_seed_product(&bridge, "store-pin", "SKU-KOPI", "Kopi", None);
    let ctx = bridge.ctx();

    for token in ["forged-token", ""] {
        let err = product_image_search_url(&ctx, token, "SKU-KOPI")
            .await
            .unwrap_err();
        assert!(
            matches!(err, BridgeError::InvalidSession),
            "token {token:?}: expected InvalidSession, got {err:?}"
        );
    }
}

#[tokio::test]
async fn slice26b_image_url_not_found_names_the_sku_and_binds_it() {
    // The NotFound door names the SKU it missed, and the SKU is a bound
    // parameter: an injection-shaped SKU is a miss, not a match-all.
    let bridge = crate::testing::TestBridge::new();
    s26b_seed_product(&bridge, "store-pin", "SKU-KOPI", "Kopi", None);
    let token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();

    for sku in ["SKU-MISSING", "' OR 1=1 --", "SKU-KOPI' --"] {
        let err = product_image_search_url(&ctx, &token, sku)
            .await
            .unwrap_err();
        match err {
            BridgeError::Core { sub_kind, message } => {
                assert!(
                    matches!(sub_kind, kasirmu_core::CoreErrorKind::NotFound),
                    "{sku}: {sub_kind:?}"
                );
                assert_eq!(message, format!("product {sku} not found"));
            }
            other => panic!("{sku}: expected NotFound core error, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn slice26b_image_url_reads_only_the_sessions_store() {
    // Store isolation: the same SKU seeded into a different store is
    // invisible to this session. The query text comes from the
    // session's own catalog, never a neighbour's.
    let bridge = crate::testing::TestBridge::new();
    s26b_seed_product(
        &bridge,
        "other-store",
        "SKU-ELSEWHERE",
        "Kopi Tetangga",
        None,
    );
    let token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let ctx = bridge.ctx();

    let err = product_image_search_url(&ctx, &token, "SKU-ELSEWHERE")
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            }
        ),
        "a neighbouring store's product must read as absent, got {err:?}"
    );
}

#[tokio::test]
async fn slice26b_image_url_poisoned_store_lock_faults_internal() {
    // A poisoned store lock is a fault, not an empty catalog: Internal
    // naming the lock, so the shell does not tell the merchant the
    // product vanished when the store handle is broken.
    let bridge = crate::testing::TestBridge::new();
    s26b_seed_product(&bridge, "store-pin", "SKU-KOPI", "Kopi", None);
    let token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    let conn = bridge
        .db_manager()
        .open_store("store-pin")
        .expect("open store to poison");
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().expect("store lock");
        panic!("scripted store lock poison");
    });
    assert!(poisoner.join().is_err());
    let ctx = bridge.ctx();

    let err = product_image_search_url(&ctx, &token, "SKU-KOPI")
        .await
        .unwrap_err();
    match err {
        BridgeError::Internal(message) => {
            assert!(message.contains("store db lock"), "{message}");
        }
        other => panic!("a poisoned store lock must fault Internal, got {other:?}"),
    }
}

#[tokio::test]
async fn slice26b_image_url_db_fault_is_not_reported_as_not_found() {
    // A broken catalog read (here: the products table is gone) must
    // surface as a database fault. Collapsing it into NotFound would
    // send the merchant hunting for a product that exists.
    let bridge = crate::testing::TestBridge::new();
    s26b_seed_product(&bridge, "store-pin", "SKU-KOPI", "Kopi", None);
    let token = bridge.token_granting(permissions::PRODUCTS_READ).await;
    {
        let conn = bridge
            .db_manager()
            .open_store("store-pin")
            .expect("open store to break");
        let db = conn.lock().expect("store lock");
        db.execute_batch("DROP TABLE products")
            .expect("drop products");
    }
    let ctx = bridge.ctx();

    let err = product_image_search_url(&ctx, &token, "SKU-KOPI")
        .await
        .unwrap_err();
    match err {
        BridgeError::Core { sub_kind, message } => {
            assert!(
                !matches!(sub_kind, kasirmu_core::CoreErrorKind::NotFound),
                "a DB fault must not wear the NotFound kind: {message}"
            );
        }
        other => panic!("a DB fault must surface as a core error, got {other:?}"),
    }
}

#[test]
fn slice26b_urlencoding_reserved_and_control_bytes() {
    // Every reserved byte is escaped: nothing in catalog text may act
    // as URL structure once it reaches the browser.
    assert_eq!(
        urlencoding("!*'();:@&=+$,/?#[]"),
        "%21%2A%27%28%29%3B%3A%40%26%3D%2B%24%2C%2F%3F%23%5B%5D"
    );
    // Controls and DEL escape too; a raw newline in the URL handed to
    // the OS opener would be a header-shaped string, not a query.
    assert_eq!(urlencoding("a\nb\rc\td\u{7f}e"), "a%0Ab%0Dc%09d%7Fe");
    // An already-encoded-looking value is data, not an escape to keep:
    // `%20` in a name searches for the literal text.
    assert_eq!(urlencoding("100%20asli"), "100%2520asli");
    // `+` is data (encoded), space is the separator (plus): swapping
    // them would search for the wrong product.
    assert_eq!(urlencoding("a+b c"), "a%2Bb+c");
    assert_eq!(urlencoding(""), "");
}

/// The licence server mints exactly one QR shape (apps/license-server/
/// pairing.go): https on a kasir.mu / ozpos.my.id host, path `/pair`,
/// and the session's own Crockford code as the only query value. The
/// subdomains are real -- staging and the app host both appear -- so
/// an allowlisted suffix must stay accepted. Scheme/host case and an
/// explicit default port canonicalise in the parser, as both shell
/// copies accepted before the extraction.
#[test]
fn pairing_qr_accepts_the_minted_shape() {
    for (url, code) in [
        ("https://app.kasir.mu/pair?code=ABCD-1234", "ABCD-1234"),
        ("https://kasir.mu/pair?code=ZZZZ-9999", "ZZZZ-9999"),
        (
            "https://staging.ozpos.my.id/pair?code=ABCD-1234",
            "ABCD-1234",
        ),
        ("https://ozpos.my.id/pair?code=0000-0000", "0000-0000"),
        ("HTTPS://APP.KASIR.MU/pair?code=ABCD-1234", "ABCD-1234"),
        ("https://kasir.mu:443/pair?code=ABCD-1234", "ABCD-1234"),
    ] {
        assert!(
            pairing_qr_url_ok(url, code),
            "the minted shape must pass: {url}"
        );
    }
}

/// A QR is rendered for the operator's PHONE to claim the session on, so
/// a smuggled host sends the phone to a foreign origin. Judged with a
/// real parser: a fragment, query, backslash or userinfo ends the
/// authority, which puts the allowlisted name into the text while the
/// phone dials the attacker's host. Credentials on the real host are
/// refused too -- the minted QR never carries them.
#[test]
fn pairing_qr_refuses_a_smuggled_host() {
    for url in [
        "https://evil.example/pair?code=ABCD-1234",
        "https://evil.example#.kasir.mu/pair?code=ABCD-1234",
        "https://evil.example?x=.kasir.mu/pair?code=ABCD-1234",
        "https://evil.example\\.kasir.mu/pair?code=ABCD-1234",
        "https://app.kasir.mu@evil.example/pair?code=ABCD-1234",
        "https://evil.example@kasir.mu/pair?code=ABCD-1234",
        "https://user:pass@kasir.mu/pair?code=ABCD-1234",
        "https://kasir.mu.evil.example/pair?code=ABCD-1234",
        "https://kasir.mu./pair?code=ABCD-1234",
        "https://evil.example/?next=https://kasir.mu/pair?code=ABCD-1234",
    ] {
        assert!(
            !pairing_qr_url_ok(url, "ABCD-1234"),
            "a smuggled host must be refused: {url}"
        );
    }
}

/// Everything else the allowlist does not spell is refused: another
/// scheme, a non-default port, extra query terms, another path, a
/// fragment, and a QR carrying a different code than the session
/// (which would hand the phone to somebody else's pairing).
#[test]
fn pairing_qr_refuses_off_shape_urls_and_a_code_mismatch() {
    for (url, code) in [
        ("http://app.kasir.mu/pair?code=ABCD-1234", "ABCD-1234"),
        ("https://app.kasir.mu:8443/pair?code=ABCD-1234", "ABCD-1234"),
        (
            "https://app.kasir.mu/pair?code=ABCD-1234&next=evil",
            "ABCD-1234",
        ),
        ("https://app.kasir.mu/pair", "ABCD-1234"),
        ("https://app.kasir.mu/pair?code=", "ABCD-1234"),
        ("https://app.kasir.mu/pair?code=ZZZZ-9999", "ABCD-1234"),
        ("https://app.kasir.mu/claim?code=ABCD-1234", "ABCD-1234"),
        (
            "https://app.kasir.mu/pair?code=ABCD-1234#claim",
            "ABCD-1234",
        ),
        ("", "ABCD-1234"),
    ] {
        assert!(
            !pairing_qr_url_ok(url, code),
            "off-shape URL must be refused: {url:?}"
        );
    }
}

/// Whitespace and control characters are refused outright rather than
/// left for the URL parser to strip into a string the operator's phone
/// would never dial.
#[test]
fn pairing_qr_refuses_whitespace_and_control_characters() {
    for url in [
        " https://app.kasir.mu/pair?code=ABCD-1234",
        "https://app.kasir.mu/pair?code=ABCD-1234 ",
        "https://app.kasir.mu/pair?code=ABCD\t-1234",
        "https://app.kasir.mu/pair?code=ABCD-1234\n",
        "https://app.kasir.mu/pair?code=ABCD-1234\u{7f}",
    ] {
        assert!(
            !pairing_qr_url_ok(url, "ABCD-1234"),
            "whitespace/control must be refused: {url:?}"
        );
    }
}
