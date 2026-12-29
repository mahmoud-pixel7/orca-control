package com.mahmoud.orcacontrol.voice

import android.speech.SpeechRecognizer
import com.mahmoud.orcacontrol.core.model.PcVoiceStatus
import com.mahmoud.orcacontrol.core.model.VoiceEngine
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceRoutingTest {
    private val pcReady = PcVoiceStatus(available = true, hexRunning = true, model = "QwenCleo", checked = true)
    private val pcDown = PcVoiceStatus(available = false, hexRunning = false, model = "", checked = true)
    private val pcUnchecked = PcVoiceStatus(available = false, checked = false)

    @Test
    fun primaryAndroidUsesAndroidWhenAvailable() {
        val plan = VoiceRouting.planInitialEngine(
            primary = VoiceEngine.ANDROID,
            autoFallback = true,
            androidAvailable = true,
            pcConnected = true,
            pcVoiceStatus = pcReady,
        )
        assertEquals(VoicePlan(VoiceEngine.ANDROID, isBackup = false, switchedReason = null), plan)
    }

    @Test
    fun primaryAndroidFallsBackToPcWhenAndroidUnavailable() {
        val plan = VoiceRouting.planInitialEngine(
            primary = VoiceEngine.ANDROID,
            autoFallback = true,
            androidAvailable = false,
            pcConnected = true,
            pcVoiceStatus = pcReady,
        )
        assertEquals(VoicePlan(VoiceEngine.PC, isBackup = true, switchedReason = VoiceSwitchReason.ANDROID_UNAVAILABLE), plan)
    }

    @Test
    fun primaryPcUsesPcWhenConnectedAndAvailableOrUnchecked() {
        val checkedPlan = VoiceRouting.planInitialEngine(
            primary = VoiceEngine.PC,
            autoFallback = true,
            androidAvailable = true,
            pcConnected = true,
            pcVoiceStatus = pcReady,
        )
        assertEquals(VoicePlan(VoiceEngine.PC, isBackup = false, switchedReason = null), checkedPlan)

        val uncheckedPlan = VoiceRouting.planInitialEngine(
            primary = VoiceEngine.PC,
            autoFallback = true,
            androidAvailable = true,
            pcConnected = true,
            pcVoiceStatus = pcUnchecked,
        )
        assertEquals(VoicePlan(VoiceEngine.PC, isBackup = false, switchedReason = null), uncheckedPlan)
    }

    @Test
    fun primaryPcFallsBackToAndroidWhenPcOfflineOrUnavailable() {
        val offlinePlan = VoiceRouting.planInitialEngine(
            primary = VoiceEngine.PC,
            autoFallback = true,
            androidAvailable = true,
            pcConnected = false,
            pcVoiceStatus = pcReady,
        )
        assertEquals(VoicePlan(VoiceEngine.ANDROID, isBackup = true, switchedReason = VoiceSwitchReason.PC_OFFLINE), offlinePlan)

        val unavailPlan = VoiceRouting.planInitialEngine(
            primary = VoiceEngine.PC,
            autoFallback = true,
            androidAvailable = true,
            pcConnected = true,
            pcVoiceStatus = pcDown,
        )
        assertEquals(VoicePlan(VoiceEngine.ANDROID, isBackup = true, switchedReason = VoiceSwitchReason.PC_UNAVAILABLE), unavailPlan)
    }

    @Test
    fun noFallbackReturnsNullWhenPrimaryUnavailable() {
        assertNull(
            VoiceRouting.planInitialEngine(
                primary = VoiceEngine.PC,
                autoFallback = false,
                androidAvailable = true,
                pcConnected = false,
                pcVoiceStatus = pcReady,
            ),
        )
        assertNull(
            VoiceRouting.planInitialEngine(
                primary = VoiceEngine.ANDROID,
                autoFallback = false,
                androidAvailable = false,
                pcConnected = true,
                pcVoiceStatus = pcReady,
            ),
        )
    }

    @Test
    fun androidRuntimeErrorsTriggerPcFallbackOnlyForServiceErrors() {
        assertTrue(
            VoiceRouting.shouldFallbackFromAndroidError(
                errorCode = SpeechRecognizer.ERROR_NETWORK,
                autoFallback = true,
                alreadyBackup = false,
                pcConnected = true,
                pcVoiceStatus = pcReady,
            ),
        )
        assertTrue(
            VoiceRouting.shouldFallbackFromAndroidError(
                errorCode = SpeechRecognizer.ERROR_SERVER,
                autoFallback = true,
                alreadyBackup = false,
                pcConnected = true,
                pcVoiceStatus = pcReady,
            ),
        )
        // Silence / no-match / permissions should not switch engines
        assertFalse(
            VoiceRouting.shouldFallbackFromAndroidError(
                errorCode = SpeechRecognizer.ERROR_NO_MATCH,
                autoFallback = true,
                alreadyBackup = false,
                pcConnected = true,
                pcVoiceStatus = pcReady,
            ),
        )
        assertFalse(
            VoiceRouting.shouldFallbackFromAndroidError(
                errorCode = SpeechRecognizer.ERROR_SPEECH_TIMEOUT,
                autoFallback = true,
                alreadyBackup = false,
                pcConnected = true,
                pcVoiceStatus = pcReady,
            ),
        )
        // Already running as backup -> no infinite loop
        assertFalse(
            VoiceRouting.shouldFallbackFromAndroidError(
                errorCode = SpeechRecognizer.ERROR_NETWORK,
                autoFallback = true,
                alreadyBackup = true,
                pcConnected = true,
                pcVoiceStatus = pcReady,
            ),
        )
    }

    @Test
    fun mergeDictatedTextHandlesSpacingCleanly() {
        assertEquals("اهلا بيك", VoiceRouting.mergeDictatedText("", "  اهلا بيك "))
        assertEquals("افتح المشروع وشغل الاختبار", VoiceRouting.mergeDictatedText("افتح المشروع", "وشغل الاختبار"))
        assertEquals("افتح المشروع وشغل الاختبار", VoiceRouting.mergeDictatedText("افتح المشروع ", "وشغل الاختبار"))
        assertEquals("موجود", VoiceRouting.mergeDictatedText("موجود", "   "))
    }
}
