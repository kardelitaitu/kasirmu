package mu.kasir.mobile

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Behaviour pins for the QRIS event bus dedupe identity and listener
 * lifecycle. The identity mirrors the Rust `QrisMatchEngine`
 * fingerprint in `crates/qris-core/src/notification.rs`: package,
 * amount, timestamp, sender, and normalized raw text. Pure JVM
 * tests, no Android runtime.
 *
 * The bus is a process-global singleton shared with other tests, so
 * every event here carries a unique marker in its raw text; variants
 * of one event are derived from the same base string so the marker
 * (and therefore the identity) is shared exactly where intended.
 */
private const val SENDER_NAME = "BUDI SANTOSO"

class QrisNotificationBusTest {

    private fun event(
        rawText: String,
        timestamp: Long = System.currentTimeMillis(),
        amountMinor: Long = 50000L,
        packageName: String = "com.bca",
        senderName: String? = null
    ) = ParsedQrisPayment(
        "BCA", amountMinor, "Rp 50.000", rawText, packageName, timestamp,
        senderName
    )

    private fun uniqueRaw(label: String) =
        "QRIS masuk Rp 50.000 dari $label ${System.nanoTime()}"

    // An OS re-delivery whose text differs only in case and ASCII
    // whitespace runs is the same notification, never a second
    // confirmation.
    @Test
    fun dedupeNormalizesCaseAndWhitespaceRuns() {
        val raw = uniqueRaw("CASEWS")
        val now = System.currentTimeMillis()
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(event(raw, timestamp = now))
            QrisNotificationBus.post(
                event(raw.uppercase().replace(" ", "  \t "), timestamp = now)
            )
            assertEquals(1, deliveries)
        } finally {
            unsub()
        }
    }

    // Bank notifications carry Unicode whitespace (the parser already
    // treats NBSP and friends as separators). A re-delivery encoding
    // the same text with NBSP / em-space instead of plain spaces is
    // still the same notification; the Rust fingerprint's
    // split_whitespace already reads it that way.
    @Test
    fun dedupeNormalizesUnicodeWhitespace() {
        val raw = uniqueRaw("UNICODEWS")
        val now = System.currentTimeMillis()
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(event(raw, timestamp = now))
            QrisNotificationBus.post(
                event(
                    raw.replace(" ", "\u00A0").replace("dari", "dari\u2003"),
                    timestamp = now
                )
            )
            assertEquals(1, deliveries)
        } finally {
            unsub()
        }
    }

    // U+0085 (NEL) is Unicode whitespace to the Rust fingerprint's
    // split_whitespace but category Cc, so the bus normalize set
    // [\s\p{Z}] missed it: a re-delivery respaced with NEL (and
    // its sender respaced with NBSP) read as a second payment and
    // could confirm twice. A genuinely different sender in the
    // same spelling still delivers.
    @Test
    fun dedupeNormalizesNelAndSenderWhitespace() {
        val raw = uniqueRaw("NELWS")
        val now = System.currentTimeMillis()
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(
                event(raw, timestamp = now, senderName = SENDER_NAME))
            QrisNotificationBus.post(
                event(
                    raw.replace(" ", "\u0085"),
                    timestamp = now,
                    senderName = "BUDI\u00A0SANTOSO"
                )
            )
            assertEquals(1, deliveries)
            QrisNotificationBus.post(
                event(
                    raw.replace(" ", "\u0085"),
                    timestamp = now,
                    senderName = "SITI"
                )
            )
            assertEquals(2, deliveries)
        } finally {
            unsub()
        }
    }

    // Distinct payments of the same amount in the same millisecond
    // from different senders must both pass, even when the
    // notification text itself is identical: sender is part of the
    // dedupe identity, as in the Rust fingerprint.
    @Test
    fun distinctSenderSameTextBothDeliver() {
        val raw = uniqueRaw("SENDER")
        val now = System.currentTimeMillis()
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(event(raw, timestamp = now, senderName = "SITI"))
            QrisNotificationBus.post(event(raw, timestamp = now, senderName = "BUDI"))
            assertEquals(2, deliveries)
            // The identical sender re-delivered still dedupes.
            QrisNotificationBus.post(event(raw, timestamp = now, senderName = "SITI"))
            assertEquals(2, deliveries)
        } finally {
            unsub()
        }
    }

    // Sender identity is case-insensitive, like the normalized raw
    // text: a re-delivery that only recases the text (and with it
    // the extracted sender) must not confirm twice.
    @Test
    fun senderCaseVariantStillDedupes() {
        val raw = uniqueRaw("SENDERCASE")
        val now = System.currentTimeMillis()
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(event(raw, timestamp = now, senderName = "SITI"))
            QrisNotificationBus.post(
                event(raw.lowercase(), timestamp = now, senderName = "Siti")
            )
            assertEquals(1, deliveries)
        } finally {
            unsub()
        }
    }

    // Package, amount, and timestamp each distinguish a payment:
    // changing any one of them is a new event, not a re-delivery.
    @Test
    fun identityFieldsEachDistinguish() {
        val raw = uniqueRaw("IDENTITY")
        val now = System.currentTimeMillis()
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(event(raw, timestamp = now))
            QrisNotificationBus.post(
                event(raw, timestamp = now, packageName = "id.co.bri.brimo")
            )
            QrisNotificationBus.post(
                event(raw, timestamp = now, amountMinor = 51000L)
            )
            QrisNotificationBus.post(event(raw, timestamp = now - 60_000L))
            assertEquals(4, deliveries)
        } finally {
            unsub()
        }
    }

    // Unsubscribing stops delivery for that listener only, and
    // unsubscribing twice is harmless (activity teardown can race
    // a second destroy path).
    @Test
    fun unsubscribeStopsDeliveryAndIsIdempotent() {
        val raw = uniqueRaw("UNSUB")
        var first = 0
        var second = 0
        val unsubFirst = QrisNotificationBus.subscribe { first++ }
        val unsubSecond = QrisNotificationBus.subscribe { second++ }
        try {
            unsubFirst()
            unsubFirst()
            QrisNotificationBus.post(event(raw))
            assertEquals(0, first)
            assertEquals(1, second)
        } finally {
            unsubFirst()
            unsubSecond()
        }
    }

    // One listener throwing must not starve later listeners, and
    // the event is still recorded: it stays in the recent cache
    // for the JS poll path, and a re-delivery does not re-notify.
    @Test
    fun throwingListenerDoesNotBlockLaterListeners() {
        val raw = uniqueRaw("THROWING")
        val now = System.currentTimeMillis()
        var deliveries = 0
        val unsubBad = QrisNotificationBus.subscribe {
            throw RuntimeException("listener boom")
        }
        val unsubGood = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(event(raw, timestamp = now))
            assertEquals(1, deliveries)
            assertTrue(
                QrisNotificationBus.getRecent().any { it.rawText == raw }
            )
            QrisNotificationBus.post(event(raw, timestamp = now))
            assertEquals(1, deliveries)
        } finally {
            unsubBad()
            unsubGood()
        }
    }

    // Subscribing does not replay history: a late subscriber (the
    // activity recreating) reads getRecent() via the JS bridge
    // instead, and only new posts are delivered live.
    @Test
    fun lateSubscriberGetsNoReplayButRecentHasIt() {
        val raw = uniqueRaw("LATE")
        QrisNotificationBus.post(event(raw))
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            assertEquals(0, deliveries)
            assertTrue(
                QrisNotificationBus.getRecent().any { it.rawText == raw }
            )
            QrisNotificationBus.post(event(uniqueRaw("LATE2")))
            assertEquals(1, deliveries)
        } finally {
            unsub()
        }
    }

    // getRecent is newest-first (the JS bridge forwards it as-is)
    // and a returned list is a snapshot: later posts do not mutate
    // a list a caller is still reading.
    @Test
    fun recentIsNewestFirstSnapshot() {
        val marker = System.nanoTime().toString()
        fun mine() = QrisNotificationBus.getRecent()
            .filter { it.rawText.contains(marker) }
            .map { it.rawText }
        val a = "QRIS masuk A $marker"
        val b = "QRIS masuk B $marker"
        val c = "QRIS masuk C $marker"
        QrisNotificationBus.post(event(a))
        QrisNotificationBus.post(event(b))
        val snapshot = QrisNotificationBus.getRecent()
        assertEquals(listOf(b, a), mine())
        QrisNotificationBus.post(event(c))
        assertEquals(
            listOf(b, a),
            snapshot.filter { it.rawText.contains(marker) }
                .map { it.rawText }
        )
        assertEquals(listOf(c, b, a), mine())
    }

    // A timestamp inside the tolerated future clock skew still
    // delivers; only beyond-skew events are refused (pinned in
    // QrisListenerRefusalTest).
    @Test
    fun withinFutureSkewDelivers() {
        val raw = uniqueRaw("SKEW")
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(
                event(raw, timestamp = System.currentTimeMillis() + 60_000L)
            )
            assertEquals(1, deliveries)
        } finally {
            unsub()
        }
    }

    // A re-delivery carrying an invisible format character is the
    // same notification, never a second confirmation: inside a
    // word it rejoins when stripped, as the only separator it
    // separates when spaced, and in the sender identity the same
    // two readings apply. A genuinely different sender of the same
    // amount in the same millisecond still passes.
    @Test
    fun dedupeIgnoresInvisibleFormatCharacters() {
        val raw = uniqueRaw("FMTCHAR")
        val now = System.currentTimeMillis()
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(
                event(raw, timestamp = now, senderName = SENDER_NAME)
            )
            QrisNotificationBus.post(
                event(
                    raw.replace("masuk", "ma\u200Bsuk"),
                    timestamp = now,
                    senderName = SENDER_NAME
                )
            )
            QrisNotificationBus.post(
                event(
                    raw.replace("dari FMTCHAR", "dari\uFEFFFMTCHAR"),
                    timestamp = now,
                    senderName = "BUDI\u200BSANTOSO"
                )
            )
            QrisNotificationBus.post(
                event(
                    raw.replace("Rp", "Rp\uFEFF"),
                    timestamp = now,
                    senderName = "BU\u00ADDI SANTOSO"
                )
            )
            assertEquals(1, deliveries)
            QrisNotificationBus.post(
                event(raw, timestamp = now, senderName = "SITI")
            )
            assertEquals(2, deliveries)
        } finally {
            unsub()
        }
    }

    // Format characters beyond the enumerated zero-width set --
    // the left-to-right / right-to-left marks (U+200E/U+200F),
    // bidi isolates (U+2066-U+2069) and the Arabic letter mark
    // (U+061C) -- are just as invisible, and the parser now treats
    // every Unicode format character (category Cf) as invisible,
    // so a settled text carrying one parses as the same payment.
    // The dedupe identity listed only U+00AD/U+200B-U+200D/U+2060/
    // U+FEFF, so a re-delivery carrying e.g. an LRM inside a word,
    // an RLM as the only separator, or a bidi isolate inside the
    // sender name read as a different notification and confirmed
    // a second same-amount sale. Every Cf character gets the same
    // stripped/spaced readings; a genuinely different sender of
    // the same amount in the same millisecond still passes.
    @Test
    fun dedupeIgnoresFormatCharactersBeyondZeroWidthSet() {
        val raw = uniqueRaw("FMTFULL")
        val now = System.currentTimeMillis()
        var deliveries = 0
        val unsub = QrisNotificationBus.subscribe { deliveries++ }
        try {
            QrisNotificationBus.post(
                event(raw, timestamp = now, senderName = "BUDI SANTOSO")
            )
            QrisNotificationBus.post(
                event(
                    raw.replace("masuk", "ma\u200Esuk"),
                    timestamp = now,
                    senderName = "BUDI SANTOSO"
                )
            )
            QrisNotificationBus.post(
                event(
                    raw.replace("dari FMTFULL", "dari\u200FFMTFULL"),
                    timestamp = now,
                    senderName = "BUDI SANTOSO"
                )
            )
            QrisNotificationBus.post(
                event(
                    raw.replace("Rp", "Rp\u061C"),
                    timestamp = now,
                    senderName = "BUDI SANTOSO"
                )
            )
            QrisNotificationBus.post(
                event(raw, timestamp = now, senderName = "BUDI\u2066SANTOSO")
            )
            assertEquals(1, deliveries)
            QrisNotificationBus.post(
                event(raw, timestamp = now, senderName = "SITI")
            )
            assertEquals(2, deliveries)
        } finally {
            unsub()
        }
    }

    // The WebView auto-confirm fingerprint includes senderName, and
    // the bus deliberately lets distinct same-amount/same-millisecond
    // payments from different senders both pass. The forwarding
    // payload must therefore carry the sender: when the activity
    // built the JSON by hand without it, both payments collapsed to
    // one fingerprint in the UI and the second sale could never
    // auto-confirm. A missing sender stays an explicit null entry,
    // matching the Rust DTO, never a dropped key.
    @Test
    fun forwardingPayloadCarriesSenderIdentity() {
        val raw = uniqueRaw("FWD")
        val now = System.currentTimeMillis()
        val siti = QrisNotificationBus.forwardingPayload(
            event(raw, timestamp = now, senderName = "SITI")
        )
        val budi = QrisNotificationBus.forwardingPayload(
            event(raw, timestamp = now, senderName = "BUDI")
        )
        assertEquals("SITI", siti["senderName"])
        assertEquals("BUDI", budi["senderName"])
        assertTrue(siti != budi)
        assertEquals(50000L, siti["amountMinor"])
        assertEquals(now, siti["timestamp"])
        val anonymous = QrisNotificationBus.forwardingPayload(
            event(raw, timestamp = now)
        )
        assertTrue(anonymous.containsKey("senderName"))
        assertEquals(null, anonymous["senderName"])
    }
}
