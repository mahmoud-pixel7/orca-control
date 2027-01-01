package com.mahmoud.orcacontrol.data.preferences

import android.content.Context
import androidx.datastore.preferences.core.booleanPreferencesKey
import androidx.datastore.preferences.core.edit
import androidx.datastore.preferences.core.intPreferencesKey
import androidx.datastore.preferences.core.stringPreferencesKey
import androidx.datastore.preferences.preferencesDataStore
import com.mahmoud.orcacontrol.core.model.AppLanguage
import com.mahmoud.orcacontrol.core.model.AppPreferences
import com.mahmoud.orcacontrol.core.model.AppearanceMode
import com.mahmoud.orcacontrol.core.model.VoiceEngine
import com.mahmoud.orcacontrol.core.model.VoiceLanguage
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.map

private val Context.dataStore by preferencesDataStore("orca_control_prefs")

class PreferencesRepository(private val context: Context) {
    private object Keys {
        val LANGUAGE = stringPreferencesKey("language")
        val APPEARANCE = stringPreferencesKey("appearance")
        val NOTIFICATIONS = booleanPreferencesKey("notifications")
        val BACKGROUND_MONITOR = booleanPreferencesKey("background_monitor")
        val PC_NAME = stringPreferencesKey("pc_name")
        val PC_PORT = intPreferencesKey("pc_port")
        val PC_HOSTS = stringPreferencesKey("pc_hosts")
        val LAST_HOST = stringPreferencesKey("last_host")
        val DIAG_RANGE = stringPreferencesKey("diag_range")
        val VOICE_PRIMARY = stringPreferencesKey("voice_primary")
        val VOICE_AUTO_FALLBACK = booleanPreferencesKey("voice_auto_fallback")
        val VOICE_LANGUAGE = stringPreferencesKey("voice_language")
    }

    val preferences: Flow<AppPreferences> = context.dataStore.data.map { p ->
        AppPreferences(
            language = runCatching { AppLanguage.valueOf(p[Keys.LANGUAGE] ?: "") }.getOrDefault(AppLanguage.SYSTEM),
            appearance = runCatching { AppearanceMode.valueOf(p[Keys.APPEARANCE] ?: "") }.getOrDefault(AppearanceMode.SYSTEM),
            notificationsEnabled = p[Keys.NOTIFICATIONS] ?: true,
            backgroundMonitorEnabled = p[Keys.BACKGROUND_MONITOR] ?: true,
            pcName = p[Keys.PC_NAME].orEmpty(),
            pcPort = (p[Keys.PC_PORT] ?: 38471).coerceIn(1024, 65535),
            pcHosts = p[Keys.PC_HOSTS].orEmpty().split(",").map(String::trim).filter(String::isNotEmpty).distinct(),
            lastWorkingHost = p[Keys.LAST_HOST].orEmpty(),
            diagnosticTimeRange = p[Keys.DIAG_RANGE] ?: "LAST_7_DAYS",
            voicePrimary = runCatching { VoiceEngine.valueOf(p[Keys.VOICE_PRIMARY] ?: "") }.getOrDefault(VoiceEngine.ANDROID),
            voiceAutoFallback = p[Keys.VOICE_AUTO_FALLBACK] ?: true,
            voiceLanguage = runCatching { VoiceLanguage.valueOf(p[Keys.VOICE_LANGUAGE] ?: "") }.getOrDefault(VoiceLanguage.ARABIC),
        )
    }

    suspend fun setLanguage(language: AppLanguage) {
        context.dataStore.edit { it[Keys.LANGUAGE] = language.name }
    }

    suspend fun setAppearance(mode: AppearanceMode) {
        context.dataStore.edit { it[Keys.APPEARANCE] = mode.name }
    }

    suspend fun setNotificationsEnabled(enabled: Boolean) {
        context.dataStore.edit { it[Keys.NOTIFICATIONS] = enabled }
    }

    suspend fun setBackgroundMonitorEnabled(enabled: Boolean) {
        context.dataStore.edit { it[Keys.BACKGROUND_MONITOR] = enabled }
    }

    suspend fun setDiagnosticTimeRange(rangeName: String) {
        context.dataStore.edit { it[Keys.DIAG_RANGE] = rangeName }
    }

    suspend fun setVoicePrimary(engine: VoiceEngine) {
        context.dataStore.edit { it[Keys.VOICE_PRIMARY] = engine.name }
    }

    suspend fun setVoiceAutoFallback(enabled: Boolean) {
        context.dataStore.edit { it[Keys.VOICE_AUTO_FALLBACK] = enabled }
    }

    suspend fun setVoiceLanguage(language: VoiceLanguage) {
        context.dataStore.edit { it[Keys.VOICE_LANGUAGE] = language.name }
    }

    suspend fun savePcConnection(pcName: String, port: Int, hosts: List<String>, activeHost: String, token: String) {
        PcTokenStore.save(context, token)
        context.dataStore.edit {
            it[Keys.PC_NAME] = pcName
            it[Keys.PC_PORT] = port
            it[Keys.PC_HOSTS] = hosts.distinct().joinToString(",")
            it[Keys.LAST_HOST] = activeHost
        }
    }

    suspend fun saveLastWorkingHost(host: String) {
        context.dataStore.edit { it[Keys.LAST_HOST] = host }
    }

    suspend fun updatePcHosts(hosts: List<String>, activeHost: String? = null) {
        val clean = hosts.map(String::trim).filter(String::isNotEmpty).distinct()
        if (clean.isEmpty()) return
        context.dataStore.edit {
            it[Keys.PC_HOSTS] = clean.joinToString(",")
            if (!activeHost.isNullOrBlank() && activeHost in clean) {
                it[Keys.LAST_HOST] = activeHost
            }
        }
    }

    suspend fun clearPcConnection() {
        PcTokenStore.clear(context)
        context.dataStore.edit {
            it.remove(Keys.PC_NAME)
            it.remove(Keys.PC_HOSTS)
            it.remove(Keys.LAST_HOST)
        }
    }

    fun loadToken(): String? = PcTokenStore.load(context)
}
