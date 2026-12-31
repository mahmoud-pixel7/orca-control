package com.mahmoud.orcacontrol.voice

import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import androidx.annotation.StringRes
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.AppLanguage
import com.mahmoud.orcacontrol.core.model.PcTranscribeResult
import com.mahmoud.orcacontrol.core.model.PcVoiceStatus
import com.mahmoud.orcacontrol.core.model.VoiceEngine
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
 * Coordinates dual-engine dictation (Android SpeechRecognizer preferring Google Speech Services
 * + uncompressed 16 kHz PCM WAV capture to PC Hex transcription) with automatic mutual fallback
 * and privacy-preserving voice telemetry for Diagnostics Center.
 */
class VoiceDictationController(
    private val context: Context,
    private val scope: CoroutineScope,
    private val getPrimary: () -> VoiceEngine,
    private val getAutoFallback: () -> Boolean,
    private val getAppLanguage: () -> AppLanguage,
    private val isPcConnected: () -> Boolean,
    private val getPcVoiceStatus: () -> PcVoiceStatus,
    private val transcribeOnPc: suspend (ByteArray, String, String?) -> Result<PcTranscribeResult>,
    private val onTextReady: (String) -> Unit,
    private val onToast: (String) -> Unit,
    private val onDiagnostic: (String, Map<String, String>) -> Unit = { _, _ -> },
) {
    companion object {
        private const val MAX_PC_RECORD_SEC = 180
        private const val MIN_AUDIO_BYTES = 512
        private const val COMPLETE_SILENCE_MS = 3_500L
        private const val POSSIBLY_COMPLETE_SILENCE_MS = 2_500L
        private const val MINIMUM_SPEECH_MS = 2_000L
    }

    private val appContext = context.applicationContext
    private val _state = MutableStateFlow<VoiceUiState>(VoiceUiState.Idle)
    val state: StateFlow<VoiceUiState> = _state.asStateFlow()

    private val wavRecorder = PcmWavRecorder(appContext)
    private var speechRecognizer: SpeechRecognizer? = null
    private var tickerJob: Job? = null
    private var transcribeJob: Job? = null
    private var stopFallbackJob: Job? = null
    private var keptAudioBytes: ByteArray? = null
    private var activeIsBackup: Boolean = false
    private var activeAndroidService: String = "default"
    private var usedExplicitGoogleService: Boolean = false
    private var lastPartialText: String = ""
    private var startedAtMs: Long = 0L
    private var peakAndroidRms: Float = -10f
    private var ignoreAndroidEvents: Boolean = false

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
            VoiceEngine.ANDROID -> startAndroidListening(isBackup = plan.isBackup, forceDefaultService = false)
            VoiceEngine.PC -> startPcRecording(isBackup = plan.isBackup)
        }
    }

    fun startAndroidDirectly(isBackup: Boolean = true) {
        discardKeptRecording()
        if (!isAndroidAvailable()) {
            onToast(appContext.getString(R.string.voice_failed_android))
            return
        }
        startAndroidListening(isBackup = isBackup, forceDefaultService = false)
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
        tickerJob?.cancel()
        tickerJob = null
        stopFallbackJob?.cancel()
        stopFallbackJob = null
        transcribeJob?.cancel()
        transcribeJob = null
        releaseAndroidRecognizer()
        wavRecorder.cancel()
        keptAudioBytes = null
        lastPartialText = ""
        _state.value = VoiceUiState.Idle
    }

    fun release() {
        cancel()
    }

    // ---- Android SpeechRecognizer (prefers Google Speech Services) ----

    private fun startAndroidListening(isBackup: Boolean, forceDefaultService: Boolean) {
        cancel()
        activeIsBackup = isBackup
        lastPartialText = ""
        startedAtMs = System.currentTimeMillis()
        peakAndroidRms = -10f
        ignoreAndroidEvents = false

        val preferredComp = if (forceDefaultService) null else VoiceAudioHelper.resolvePreferredSpeechComponent(appContext)
        val sr = if (preferredComp != null) {
            runCatching { SpeechRecognizer.createSpeechRecognizer(context, preferredComp) }.getOrNull()
                ?.also {
                    usedExplicitGoogleService = true
                    activeAndroidService = preferredComp.packageName
                }
        } else {
            null
        } ?: runCatching { SpeechRecognizer.createSpeechRecognizer(context) }.getOrNull()?.also {
            usedExplicitGoogleService = false
            activeAndroidService = "system_default"
        }

        if (sr == null) {
            handleAndroidStartFailure(isBackup)
            return
        }
        speechRecognizer = sr
        _state.value = VoiceUiState.ListeningAndroid(isBackup = isBackup)

        sr.setRecognitionListener(object : RecognitionListener {
            override fun onReadyForSpeech(params: Bundle?) = Unit
            override fun onBeginningOfSpeech() = Unit
            override fun onBufferReceived(buffer: ByteArray?) = Unit
            override fun onEndOfSpeech() = Unit
            override fun onEvent(eventType: Int, params: Bundle?) = Unit

            override fun onRmsChanged(rmsdB: Float) {
                if (ignoreAndroidEvents) return
                if (rmsdB > peakAndroidRms) peakAndroidRms = rmsdB
                val norm = ((rmsdB + 2f) / 12f).coerceIn(0.12f, 1f)
                val cur = _state.value
                if (cur is VoiceUiState.ListeningAndroid) {
                    _state.value = cur.copy(level = norm)
                }
            }

            override fun onPartialResults(partialResults: Bundle?) {
                if (ignoreAndroidEvents) return
                val text = partialResults
                    ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                    ?.firstOrNull()
                    .orEmpty()
                    .trim()
                if (text.isNotEmpty()) {
                    lastPartialText = text
                    val cur = _state.value
                    if (cur is VoiceUiState.ListeningAndroid) {
                        _state.value = cur.copy(partialText = text)
                    }
                }
            }

            override fun onResults(results: Bundle?) {
                if (ignoreAndroidEvents) return
                val text = results
                    ?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
                    ?.firstOrNull()
                    .orEmpty()
                    .trim()
                    .ifEmpty { lastPartialText }
                finishAndroidSuccess(text)
            }

            override fun onError(error: Int) {
                if (ignoreAndroidEvents) return
                handleAndroidRuntimeError(error, isBackup)
            }
        })

        val langTag = resolveAndroidLanguageTag()
        onDiagnostic(
            "voice_start",
            mapOf(
                "engine" to "ANDROID",
                "isBackup" to isBackup.toString(),
                "service" to activeAndroidService,
                "langTag" to langTag,
            ),
        )

        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 3)
            putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, false)
            putExtra(RecognizerIntent.EXTRA_CALLING_PACKAGE, appContext.packageName)
            putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_COMPLETE_SILENCE_LENGTH_MILLIS, COMPLETE_SILENCE_MS)
            putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_POSSIBLY_COMPLETE_SILENCE_LENGTH_MILLIS, POSSIBLY_COMPLETE_SILENCE_MS)
            putExtra(RecognizerIntent.EXTRA_SPEECH_INPUT_MINIMUM_LENGTH_MILLIS, MINIMUM_SPEECH_MS)
            if (langTag.isNotEmpty()) {
                putExtra(RecognizerIntent.EXTRA_LANGUAGE, langTag)
                putExtra(RecognizerIntent.EXTRA_LANGUAGE_PREFERENCE, langTag)
            }
        }

        val started = runCatching { sr.startListening(intent) }.isSuccess
        if (!started) {
            if (usedExplicitGoogleService && !forceDefaultService) {
                startAndroidListening(isBackup = isBackup, forceDefaultService = true)
            } else {
                handleAndroidStartFailure(isBackup)
            }
            return
        }

        tickerJob = scope.launch {
            while (isActive) {
                delay(400L)
                val cur = _state.value
                if (cur is VoiceUiState.ListeningAndroid) {
                    val sec = ((System.currentTimeMillis() - startedAtMs) / 1000L).toInt().coerceAtLeast(0)
                    _state.value = cur.copy(elapsedSec = sec)
                } else {
                    break
                }
            }
        }
    }

    private fun stopAndroidListening() {
        val sr = speechRecognizer ?: run {
            cancel()
            return
        }
        runCatching { sr.stopListening() }
        stopFallbackJob?.cancel()
        stopFallbackJob = scope.launch {
            delay(1_800L)
            if (_state.value is VoiceUiState.ListeningAndroid) {
                finishAndroidSuccess(lastPartialText)
            }
        }
    }

    private fun finishAndroidSuccess(text: String) {
        ignoreAndroidEvents = true
        stopFallbackJob?.cancel()
        tickerJob?.cancel()
        val durationMs = (System.currentTimeMillis() - startedAtMs).coerceAtLeast(0L)
        releaseAndroidRecognizer()
        _state.value = VoiceUiState.Idle
        if (text.isNotBlank()) {
            onDiagnostic(
                "voice_done",
                mapOf(
                    "engine" to "ANDROID",
                    "service" to activeAndroidService,
                    "isBackup" to activeIsBackup.toString(),
                    "durationMs" to durationMs.toString(),
                    "peakRmsDb" to String.format(Locale.US, "%.1f", peakAndroidRms),
                    "charCount" to text.length.toString(),
                ),
            )
            onTextReady(text)
        } else {
            onDiagnostic(
                "voice_no_speech",
                mapOf(
                    "engine" to "ANDROID",
                    "service" to activeAndroidService,
                    "durationMs" to durationMs.toString(),
                    "peakRmsDb" to String.format(Locale.US, "%.1f", peakAndroidRms),
                ),
            )
            onToast(appContext.getString(R.string.voice_no_speech))
        }
        lastPartialText = ""
    }

    private fun handleAndroidStartFailure(isBackup: Boolean) {
        releaseAndroidRecognizer()
        _state.value = VoiceUiState.Idle
        val canPc = !isBackup && getAutoFallback() && VoiceRouting.canUsePc(isPcConnected(), getPcVoiceStatus())
        onDiagnostic(
            "voice_error",
            mapOf(
                "engine" to "ANDROID",
                "service" to activeAndroidService,
                "code" to "START_FAILED",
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

    private fun handleAndroidRuntimeError(error: Int, isBackup: Boolean) {
        ignoreAndroidEvents = true
        stopFallbackJob?.cancel()
        tickerJob?.cancel()
        val durationMs = (System.currentTimeMillis() - startedAtMs).coerceAtLeast(0L)
        val captured = lastPartialText.trim()
        val wasExplicitGoogle = usedExplicitGoogleService
        releaseAndroidRecognizer()

        if (captured.isNotEmpty() && (
                error == SpeechRecognizer.ERROR_NO_MATCH ||
                    error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT ||
                    error == SpeechRecognizer.ERROR_CLIENT
                )
        ) {
            _state.value = VoiceUiState.Idle
            onDiagnostic(
                "voice_done",
                mapOf(
                    "engine" to "ANDROID",
                    "service" to activeAndroidService,
                    "recoveredFromError" to error.toString(),
                    "durationMs" to durationMs.toString(),
                    "charCount" to captured.length.toString(),
                ),
            )
            onTextReady(captured)
            lastPartialText = ""
            return
        }

        // If binding Google explicitly failed instantly (<1.5s), try system default recognizer once before giving up
        if (wasExplicitGoogle && durationMs < 1_500L && (
                error == SpeechRecognizer.ERROR_CLIENT ||
                    error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY ||
                    error == 11 || error == 12 || error == 13
                )
        ) {
            onDiagnostic(
                "voice_retry_default_service",
                mapOf("prevService" to activeAndroidService, "code" to error.toString()),
            )
            startAndroidListening(isBackup = isBackup, forceDefaultService = true)
            return
        }

        val willFallback = VoiceRouting.shouldFallbackFromAndroidError(
            errorCode = error,
            autoFallback = getAutoFallback(),
            alreadyBackup = isBackup,
            pcConnected = isPcConnected(),
            pcVoiceStatus = getPcVoiceStatus(),
        )
        onDiagnostic(
            if (error == SpeechRecognizer.ERROR_NO_MATCH || error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT) {
                "voice_no_speech"
            } else {
                "voice_error"
            },
            mapOf(
                "engine" to "ANDROID",
                "service" to activeAndroidService,
                "code" to error.toString(),
                "durationMs" to durationMs.toString(),
                "peakRmsDb" to String.format(Locale.US, "%.1f", peakAndroidRms),
                "fallback" to willFallback.toString(),
            ),
        )

        if (willFallback) {
            onToast(appContext.getString(R.string.voice_switched_to_pc))
            startPcRecording(isBackup = true)
            return
        }

        _state.value = VoiceUiState.Idle
        lastPartialText = ""
        val msg = when (error) {
            SpeechRecognizer.ERROR_NO_MATCH,
            SpeechRecognizer.ERROR_SPEECH_TIMEOUT,
            -> R.string.voice_no_speech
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
            runCatching { sr.cancel() }
            runCatching { sr.destroy() }
        }
    }

    private fun resolveAndroidLanguageTag(): String = when (getAppLanguage()) {
        AppLanguage.ARABIC -> "ar-EG"
        AppLanguage.ENGLISH -> "en-US"
        AppLanguage.SYSTEM -> {
            val sys = Locale.getDefault()
            if (sys.language.equals("ar", ignoreCase = true)) "ar-EG"
            else sys.toLanguageTag().ifBlank { "ar-EG" }
        }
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
                    "code" to "AUDIO_RECORD_INIT_FAILED",
                    "inputDevice" to wavRecorder.selectedInputLabel,
                    "fallback" to canAndroid.toString(),
                ),
            )
            if (canAndroid) {
                onToast(appContext.getString(R.string.voice_switched_to_android))
                startAndroidListening(isBackup = true, forceDefaultService = false)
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
            val result = transcribeOnPc(bytes, "wav", null)
            result.onSuccess { res ->
                keptAudioBytes = null
                _state.value = VoiceUiState.Idle
                if (res.noSpeech || res.transcript.isBlank()) {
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
                            "charCount" to res.transcript.length.toString(),
                        ),
                    )
                    onTextReady(res.transcript)
                }
            }.onFailure { err ->
                onDiagnostic(
                    "voice_error",
                    mapOf(
                        "engine" to "PC",
                        "isBackup" to isBackup.toString(),
                        "bytes" to bytes.size.toString(),
                        "code" to err.javaClass.simpleName,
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
