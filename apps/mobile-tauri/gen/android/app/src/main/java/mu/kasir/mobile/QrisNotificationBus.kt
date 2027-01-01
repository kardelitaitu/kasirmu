package mu.kasir.mobile

import java.util.concurrent.ConcurrentLinkedDeque
import java.util.concurrent.CopyOnWriteArrayList

/**
 * In-memory thread-safe event bus and circular cache for detected QRIS payments.
 *
 * Guards mirror the Rust `QrisMatchEngine` in
 * `crates/qris-core/src/notification.rs`: an identical notification
 * re-delivered by the OS must not confirm twice, while distinct payments
 * of the same amount in the same millisecond (different text/sender)
 * must both pass; timestamps beyond tolerated future clock skew are
 * dropped, never delivered.
 */
object QrisNotificationBus {
    private val listeners = CopyOnWriteArrayList<(ParsedQrisPayment) -> Unit>()
    private val recentPayments = ConcurrentLinkedDeque<ParsedQrisPayment>()
    private const val MAX_RECENT = 20

    // Android postTime and the POS clock are the same device in the real
    // listener path, so this only absorbs small clock adjustments.
    private const val MAX_FUTURE_SKEW_MS = 120_000L

    fun subscribe(listener: (ParsedQrisPayment) -> Unit): () -> Unit {
        listeners.add(listener)
        return { listeners.remove(listener) }
    }

    // Synchronized so the dedupe check, insert and eviction are one
    // atomic step: without it two threads posting the identical
    // notification concurrently can both pass the check and deliver
    // twice, which is exactly the double-confirm this bus exists to
    // prevent. Listeners are invoked under the lock; the production
    // listener only hops to the UI thread, and the monitor is
    // reentrant if a listener posts back into the bus.
    @Synchronized
    fun post(event: ParsedQrisPayment) {
        if (event.timestamp > System.currentTimeMillis() + MAX_FUTURE_SKEW_MS) {
            return
        }
        if (recentPayments.any { isSameNotification(it, event) }) {
            return
        }
        recentPayments.addFirst(event)
        while (recentPayments.size > MAX_RECENT) {
            recentPayments.pollLast()
        }
        for (listener in listeners) {
            try {
                listener(event)
            } catch (_: Exception) {}
        }
    }

    // Sender is part of the identity, as in the Rust fingerprint:
    // distinct payments of the same amount in the same millisecond
    // from different senders must both pass even when the text is
    // identical. Compared under the same normalization as the raw
    // text (case and Unicode whitespace), so a re-delivery that
    // only recases or respaces the text -- and with it the
    // extracted sender -- still dedupes instead of confirming twice.
    private fun isSameNotification(a: ParsedQrisPayment, b: ParsedQrisPayment): Boolean =
        a.packageName == b.packageName &&
            a.amountMinor == b.amountMinor &&
            a.timestamp == b.timestamp &&
            sameIdentityText(a.senderName, b.senderName) &&
            sameIdentityText(a.rawText, b.rawText)

    private fun sameIdentityText(a: String?, b: String?): Boolean {
        if (a == null || b == null) return a == b
        val bVariants = normalizeVariants(b)
        return normalizeVariants(a).any { it in bVariants }
    }

    // Unicode whitespace, not just ASCII: bank notifications carry
    // NBSP and friends (the parser already treats them as
    // separators), and a re-delivery encoding the same text with a
    // different whitespace character is the same notification. The
    // Rust fingerprint splits on Unicode whitespace the same way,
    // U+0085 (NEL) included -- it is category Cc, so \p{Z} alone
    // misses it and a NEL-spelled re-delivery confirmed twice.
    //
    // Invisible format characters are ambiguous exactly as in the
    // parser's keyword scan: stripped, one rejoins a split word
    // ("ma\u200Bsuk" -> "masuk"); spaced, it separates joined
    // words ("BUDI\u200BSANTOSO" -> "BUDI SANTOSO"). Both readings
    // are identity variants and either matching dedupes: leaving
    // the characters in the identity let a re-delivery carrying
    // one confirm a second same-amount sale, while the parser had
    // already accepted the text as the same payment. Every Unicode
    // format character (category Cf), not an enumerated zero-width
    // list: the parser treats the left-to-right/right-to-left
    // marks, bidi embeddings/isolates and the Arabic letter mark
    // as invisible too, so a re-delivery carrying one of those
    // parses as the same payment and must dedupe as one -- the
    // enumerated list here let each of them confirm twice.
    private val FORMAT_CHARS_REGEX = Regex("\\p{Cf}+")

    private fun normalizeVariants(text: String): List<String> =
        listOf(false, true).map { spaced ->
            val prepared = if (spaced) {
                text.replace(FORMAT_CHARS_REGEX, " ")
            } else {
                text.replace(FORMAT_CHARS_REGEX, "")
            }
            prepared.split(Regex("[\\s\\p{Z}\\u0085]+"))
                .filter { it.isNotEmpty() }
                .joinToString(" ").lowercase()
        }.distinct()

    fun getRecent(): List<ParsedQrisPayment> = recentPayments.toList()

    // The one forwarding shape for both activity sites (live event
    // and recent-payments bridge), so the two can never drift apart
    // field by field. senderName is part of the identity, not
    // decoration: the WebView auto-confirm fingerprint includes it,
    // and this bus deliberately lets distinct same-amount,
    // same-millisecond payments from different senders both pass --
    // forwarding without the sender collapsed those two payments
    // into one UI fingerprint, so the second sale could never
    // auto-confirm. A missing sender stays an explicit null entry,
    // matching the Rust DTO; JSONObject(Map) wraps it as JSON null,
    // where a hand-built put(name, null) would drop the key.
    fun forwardingPayload(event: ParsedQrisPayment): Map<String, Any?> = mapOf(
        "provider" to event.provider,
        "amountMinor" to event.amountMinor,
        "amountFormatted" to event.amountFormatted,
        "rawText" to event.rawText,
        "packageName" to event.packageName,
        "senderName" to event.senderName,
        "timestamp" to event.timestamp
    )
}
