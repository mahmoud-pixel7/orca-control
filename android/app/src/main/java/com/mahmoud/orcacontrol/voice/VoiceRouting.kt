package com.mahmoud.orcacontrol.voice

import android.speech.SpeechRecognizer
import com.mahmoud.orcacontrol.core.model.PcVoiceStatus
import com.mahmoud.orcacontrol.core.model.VoiceEngine

enum class VoiceSwitchReason {
    PC_OFFLINE,
    PC_UNAVAILABLE,
    ANDROID_UNAVAILABLE,
}

data class VoicePlan(
    val engine: VoiceEngine,
    val isBackup: Boolean,
    val switchedReason: VoiceSwitchReason? = null,
)

object VoiceRouting {
    fun canUsePc(pcConnected: Boolean, pcVoiceStatus: PcVoiceStatus): Boolean =
        pcConnected && (!pcVoiceStatus.checked || pcVoiceStatus.available)

    fun planInitialEngine(
        primary: VoiceEngine,
        autoFallback: Boolean,
        androidAvailable: Boolean,
        pcConnected: Boolean,
        pcVoiceStatus: PcVoiceStatus,
    ): VoicePlan? {
        val pcReady = canUsePc(pcConnected, pcVoiceStatus)
        return when (primary) {
            VoiceEngine.PC -> when {
                pcReady -> VoicePlan(VoiceEngine.PC, isBackup = false)
                autoFallback && androidAvailable -> VoicePlan(
                    engine = VoiceEngine.ANDROID,
                    isBackup = true,
                    switchedReason = if (!pcConnected) VoiceSwitchReason.PC_OFFLINE else VoiceSwitchReason.PC_UNAVAILABLE,
                )
                else -> null
            }
            VoiceEngine.ANDROID -> when {
                androidAvailable -> VoicePlan(VoiceEngine.ANDROID, isBackup = false)
                autoFallback && pcReady -> VoicePlan(
                    engine = VoiceEngine.PC,
                    isBackup = true,
                    switchedReason = VoiceSwitchReason.ANDROID_UNAVAILABLE,
                )
                else -> null
            }
        }
    }

    fun shouldFallbackFromAndroidError(
        errorCode: Int,
        autoFallback: Boolean,
        alreadyBackup: Boolean,
        pcConnected: Boolean,
        pcVoiceStatus: PcVoiceStatus,
    ): Boolean {
        if (!autoFallback || alreadyBackup || !canUsePc(pcConnected, pcVoiceStatus)) {
            return false
        }
        return when (errorCode) {
            SpeechRecognizer.ERROR_NETWORK,
            SpeechRecognizer.ERROR_NETWORK_TIMEOUT,
            SpeechRecognizer.ERROR_SERVER,
            SpeechRecognizer.ERROR_RECOGNIZER_BUSY,
            SpeechRecognizer.ERROR_CLIENT,
            SpeechRecognizer.ERROR_AUDIO,
            11, // ERROR_SERVER_DISCONNECTED
            12, // ERROR_LANGUAGE_NOT_SUPPORTED
            13, // ERROR_LANGUAGE_UNAVAILABLE
            14, // ERROR_CANNOT_CHECK_SUPPORT
            -> true
            else -> false
        }
    }

    fun mergeDictatedText(existing: String, dictated: String): String {
        val clean = dictated.trim()
        if (clean.isEmpty()) return existing
        if (existing.isBlank()) return clean
        val needsSpace = !existing.last().isWhitespace()
        return if (needsSpace) "$existing $clean" else "$existing$clean"
    }
}
