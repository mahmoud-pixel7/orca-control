package com.mahmoud.orcacontrol.voice

import android.media.AudioDeviceInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.ByteBuffer
import java.nio.ByteOrder

class VoiceAudioHelperTest {
    @Test
    fun wavHeaderHasExactRiffPcmFieldsFor16kMono() {
        val pcm = ByteArray(3200) { (it % 127).toByte() } // 100ms of 16kHz 16-bit mono
        val wav = VoiceAudioHelper.wrapPcmAsWav(pcm)

        assertEquals(44 + pcm.size, wav.size)
        assertEquals("RIFF", String(wav, 0, 4))
        assertEquals("WAVE", String(wav, 8, 4))
        assertEquals("fmt ", String(wav, 12, 4))
        assertEquals("data", String(wav, 36, 4))

        val bb = ByteBuffer.wrap(wav).order(ByteOrder.LITTLE_ENDIAN)
        assertEquals(36 + pcm.size, bb.getInt(4))
        assertEquals(16, bb.getInt(16))
        assertEquals(1.toShort(), bb.getShort(20)) // PCM
        assertEquals(1.toShort(), bb.getShort(22)) // mono
        assertEquals(16_000, bb.getInt(24)) // sample rate
        assertEquals(32_000, bb.getInt(28)) // byte rate
        assertEquals(2.toShort(), bb.getShort(32)) // block align
        assertEquals(16.toShort(), bb.getShort(34)) // bits per sample
        assertEquals(pcm.size, bb.getInt(40))
    }

    @Test
    fun inputSelectionPrefersWiredAndBuiltinAndSkipsBluetoothSco() {
        assertEquals(
            AudioDeviceInfo.TYPE_BUILTIN_MIC,
            VoiceAudioHelper.selectBestInputType(
                listOf(AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BUILTIN_MIC),
            ),
        )
        assertEquals(
            AudioDeviceInfo.TYPE_WIRED_HEADSET,
            VoiceAudioHelper.selectBestInputType(
                listOf(AudioDeviceInfo.TYPE_BUILTIN_MIC, AudioDeviceInfo.TYPE_WIRED_HEADSET),
            ),
        )
        assertNull(
            VoiceAudioHelper.selectBestInputType(listOf(AudioDeviceInfo.TYPE_BLUETOOTH_SCO)),
        )
    }

    @Test
    fun speechServiceSelectionPrefersGoogleOverSamsung() {
        assertEquals(
            "com.google.android.tts",
            VoiceAudioHelper.selectPreferredSpeechPackage(
                listOf("com.samsung.android.bixby.agent", "com.google.android.tts"),
            ),
        )
        assertEquals(
            "com.google.android.googlequicksearchbox",
            VoiceAudioHelper.selectPreferredSpeechPackage(
                listOf("com.samsung.android.bixby.agent", "com.google.android.googlequicksearchbox"),
            ),
        )
        assertNull(
            VoiceAudioHelper.selectPreferredSpeechPackage(listOf("com.samsung.android.bixby.agent")),
        )
    }

    @Test
    fun rmsLevelScalesQuietAndLoudSpeechSmoothly() {
        val silence = ShortArray(256) { 0 }
        val loud = ShortArray(256) { 16_000 }
        val quietRms = VoiceAudioHelper.computeRms(silence, silence.size)
        val loudRms = VoiceAudioHelper.computeRms(loud, loud.size)
        assertEquals(0f, quietRms, 0.0001f)
        assertTrue(loudRms > 0.45f)
        assertTrue(VoiceAudioHelper.rmsToVisualLevel(loudRms) > VoiceAudioHelper.rmsToVisualLevel(quietRms))
    }

    @Test
    fun phantomTranscriptCleanerStripsKnownHallucinationsOnly() {
        assertEquals("", VoiceAudioHelper.cleanPhantomTranscript("انا بحبك انت بحبني"))
        assertEquals("", VoiceAudioHelper.cleanPhantomTranscript("أنا بحبك وأنت بتحبني"))
        assertEquals(
            "افتح الملف وعدّل السطر",
            VoiceAudioHelper.cleanPhantomTranscript("افتح الملف أنا بحبك وأنت بتحبني وعدّل السطر"),
        )
        assertEquals(
            "راجع التقارير كلها",
            VoiceAudioHelper.cleanPhantomTranscript("راجع التقارير كلها انا بحبك انت بحبني"),
        )
    }

    @Test
    fun trimSilenceRemovesLongLeadingAndTrailingSilence() {
        // 1s silence + 200ms loud speech + 1s silence at 16kHz 16-bit mono
        val sampleRate = 16_000
        val totalSamples = sampleRate * 2 + sampleRate / 5
        val pcm = ByteArray(totalSamples * 2)
        val speechStart = sampleRate
        val speechEnd = sampleRate + sampleRate / 5
        for (i in speechStart until speechEnd) {
            val v = if (i % 2 == 0) 12_000 else -12_000
            pcm[i * 2] = (v and 0xFF).toByte()
            pcm[i * 2 + 1] = ((v ushr 8) and 0xFF).toByte()
        }
        val trimmed = VoiceAudioHelper.trimSilence(pcm)
        assertTrue("Expected trimmed PCM (${trimmed.size}) to be much smaller than raw (${pcm.size})", trimmed.size < pcm.size / 2)
        assertTrue("Expected trimmed PCM to retain active speech", trimmed.size >= (speechEnd - speechStart) * 2)
    }
}
