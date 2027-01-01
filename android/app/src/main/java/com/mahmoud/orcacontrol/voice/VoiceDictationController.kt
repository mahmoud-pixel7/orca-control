package com.mahmoud.orcacontrol.voice

import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.annotation.StringRes
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.PcTranscribeResult
import com.mahmoud.orcacontrol.core.model.PcVoiceStatus
import com.mahmoud.orcacontrol.core.model.VoiceEngine
import com.mahmoud.orcacontrol.core.model.VoiceLanguage
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.Locale

sealed interface VoiceUiState {
    data object Idle : VoiceUiState

    data class ListeningAndroid(
        val isBackup: Boolean,
        val partialText: String = "",
        val elapsedSec: Int = 0,
        val level: Float = 0.15f,
    ) : VoiceUiState

    data class RecordingPc(
        val isBackup: Boolean,
        val elapsedSec: Int = 0,
        val level: Float = 0.15f,
    ) : VoiceUiState

    data class TranscribingPc(
        val isBackup: Boolean,
        val elapsedSec: Int = 0,
    ) : VoiceUiState

    data class PcFailed(
        val isBackup: Boolean,
        @StringRes val messageRes: Int,
        val canFallbackToAndroid: Boolean,
        val hasKeptRecording: Boolean,
    ) : VoiceUiState
}

/**
 * Coordinates dual-engine dictation:
 * - Continuous tap-to-start / tap-to-stop Android SpeechRecognizer (explicit voice language
 *   decoupled from UI language, defaulting to ar-EG, seamlessly restarting across pauses until
 *   the user taps Stop).
 * - Uncompressed 16 kHz PCM WAV capture to PC Hex transcription with silence rejection, silence
 *   trimming, and phantom-phrase stripping.
 */
class VoiceDictationController(
    private val context: Context,
    private val scope: CoroutineScope,
    private val getPrimary: () -> VoiceEngine,
    private val getAutoFallback: () -> Boolean,
    private val getVoiceLanguage: () -> VoiceLanguage,
    private val isPcConnected: () -> Boolean,
    private val getPcVoiceStatus: () -> PcVoiceStatus,
    private val transcribeOnPc: suspend (ByteArray, String, String?) -> Result<PcTranscribeResult>,
    private val onTextReady: (String) -> Unit,
    private val onToast: (String) -> Unit,
    private val onDiagnostic: (String, Map<String, String>) -> Unit = { _, _ -> },
) {
    companion object {
        private const val MAX_PC_RECORD_SEC = 180
        private const val MAX_ANDROID_SESSION_MS = 300_000L
        private const val MAX_ANDROID_EMPTY_CYCLES = 60
        private const val ANDROID_RESTART_DELAY_MS = 250L
        private const val MIN_AUDIO_BYTES = 512
        private const val MAX_SEGMENT_ERROR_RETRIES = 1
    }

    private val appContext = context.applicationContext
    private val mainHandler = Handler(Looper.getMainLooper())
    private val _state = MutableStateFlow<VoiceUiState>(VoiceUiState.Idle)
    val state: StateFlow<VoiceUiState> = _state.asStateFlow()

    private val wavRecorder = PcmWavRecorder(appContext)
    private var speechRecognizer: SpeechRecognizer? = null
    private var tickerJob: Job? = null
    private var transcribeJob: Job? = null
    private var stopFallbackJob: Job? = null
    private var restartJob: Job? = null
    private var keptAudioBytes: ByteArray? = null
    private var activeIsBackup: Boolean = false
    private var activeAndroidService: String = "system_default"
    private var usingOnDeviceRecognizer: Boolean = false
    private var segmentRetryCount: Int = 0
    private var partialEventCount: Int = 0
    private val accumulatedSegments = mutableListOf<String>()
    private var lastPartialText: String = ""
    private var startedAtMs: Long = 0L
    private var peakAndroidRms: Float = -10f
    private var ignoreAndroidEvents: Boolean = false
    private var androidStopRequested: Boolean = false
    private var consecutiveEmptyCycles: Int = 0
    private var sessionGeneration: Int = 0

    fun isAndroidAvailable(): Boolean = runCatching {
        SpeechRecognizer.isRecognitionAvailable(appContext)
    }.getOrDefault(false)

    fun start() {
        when (_state.value) {
            is VoiceUiState.ListeningAndroid,
            is VoiceUiState.RecordingPc,
            -> {
                stop()
                return
            }
            is VoiceUiState.TranscribingPc -> return
            is VoiceUiState.PcFailed -> discardKeptRecording()
            VoiceUiState.Idle -> Unit
        }

        val primary = getPrimary()
        val autoFallback = getAutoFallback()
        val androidAvail = isAndroidAvailable()
        val pcConn = isPcConnected()
        val pcStatus = getPcVoiceStatus()

        val plan = VoiceRouting.planInitialEngine(
            primary = primary,
            autoFallback = autoFallback,
            androidAvailable = androidAvail,
            pcConnected = pcConn,
            pcVoiceStatus = pcStatus,
        )

        if (plan == null) {
            onDiagnostic(
                "voice_unavailable",
                mapOf(
                    "primary" to primary.name,
                    "androidAvail" to androidAvail.toString(),
                    "pcConn" to pcConn.toString(),
                    "pcVoiceAvail" to pcStatus.available.toString(),
                ),
            )
            val msg = when (primary) {
                VoiceEngine.PC -> if (!pcConn) R.string.voice_status_pc_offline else R.string.voice_failed_pc
                VoiceEngine.ANDROID -> R.string.voice_failed_android
            }
            onToast(appContext.getString(msg))
            return
        }

        when (plan.switchedReason) {
            VoiceSwitchReason.PC_OFFLINE,
            VoiceSwitchReason.PC_UNAVAILABLE,
            -> onToast(appContext.getString(R.string.voice_switched_to_android))
            VoiceSwitchReason.ANDROID_UNAVAILABLE ->
                onToast(appContext.getString(R.string.voice_switched_to_pc))
            null -> Unit
        }

        when (plan.engine) {
            VoiceEngine.ANDROID -> startAndroidContinuousSession(isBackup = plan.isBackup)
            VoiceEngine.PC -> startPcRecording(isBackup = plan.isBackup)
        }
    }

    fun startAndroidDirectly(isBackup: Boolean = true) {
        discardKeptRecording()
        if (!isAndroidAvailable()) {
            onToast(appContext.getString(R.string.voice_failed_android))
            return
        }
        startAndroidContinuousSession(isBackup = isBackup)
    }

    fun retryPcTranscription() {
        val bytes = keptAudioBytes
        if (bytes == null || bytes.size < MIN_AUDIO_BYTES) {
            discardKeptRecording()
            return
        }
        submitAudioToPc(bytes, isBackup = activeIsBackup, elapsedSec = 0)
    }

    fun discardKeptRecording() {
        keptAudioBytes = null
        if (_state.value is VoiceUiState.PcFailed) {
            _state.value = VoiceUiState.Idle
        }
    }

    fun stop() {
        when (val cur = _state.value) {
            is VoiceUiState.ListeningAndroid -> stopAndroidListening()
            is VoiceUiState.RecordingPc -> stopPcRecordingAndTranscribe(cur.isBackup, cur.elapsedSec)
            else -> Unit
        }
    }

    fun cancel() {
        sessionGeneration++
        tickerJob?.cancel()
        tickerJob = null
        stopFallbackJob?.cancel()
        stopFallbackJob = null
        restartJob?.cancel()
        restartJob = null
        transcribeJob?.cancel()
        transcribeJob = null
        releaseAndroidRecognizer()
        wavRecorder.cancel()
        keptAudioBytes = null
        accumulatedSegments.clear()
        lastPartialText = ""
        androidStopRequested = false
        consecutiveEmptyCycles = 0
        _state.value = VoiceUiState.Idle
    }

    fun release() {
        cancel()
    }

    // ---- Continuous Tap-to-Start / Tap-to-Stop Android SpeechRecognizer ----

    private fun startAndroidContinuousSession(isBackup: Boolean) {
        cancel()
        val gen = ++sessionGeneration
        activeIsBackup = isBackup
        usingOnDeviceRecognizer = false
        segmentRetryCount = 0
        partialEventCount = 0
        accumulatedSegments.clear()
        lastPartialText = ""
        startedAtMs = System.currentTimeMillis()
        peakAndroidRms = -10f
        androidStopRequested = false
        consecutiveEmptyCycles = 0

        val langTag = resolveAndroidLanguageTag()
        _state.value = VoiceUiState.ListeningAndroid(isBackup = isBackup)

        onDiagnostic(
            "voice_start",
            mapOf(
                "engine" to "ANDROID",
                "isBackup" to isBackup.toString(),
                "langTag" to langTag,
                "continuous" to "true",
                "service" to "system_default",
            ),
        )

        tickerJob = scope.launch {
            while (isActive) {
                delay(400L)
                val cur = _state.value
                if (cur is VoiceUiState.ListeningAndroid) {
                    val elapsedMs = (System.currentTimeMillis() - startedAtMs).coerceAtLeast(0L)
                    val sec = (elapsedMs / 1000L).toInt()
                    _state.value = cur.copy(elapsedSec = sec)
                    if (elapsedMs >= MAX_ANDROID_SESSION_MS && !androidStopRequested) {
                        stopAndroidListening()
                        break
                    }
                } else {
                    break
                }
            }
        }

        mainHandler.post { startAndroidSegment(gen, preferOnDevice = false) }
    }

    private fun startAndroidSegment(gen: Int, preferOnDevice: Boolean = false) {
        if (gen != sessionGeneration || androidStopRequested) return
        releaseAndroidRecognizer()
        lastPartialText = ""
        ignoreAndroidEvents = false

        // Match Fakkarni's proven system-default SpeechRecognizer path.
        // Never force-bind com.google.android.tts via ComponentName, which fails on ar-EG on Samsung/Android 17.
        val sr = runCatching {
            if (preferOnDevice && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
                SpeechRecognizer.isOnDeviceRecognitionAvailable(appContext)
            ) {
                usingOnDeviceRecognizer = true
                activeAndroidService = "on_device"
                SpeechRecognizer.createOnDeviceSpeechRecognizer(appContext)
            } else {
                usingOnDeviceRecognizer = false
                activeAndroidService = "system_default"
                SpeechRecognizer.createSpeechRecognizer(appContext)
            }
        }.getOrNull()

        if (sr == null) {
            if (accumulatedSegments.isNotEmpty()) {
                finishAndroidSuccess(joinedAndroidText())
            } else {
                handleAndroidStartFailure(activeIsBackup)
            }
            return
        }

        speechRecognizer = sr
        sr.setRecognitionListener(object : RecognitionListener {
            override fun onReadyForSpeech(params: Bundle?) = Unit
            override fun onBeginningOfSpeech() = Unit
            override fun onBufferReceived(buffer: ByteArray?) = Unit
            override fun onEndOfSpeech() = Unit
            override fun onEvent(eventType: Int, params: Bundle?) = Unit

            override fun onRmsChanged(rmsdB: Float) {
                if (ignoreAndroidEvents || gen != sessionGeneration) return
                if (rmsdB > peakAndroidRms) peakAndroidRms = rmsdB
                val norm = ((rmsdB + 2f) / 12f).coerceIn(0.12f, 1f)
                val cur = _state.value
                if (cur is VoiceUiState.ListeningAndroid) {
                    _state.value = cur.copy(level = norm)
                }
            }

            override fun onPartialResults(partialResults: Bundle?) {
                if (ignoreAndroidEvents || gen != sessionGeneration) return
                val text = partialResults
                    ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                    ?.firstOrNull()
                    .orEmpty()
                    .trim()
                if (text.isNotEmpty()) {
                    partialEventCount++
                    lastPartialText = text
                    updateAndroidPreview()
                }
            }

            override fun onResults(results: Bundle?) {
                if (ignoreAndroidEvents || gen != sessionGeneration) return
                val text = results
                    ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                    ?.firstOrNull()
                    .orEmpty()
                    .trim()
                    .ifEmpty { lastPartialText.trim() }
                ignoreAndroidEvents = true
                releaseAndroidRecognizer()
                if (text.isNotEmpty()) {
                    appendSegment(text)
                    consecutiveEmptyCycles = 0
                    segmentRetryCount = 0
                }
                lastPartialText = ""
                if (androidStopRequested) {
                    finishAndroidSuccess(joinedAndroidText())
                } else {
                    updateAndroidPreview()
                    scheduleAndroidRestart(gen)
                }
            }

            override fun onError(error: Int) {
                if (ignoreAndroidEvents || gen != sessionGeneration) return
                handleAndroidRuntimeError(error, gen)
            }
        })

        // Exact Fakkarni RecognizerIntent extras (no unofficial silence-length overrides).
        val langTag = resolveAndroidLanguageTag()
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            if (langTag.isNotEmpty()) {
                putExtra(RecognizerIntent.EXTRA_LANGUAGE, langTag)
                putExtra(RecognizerIntent.EXTRA_LANGUAGE_PREFERENCE, langTag)
            }
            putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 3)
            putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, preferOnDevice)
        }

        val started = runCatching { sr.startListening(intent) }.isSuccess
        if (!started) {
            releaseAndroidRecognizer()
            if (accumulatedSegments.isNotEmpty()) {
                finishAndroidSuccess(joinedAndroidText())
            } else {
                handleAndroidStartFailure(activeIsBackup)
            }
        }
    }

    private fun scheduleAndroidRestart(gen: Int, delayMs: Long = ANDROID_RESTART_DELAY_MS, preferOnDevice: Boolean = false) {
        if (gen != sessionGeneration || androidStopRequested) return
        val elapsedMs = System.currentTimeMillis() - startedAtMs
        if (elapsedMs >= MAX_ANDROID_SESSION_MS || consecutiveEmptyCycles >= MAX_ANDROID_EMPTY_CYCLES) {
            finishAndroidSuccess(joinedAndroidText())
            return
        }
        restartJob?.cancel()
        restartJob = scope.launch {
            delay(delayMs)
            if (gen == sessionGeneration && !androidStopRequested && _state.value is VoiceUiState.ListeningAndroid) {
                mainHandler.post { startAndroidSegment(gen, preferOnDevice = preferOnDevice) }
            }
        }
    }

    private fun stopAndroidListening() {
        androidStopRequested = true
        restartJob?.cancel()
        restartJob = null
        val sr = speechRecognizer
        if (sr == null) {
            finishAndroidSuccess(joinedAndroidText(includePartial = true))
            return
        }
        mainHandler.post { runCatching { sr.stopListening() } }
        stopFallbackJob?.cancel()
        val gen = sessionGeneration
        stopFallbackJob = scope.launch {
            delay(1_500L)
            if (gen == sessionGeneration && _state.value is VoiceUiState.ListeningAndroid) {
                finishAndroidSuccess(joinedAndroidText(includePartial = true))
            }
        }
    }

    private fun appendSegment(segment: String) {
        val clean = segment.trim()
        if (clean.isNotEmpty()) {
            accumulatedSegments.add(clean)
        }
    }

    private fun joinedAndroidText(includePartial: Boolean = false): String {
        val base = accumulatedSegments.joinToString(" ").trim()
        if (!includePartial) return base
        return VoiceRouting.mergeDictatedText(base, lastPartialText)
    }

    private fun updateAndroidPreview() {
        val cur = _state.value
        if (cur is VoiceUiState.ListeningAndroid) {
            _state.value = cur.copy(partialText = joinedAndroidText(includePartial = true))
        }
    }

    private fun finishAndroidSuccess(text: String) {
        ignoreAndroidEvents = true
        sessionGeneration++
        stopFallbackJob?.cancel()
        stopFallbackJob = null
        restartJob?.cancel()
        restartJob = null
        tickerJob?.cancel()
        tickerJob = null
        val segmentCount = accumulatedSegments.size
        val partials = partialEventCount
        val durationMs = (System.currentTimeMillis() - startedAtMs).coerceAtLeast(0L)
        releaseAndroidRecognizer()
        accumulatedSegments.clear()
        lastPartialText = ""
        androidStopRequested = false
        consecutiveEmptyCycles = 0
        _state.value = VoiceUiState.Idle

        val clean = text.trim()
        if (clean.isNotBlank()) {
            onDiagnostic(
                "voice_done",
                mapOf(
                    "engine" to "ANDROID",
                    "service" to activeAndroidService,
                    "isBackup" to activeIsBackup.toString(),
                    "durationMs" to durationMs.toString(),
                    "peakRmsDb" to String.format(Locale.US, "%.1f", peakAndroidRms),
                    "charCount" to clean.length.toString(),
                    "segmentCount" to segmentCount.toString(),
                    "partialCount" to partials.toString(),
                ),
            )
            onTextReady(clean)
        } else {
            onDiagnostic(
                "voice_no_speech",
                mapOf(
                    "engine" to "ANDROID",
                    "service" to activeAndroidService,
                    "durationMs" to durationMs.toString(),
                    "peakRmsDb" to String.format(Locale.US, "%.1f", peakAndroidRms),
                    "partialCount" to partials.toString(),
                ),
            )
            onToast(appContext.getString(R.string.voice_no_speech))
        }
    }

    private fun handleAndroidStartFailure(isBackup: Boolean) {
        sessionGeneration++
        tickerJob?.cancel()
        restartJob?.cancel()
        releaseAndroidRecognizer()
        _state.value = VoiceUiState.Idle
        val canPc = !isBackup && getAutoFallback() && VoiceRouting.canUsePc(isPcConnected(), getPcVoiceStatus())
        onDiagnostic(
            "voice_error",
            mapOf(
                "engine" to "ANDROID",
                "service" to activeAndroidService,
                "errorCode" to "START_FAILED",
                "fallback" to canPc.toString(),
            ),
        )
        if (canPc) {
            onToast(appContext.getString(R.string.voice_switched_to_pc))
            startPcRecording(isBackup = true)
        } else {
            onToast(appContext.getString(R.string.voice_failed_android))
        }
    }

    private fun handleAndroidRuntimeError(error: Int, gen: Int) {
        ignoreAndroidEvents = true
        val captured = lastPartialText.trim()
        releaseAndroidRecognizer()

        if (captured.isNotEmpty() && (
                error == SpeechRecognizer.ERROR_NO_MATCH ||
                    error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT ||
                    error == SpeechRecognizer.ERROR_CLIENT
                )
        ) {
            appendSegment(captured)
            consecutiveEmptyCycles = 0
        }
        lastPartialText = ""

        // User explicitly tapped Stop -> finalize whatever was captured.
        if (androidStopRequested) {
            finishAndroidSuccess(joinedAndroidText())
            return
        }

        // Pause / silence -> NEVER auto-stop; keep listening continuously until the user taps Stop.
        if (error == SpeechRecognizer.ERROR_NO_MATCH || error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT) {
            consecutiveEmptyCycles++
            updateAndroidPreview()
            scheduleAndroidRestart(gen)
            return
        }

        // Match Fakkarni recovery policy: retry once on transient service/network/busy or language-fallback to on-device.
        val isLanguageError = error == 12 || error == 13
        val canOnDevice = !usingOnDeviceRecognizer && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S &&
            runCatching { SpeechRecognizer.isOnDeviceRecognitionAvailable(appContext) }.getOrDefault(false)
        val isRetryable = error == SpeechRecognizer.ERROR_NETWORK ||
            error == SpeechRecognizer.ERROR_NETWORK_TIMEOUT ||
            error == SpeechRecognizer.ERROR_SERVER ||
            error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY ||
            error == 11

        if (segmentRetryCount < MAX_SEGMENT_ERROR_RETRIES && (isRetryable || (isLanguageError && canOnDevice))) {
            segmentRetryCount++
            val nextOnDevice = isLanguageError && canOnDevice
            val retryDelay = if (error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY) 500L else 700L
            onDiagnostic(
                "voice_retry",
                mapOf(
                    "engine" to "ANDROID",
                    "service" to activeAndroidService,
                    "errorCode" to error.toString(),
                    "nextOnDevice" to nextOnDevice.toString(),
                ),
            )
            scheduleAndroidRestart(gen, delayMs = retryDelay, preferOnDevice = nextOnDevice)
            return
        }

        // If we already captured spoken segments before a later error, deliver them rather than losing speech.
        if (accumulatedSegments.isNotEmpty()) {
            finishAndroidSuccess(joinedAndroidText())
            return
        }

        val durationMs = (System.currentTimeMillis() - startedAtMs).coerceAtLeast(0L)
        val willFallback = VoiceRouting.shouldFallbackFromAndroidError(
            errorCode = error,
            autoFallback = getAutoFallback(),
            alreadyBackup = activeIsBackup,
            pcConnected = isPcConnected(),
            pcVoiceStatus = getPcVoiceStatus(),
        )
        onDiagnostic(
            "voice_error",
            mapOf(
                "engine" to "ANDROID",
                "service" to activeAndroidService,
                "errorCode" to error.toString(),
                "durationMs" to durationMs.toString(),
                "peakRmsDb" to String.format(Locale.US, "%.1f", peakAndroidRms),
                "partialCount" to partialEventCount.toString(),
                "fallback" to willFallback.toString(),
            ),
        )

        if (willFallback) {
            tickerJob?.cancel()
            restartJob?.cancel()
            onToast(appContext.getString(R.string.voice_switched_to_pc))
            startPcRecording(isBackup = true)
            return
        }

        sessionGeneration++
        tickerJob?.cancel()
        restartJob?.cancel()
        _state.value = VoiceUiState.Idle
        val msg = when (error) {
            SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS -> R.string.voice_mic_permission_needed
            else -> R.string.voice_failed_android
        }
        onToast(appContext.getString(msg))
    }

    private fun releaseAndroidRecognizer() {
        ignoreAndroidEvents = true
        val sr = speechRecognizer
        speechRecognizer = null
        if (sr != null) {
            val destroy = Runnable {
                runCatching { sr.cancel() }
                runCatching { sr.destroy() }
            }
            if (Looper.myLooper() == Looper.getMainLooper()) destroy.run() else mainHandler.post(destroy)
        }
    }

    /** Recognizer locale comes ONLY from [VoiceLanguage], never from app display language. */
    private fun resolveAndroidLanguageTag(): String = when (val lang = getVoiceLanguage()) {
        VoiceLanguage.ARABIC -> lang.localeTag
        VoiceLanguage.ENGLISH -> lang.localeTag
        VoiceLanguage.SYSTEM -> {
            val sys = Locale.getDefault()
            if (sys.language.equals("ar", ignoreCase = true)) "ar-EG"
            else sys.toLanguageTag().ifBlank { "ar-EG" }
        }
    }

    private fun resolvePcLanguageCode(): String? = when (getVoiceLanguage()) {
        VoiceLanguage.ARABIC -> "ar"
        VoiceLanguage.ENGLISH -> "en"
        VoiceLanguage.SYSTEM -> null
    }

    // ---- PC Recording (AudioRecord 16 kHz uncompressed WAV -> PC Hex CLI) ----

    private fun startPcRecording(isBackup: Boolean) {
        cancel()
        activeIsBackup = isBackup
        startedAtMs = System.currentTimeMillis()

        val started = wavRecorder.start()
        if (!started) {
            val canAndroid = !isBackup && getAutoFallback() && isAndroidAvailable()
            onDiagnostic(
                "voice_error",
                mapOf(
                    "engine" to "PC",
                    "errorCode" to "AUDIO_RECORD_INIT_FAILED",
                    "inputDevice" to wavRecorder.selectedInputLabel,
                    "fallback" to canAndroid.toString(),
                ),
            )
            if (canAndroid) {
                onToast(appContext.getString(R.string.voice_switched_to_android))
                startAndroidContinuousSession(isBackup = true)
            } else {
                _state.value = VoiceUiState.Idle
                onToast(appContext.getString(R.string.voice_failed_pc))
            }
            return
        }

        onDiagnostic(
            "voice_start",
            mapOf(
                "engine" to "PC",
                "isBackup" to isBackup.toString(),
                "inputDevice" to wavRecorder.selectedInputLabel,
                "audioSource" to wavRecorder.audioSourceLabel,
                "format" to "wav_16k_pcm16",
            ),
        )

        _state.value = VoiceUiState.RecordingPc(isBackup = isBackup, elapsedSec = 0, level = 0.15f)

        tickerJob = scope.launch {
            while (isActive) {
                delay(110L)
                val cur = _state.value
                if (cur !is VoiceUiState.RecordingPc) break
                val sec = ((System.currentTimeMillis() - startedAtMs) / 1000L).toInt().coerceAtLeast(0)
                _state.value = cur.copy(elapsedSec = sec, level = wavRecorder.currentLevel)
                if (sec >= MAX_PC_RECORD_SEC) {
                    stopPcRecordingAndTranscribe(cur.isBackup, sec)
                    break
                }
            }
        }
    }

    private fun stopPcRecordingAndTranscribe(isBackup: Boolean, elapsedSec: Int) {
        tickerJob?.cancel()
        tickerJob = null
        val durationMs = (System.currentTimeMillis() - startedAtMs).coerceAtLeast(0L)
        transcribeJob?.cancel()
        transcribeJob = scope.launch {
            val wavBytes = withContext(Dispatchers.IO) { wavRecorder.stopAndBuildWav() }
            val peak = wavRecorder.peakRms
            if (wavBytes == null || wavBytes.size < MIN_AUDIO_BYTES) {
                onDiagnostic(
                    "voice_no_speech",
                    mapOf(
                        "engine" to "PC",
                        "reason" to "too_short",
                        "durationMs" to durationMs.toString(),
                        "peakRms" to String.format(Locale.US, "%.4f", peak),
                    ),
                )
                _state.value = VoiceUiState.Idle
                onToast(appContext.getString(R.string.voice_no_speech))
                return@launch
            }
            if (peak < VoiceAudioHelper.MIN_SPEECH_PEAK_RMS) {
                onDiagnostic(
                    "voice_no_speech",
                    mapOf(
                        "engine" to "PC",
                        "reason" to "too_quiet",
                        "durationMs" to durationMs.toString(),
                        "peakRms" to String.format(Locale.US, "%.4f", peak),
                    ),
                )
                _state.value = VoiceUiState.Idle
                onToast(appContext.getString(R.string.voice_no_speech))
                return@launch
            }
            keptAudioBytes = wavBytes
            submitAudioToPc(wavBytes, isBackup = isBackup, elapsedSec = elapsedSec, peakRms = peak, durationMs = durationMs)
        }
    }

    private fun submitAudioToPc(
        bytes: ByteArray,
        isBackup: Boolean,
        elapsedSec: Int,
        peakRms: Float = wavRecorder.peakRms,
        durationMs: Long = (System.currentTimeMillis() - startedAtMs).coerceAtLeast(0L),
    ) {
        _state.value = VoiceUiState.TranscribingPc(isBackup = isBackup, elapsedSec = elapsedSec)
        transcribeJob?.cancel()
        transcribeJob = scope.launch {
            val result = transcribeOnPc(bytes, "wav", resolvePcLanguageCode())
            result.onSuccess { res ->
                keptAudioBytes = null
                _state.value = VoiceUiState.Idle
                val cleaned = VoiceAudioHelper.cleanPhantomTranscript(res.transcript)
                if (res.noSpeech || cleaned.isBlank()) {
                    onDiagnostic(
                        "voice_no_speech",
                        mapOf(
                            "engine" to "PC",
                            "bytes" to bytes.size.toString(),
                            "durationMs" to durationMs.toString(),
                            "peakRms" to String.format(Locale.US, "%.4f", peakRms),
                            "inputDevice" to wavRecorder.selectedInputLabel,
                        ),
                    )
                    onToast(appContext.getString(R.string.voice_no_speech))
                } else {
                    onDiagnostic(
                        "voice_done",
                        mapOf(
                            "engine" to "PC",
                            "isBackup" to isBackup.toString(),
                            "bytes" to bytes.size.toString(),
                            "durationMs" to durationMs.toString(),
                            "peakRms" to String.format(Locale.US, "%.4f", peakRms),
                            "charCount" to cleaned.length.toString(),
                        ),
                    )
                    onTextReady(cleaned)
                }
            }.onFailure { err ->
                onDiagnostic(
                    "voice_error",
                    mapOf(
                        "engine" to "PC",
                        "isBackup" to isBackup.toString(),
                        "bytes" to bytes.size.toString(),
                        "errorCode" to err.javaClass.simpleName,
                        "peakRms" to String.format(Locale.US, "%.4f", peakRms),
                    ),
                )
                val canBackupAndroid = getAutoFallback() && isAndroidAvailable()
                _state.value = VoiceUiState.PcFailed(
                    isBackup = isBackup,
                    messageRes = R.string.voice_failed_pc,
                    canFallbackToAndroid = canBackupAndroid,
                    hasKeptRecording = keptAudioBytes != null,
                )
            }
        }
    }
}
