package com.mahmoud.orcacontrol.voice

import android.content.Context
import android.content.Intent
import android.media.MediaRecorder
import android.os.Build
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
import java.io.File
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
 * Coordinates dual-engine dictation (Android SpeechRecognizer + PC Hex transcription)
 * with automatic mutual fallback according to the user's chosen primary engine.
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
) {
    companion object {
        private const val MAX_PC_RECORD_SEC = 180
        private const val MIN_AUDIO_BYTES = 256
    }

    private val appContext = context.applicationContext
    private val _state = MutableStateFlow<VoiceUiState>(VoiceUiState.Idle)
    val state: StateFlow<VoiceUiState> = _state.asStateFlow()

    private var speechRecognizer: SpeechRecognizer? = null
    private var mediaRecorder: MediaRecorder? = null
    private var tickerJob: Job? = null
    private var transcribeJob: Job? = null
    private var stopFallbackJob: Job? = null
    private var activeTempFile: File? = null
    private var keptAudioBytes: ByteArray? = null
    private var activeIsBackup: Boolean = false
    private var lastPartialText: String = ""
    private var startedAtMs: Long = 0L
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
            VoiceEngine.ANDROID -> startAndroidListening(isBackup = plan.isBackup)
            VoiceEngine.PC -> startPcRecording(isBackup = plan.isBackup)
        }
    }

    fun startAndroidDirectly(isBackup: Boolean = true) {
        discardKeptRecording()
        if (!isAndroidAvailable()) {
            onToast(appContext.getString(R.string.voice_failed_android))
            return
        }
        startAndroidListening(isBackup = isBackup)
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
        deleteTempFile()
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
        releaseMediaRecorder(deleteFile = true)
        keptAudioBytes = null
        lastPartialText = ""
        _state.value = VoiceUiState.Idle
    }

    fun release() {
        cancel()
    }

    // ---- Android SpeechRecognizer ----

    private fun startAndroidListening(isBackup: Boolean) {
        cancel()
        activeIsBackup = isBackup
        lastPartialText = ""
        startedAtMs = System.currentTimeMillis()
        ignoreAndroidEvents = false

        val sr = runCatching { SpeechRecognizer.createSpeechRecognizer(context) }.getOrNull()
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
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
            if (langTag.isNotEmpty()) {
                putExtra(RecognizerIntent.EXTRA_LANGUAGE, langTag)
                putExtra(RecognizerIntent.EXTRA_LANGUAGE_PREFERENCE, langTag)
            }
        }

        val started = runCatching { sr.startListening(intent) }.isSuccess
        if (!started) {
            handleAndroidStartFailure(isBackup)
            return
        }

        tickerJob = scope.launch {
            while (isActive) {
                delay(500L)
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
        releaseAndroidRecognizer()
        _state.value = VoiceUiState.Idle
        if (text.isNotBlank()) {
            onTextReady(text)
        } else {
            onToast(appContext.getString(R.string.voice_no_speech))
        }
        lastPartialText = ""
    }

    private fun handleAndroidStartFailure(isBackup: Boolean) {
        releaseAndroidRecognizer()
        _state.value = VoiceUiState.Idle
        if (!isBackup && getAutoFallback() && VoiceRouting.canUsePc(isPcConnected(), getPcVoiceStatus())) {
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
        val captured = lastPartialText.trim()
        releaseAndroidRecognizer()

        if (captured.isNotEmpty() && (error == SpeechRecognizer.ERROR_NO_MATCH || error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT)) {
            _state.value = VoiceUiState.Idle
            onTextReady(captured)
            lastPartialText = ""
            return
        }

        if (VoiceRouting.shouldFallbackFromAndroidError(
                errorCode = error,
                autoFallback = getAutoFallback(),
                alreadyBackup = isBackup,
                pcConnected = isPcConnected(),
                pcVoiceStatus = getPcVoiceStatus(),
            )
        ) {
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

    // ---- PC Recording (MediaRecorder M4A -> PC Hex CLI) ----

    @Suppress("DEPRECATION")
    private fun startPcRecording(isBackup: Boolean) {
        cancel()
        activeIsBackup = isBackup
        startedAtMs = System.currentTimeMillis()

        val outFile = File(appContext.cacheDir, "orca_voice_${System.currentTimeMillis()}.m4a")
        activeTempFile = outFile

        val started = runCatching {
            val mr = if (Build.VERSION.SDK_INT >= 31) {
                MediaRecorder(appContext)
            } else {
                MediaRecorder()
            }
            mr.setAudioSource(MediaRecorder.AudioSource.MIC)
            mr.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4)
            mr.setAudioEncoder(MediaRecorder.AudioEncoder.AAC)
            mr.setAudioChannels(1)
            mr.setAudioSamplingRate(16_000)
            mr.setAudioEncodingBitRate(48_000)
            mr.setMaxDuration(MAX_PC_RECORD_SEC * 1_000)
            mr.setOutputFile(outFile.absolutePath)
            mr.prepare()
            mr.start()
            mediaRecorder = mr
        }.isSuccess

        if (!started) {
            releaseMediaRecorder(deleteFile = true)
            if (!isBackup && getAutoFallback() && isAndroidAvailable()) {
                onToast(appContext.getString(R.string.voice_switched_to_android))
                startAndroidListening(isBackup = true)
            } else {
                _state.value = VoiceUiState.Idle
                onToast(appContext.getString(R.string.voice_failed_pc))
            }
            return
        }

        _state.value = VoiceUiState.RecordingPc(isBackup = isBackup, elapsedSec = 0, level = 0.15f)

        tickerJob = scope.launch {
            while (isActive) {
                delay(140L)
                val cur = _state.value
                if (cur !is VoiceUiState.RecordingPc) break
                val sec = ((System.currentTimeMillis() - startedAtMs) / 1000L).toInt().coerceAtLeast(0)
                val amp = runCatching { mediaRecorder?.maxAmplitude ?: 0 }.getOrDefault(0)
                val norm = (amp / 14_000f).coerceIn(0.12f, 1f)
                _state.value = cur.copy(elapsedSec = sec, level = norm)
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
        val file = activeTempFile
        val stopOk = releaseMediaRecorder(deleteFile = false)

        if (!stopOk || file == null || !file.isFile || file.length() < MIN_AUDIO_BYTES) {
            deleteTempFile()
            _state.value = VoiceUiState.Idle
            onToast(appContext.getString(R.string.voice_no_speech))
            return
        }

        transcribeJob?.cancel()
        transcribeJob = scope.launch {
            val bytes = withContext(Dispatchers.IO) { runCatching { file.readBytes() }.getOrNull() }
            deleteTempFile()
            if (bytes == null || bytes.size < MIN_AUDIO_BYTES) {
                _state.value = VoiceUiState.Idle
                onToast(appContext.getString(R.string.voice_no_speech))
                return@launch
            }
            keptAudioBytes = bytes
            submitAudioToPc(bytes, isBackup = isBackup, elapsedSec = elapsedSec)
        }
    }

    private fun submitAudioToPc(bytes: ByteArray, isBackup: Boolean, elapsedSec: Int) {
        _state.value = VoiceUiState.TranscribingPc(isBackup = isBackup, elapsedSec = elapsedSec)
        transcribeJob?.cancel()
        transcribeJob = scope.launch {
            val result = transcribeOnPc(bytes, "m4a", null)
            result.onSuccess { res ->
                keptAudioBytes = null
                _state.value = VoiceUiState.Idle
                if (res.noSpeech || res.transcript.isBlank()) {
                    onToast(appContext.getString(R.string.voice_no_speech))
                } else {
                    onTextReady(res.transcript)
                }
            }.onFailure {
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

    private fun releaseMediaRecorder(deleteFile: Boolean): Boolean {
        val mr = mediaRecorder
        mediaRecorder = null
        var ok = false
        if (mr != null) {
            ok = runCatching { mr.stop() }.isSuccess
            runCatching { mr.reset() }
            runCatching { mr.release() }
        }
        if (deleteFile) {
            deleteTempFile()
        }
        return ok
    }

    private fun deleteTempFile() {
        activeTempFile?.let { f -> runCatching { f.delete() } }
        activeTempFile = null
    }
}
