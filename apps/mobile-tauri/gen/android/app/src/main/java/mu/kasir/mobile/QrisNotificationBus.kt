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

    private fun isSameNotification(a: ParsedQrisPayment, b: ParsedQrisPayment): Boolean =
        a.packageName == b.packageName &&
            a.amountMinor == b.amountMinor &&
            a.timestamp == b.timestamp &&
            normalize(a.rawText) == normalize(b.rawText)

    private fun normalize(text: String): String =
        text.split(Regex("\\s+")).filter { it.isNotEmpty() }
            .joinToString(" ").lowercase()

    fun getRecent(): List<ParsedQrisPayment> = recentPayments.toList()
}
