package mu.kasir.mobile

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Android Keystore-backed secret store for the per-install at-rest key.
 *
 * A non-exportable AES-256-GCM wrapping key lives in `AndroidKeyStore`
 * (alias [WRAP_ALIAS]); each secret is sealed under it with the entry name
 * as AAD and only the wrapped blob (`base64(iv):base64(ciphertext)`) is
 * persisted, in app-private SharedPreferences with a synchronous commit so
 * a generated install key is durable before Rust is told it exists.
 *
 * Called from Rust over JNI (`kasirmu-security` android backend). Failures
 * throw: Rust maps them to KeyUnavailable and refuses to generate over an
 * unreadable entry. Returning null means genuinely absent, nothing else.
 *
 * [init] must run before first use; SyncInitProvider (process boot) and
 * MainActivity both call it.
 */
object AtRestKeyStore {
  private const val WRAP_ALIAS = "kasirmu.at-rest-wrap.v1"
  private const val PREFS = "kasirmu_at_rest"
  private const val TRANSFORMATION = "AES/GCM/NoPadding"

  @Volatile private var appContext: Context? = null

  @JvmStatic
  fun init(context: Context) {
    appContext = context.applicationContext
  }

  private fun prefs(): SharedPreferences {
    val ctx = appContext
      ?: throw IllegalStateException("AtRestKeyStore not initialised")
    return ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
  }

  private fun wrappingKey(create: Boolean): SecretKey? {
    val keyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    (keyStore.getEntry(WRAP_ALIAS, null) as? KeyStore.SecretKeyEntry)?.let {
      return it.secretKey
    }
    if (!create) return null
    val generator = KeyGenerator.getInstance(
      KeyProperties.KEY_ALGORITHM_AES,
      "AndroidKeyStore"
    )
    generator.init(
      KeyGenParameterSpec.Builder(
        WRAP_ALIAS,
        KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
      )
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .setRandomizedEncryptionRequired(true)
        .build()
    )
    return generator.generateKey()
  }

  @JvmStatic
  fun getSecret(name: String): String? {
    val stored = prefs().getString(name, null) ?: return null
    val parts = splitWrapped(stored, name)
    val key = wrappingKey(create = false)
      ?: throw IllegalStateException("wrapping key missing for existing entry $name")
    val cipher = Cipher.getInstance(TRANSFORMATION)
    cipher.init(
      Cipher.DECRYPT_MODE,
      key,
      GCMParameterSpec(128, Base64.decode(parts[0], Base64.NO_WRAP))
    )
    cipher.updateAAD(name.toByteArray(Charsets.UTF_8))
    val plain = cipher.doFinal(Base64.decode(parts[1], Base64.NO_WRAP))
    return String(plain, Charsets.UTF_8)
  }

  /**
   * Split a stored `base64(iv):base64(ciphertext)` blob. Anything
   * else — no separator or an extra one, an empty part, a part
   * that is not canonical Base64 as [setSecret] writes it — is a
   * corrupt entry and refuses loudly; it must never read as
   * absent, or the caller would generate a fresh install key over
   * existing rows, and it must refuse here rather than fail later
   * inside Base64/GCM as an unrelated error.
   */
  internal fun splitWrapped(stored: String, name: String): List<String> {
    val parts = stored.split(":")
    require(parts.size == 2 && parts.all { isCanonicalBase64(it) }) {
      "wrapped secret for $name is malformed"
    }
    return parts
  }

  // Canonical standard-alphabet Base64, the only form
  // Base64.NO_WRAP writes: length a multiple of four, '=' only as
  // one or two trailing pads, and the bits padding discards zero,
  // so exactly one stored string names each blob. The platform
  // decoder alone is lenient — it skips whitespace and ignores
  // discarded bits — which would let a whitespace-padded or
  // re-padded copy of a blob decrypt as if it were the entry the
  // producer wrote.
  private fun isCanonicalBase64(part: String): Boolean {
    if (part.isEmpty() || part.length % 4 != 0) return false
    val padding = when {
      part.endsWith("==") -> 2
      part.endsWith("=") -> 1
      else -> 0
    }
    val body = part.dropLast(padding)
    if (body.any { sextet(it) < 0 }) return false
    if (padding == 0) return true
    val discarded = if (padding == 2) 0x0F else 0x03
    return sextet(body.last()) and discarded == 0
  }

  private fun sextet(c: Char): Int = when (c) {
    in 'A'..'Z' -> c - 'A'
    in 'a'..'z' -> c - 'a' + 26
    in '0'..'9' -> c - '0' + 52
    '+' -> 62
    '/' -> 63
    else -> -1
  }

  @JvmStatic
  fun setSecret(name: String, value: String): Boolean {
    val key = wrappingKey(create = true)
      ?: throw IllegalStateException("could not create wrapping key")
    val cipher = Cipher.getInstance(TRANSFORMATION)
    cipher.init(Cipher.ENCRYPT_MODE, key)
    cipher.updateAAD(name.toByteArray(Charsets.UTF_8))
    val sealed = cipher.doFinal(value.toByteArray(Charsets.UTF_8))
    val stored = Base64.encodeToString(cipher.iv, Base64.NO_WRAP) +
      ":" + Base64.encodeToString(sealed, Base64.NO_WRAP)
    // commit(), not apply(): the caller generates the install key exactly
    // once and must know it survived before sealing rows under it.
    return prefs().edit().putString(name, stored).commit()
  }

  @JvmStatic
  fun deleteSecret(name: String): Boolean {
    val existed = prefs().contains(name)
    // A failed commit means the wrapped blob is still on disk.
    // Returning `existed` anyway would claim a retired key is gone
    // while it remains readable — install-key rotation retirement
    // relies on a delete failure surfacing as an error, with both
    // keys still present. Failures throw, per the class contract.
    if (!prefs().edit().remove(name).commit()) {
      throw IllegalStateException("could not delete wrapped secret for $name")
    }
    return existed
  }
}
