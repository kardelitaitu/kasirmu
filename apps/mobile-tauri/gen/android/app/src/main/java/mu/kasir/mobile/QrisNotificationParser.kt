package mu.kasir.mobile

data class ParsedQrisPayment(
    val provider: String,
    val amountMinor: Long,
    val amountFormatted: String,
    val rawText: String,
    val packageName: String,
    val timestamp: Long
)

/**
 * Parses push notification content from Indonesian banking and e-wallet apps
 * to extract settled QRIS payments with zero payment gateway MDR fees.
 *
 * Kotlin twin of the Rust parser in `crates/qris-core/src/notification.rs`:
 * same package allowlist, same keywords, same amount semantics, same test
 * vectors. Keep the two in sync — this listener path is the live
 * auto-confirm surface, so a laxer twin here reopens every hole the Rust
 * side closed.
 */
object QrisNotificationParser {
    // Candidate number tokens labelled Rp/IDR, prefix or suffix form.
    private val IDR_PREFIX_REGEX = Regex(
        """\b(?:rp\.?|idr)\s*([0-9](?:[0-9.,]*[0-9])?)""",
        RegexOption.IGNORE_CASE
    )
    private val IDR_SUFFIX_REGEX = Regex(
        """([0-9](?:[0-9.,]*[0-9])?)\s*(?:rp|idr)\b""",
        RegexOption.IGNORE_CASE
    )

    // Exact package names of Indonesian banks and e-wallets. Matching is
    // exact, never prefix: Android package names are attacker-controlled
    // (anyone can publish `com.bca.evil`), so a prefix match would let a
    // spoofed app inherit a bank's trust and auto-confirm a sale. New
    // legitimate packages are added here explicitly (and in the Rust twin).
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
    private val REJECT_KEYWORDS = listOf(
        "transfer keluar", "pembelian", "beli pulsa", "pulsa", "tagihan",
        "anda telah membayar", "kamu telah bayar", "saldo terpotong",
        "kamu telah kirim", "debet", "debit", "otp", "kode rahasia",
        "jangan berikan", "pin anda", "kode verifikasi"
    )

    // Labels marking an Rp figure as something other than the paid amount:
    // account balance, fees, deductions, cashback.
    private val NON_PAYMENT_LABELS = listOf(
        "saldo", "balance", "sisa", "biaya", "fee", "admin", "potongan", "cashback"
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
        val lowerContent = content.lowercase()
        val lowerPkg = packageName.lowercase()

        if (!isKnownPaymentApp(lowerPkg)) return null
        if (PAYMENT_KEYWORDS.none { lowerContent.contains(it) }) return null
        if (REJECT_KEYWORDS.any { lowerContent.contains(it) }) return null

        val amountMinor = extractAmount(content) ?: return null
        if (amountMinor <= 0) return null

        return ParsedQrisPayment(
            provider = resolveProvider(lowerPkg),
            amountMinor = amountMinor,
            amountFormatted = formatIdr(amountMinor),
            rawText = content,
            packageName = packageName,
            timestamp = postTime
        )
    }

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
     * the wrong sale — so the result is null. A malformed or fractional
     * (non-zero sen) payment figure also refuses: whole-rupiah minor
     * units cannot represent it, and silently rescaling it (the old
     * `Rp 50,50` -> 5050) inflates the amount a hundredfold.
     */
    fun extractAmount(text: String): Long? {
        val candidates = mutableSetOf<IntRange>()
        for (regex in listOf(IDR_PREFIX_REGEX, IDR_SUFFIX_REGEX)) {
            for (match in regex.findAll(text)) {
                val group = match.groups[1] ?: continue
                candidates.add(group.range)
            }
        }
        if (candidates.isEmpty()) return null
        val spans = candidates.sortedBy { it.first }

        val lower = text.lowercase()
        var amount: Long? = null
        for ((index, span) in spans.withIndex()) {
            if (isNonPaymentFigure(lower, spans, index)) continue
            // A malformed/fractional payment figure poisons the extraction:
            // falling back to another figure would be guessing.
            val value = parseIdrAmountString(text.substring(span)) ?: return null
            when {
                amount == null -> amount = value
                amount != value -> return null
            }
        }
        return amount
    }

    /**
     * Whether the candidate at [index] is labelled as balance/fee/etc.
     * A label before the figure counts only within its own clause, so
     * `saldo Rp 1.000.000. QRIS masuk Rp 50.000` taints only the first
     * figure. A label after the figure counts only when it immediately
     * follows and is not merely introducing the next figure. The payment
     * phrase `saldo masuk` is not a balance label.
     */
    private fun isNonPaymentFigure(lower: String, spans: List<IntRange>, index: Int): Boolean {
        val span = spans[index]
        val segStart = if (index == 0) 0 else spans[index - 1].last + 1
        val segEnd = spans.getOrNull(index + 1)?.first ?: lower.length
        val before = lower.substring(segStart, span.first)
        val after = lower.substring(span.last + 1, segEnd)

        val clause = before.split('.', ',', ';', '|', '\n').last()
            .replace("saldo masuk", " ")
        if (NON_PAYMENT_LABELS.any { clause.contains(it) }) return true

        val afterTrimmed = after.trimStart(' ', ':', '-')
        if (afterTrimmed.startsWith("saldo masuk")) return false
        for (label in NON_PAYMENT_LABELS) {
            if (afterTrimmed.startsWith(label)) {
                val rest = afterTrimmed.substring(label.length)
                val hasNext = index + 1 < spans.size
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

    private fun formatIdr(amount: Long): String {
        return "Rp %,d".format(java.util.Locale.GERMAN, amount)
    }
}
