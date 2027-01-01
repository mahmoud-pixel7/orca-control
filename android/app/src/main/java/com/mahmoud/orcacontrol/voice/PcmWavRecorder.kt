package com.mahmoud.orcacontrol.voice

import android.annotation.SuppressLint
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Process
import android.speech.RecognitionService
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.log10
import kotlin.math.sqrt

/**
 * Pure audio utilities for uncompressed 16 kHz mono WAV encoding, RMS level calculation,
 * preferred microphone selection (avoiding narrowband Bluetooth SCO), and Google speech service preference.
 */
object VoiceAudioHelper {
    const val SAMPLE_RATE = 16_000
    const val CHANNELS = 1
    const val BITS_PER_SAMPLE = 16
    const val MAX_PCM_BYTES = SAMPLE_RATE * 2 * 185 // ~185s of 16kHz 16-bit mono (~5.9 MB)
    const val MIN_SPEECH_PEAK_RMS = 0.015f // ~-36 dBFS; rejects dead silence/noise floor

    private val PHANTOM_ARABIC_REGEX = Regex(
        """(?:[،,\.\!\؟\?\-–—]*\s*(?:(?:[اأإآ]نا\s+)?(?:ب?حبك|أحبك|احبك)\s+(?:و\s*)?(?:[اأإآ]نت[ي]?|انت[ي]?)\s+(?:ب?تحبني|بتحبين?ي|بحبني|تحبني))[\s،,\.\!\؟\?\-–—]*)+""",
    )

    private val PREFERRED_INPUT_TYPES = listOf(
        AudioDeviceInfo.TYPE_WIRED_HEADSET,
        AudioDeviceInfo.TYPE_USB_HEADSET,
        AudioDeviceInfo.TYPE_USB_DEVICE,
        AudioDeviceInfo.TYPE_BUILTIN_MIC,
    )

    private val PREFERRED_SPEECH_PACKAGES = listOf(
        "com.google.android.tts",
        "com.google.android.googlequicksearchbox",
        "com.google.android.as",
    )

    fun wrapPcmAsWav(
        pcmBytes: ByteArray,
        sampleRate: Int = SAMPLE_RATE,
        channels: Int = CHANNELS,
        bitsPerSample: Int = BITS_PER_SAMPLE,
    ): ByteArray {
        val byteRate = sampleRate * channels * bitsPerSample / 8
        val blockAlign = (channels * bitsPerSample / 8).toShort()
        val dataSize = pcmBytes.size
        val chunkSize = 36 + dataSize

        val out = ByteArray(44 + dataSize)
        val bb = ByteBuffer.wrap(out).order(ByteOrder.LITTLE_ENDIAN)
        bb.put('R'.code.toByte()).put('I'.code.toByte()).put('F'.code.toByte()).put('F'.code.toByte())
        bb.putInt(chunkSize)
        bb.put('W'.code.toByte()).put('A'.code.toByte()).put('V'.code.toByte()).put('E'.code.toByte())
        bb.put('f'.code.toByte()).put('m'.code.toByte()).put('t'.code.toByte()).put(' '.code.toByte())
        bb.putInt(16) // PCM subchunk size
        bb.putShort(1) // PCM format
        bb.putShort(channels.toShort())
        bb.putInt(sampleRate)
        bb.putInt(byteRate)
        bb.putShort(blockAlign)
        bb.putShort(bitsPerSample.toShort())
        bb.put('d'.code.toByte()).put('a'.code.toByte()).put('t'.code.toByte()).put('a'.code.toByte())
        bb.putInt(dataSize)
        System.arraycopy(pcmBytes, 0, out, 44, dataSize)
        return out
    }

    /** Computes RMS amplitude in 0f..1f for 16-bit PCM samples. */
    fun computeRms(samples: ShortArray, count: Int): Float {
        if (count <= 0) return 0f
        val n = count.coerceAtMost(samples.size)
        var sumSq = 0.0
        for (i in 0 until n) {
            val v = samples[i].toDouble() / 32768.0
            sumSq += v * v
        }
        return sqrt(sumSq / n).toFloat().coerceIn(0f, 1f)
    }

    /** Strips known QwenCleo-ASR silence/pause hallucination phrases defensively. */
    fun cleanPhantomTranscript(raw: String): String {
        val stripped = PHANTOM_ARABIC_REGEX.replace(raw, " ")
        return stripped
            .replace(Regex("\\s+"), " ")
            .trim(' ', '،', ',', '.', '!', '؟', '?', '-', '–', '—')
            .trim()
    }

    /** Trims leading and trailing low-energy silence from 16-bit mono PCM while keeping a short pad. */
    fun trimSilence(
        pcmBytes: ByteArray,
        sampleRate: Int = SAMPLE_RATE,
        thresholdRms: Float = 0.010f,
        padMs: Int = 220,
    ): ByteArray {
        val frameSamples = (sampleRate / 50).coerceAtLeast(160) // 20ms frame
        val frameBytes = frameSamples * 2
        if (pcmBytes.size < frameBytes * 4) return pcmBytes

        val frameCount = pcmBytes.size / frameBytes
        val scratch = ShortArray(frameSamples)
        var firstActive = -1
        var lastActive = -1

        for (f in 0 until frameCount) {
            val base = f * frameBytes
            for (i in 0 until frameSamples) {
                val lo = pcmBytes[base + i * 2].toInt() and 0xFF
                val hi = pcmBytes[base + i * 2 + 1].toInt()
                scratch[i] = ((hi shl 8) or lo).toShort()
            }
            if (computeRms(scratch, frameSamples) >= thresholdRms) {
                if (firstActive < 0) firstActive = f
                lastActive = f
            }
        }
        if (firstActive < 0 || lastActive < firstActive) return pcmBytes

        val padFrames = (padMs / 20).coerceAtLeast(1)
        val startByte = ((firstActive - padFrames).coerceAtLeast(0)) * frameBytes
        val endByte = (((lastActive + padFrames + 1).coerceAtMost(frameCount)) * frameBytes).coerceAtMost(pcmBytes.size)
        return if (startByte == 0 && endByte == pcmBytes.size) pcmBytes else pcmBytes.copyOfRange(startByte, endByte)
    }

    /** Maps RMS amplitude onto a visually responsive 0.12..1.0 bar meter level. */
    fun rmsToVisualLevel(rms: Float): Float {
        if (rms <= 1e-5f) return 0.12f
        val db = (20.0 * log10(rms.toDouble())).toFloat()
        // Typical speech sits around -40 dBFS (quiet) to -6 dBFS (loud)
        return ((db + 48f) / 42f).coerceIn(0.12f, 1f)
    }

    /** Picks the highest-clarity microphone device type, avoiding narrowband Bluetooth SCO. */
    fun selectBestInputType(availableTypes: List<Int>): Int? {
        for (preferred in PREFERRED_INPUT_TYPES) {
            if (preferred in availableTypes) return preferred
        }
        return null
    }

    /** Prefers Google Speech Services over weaker OEM recognizers (such as Samsung Voice) when installed. */
    fun selectPreferredSpeechPackage(installedPackages: List<String>): String? {
        for (pkg in PREFERRED_SPEECH_PACKAGES) {
            if (pkg in installedPackages) return pkg
        }
        return null
    }

    @Suppress("DEPRECATION")
    fun resolvePreferredSpeechComponent(context: Context): ComponentName? {
        val pm = context.packageManager ?: return null
        val services = runCatching {
            pm.queryIntentServices(Intent(RecognitionService.SERVICE_INTERFACE), 0)
        }.getOrNull().orEmpty()
        if (services.isEmpty()) return null
        val byPkg = services.mapNotNull { info ->
            val svc = info.serviceInfo ?: return@mapNotNull null
            svc.packageName to ComponentName(svc.packageName, svc.name)
        }
        val bestPkg = selectPreferredSpeechPackage(byPkg.map { it.first }) ?: return null
        return byPkg.firstOrNull { it.first == bestPkg }?.second
    }

    fun selectBestInputDevice(context: Context): AudioDeviceInfo? {
        val am = context.getSystemService(AudioManager::class.java) ?: return null
        val inputs = runCatching { am.getDevices(AudioManager.GET_DEVICES_INPUTS) }.getOrNull() ?: return null
        val targetType = selectBestInputType(inputs.map { it.type }) ?: return null
        return inputs.firstOrNull { it.type == targetType }
    }

    fun inputDeviceLabel(device: AudioDeviceInfo?): String = when (device?.type) {
        AudioDeviceInfo.TYPE_WIRED_HEADSET -> "wired_headset"
        AudioDeviceInfo.TYPE_USB_HEADSET -> "usb_headset"
        AudioDeviceInfo.TYPE_USB_DEVICE -> "usb_mic"
        AudioDeviceInfo.TYPE_BUILTIN_MIC -> "builtin_mic"
        null -> "default"
        else -> "other_${device.type}"
    }
}

/**
 * Low-latency 16 kHz 16-bit mono PCM microphone capture that starts immediately on tap,
 * uses Android's VOICE_RECOGNITION audio source, prefers wired/built-in mic over Bluetooth SCO,
 * and outputs a clean RIFF/WAVE file for high-accuracy Whisper/Hex transcription.
 */
class PcmWavRecorder(private val context: Context) {
    private val recording = AtomicBoolean(false)
    private var audioRecord: AudioRecord? = null
    private var workerThread: Thread? = null
    private val pcmBuffer = ByteArrayOutputStream(64 * 1024)

    @Volatile var currentLevel: Float = 0.15f
        private set

    @Volatile var peakRms: Float = 0f
        private set

    @Volatile var selectedInputLabel: String = "default"
        private set

    @Volatile var audioSourceLabel: String = "voice_recognition"
        private set

    @SuppressLint("MissingPermission")
    fun start(): Boolean {
        cancel()
        val minBuf = AudioRecord.getMinBufferSize(
            VoiceAudioHelper.SAMPLE_RATE,
            AudioFormat.CHANNEL_IN_MONO,
            AudioFormat.ENCODING_PCM_16BIT,
        )
        if (minBuf <= 0) return false
        val bufBytes = (minBuf * 2).coerceAtLeast(4096)

        val preferredDevice = VoiceAudioHelper.selectBestInputDevice(context)
        selectedInputLabel = VoiceAudioHelper.inputDeviceLabel(preferredDevice)

        val record = createAudioRecord(MediaRecorder.AudioSource.VOICE_RECOGNITION, bufBytes)?.also {
            audioSourceLabel = "voice_recognition"
        } ?: createAudioRecord(MediaRecorder.AudioSource.MIC, bufBytes)?.also {
            audioSourceLabel = "mic"
        } ?: return false

        if (preferredDevice != null) {
            runCatching { record.setPreferredDevice(preferredDevice) }
        }

        val started = runCatching { record.startRecording() }.isSuccess
        if (!started || record.recordingState != AudioRecord.RECORDSTATE_RECORDING) {
            runCatching { record.release() }
            return false
        }

        synchronized(pcmBuffer) { pcmBuffer.reset() }
        currentLevel = 0.15f
        peakRms = 0f
        audioRecord = record
        recording.set(true)

        val thread = Thread({
            runCatching { Process.setThreadPriority(Process.THREAD_PRIORITY_URGENT_AUDIO) }
            val chunkShorts = ShortArray(1024)
            val chunkBytes = ByteArray(chunkShorts.size * 2)
            while (recording.get()) {
                val read = runCatching { record.read(chunkShorts, 0, chunkShorts.size) }.getOrDefault(-1)
                if (read <= 0) {
                    if (read < 0) break
                    continue
                }
                val rms = VoiceAudioHelper.computeRms(chunkShorts, read)
                if (rms > peakRms) peakRms = rms
                currentLevel = VoiceAudioHelper.rmsToVisualLevel(rms)

                var bi = 0
                for (i in 0 until read) {
                    val s = chunkShorts[i].toInt()
                    chunkBytes[bi++] = (s and 0xFF).toByte()
                    chunkBytes[bi++] = ((s ushr 8) and 0xFF).toByte()
                }
                synchronized(pcmBuffer) {
                    if (pcmBuffer.size() + bi <= VoiceAudioHelper.MAX_PCM_BYTES) {
                        pcmBuffer.write(chunkBytes, 0, bi)
                    } else {
                        recording.set(false)
                    }
                }
            }
        }, "orca-pcm-recorder").apply {
            isDaemon = true
            start()
        }
        workerThread = thread
        return true
    }

    @SuppressLint("MissingPermission")
    private fun createAudioRecord(source: Int, bufBytes: Int): AudioRecord? {
        return runCatching {
            val rec = AudioRecord(
                source,
                VoiceAudioHelper.SAMPLE_RATE,
                AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT,
                bufBytes,
            )
            if (rec.state == AudioRecord.STATE_INITIALIZED) rec else {
                rec.release()
                null
            }
        }.getOrNull()
    }

    fun stopAndBuildWav(): ByteArray? {
        recording.set(false)
        val rec = audioRecord
        audioRecord = null
        if (rec != null) {
            runCatching { rec.stop() }
        }
        val t = workerThread
        workerThread = null
        if (t != null) {
            runCatching { t.join(700L) }
        }
        if (rec != null) {
            runCatching { rec.release() }
        }
        val pcm = synchronized(pcmBuffer) {
            val arr = pcmBuffer.toByteArray()
            pcmBuffer.reset()
            arr
        }
        if (pcm.size < 640) return null // < 20ms of audio
        val trimmed = VoiceAudioHelper.trimSilence(pcm)
        return VoiceAudioHelper.wrapPcmAsWav(trimmed)
    }

    fun cancel() {
        recording.set(false)
        val rec = audioRecord
        audioRecord = null
        if (rec != null) {
            runCatching { rec.stop() }
            runCatching { rec.release() }
        }
        val t = workerThread
        workerThread = null
        if (t != null) {
            runCatching { t.join(400L) }
        }
        synchronized(pcmBuffer) { pcmBuffer.reset() }
        currentLevel = 0.15f
    }
}
