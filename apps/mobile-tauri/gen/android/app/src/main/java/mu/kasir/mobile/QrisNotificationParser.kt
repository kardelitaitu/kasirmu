package mu.kasir.mobile

data class ParsedQrisPayment(
    val provider: String,
    val amountMinor: Long,
    val amountFormatted: String,
    val rawText: String,
    val packageName: String,
    val timestamp: Long,
    // Extracted sender / customer name or phone number, if present
    // (Rust BankNotification.sender_name).
    val senderName: String? = null
)

/**
 * Parses push notification content from Indonesian banking and e-wallet apps
 * to extract settled QRIS payments with zero payment gateway MDR fees.
 *
 * Twin of the Rust parser in `crates/qris-core/src/notification.rs`:
 * same package allowlist with exact case-sensitive matching, same
 * payment and reject phrasing (non-settled, negated, promo, and
 * plain outgoing forms), abbreviated-amount refusal, wallet top-up
 * refusal, and outgoing direction/spend/auxiliary-subject refusal.
 * The literal lists are graded phrase for phrase by
 * scripts/verify/verify-qris-parser-parity.py; the pattern refusals
 * live in code on both sides. This listener path is the live
 * auto-confirm surface, so a refusal added on either side must be
 * ported to the other, never relaxed here to match a weaker twin.
 */
object QrisNotificationParser {
    // A run of Unicode whitespace / invisible format characters, the
    // separator spelling shared by the suffix-refusal patterns below
    // (KT-W1042: one named const, not the literal repeated per regex).
    private const val SPACE_FORMAT_RUN = "[\\s\\p{Z}\\p{Cf}]*"

    // Candidate number tokens labelled Rp/IDR, prefix or suffix form.
    // A sign attached to the figure (`-Rp 50.000`, `Rp -50.000`,
    // `-50.000 Rp`, unicode minus included) marks money leaving, not
    // arriving: such a candidate is flagged signed and poisons the
    // extraction in extractAmount unless it is a labelled balance/fee
    // figure. A spaced dash (`- Rp 50.000`) is punctuation, not a sign.
    // The gap between token and figure is Unicode whitespace
    // ([\s\p{Z}\u0085], the Rust twin's \s): bank notifications
    // separate `Rp` from the figure with NBSP and friends, and the
    // ASCII-only Java \s missed those candidates entirely, so a
    // settled payment read as no amount and fell back to manual
    // confirmation while the Rust twin parsed it. Format characters
    // are not in the gap set -- `Rp` + ZWSP + figure stays refused,
    // as in the twin. The signed form widens with the plain form so
    // a Unicode-separated signed figure still poisons instead of
    // vanishing beside a second figure.
    private val IDR_PREFIX_REGEX = Regex(
        """\b(?:rp\.?|idr)[\s\p{Z}\u0085]*([0-9](?:[0-9.,]*[0-9])?)""",
        RegexOption.IGNORE_CASE
    )
    private val IDR_SIGNED_PREFIX_REGEX = Regex(
        """\b(?:rp\.?|idr)[\s\p{Z}\u0085]*[-\u2212]""" +
            """[\s\p{Z}\u0085]*([0-9](?:[0-9.,]*[0-9])?)""",
        RegexOption.IGNORE_CASE
    )
    private val IDR_SUFFIX_REGEX = Regex(
        """([0-9](?:[0-9.,]*[0-9])?)[\s\p{Z}\u0085]*(?:rp|idr)\b""",
        RegexOption.IGNORE_CASE
    )
    // Multiplier abbreviation directly after a figure (`Rp50rb`,
    // `Rp 50 ribu`, `Rp 1jt`, `Rp50k`, `Rp2M` for miliar, the
    // colloquial spellings of the same units `Rp50rebu`/`Rp1mio`,
    // the old spellings `Rp2milyar`/`Rp2trilyun`, the next
    // magnitude up `Rp 2 triliun` and its shorthand `Rp2T`, and the
    // colloquial `-an` forms `Rp50ribuan`/`Rp1jtan`, with the
    // possessive `-nya` glued on or hyphenated after either form:
    // `Rp50rbnya`, `Rp50ribuannya`), glued to the figure,
    // separated from it by whitespace, or hyphen-joined to it
    // (`Rp 1.500-ribu`, en/em-dash and spaced-hyphen spellings
    // included -- the dash is compound punctuation there, not a
    // sign or a date separator). The separator run is any Unicode
    // whitespace or invisible format character (NBSP,
    // em space, zero-width space, as in `Rp 50\u00A0rb` -- `\s`
    // alone matches none of those): the digit capture alone is
    // not the amount (50rb is 50.000, not 50), and the scale is
    // ambiguous enough (`1,5jt`) that guessing a multiplier could
    // confirm the wrong sale. Such a figure poisons the extraction
    // in extractAmount, like a signed or fractional figure, unless
    // it is a labelled balance/fee figure set aside there.
    private val MULTIPLIER_SUFFIX_REGEX = Regex(
        "^" + SPACE_FORMAT_RUN +
            "(?:[-\\u2010-\\u2015\\u2212][\\s\\p{Z}\\p{Cf}]*)?" +
            "(?:rb|rbu|ribu|rebu|jt|juta|miliar|milyar|mio|triliun|trilyun|k|m|t)(?:-?an)?(?:-?nya)?\\b",
        RegexOption.IGNORE_CASE
    )
    // Space-grouped thousands directly after a figure (`Rp 50 000`,
    // `Rp 1 500 000`, and tab/newline/Unicode-space variants): the
    // digit capture is only the first group (50, not 50.000), so
    // such a figure poisons the extraction in extractAmount like an
    // abbreviated figure, unless it is a labelled balance/fee figure
    // set aside there. Exactly three digits not followed by another
    // digit, so a date (`Rp 50.000 15/09`), a year, or a phone
    // number after a plain figure is not grouping. An invisible
    // format character (zero-width space, soft hyphen, ...) in the
    // separator run before more figure digits (`Rp 5\u200B0.000`,
    // `Rp 50\u200B.000`) is mid-figure truncation with no legitimate
    // reading, so any following digit refuses, not just a 3-group.
    private val SPACE_GROUPED_SUFFIX_REGEX = Regex(
        "^(?:[\\s\\p{Z}]\\d{3}(?!\\d)" +
            "|[\\s\\p{Z}]*\\p{Cf}" +
            SPACE_FORMAT_RUN +
            "(?:\\d|[.,]\\d))"
    )
    // Separator-grouped thousands or an exponent directly after a
    // figure (`Rp 50-000`, `Rp 50/000`, `Rp 50_000`, `Rp 50'000`,
    // `Rp 50:000`, `Rp 50;000`, en/em-dash, unicode-minus,
    // middle-dot and bullet spellings, `Rp 5e4`): the digit
    // capture is only the first group (50, or
    // 5), so such a figure poisons the extraction in extractAmount
    // like a space-grouped figure, unless it is a labelled
    // balance/fee figure set aside there. Exactly three digits not
    // followed by another digit, so the exact-amount notation
    // (`Rp 50.000,-`), a dash-separated date (`Rp 50.000-15/09`),
    // or a year after a plain figure is not grouping. The
    // separator is any punctuation or symbol character, not an
    // enumerated list: the same grouping spelled with a
    // typographic apostrophe, a fullwidth colon/semicolon, an
    // Arabic thousands separator or a one-dot leader truncated
    // identically while the list spelled only some of them. A
    // figure continuing in non-ASCII digits (fullwidth or
    // Arabic-Indic zeros after an ASCII group) is the same
    // truncation with no separator at all, so any following
    // non-ASCII number character refuses too.
    private val SEPARATOR_GROUPED_SUFFIX_REGEX = Regex(
        "^(?:[\\p{P}\\p{S}\\p{Lm}]\\d{3}(?!\\d)" +
            "|[\\p{N}&&[^0-9]]" +
            "|[eE][+-]?\\d)"
    )
    // Range amount directly after a figure (`Rp 50.000-75.000`,
    // spaced-dash, en/em-dash, slash and tilde spellings, an
    // ungrouped second bound `Rp 50.000-75000`): only the first
    // bound carries the currency token, so the digit capture is
    // the lower bound alone -- a plausible sale amount a range
    // text (promo band, partial-payment band) could auto-confirm
    // at a figure nobody paid. The separator-grouped refusal
    // above needs exactly three digits after the dash, and a
    // grouped second bound (`75.000`) is not a thousands group,
    // so it slipped through. Such a figure poisons the extraction
    // in extractAmount like a grouped figure, unless it is a
    // labelled balance/fee figure set aside there. The second
    // bound must be a grouped figure or at least five plain
    // digits, so a dash-separated date (`Rp 50.000-15/09`), the
    // exact-amount notation (`Rp 50.000,-`), or a dash before an
    // ordinary word is not a range. The prefix form is the same
    // range in suffix spelling (`50.000-75.000 Rp`), where the
    // capture is the upper bound: a grouped or five-digit figure
    // and a range dash immediately before the candidate. A
    // prefix-form figure is preceded by the currency token, never
    // by this shape, and a range with a currency token on both
    // bounds already refuses as two distinct figures.
    private val RANGE_SUFFIX_REGEX = Regex(
        "^[\\s\\p{Z}\\p{Cf}]*[-\\u2010-\\u2015\\u2212~/]" +
            SPACE_FORMAT_RUN +
            "(?:\\d{1,3}(?:[.,]\\d{3})+(?!\\d)|\\d{5,}(?!\\d))"
    )
    private val RANGE_PREFIX_REGEX = Regex(
        "(?:\\d{1,3}(?:[.,]\\d{3})+|\\d{5,})" +
            "[\\s\\p{Z}\\p{Cf}]*[-\\u2010-\\u2015\\u2212~/]" +
            "[\\s\\p{Z}\\p{Cf}]*$"
    )
    // Arithmetic-expression amount directly after a figure
    // (`Rp 40.000+10.000` item plus fee, `Rp 25.000x2` quantity,
    // spaced and multiplication-sign spellings included): only
    // one term or factor carries the currency token, so the
    // digit capture is that term alone -- a plausible sale
    // amount a breakdown or quantity text could auto-confirm at
    // a figure nobody paid as the total. Two equal Rp terms
    // (`Rp 25.000 + Rp 25.000`) agreed with each other instead
    // of summing, so a plus before a second currency figure
    // refuses too. Such a figure poisons the extraction in
    // extractAmount like a range bound, unless it is a labelled
    // balance/fee figure set aside there. A plus term must be a
    // grouped figure, a plain three-to-nine-digit figure, or a
    // currency figure, so `+2 poin` and a sender phone
    // (`+62812...`, longer than any plain term) are not
    // arithmetic; a quantity factor is one to three digits, so
    // an x before an ordinary word is punctuation. The prefix
    // form is the same expression in suffix spelling
    // (`10.000+40.000 Rp`, captured as the second term) or with
    // the quantity first (`2x Rp 25.000`, `2 x 25.000 Rp`).
    private val EXPRESSION_SUFFIX_REGEX = Regex(
        "^[\\s\\p{Z}\\p{Cf}]*(?:" +
            "\\+[\\s\\p{Z}\\p{Cf}]*(?:" +
            "(?:rp\\.?|idr)[\\s\\p{Z}\\u0085]*\\d" +
            "|\\d{1,3}(?:[.,]\\d{3})+(?!\\d)" +
            "|\\d{3,9}(?!\\d))" +
            "|[xX\\u00D7\\u2715][\\s\\p{Z}\\p{Cf}]*\\d{1,3}(?!\\d))",
        RegexOption.IGNORE_CASE
    )
    private val EXPRESSION_PREFIX_REGEX = Regex(
        "(?:(?:\\d{1,3}(?:[.,]\\d{3})+|\\d{3,9})" +
            "[\\s\\p{Z}\\p{Cf}]*\\+" +
            "|\\d{1,3}[\\s\\p{Z}\\p{Cf}]*[xX\\u00D7\\u2715])" +
            SPACE_FORMAT_RUN +
            "(?:(?:rp\\.?|idr)[\\s\\p{Z}\\u0085]*)?$",
        RegexOption.IGNORE_CASE
    )
    // Invisible format characters that can hide inside a figure:
    // every Unicode format character (category Cf -- soft hyphen,
    // zero-width space/joiners, word joiner, BOM, and equally the
    // left-to-right/right-to-left marks, bidi embeddings/isolates
    // and Arabic letter mark an enumerated zero-width list missed,
    // each just as invisible inside a word or figure). The regex
    // guards spell the same set \p{Cf}.
    private fun isFormatChar(c: Char): Boolean =
        c.category == CharCategory.FORMAT

    // Punctuation/symbol grouping separator (see
    // SEPARATOR_GROUPED_SUFFIX_REGEX), excluding the
    // figure-internal dot and comma.
    private fun isGroupingSeparator(c: Char): Boolean =
        c != '.' && c != ',' && c.category in setOf(
            CharCategory.CONNECTOR_PUNCTUATION,
            CharCategory.DASH_PUNCTUATION,
            CharCategory.START_PUNCTUATION,
            CharCategory.END_PUNCTUATION,
            CharCategory.INITIAL_QUOTE_PUNCTUATION,
            CharCategory.FINAL_QUOTE_PUNCTUATION,
            CharCategory.OTHER_PUNCTUATION,
            CharCategory.MATH_SYMBOL,
            CharCategory.CURRENCY_SYMBOL,
            CharCategory.MODIFIER_SYMBOL,
            CharCategory.OTHER_SYMBOL,
            // Modifier letters spell the apostrophe-like
            // separators (U+02BC) punctuation categories miss.
            CharCategory.MODIFIER_LETTER
        )

    private fun isNonAsciiNumber(c: Char): Boolean =
        c !in '0'..'9' && c.category in setOf(
            CharCategory.DECIMAL_DIGIT_NUMBER,
            CharCategory.LETTER_NUMBER,
            CharCategory.OTHER_NUMBER
        )

    // Keyword-scan normalisation (see keywordScanVariants): Unicode
    // whitespace -- NBSP and friends, U+0085 included as in the Rust
    // twin, which \s and \p{Z} alone miss -- and the invisible format
    // characters above.
    private val SCAN_WHITESPACE_REGEX = Regex("[\\s\\p{Z}\u0085]+")
    private val SCAN_FORMAT_REGEX = Regex("\\p{Cf}+")
    private val SCAN_SPACED_REGEX =
        Regex("[\\s\\p{Z}\u0085\\p{Cf}]+")
    // Exotic whitespace only -- every Unicode space except the
    // ASCII space itself (which is also category Zs, so \\p{Z}
    // cannot spell this set), plus U+0085: NBSP, ogham, en/em and
    // thin spaces, line/paragraph separators, narrow NBSP, medium
    // mathematical space, ideographic space. Removed outright in
    // the refusal-only joined reading (see exoticJoinedVariant).
    private val SCAN_EXOTIC_REGEX = Regex(
        "[\u0085\u00A0\u1680\u2000-\u200A\u2028\u2029" +
            "\u202F\u205F\u3000\\p{Cf}]+"
    )

    // Currency token immediately before a figure, stripped before
    // the balance/fee clause check in isNonPaymentFigure: the dot
    // in "Rp." is part of the currency spelling, not a clause
    // boundary between a label and its figure.
    private val TRAILING_CURRENCY_REGEX = Regex(
        """\b(?:rp\.?|idr)[\s\p{Z}]*$"""
    )

    // The whitespace here is the Unicode set ([\s\p{Z}\u0085], the
    // Rust twin's \s), not the ASCII-only Java \s: a notification
    // spelling "dari" + NBSP/NEL + name, or a two-word name joined
    // by NBSP, extracted no sender at all while the Rust twin
    // extracted it, so the same payment re-delivered in the other
    // spelling carried a different sender identity and could
    // confirm twice. Format characters stay excluded, as in the
    // twin: "dari" + ZWSP + name is not a sender.
    private val SENDER_REGEX = Regex(
        """\bdari[\s\p{Z}\u0085]+([A-Za-z0-9\s\p{Z}\u0085.\-_]+?)(?:[\s\p{Z}\u0085]+(?:telah|berhasil|pada|sebesar|\d{2}/\d{2})|[.,;|]|[\s\p{Z}\u0085]*$)""",
        RegexOption.IGNORE_CASE
    )

    // First tokens after "dari" that are amount/payment phrasing, not a
    // person ("dari Rp 50.000", "dari pembayaran QRIS"): recording that
    // as the payer pollutes receipts and dedupe.
    private val NON_SENDER_FIRST_TOKENS = setOf(
        "rp", "idr", "qris", "pembayaran", "transfer",
        "saldo", "dana", "uang", "pelanggan"
    )

    // Exact package names of Indonesian banks and e-wallets. Matching is
    // exact, never prefix and never case-folded: Android package names
    // are attacker-controlled and case-sensitive (anyone can publish
    // `com.bca.evil`, and `COM.BCA` is a different app from `com.bca`
    // that can co-exist with it), so a prefix or lowercased match would
    // let a spoofed app inherit a bank's trust and auto-confirm a sale.
    // New legitimate packages are added here explicitly, in their exact
    // manifest spelling (and in the Rust twin).
    private val BCA_PACKAGES = listOf("com.bca", "id.co.bca", "id.co.bca.mybca")
    private val MANDIRI_PACKAGES = listOf("id.bmri.livin", "id.co.mandiri.livin")
    private val BRI_PACKAGES = listOf("id.co.bri.brimo", "id.co.bri")
    private val BANK_JATIM_PACKAGES = listOf(
        "com.bankjatim.jatimmobile", "id.co.bankjatim", "id.co.bankjatim.mobile"
    )
    private val GOPAY_PACKAGES = listOf("com.gojek.gobiz", "com.gojek.merchant", "com.gojek.app")
    private val SHOPEE_PACKAGES = listOf("com.shopeepay.merchant", "com.shopeepay.id", "com.shopee.id")
    private val DANA_PACKAGES = listOf("id.dana")
    private val OVO_PACKAGES = listOf("ovo.id")
    private val BNI_PACKAGES = listOf("id.co.bni", "com.bni")
    private val BSI_PACKAGES = listOf("id.co.bankbsi", "com.bsi")

    // Keywords that indicate incoming credit / payment success
    private val PAYMENT_KEYWORDS = listOf(
        "qris", "transfer masuk", "dana masuk", "saldo masuk",
        "pembayaran", "diterima", "berhasil", "payment received",
        "incoming transfer", "transaksi berhasil", "terima uang"
    )

    // Keywords indicating outward debits, bill payments, or security OTPs.
    // Twin of the Rust parser's list (crates/qris-core/src/notification.rs):
    // keep the two in step -- graded phrase for phrase by
    // scripts/verify/verify-qris-parser-parity.py.
    private val REJECT_KEYWORDS = listOf(
        "transfer keluar", "pembelian", "beli pulsa", "pulsa", "tagihan",
        "anda telah membayar", "kamu telah bayar", "saldo terpotong",
        "kamu telah kirim", "debet", "debit", "otp", "kode rahasia",
        "jangan berikan", "pin anda", "kode verifikasi",
        // Outgoing phrasing that carries a payment keyword ("berhasil"):
        // "kamu telah kirim" does not match "kamu telah mengirim", so a
        // sent transfer or cash withdrawal read as money arriving and
        // could auto-confirm a pending sale. Subject-anchored so a
        // sender-subject incoming text ("BUDI mengirim ..., dana masuk")
        // still parses.
        "kamu mengirim", "anda mengirim",
        "kamu telah mengirim", "anda telah mengirim",
        "kamu berhasil mengirim", "anda berhasil mengirim",
        "kamu berhasil kirim", "anda berhasil kirim",
        "kamu berhasil membayar", "anda berhasil membayar",
        // Plain subject+verb forms with "berhasil" elsewhere in the
        // text ("Anda membayar Rp 50.000 ke TOKO. Transaksi
        // berhasil.") matched none of the telah/berhasil-auxiliary
        // phrases above, so money the owner just paid out read as
        // money arriving. Subject-anchored like the mengirim forms:
        // a payer-subject incoming text ("BUDI membayar ..., dana
        // masuk") still parses.
        "anda membayar", "kamu membayar",
        "anda bayar", "kamu bayar",
        "anda kirim", "kamu kirim",
        "penarikan", "tarik tunai",
        // Non-settled QRIS states. Merchant apps notify awaiting-payment,
        // processing, failed, cancelled, expired, rejected and refunded
        // invoices with the same "qris"/"pembayaran" keywords (a refund
        // even carries "berhasil"), so without these an unpaid -- or
        // already-returned -- amount reads as money arriving and can
        // auto-confirm the sale. Refusing is fail-safe: a settled payment
        // whose text also mentions one of these states falls back to
        // manual confirmation instead of confirming wrongly.
        "gagal", "tidak berhasil", "belum berhasil", "belum diterima",
        "belum masuk", "belum dibayar", "menunggu pembayaran",
        "sedang diproses", "dalam proses", "pending", "tertunda",
        "dibatalkan", "pembatalan", "transaksi batal",
        "kedaluwarsa", "kadaluarsa", "expired",
        "ditolak", "penolakan", "declined",
        "refund", "pengembalian dana", "dikembalikan", "reversal",
        "chargeback", "payment failed", "transaction failed",
        "payment pending", "cancelled", "canceled",
        // Negated/unconfirmed settlement: "tidak diterima" contains
        // the "diterima" payment keyword, and only the "belum ..."
        // spellings were listed above, so a push saying the money
        // has NOT arrived, is not yet paid off, or still awaits
        // confirmation read as money arriving. Phrases stay specific
        // (never bare "tidak"/"belum") so a settled text using those
        // words for something else ("tidak ada biaya admin") parses.
        "tidak diterima", "tidak masuk", "tidak dibayar",
        "tidak terbayar", "belum terbayar",
        "belum lunas", "tidak lunas",
        "belum sukses", "tidak sukses",
        "belum terkonfirmasi", "tidak terkonfirmasi",
        "menunggu konfirmasi", "belum ada pembayaran",
        // Promo/offer pushes from a real payment app carry the same
        // "qris"/"pembayaran" keywords and an Rp figure, but no money
        // has moved: a discount/voucher/offer amount read as received
        // could auto-confirm a pending sale of that amount. Refusing
        // is fail-safe -- a settled payment whose text also mentions a
        // promo falls back to manual confirmation. (A cashback figure
        // alone does not refuse: it is set aside as a non-payment
        // figure in extractAmount, so settled+cashback still parses.)
        "promo", "diskon", "voucher", "penawaran"
    )

    // Labels marking an Rp figure as something other than the paid amount:
    // account balance, fees, deductions, cashback.
    private val NON_PAYMENT_LABELS = listOf(
        "saldo", "balance", "sisa", "biaya", "fee", "admin", "potongan", "cashback"
    )

    // Wallet top-up phrasing ("top up"/"top-up"/"topup", "isi saldo"):
    // the owner funding their own e-wallet, notified with the same
    // "berhasil"/"diterima"/"saldo masuk" payment keywords and a round
    // Rp figure. Only the spellings where "saldo" sits in the figure's
    // own clause were set aside as a balance figure, so "Top up DANA
    // sebesar Rp 50.000 berhasil" read as money arriving and could
    // auto-confirm a pending sale against the owner's own money. A
    // pattern, not REJECT_KEYWORDS entries: that list is graded phrase
    // for phrase against the Rust twin, which carries this same
    // pattern in code (is_wallet_top_up). Refusing
    // is fail-safe -- a settled payment mentioning a top-up falls
    // back to manual confirmation.
    private val TOP_UP_REGEX = Regex(
        """\b(?:top[\s\p{Z}-]?up|isi[\s\p{Z}]+saldo)\b"""
    )

    // Payment-request phrasing ("permintaan pembayaran/dana/uang/
    // transfer", "meminta pembayaran/.../Rp", "payment request"):
    // e-wallet and bank apps push requests to pay with the same
    // qris/pembayaran keywords and a round Rp figure as a settled
    // payment, but the request is still unpaid -- no money has
    // moved, so reading it as money arriving could auto-confirm a
    // pending sale of that amount. The verb/noun must name the
    // money directly, so a settled text where someone merely
    // asks for something else ("meminta struk, pembayaran QRIS
    // Rp 50.000 diterima") still parses. A pattern, not
    // REJECT_KEYWORDS entries, for the same parity reason as
    // TOP_UP_REGEX; porting this pattern to the Rust twin is
    // owed, as with the direction window above. Refusing is
    // fail-safe -- a settled payment whose text also mentions a
    // request falls back to manual confirmation.
    private val PAYMENT_REQUEST_REGEX = Regex(
        """\b(?:permintaan\s+(?:pembayaran|dana|uang|transfer)""" +
            """|meminta\s+(?:pembayaran|dana|uang|transfer|rp\.?|idr)""" +
            """|payment\s+request|request(?:ed|s)?\s+payment)\b"""
    )

    // Scheduled-settlement phrasing ("dijadwalkan/terjadwal",
    // "akan masuk/diterima/dikreditkan/dicairkan/diselesaikan",
    // "scheduled for settlement", "will be settled/credited/
    // received"): merchant and bank apps announce a QRIS
    // settlement promised for a later date with the same
    // qris/pembayaran/diterima keywords and round Rp figure as a
    // settled payment, but no money has been received yet -- the
    // scheduled credit may still fail or be reversed, so reading
    // it as money arriving could auto-confirm a pending sale
    // against a promise. Bare "jadwal" does not refuse, so a
    // settled text mentioning a schedule ("diterima sesuai
    // jadwal") still parses. A pattern, not REJECT_KEYWORDS
    // entries, for the same parity reason as TOP_UP_REGEX;
    // porting this pattern to the Rust twin is owed, as with
    // the payment-request pattern above. Refusing is fail-safe
    // -- a settled payment whose text also announces a scheduled
    // settlement falls back to manual confirmation.
    private val SCHEDULED_SETTLEMENT_REGEX = Regex(
        """\b(?:dijadwalkan|terjadwal""" +
            """|akan\s+(?:masuk|diterima|dikreditkan|dicairkan""" +
            """|diselesaikan)""" +
            """|scheduled\s+(?:for\s+)?(?:settlement|credit)""" +
            """|settlement\s+scheduled""" +
            """|will\s+be\s+(?:settled|credited|received))\b"""
    )

    // Bound/approximate amount phrasing ("hingga/sampai dengan/
    // maksimal Rp ...", "minimal/lebih dari/setidaknya Rp ...",
    // "sekitar/kurang lebih Rp ...", "Rp ... atau lebih", "up to/
    // at least/at most/more than/approximately Rp ..."): the figure
    // is a limit or an estimate, not the amount that settled, but
    // the text carries the same qris/pembayaran/diterima keywords
    // and round Rp figure as a settled payment, so it read as
    // exactly that figure arriving and could auto-confirm a
    // pending sale against money that may be less, more, or never
    // paid at all. The qualifier must sit directly before the
    // currency token (or "atau lebih" directly after the figure),
    // so a settled text using the same words elsewhere ("lebih
    // cepat dari biasanya", "minimalisir biaya") still parses. A
    // pattern, not REJECT_KEYWORDS entries, for the same parity
    // reason as TOP_UP_REGEX; porting this pattern to the Rust
    // twin is owed, as with the payment-request and scheduled
    // patterns above. Refusing is fail-safe -- a settled payment
    // whose text also carries a bound figure falls back to manual
    // confirmation.
    private val BOUND_QUALIFIER_REGEX = Regex(
        """\b(?:hingga|sampai\s+dengan|maksimal|maks\.?|minimal""" +
            """|min\.?|lebih\s+dari|kurang\s+dari|kurang\s+lebih""" +
            """|sekitar|setidaknya|paling\s+(?:banyak|sedikit)""" +
            """|up\s+to|at\s+(?:least|most)|more\s+than""" +
            """|less\s+than|approximately|approx\.?|around)\s+""" +
            """(?:rp\.?|idr)\b""" +
            """|\b(?:rp\.?|idr)\s*\d[\d.,]*\s+atau\s+lebih\b"""
    )

    // Outgoing direction without an anda/kamu subject: the reject
    // phrases above are subject-anchored ("anda membayar", "kamu
    // kirim") so sender-subject incoming text still parses, but a
    // subject-less "Transfer Rp 50.000 ke BUDI berhasil" -- or the
    // owner paying a merchant by QRIS scan, "Pembayaran QRIS
    // Rp 50.000 ke TOKO MAJU berhasil" -- matched only the payment
    // keywords and read as money arriving, auto-confirming a
    // pending sale against money that left. The destination
    // decides: an outgoing verb/noun (transfer/pembayaran/bayar/
    // kirim and their passive dibayar/dikirim/terkirim forms,
    // payment/paid/sent/send/pay)
    // followed within the clause by ke/kepada/to a named other
    // party refuses (the clause window may cross figure-internal
    // dots, "50.000", but not a sentence stop), as do
    // dana/uang/saldo keluar and the English
    // "payment sent". Destinations naming the owner's own account
    // (ke rekening/saldo/akun/dompet/toko kamu|anda, ke kamu|anda,
    // to you/your ...) are the settled-incoming phrasing and are
    // exempt, as is a bare trailing ke saldo/rekening/akun/dompet
    // ("masuk ke saldo"); ke rekening <number> or ke saldo <name>
    // is another party's account and refuses. The clause window
    // spans 200 characters, not 80: bank texts put the date, time
    // and reference number between verb and destination
    // ("Pembayaran QRIS sebesar Rp 50.000 pada 01/01/2027 pukul
    // 13.00 dengan nomor referensi 123456789012 ke TOKO MAJU
    // berhasil" puts ke 97 characters past the verb, a transfer
    // with account and reference numbers 126), so the shorter
    // window evaded the refusal and money the owner paid out read
    // as money arriving. The window still cannot cross a sentence
    // stop, and widening it only widens refusal within the clause
    // -- a settled text caught by it falls back to manual
    // confirmation. The Rust twin still bounds its window at 80;
    // porting the wider bound there is owed (the parity gate
    // grades the literal alternatives, not quantifiers). A pattern, not
    // REJECT_KEYWORDS entries, for the same parity reason as
    // TOP_UP_REGEX: that list is graded phrase for phrase against
    // the Rust twin, which carries these same patterns in code
    // (is_outgoing_payment). Refusing is fail-safe -- a settled
    // payment whose text also carries an outgoing clause falls
    // back to manual confirmation.
    private val OUTGOING_DIRECTION_REGEX = Regex(
        """\b(?:dana|uang|saldo)\s+keluar\b""" +
            """|\bpayment\s+sent\b""" +
            """|\b(?:transfer|ditransfer|mentransfer|pembayaran|""" +
            """bayar(?:kan)?|membayar(?:kan)?|dibayar|dibayarkan|""" +
            """kirim(?:kan)?|mengirim(?:kan)?|dikirim(?:kan)?|""" +
            """terkirim|""" +
            """payment|paid|sent|send|pay)\b""" +
            """(?:[^.;\n]|\.(?=\d|\s\d)){0,200}?""" +
            """\b(?:kepada|ke|to)\s+""" +
            """(?!(?:(?:rekening|saldo|akun|dompet|toko|merchant|""" +
            """account|wallet)\s+)?(?:kamu|anda|you|your)\b)""" +
            """(?!(?:rekening|saldo|akun|dompet)(?:\s*[.,;|]|\s*$))"""
    )

    // Outgoing spend without a ke/to destination: the owner paying
    // a bill or spending from the same bank/e-wallet app the POS
    // listens to. "Pembayaran PLN Rp 50.000 berhasil", "Belanja
    // QRIS Rp 50.000 berhasil", "Isi ulang e-money Rp 50.000
    // berhasil" (a top-up by another name), "Withdraw Rp 50.000
    // berhasil", "Pembayaran cicilan Rp 50.000 berhasil" and
    // debt repayment ("Pembayaran pinjaman/kredit/utang/hutang
    // Rp 50.000 berhasil", the plain nouns beside the cicilan/
    // angsuran and kartu kredit forms), and expense / balance-
    // decrease phrasing ("Pengeluaran QRIS Rp 50.000 berhasil",
    // "Pembayaran QRIS Rp 50.000 berhasil, saldo berkurang" --
    // the owner spending from the same e-wallet the POS listens
    // to, the amount ahead of the decrease so no balance label
    // sets the figure aside) carry
    // the pembayaran/berhasil/qris payment keywords, name no
    // destination for OUTGOING_DIRECTION_REGEX, and match no
    // reject phrase, so money that just left read as money
    // arriving and could auto-confirm a pending sale of that
    // amount. Belanja is anchored to its spend forms (qris/
    // online/di/Rp) so a settled text that merely mentions
    // belanja ("QRIS masuk ... untuk belanja") still parses. A
    // pattern, not REJECT_KEYWORDS entries, for the same parity
    // reason as TOP_UP_REGEX: that list is graded phrase for
    // phrase against the Rust twin, which carries these same
    // patterns in code (is_outgoing_payment). Refusing is
    // fail-safe -- a settled payment whose text also carries one
    // of these forms falls back to manual confirmation.
    private val OUTGOING_SPEND_REGEX = Regex(
        """\b(?:berbelanja\b|belanja\s+(?:qris|online|di|rp\.?)""" +
            """(?![a-z])|withdraw(?:al|n)?\b|cash[\s-]?out\b|""" +
            """isi\s+ulang\b|cicilan\b|angsuran\b)""" +
            """|\bpembayaran\s+(?:pln|listrik|bpjs|pdam|telkom|""" +
            """indihome|internet|telepon|pascabayar|pajak|""" +
            """kartu\s+kredit|pinjaman|kredit|utang|hutang)\b""" +
            """|\b(?:pengeluaran(?:mu|nya)?|berkurang)\b"""
    )

    // Outgoing subject with an auxiliary the reject phrases do not
    // spell: REJECT_KEYWORDS anchors anda/kamu to telah/berhasil or
    // the bare verb ("anda telah membayar", "anda berhasil
    // membayar", "anda membayar"), so "Anda sudah membayar
    // Rp 50.000. Transaksi berhasil.", "Anda telah berhasil
    // membayar ..." and the very common bank phrasing "Anda telah
    // melakukan pembayaran Rp 50.000 berhasil" matched no reject
    // phrase, named no ke destination for OUTGOING_DIRECTION_REGEX,
    // and read as money arriving -- auto-confirming a pending sale
    // against money the owner just paid out. The subject stays
    // anchored on anda/kamu and the verb must follow the auxiliary
    // chain immediately, so payer-subject incoming text ("BUDI
    // membayar ..., dana masuk") and owner-receiving text ("anda
    // sudah menerima pembayaran", "sudah masuk ke akun kamu")
    // still parse; passive forms (dibayar/dikirim) are excluded
    // because they describe money arriving. The same gap existed
    // for owner-as-payer forms with no destination at all: the
    // English you/your forms ("You paid Rp 50.000 via QRIS",
    // "Your QRIS payment of Rp 50.000 was successful") and the
    // Indonesian possessive forms ("Pembayaran QRIS Anda sebesar
    // Rp 50.000 berhasil", "pembayaranmu ..."), where anda/kamu
    // follows the noun instead of preceding the verb. Those are
    // refused below too; you/your receiving and destinations
    // naming the owner's own account (ke rekening anda, credited
    // to your account) do not match and still parse. The Rust
    // twin carries the same alternatives in code
    // (is_outgoing_payment), graded word for word by the parity
    // gate; never relax this side to match a weaker twin. A
    // pattern,
    // not REJECT_KEYWORDS entries, for the same parity reason as
    // TOP_UP_REGEX: that list is graded phrase for phrase against
    // the Rust twin, which carries these same patterns in code
    // (is_outgoing_payment). Refusing is fail-safe -- a settled
    // payment whose text also carries one of these forms falls
    // back to manual confirmation.
    // "Baru" without "saja" ("Kamu baru membayar ... via QRIS")
    // and a three-auxiliary English chain ("You have just
    // successfully paid ...") are the same owner-paid forms and
    // evaded the pattern while it required "baru saja" and capped
    // the auxiliary chain at two, so money that just left read as
    // money arriving; the chain bound is three on both sides and
    // "saja" is optional. Word set unchanged, so the parity gate
    // still grades the same alternatives; porting the bound and
    // the optional "saja" to the Rust twin is owed, as with the
    // direction window above.
    private val OUTGOING_SUBJECT_REGEX = Regex(
        """\b(?:anda|kamu)\s+""" +
            """(?:(?:telah|sudah|baru(?:\s+saja)?|berhasil)\s+){0,3}""" +
            """(?:melakukan\s+(?:pembayaran|transfer|pengiriman)|""" +
            """membayar(?:kan)?|bayar|mengirim(?:kan)?|kirim(?:kan)?|""" +
            """mentransfer|transfer(?!\s+masuk))\b""" +
            """|\byou\s+(?:(?:have|just|successfully)\s+){0,3}""" +
            """(?:paid|pay|sent|send|transferred|transfer)\b""" +
            """|\byour\s+(?:qris\s+)?(?:payment|transfer)\b""" +
            """|\b(?:pembayaran|transfer|pengiriman)(?:\s+qris)?\s+""" +
            """(?:anda|kamu)\b""" +
            """|\b(?:pembayaran|transfer|pengiriman)mu\b"""
    )

    // Completed outgoing payment with the subject dropped, the
    // title style e-wallet and bank apps use for the owner's own
    // spending: "Berhasil membayar Rp 50.000 via QRIS", "Berhasil
    // melakukan pembayaran QRIS sebesar ...", "Pembayaran QRIS
    // berhasil dilakukan sebesar ..." and "Successfully paid ..."
    // carry no anda/kamu/you subject for OUTGOING_SUBJECT_REGEX
    // and name no ke/to destination for
    // OUTGOING_DIRECTION_REGEX, so they matched only the
    // qris/berhasil payment keywords and read as money arriving
    // -- auto-confirming a pending sale against money that just
    // left. "Sukses" as the auxiliary ("Anda sukses membayar
    // ...") evaded the subject pattern the same way, its
    // auxiliary chain spelling telah/sudah/baru/berhasil only.
    // The received forms do not match: "berhasil diterima",
    // "berhasil masuk" and a trailing "transaksi berhasil" carry
    // no payer verb after the auxiliary, and "berhasil transfer
    // masuk" is exempted like the subject pattern's transfer.
    // A settled text in one of these shapes (a sender-subject
    // "BUDI berhasil membayar ..., dana masuk") refuses and
    // falls back to manual confirmation, never the reverse.
    // Porting this pattern to the Rust twin is owed, as with
    // the direction window and auxiliary bound above; never
    // relax this side to match a weaker twin.
    private val OUTGOING_COMPLETED_REGEX = Regex(
        """\b(?:berhasil|sukses)\s+""" +
            """(?:melakukan\s+(?:pembayaran|transfer|pengiriman)|""" +
            """membayar(?:kan)?|bayar|mengirim(?:kan)?|""" +
            """kirim(?:kan)?|mentransfer|""" +
            """transfer(?!\s+masuk))\b""" +
            """|\b(?:pembayaran|transfer|pengiriman)(?:\s+qris)?\s+""" +
            """(?:berhasil\s+|telah\s+|sudah\s+)?dilakukan\b""" +
            """|\bsuccessfully\s+(?:paid|sent|transferred|""" +
            """completed\s+(?:a\s+)?(?:payment|transfer))\b""" +
            """|\b(?:payment|transfer)\s+successfully\s+""" +
            """(?:made|completed)\b"""
    )

    /**
     * Returns null if the package is not an exact known bank/e-wallet
     * package (payment keywords alone are never sufficient: any app can
     * post "QRIS masuk Rp 50.000"), if the text lacks an incoming-payment
     * keyword (promos from a real bank app are not payments), if it
     * contains debit/OTP keywords, or if no unambiguous valid amount can
     * be extracted. [title] is accepted for call-site symmetry; the
     * listener already folds it into [content].
     */
    fun parse(
        packageName: String,
        title: String?,
        content: String,
        postTime: Long = System.currentTimeMillis()
    ): ParsedQrisPayment? {
        val scanTexts = keywordScanVariants(content)
        // Refusals additionally scan the exotic-joined reading;
        // the payment keyword deliberately does not (see
        // exoticJoinedVariant).
        val refusalTexts = scanTexts + exoticJoinedVariant(content)

        // Exact match on the package as Android reports it: lowercasing
        // first would admit case-variant spoofs (`COM.BCA` is not
        // `com.bca`; see the allowlist comment above).
        if (!isKnownPaymentApp(packageName)) return null
        val hasPaymentKeyword = scanTexts.any { text ->
            PAYMENT_KEYWORDS.any { text.contains(it) }
        }
        if (!hasPaymentKeyword) return null
        val hasRejectKeyword = refusalTexts.any { text ->
            REJECT_KEYWORDS.any { text.contains(it) }
        }
        if (hasRejectKeyword) return null
        if (refusalTexts.any { TOP_UP_REGEX.containsMatchIn(it) }) return null
        if (refusalTexts.any { PAYMENT_REQUEST_REGEX.containsMatchIn(it) }) {
            return null
        }
        if (refusalTexts.any {
                SCHEDULED_SETTLEMENT_REGEX.containsMatchIn(it)
            }) {
            return null
        }
        if (refusalTexts.any {
                BOUND_QUALIFIER_REGEX.containsMatchIn(it)
            }) {
            return null
        }
        if (refusalTexts.any { OUTGOING_DIRECTION_REGEX.containsMatchIn(it) }) {
            return null
        }
        if (refusalTexts.any { OUTGOING_SPEND_REGEX.containsMatchIn(it) }) {
            return null
        }
        if (refusalTexts.any { OUTGOING_SUBJECT_REGEX.containsMatchIn(it) }) {
            return null
        }
        if (refusalTexts.any { OUTGOING_COMPLETED_REGEX.containsMatchIn(it) }) {
            return null
        }

        val amountMinor = extractAmount(content) ?: return null
        if (amountMinor <= 0) return null

        return ParsedQrisPayment(
            provider = resolveProvider(packageName),
            amountMinor = amountMinor,
            amountFormatted = formatIdr(amountMinor),
            rawText = content,
            packageName = packageName,
            timestamp = postTime,
            senderName = extractSenderName(content)
        )
    }

    /**
     * Lowercased copies of the notification text for keyword
     * scanning, twin of the Rust parser's keyword_scan_variants.
     *
     * Keyword phrases are spelled with ASCII spaces, but bank
     * notifications join words with NBSP and friends, and zero-width
     * format characters hide inside words. A format character is
     * ambiguous, so both readings are scanned: spaced, it separates
     * joined words ("isi\u200Bsaldo" -> "isi saldo",
     * "tidak\u00A0diterima" -> "tidak diterima"); stripped, it
     * rejoins a split word ("mem\u200Bbayar" -> "membayar",
     * "ga\u200Cgal" -> "gagal"). Scanning only the spaced reading
     * let an outgoing or non-settled text evade every refusal while
     * still containing a plain payment keyword, so money that left
     * (or never settled) read as money arriving. Either reading
     * matching a refusal refuses; a payment keyword in either
     * reading counts as present. Unicode whitespace collapses to
     * one ASCII space in both readings. Amount and sender
     * extraction keep the original text -- their guards already
     * treat those characters as separators, and rawText identity
     * must stay byte-faithful. Collapsing newlines can only widen a
     * refusal (the outgoing clause window), never create a payment
     * the phrases do not say.
     */
    private fun keywordScanVariants(content: String): List<String> {
        val spaced = content
            .replace(SCAN_SPACED_REGEX, " ")
            .lowercase()
        val stripped = content
            .replace(SCAN_FORMAT_REGEX, "")
            .replace(SCAN_WHITESPACE_REGEX, " ")
            .lowercase()
        return listOf(spaced, stripped)
    }

    /**
     * Refusal-only third reading: exotic whitespace (NBSP and
     * friends) and format characters removed outright instead of
     * spaced, ASCII whitespace collapsed as usual. Exotic
     * whitespace is ambiguous exactly like a format character --
     * between words it separates ("tidak\u00A0diterima"), inside
     * a word it splits ("ga\u00A0gal", "tidak diter\u00A0ima",
     * "Anda memba\u00A0yar") -- but both readings above space it,
     * so an NBSP split inside a reject word evaded every refusal
     * while the plain payment keywords still matched, and money
     * that never settled (or already left) read as money arriving.
     * Scanning this reading for refusals only closes that without
     * widening acceptance: a payment keyword split by NBSP stays
     * unrecognised and falls back to manual confirmation, never
     * the reverse. ASCII space/tab/newline are not removed --
     * they are ordinary word separators, and joining across them
     * would invent reject substrings across legitimate word
     * boundaries; exotic whitespace between words can still join
     * two words into a refusal here, which is fail-safe (manual
     * confirmation). The Rust twin carries the same reading
     * (exotic_joined_variant); neither side is relaxed to match
     * a weaker twin (see the class doc).
     */
    private fun exoticJoinedVariant(content: String): String =
        content
            .replace(SCAN_EXOTIC_REGEX, "")
            .replace(SCAN_WHITESPACE_REGEX, " ")
            .lowercase()

    private fun isKnownPaymentApp(pkg: String): Boolean =
        pkg in BCA_PACKAGES || pkg in MANDIRI_PACKAGES || pkg in BRI_PACKAGES ||
            pkg in BANK_JATIM_PACKAGES || pkg in GOPAY_PACKAGES ||
            pkg in SHOPEE_PACKAGES || pkg in DANA_PACKAGES || pkg in OVO_PACKAGES ||
            pkg in BNI_PACKAGES || pkg in BSI_PACKAGES

    /**
     * Provider identity comes from the package alone. Notification text is
     * untrusted: it can mention another bank, and substring checks misfire
     * (e.g. "pribadi" contains "bri").
     */
    private fun resolveProvider(pkg: String): String = when (pkg) {
        in BCA_PACKAGES -> "BCA"
        in MANDIRI_PACKAGES -> "Mandiri"
        in BRI_PACKAGES -> "BRI"
        in BANK_JATIM_PACKAGES -> "Bank Jatim"
        in GOPAY_PACKAGES -> "GoPay"
        in SHOPEE_PACKAGES -> "ShopeePay"
        in BNI_PACKAGES -> "BNI"
        in BSI_PACKAGES -> "BSI"
        in OVO_PACKAGES -> "OVO"
        in DANA_PACKAGES -> "DANA"
        else -> "QRIS" // unreachable via parse(); kept total for safety
    }

    /**
     * Extract the paid Rupiah amount as whole-rupiah minor units.
     *
     * Every Rp/IDR figure is considered, not just the first: balance/fee
     * figures (labelled `saldo`, `biaya`, ...) are set aside, and the
     * remaining figures must agree on exactly one value. Distinct
     * unlabelled figures are ambiguous — guessing either could confirm
     * the wrong sale — so the result is null. A signed figure
     * (`-Rp 50.000`, `Rp -50.000`, `-50.000 Rp`) is money leaving and
     * likewise poisons the extraction, unless it is itself a labelled
     * balance/fee figure set aside above; a spaced dash
     * (`- Rp 50.000`) is punctuation, not a sign. An abbreviated
     * (`Rp50rb`), space-grouped (`Rp 50 000`), separator-grouped
     * (`Rp 50-000`), exponent (`Rp 5e4`), range
     * (`Rp 50.000-75.000`) or arithmetic-expression
     * (`Rp 40.000+10.000`, `Rp 25.000x2`) figure likewise
     * refuses: the captured digits alone are not the amount. A
     * malformed or fractional
     * (non-zero sen) payment figure also refuses: whole-rupiah minor
     * units cannot represent it, and silently rescaling it (the old
     * `Rp 50,50` -> 5050) inflates the amount a hundredfold.
     */
    fun extractAmount(text: String): Long? {
        val candidates = collectAmountCandidates(text)
        if (candidates.isEmpty()) return null
        var amount: Long? = null
        for ((index, candidate) in candidates.withIndex()) {
            if (isNonPaymentFigure(text, candidates, index)) continue
            val value = paymentCandidateValue(text, candidate) ?: return null
            when {
                amount == null -> amount = value
                amount != value -> return null
            }
        }
        return amount
    }

    /** Every Rp/IDR figure in [text], deduplicated by digit span, in order. */
    private fun collectAmountCandidates(text: String): List<AmountCandidate> {
        val found = mutableListOf<AmountCandidate>()
        for ((regex, forceSigned) in listOf(
            IDR_PREFIX_REGEX to false,
            IDR_SIGNED_PREFIX_REGEX to true,
            IDR_SUFFIX_REGEX to false
        )) {
            for (match in regex.findAll(text)) {
                val group = match.groups[1] ?: continue
                val attachedSign = hasAttachedSign(text, match.range.first)
                if (found.none { it.span == group.range }) {
                    found.add(AmountCandidate(group.range, forceSigned || attachedSign))
                }
            }
        }
        return found.sortedWith(compareBy({ it.span.first }, { it.span.last }))
    }

    /**
     * The whole-rupiah value of one payment candidate, or null when the
     * figure poisons the extraction: signed (money leaving), abbreviated,
     * space/separator-grouped, one bound of a range, one term/factor
     * of an arithmetic expression, malformed or
     * fractional -- the captured
     * digits alone are not the amount, and guessing another figure
     * would risk confirming the wrong sale.
     */
    private fun paymentCandidateValue(text: String, candidate: AmountCandidate): Long? {
        if (candidate.signed) return null
        val rest = text.substring(candidate.span.last + 1)
        if (MULTIPLIER_SUFFIX_REGEX.find(rest)?.range?.first == 0) return null
        if (SPACE_GROUPED_SUFFIX_REGEX.find(rest)?.range?.first == 0 ||
            SEPARATOR_GROUPED_SUFFIX_REGEX.find(rest)?.range?.first == 0 ||
            RANGE_SUFFIX_REGEX.find(rest)?.range?.first == 0 ||
            RANGE_PREFIX_REGEX.containsMatchIn(
                text.substring(0, candidate.span.first)) ||
            EXPRESSION_SUFFIX_REGEX.find(rest)?.range?.first == 0 ||
            EXPRESSION_PREFIX_REGEX.containsMatchIn(
                text.substring(0, candidate.span.first)) ||
            hasSpaceGroupedPrefix(text, candidate.span)
        ) {
            return null
        }
        return parseIdrAmountString(text.substring(candidate.span))
    }

    /**
     * Whether a sign is attached to the figure whose match starts at
     * [matchStart], possibly with invisible format characters
     * between sign and figure (`-\u200BRp 50.000`,
     * `-\u200D50.000 Rp`, unicode minus included). The format
     * characters are invisible, so the figure still reads as
     * negative -- money leaving -- and checking only the
     * immediately preceding character let such a debit figure
     * parse as money arriving and auto-confirm a pending sale.
     * Whitespace between sign and figure stays a spaced dash
     * (punctuation, not a sign), so the lookback skips format
     * characters only, never whitespace.
     */
    private fun hasAttachedSign(text: String, matchStart: Int): Boolean {
        var index = matchStart - 1
        while (index >= 0 && isFormatChar(text[index])) index--
        return index >= 0 && (text[index] == '-' || text[index] == '\u2212')
    }

    /**
     * Whether the figure at [span] is a trailing group of a larger
     * grouped amount rather than the amount itself: either glued to
     * the preceding group (see [hasGluedGroupingPrefix]) or the
     * trailing three-digit group of a space-grouped amount in
     * suffix form (`50 500 Rp` captured as `500`). A figure after
     * `Rp ` or a word is not grouped.
     */
    private fun hasSpaceGroupedPrefix(text: String, span: IntRange): Boolean =
        hasGluedGroupingPrefix(text, span) ||
            isTrailingSpaceGroup(text, span)

    /**
     * Whether the figure at [span] is glued to a preceding group:
     * separator-grouped or exponent suffix form (`50/500 Rp`
     * captured as `500`, `5e4 Rp` as `4`), i.e. a grouping
     * separator or exponent marker immediately before the figure,
     * itself preceded by a digit. The separator set mirrors
     * SEPARATOR_GROUPED_SUFFIX_REGEX -- any punctuation or symbol
     * character except the figure-internal dot/comma (the hyphen
     * forms are already poisoned as signed figures) -- and a
     * non-ASCII digit immediately before the figure is a group
     * continuing in another script. A format character between a
     * digit and the figure glues the same way. A prefix-form
     * figure is preceded by the currency token or whitespace,
     * never by this shape.
     */
    private fun hasGluedGroupingPrefix(text: String, span: IntRange): Boolean {
        val beforeIndex = span.first - 1
        if (beforeIndex >= 0 && isNonAsciiNumber(text[beforeIndex])) {
            return true
        }
        if (beforeIndex >= 1 &&
            (isGroupingSeparator(text[beforeIndex]) ||
                text[beforeIndex] in "eE") &&
            text[beforeIndex - 1].isDigit()
        ) {
            return true
        }
        return beforeIndex >= 1 && isFormatChar(text[beforeIndex]) &&
            text[beforeIndex - 1].isDigit()
    }

    /**
     * Whether the figure at [span] is the trailing group of a
     * space-grouped amount in suffix form (`50 500 Rp` captured as
     * `500`): a plain three-digit figure immediately preceded by a
     * one-to-three-digit group and a grouping space (a format
     * character glues the group the same way). A figure after
     * `Rp ` or a word is not grouped.
     */
    private fun isTrailingSpaceGroup(text: String, span: IntRange): Boolean {
        val figure = text.substring(span)
        if (figure.length != 3 || figure.any { !it.isDigit() }) return false
        val spaceIndex = span.first - 1
        if (spaceIndex < 1 ||
            (!text[spaceIndex].isWhitespace() && !isFormatChar(text[spaceIndex]))
        ) {
            return false
        }
        var groupStart = spaceIndex - 1
        if (!text[groupStart].isDigit()) return false
        while (groupStart >= 0 && text[groupStart].isDigit()) groupStart--
        return spaceIndex - 1 - groupStart in 1..3
    }

    /**
     * Whether the candidate at [index] is labelled as balance/fee/etc.
     * A label before the figure counts only within its own clause, so
     * `saldo Rp 1.000.000. QRIS masuk Rp 50.000` taints only the first
     * figure. A label after the figure counts only when it immediately
     * follows and is not merely introducing the next figure. The payment
     * phrase `saldo masuk` is not a balance label.
     *
     * Segments are sliced from the original [text] at the candidate
     * spans and only then lowercased: lowercasing the whole text
     * first shifts indices wherever a character lowercases to a
     * different length (U+0130 becomes two characters), which hid
     * the label from the figure it belonged to.
     *
     * Punctuation between a label and its figure does not sever
     * them either: the dot in "Saldo Rp. 50.000" belongs to the
     * currency spelling, and "Saldo akhir, Rp 50.000" (or a label
     * line above the amount) is apposition, not a new clause.
     * Only a full stop with clause text after it -- a label in its
     * own earlier sentence -- still bounds the clause.
     */
    private fun isNonPaymentFigure(
        text: String,
        candidates: List<AmountCandidate>,
        index: Int
    ): Boolean {
        val span = candidates[index].span
        val segStart = if (index == 0) 0 else candidates[index - 1].span.last + 1
        val segEnd = candidates.getOrNull(index + 1)?.span?.first ?: text.length
        val before = text.substring(segStart, span.first).lowercase()
        val after = text.substring(span.last + 1, segEnd).lowercase()

        val clauseSource = before.replace(TRAILING_CURRENCY_REGEX, "")
            .trimEnd { it.isWhitespace() || it in ",;|" }
        val clause = clauseSource.split('.', ',', ';', '|', '\n').last()
            .replace("saldo masuk", " ")
        if (NON_PAYMENT_LABELS.any { clause.contains(it) }) return true

        val afterTrimmed = after.trimStart {
            it.isWhitespace() || it in ":,-;|"
        }
        if (afterTrimmed.startsWith("saldo masuk")) return false
        for (label in NON_PAYMENT_LABELS) {
            if (afterTrimmed.startsWith(label)) {
                val rest = afterTrimmed.substring(label.length)
                val hasNext = index + 1 < candidates.size
                if (!hasNext || rest.any { it in ".;|\n" }) return true
            }
        }
        return false
    }

    /**
     * Parse a numeric IDR token into whole Rupiah minor units. Accepts
     * plain digits, thousands grouping with a consistent `.` or `,`
     * separator (`50.000`, `1,500,000`), and an optional two-digit
     * fraction (`50.000,00`) only when the fraction is zero. A non-zero
     * fraction (`50,50`), malformed grouping (`50.00.000`, `5.0000`), or
     * overflow returns null rather than a rescaled or truncated value.
     */
    fun parseIdrAmountString(raw: String): Long? {
        val token = raw.trim()
        if (token.isEmpty() || token.any { !it.isDigit() && it != '.' && it != ',' }) {
            return null
        }
        val lastSep = token.lastIndexOfAny(charArrayOf('.', ','))
        val intPart: String
        if (lastSep >= 0 && token.length - lastSep - 1 == 2) {
            if (token.substring(lastSep + 1) != "00") return null
            intPart = token.substring(0, lastSep)
        } else {
            intPart = token
        }
        val digits: String = if (intPart.contains('.') || intPart.contains(',')) {
            val sep = if (intPart.contains('.')) '.' else ','
            if (intPart.contains(if (sep == '.') ',' else '.')) return null
            val groups = intPart.split(sep)
            if (groups.first().isEmpty() || groups.first().length > 3) return null
            if (groups.drop(1).any { it.length != 3 }) return null
            groups.joinToString("")
        } else {
            intPart
        }
        return digits.toLongOrNull()
    }

    // Digit span of an Rp/IDR figure, and whether a sign is attached.
    private data class AmountCandidate(val span: IntRange, val signed: Boolean)

    /** Extract sender / payer name from notification body if present. */
    fun extractSenderName(text: String): String? {
        val candidate = SENDER_REGEX.find(text)?.groups?.get(1)?.value
            ?.trim { it.isWhitespace() || it == '\u0085' }
            ?: return null
        val tokens = candidate.split(Regex("""[\s\p{Z}\u0085]+"""))
            .filter { it.isNotEmpty() }
        val firstToken = tokens.firstOrNull()?.lowercase() ?: ""
        val notAName = firstToken in NON_SENDER_FIRST_TOKENS ||
            tokens.any { it.equals("rp", ignoreCase = true) || it.equals("idr", ignoreCase = true) }
        if (candidate.isEmpty() || candidate.length > 60 || notAName) return null
        return candidate
    }

    private fun formatIdr(amount: Long): String {
        return "Rp %,d".format(java.util.Locale.GERMAN, amount)
    }
}
