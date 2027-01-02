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

    // SharedPreferences.Editor.commit() writes memory first and only
    // then disk, returning the disk result: a failed commit still
    // leaves the new value readable in this process. For the
    // install key that means Rust is told the write failed, yet a
    // later read returns the undurable key and rows get sealed
    // under a key that vanishes on restart; for a delete it means
    // the retired key reads absent in-process while its blob is
    // still on disk, so a fresh key can be generated over it.
    // commitOrRestore must put the durable value back in memory
    // when the disk commit fails.
    @Test
    fun failedCommitRestoresDurableValueInMemory() {
        val prefs = FakePrefs()
        prefs.seedDurable("install-key", "old-blob")

        // Failed overwrite: memory must read the durable old blob.
        prefs.failNextCommit = true
        val stored = AtRestKeyStore.commitOrRestore(
            prefs, "install-key", prefs.getAll()["install-key"],
            prefs.edit().putString("install-key", "new-blob")
        )
        assertEquals(false, stored)
        assertEquals("old-blob", prefs.getString("install-key", null))
        assertEquals("old-blob", prefs.disk["install-key"])

        // Failed delete: memory must still read the durable blob.
        prefs.failNextCommit = true
        val deleted = AtRestKeyStore.commitOrRestore(
            prefs, "install-key", prefs.getAll()["install-key"],
            prefs.edit().remove("install-key")
        )
        assertEquals(false, deleted)
        assertEquals("old-blob", prefs.getString("install-key", null))
        assertEquals("old-blob", prefs.disk["install-key"])

        // Failed first write with nothing durable: memory must read
        // absent, not the undurable new blob.
        val fresh = FakePrefs()
        fresh.failNextCommit = true
        assertEquals(
            false,
            AtRestKeyStore.commitOrRestore(
                fresh, "install-key", fresh.getAll()["install-key"],
                fresh.edit().putString("install-key", "new-blob")
            )
        )
        assertEquals(null, fresh.getString("install-key", null))
        assertTrue(fresh.disk.isEmpty())

        // Successful commit stores and reports true, no restore.
        assertEquals(
            true,
            AtRestKeyStore.commitOrRestore(
                prefs, "install-key", prefs.getAll()["install-key"],
                prefs.edit().putString("install-key", "new-blob")
            )
        )
        assertEquals("new-blob", prefs.getString("install-key", null))
        assertEquals("new-blob", prefs.disk["install-key"])
    }

    // Models the documented SharedPreferences semantics the store
    // relies on: commit() applies the edit to memory first, then
    // writes disk and returns the disk result, so a failed commit
    // leaves memory ahead of disk unless the caller restores it.
    private class FakePrefs : android.content.SharedPreferences {
        val disk = mutableMapOf<String, Any?>()
        private val memory = mutableMapOf<String, Any?>()
        var failNextCommit = false

        fun seedDurable(name: String, value: String) {
            disk[name] = value
            memory[name] = value
        }

        override fun getAll(): MutableMap<String, *> = HashMap(memory)
        override fun getString(key: String?, defValue: String?): String? {
            val value = memory[key] ?: return defValue
            return value as String
        }
        override fun getStringSet(
            key: String?, defValues: MutableSet<String>?
        ): MutableSet<String>? = defValues
        override fun getInt(key: String?, defValue: Int): Int = defValue
        override fun getLong(key: String?, defValue: Long): Long = defValue
        override fun getFloat(key: String?, defValue: Float): Float = defValue
        override fun getBoolean(key: String?, defValue: Boolean): Boolean = defValue
        override fun contains(key: String?): Boolean = memory.containsKey(key)
        override fun registerOnSharedPreferenceChangeListener(
            listener: android.content.SharedPreferences.OnSharedPreferenceChangeListener?
        ) {}
        override fun unregisterOnSharedPreferenceChangeListener(
            listener: android.content.SharedPreferences.OnSharedPreferenceChangeListener?
        ) {}

        override fun edit(): android.content.SharedPreferences.Editor {
            val pending = mutableMapOf<String, Any?>()
            val removed = mutableSetOf<String>()
            return object : android.content.SharedPreferences.Editor {
                override fun putString(
                    key: String?, value: String?
                ): android.content.SharedPreferences.Editor =
                    apply { if (key != null) { pending[key] = value; removed.remove(key) } }
                override fun putStringSet(
                    key: String?, values: MutableSet<String>?
                ): android.content.SharedPreferences.Editor = this
                override fun putInt(
                    key: String?, value: Int
                ): android.content.SharedPreferences.Editor = this
                override fun putLong(
                    key: String?, value: Long
                ): android.content.SharedPreferences.Editor = this
                override fun putFloat(
                    key: String?, value: Float
                ): android.content.SharedPreferences.Editor = this
                override fun putBoolean(
                    key: String?, value: Boolean
                ): android.content.SharedPreferences.Editor = this
                override fun remove(
                    key: String?
                ): android.content.SharedPreferences.Editor =
                    apply { if (key != null) { removed.add(key); pending.remove(key) } }
                override fun clear(): android.content.SharedPreferences.Editor = this
                override fun apply() { commit() }
                override fun commit(): Boolean {
                    for (key in removed) memory.remove(key)
                    memory.putAll(pending)
                    if (failNextCommit) {
                        failNextCommit = false
                        return false
                    }
                    disk.clear()
                    disk.putAll(memory)
                    return true
                }
            }
        }
    }
}
