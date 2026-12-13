package com.openbotalt.data

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.flow.first
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

private val Context.ds by preferencesDataStore("openbot_alt")

/**
 * Persists pairing token + server URL. The token is full control of the
 * paired desktop daemon, so it is AES-256-GCM encrypted with an
 * AndroidKeyStore key (hardware-backed where available) before hitting
 * DataStore — never stored in plaintext. Legacy plaintext values from
 * older builds are migrated transparently on first read.
 */
class TokenStore(private val ctx: Context) {
    private val tokenKey = stringPreferencesKey("token")
    private val urlKey = stringPreferencesKey("server_url")

    private fun secretKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getEntry(KEY_ALIAS, null) as? KeyStore.SecretKeyEntry)?.let { return it.secretKey }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        gen.init(spec)
        return gen.generateKey()
    }

    private fun encrypt(plain: String): String {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, secretKey())
        val iv = Base64.encodeToString(cipher.iv, Base64.NO_WRAP)
        val ct = Base64.encodeToString(cipher.doFinal(plain.toByteArray(Charsets.UTF_8)), Base64.NO_WRAP)
        return "v1:$iv:$ct"
    }

    private fun decrypt(stored: String): String? {
        // Returns null on any failure (key invalidated, corrupted value):
        // caller treats as "no token" and the user re-pairs.
        return try {
            val parts = stored.split(":", limit = 3)
            if (parts.size != 3 || parts[0] != "v1") return null
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, secretKey(), GCMParameterSpec(128, Base64.decode(parts[1], Base64.NO_WRAP)))
            String(cipher.doFinal(Base64.decode(parts[2], Base64.NO_WRAP)), Charsets.UTF_8)
        } catch (t: Throwable) {
            null
        }
    }

    suspend fun token(): String {
        val stored = ctx.ds.data.first()[tokenKey].orEmpty()
        if (stored.isEmpty()) return ""
        if (!stored.startsWith("v1:")) {
            // Legacy plaintext (pre-encryption builds): migrate now, return value.
            val url = url()
            ctx.ds.edit { it[tokenKey] = encrypt(stored) }
            return stored
        }
        return decrypt(stored).orEmpty()
    }

    suspend fun url(): String = ctx.ds.data.first()[urlKey].orEmpty()

    suspend fun save(token: String, url: String) {
        ctx.ds.edit { it[tokenKey] = encrypt(token); it[urlKey] = url }
    }

    suspend fun clear() { ctx.ds.edit { it.remove(tokenKey); it.remove(urlKey) } }

    companion object {
        private const val KEY_ALIAS = "openbot_alt_token_key"
    }
}
