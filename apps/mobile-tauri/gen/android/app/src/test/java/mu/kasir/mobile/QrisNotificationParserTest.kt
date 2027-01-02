package mu.kasir.mobile

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

private const val SENDER_NAME = "BUDI SANTOSO"

class QrisNotificationParserTest {

    @Test
    fun parseBcaTransferMasuk() {
        val result = QrisNotificationParser.parse(
            packageName = "com.bca",
            title = "BCA mobile",
            content = "Transfer Masuk Rp 50.000 dari $SENDER_NAME"
        )
        assertNotNull(result)
        assertEquals("BCA", requireNotNull(result).provider)
        assertEquals(50000L, result.amountMinor)
    }

    @Test
    fun parseBcaQrisSuccess() {
        val result = QrisNotificationParser.parse(
            packageName = "id.co.bca.mybca",
            title = "myBCA",
            content = "Transaksi QRIS sebesar Rp 75.000 berhasil"
        )
        assertNotNull(result)
        assertEquals("BCA", requireNotNull(result).provider)
        assertEquals(75000L, result.amountMinor)
    }

    @Test
    fun parseBcaWithCents() {
        val result = QrisNotificationParser.parse(
            packageName = "com.bca",
            title = "BCA",
            content = "Dana masuk Rp. 150.000,00 dari AHMAD"
        )
        assertNotNull(result)
        assertEquals("BCA", requireNotNull(result).provider)
        assertEquals(150000L, result.amountMinor)
    }

    @Test
    fun parseMandiriLivinQris() {
        val result = QrisNotificationParser.parse(
            packageName = "id.bmri.livin",
            title = "Livin' by Mandiri",
            content = "Dana masuk Rp 85.000 via QRIS"
        )
        assertNotNull(result)
        assertEquals("Mandiri", requireNotNull(result).provider)
        assertEquals(85000L, result.amountMinor)
    }

    @Test
    fun parseBriBrimoQris() {
        val result = QrisNotificationParser.parse(
            packageName = "id.co.bri.brimo",
            title = "BRImo",
            content = "Notifikasi Transaksi: Dana masuk Rp 120.000 berhasil"
        )
        assertNotNull(result)
        assertEquals("BRI", requireNotNull(result).provider)
        assertEquals(120000L, result.amountMinor)
    }

    @Test
    fun parseBankJatimQris() {
        val result = QrisNotificationParser.parse(
            packageName = "id.co.bankjatim.mobile",
            title = "Bank Jatim",
            content = "QRIS Merchant: Transaksi Rp 45.000 berhasil"
        )
        assertNotNull(result)
        assertEquals("Bank Jatim", requireNotNull(result).provider)
        assertEquals(45000L, result.amountMinor)
    }

    @Test
    fun parseGoPayGoBiz() {
        val result = QrisNotificationParser.parse(
            packageName = "com.gojek.merchant",
            title = "GoBiz",
            content = "Pembayaran QRIS Rp 35.000 berhasil diterima"
        )
        assertNotNull(result)
        assertEquals("GoPay", requireNotNull(result).provider)
        assertEquals(35000L, result.amountMinor)
    }

    @Test
    fun parseShopeePay() {
        val result = QrisNotificationParser.parse(
            packageName = "com.shopeepay.id",
            title = "ShopeePay",
            content = "Pembayaran QRIS sebesar Rp 25.000 berhasil diterima"
        )
        assertNotNull(result)
        assertEquals("ShopeePay", requireNotNull(result).provider)
        assertEquals(25000L, result.amountMinor)
    }

    @Test
    fun parseDana() {
        val result = QrisNotificationParser.parse(
            packageName = "id.dana",
            title = "DANA",
            content = "Pembayaran QRIS sebesar Rp 60.000 berhasil diterima"
        )
        assertNotNull(result)
        assertEquals("DANA", requireNotNull(result).provider)
        assertEquals(60000L, result.amountMinor)
    }

    // Twin of crates/qris-core/src/notification.rs (Rust): same vectors,
    // same semantics. Unknown apps are refused outright — any app can post
    // payment text, so keywords alone are never evidence of payment.
    @Test
    fun rejectsUnknownAppEvenWithPaymentKeywords() {
        assertNull(QrisNotificationParser.parse(
            packageName = "com.otherbank.mobile",
            title = "Bank Lain",
            content = "Transfer Masuk Rp 100.000 berhasil"
        ))
        assertNull(QrisNotificationParser.parse(
            packageName = "com.whatsapp",
            title = "Budi",
            content = "QRIS masuk Rp 50.000 berhasil diterima"
        ))
    }

    @Test
    fun rejectsPackagePrefixSpoof() {
        assertNull(QrisNotificationParser.parse(
            packageName = "com.bca.evil",
            title = "BCA mobile",
            content = "QRIS Masuk: Rp 50.000 dari PENIPU"
        ))
        assertNull(QrisNotificationParser.parse(
            packageName = "id.dana.fake",
            title = "DANA",
            content = "Pembayaran QRIS sebesar Rp 50.000 berhasil diterima"
        ))
    }

    @Test
    fun rejectsPackageCaseVariantSpoof() {
        // Android package names are case-sensitive and may contain
        // uppercase letters, so "COM.BCA" is a different app from
        // "com.bca" and can co-exist with it on the tablet. The
        // allowlist match must be exact, not lowercased first: a
        // case-variant spoof posting payment text used to inherit
        // the bank's trust and could auto-confirm a pending sale.
        for (pkg in listOf("COM.BCA", "Com.Bca", "ID.DANA", "Id.Dana", "OVO.ID")) {
            assertNull(QrisNotificationParser.parse(
                packageName = pkg,
                title = "BCA mobile",
                content = "Pembayaran QRIS sebesar Rp 50.000 berhasil diterima",
                postTime = 1726400000000L
            ))
        }
        // The exact lowercase packages still parse.
        val settled = QrisNotificationParser.parse(
            packageName = "com.bca",
            title = null,
            content = "Pembayaran QRIS sebesar Rp 50.000 berhasil diterima",
            postTime = 1726400000000L
        )
        assertNotNull(settled)
        assertEquals(50000L, requireNotNull(settled).amountMinor)
    }

    @Test
    fun knownAppWithoutPaymentKeywordRefused() {
        assertNull(QrisNotificationParser.parse(
            packageName = "com.bca",
            title = "BCA mobile",
            content = "Cashback hingga Rp 50.000 untuk transaksi pertamamu!"
        ))
        assertNull(QrisNotificationParser.parse(
            packageName = "id.dana",
            title = "DANA",
            content = "Saldo DANA kamu sekarang Rp 50.000"
        ))
    }

    @Test
    fun providerResolvedFromPackageNotText() {
        val result = QrisNotificationParser.parse(
            packageName = "id.dana",
            title = "DANA Bisnis",
            content = "Pembayaran QRIS sebesar Rp 50.000 berhasil diterima dari BRIAN pribadi"
        )
        assertNotNull(result)
        assertEquals("DANA", requireNotNull(result).provider)
    }

    @Test
    fun amountIgnoresBalanceAndFeeFigures() {
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Anda Rp 1.000.000. QRIS masuk Rp 50.000 dari BUDI"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000, biaya admin Rp 1.000, saldo akhir Rp 1.049.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Rp 1.000.000 saldo akhir. Pembayaran QRIS Rp 50.000 diterima"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 diterima. Saldo akhir Rp 1.050.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo masuk Rp 50.000 dari BUDI"))
        val result = QrisNotificationParser.parse(
            packageName = "com.bca",
            title = "BCA mobile",
            content = "Saldo Rp 2.500.000. QRIS Masuk: Rp 50.000 dari BUDI"
        )
        assertNotNull(result)
        assertEquals(50000L, requireNotNull(result).amountMinor)
    }

    @Test
    fun amountAmbiguousMultipleFiguresRefused() {
        assertNull(QrisNotificationParser.extractAmount(
            "Pembayaran Rp 50.000 total Rp 50.500 diterima"))
        assertNull(QrisNotificationParser.extractAmount(
            "Diterima Rp 49.500 dari pembayaran Rp 50.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000. Nominal Rp 50.000 diterima"))
        assertNull(QrisNotificationParser.extractAmount("Saldo Anda Rp 1.000.000"))
        assertNull(QrisNotificationParser.extractAmount("Biaya admin Rp 1.000"))
    }

    @Test
    fun amountFractionalRupiahNeverInflates() {
        // Rp 50,50 is fifty rupiah fifty sen, not 5050.
        assertNull(QrisNotificationParser.extractAmount("Pembayaran Rp 50,50 diterima"))
        assertNull(QrisNotificationParser.extractAmount("Pembayaran Rp 50.000,50 diterima"))
        assertNull(QrisNotificationParser.extractAmount("Pembayaran Rp 50.50 diterima"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Pembayaran Rp 50.000,00 diterima"))
        assertEquals(1500000L, QrisNotificationParser.extractAmount(
            "Pembayaran IDR 1,500,000.00 diterima"))
        assertNull(QrisNotificationParser.extractAmount("Pembayaran Rp 50.00.000 diterima"))
        assertNull(QrisNotificationParser.extractAmount("Pembayaran Rp 5.0000 diterima"))
    }

    @Test
    fun negativeSignedFigureNeverParsesAsPayment() {
        // A signed figure is money leaving, not arriving: the amount regex
        // used to skip the minus and read "-Rp 50.000" as a 50.000 payment.
        // Same vectors as Rust test_negative_signed_figure_never_parses_as_payment.
        for (text in listOf(
            "QRIS masuk -Rp 50.000",
            "QRIS masuk \u2212Rp 50.000",
            "QRIS masuk -50.000 Rp",
            "QRIS masuk Rp -50.000"
        )) {
            assertNull(QrisNotificationParser.extractAmount(text))
            assertNull(
                QrisNotificationParser.parse(
                    packageName = "com.bca",
                    title = null,
                    content = text,
                    postTime = 1726400000000L
                )
            )
        }
        // A labelled negative balance beside a real payment stays set aside,
        // and a spaced dash is punctuation, not a sign.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000, saldo -Rp 1.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk - Rp 50.000"))
    }

    @Test
    fun senderNameNeverCapturesAmountOrKeywordText() {
        // "dari" followed by an amount or payment phrasing is not a sender:
        // recording "Rp 50.000" as the payer name pollutes dedupe/receipts.
        // Same vectors as Rust test_sender_name_never_captures_amount_or_keyword_text.
        for (text in listOf(
            "Pembayaran diterima dari Rp 50.000 telah masuk",
            "Dana masuk dari QRIS sebesar Rp 50.000",
            "Transfer masuk dari pembayaran QRIS Rp 50.000",
            "Dana masuk dari pelanggan QRIS Rp 50.000"
        )) {
            assertNull(QrisNotificationParser.extractSenderName(text))
        }
        // Real names and phone numbers still extract.
        assertEquals("SITI NURHALIZA", QrisNotificationParser.extractSenderName(
            "QRIS Masuk: Rp 150.000 dari SITI NURHALIZA 15/09 11:20:05"))
        assertEquals("081234567890", QrisNotificationParser.extractSenderName(
            "Terima dana QRIS Rp25.500 dari 081234567890."))
        // And parse() carries the sender, like Rust BankNotification.sender_name.
        val result = QrisNotificationParser.parse(
            packageName = "com.bca",
            title = null,
            content = "QRIS Masuk: Rp 150.000 dari SITI NURHALIZA 15/09 11:20:05",
            postTime = 1726400000000L
        )
        assertNotNull(result)
        assertEquals("SITI NURHALIZA", requireNotNull(result).senderName)
    }

    @Test
    fun senderNameUnicodeWhitespaceParity() {
        // Java \s is ASCII-only; the Rust twin's \s is Unicode
        // whitespace. With the ASCII spelling, "dari" + NBSP/NEL +
        // name and NBSP-joined two-word names extracted no sender
        // at all, so a re-delivery in the other spelling carried a
        // different sender identity and could confirm twice.
        assertEquals("BUDI", QrisNotificationParser.extractSenderName(
            "QRIS masuk Rp 50.000 dari\u00A0BUDI"))
        assertEquals(SENDER_NAME, QrisNotificationParser.extractSenderName(
            "QRIS masuk Rp 50.000 dari\u0085$SENDER_NAME"))
        assertEquals("BUDI\u00A0SANTOSO",
            QrisNotificationParser.extractSenderName(
                "Transfer masuk Rp 50.000 dari BUDI\u00A0SANTOSO " +
                    "berhasil diterima"))
        assertEquals("BUDI\u0085SANTOSO",
            QrisNotificationParser.extractSenderName(
                "QRIS masuk Rp 50.000 dari BUDI\u0085SANTOSO"))
        // A Unicode-space terminator still ends the name, and a
        // trailing NEL before punctuation does not stay glued on.
        assertEquals("BUDI", QrisNotificationParser.extractSenderName(
            "Dana masuk dari BUDI\u00A0telah masuk"))
        assertEquals("BUDI", QrisNotificationParser.extractSenderName(
            "Terima dana QRIS Rp25.500 dari BUDI\u0085."))
        // Widening the whitespace does not widen acceptance: amount
        // and payment phrasing in the same spelling is still not a
        // sender, and a format character is not whitespace.
        assertNull(QrisNotificationParser.extractSenderName(
            "Pembayaran diterima dari\u00A0Rp\u00A050.000 telah masuk"))
        assertNull(QrisNotificationParser.extractSenderName(
            "Transfer masuk dari pembayaran\u00A0QRIS Rp 50.000"))
        assertNull(QrisNotificationParser.extractSenderName(
            "QRIS masuk Rp 50.000 dari\u200BBUDI"))
    }

    @Test
    fun busDedupesIdenticalAndRejectsFuture() {
        val now = System.currentTimeMillis()
        val event = ParsedQrisPayment("BCA", 50000L, "Rp 50.000",
            "QRIS masuk Rp 50.000 dari BUDI", "com.bca", now)
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(event)
            QrisNotificationBus.post(event)
            assertEquals(1, deliveries)
            // Distinct payment, same amount and millisecond, other sender.
            QrisNotificationBus.post(event.copy(
                rawText = "QRIS masuk Rp 50.000 dari SITI"))
            assertEquals(2, deliveries)
            // Future beyond clock skew never reaches listeners.
            QrisNotificationBus.post(event.copy(
                rawText = "QRIS masuk Rp 50.000 dari ANDI",
                timestamp = now + 3_600_000L))
            assertEquals(2, deliveries)
        } finally {
            unsub()
        }
    }

    @Test
    fun ignoresOutwardTransfersAndDebits() {
        val debitResult = QrisNotificationParser.parse(
            packageName = "com.bca",
            title = "BCA mobile",
            content = "Anda telah membayar Rp 50.000 ke RESTORAN MAJU"
        )
        assertNull(debitResult)

        val transferOutResult = QrisNotificationParser.parse(
            packageName = "id.bmri.livin",
            title = "Livin'",
            content = "Transfer keluar Rp 75.000 ke rekening 123456"
        )
        assertNull(transferOutResult)

        val otpResult = QrisNotificationParser.parse(
            packageName = "id.co.bri.brimo",
            title = "BRImo",
            content = "Kode OTP transaksi Anda adalah 987654"
        )
        assertNull(otpResult)
    }

    @Test
    fun outgoingSendAndWithdrawalNeverParseAsPayment() {
        // Outgoing phrasing carrying the "berhasil" payment keyword used
        // to parse as money arriving: "kamu telah kirim" does not match
        // "mengirim", and cash withdrawals matched nothing at all. A sent
        // transfer auto-confirming a pending sale of the same amount is
        // goods released against money that left, not arrived.
        for (text in listOf(
            "Anda berhasil mengirim Rp 50.000 ke $SENDER_NAME",
            "Kamu berhasil kirim Rp 50.000 ke BUDI",
            "Kamu berhasil membayar Rp 50.000 ke TOKO MAJU",
            "QRIS: kamu telah mengirim Rp 50.000 ke BUDI",
            "Penarikan tunai Rp 50.000 berhasil",
            "Tarik tunai Rp 50.000 berhasil di ATM"
        )) {
            assertNull(QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // Sender-subject incoming text still parses: the reject phrases
        // are anchored on kamu/anda, not on "mengirim" alone.
        val incoming = QrisNotificationParser.parse(
            packageName = "id.dana",
            title = null,
            content = "BUDI mengirim Rp 50.000, dana masuk diterima",
            postTime = 1726400000000L
        )
        assertNotNull(incoming)
        assertEquals(50000L, requireNotNull(incoming).amountMinor)
    }

    @Test
    fun abbreviatedAmountNeverTruncatesToSmallFigure() {
        // Indonesian notifications abbreviate amounts ("Rp50rb" is
        // 50.000, "Rp 1jt" is 1.000.000). The amount regex used to
        // capture only the digits and drop the multiplier, reading
        // Rp50rb as a 50-rupiah payment: a wrong amount that could
        // auto-confirm a mismatched sale or fail to match the real
        // one. Abbreviated figures are ambiguous in scale (and
        // decimal-comma forms like "1,5jt" doubly so), so refuse
        // rather than guess a multiplier.
        for (text in listOf(
            "Pembayaran QRIS Rp50rb berhasil diterima",
            "Pembayaran QRIS Rp 50 rb berhasil diterima",
            "Pembayaran QRIS Rp 50 ribu berhasil diterima",
            "Pembayaran QRIS Rp50k berhasil diterima",
            "Pembayaran QRIS Rp 1jt berhasil diterima",
            "Pembayaran QRIS Rp 1,5jt berhasil diterima",
            "Pembayaran QRIS Rp 2 juta berhasil diterima",
            "Pembayaran QRIS IDR 150rb berhasil diterima"
        )) {
            assertNull(QrisNotificationParser.extractAmount(text))
            assertNull(QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // An abbreviated labelled balance beside a real payment stays
        // set aside, like a signed balance figure.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp 1jt. QRIS masuk Rp 50.000"))
        // Ordinary words after a plain figure are not multipliers, and
        // the trailing ",-" convention still parses.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 ke rekening kamu"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Pembayaran QRIS Rp 50.000,- berhasil diterima"))
    }

    @Test
    fun miliarAndSuffixedAbbreviationsNeverTruncateToSmallFigure() {
        // The multiplier refusal covered rb/ribu/jt/juta/miliar/k, but
        // the miliar shorthand "M" and the colloquial "-an" forms were
        // missing, and the trailing word-boundary meant "ribuan"/"jtan"
        // slipped past too: "Rp2M" read as a 2-rupiah payment and
        // "Rp50ribuan" as 50 rupiah. A truncated figure is a wrong
        // amount that could auto-confirm a mismatched sale, so these
        // abbreviated figures refuse like the covered spellings.
        for (text in listOf(
            "Pembayaran QRIS Rp2M berhasil diterima",
            "Pembayaran QRIS Rp 2 M berhasil diterima",
            "Pembayaran QRIS Rp1,500M berhasil diterima",
            "Pembayaran QRIS Rp50ribuan berhasil diterima",
            "Pembayaran QRIS Rp1jtan berhasil diterima",
            "Pembayaran QRIS Rp50rbu berhasil diterima",
            "Pembayaran QRIS Rp2 miliaran berhasil diterima"
        )) {
            assertNull(QrisNotificationParser.extractAmount(text))
            assertNull(QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // An abbreviated labelled balance beside a real payment stays
        // set aside, and ordinary m-words after a plain figure are not
        // multipliers.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp 2M. QRIS masuk Rp 50.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 masuk ke saldo kamu"))
    }

    @Test
    fun possessiveAbbreviationsNeverTruncateToSmallFigure() {
        // The multiplier refusal covered the bare and "-an" spellings,
        // but the possessive "-nya" glued straight onto the
        // abbreviation slipped past the trailing word-boundary:
        // "Rp50rbnya" read as a 50-rupiah payment and "Rp1jtnya" as
        // 1 rupiah. A truncated figure is a wrong amount that could
        // auto-confirm a mismatched sale, so these abbreviated
        // figures refuse like the covered spellings.
        for (text in listOf(
            "Pembayaran QRIS Rp50rbnya berhasil diterima",
            "Pembayaran QRIS Rp 50 ribunya berhasil diterima",
            "Pembayaran QRIS Rp50ribuannya berhasil diterima",
            "Pembayaran QRIS Rp1jtannya berhasil diterima",
            "Pembayaran QRIS Rp2Mnya berhasil diterima",
            "Pembayaran QRIS Rp50knya berhasil diterima"
        )) {
            assertNull(text, QrisNotificationParser.extractAmount(text))
            assertNull(text, QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // An abbreviated labelled balance beside a real payment stays
        // set aside, and "-nya" on a full figure is not a multiplier.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp50rbnya. QRIS masuk Rp 50.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Pembayaran QRIS Rp 50.000nya berhasil diterima"))
    }

    @Test
    fun colloquialMultiplierSpellingsNeverTruncateToSmallFigure() {
        // The multiplier refusal spelled the formal units (rb/ribu,
        // jt/juta, miliar, k, m), but casual e-wallet phrasing uses
        // the colloquial spellings of the same units: "rebu" for
        // ribu, "mio" for juta, and the old spelling "milyar" for
        // miliar. None matched -- "m" alone fails its word-boundary
        // against the following "i" -- so "Rp50rebu" read as a
        // 50-rupiah payment and "Rp1mio" as 1 rupiah. A truncated
        // figure is a wrong amount that could auto-confirm a
        // mismatched sale, so these abbreviated figures refuse like
        // the formal spellings, "-an"/"-nya" forms included.
        for (text in listOf(
            "Pembayaran QRIS Rp50rebu berhasil diterima",
            "Pembayaran QRIS Rp 50 rebu berhasil diterima",
            "Pembayaran QRIS Rp50rebuan berhasil diterima",
            "Pembayaran QRIS Rp1mio berhasil diterima",
            "Pembayaran QRIS Rp 1 mio berhasil diterima",
            "Pembayaran QRIS Rp1mionya berhasil diterima",
            "Pembayaran QRIS Rp2milyar berhasil diterima",
            "Pembayaran QRIS Rp 2 milyar berhasil diterima"
        )) {
            assertNull(text, QrisNotificationParser.extractAmount(text))
            assertNull(text, QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // An abbreviated labelled balance beside a real payment stays
        // set aside, and a full figure still parses.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp1mio. QRIS masuk Rp 50.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Pembayaran QRIS Rp 50.000 berhasil diterima"))
    }

    @Test
    fun triliunMultiplierNeverTruncatesToSmallFigure() {
        // The multiplier refusal spelled ribu/juta/miliar (and the
        // colloquial rebu/mio/milyar), but the next magnitude up was
        // missing: "triliun", its old spelling "trilyun", and the
        // finance shorthand "T" (the counterpart of "M" for miliar).
        // None matched, so "Rp 2 triliun" read as a 2-rupiah payment
        // and "Rp2T" likewise. A truncated figure is a wrong amount
        // that could auto-confirm a mismatched sale, so these
        // abbreviated figures refuse like the smaller magnitudes,
        // "-an"/"-nya" forms included.
        for (text in listOf(
            "Pembayaran QRIS Rp 2 triliun berhasil diterima",
            "Pembayaran QRIS Rp2triliun berhasil diterima",
            "Pembayaran QRIS Rp2triliunan berhasil diterima",
            "Pembayaran QRIS Rp 2 trilyun berhasil diterima",
            "Pembayaran QRIS Rp2trilyunnya berhasil diterima",
            "Pembayaran QRIS Rp2T berhasil diterima",
            "Pembayaran QRIS Rp 2 T berhasil diterima",
            "Pembayaran QRIS Rp1,5T berhasil diterima"
        )) {
            assertNull(text, QrisNotificationParser.extractAmount(text))
            assertNull(text, QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // An abbreviated labelled balance beside a real payment stays
        // set aside, and ordinary t-words after a plain figure are
        // not multipliers.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp2T. QRIS masuk Rp 50.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 transfer dari BUDI"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Pembayaran QRIS Rp 50.000 berhasil diterima"))
    }

    @Test
    fun hyphenJoinedMultiplierNeverTruncatesToSmallFigure() {
        // The multiplier refusal matched the abbreviation glued to
        // the figure or separated by whitespace, but not the
        // hyphenated compound spelling: "Rp 1.500-ribu" captured
        // 1.500 and dropped "-ribu", reading a 1,5-juta payment as
        // 1.500 rupiah -- a plausible sale amount, so the truncated
        // figure could auto-confirm a mismatched sale. En/em-dash
        // and spaced-hyphen spellings truncate identically.
        for (text in listOf(
            "Pembayaran QRIS Rp 1.500-ribu berhasil diterima",
            "Pembayaran QRIS Rp50-ribu berhasil diterima",
            "Pembayaran QRIS Rp 50 - ribu berhasil diterima",
            "Pembayaran QRIS Rp50\u2013ribu berhasil diterima",
            "Pembayaran QRIS Rp1-juta berhasil diterima",
            "Pembayaran QRIS Rp2-triliun berhasil diterima",
            "Pembayaran QRIS Rp50-rb berhasil diterima"
        )) {
            assertNull(text, QrisNotificationParser.extractAmount(text))
            assertNull(text, QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A hyphen-joined abbreviated labelled balance beside a
        // real payment stays set aside, and a dash before an
        // ordinary word or a date is punctuation, not a multiplier.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp 1-jt. QRIS masuk Rp 50.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 - terima kasih"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000-15/09 dari BUDI"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Pembayaran QRIS Rp 50.000,- berhasil diterima"))
    }

    @Test
    fun rangeAmountNeverParsesAsEitherBound() {
        // A range whose second bound carries no currency token of
        // its own ("Rp 50.000-75.000") captured only the first
        // bound: the separator-grouped refusal needs exactly three
        // digits after the dash, and "75.000" is a grouped figure,
        // not a thousands group. The lower bound is a plausible
        // sale amount, so a range text (promo band, partial-payment
        // band) could auto-confirm a sale at a figure nobody paid.
        // Spaced-dash, en-dash, slash and tilde spellings, an
        // ungrouped second bound, and the suffix form (which
        // captured the upper bound) misread identically. A range
        // with a currency token on both bounds already refused as
        // two distinct figures.
        for (text in listOf(
            "Pembayaran QRIS Rp 50.000-75.000 berhasil diterima",
            "Pembayaran QRIS Rp 50.000 - 75.000 berhasil diterima",
            "Pembayaran QRIS Rp 50.000\u201375.000 berhasil diterima",
            "Pembayaran QRIS Rp 50.000/75.000 berhasil diterima",
            "Pembayaran QRIS Rp 50.000~75.000 berhasil diterima",
            "Pembayaran QRIS Rp 50.000-75000 berhasil diterima",
            "Pembayaran QRIS 50.000-75.000 Rp berhasil diterima"
        )) {
            assertNull(text, QrisNotificationParser.extractAmount(text))
            assertNull(text, QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A labelled balance range beside a real payment stays set
        // aside, and a dash before a date or an ordinary word is
        // punctuation, not a range.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp 1.000.000-2.000.000. QRIS masuk Rp 50.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000-15/09 dari BUDI"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 - terima kasih"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Pembayaran QRIS Rp 50.000,- berhasil diterima"))
    }

    @Test
    fun arithmeticExpressionAmountNeverParsesAsOneTerm() {
        // A figure joined by "+" to a second term (item plus fee:
        // "Rp 40.000+10.000") or by a quantity multiplier
        // ("Rp 25.000x2", "2x Rp 25.000") captured only one term or
        // factor: a plausible sale amount, so a breakdown or
        // quantity text could auto-confirm a sale at a figure
        // nobody paid as the total. Spaced, multiplication-sign
        // and suffix-currency spellings misread identically, and
        // two equal Rp terms agreed with each other instead of
        // summing.
        for (text in listOf(
            "Pembayaran QRIS Rp 40.000+10.000 berhasil diterima",
            "Pembayaran QRIS Rp 40.000 + 10.000 berhasil diterima",
            "Pembayaran QRIS Rp 40.000+10000 berhasil diterima",
            "Pembayaran QRIS 10.000+40.000 Rp berhasil diterima",
            "QRIS masuk Rp 25.000 + Rp 25.000 dari BUDI",
            "Pembayaran QRIS Rp 25.000x2 berhasil diterima",
            "Pembayaran QRIS Rp 25.000 x 2 berhasil diterima",
            "Pembayaran QRIS Rp 25.000\u00D72 berhasil diterima",
            "Pembayaran QRIS 2x Rp 25.000 berhasil diterima",
            "Pembayaran QRIS 2 x 25.000 Rp berhasil diterima"
        )) {
            assertNull(text, QrisNotificationParser.extractAmount(text))
            assertNull(text, QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A labelled balance expression beside a real payment
        // stays set aside, and a plus or x before an ordinary
        // word, a small count, or a sender phone is punctuation,
        // not arithmetic on the amount.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp 1.000.000+500.000. QRIS masuk Rp 50.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 + terima kasih"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 +2 poin dari BUDI"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 dari +6281234567890"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Pembayaran QRIS Rp 50.000,- berhasil diterima"))
    }

    @Test
    fun nonSettledQrisStatesNeverParseAsPayment() {
        // Merchant apps also notify the non-settled states of a QRIS
        // invoice: awaiting payment, processing, failed, cancelled,
        // expired, rejected, refunded. Those texts carry the same
        // payment keywords ("qris", "pembayaran", even "berhasil" on a
        // refund), so they used to parse as money arriving and could
        // auto-confirm a sale nobody has paid for yet -- or one whose
        // money is on its way back to the customer.
        for (text in listOf(
            "Pembayaran QRIS Rp 50.000 gagal",
            "Transaksi QRIS Rp 50.000 tidak berhasil",
            "Menunggu pembayaran QRIS Rp 50.000",
            "Pembayaran QRIS Rp 50.000 sedang diproses",
            "Transaksi QRIS Rp 50.000 dibatalkan",
            "QRIS Rp 50.000 kedaluwarsa, pembayaran belum diterima",
            "Refund pembayaran QRIS Rp 50.000 berhasil dikembalikan ke pelanggan",
            "Pengembalian dana QRIS Rp 50.000 berhasil",
            "Pembayaran QRIS Rp 50.000 ditolak oleh bank",
            "QRIS payment Rp 50.000 pending"
        )) {
            assertNull(QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A settled payment still parses.
        val settled = QrisNotificationParser.parse(
            packageName = "id.dana",
            title = null,
            content = "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
            postTime = 1726400000000L
        )
        assertNotNull(settled)
        assertEquals(50000L, requireNotNull(settled).amountMinor)
    }

    @Test
    fun negatedSettlementNeverParsesAsPayment() {
        // Negated/unconfirmed settlement phrasing carries the same
        // payment keywords ("pembayaran", "qris", even "diterima"
        // inside "tidak diterima"), and the reject list only had the
        // "belum diterima/masuk/dibayar" spellings. A merchant push
        // saying the money has NOT arrived, is not yet paid off, or
        // is still awaiting confirmation therefore parsed as money
        // arriving and could auto-confirm an unpaid sale.
        for (text in listOf(
            "Pembayaran QRIS Rp 50.000 tidak diterima",
            "Pembayaran QRIS Rp 50.000 tidak masuk ke saldo",
            "QRIS Rp 50.000 belum terbayar",
            "Pembayaran QRIS Rp 50.000 belum lunas",
            "Transaksi QRIS Rp 50.000 belum sukses",
            "Pembayaran QRIS Rp 50.000 menunggu konfirmasi",
            "Pembayaran QRIS Rp 50.000 belum terkonfirmasi",
            "Belum ada pembayaran QRIS Rp 50.000 yang masuk"
        )) {
            assertNull(QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A settled payment still parses, including one whose text
        // uses "tidak" for something other than the settlement.
        val settled = QrisNotificationParser.parse(
            packageName = "id.dana",
            title = null,
            content = "Pembayaran QRIS Rp 50.000 berhasil diterima, " +
                "tidak ada biaya admin",
            postTime = 1726400000000L
        )
        assertNotNull(settled)
        assertEquals(50000L, requireNotNull(settled).amountMinor)
    }

    @Test
    fun outgoingPlainVerbFormsNeverParseAsPayment() {
        // Plain subject+verb outgoing phrasing with "berhasil" elsewhere
        // in the text matched none of the telah/berhasil-auxiliary
        // reject phrases ("anda telah membayar", "anda berhasil
        // membayar", "kamu berhasil kirim"), so money the owner just
        // paid out -- to a supplier or another shop -- read as money
        // arriving and could auto-confirm a pending sale of the same
        // amount: goods released against money that left, not arrived.
        for (text in listOf(
            "Anda membayar Rp 50.000 ke TOKO MAJU. Transaksi berhasil.",
            "Kamu membayar Rp 50.000 ke TOKO MAJU, pembayaran berhasil",
            "Anda bayar QRIS Rp 50.000 ke TOKO MAJU, transaksi berhasil",
            "Kamu kirim Rp 50.000 ke BUDI, transfer berhasil",
            "Anda kirim Rp 50.000 ke BUDI. Transaksi berhasil."
        )) {
            assertNull(QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // Payer-subject incoming text still parses: the reject phrases
        // are anchored on anda/kamu, not on the verb alone.
        val incoming = QrisNotificationParser.parse(
            packageName = "id.dana",
            title = null,
            content = "BUDI membayar Rp 50.000, dana masuk diterima",
            postTime = 1726400000000L
        )
        assertNotNull(incoming)
        assertEquals(50000L, requireNotNull(incoming).amountMinor)
    }

    @Test
    fun outgoingAuxiliarySubjectFormsNeverParseAsPayment() {
        // The reject phrases anchor anda/kamu to telah/berhasil or
        // the bare verb, so auxiliary forms -- sudah, telah berhasil,
        // baru saja, and the common bank phrasing telah melakukan
        // pembayaran/transfer -- matched none of them, named no ke
        // destination, and read as money arriving: a pending sale of
        // the same amount could auto-confirm against money the owner
        // just paid out.
        for ((pkg, text) in listOf(
            "com.bca" to "Anda sudah membayar Rp 50.000. Transaksi berhasil.",
            "id.dana" to "Kamu sudah kirim Rp 50.000, transfer berhasil",
            "com.bca" to "Anda telah melakukan pembayaran Rp 50.000 berhasil",
            "id.dana" to "Kamu telah melakukan transfer Rp 50.000 berhasil",
            "com.bca" to "Anda telah berhasil membayar Rp 50.000",
            "id.dana" to "Anda melakukan pembayaran QRIS Rp 50.000 berhasil",
            "id.dana" to "Kamu baru saja membayar Rp 50.000, pembayaran berhasil",
            "com.bca" to "Anda sudah mentransfer Rp 50.000, transaksi berhasil",
            "id.dana" to "Kamu sudah berhasil mengirim Rp 50.000, pembayaran berhasil",
            // "baru" without "saja" is the same just-paid auxiliary,
            // and a three-auxiliary English chain ("have just
            // successfully paid") is the same owner-paid form: both
            // evaded the subject pattern and read as money arriving.
            "id.dana" to "Kamu baru membayar Rp 50.000 via QRIS",
            "com.bca" to "Anda baru bayar Rp 50.000, pembayaran berhasil",
            "id.dana" to "You have just successfully paid Rp 50.000 via QRIS"
        )) {
            assertNull(QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // Payer-subject and owner-receiving incoming text still
        // parses: the pattern is anchored on anda/kamu plus an
        // outgoing verb, not on the auxiliary alone.
        for (text in listOf(
            "BUDI membayar Rp 50.000, dana masuk diterima",
            "Anda menerima pembayaran Rp 50.000 berhasil",
            "Saldo masuk Rp 50.000, anda sudah menerima pembayaran",
            "Pembayaran Rp 50.000 dari BUDI sudah masuk ke akun kamu",
            "Anda baru menerima pembayaran Rp 50.000 berhasil",
            "You have just successfully received Rp 50.000 via QRIS payment"
        )) {
            val incoming = QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(incoming)
            assertEquals(50000L, requireNotNull(incoming).amountMinor)
        }
    }

    @Test
    fun outgoingOwnerPayerFormsNeverParseAsPayment() {
        // Owner-as-payer phrasing with no ke/to destination: the
        // English you/your forms and the Indonesian possessive
        // forms (pembayaran anda/kamu, pembayaranmu) matched no
        // reject phrase and no outgoing pattern -- the subject
        // pattern anchors anda/kamu before the verb, and the
        // direction pattern needs a destination -- so the owner
        // paying a merchant read as money arriving and could
        // auto-confirm a pending sale of the same amount.
        for ((pkg, text) in listOf(
            "id.dana" to "You paid Rp 50.000 via QRIS. Payment successful",
            "id.dana" to "You have sent Rp 50.000 via QRIS successfully",
            "com.bca" to "You transferred Rp 50.000 via QRIS successfully",
            "ovo.id" to "You just paid Rp 50.000 using QRIS",
            "id.dana" to "Your QRIS payment of Rp 50.000 was successful",
            "com.bca" to
                "Your payment Rp 50.000 has been received via QRIS",
            "id.dana" to "Pembayaran QRIS Anda sebesar Rp 50.000 berhasil",
            "com.bca" to "Pembayaran Anda sebesar Rp 50.000 berhasil",
            "id.dana" to "Transfer kamu sebesar Rp 50.000 berhasil",
            "ovo.id" to "Pembayaranmu sebesar Rp 50.000 berhasil"
        )) {
            assertNull(QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // Owner-receiving text still parses: you/your receiving and
        // possessive destinations naming the owner's own account
        // are the settled-incoming phrasing, not the payer forms.
        for (text in listOf(
            "You received Rp 50.000 via QRIS payment from BUDI",
            "QRIS payment received Rp 50.000, credited to your account",
            "Pembayaran QRIS Rp 50.000 dari BUDI berhasil " +
                "diterima ke rekening anda",
            "Transfer masuk Rp 50.000 dari BUDI ke rekening kamu"
        )) {
            val incoming = QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(incoming)
            assertEquals(50000L, requireNotNull(incoming).amountMinor)
        }
    }

    @Test
    fun promoOfferPushesNeverParseAsPayment() {
        // Promo/offer pushes from a real payment app carry the same
        // "qris"/"pembayaran" keywords and an Rp figure, but no money
        // has moved: the discount/voucher/offer amount used to parse
        // as money arriving and could auto-confirm a pending sale of
        // that amount.
        for ((pkg, text) in listOf(
            "id.dana" to "Promo QRIS! Diskon Rp 50.000 untuk pembayaran berikutnya",
            "com.bca" to "Penawaran spesial: pembayaran QRIS hingga Rp 50.000 bebas biaya",
            "id.dana" to "Voucher QRIS Rp 50.000 sudah masuk ke akun kamu",
            "com.gojek.merchant" to "Promo pembayaran QRIS Rp 25.000 untuk merchant baru",
            "ovo.id" to "Diskon pembayaran QRIS Rp 20.000 hari ini saja"
        )) {
            assertNull(QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A settled payment still parses, including one that mentions a
        // cashback figure (set aside, not a promo refusal).
        val settled = QrisNotificationParser.parse(
            packageName = "com.bca",
            title = null,
            content = "QRIS masuk Rp 50.000 dari BUDI. Cashback Rp 1.000",
            postTime = 1726400000000L
        )
        assertNotNull(settled)
        assertEquals(50000L, requireNotNull(settled).amountMinor)
    }

    @Test
    fun spaceGroupedAmountNeverTruncatesToFirstGroup() {
        // Some notifications group thousands with a space instead of a
        // dot ("Rp 50 000" is 50.000, "Rp 1 500 000" is 1.500.000).
        // The amount regex captured only the first group and dropped
        // the rest, reading those as 50-rupiah and 1-rupiah payments:
        // a wrong amount that could auto-confirm a mismatched sale.
        // The suffix form truncated the other way ("50 500 Rp" read
        // as 500). Like an abbreviated figure, a space-grouped figure
        // refuses rather than guessing which group is the amount; a
        // settled payment in that format falls back to manual
        // confirmation.
        for (text in listOf(
            "Pembayaran QRIS Rp 50 000 berhasil diterima",
            "Pembayaran QRIS Rp 1 500 000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u00A0000 berhasil diterima",
            "Pembayaran QRIS 50 500 Rp berhasil diterima"
        )) {
            assertNull(QrisNotificationParser.extractAmount(text))
            assertNull(QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A space-grouped labelled balance beside a real payment stays
        // set aside, like an abbreviated balance figure.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp 1 000 000. QRIS masuk Rp 50.000"))
        // A plain figure followed by a date, a year, or a phone number
        // is not space grouping and still parses.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 15/09 dari BUDI"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 2026 dari BUDI"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 081234567890"))
    }

    @Test
    fun nbspSeparatedAbbreviationNeverTruncatesToSmallFigure() {
        // The multiplier refusal matched only ASCII whitespace before
        // the abbreviation, but notifications also separate figure and
        // multiplier with a non-breaking/thin space (the same grouping
        // spaces the space-grouped guard recognises): "Rp 50\u00A0rb"
        // read as a 50-rupiah payment and "Rp 1\u202Fjt" as 1 rupiah.
        // A truncated figure is a wrong amount that could
        // auto-confirm a mismatched sale, so these refuse like the
        // ASCII-spaced spellings.
        for (text in listOf(
            "Pembayaran QRIS Rp 50\u00A0rb berhasil diterima",
            "Pembayaran QRIS Rp 50\u2009ribu berhasil diterima",
            "Pembayaran QRIS Rp 1\u202Fjt berhasil diterima",
            "Pembayaran QRIS Rp50\u00A0k berhasil diterima",
            "Pembayaran QRIS Rp 2\u00A0M berhasil diterima"
        )) {
            assertNull(QrisNotificationParser.extractAmount(text))
            assertNull(QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // An abbreviated labelled balance beside a real payment stays
        // set aside, and a non-breaking space before an ordinary word
        // after a plain figure is not a multiplier.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp 1\u00A0jt. QRIS masuk Rp 50.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000\u00A0dari BUDI"))
    }

    @Test
    fun invisibleAndUnicodeSpaceSeparatorsNeverTruncateFigure() {
        // The space-grouped and abbreviation refusals recognised only
        // ASCII space plus NBSP/thin/narrow NBSP as separators, but
        // notifications also group thousands with a tab, newline, em
        // space (U+2003) or ideographic space (U+3000), and carry
        // invisible format characters (zero-width space U+200B, soft
        // hyphen U+00AD) inside or after a figure. The amount regex
        // captured only the first group, so "Rp 50<TAB>000" and
        // "Rp 50<ZWSP>000" read as 50-rupiah payments, "Rp 5<ZWSP>0.000"
        // as 5 rupiah, and "Rp 50<ZWSP>rb" as 50 instead of refusing
        // the abbreviation: a wrong amount that could auto-confirm a
        // mismatched sale. The suffix form truncated the other way
        // ("50<EM SPACE>500 Rp" read as 500). Like the recognised
        // spellings, these refuse rather than guessing.
        for (text in listOf(
            "Pembayaran QRIS Rp 50\t000 berhasil diterima",
            "Pembayaran QRIS Rp 50\n000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u2003000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u3000000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u200B000 berhasil diterima",
            "Pembayaran QRIS Rp 5\u200B0.000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u00AD000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u200B.000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u200Brb berhasil diterima",
            "Pembayaran QRIS Rp 50\u2003rb berhasil diterima",
            "Pembayaran QRIS 50\u2003500 Rp berhasil diterima",
            "Pembayaran QRIS 50\u200B500 Rp berhasil diterima",
            "Pembayaran QRIS 1\u200B50.000 Rp berhasil diterima"
        )) {
            assertNull(QrisNotificationParser.extractAmount(text))
            assertNull(QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A tab-grouped labelled balance beside a real payment stays
        // set aside, and a unicode/invisible separator before an
        // ordinary word or a date after a plain figure is not
        // grouping and still parses.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp 1\t000\t000. QRIS masuk Rp 50.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000\u2003dari BUDI"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000\u200B dari BUDI"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000\n15/09 dari BUDI"))
    }

    // U+0130 (Latin capital I with dot above) lowercases to two
    // characters, so lowercasing the whole text shifts every later
    // index. The amount spans are computed on the original text, but
    // the balance/fee label check indexed into the lowercased copy:
    // enough U+0130 before a figure hid its "saldo" label, and a
    // balance-only figure read as a payment received -- an amount
    // that could auto-confirm a sale nobody paid. The same shift
    // could also make a real payment beside its balance figure
    // refuse as ambiguous. Labels must be read from the original
    // text at the original spans.
    @Test
    fun lengthChangingLowercaseDoesNotHideBalanceLabel() {
        val prefix = "\u0130".repeat(30)
        assertNull(QrisNotificationParser.parse(
            packageName = "com.bca",
            title = null,
            content = "$prefix QRIS diterima. Saldo Rp 50.000",
            postTime = 1726400000000L
        ))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "$prefix QRIS diterima Rp 50.000. Saldo Rp 1.000.000"))
    }

    // The balance/fee label check took only the clause after the
    // last '.', ',', ';', '|' or newline before a figure. But the
    // dot in the common "Rp." spelling is not a clause boundary,
    // and a comma/semicolon/newline between a label and its figure
    // ("Saldo akhir, Rp 50.000", a label line above the amount in
    // bigText) is apposition, not a new clause: in each spelling
    // the label was severed from its figure, so a balance-only
    // figure read as a payment received -- an amount that could
    // auto-confirm a sale nobody paid -- and a real payment beside
    // such a balance figure refused as ambiguous. A label after
    // the figure was likewise hidden by a leading comma/semicolon.
    @Test
    fun punctuationBetweenLabelAndFigureDoesNotHideNonPaymentLabel() {
        for (text in listOf(
            "QRIS diterima. Saldo Rp. 50.000",
            "QRIS diterima. Saldo akhir, Rp 50.000",
            "QRIS diterima. Saldo akhir; Rp 50.000",
            "QRIS diterima\nSaldo akhir\nRp 50.000",
            "QRIS diterima Rp 50.000, saldo akhir",
            "QRIS diterima Rp. 50.000; saldo akhir"
        )) {
            assertNull(QrisNotificationParser.parse(
                packageName = "com.bca",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A labelled balance beside a real payment stays set aside,
        // not ambiguous, in the same spellings.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000. Saldo akhir Rp. 1.050.000"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000, saldo akhir, Rp 1.050.000"))
        // The payment phrase "saldo masuk" with "Rp." still parses,
        // and a balance label in its own earlier sentence does not
        // taint the payment figure that follows it.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo masuk Rp. 50.000 dari BUDI"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo akhir. QRIS masuk Rp 50.000"))
    }

    // A wallet top-up is the owner funding their own e-wallet, not a
    // customer paying: DANA/OVO/GoPay notify it with the same
    // "berhasil"/"diterima"/"saldo masuk" payment keywords and a
    // round Rp figure, and only the spellings where "saldo" sits in
    // the figure's own clause were set aside as a balance figure.
    // "Top up DANA sebesar Rp 50.000 berhasil" therefore parsed as
    // money arriving and could auto-confirm a pending sale of that
    // amount against the owner's own money. Refusing is fail-safe:
    // a settled QRIS payment whose text mentions a top-up falls
    // back to manual confirmation.
    @Test
    fun walletTopUpNeverParsesAsPayment() {
        for ((pkg, text) in listOf(
            "id.dana" to
                "Top up DANA sebesar Rp 50.000 berhasil. Saldo masuk ke akun kamu",
            "ovo.id" to "Topup OVO Rp 50.000 berhasil diterima",
            "id.dana" to "Top-up berhasil Rp 100.000, dana masuk",
            "id.dana" to "Isi saldo DANA berhasil. Rp 50.000 diterima",
            "com.gojek.app" to "Top up GoPay Rp 50.000 berhasil, saldo masuk"
        )) {
            assertNull(QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A settled customer payment still parses.
        val settled = QrisNotificationParser.parse(
            packageName = "id.dana",
            title = null,
            content = "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
            postTime = 1726400000000L
        )
        assertNotNull(settled)
        assertEquals(50000L, requireNotNull(settled).amountMinor)
    }

    // Outgoing direction without an anda/kamu subject: the reject
    // phrases are subject-anchored ("anda membayar", "kamu kirim"),
    // so a subject-less "Transfer Rp 50.000 ke BUDI berhasil" or the
    // owner paying a merchant by QRIS scan ("Pembayaran QRIS
    // Rp 50.000 ke TOKO MAJU berhasil") matched only the payment
    // keywords and read as money arriving -- a phantom paid sale
    // auto-confirming a pending sale of the same amount. The
    // destination decides: ke/kepada/to a named other party is
    // money leaving, while ke rekening/saldo kamu (or to you/your
    // account) is the settled-incoming phrasing and still parses.
    @Test
    fun outgoingKeDirectionNeverParsesAsPayment() {
        for ((pkg, text) in listOf(
            "com.bca" to "Transfer Rp 50.000 ke $SENDER_NAME berhasil",
            "id.dana" to "Pembayaran QRIS Rp 50.000 ke TOKO MAJU berhasil",
            "com.bca" to "Transfer ke BUDI sebesar Rp 50.000 berhasil",
            "id.dana" to "Kirim uang Rp 50.000 ke BUDI berhasil",
            "com.bca" to "Mengirim Rp 50.000 ke BUDI, transaksi berhasil",
            "id.dana" to "Bayar QRIS Rp 50.000 ke TOKO MAJU berhasil",
            "com.bca" to "Pembayaran Rp 50.000 kepada TOKO MAJU berhasil",
            "com.bca" to
                "Rp 50.000 dibayarkan ke TOKO MAJU, pembayaran berhasil",
            "id.dana" to
                "Uang Rp 50.000 terkirim ke BUDI, transaksi berhasil",
            "com.bca" to "Dana keluar Rp 50.000, transaksi berhasil",
            "com.bca" to "Uang keluar Rp 50.000, pembayaran berhasil",
            "id.dana" to "QRIS payment sent Rp 50.000 to TOKO MAJU",
            "id.dana" to
                "You paid Rp 50.000 to TOKO MAJU. QRIS payment successful",
            "com.bca" to
                "Transfer Rp 50.000 ke rekening 1234567890 berhasil",
            "id.dana" to "Pembayaran ke TOKO MAJU Rp 50.000 berhasil " +
                "diterima oleh TOKO MAJU",
            "com.bca" to "Transfer Rp 50.000 ke saldo DANA BUDI berhasil"
        )) {
            assertNull(QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // Settled incoming phrasing still parses with the exact
        // amount, including ke/to destinations that name the
        // owner's own account.
        for ((pkg, text) in listOf(
            "com.bca" to "QRIS masuk Rp 50.000 ke rekening kamu",
            "id.dana" to
                "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
            "com.bca" to
                "Transfer masuk Rp 50.000 dari BUDI ke rekening kamu",
            "id.dana" to "Dana masuk Rp 50.000 ke saldo kamu",
            "com.bca" to
                "BUDI mengirim Rp 50.000 ke kamu, dana masuk diterima",
            "id.dana" to "Payment received Rp 50.000 from BUDI via QRIS",
            "com.bca" to "Pembayaran QRIS dari BUDI Rp 50.000 " +
                "diterima, masuk ke saldo",
            "id.dana" to
                "Pembayaran QRIS Rp 50.000 masuk ke saldo kamu berhasil",
            "id.dana" to "QRIS payment received Rp 50.000, " +
                "credited to your account",
            "com.bca" to "Pembayaran QRIS Rp 50.000 dari BUDI berhasil " +
                "diterima ke rekening anda"
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(settled)
            assertEquals(50000L, requireNotNull(settled).amountMinor)
        }
    }

    @Test
    fun outgoingSpendNeverParsesAsPayment() {
        // Money leaving with no ke/to destination: bill payments,
        // belanja, withdraw/cash out, isi ulang (a top-up by
        // another name) and cicilan/angsuran all carry the
        // pembayaran/berhasil/qris payment keywords and matched
        // no refusal, so the owner's own spend read as money
        // arriving and could auto-confirm a pending sale.
        for ((pkg, text) in listOf(
            "id.dana" to "Pembayaran PLN Rp 50.000 berhasil",
            "com.bca" to "Pembayaran listrik sebesar Rp 50.000 berhasil",
            "id.dana" to "Pembayaran BPJS Kesehatan Rp 50.000 berhasil",
            "com.bca" to "Pembayaran pajak Rp 50.000 berhasil",
            "com.bca" to "Pembayaran kartu kredit Rp 50.000 berhasil",
            "id.dana" to "Belanja QRIS Rp 50.000 berhasil",
            "id.dana" to "Belanja online Rp 50.000 berhasil",
            "ovo.id" to "Withdraw Rp 50.000 berhasil",
            "id.dana" to "Cash out Rp 50.000 berhasil",
            "id.dana" to "Isi ulang e-money Rp 50.000 berhasil",
            "com.bca" to "Pembayaran cicilan Rp 50.000 berhasil",
            "com.bca" to "Angsuran Rp 50.000 berhasil dibayar"
        )) {
            assertNull(QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // Settled incoming phrasing still parses with the exact
        // amount, including a text that merely mentions belanja
        // without a spend form after it.
        for ((pkg, text) in listOf(
            "id.dana" to
                "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
            "com.bca" to "QRIS masuk Rp 50.000 dari BUDI",
            "com.bca" to "QRIS masuk Rp 50.000 dari BUDI untuk belanja",
            "id.dana" to "Dana masuk Rp 50.000 via QRIS",
            "com.bca" to
                "Transfer masuk Rp 50.000 dari BUDI ke rekening kamu"
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(settled)
            assertEquals(50000L, requireNotNull(settled).amountMinor)
        }
    }

    @Test
    fun debtRepaymentNeverParsesAsPayment() {
        // Debt repayment is the same money-out family as the
        // cicilan/angsuran and kartu kredit forms already refused
        // above, but the plain loan/debt nouns were missing from
        // the pembayaran list: "Pembayaran pinjaman Rp 50.000
        // berhasil" from the owner's own bank app matched only the
        // pembayaran/berhasil payment keywords, named no ke
        // destination, and read as money arriving, so repaying a
        // loan could auto-confirm a pending sale of that amount
        // that nobody paid.
        for ((pkg, text) in listOf(
            "com.bca" to "Pembayaran pinjaman Rp 50.000 berhasil",
            "id.co.bri.brimo" to
                "Pembayaran pinjaman sebesar Rp 50.000 berhasil",
            "com.bca" to "Pembayaran kredit Rp 50.000 berhasil",
            "id.dana" to "Pembayaran utang Rp 50.000 berhasil",
            "com.bca" to "Pembayaran hutang Rp 50.000 berhasil"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // Settled incoming phrasing still parses with the exact
        // amount.
        for ((pkg, text) in listOf(
            "id.dana" to
                "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
            "com.bca" to "QRIS masuk Rp 50.000 dari BUDI",
            "com.bca" to
                "Transfer masuk Rp 50.000 dari BUDI ke rekening kamu"
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(text, settled)
            assertEquals(text, 50000L, requireNotNull(settled).amountMinor)
        }
    }

    @Test
    fun separatorGroupedAmountNeverTruncatesToFirstGroup() {
        // Thousands grouped with a dash, slash, underscore or
        // apostrophe ("Rp 50-000" is 50.000), and exponent forms
        // ("Rp 5e4"), captured only the first group and dropped the
        // rest, reading those as 50-rupiah and 5-rupiah payments --
        // the same truncation the space-grouped guard refuses. The
        // suffix form truncated the other way ("50/500 Rp" read as
        // 500, "5e4 Rp" as 4). Like a space-grouped figure, these
        // refuse rather than guessing which group is the amount; a
        // settled payment in that format falls back to manual
        // confirmation.
        for (text in listOf(
            "Pembayaran QRIS Rp 50-000 berhasil diterima",
            "Pembayaran QRIS Rp 50/000 berhasil diterima",
            "Pembayaran QRIS Rp 50_000 berhasil diterima",
            "Pembayaran QRIS Rp 50'000 berhasil diterima",
            "Pembayaran QRIS Rp 5e4 berhasil diterima",
            "Pembayaran QRIS 50/500 Rp berhasil diterima",
            "Pembayaran QRIS 5e4 Rp berhasil diterima"
        )) {
            assertNull(QrisNotificationParser.extractAmount(text))
            assertNull(QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A separator-grouped labelled balance beside a real payment
        // stays set aside, like a space-grouped balance figure.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp 1-000-000. QRIS masuk Rp 50.000"))
        // The exact-amount notation and a dash-separated date after a
        // plain figure are not grouping and still parse.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000,- diterima"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000-15/09 dari BUDI"))
    }

    @Test
    fun colonAndDashGroupedAmountNeverTruncatesToFirstGroup() {
        // The separator-grouped guard above spelled only -/_' : a
        // colon, semicolon, en/em dash, unicode minus, middle dot
        // or bullet grouping the thousands ("Rp 50:000" is 50.000)
        // captured only the first group and read as a 50-rupiah
        // payment, and the suffix form ("50:500 Rp") read as 500 --
        // either could auto-confirm a small pending sale against a
        // payment that was never for that amount. Like the other
        // separator-grouped figures these refuse rather than
        // guessing which group is the amount; a settled payment in
        // that format falls back to manual confirmation.
        for (text in listOf(
            "Pembayaran QRIS Rp 50:000 berhasil diterima",
            "Pembayaran QRIS Rp 50;000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u2013000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u2014000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u2212000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u00B7000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u2022000 berhasil diterima",
            "Pembayaran QRIS 50:500 Rp berhasil diterima",
            "Pembayaran QRIS 50;500 Rp berhasil diterima",
            "Pembayaran QRIS 50\u2013500 Rp berhasil diterima",
            "Pembayaran QRIS 50\u00B7500 Rp berhasil diterima"
        )) {
            assertNull(text, QrisNotificationParser.extractAmount(text))
            assertNull(text, QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A colon-grouped labelled balance beside a real payment
        // stays set aside, like a dash-grouped balance figure.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp 1:000:000. QRIS masuk Rp 50.000"))
        // A time or a clause separator after a plain figure is not
        // grouping and still parses.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 dari BUDI pukul 13:00"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000 dari BUDI; ref 123456"))
    }

    @Test
    fun unicodeWhitespaceDoesNotHideRejectPhrases() {
        // Bank notifications carry NBSP and friends as word
        // separators (the amount guards and the bus normalize
        // already treat them so), but the keyword scan matched
        // reject phrases with ASCII spaces only: a negated or
        // outgoing text joining its reject phrase with NBSP, an
        // em space, or a zero-width space still contained the
        // payment keywords ("qris", "diterima", "berhasil") and
        // read as money arriving, auto-confirming a pending sale
        // against money that never arrived or already left.
        for (text in listOf(
            "Pembayaran QRIS Rp 50.000 tidak\u00A0diterima",
            "Pembayaran QRIS Rp 50.000 tidak\u200Bditerima",
            "QRIS Rp 50.000 belum\u2003masuk",
            "Anda\u00A0membayar Rp 50.000. Transaksi berhasil.",
            "Transfer Rp 50.000 ke\u00A0BUDI berhasil",
            "Pembayaran QRIS Rp 50.000 ke\u2003TOKO MAJU berhasil"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = "com.bca",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // The same normalization recognises an incoming phrase
        // joined by NBSP, and a settled text using "tidak" for
        // something else still parses.
        val settled = QrisNotificationParser.parse(
            packageName = "com.bca",
            title = null,
            content = "Transfer\u00A0masuk Rp 50.000 dari $SENDER_NAME",
            postTime = 1726400000000L
        )
        assertNotNull(settled)
        assertEquals(50000L, requireNotNull(settled).amountMinor)
        assertNotNull(QrisNotificationParser.parse(
            packageName = "com.bca",
            title = null,
            content = "QRIS masuk Rp 50.000 diterima, tidak ada biaya admin",
            postTime = 1726400000000L
        ))
    }

    @Test
    fun zeroWidthInsideWordsDoesNotHideRejectPhrases() {
        // Twin of the Rust parser's obfuscated-reject test: a
        // zero-width format character inside a word is ambiguous --
        // spaced, it separates joined words ("isi\u200Bsaldo" ->
        // "isi saldo"); stripped, it rejoins a split word
        // ("mem\u200Bbayar" -> "membayar"). The scan used to keep
        // only the spaced reading, so "Anda mem\u200Bbayar
        // Rp 50.000. Transaksi berhasil." and a split "ga\u200Cgal"
        // matched no reject phrase while still carrying the plain
        // payment keywords, and money that left (or never settled)
        // read as money arriving. Both readings are scanned now;
        // either one matching a refusal refuses. Refusing is
        // fail-safe: manual confirmation.
        for (text in listOf(
            // Split outgoing subject/auxiliary forms, no ke
            // destination for the direction pattern to catch.
            "Anda mem\u200Bbayar Rp 50.000. Transaksi berhasil.",
            "Anda sudah mem\u00ADbayar Rp 50.000, transaksi berhasil",
            "Kamu mengi\u2060rim Rp 50.000. Transaksi berhasil.",
            // Split non-settled / negated / promo words.
            "Pembayaran QRIS Rp 50.000 ga\u200Cgal",
            "Pembayaran QRIS Rp 50.000 tidak diter\u200Bima",
            "Pembayaran QRIS Rp 50.000 pro\uFEFFmo",
            // Split direction phrase and verb.
            "Transfer ke\u200Bluar Rp 50.000 berhasil",
            "Trans\u200Bfer Rp 50.000 ke BUDI berhasil",
            // Top-up split both ways: joined words separated by
            // the format character, and one word split by it.
            "Top\u200Bup DANA Rp 50.000 berhasil diterima",
            "Topu\u200Bp DANA Rp 50.000 berhasil diterima",
            "Isi\u200Bsaldo OVO Rp 50.000 berhasil diterima",
            "Isi sal\u200Bdo OVO Rp 50.000 berhasil diterima",
            // Split outgoing spend.
            "Belan\u200Bja QRIS Rp 50.000 berhasil"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A settled incoming payment still parses when its own
        // words carry the same characters, including a payment
        // keyword split by one: normalisation must not refuse
        // money that did arrive.
        val settled = QrisNotificationParser.parse(
            packageName = "id.dana",
            title = null,
            content = "QRIS\u00A0masuk Rp 50.000 dari BUDI berhasil diterima",
            postTime = 1726400000000L
        )
        assertNotNull(settled)
        assertEquals(50000L, requireNotNull(settled).amountMinor)
        val splitKeyword = QrisNotificationParser.parse(
            packageName = "id.dana",
            title = null,
            content = "Dana diter\u200Bima Rp 50.000 dari BUDI",
            postTime = 1726400000000L
        )
        assertNotNull(splitKeyword)
        assertEquals(50000L, requireNotNull(splitKeyword).amountMinor)
    }

    @Test
    fun exoticWhitespaceInsideWordsDoesNotHideRejectPhrases() {
        // Exotic whitespace (NBSP and friends) is ambiguous like a
        // zero-width format character: between words it separates
        // ("tidak\u00A0diterima", pinned above), inside a word it
        // splits. Both scan readings spaced it, so an NBSP split
        // inside a reject word ("ga\u00A0gal") matched no refusal
        // while the plain payment keywords still matched, and a
        // failed / negated / outgoing / promo text read as money
        // arriving and could auto-confirm a pending sale. A
        // refusal-only joined reading removes exotic whitespace
        // outright; the payment keyword is not read from it, so
        // acceptance never widens. The Rust twin carries the same
        // reading (exotic_joined_variant).
        for (text in listOf(
            // Split non-settled / negated / promo words.
            "Pembayaran QRIS Rp 50.000 ga\u00A0gal",
            "Pembayaran QRIS Rp 50.000 tidak diter\u00A0ima",
            "Pembayaran QRIS Rp 50.000 belum diteri\u202Fma",
            "Pembayaran QRIS Rp 50.000 pro\u2003mo",
            "QRIS Rp 50.000 pen\u3000ding",
            // Split outgoing subject form, no ke destination.
            "Anda memba\u00A0yar Rp 50.000. Transaksi berhasil.",
            // Split top-up and outgoing-spend words.
            "Isi sal\u00A0do OVO Rp 50.000 berhasil diterima",
            "Belan\u00A0ja QRIS Rp 50.000 berhasil"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // Settled incoming text carrying the same characters
        // between words still parses: joining exotic whitespace
        // must not invent a refusal out of a payer name or a
        // "tidak ada biaya" aside.
        val settled = QrisNotificationParser.parse(
            packageName = "com.bca",
            title = null,
            content = "Transfer masuk Rp 50.000 dari BUDI\u00A0SANTOSO " +
                "berhasil diterima",
            postTime = 1726400000000L
        )
        assertNotNull(settled)
        assertEquals(50000L, requireNotNull(settled).amountMinor)
        assertNotNull(QrisNotificationParser.parse(
            packageName = "com.bca",
            title = null,
            content = "QRIS masuk Rp 50.000 diterima, " +
                "tidak\u00A0ada\u00A0biaya admin",
            postTime = 1726400000000L
        ))
    }

    @Test
    fun unicodeWhitespaceBetweenCurrencyTokenAndFigureParses() {
        // Bank notifications separate the currency token from the
        // figure with NBSP and friends (the typographic spelling),
        // but the amount regexes spelled the gap with the ASCII-only
        // Java \s, so "Rp" + NBSP + "50.000" matched no candidate
        // at all: a settled payment read as no amount and fell back
        // to manual confirmation, while the Rust twin (whose \s is
        // Unicode whitespace) parsed it. The gap is now the same
        // Unicode whitespace set in prefix, signed, and suffix form.
        for ((text, amount) in listOf(
            "QRIS masuk Rp\u00A050.000 dari BUDI" to 50000L,
            "QRIS masuk Rp\u202F50.000 dari BUDI" to 50000L,
            "QRIS masuk Rp\u200350.000 dari BUDI" to 50000L,
            "QRIS masuk Rp\u008550.000 dari BUDI" to 50000L,
            "QRIS masuk IDR\u00A050.000 dari BUDI" to 50000L,
            "QRIS masuk 50.000\u00A0Rp dari BUDI" to 50000L,
            "QRIS masuk 50.000\u2003IDR dari BUDI" to 50000L
        )) {
            assertEquals(text, amount,
                QrisNotificationParser.extractAmount(text))
            val parsed = QrisNotificationParser.parse(
                packageName = "com.bca",
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(text, parsed)
            assertEquals(text, amount, requireNotNull(parsed).amountMinor)
        }
        // Widening the gap does not widen acceptance past the
        // guards: a Unicode-separated signed figure still poisons,
        // and grouped/abbreviated figures still refuse rather than
        // truncating. A format character in the gap stays refused,
        // as in the Rust twin.
        for (text in listOf(
            "QRIS masuk Rp\u00A0-50.000 berhasil",
            "QRIS masuk Rp -\u00A050.000 berhasil",
            "QRIS masuk -Rp\u00A050.000 berhasil",
            "QRIS masuk -50.000\u00A0Rp berhasil",
            "QRIS masuk Rp\u00A0-50.000, Rp 50.000 berhasil",
            "Pembayaran QRIS Rp\u00A050 000 berhasil diterima",
            "Pembayaran QRIS Rp\u00A050rb berhasil diterima",
            "Pembayaran QRIS Rp\u00A050-000 berhasil diterima",
            "QRIS masuk Rp\u200B50.000 dari BUDI"
        )) {
            assertNull(text, QrisNotificationParser.extractAmount(text))
            assertNull(text, QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A labelled balance in the same spelling beside a real
        // payment stays set aside.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp\u00A01.000.000. QRIS masuk Rp 50.000"))
    }

    // Passive outgoing forms with a ke destination: the direction
    // verbs listed dibayarkan/terkirim but not dibayar/dikirim, so
    // "Dana Rp 50.000 berhasil dikirim ke BUDI" and "Rp 50.000
    // berhasil dibayar ke TOKO MAJU" matched only the payment
    // keywords and read as money arriving -- the owner paying out
    // could auto-confirm a pending sale of the same amount. The
    // destination still decides: dibayar oleh <payer> (paid BY the
    // customer) and dikirim ke rekening kamu (sent to the owner's
    // own account) are settled-incoming phrasing and still parse.
    @Test
    fun passiveOutgoingKeDirectionNeverParsesAsPayment() {
        for ((pkg, text) in listOf(
            "com.bca" to
                "Dana Rp 50.000 berhasil dikirim ke $SENDER_NAME, " +
                "transaksi berhasil",
            "id.dana" to
                "Rp 50.000 berhasil dibayar ke TOKO MAJU, " +
                "pembayaran berhasil",
            "com.bca" to
                "Uang Rp 50.000 dikirimkan ke BUDI, transaksi berhasil",
            "com.bca" to
                "Rp 50.000 telah dikirim ke rekening BUDI, " +
                "pembayaran berhasil",
            "id.dana" to
                "Pembayaran QRIS Rp 50.000 dibayarkan ke TOKO MAJU " +
                "berhasil"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        for ((pkg, text) in listOf(
            "id.dana" to
                "Pembayaran QRIS Rp 50.000 dibayar oleh BUDI, " +
                "berhasil diterima",
            "com.bca" to
                "Dana Rp 50.000 dikirim ke rekening kamu, " +
                "transaksi berhasil",
            "com.bca" to "QRIS masuk Rp 50.000 dari BUDI"
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(text, settled)
            assertEquals(50000L, requireNotNull(settled).amountMinor)
        }
    }

    // A signed figure with an invisible format character between
    // sign and figure ("-\u200BRp 50.000", "-\u200D50.000 Rp"):
    // the sign check looked only at the immediately preceding
    // character, so the format character hid the minus and a
    // debit figure read as money arriving, auto-confirming a
    // pending sale against money that left. The plain signed
    // form already refused; a spaced dash stays punctuation and
    // a format character elsewhere in settled text still parses.
    @Test
    fun signedFigureBehindFormatCharNeverParsesAsPayment() {
        for ((pkg, text) in listOf(
            "id.dana" to "Pembayaran QRIS -\u200BRp 50.000 berhasil",
            "id.dana" to "Pembayaran QRIS -\uFEFFRp 50.000 berhasil",
            "com.bca" to "Pembayaran QRIS \u2212\u200BRp 50.000 berhasil",
            "com.bca" to "Pembayaran -\u200D50.000 Rp berhasil",
            "id.dana" to "Pembayaran QRIS -\u00AD\u2060Rp 50.000 berhasil"
        )) {
            assertNull(text, QrisNotificationParser.extractAmount(text))
            assertNull(text, QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        for ((pkg, text, amount) in listOf(
            Triple("com.bca", "QRIS masuk Rp 50.000 dari BUDI", 50000L),
            Triple("com.bca", "- Rp 50.000 QRIS masuk dari BUDI", 50000L),
            Triple("com.bca", "QRIS\u200B masuk Rp 50.000 dari BUDI", 50000L)
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(text, settled)
            assertEquals(text, amount, requireNotNull(settled).amountMinor)
        }
    }

    // Expense / balance-decrease phrasing with no destination:
    // "Pengeluaran QRIS Rp 50.000 berhasil" (the owner spending
    // from the same e-wallet the POS listens to) and "Pembayaran
    // QRIS Rp 50.000 berhasil, saldo berkurang" carry the
    // qris/pembayaran/berhasil payment keywords, name no ke
    // destination, and matched no reject phrase, so money that
    // left read as money arriving and could auto-confirm a
    // pending sale of that amount. Refusing is fail-safe: a
    // settled payment whose text also mentions an expense or a
    // decrease falls back to manual confirmation.
    @Test
    fun expenseAndBalanceDecreaseNeverParsesAsPayment() {
        for ((pkg, text) in listOf(
            "id.dana" to "Pengeluaran QRIS Rp 50.000 berhasil",
            "com.bca" to
                "Pengeluaran sebesar Rp 50.000, transaksi berhasil",
            "id.dana" to "Pengeluaranmu Rp 50.000, pembayaran berhasil",
            "id.dana" to
                "Pembayaran QRIS Rp 50.000 berhasil, saldo berkurang",
            "com.bca" to "Dana berkurang Rp 50.000, transaksi berhasil"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        for ((pkg, text) in listOf(
            "id.dana" to
                "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
            "com.bca" to "QRIS masuk Rp 50.000 dari BUDI",
            "com.bca" to
                "Transfer masuk Rp 50.000 dari BUDI ke rekening kamu"
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(text, settled)
            assertEquals(50000L, requireNotNull(settled).amountMinor)
        }
    }

    @Test
    fun ignoresUnrelatedNotifications() {
        val chatResult = QrisNotificationParser.parse(
            packageName = "com.whatsapp",
            title = "WhatsApp",
            content = "Halo apa kabar? Apakah ada diskon hari ini?"
        )
        assertNull(chatResult)
    }

    // Invisible format characters beyond the enumerated zero-width
    // set: the left-to-right / right-to-left marks (U+200E/U+200F),
    // bidi embeddings and isolates (U+202A-U+202E, U+2066-U+2069)
    // and the Arabic letter mark (U+061C) are just as invisible as
    // U+200B, but the scan variants and amount guards listed only
    // U+00AD/U+200B-U+200D/U+2060/U+FEFF. A reject or outgoing word
    // split by one of them ("ga<LRM>gal", "Anda memba<isolate>yar")
    // evaded every refusal while the plain payment keywords still
    // matched, so a failed or outgoing payment read as money
    // arriving; inside a figure ("Rp 50<LRM>.000", "Rp 50<ALM>rb",
    // "-<RLM>Rp 50.000", "50<embedding>500 Rp") the capture
    // truncated to 50/500 or lost its sign, confirming the wrong
    // sale. Every Unicode format character (category Cf) must be
    // treated alike. Refusing is fail-safe.
    @Test
    fun formatCharactersBeyondZeroWidthSetNeverHideRefusalsOrTruncate() {
        for ((pkg, text) in listOf(
            "com.bca" to "Pembayaran QRIS Rp 50.000 ga\u200Egal",
            "com.bca" to
                "Anda memba\u2066yar Rp 50.000, transaksi berhasil",
            "com.bca" to "Dana masuk Rp 50\u200E.000 dari BUDI",
            "id.dana" to "Dana masuk Rp 50\u061Crb dari BUDI",
            "com.bca" to "Dana masuk -\u200FRp 50.000 dari BUDI",
            "com.bca" to "Dana masuk 50\u202A500 Rp dari BUDI"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        assertNull(QrisNotificationParser.extractAmount(
            "Dana masuk Rp 50\u200E.000 dari BUDI"))
        for ((pkg, text) in listOf(
            "com.bca" to "QRIS\u200E masuk Rp 50.000 dari BUDI",
            "com.bca" to "QRIS masuk Rp 50.000 dari BUDI\u200E"
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(text, settled)
            assertEquals(text, 50000L, requireNotNull(settled) { text }.amountMinor)
        }
    }

    // The outgoing-direction window must span the date, time and
    // reference number bank texts put between the verb and the
    // destination: at the old 80-character bound this long form
    // evaded the refusal, matched only the pembayaran/berhasil
    // payment keywords, and read money the owner paid a merchant
    // as money arriving -- auto-confirming a pending sale of that
    // amount. The settled long form naming the owner account as
    // destination, and a destination in the next sentence, still
    // parse: widening the window only widens refusal within the
    // clause, never acceptance.
    @Test
    fun outgoingDestinationBeyondShortWindowStillRefuses() {
        for (text in listOf(
            "Pembayaran QRIS sebesar Rp 50.000 pada 01/01/2027 " +
                "pukul 13.00 dengan nomor referensi 123456789012 " +
                "ke TOKO MAJU berhasil",
            "Transfer Rp 1.500.000 pada 01 Januari 2027 pukul " +
                "13:00:45 WIB dari rekening 1234567890 dengan " +
                "nomor referensi FT27001123456789 ke BUDI " +
                "SANTOSO berhasil"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = "com.bca",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        for (text in listOf(
            "Pembayaran QRIS Rp 50.000 diterima dari BUDI pada " +
                "01/01/2027 pukul 13.00 dengan nomor referensi " +
                "123456789012, dana masuk ke rekening anda",
            "Pembayaran QRIS Rp 50.000 diterima dari BUDI. " +
                "Dana diteruskan ke BUDI untuk belanja."
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = "com.bca",
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(text, settled)
            assertEquals(text, 50000L, requireNotNull(settled) { text }.amountMinor)
        }
    }

    @Test
    fun unicodeSeparatorAndDigitContinuationNeverTruncatesFigure() {
        // The separator-grouped guard enumerated ASCII and a few
        // dash/dot spellings, so the same thousands grouping spelled
        // with a typographic apostrophe, a fullwidth colon or
        // semicolon, an Arabic thousands separator, a one-dot leader
        // or another punctuation/symbol character ("Rp 50\u2019000"
        // is 50.000) captured only the first group and read as a
        // 50-rupiah payment, and the suffix form ("50\u2019500 Rp")
        // read as 500. A figure continuing in non-ASCII digits
        // ("Rp 50" + fullwidth or Arabic-Indic zeros) truncated the
        // same way. Either could auto-confirm a small pending sale
        // against a payment that was never for that amount, so
        // these refuse rather than guessing which group is the
        // amount; a settled payment in that format falls back to
        // manual confirmation.
        for (text in listOf(
            "Pembayaran QRIS Rp 50\u2019000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u02BC000 berhasil diterima",
            "Pembayaran QRIS Rp 50\uFF1A000 berhasil diterima",
            "Pembayaran QRIS Rp 50\uFF1B000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u066C000 berhasil diterima",
            "Pembayaran QRIS Rp 50\u2024000 berhasil diterima",
            "Pembayaran QRIS Rp 50|000 berhasil diterima",
            "Pembayaran QRIS Rp 50~000 berhasil diterima",
            "Pembayaran QRIS Rp 50+000 berhasil diterima",
            "Pembayaran QRIS Rp 50`000 berhasil diterima",
            "Pembayaran QRIS Rp 50\\000 berhasil diterima",
            "Pembayaran QRIS Rp 50\uFF10\uFF10\uFF10 berhasil diterima",
            "Pembayaran QRIS Rp 50\u0660\u0660\u0660 berhasil diterima",
            "Pembayaran QRIS 50\u2019500 Rp berhasil diterima",
            "Pembayaran QRIS 50\uFF1A500 Rp berhasil diterima",
            "Pembayaran QRIS \uFF15\uFF10" + "500 Rp berhasil diterima"
        )) {
            assertNull(text, QrisNotificationParser.extractAmount(text))
            assertNull(text, QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        // A typographic-separator labelled balance beside a real
        // payment stays set aside, like a dash-grouped balance.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "Saldo Rp 1\u2019000\u2019000. QRIS masuk Rp 50.000"))
        // Punctuation after a plain figure that does not group a
        // three-digit continuation still parses: the exact-amount
        // notation, a closing parenthesis, and a time.
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk Rp 50.000,- diterima"))
        assertEquals(50000L, QrisNotificationParser.extractAmount(
            "QRIS masuk (Rp 50.000) dari BUDI pukul 13:00"))
    }

    @Test
    fun subjectlessCompletedOutgoingFormsNeverParseAsPayment() {
        // The subject pattern anchors anda/kamu (or you) before the
        // payer verb, but e-wallet and bank titles routinely drop
        // the subject: "Berhasil membayar Rp 50.000 via QRIS",
        // "Pembayaran QRIS berhasil dilakukan sebesar Rp 50.000"
        // and "Successfully paid ..." name no destination for the
        // direction pattern either, so money the owner just paid
        // out matched only the qris/berhasil payment keywords and
        // read as money arriving -- auto-confirming a pending
        // sale of that amount. "Sukses" as the auxiliary
        // ("Anda sukses membayar ...") evaded the subject pattern
        // the same way. Refusing is fail-safe: a settled text in
        // one of these shapes falls back to manual confirmation,
        // while the received forms below still parse.
        for ((pkg, text) in listOf(
            "id.dana" to "Berhasil membayar Rp 50.000 via QRIS",
            "id.dana" to
                "Berhasil melakukan pembayaran QRIS sebesar Rp 50.000",
            "ovo.id" to
                "Berhasil mengirim Rp 50.000, transaksi berhasil",
            "id.dana" to "Berhasil transfer Rp 50.000",
            "com.bca" to
                "Sukses membayar Rp 50.000 via QRIS, pembayaran berhasil",
            "com.bca" to
                "Anda sukses membayar Rp 50.000, transaksi berhasil",
            "id.dana" to
                "Pembayaran QRIS berhasil dilakukan sebesar Rp 50.000",
            "com.bca" to
                "Pembayaran telah dilakukan sebesar Rp 50.000, " +
                "transaksi berhasil",
            "id.dana" to
                "Successfully paid Rp 50.000 via QRIS, payment received",
            "id.dana" to
                "Payment successfully made: Rp 50.000 via QRIS"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        for (text in listOf(
            "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
            "Dana berhasil masuk Rp 50.000 dari BUDI",
            "Transfer masuk Rp 50.000 dari BUDI, transaksi berhasil",
            "Transaksi QRIS sebesar Rp 50.000 berhasil"
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(text, settled)
            assertEquals(text, 50000L, requireNotNull(settled).amountMinor)
        }
    }

    @Test
    fun paymentRequestNeverParsesAsPayment() {
        // E-wallet and bank apps push payment requests with the
        // same qris/pembayaran keywords and a round Rp figure as a
        // settled payment, but no money has moved: the request is
        // still unpaid, so reading it as money arriving could
        // auto-confirm a pending sale of that amount. Refusing is
        // fail-safe: a settled text that also mentions a request
        // falls back to manual confirmation, while plain settled
        // forms below still parse.
        for ((pkg, text) in listOf(
            "id.dana" to
                "Permintaan pembayaran QRIS sebesar Rp 50.000 dari BUDI",
            "com.gojek.app" to
                "BUDI meminta pembayaran Rp 50.000, selesaikan sekarang",
            "id.dana" to
                "BUDI meminta Rp 50.000 untuk pembayaran QRIS",
            "ovo.id" to "Payment request Rp 50.000 via QRIS",
            "com.bca" to
                "Permintaan transfer masuk Rp 50.000 dari BUDI"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        for (text in listOf(
            "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
            "Dana masuk Rp 50.000 dari BUDI"
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(text, settled)
            assertEquals(text, 50000L, requireNotNull(settled) { text }.amountMinor)
        }
    }


    @Test
    fun scheduledSettlementNeverParsesAsPayment() {
        // Merchant/bank apps also announce a settlement that is only
        // scheduled: the money is promised for tomorrow (or a named
        // date), not received yet, but the text carries the same
        // qris/pembayaran/diterima keywords and round Rp figure as a
        // settled payment, so it read as money arriving and could
        // auto-confirm a pending sale before any money is received
        // -- goods released against a promise that may still fail
        // or be reversed before the scheduled credit. Refusing is
        // fail-safe: a settled text that also mentions a schedule
        // falls back to manual confirmation, while plain settled
        // forms below still parse.
        for ((pkg, text) in listOf(
            "id.dana" to
                "Pembayaran QRIS Rp 50.000 dijadwalkan masuk besok",
            "id.dana" to
                "Pembayaran QRIS Rp 50.000 akan diterima besok",
            "com.bca" to
                "Settlement pembayaran QRIS Rp 50.000 terjadwal " +
                "pada 3 Januari",
            "ovo.id" to
                "QRIS payment Rp 50.000 will be settled tomorrow",
            "ovo.id" to
                "QRIS payment Rp 50.000 scheduled for settlement " +
                "tomorrow",
            "id.dana" to
                "Dana pembayaran QRIS Rp 50.000 akan dicairkan besok"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        for (text in listOf(
            "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
            "Pembayaran QRIS Rp 50.000 diterima sesuai jadwal dari BUDI"
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(text, settled)
            assertEquals(text, 50000L, requireNotNull(settled).amountMinor)
        }
    }

    @Test
    fun boundQualifiedAmountNeverParsesAsExactPayment() {
        // A bound or approximate figure ("hingga Rp 50.000" up to,
        // "minimal/lebih dari Rp 50.000" at least, "sekitar/kurang
        // lebih Rp 50.000" approximately, "Rp 50.000 atau lebih")
        // names a limit or an estimate, not the amount that
        // settled, but it carries the same qris/pembayaran/diterima
        // keywords and round Rp figure as a settled payment, so it
        // read as exactly Rp 50.000 arriving and could auto-confirm
        // a pending sale of that amount against money that may be
        // less, more, or never paid at all. Refusing is fail-safe:
        // a settled text that also carries a bound figure falls
        // back to manual confirmation, while the plain settled
        // forms below -- including bound words that do not qualify
        // the figure -- still parse.
        for ((pkg, text) in listOf(
            "id.dana" to
                "Pembayaran QRIS berhasil, dapatkan hingga Rp 50.000",
            "com.bca" to
                "Dana masuk lebih dari Rp 50.000 dari BUDI SANTOSO",
            "id.dana" to
                "Pembayaran QRIS diterima minimal Rp 50.000",
            "com.bca" to
                "QRIS masuk sekitar Rp 50.000 dari BUDI",
            "id.dana" to
                "Dana masuk kurang lebih Rp 50.000 dari BUDI",
            "com.bca" to
                "Pembayaran QRIS maksimal Rp 50.000 diterima",
            "id.dana" to
                "Pembayaran QRIS Rp 50.000 atau lebih diterima",
            "ovo.id" to
                "QRIS payment received at least Rp 50.000"
        )) {
            assertNull(text, QrisNotificationParser.parse(
                packageName = pkg,
                title = null,
                content = text,
                postTime = 1726400000000L
            ))
        }
        for (text in listOf(
            "Pembayaran QRIS Rp 50.000 berhasil diterima dari BUDI",
            "Dana masuk Rp 50.000, lebih cepat dari biasanya",
            "Pembayaran QRIS Rp 50.000 diterima, minimalisir biaya"
        )) {
            val settled = QrisNotificationParser.parse(
                packageName = "id.dana",
                title = null,
                content = text,
                postTime = 1726400000000L
            )
            assertNotNull(text, settled)
            assertEquals(text, 50000L, requireNotNull(settled).amountMinor)
        }
    }

}
