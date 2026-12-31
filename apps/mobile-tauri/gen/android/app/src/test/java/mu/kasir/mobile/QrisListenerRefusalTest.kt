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

    // enabled_notification_listeners is a colon-separated list of
    // flattened components (package/class). A substring check reports
    // our listener enabled when only a lookalike package
    // (mu.kasir.mobile.evil) or another app whose class name carries
    // our package string is enabled, so the UI arms QRIS auto-confirm
    // that can never fire. Only an exact package component counts.
    @Test
    fun listenerEnabledRequiresExactPackageComponent() {
        val ours = "mu.kasir.mobile"
        assertTrue(
            QrisNotificationContent.isListenerEnabled(
                "com.bca/com.bca.Listener:mu.kasir.mobile/.QrisNotificationListenerService",
                ours
            )
        )
        assertTrue(
            QrisNotificationContent.isListenerEnabled(
                "mu.kasir.mobile/mu.kasir.mobile.QrisNotificationListenerService",
                ours
            )
        )
        for (bad in listOf(
            null,
            "",
            "com.bca/com.bca.Listener",
            "mu.kasir.mobile.evil/com.evil.Listener",
            "com.mu.kasir.mobile/com.evil.Listener",
            "com.evil/mu.kasir.mobile.QrisNotificationListenerService",
            "mu.kasir.mobile",
            // Our package, but not our listener class: a stale entry
            // left by a class rename, or another component, must not
            // read as the QRIS listener being enabled.
            "mu.kasir.mobile/com.evil.Listener",
            "mu.kasir.mobile/.OldQrisListenerService",
            "mu.kasir.mobile/mu.kasir.mobile.OtherService",
            "mu.kasir.mobile/.QrisNotificationListenerServiceEvil",
            "mu.kasir.mobile/",
            "/.QrisNotificationListenerService",
            "MU.KASIR.MOBILE/.QrisNotificationListenerService"
        )) {
            assertFalse(
                "must not read as enabled: $bad",
                QrisNotificationContent.isListenerEnabled(bad, ours)
            )
        }
        assertFalse(QrisNotificationContent.isListenerEnabled("mu.kasir.mobile/.QrisNotificationListenerService", ""))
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
