//! Sibling unit tests for `notification.rs`.

use super::*;

#[test]
fn test_parse_bca_mobile() {
    let notif = parse_notification(
        "com.bca",
        Some("BCA mobile"),
        "QRIS Masuk: Rp 150.000 dari SITI NURHALIZA 15/09 11:20:05",
        1_726_400_000_000,
    )
    .expect("should parse BCA mobile");

    assert_eq!(notif.provider, "BCA");
    assert_eq!(notif.amount_minor, 150_000);
    assert_eq!(notif.amount_formatted, "Rp 150.000");
    assert_eq!(notif.sender_name.as_deref(), Some("SITI NURHALIZA"));
}

#[test]
fn test_parse_bank_jatim() {
    let notif = parse_notification(
        "com.bankjatim.jatimmobile",
        Some("Bank Jatim"),
        "QRIS Diterima: Pembayaran sebesar Rp 35.000 dari BUDI SETIAWAN telah masuk.",
        1_726_400_000_000,
    )
    .expect("should parse Bank Jatim");

    assert_eq!(notif.provider, "Bank Jatim");
    assert_eq!(notif.amount_minor, 35_000);
    assert_eq!(notif.sender_name.as_deref(), Some("BUDI SETIAWAN"));
}

#[test]
fn test_parse_brimo() {
    let notif = parse_notification(
        "id.co.bri.brimo",
        Some("BRImo"),
        "Transaksi Sukses: Terima dana QRIS Rp25.500 dari 081234567890.",
        1_726_400_000_000,
    )
    .expect("should parse BRImo");

    assert_eq!(notif.provider, "BRI");
    assert_eq!(notif.amount_minor, 25_500);
    assert_eq!(notif.sender_name.as_deref(), Some("081234567890"));
}

#[test]
fn test_parse_livin_mandiri() {
    let notif = parse_notification(
        "id.bmri.livin",
        Some("Livin' by Mandiri"),
        "Pembayaran QRIS masuk sebesar Rp 75.000 berhasil diterima.",
        1_726_400_000_000,
    )
    .expect("should parse Livin Mandiri");

    assert_eq!(notif.provider, "Mandiri");
    assert_eq!(notif.amount_minor, 75_000);
}

#[test]
fn test_parse_gobiz_gopay() {
    let notif = parse_notification(
        "com.gojek.gobiz",
        Some("GoBiz"),
        "Yippee! Ada pembayaran masuk sebesar Rp 12.000 via GoPay.",
        1_726_400_000_000,
    )
    .expect("should parse GoBiz");

    assert_eq!(notif.provider, "GoPay");
    assert_eq!(notif.amount_minor, 12_000);
}

#[test]
fn test_parse_shopeepay_merchant() {
    let notif = parse_notification(
        "com.shopeepay.merchant",
        Some("ShopeePay Merchant"),
        "Pembayaran diterima: Rp 45.000 dari Pelanggan ShopeePay.",
        1_726_400_000_000,
    )
    .expect("should parse ShopeePay");

    assert_eq!(notif.provider, "ShopeePay");
    assert_eq!(notif.amount_minor, 45_000);
}

#[test]
fn test_parse_dana_bisnis() {
    let notif = parse_notification(
        "id.dana",
        Some("DANA Bisnis"),
        "Pembayaran QRIS sebesar Rp 50.000 berhasil diterima dari AGUS.",
        1_726_400_000_000,
    )
    .expect("should parse DANA");

    assert_eq!(notif.provider, "DANA");
    assert_eq!(notif.amount_minor, 50_000);
    assert_eq!(notif.sender_name.as_deref(), Some("AGUS"));
}

#[test]
fn test_parse_ovo_merchant() {
    let notif = parse_notification(
        "ovo.id",
        Some("OVO"),
        "Transaksi Berhasil! Pembayaran Rp 60.000 telah masuk ke OVO Anda.",
        1_726_400_000_000,
    )
    .expect("should parse OVO");

    assert_eq!(notif.provider, "OVO");
    assert_eq!(notif.amount_minor, 60_000);
}

#[test]
fn test_parse_bni_and_bsi() {
    let bni = parse_notification(
        "id.co.bni",
        Some("BNI Mobile"),
        "Transaksi QRIS Masuk Rp 100.000 berhasil dari RIKO.",
        1_726_400_000_000,
    )
    .expect("should parse BNI");
    assert_eq!(bni.provider, "BNI");
    assert_eq!(bni.amount_minor, 100_000);
    assert_eq!(bni.sender_name.as_deref(), Some("RIKO"));

    let bsi = parse_notification(
        "id.co.bankbsi",
        Some("BSI Mobile"),
        "Dana masuk QRIS Rp 80.000 berhasil diterima.",
        1_726_400_000_000,
    )
    .expect("should parse BSI");
    assert_eq!(bsi.provider, "BSI");
    assert_eq!(bsi.amount_minor, 80_000);
}

#[test]
fn test_rejects_outward_debits_and_otp() {
    // Transfer keluar
    assert!(
        parse_notification(
            "com.bca",
            Some("BCA"),
            "Transfer keluar sebesar Rp 50.000 ke REK 123456 berhasil.",
            1_726_400_000_000
        )
        .is_none()
    );

    // Pembelian / Pulsa
    assert!(
        parse_notification(
            "id.bmri.livin",
            Some("Livin"),
            "Pembelian pulsa sebesar Rp 25.000 berhasil diproses.",
            1_726_400_000_000
        )
        .is_none()
    );

    // Saldo terpotong
    assert!(
        parse_notification(
            "id.dana",
            Some("DANA"),
            "Saldo terpotong Rp 30.000 untuk transaksi merchant.",
            1_726_400_000_000
        )
        .is_none()
    );

    // OTP
    assert!(
        parse_notification(
            "com.bca",
            Some("BCA"),
            "JANGAN BERIKAN KODE OTP: 492011 kepada siapapun termasuk pihak bank.",
            1_726_400_000_000
        )
        .is_none()
    );

    // Unrelated WhatsApp message
    assert!(
        parse_notification(
            "com.whatsapp",
            Some("Budi"),
            "Halo bro, apa kabar?",
            1_726_400_000_000
        )
        .is_none()
    );
}

#[test]
fn test_amount_extraction_formats() {
    assert_eq!(
        extract_amount("Pembayaran Rp 50.000 berhasil"),
        Some(50_000)
    );
    assert_eq!(
        extract_amount("Total Rp. 150.000,00 diterima"),
        Some(150_000)
    );
    assert_eq!(
        extract_amount("Terima IDR 1.250.000 via transfer"),
        Some(1_250_000)
    );
    assert_eq!(extract_amount("Sukses 75.000 Rp masuk"), Some(75_000));
    assert_eq!(extract_amount("Transaksi Rp50000 diterima"), Some(50_000));
}

#[test]
fn test_format_idr() {
    assert_eq!(format_idr(0), "Rp 0");
    assert_eq!(format_idr(500), "Rp 500");
    assert_eq!(format_idr(50_000), "Rp 50.000");
    assert_eq!(format_idr(1_250_000), "Rp 1.250.000");
    assert_eq!(format_idr(-10_000), "-Rp 10.000");
}

#[test]
fn test_qris_match_engine() {
    let mut engine = QrisMatchEngine::new(50, Some(99));
    let base_time = 1_726_400_000_000u64;

    let notif = parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS Masuk: Rp 50.000 dari BUDI",
        base_time,
    )
    .unwrap();

    // 1. Exact match within TTL
    let res = engine.matches(50_000, &notif, 600_000, base_time + 5_000);
    assert_eq!(res, MatchResult::Exact);

    // 2. Duplicate detection
    let res_dup = engine.matches(50_000, &notif, 600_000, base_time + 10_000);
    assert_eq!(res_dup, MatchResult::Duplicate);

    // 3. Unique code offset match (e.g. sale is 35.000, customer pays 35.012)
    let notif_unique = parse_notification(
        "id.bmri.livin",
        Some("Livin"),
        "QRIS Masuk: Rp 35.012 dari SITI",
        base_time + 1_000,
    )
    .unwrap();

    let res_unique = engine.matches(35_000, &notif_unique, 600_000, base_time + 6_000);
    assert_eq!(res_unique, MatchResult::UniqueCode { offset: 12 });

    // 4. Mismatch
    let notif_diff = parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS Masuk: Rp 99.000 dari JOKO",
        base_time + 2_000,
    )
    .unwrap();
    let res_mismatch = engine.matches(50_000, &notif_diff, 600_000, base_time + 7_000);
    assert_eq!(res_mismatch, MatchResult::Mismatch);

    // 5. Expired TTL (older than 10 minutes)
    let notif_old = parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS Masuk: Rp 20.000 dari EKO",
        base_time,
    )
    .unwrap();
    let res_expired = engine.matches(20_000, &notif_old, 600_000, base_time + 700_000);
    assert_eq!(res_expired, MatchResult::Expired);
}

#[test]
fn test_rejects_package_prefix_spoof_and_unknown_app() {
    // Prefix spoof: attacker-controlled package that merely starts with a
    // known bank package must not inherit its trust.
    assert!(
        parse_notification(
            "com.bca.evil",
            Some("BCA mobile"),
            "QRIS Masuk: Rp 50.000 dari PENIPU",
            1_726_400_000_000
        )
        .is_none()
    );
    assert!(
        parse_notification(
            "id.dana.fake",
            Some("DANA"),
            "Pembayaran QRIS sebesar Rp 50.000 berhasil diterima",
            1_726_400_000_000
        )
        .is_none()
    );
    // Unknown app + payment keyword is not evidence of payment: any app can
    // post that text. Fail-safe default: refuse (owner ruling can revisit).
    assert!(
        parse_notification(
            "com.otherbank.mobile",
            Some("OtherBank"),
            "Transfer Masuk Rp 100.000 berhasil",
            1_726_400_000_000
        )
        .is_none()
    );
    assert!(
        parse_notification(
            "com.whatsapp",
            Some("Budi"),
            "QRIS masuk Rp 50.000 berhasil diterima",
            1_726_400_000_000
        )
        .is_none()
    );
}

#[test]
fn test_rejects_case_variant_package_spoof() {
    // Android package names are case-sensitive: COM.BCA is a different
    // app that can co-exist with com.bca, so lowercasing before the
    // allowlist check lets a spoofed app inherit a bank's trust and
    // auto-confirm a sale. The Kotlin twin matches exactly; so must
    // this parser.
    for pkg in ["COM.BCA", "Com.Bca", "ID.DANA", "Id.Co.Bri.Brimo"] {
        assert!(
            parse_notification(
                pkg,
                Some("BCA mobile"),
                "QRIS Masuk: Rp 50.000 dari PENIPU",
                1_726_400_000_000
            )
            .is_none(),
            "case-variant package {pkg} must be refused"
        );
    }
}

#[test]
fn test_exact_real_package_variants_still_parse() {
    // Package variants evidenced by the Android listener fixtures.
    let mybca = parse_notification(
        "id.co.bca.mybca",
        Some("myBCA"),
        "Transaksi QRIS sebesar Rp 75.000 berhasil",
        1_726_400_000_000,
    )
    .expect("myBCA package must parse");
    assert_eq!(mybca.provider, "BCA");
    assert_eq!(mybca.amount_minor, 75_000);

    let jatim = parse_notification(
        "id.co.bankjatim.mobile",
        Some("Bank Jatim"),
        "QRIS Merchant: Transaksi Rp 45.000 berhasil",
        1_726_400_000_000,
    )
    .expect("Bank Jatim mobile package must parse");
    assert_eq!(jatim.provider, "Bank Jatim");
    assert_eq!(jatim.amount_minor, 45_000);
}

#[test]
fn test_known_app_without_payment_keyword_refused() {
    // Promo / balance-info pushes from a real bank app are not payments.
    assert!(
        parse_notification(
            "com.bca",
            Some("BCA mobile"),
            "Cashback hingga Rp 50.000 untuk transaksi pertamamu!",
            1_726_400_000_000
        )
        .is_none()
    );
    assert!(
        parse_notification(
            "id.dana",
            Some("DANA"),
            "Saldo DANA kamu sekarang Rp 50.000",
            1_726_400_000_000
        )
        .is_none()
    );
}

#[test]
fn test_provider_resolved_from_package_not_text() {
    // Text mentioning another provider (or a word containing "bri") must not
    // relabel the payment: the package is the identity, text is untrusted.
    let notif = parse_notification(
        "id.dana",
        Some("DANA Bisnis"),
        "Pembayaran QRIS sebesar Rp 50.000 berhasil diterima dari BRIAN pribadi",
        1_726_400_000_000,
    )
    .expect("DANA payment must parse");
    assert_eq!(notif.provider, "DANA");
}

#[test]
fn test_amount_ignores_balance_and_fee_figures() {
    // Balance figure first must not be taken as the paid amount.
    assert_eq!(
        extract_amount("Saldo Anda Rp 1.000.000. QRIS masuk Rp 50.000 dari BUDI"),
        Some(50_000)
    );
    // Fee and resulting balance after the payment figure.
    assert_eq!(
        extract_amount("QRIS masuk Rp 50.000, biaya admin Rp 1.000, saldo akhir Rp 1.049.000"),
        Some(50_000)
    );
    // Balance label after the figure.
    assert_eq!(
        extract_amount("Rp 1.000.000 saldo akhir. Pembayaran QRIS Rp 50.000 diterima"),
        Some(50_000)
    );

    // Trailing balance clause must not taint the payment figure before it.
    assert_eq!(
        extract_amount("QRIS masuk Rp 50.000 diterima. Saldo akhir Rp 1.050.000"),
        Some(50_000)
    );
    assert_eq!(
        extract_amount("Saldo masuk Rp 50.000 dari BUDI"),
        Some(50_000)
    );
    // Same through the full parser.
    let notif = parse_notification(
        "com.bca",
        Some("BCA mobile"),
        "Saldo Rp 2.500.000. QRIS Masuk: Rp 50.000 dari BUDI",
        1_726_400_000_000,
    )
    .expect("payment with balance figure must parse");
    assert_eq!(notif.amount_minor, 50_000);
}

#[test]
fn test_amount_balance_label_currency_and_apposition_forms() {
    // Twin parity with the Kotlin parser's isNonPaymentFigure: the dot
    // in "Rp." belongs to the currency spelling, not a clause boundary,
    // and a label set off by a comma ("Saldo akhir, Rp ...") is
    // apposition to its figure. Splitting the clause on that dot/comma
    // lost the label, so a balance figure read as money arriving (or
    // made a settled payment ambiguous and refused).
    assert_eq!(
        extract_amount("Saldo Rp. 1.000.000. QRIS masuk Rp 50.000 dari BUDI"),
        Some(50_000)
    );
    assert_eq!(
        extract_amount("Saldo akhir, Rp 1.000.000. QRIS masuk Rp 50.000 dari BUDI"),
        Some(50_000)
    );
    // Balance figure alone, payment keyword elsewhere: nothing arrived.
    assert_eq!(
        parse_notification(
            "com.bca",
            None,
            "Pembayaran diterima. Saldo Rp. 50.000",
            1726400000000,
        ),
        None
    );
    // A trailing balance label after a comma labels its figure too.
    assert_eq!(
        extract_amount("Pembayaran diterima Rp 50.000, saldo akhir"),
        None
    );
    // A label in its own earlier clause still does not taint the
    // payment figure that follows it.
    assert_eq!(
        extract_amount("Saldo, pembayaran QRIS Rp 50.000 diterima dari BUDI"),
        Some(50_000)
    );
}

#[test]
fn test_amount_ambiguous_multiple_figures_refused() {
    // Two distinct unlabelled figures: guessing either could confirm the
    // wrong sale, so refuse.
    assert_eq!(
        extract_amount("Pembayaran Rp 50.000 total Rp 50.500 diterima"),
        None
    );
    assert_eq!(
        extract_amount("Diterima Rp 49.500 dari pembayaran Rp 50.000"),
        None
    );
    // The same figure repeated is unambiguous.
    assert_eq!(
        extract_amount("QRIS masuk Rp 50.000. Nominal Rp 50.000 diterima"),
        Some(50_000)
    );
    // Only balance/fee figures: nothing was paid.
    assert_eq!(extract_amount("Saldo Anda Rp 1.000.000"), None);
    assert_eq!(extract_amount("Biaya admin Rp 1.000"), None);
}

#[test]
fn test_amount_fractional_rupiah_never_inflates() {
    // Indonesian decimal comma: Rp 50,50 is fifty rupiah fifty sen, not 5050.
    // Whole-rupiah minor units cannot represent it, so refuse.
    assert_eq!(extract_amount("Pembayaran Rp 50,50 diterima"), None);
    assert_eq!(extract_amount("Pembayaran Rp 50.000,50 diterima"), None);
    assert_eq!(extract_amount("Pembayaran Rp 50.50 diterima"), None);
    // Zero fraction is the documented wire form and stays exact.
    assert_eq!(
        extract_amount("Pembayaran Rp 50.000,00 diterima"),
        Some(50_000)
    );
    assert_eq!(
        extract_amount("Pembayaran IDR 1,500,000.00 diterima"),
        Some(1_500_000)
    );
    // Malformed grouping must not truncate to a plausible figure.
    assert_eq!(extract_amount("Pembayaran Rp 50.00.000 diterima"), None);
    assert_eq!(extract_amount("Pembayaran Rp 5.0000 diterima"), None);
}

#[test]
fn test_match_engine_future_timestamp_not_yet_valid() {
    let mut engine = QrisMatchEngine::new(50, Some(99));
    let base_time = 1_726_400_000_000u64;
    let notif = parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS Masuk: Rp 50.000 dari BUDI",
        base_time + 3_600_000, // one hour in the future
    )
    .unwrap();
    // A future-dated notification must not confirm a sale now, and must
    // not be recorded as processed either.
    assert_eq!(
        engine.matches(50_000, &notif, 600_000, base_time),
        MatchResult::NotYetValid
    );
    assert!(!engine.is_duplicate(&notif));
    // Small clock skew is tolerated.
    let skewed = parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS Masuk: Rp 50.000 dari BUDI",
        base_time + 30_000,
    )
    .unwrap();
    assert_eq!(
        engine.matches(50_000, &skewed, 600_000, base_time),
        MatchResult::Exact
    );
}

#[test]
fn test_match_engine_dedupe_distinguishes_distinct_payments() {
    let mut engine = QrisMatchEngine::new(50, Some(99));
    let base_time = 1_726_400_000_000u64;
    // Two distinct payments: same package, amount and millisecond, but
    // different sender/text. The second must not read as a duplicate.
    let first = parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS Masuk: Rp 50.000 dari BUDI",
        base_time,
    )
    .unwrap();
    let second = parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS Masuk: Rp 50.000 dari SITI",
        base_time,
    )
    .unwrap();
    assert_eq!(
        engine.matches(50_000, &first, 600_000, base_time + 1_000),
        MatchResult::Exact
    );
    assert_eq!(
        engine.matches(50_000, &second, 600_000, base_time + 2_000),
        MatchResult::Exact
    );
    // The identical notification re-delivered is still a duplicate.
    assert_eq!(
        engine.matches(50_000, &first, 600_000, base_time + 3_000),
        MatchResult::Duplicate
    );
}

#[test]
fn test_match_engine_zero_history_and_zero_target() {
    let base_time = 1_726_400_000_000u64;
    let notif = parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS Masuk: Rp 50.000 dari BUDI",
        base_time,
    )
    .unwrap();
    // Zero history stores nothing (and must not grow unboundedly).
    let mut engine = QrisMatchEngine::new(0, Some(99));
    engine.record(&notif);
    assert!(!engine.is_duplicate(&notif));
    // A zero/negative sale total never matches.
    let mut engine = QrisMatchEngine::new(50, Some(99));
    assert_eq!(
        engine.matches(0, &notif, 600_000, base_time + 1_000),
        MatchResult::Mismatch
    );
}

#[test]
fn test_negative_signed_figure_never_parses_as_payment() {
    // A signed figure is money leaving, not arriving: the amount regex
    // used to skip the minus and read "-Rp 50.000" as a 50.000 payment.
    for text in [
        "QRIS masuk -Rp 50.000",
        "QRIS masuk \u{2212}Rp 50.000",
        "QRIS masuk -50.000 Rp",
        "QRIS masuk Rp -50.000",
    ] {
        assert_eq!(extract_amount(text), None, "{text}");
        assert!(
            parse_notification("com.bca", None, text, 1_726_400_000_000).is_none(),
            "{text} must not confirm a payment"
        );
    }
    // A labelled negative balance beside a real payment stays set aside,
    // and a spaced dash is punctuation, not a sign.
    assert_eq!(
        extract_amount("QRIS masuk Rp 50.000, saldo -Rp 1.000"),
        Some(50_000)
    );
    assert_eq!(extract_amount("QRIS masuk - Rp 50.000"), Some(50_000));
}

#[test]
fn test_sender_name_never_captures_amount_or_keyword_text() {
    // "dari" followed by an amount or payment phrasing is not a sender:
    // recording "Rp 50.000" as the payer name pollutes dedupe/receipts.
    for text in [
        "Pembayaran diterima dari Rp 50.000 telah masuk",
        "Dana masuk dari QRIS sebesar Rp 50.000",
        "Transfer masuk dari pembayaran QRIS Rp 50.000",
        "Dana masuk dari pelanggan QRIS Rp 50.000",
    ] {
        assert_eq!(extract_sender_name(text), None, "{text}");
    }
    // Real names and phone numbers still extract.
    assert_eq!(
        extract_sender_name("QRIS Masuk: Rp 150.000 dari SITI NURHALIZA 15/09 11:20:05").as_deref(),
        Some("SITI NURHALIZA")
    );
    assert_eq!(
        extract_sender_name("Terima dana QRIS Rp25.500 dari 081234567890.").as_deref(),
        Some("081234567890")
    );
}

#[test]
fn test_non_incoming_qris_texts_never_parse_as_payment() {
    // Twin parity with the Kotlin parser: outgoing, non-settled,
    // negated-settlement and promo texts carry payment keywords
    // ("berhasil"/"qris"/"pembayaran") and an amount, so without the
    // reject phrases money paid out -- or never arrived -- reads as
    // money arriving and can auto-confirm a pending sale.
    for text in [
        "Anda membayar Rp 50.000 ke TOKO MAJU. Transaksi berhasil.",
        "Kamu membayar Rp 50.000 ke TOKO MAJU, pembayaran berhasil",
        "Anda bayar QRIS Rp 50.000 ke TOKO MAJU, transaksi berhasil",
        "Kamu kirim Rp 50.000 ke BUDI, transfer berhasil",
        "Anda berhasil membayar Rp 50.000 ke TOKO MAJU",
        "Kamu mengirim Rp 50.000 ke BUDI, transfer berhasil",
        "Anda telah mengirim Rp 50.000 ke BUDI, transaksi berhasil",
        "Penarikan tunai Rp 50.000 berhasil",
        "Pembayaran QRIS Rp 50.000 gagal",
        "Menunggu pembayaran QRIS Rp 50.000",
        "Refund QRIS Rp 50.000 berhasil dikembalikan",
        "Pembayaran QRIS Rp 50.000 belum diterima",
        "Pembayaran QRIS Rp 50.000 tidak diterima",
        "Promo pembayaran QRIS Rp 50.000, diskon menanti",
    ] {
        assert!(
            parse_notification("id.dana", None, text, 1_726_400_000_000).is_none(),
            "{text} must not confirm a payment"
        );
    }
    // Payer-subject incoming text still parses: reject phrases are
    // anchored on anda/kamu, not on the verb alone.
    let incoming = parse_notification(
        "id.dana",
        None,
        "BUDI membayar Rp 50.000, dana masuk diterima",
        1_726_400_000_000,
    )
    .expect("payer-subject incoming text parses");
    assert_eq!(incoming.amount_minor, 50_000);
    // A settled text using "tidak" for something else still parses.
    let settled = parse_notification(
        "com.bca",
        None,
        "QRIS masuk Rp 50.000 diterima, tidak ada biaya admin",
        1_726_400_000_000,
    )
    .expect("settled text parses");
    assert_eq!(settled.amount_minor, 50_000);
}

#[test]
fn test_wallet_top_up_never_parses_as_payment() {
    // Twin parity with the Kotlin parser's TOP_UP_REGEX: the owner
    // funding their own e-wallet is notified with the same
    // "berhasil"/"diterima"/"saldo masuk" payment keywords and a round
    // Rp figure, so without the refusal a top-up reads as money
    // arriving and can auto-confirm a pending sale of that amount
    // against the owner's own money. Refusing is fail-safe: a settled
    // payment mentioning a top-up falls back to manual confirmation.
    for text in [
        "Top up DANA sebesar Rp 50.000 berhasil",
        "Top-up OVO Rp 50.000 berhasil, saldo masuk",
        "Topup GoPay Rp 50.000 diterima",
        "Isi saldo DANA Rp 50.000 berhasil",
        "Top\u{00a0}up DANA Rp 50.000 berhasil",
        "Isi\u{00a0}saldo OVO Rp 50.000 berhasil diterima",
    ] {
        assert!(
            parse_notification("id.dana", None, text, 1_726_400_000_000).is_none(),
            "{text} must not confirm a payment"
        );
    }
    // A settled incoming payment with no top-up phrasing still parses.
    let incoming = parse_notification(
        "id.dana",
        None,
        "QRIS masuk Rp 50.000 dari BUDI berhasil diterima",
        1_726_400_000_000,
    )
    .expect("settled incoming text parses");
    assert_eq!(incoming.amount_minor, 50_000);
}

#[test]
fn test_abbreviated_or_grouped_amounts_never_parse_truncated() {
    // Twin parity with the Kotlin parser's multiplier / space-grouped /
    // separator-grouped refusal: the digit capture alone is not the
    // amount (`Rp50rb` is 50.000, not 50; `50 500 Rp` is 50.500, not
    // 500), so returning the captured group could auto-confirm a
    // pending sale of that smaller amount against money that never
    // matched it. Refusing is fail-safe: manual confirmation.
    for text in [
        "QRIS masuk Rp50rb diterima",
        "QRIS masuk Rp 50 ribu diterima",
        "QRIS masuk Rp50ribuan diterima",
        "QRIS masuk Rp 1jt diterima",
        "QRIS masuk Rp 1,5jt diterima",
        "QRIS masuk Rp50k diterima",
        "QRIS masuk Rp 500rb diterima",
        "QRIS masuk Rp 50\u{00a0}rb diterima",
        "QRIS masuk Rp 50\u{200b}rb diterima",
        "QRIS masuk Rp 50 000 diterima",
        "QRIS masuk Rp 1 500 000 diterima",
        "QRIS masuk Rp 50\u{00a0}000 diterima",
        "QRIS masuk 50 500 Rp diterima",
        "QRIS masuk Rp 5\u{200b}0.000 diterima",
        "QRIS masuk Rp 50-000 diterima",
        "QRIS masuk Rp 50/000 diterima",
        "QRIS masuk Rp 50_000 diterima",
        "QRIS masuk Rp 5e4 diterima",
        "QRIS masuk 50/500 Rp diterima",
    ] {
        assert_eq!(extract_amount(text), None, "{text}");
        assert!(
            parse_notification("id.dana", None, text, 1_726_400_000_000).is_none(),
            "{text} must not confirm a payment"
        );
    }
    // Plain figures still parse, including a date or the exact-amount
    // `,-` notation after the figure, and words starting with a
    // multiplier letter (`masuk`) are not abbreviations.
    for (text, expected) in [
        ("QRIS masuk Rp 50.000 15/09 11:20 diterima", 50_000),
        ("QRIS masuk Rp 50.000,- diterima", 50_000),
        ("QRIS masuk Rp 50.000-15/09 diterima", 50_000),
        ("QRIS masuk Rp 50.000 masuk diterima", 50_000),
        ("QRIS masuk Rp 500 diterima", 500),
        // A labelled balance figure is set aside, abbreviated or not;
        // it must not poison the real payment figure after it.
        ("Saldo Rp50rb. QRIS masuk Rp 25.000 diterima", 25_000),
    ] {
        assert_eq!(extract_amount(text), Some(expected), "{text}");
    }
}

#[test]
fn test_obfuscated_reject_phrases_never_parse_as_payment() {
    // Reject phrases are spelled with ASCII spaces, but a push can
    // join their words with NBSP/thin space or hide zero-width
    // format characters inside a word. The payment keyword stays
    // plain, so without normalisation "transfer\u{00a0}keluar" and
    // "anda mem\u{200b}bayar" evade the reject list while carrying
    // "berhasil"/"diterima" and a round figure: money that left (or
    // never settled) reads as money arriving and can auto-confirm a
    // pending sale. Refusing is fail-safe: manual confirmation.
    for text in [
        "Transfer\u{00a0}keluar Rp 50.000 berhasil",
        "Transfer ke\u{200b}luar Rp 50.000 berhasil",
        "Anda\u{2009}membayar Rp 50.000 ke TOKO, transaksi berhasil",
        "Anda mem\u{200b}bayar Rp 50.000 ke TOKO, transaksi berhasil",
        "Kamu\u{202f}kirim Rp 50.000 ke BUDI, transfer berhasil",
        "Pembayaran QRIS Rp 50.000 tidak\u{00a0}diterima",
        "Pembayaran QRIS Rp 50.000 ga\u{200c}gal",
        "Top\u{200b}up DANA Rp 50.000 berhasil diterima",
        "Isi\u{200b}saldo OVO Rp 50.000 berhasil diterima",
    ] {
        assert!(
            parse_notification("id.dana", None, text, 1_726_400_000_000).is_none(),
            "{text:?} must not confirm a payment"
        );
    }
    // A settled incoming payment still parses when its own words
    // carry the same characters: normalisation must not refuse
    // money that did arrive.
    let incoming = parse_notification(
        "id.dana",
        None,
        "QRIS\u{00a0}masuk Rp 50.000 dari BUDI berhasil diterima",
        1_726_400_000_000,
    )
    .expect("settled incoming text parses");
    assert_eq!(incoming.amount_minor, 50_000);
}

#[test]
fn test_outgoing_subject_and_direction_never_parse_as_payment() {
    // Twin parity with the Kotlin parser's OUTGOING_DIRECTION /
    // OUTGOING_SPEND / OUTGOING_SUBJECT patterns, which the Rust
    // side lacked: subject-less outgoing direction ("Transfer
    // Rp 50.000 ke BUDI berhasil"), spend with no destination
    // ("Pembayaran PLN ... berhasil"), and anda/kamu with an
    // auxiliary the reject phrases do not spell ("Anda sudah
    // membayar ...") carry the pembayaran/berhasil/qris payment
    // keywords and match no reject phrase, so money that left
    // read as money arriving and could auto-confirm a pending
    // sale of that amount. Refusing is fail-safe: manual
    // confirmation.
    for text in [
        "Transfer Rp 50.000 ke BUDI berhasil",
        "Pembayaran QRIS Rp 50.000 ke TOKO MAJU berhasil",
        "Dana keluar Rp 50.000, transaksi berhasil",
        "Payment sent sebesar Rp 50.000 berhasil",
        "Pembayaran PLN Rp 50.000 berhasil",
        "Belanja QRIS Rp 50.000 berhasil",
        "Isi ulang e-money Rp 50.000 berhasil",
        "Withdraw Rp 50.000 berhasil",
        "Pembayaran cicilan Rp 50.000 berhasil",
        "Anda sudah membayar Rp 50.000. Transaksi berhasil.",
        "Anda telah melakukan pembayaran Rp 50.000 berhasil",
        "Kamu baru saja mengirim Rp 50.000, transaksi berhasil",
        "Anda telah berhasil membayar Rp 50.000, transaksi berhasil",
    ] {
        assert!(
            parse_notification("id.dana", None, text, 1_726_400_000_000).is_none(),
            "{text} must not confirm a payment"
        );
    }
    // Settled incoming text still parses: destinations naming the
    // owner's own account/wallet, a bare trailing "ke saldo", a
    // payer subject, owner-receiving auxiliaries, and a mere
    // mention of belanja are not outgoing.
    for text in [
        "Pembayaran QRIS Rp 50.000 masuk ke rekening kamu berhasil diterima",
        "Transaksi Berhasil! Pembayaran Rp 60.000 telah masuk ke OVO Anda.",
        "Transfer masuk Rp 50.000 diterima ke saldo",
        "BUDI membayar Rp 50.000, dana masuk diterima",
        "Anda sudah menerima pembayaran QRIS Rp 50.000 berhasil",
        "QRIS masuk Rp 50.000 untuk belanja diterima",
    ] {
        assert!(
            parse_notification("id.dana", None, text, 1_726_400_000_000).is_some(),
            "{text} is settled incoming and must parse"
        );
    }
}

#[test]
fn test_debt_repayment_never_parses_as_payment() {
    // Twin parity with the Kotlin parser (dc75c3419): debt
    // repayment is the same money-out family as the
    // cicilan/angsuran and kartu kredit forms already refused,
    // but the plain loan/debt nouns were missing from the
    // pembayaran list, so "Pembayaran pinjaman Rp 50.000
    // berhasil" from the owner's own bank app matched only the
    // pembayaran/berhasil payment keywords, named no ke
    // destination, and read as money arriving -- repaying a
    // loan could auto-confirm a pending sale of that amount
    // that nobody paid. Plain kredit is pinned separately:
    // kartu kredit alone does not cover it.
    for (pkg, text) in [
        ("com.bca", "Pembayaran pinjaman Rp 50.000 berhasil"),
        (
            "id.co.bri.brimo",
            "Pembayaran pinjaman sebesar Rp 50.000 berhasil",
        ),
        ("com.bca", "Pembayaran kredit Rp 50.000 berhasil"),
        ("id.dana", "Pembayaran utang Rp 50.000 berhasil"),
        ("com.bca", "Pembayaran hutang Rp 50.000 berhasil"),
    ] {
        assert!(
            parse_notification(pkg, None, text, 1726400000000).is_none(),
            "{text} must not confirm a payment"
        );
    }
    // Settled incoming phrasing still parses with the exact
    // amount.
    for (pkg, text) in [
        (
            "id.dana",
            "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
        ),
        ("com.bca", "QRIS masuk Rp 50.000 dari BUDI"),
        (
            "com.bca",
            "Transfer masuk Rp 50.000 dari BUDI ke rekening kamu",
        ),
    ] {
        let settled = parse_notification(pkg, None, text, 1726400000000)
            .expect("settled incoming text parses");
        assert_eq!(settled.amount_minor, 50_000, "{text}");
    }
}

#[test]
fn test_expense_and_balance_decrease_never_parses_as_payment() {
    // Twin parity with the Kotlin parser: expense / balance-
    // decrease phrasing with no destination ("Pengeluaran QRIS
    // Rp 50.000 berhasil", the owner spending from the same
    // e-wallet the POS listens to; "Pembayaran QRIS Rp 50.000
    // berhasil, saldo berkurang") carries the
    // qris/pembayaran/berhasil payment keywords, names no ke
    // destination, and matched no reject phrase, so money that
    // left read as money arriving and could auto-confirm a
    // pending sale of that amount. Refusing is fail-safe:
    // manual confirmation.
    for (pkg, text) in [
        ("id.dana", "Pengeluaran QRIS Rp 50.000 berhasil"),
        (
            "com.bca",
            "Pengeluaran sebesar Rp 50.000, transaksi berhasil",
        ),
        ("id.dana", "Pengeluaranmu Rp 50.000, pembayaran berhasil"),
        (
            "id.dana",
            "Pembayaran QRIS Rp 50.000 berhasil, saldo berkurang",
        ),
        ("com.bca", "Dana berkurang Rp 50.000, transaksi berhasil"),
    ] {
        assert!(
            parse_notification(pkg, None, text, 1726400000000).is_none(),
            "{text} must not confirm a payment"
        );
    }
    // Settled incoming phrasing still parses with the exact
    // amount.
    for (pkg, text) in [
        (
            "id.dana",
            "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
        ),
        ("com.bca", "QRIS masuk Rp 50.000 dari BUDI"),
        (
            "com.bca",
            "Transfer masuk Rp 50.000 dari BUDI ke rekening kamu",
        ),
    ] {
        let settled = parse_notification(pkg, None, text, 1726400000000)
            .expect("settled incoming text parses");
        assert_eq!(settled.amount_minor, 50_000, "{text}");
    }
}

#[test]
fn test_passive_outgoing_ke_direction_never_parses_as_payment() {
    // Twin parity with the Kotlin parser (410c534dd): the
    // direction verbs listed dibayarkan/terkirim but not the
    // passive dibayar/dikirim forms, so "Dana Rp 50.000 berhasil
    // dikirim ke BUDI" and "Rp 50.000 berhasil dibayar ke TOKO
    // MAJU" matched only the payment keywords and read as money
    // arriving -- the owner paying out could auto-confirm a
    // pending sale of the same amount. The destination still
    // decides: dibayar oleh <payer> (paid BY the customer) and
    // dikirim ke rekening kamu (sent to the owner's own account)
    // are settled-incoming phrasing and still parse.
    for (pkg, text) in [
        (
            "com.bca",
            "Dana Rp 50.000 berhasil dikirim ke BUDI SANTOSO, transaksi berhasil",
        ),
        (
            "id.dana",
            "Rp 50.000 berhasil dibayar ke TOKO MAJU, pembayaran berhasil",
        ),
        (
            "com.bca",
            "Uang Rp 50.000 dikirimkan ke BUDI, transaksi berhasil",
        ),
        (
            "com.bca",
            "Rp 50.000 telah dikirim ke rekening BUDI, pembayaran berhasil",
        ),
        (
            "id.dana",
            "Pembayaran QRIS Rp 50.000 dibayarkan ke TOKO MAJU berhasil",
        ),
    ] {
        assert!(
            parse_notification(pkg, None, text, 1726400000000).is_none(),
            "{text} must not confirm a payment"
        );
    }
    for (pkg, text) in [
        (
            "id.dana",
            "Pembayaran QRIS Rp 50.000 dibayar oleh BUDI, berhasil diterima",
        ),
        (
            "com.bca",
            "Dana Rp 50.000 dikirim ke rekening kamu, transaksi berhasil",
        ),
        ("com.bca", "QRIS masuk Rp 50.000 dari BUDI"),
    ] {
        let settled = parse_notification(pkg, None, text, 1726400000000)
            .expect("settled incoming text parses");
        assert_eq!(settled.amount_minor, 50_000, "{text}");
    }
}

#[test]
fn test_outgoing_owner_payer_forms_never_parse_as_payment() {
    // Twin parity with the Kotlin parser (eb0dfbb69): owner-as-payer
    // phrasing with no ke/to destination -- the English you/your
    // forms and the Indonesian possessive forms (pembayaran
    // anda/kamu, pembayaranmu) -- matched no reject phrase and no
    // outgoing pattern: the subject pattern anchors anda/kamu
    // before the verb, and the direction pattern needs a
    // destination. The owner paying a merchant therefore read as
    // money arriving and could auto-confirm a pending sale of the
    // same amount. Refusing is fail-safe: manual confirmation.
    for (pkg, text) in [
        ("id.dana", "You paid Rp 50.000 via QRIS. Payment successful"),
        ("id.dana", "You have sent Rp 50.000 via QRIS successfully"),
        ("com.bca", "You transferred Rp 50.000 via QRIS successfully"),
        ("ovo.id", "You just paid Rp 50.000 using QRIS"),
        ("id.dana", "Your QRIS payment of Rp 50.000 was successful"),
        (
            "com.bca",
            "Your payment Rp 50.000 has been received via QRIS",
        ),
        ("id.dana", "Pembayaran QRIS Anda sebesar Rp 50.000 berhasil"),
        ("com.bca", "Pembayaran Anda sebesar Rp 50.000 berhasil"),
        ("id.dana", "Transfer kamu sebesar Rp 50.000 berhasil"),
        ("ovo.id", "Pembayaranmu sebesar Rp 50.000 berhasil"),
    ] {
        assert!(
            parse_notification(pkg, None, text, 1726400000000).is_none(),
            "{text} must not confirm a payment"
        );
    }
    // Owner-receiving text still parses: you/your receiving and
    // possessive destinations naming the owner's own account are
    // the settled-incoming phrasing, not the payer forms.
    for text in [
        "You received Rp 50.000 via QRIS payment from BUDI",
        "QRIS payment received Rp 50.000, credited to your account",
        "Pembayaran QRIS Rp 50.000 dari BUDI berhasil diterima ke rekening anda",
        "Transfer masuk Rp 50.000 dari BUDI ke rekening kamu",
    ] {
        let incoming = parse_notification("id.dana", None, text, 1726400000000)
            .expect("settled incoming text parses");
        assert_eq!(incoming.amount_minor, 50_000, "{text}");
    }
}

#[test]
fn test_exotic_whitespace_inside_words_never_hides_refusal() {
    // Twin parity with the Android parser's refusal-only third
    // reading: exotic whitespace (NBSP and kin) is ambiguous like a
    // zero-width format character -- between words it separates
    // ("tidak\u{00a0}diterima"), inside a word it splits. Both
    // original readings spaced it, so an NBSP split inside a
    // reject word ("ga\u{00a0}gal") matched no refusal while the
    // plain payment keywords still matched, and a failed, negated,
    // outgoing, top-up, or promo text read as money arriving and
    // could auto-confirm a pending sale. Removing exotic
    // whitespace and format characters outright in a third,
    // refusal-only reading rejoins the split word; the payment
    // keyword is never read from that reading, so acceptance
    // never widens. Refusing is fail-safe: manual confirmation.
    for text in [
        "Pembayaran QRIS Rp 50.000 ga\u{00a0}gal",
        "Pembayaran QRIS Rp 50.000 tidak diter\u{00a0}ima",
        "Pembayaran QRIS Rp 50.000 belum diteri\u{202f}ma",
        "Pembayaran QRIS Rp 50.000 pro\u{2003}mo",
        "QRIS Rp 50.000 pen\u{3000}ding",
        "Anda memba\u{00a0}yar Rp 50.000. Transaksi berhasil.",
        "Isi sal\u{00a0}do OVO Rp 50.000 berhasil diterima",
        "To\u{00a0}pup DANA Rp 50.000 berhasil diterima",
        "Belan\u{00a0}ja QRIS Rp 50.000 berhasil",
    ] {
        assert!(
            parse_notification("id.dana", None, text, 1_726_400_000_000).is_none(),
            "{text:?} must not confirm a payment"
        );
    }
    // Refusal-only: an incoming keyword split by NBSP is not
    // rejoined for acceptance, so it falls back to manual
    // confirmation instead of auto-confirming.
    assert!(
        parse_notification(
            "id.dana",
            None,
            "Dana ma\u{00a0}suk Rp 50.000",
            1_726_400_000_000
        )
        .is_none(),
        "NBSP-split incoming keyword must not auto-confirm"
    );
    // ASCII whitespace is never joined across: an ASCII-space
    // split stays two words and invents no refusal.
    let ascii_split = parse_notification(
        "id.dana",
        None,
        "Pembayaran QRIS Rp 50.000 ga gal diterima",
        1_726_400_000_000,
    )
    .expect("ASCII-space split is unchanged and still parses");
    assert_eq!(ascii_split.amount_minor, 50_000);
    // Settled incoming text carrying the same characters between
    // words still parses: joining exotic whitespace must not
    // invent a refusal out of a payer name or a "tidak ada biaya"
    // aside.
    for text in [
        "Transfer masuk Rp 50.000 dari BUDI\u{00a0}SANTOSO berhasil diterima",
        "QRIS masuk Rp 50.000 diterima, tidak\u{00a0}ada\u{00a0}biaya admin",
    ] {
        let settled = parse_notification("com.bca", None, text, 1_726_400_000_000)
            .expect("settled incoming text parses");
        assert_eq!(settled.amount_minor, 50_000);
    }
}

#[test]
fn test_sender_name_unicode_whitespace_parity() {
    // Twin parity with the Kotlin parser's sender extraction: the
    // whitespace around and inside a sender name is the Unicode
    // set, not ASCII only. "dari" + NBSP/NEL + name and
    // NBSP/NEL-joined two-word names extract the sender, a
    // Unicode-space terminator still ends the name, and a
    // trailing NEL before punctuation does not stay glued on.
    assert_eq!(
        extract_sender_name("QRIS masuk Rp 50.000 dari\u{00a0}BUDI").as_deref(),
        Some("BUDI")
    );
    assert_eq!(
        extract_sender_name("QRIS masuk Rp 50.000 dari\u{0085}BUDI SANTOSO").as_deref(),
        Some("BUDI SANTOSO")
    );
    assert_eq!(
        extract_sender_name("Transfer masuk Rp 50.000 dari BUDI\u{00a0}SANTOSO berhasil diterima")
            .as_deref(),
        Some("BUDI\u{00a0}SANTOSO")
    );
    assert_eq!(
        extract_sender_name("QRIS masuk Rp 50.000 dari BUDI\u{0085}SANTOSO").as_deref(),
        Some("BUDI\u{0085}SANTOSO")
    );
    assert_eq!(
        extract_sender_name("Dana masuk dari BUDI\u{00a0}telah masuk").as_deref(),
        Some("BUDI")
    );
    assert_eq!(
        extract_sender_name("Terima dana QRIS Rp25.500 dari BUDI\u{0085}.").as_deref(),
        Some("BUDI")
    );
    // Widening the whitespace does not widen acceptance: amount
    // and payment phrasing in the same spelling is still not a
    // sender, and a format character is not whitespace.
    assert_eq!(
        extract_sender_name("Pembayaran diterima dari\u{00a0}Rp\u{00a0}50.000 telah masuk"),
        None
    );
    assert_eq!(
        extract_sender_name("Transfer masuk dari pembayaran\u{00a0}QRIS Rp 50.000"),
        None
    );
    assert_eq!(
        extract_sender_name("QRIS masuk Rp 50.000 dari\u{200b}BUDI"),
        None
    );
}

#[test]
fn test_match_engine_dedupe_normalizes_sender_whitespace_and_case() {
    // Twin parity with the Kotlin bus: sender identity is
    // compared under the same normalisation as the raw text
    // (case and Unicode whitespace). The fingerprint hashed the
    // extracted sender verbatim, so a re-delivery respaced with
    // NEL/NBSP -- or merely recased -- carried a different
    // sender identity and read as a second payment that could
    // confirm twice, even though its normalised raw text was
    // identical. A genuinely different sender in the same
    // spelling still delivers.
    let mut engine = QrisMatchEngine::new(50, Some(99));
    let base_time = 1726400000000u64;
    let first = parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS Masuk: Rp 50.000 dari BUDI SANTOSO",
        base_time,
    )
    .unwrap();
    assert_eq!(
        engine.matches(50_000, &first, 600_000, base_time + 1_000),
        MatchResult::Exact
    );
    let respaced = parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS\u{0085}Masuk: Rp\u{00a0}50.000 dari\u{0085}BUDI\u{00a0}SANTOSO",
        base_time,
    )
    .unwrap();
    assert_eq!(
        engine.matches(50_000, &respaced, 600_000, base_time + 2_000),
        MatchResult::Duplicate
    );
    let recased = parse_notification(
        "com.bca",
        Some("BCA"),
        "qris masuk: rp 50.000 dari budi santoso",
        base_time,
    )
    .unwrap();
    assert_eq!(
        engine.matches(50_000, &recased, 600_000, base_time + 3_000),
        MatchResult::Duplicate
    );
    let other_sender = parse_notification(
        "com.bca",
        Some("BCA"),
        "QRIS\u{0085}Masuk: Rp\u{00a0}50.000 dari\u{0085}SITI",
        base_time,
    )
    .unwrap();
    assert_eq!(
        engine.matches(50_000, &other_sender, 600_000, base_time + 4_000),
        MatchResult::Exact
    );
    // Sender identity holds on its own, not only through the raw
    // text: the same raw text carrying a respaced/recased sender
    // is the same payment, and carrying a different sender is a
    // different one.
    let mut same_raw_respaced = first.clone();
    same_raw_respaced.sender_name = Some("budi\u{00a0}santoso".to_string());
    assert_eq!(
        engine.matches(50_000, &same_raw_respaced, 600_000, base_time + 5_000),
        MatchResult::Duplicate
    );
    let mut same_raw_other = first.clone();
    same_raw_other.sender_name = Some("SITI".to_string());
    assert_eq!(
        engine.matches(50_000, &same_raw_other, 600_000, base_time + 6_000),
        MatchResult::Exact
    );
}

#[test]
fn test_notification_amount_boundaries_refuse_rather_than_guess() {
    // A zero figure is not a payment: accepting it would let a
    // balance-info push read as a settled sale of nothing.
    assert!(
        parse_notification("com.bca", None, "QRIS masuk Rp 0 dari BUDI", 1726400000000).is_none()
    );
    // A four-digit first group is malformed grouping, not a larger
    // amount: "1234.567" must not rescale into 1.234.567.
    assert_eq!(extract_amount("QRIS masuk Rp 1234.567"), None);
    assert_eq!(extract_amount("QRIS masuk Rp 999.999"), Some(999_999));
    // The trailing group of a space-grouped suffix figure is not the
    // amount, however wide the leading group is.
    assert_eq!(extract_amount("QRIS masuk 123 500 Rp"), None);
    // "saldo masuk" after the figure is the payment phrase, not a
    // balance label setting the figure aside.
    assert_eq!(
        extract_amount("Rp 50.000 saldo masuk dari BUDI"),
        Some(50_000)
    );
    // A semicolon ends the clause: a destination named after it is
    // not the destination of the verb before it, so this settled
    // text still parses.
    let notif = parse_notification(
        "com.bca",
        None,
        "Pembayaran diterima Rp 50.000. Transfer; ke BUDI tercatat.",
        1726400000000,
    )
    .expect("semicolon-separated destination must not refuse a settled payment");
    assert_eq!(notif.amount_minor, 50_000);
    // Sender capture is capped: exactly 60 chars is a name, 61 is
    // not recorded as one.
    let name60 = "A".repeat(60);
    let name61 = "A".repeat(61);
    assert_eq!(
        extract_sender_name(&format!("QRIS masuk dari {name60}")).as_deref(),
        Some(name60.as_str())
    );
    assert_eq!(
        extract_sender_name(&format!("QRIS masuk dari {name61}")),
        None
    );
}

#[test]
fn test_match_engine_boundaries_are_inclusive_where_documented() {
    let base_time = 1726400000000u64;
    // The default unique-code ceiling is 99 and inclusive: +99
    // matches, +100 is a different amount, not a code.
    let mut engine = QrisMatchEngine::default();
    let at_ceiling = parse_notification(
        "com.bca",
        None,
        "QRIS Masuk: Rp 50.099 dari BUDI",
        base_time,
    )
    .unwrap();
    assert_eq!(
        engine.matches(50_000, &at_ceiling, 600_000, base_time + 1_000),
        MatchResult::UniqueCode { offset: 99 }
    );
    let past_ceiling = parse_notification(
        "com.bca",
        None,
        "QRIS Masuk: Rp 50.100 dari SITI",
        base_time,
    )
    .unwrap();
    assert_eq!(
        engine.matches(50_000, &past_ceiling, 600_000, base_time + 1_000),
        MatchResult::Mismatch
    );
    // Exactly at the future-skew tolerance still confirms; one
    // millisecond past it does not.
    let mut engine = QrisMatchEngine::new(50, Some(99));
    let at_skew = parse_notification(
        "com.bca",
        None,
        "QRIS Masuk: Rp 50.000 dari BUDI",
        base_time + 120_000,
    )
    .unwrap();
    assert_eq!(
        engine.matches(50_000, &at_skew, 600_000, base_time),
        MatchResult::Exact
    );
    let past_skew = parse_notification(
        "com.bca",
        None,
        "QRIS Masuk: Rp 50.000 dari SITI",
        base_time + 120_001,
    )
    .unwrap();
    assert_eq!(
        engine.matches(50_000, &past_skew, 600_000, base_time),
        MatchResult::NotYetValid
    );
    // Exactly at the TTL still confirms.
    let at_ttl = parse_notification(
        "com.bca",
        None,
        "QRIS Masuk: Rp 50.000 dari JOKO",
        base_time,
    )
    .unwrap();
    assert_eq!(
        engine.matches(50_000, &at_ttl, 600_000, base_time + 600_000),
        MatchResult::Exact
    );
    // A zero sale total never matches, even a zero-amount
    // notification, and the attempt records nothing.
    let zero = BankNotification {
        package_name: "com.bca".to_string(),
        provider: "BCA".to_string(),
        amount_minor: 0,
        amount_formatted: "Rp 0".to_string(),
        sender_name: None,
        raw_text: "QRIS masuk Rp 0".to_string(),
        timestamp_ms: base_time,
    };
    assert_eq!(
        engine.matches(0, &zero, 600_000, base_time + 1_000),
        MatchResult::Mismatch
    );
    assert!(!engine.is_duplicate(&zero));
}

#[test]
fn test_match_engine_history_evicts_oldest_and_hash_covers_identity() {
    let base_time = 1726400000000u64;
    let make = |sender: &str| {
        parse_notification(
            "com.bca",
            None,
            &format!("QRIS Masuk: Rp 50.000 dari {sender}"),
            base_time,
        )
        .unwrap()
    };
    // Capacity is exact and eviction is oldest-first: after three
    // records in a history of two, only the first is forgotten.
    let (first, second, third) = (make("BUDI"), make("SITI"), make("JOKO"));
    let mut engine = QrisMatchEngine::new(2, Some(99));
    engine.record(&first);
    engine.record(&second);
    engine.record(&third);
    assert!(!engine.is_duplicate(&first));
    assert!(engine.is_duplicate(&second));
    assert!(engine.is_duplicate(&third));
    // Dedupe identity covers package, amount and timestamp on
    // their own, not only through the raw text: changing any one
    // of them is a different payment.
    let mut engine = QrisMatchEngine::new(50, Some(99));
    engine.record(&first);
    assert!(engine.is_duplicate(&first));
    let mut other_amount = first.clone();
    other_amount.amount_minor += 1;
    assert!(!engine.is_duplicate(&other_amount));
    let mut other_time = first.clone();
    other_time.timestamp_ms += 1;
    assert!(!engine.is_duplicate(&other_time));
    let mut other_package = first.clone();
    other_package.package_name = "id.dana".to_string();
    assert!(!engine.is_duplicate(&other_package));
}
