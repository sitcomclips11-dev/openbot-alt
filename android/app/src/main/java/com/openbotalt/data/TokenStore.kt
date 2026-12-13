package com.openbotalt.data

import android.content.Context
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import kotlinx.coroutines.flow.first

private val Context.ds by preferencesDataStore("openbot_alt")

/** Persists pairing token + server URL. NOTE: prefer AndroidKeyStore-backed
 *  encryption for the token in production (tracked in BLOCKERS.md). */
class TokenStore(private val ctx: Context) {
    private val tokenKey = stringPreferencesKey("token")
    private val urlKey = stringPreferencesKey("server_url")

    suspend fun token(): String = ctx.ds.data.first()[tokenKey].orEmpty()
    suspend fun url(): String = ctx.ds.data.first()[urlKey].orEmpty()
    suspend fun save(token: String, url: String) {
        ctx.ds.edit { it[tokenKey] = token; it[urlKey] = url }
    }
    suspend fun clear() { ctx.ds.edit { it.remove(tokenKey); it.remove(urlKey) } }
}
