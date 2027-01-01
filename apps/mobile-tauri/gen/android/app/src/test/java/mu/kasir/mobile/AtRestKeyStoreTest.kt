package mu.kasir.mobile

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.assertThrows
import org.junit.Test

/**
 * Refusal paths for the at-rest wrapped-secret format. Pure JVM
 * tests: splitWrapped is the format gate getSecret runs before the
 * Keystore is touched, so a corrupt entry refuses as malformed
 * instead of reading as absent (the signal to generate a fresh
 * install key over existing rows) or failing later inside Base64 /
 * GCM with an unrelated error.
 */
class AtRestKeyStoreTest {

    // The producer writes exactly base64(iv):base64(ciphertext) with
    // Base64.NO_WRAP: canonical standard-alphabet Base64, correct
    // padding, one separator, nothing else. Every other shape is a
    // corrupt entry. Several of these used to pass splitWrapped:
    // an extra colon segment, whitespace-only or whitespace-padded
    // parts (Android's decoder skips whitespace, so a padded copy
    // of a blob still decrypted — the stored form was malleable),
    // missing padding, URL-safe alphabet characters, and padding
    // whose discarded trailing bits are non-zero (a second string
    // decoding to the same bytes).
    @Test
    fun splitWrappedRefusesNonCanonicalEntries() {
        val iv = "AAECAwQFBgcICQoL" // 12 bytes, canonical, no padding
        val ct = "Y2lwaGVy" // "cipher", canonical, no padding
        for (bad in listOf(
            "",
            "abc",
            ":$ct",
            "$iv:",
            "$iv:$ct:extra",
            "$iv:$ct:",
            "$iv::$ct",
            " :$ct",
            "$iv: ",
            " $iv:$ct",
            "$iv:$ct\n",
            "$iv :$ct",
            "aXY:$ct", // missing padding
            "$iv:Y2lwaGVydA", // missing padding
            "aXY==:$ct", // excess padding
            "A:$ct", // length % 4 == 1 can never be Base64
            "AAECA:$ct",
            "aX=Y:$ct", // padding in the middle
            "=XY=:$ct",
            "AAECAwQFBgcICQo-:$ct", // URL-safe alphabet is not the producer form
            "AAECAwQFBgcICQo_:$ct",
            "AAECAwQFBgcICQo!:$ct",
            "aXZ=:$ct", // non-zero discarded trailing bits
            "$iv:Y2lwaGVydGV=" // non-zero discarded trailing bits
        )) {
            val error = assertThrows(IllegalArgumentException::class.java) {
                AtRestKeyStore.splitWrapped(bad, "install-key")
            }
            assertTrue(
                "refusal must name the entry, was: ${error.message}",
                error.message?.contains("install-key") == true
            )
        }
    }

    @Test
    fun splitWrappedAcceptsCanonicalProducerForms() {
        // No padding, one pad, and two pads are all producer shapes
        // (ciphertext length varies with the secret), as is the
        // short-IV form already pinned elsewhere.
        assertEquals(
            listOf("AAECAwQFBgcICQoL", "Y2lwaGVy"),
            AtRestKeyStore.splitWrapped("AAECAwQFBgcICQoL:Y2lwaGVy", "install-key")
        )
        assertEquals(
            listOf("AAECAwQFBgcICQoL", "Y2lwaGVydGU="),
            AtRestKeyStore.splitWrapped("AAECAwQFBgcICQoL:Y2lwaGVydGU=", "install-key")
        )
        assertEquals(
            listOf("AAECAwQFBgcICQoL", "Y2lwaGVydA=="),
            AtRestKeyStore.splitWrapped("AAECAwQFBgcICQoL:Y2lwaGVydA==", "install-key")
        )
        assertEquals(
            listOf("aXY=", "Y2lwaGVy"),
            AtRestKeyStore.splitWrapped("aXY=:Y2lwaGVy", "install-key")
        )
    }
}
