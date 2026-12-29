package mu.kasir.mobile

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/**
 * Refusal paths for the QRIS listener content decisions, the event
 * bus, and the at-rest wrapped-secret format. Pure JVM tests: no
 * Android runtime, so the Keystore and NotificationListenerService
 * bodies themselves stay covered only by their extracted decisions.
 */
class QrisListenerRefusalTest {

    // A group summary aggregates several payments; its amount is a
    // total, never evidence one specific sale was paid.
    @Test
    fun groupSummaryFlagRefusedOtherFlagsPass() {
        assertTrue(QrisNotificationContent.isGroupSummary(0x00000200))
        assertTrue(QrisNotificationContent.isGroupSummary(0x00000200 or 0x10))
        assertFalse(QrisNotificationContent.isGroupSummary(0x10))
        assertFalse(QrisNotificationContent.isGroupSummary(0))
    }

    // Interpolating a null title used to prepend the literal "null"
    // to the payment text that dedupe/fingerprints are built from.
    @Test
    fun assembleNeverPrependsNullTitle() {
        assertEquals(
            "Dana masuk Rp 50.000",
            QrisNotificationContent.assemble(null, "Dana masuk Rp 50.000", null)
        )
        assertEquals(
            "Dana masuk Rp 50.000",
            QrisNotificationContent.assemble("  ", "Dana masuk Rp 50.000", null)
        )
    }

    @Test
    fun assemblePrefersBigTextThenTextThenTitle() {
        assertEquals("BCA big", QrisNotificationContent.assemble("BCA", "text", "big"))
        assertEquals("BCA text", QrisNotificationContent.assemble("BCA", "text", " "))
        assertEquals("BCA", QrisNotificationContent.assemble("BCA", null, null))
        assertEquals("", QrisNotificationContent.assemble(null, null, null))
    }

    // A corrupt wrapped entry must refuse loudly, never read as
    // absent: absent is the signal to generate a fresh install key.
    @Test
    fun splitWrappedRefusesMalformedEntries() {
        for (bad in listOf("", "abc", ":abc", "abc:")) {
            assertThrows(IllegalArgumentException::class.java) {
                AtRestKeyStore.splitWrapped(bad, "install-key")
            }
        }
        assertEquals(
            listOf("aXY=", "Y2lwaGVy"),
            AtRestKeyStore.splitWrapped("aXY=:Y2lwaGVy", "install-key")
        )
    }

    // The bus is a process-global singleton shared with other tests,
    // so every event here carries a unique rawText.
    private fun uniqueEvent(rawText: String, timestamp: Long) = ParsedQrisPayment(
        "BCA", 50000L, "Rp 50.000",
        "$rawText ${System.nanoTime()}", "com.bca", timestamp
    )

    // Identical notifications posted concurrently must deliver once:
    // the dedupe check and insert are one atomic step.
    @Test
    fun busConcurrentIdenticalPostsDeliverOnce() {
        val event = uniqueEvent("QRIS masuk Rp 50.000 dari CONCURRENT", System.currentTimeMillis())
        val deliveries = AtomicInteger(0)
        val unsub = QrisNotificationBus.subscribe { deliveries.incrementAndGet() }
        val pool = Executors.newFixedThreadPool(16)
        try {
            val start = CountDownLatch(1)
            val done = CountDownLatch(16)
            repeat(16) {
                pool.execute {
                    start.await()
                    QrisNotificationBus.post(event)
                    done.countDown()
                }
            }
            start.countDown()
            assertTrue(done.await(10, TimeUnit.SECONDS))
            assertEquals(1, deliveries.get())
        } finally {
            pool.shutdownNow()
            unsub()
        }
    }

    // A future-dated event is refused and not recorded, so the same
    // payment can still deliver when its time is no longer future.
    @Test
    fun busFutureEventRefusedAndNotRecorded() {
        val now = System.currentTimeMillis()
        val event = uniqueEvent("QRIS masuk Rp 50.000 dari FUTURE", now + 3_600_000L)
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(event)
            assertEquals(0, deliveries)
            QrisNotificationBus.post(event.copy(timestamp = now))
            assertEquals(1, deliveries)
        } finally {
            unsub()
        }
    }

    @Test
    fun busRecentCacheIsCappedAndEvictsOldest() {
        val now = System.currentTimeMillis()
        val mine = (0..20).map { uniqueEvent("QRIS masuk evict $it", now + it) }
        for (event in mine) QrisNotificationBus.post(event)
        val recent = QrisNotificationBus.getRecent()
        assertTrue(recent.size <= 20)
        assertFalse(recent.any { it.rawText == mine.first().rawText })
    }
}
