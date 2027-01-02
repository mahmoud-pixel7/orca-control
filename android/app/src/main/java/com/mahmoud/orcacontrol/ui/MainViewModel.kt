package com.mahmoud.orcacontrol.ui

import android.Manifest
import android.app.Application
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import androidx.core.content.ContextCompat
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.mahmoud.orcacontrol.OrcaApplication
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.AgentModelsCatalog
import com.mahmoud.orcacontrol.core.model.AppLanguage
import com.mahmoud.orcacontrol.core.model.AppPreferences
import com.mahmoud.orcacontrol.core.model.AppStateSnapshot
import com.mahmoud.orcacontrol.core.model.AppearanceMode
import com.mahmoud.orcacontrol.core.model.ChatImageData
import com.mahmoud.orcacontrol.core.model.ConnectionState
import com.mahmoud.orcacontrol.core.model.DownloadedChatFile
import com.mahmoud.orcacontrol.core.model.FolderListing
import com.mahmoud.orcacontrol.core.model.PcTranscribeResult
import com.mahmoud.orcacontrol.core.model.PcVoiceStatus
import com.mahmoud.orcacontrol.core.model.PermissionSnapshot
import com.mahmoud.orcacontrol.core.model.SessionDetail
import com.mahmoud.orcacontrol.core.model.SessionFilePreview
import com.mahmoud.orcacontrol.core.model.SessionFilesResult
import com.mahmoud.orcacontrol.core.model.SessionSummary
import com.mahmoud.orcacontrol.core.model.UploadedAttachment
import com.mahmoud.orcacontrol.core.model.VisualDocument
import com.mahmoud.orcacontrol.core.model.VoiceEngine
import com.mahmoud.orcacontrol.core.model.VoiceLanguage
import com.mahmoud.orcacontrol.core.model.WorkspaceCatalog
import com.mahmoud.orcacontrol.core.reporting.DiagnosticCenter
import com.mahmoud.orcacontrol.core.reporting.DiagnosticTimeRange
import com.mahmoud.orcacontrol.data.outbox.OutboxEntry
import com.mahmoud.orcacontrol.data.outbox.PromptOutboxStore
import com.mahmoud.orcacontrol.data.remote.RemoteApiException
import com.mahmoud.orcacontrol.data.remote.RemoteForbiddenNetworkException
import com.mahmoud.orcacontrol.data.remote.RemoteUnauthorizedException
import com.mahmoud.orcacontrol.service.OrcaAlertDispatcher
import com.mahmoud.orcacontrol.service.OrcaMonitorService
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest
import java.util.UUID

class MainViewModel(application: Application) : AndroidViewModel(application) {
    private val app = application as OrcaApplication
    private val prefsRepo = app.prefsRepo
    private val remote = app.remote

    val reportStore get() = app.reports
    val diagnosticConnection = DiagnosticCenter.connection
    val diagnosticSubmission = DiagnosticCenter.submission
    val diagnosticConfirmations = DiagnosticCenter.confirmations

    private val _prefsLoaded = MutableStateFlow(false)
    val prefsLoaded: StateFlow<Boolean> = _prefsLoaded.asStateFlow()

    private val _prefs = MutableStateFlow(AppPreferences())
    val prefs: StateFlow<AppPreferences> = _prefs.asStateFlow()

    private val _connection = MutableStateFlow(ConnectionState.UNPAIRED)
    val connection: StateFlow<ConnectionState> = _connection.asStateFlow()

    private val _latencyMs = MutableStateFlow<Long?>(null)
    val latencyMs: StateFlow<Long?> = _latencyMs.asStateFlow()

    private val _appState = MutableStateFlow(AppStateSnapshot())
    val appState: StateFlow<AppStateSnapshot> = _appState.asStateFlow()

    private val _sessions = MutableStateFlow<List<SessionSummary>>(emptyList())
    val sessions: StateFlow<List<SessionSummary>> = _sessions.asStateFlow()

    private val _sessionsLoaded = MutableStateFlow(false)
    val sessionsLoaded: StateFlow<Boolean> = _sessionsLoaded.asStateFlow()

    private val _detail = MutableStateFlow<SessionDetail?>(null)
    val detail: StateFlow<SessionDetail?> = _detail.asStateFlow()

    private val _detailLoading = MutableStateFlow(false)
    val detailLoading: StateFlow<Boolean> = _detailLoading.asStateFlow()

    private val _models = MutableStateFlow<Map<String, AgentModelsCatalog>>(emptyMap())
    val models: StateFlow<Map<String, AgentModelsCatalog>> = _models.asStateFlow()

    private val _folders = MutableStateFlow<FolderListing?>(null)
    val folders: StateFlow<FolderListing?> = _folders.asStateFlow()

    private val _workspaces = MutableStateFlow<WorkspaceCatalog?>(null)
    val workspaces: StateFlow<WorkspaceCatalog?> = _workspaces.asStateFlow()

    private val _permissions = MutableStateFlow(PermissionSnapshot())
    val permissions: StateFlow<PermissionSnapshot> = _permissions.asStateFlow()

    private val _pcVoiceStatus = MutableStateFlow(PcVoiceStatus())
    val pcVoiceStatus: StateFlow<PcVoiceStatus> = _pcVoiceStatus.asStateFlow()

    private val _pairingBusy = MutableStateFlow(false)
    val pairingBusy: StateFlow<Boolean> = _pairingBusy.asStateFlow()

    private val _pairingError = MutableStateFlow<String?>(null)
    val pairingError: StateFlow<String?> = _pairingError.asStateFlow()

    private val _busyAction = MutableStateFlow(false)
    val busyAction: StateFlow<Boolean> = _busyAction.asStateFlow()

    private val _refreshingSessions = MutableStateFlow(false)
    val refreshingSessions: StateFlow<Boolean> = _refreshingSessions.asStateFlow()

    private val _refreshingLimits = MutableStateFlow(false)
    val refreshingLimits: StateFlow<Boolean> = _refreshingLimits.asStateFlow()

    private val _refreshingDetail = MutableStateFlow(false)
    val refreshingDetail: StateFlow<Boolean> = _refreshingDetail.asStateFlow()

    private val outboxStore = PromptOutboxStore(File(app.filesDir, "orca_prompt_outbox.json"))
    private val _outbox = MutableStateFlow<List<OutboxEntry>>(outboxStore.snapshot())
    val outbox: StateFlow<List<OutboxEntry>> = _outbox.asStateFlow()

    private val _toast = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val toast: SharedFlow<String> = _toast

    private val _pendingChatOpen = MutableStateFlow<String?>(null)
    val pendingChatOpen: StateFlow<String?> = _pendingChatOpen.asStateFlow()

    private val _continueDraft = MutableStateFlow<Triple<String, String?, String?>?>(null) // (prompt, workspace, agent)
    val continueDraft: StateFlow<Triple<String, String?, String?>?> = _continueDraft.asStateFlow()

    private var refreshAllJob: Job? = null
    private var refreshSessionsJob: Job? = null
    private var detailJob: Job? = null
    private var detailJobId: String? = null
    private var flushOutboxJob: Job? = null

    private val visualCache = object : LinkedHashMap<String, VisualDocument>(24, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, VisualDocument>?): Boolean = size > 24
    }
    private val imageCache = object : LinkedHashMap<String, ChatImageData>(48, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<String, ChatImageData>?): Boolean = size > 48
    }

    init {
        refreshPermissions()
        viewModelScope.launch {
            prefsRepo.preferences.collectLatest { p ->
                val wasLoaded = _prefsLoaded.value
                _prefs.value = p
                _prefsLoaded.value = true
                val hasToken = !prefsRepo.loadToken().isNullOrBlank()
                if (!hasToken || p.pcHosts.isEmpty()) {
                    _connection.value = ConnectionState.UNPAIRED
                    OrcaMonitorService.stop(app)
                    OrcaAlertDispatcher.cancelPeriodic(app)
                } else if (!wasLoaded || _connection.value == ConnectionState.UNPAIRED) {
                    _connection.value = ConnectionState.CONNECTING
                    refreshAll(force = false)
                    syncBackgroundMonitoring(p)
                } else {
                    syncBackgroundMonitoring(p)
                }
            }
        }
    }

    fun isPaired(): Boolean = !prefsRepo.loadToken().isNullOrBlank() && _prefs.value.pcHosts.isNotEmpty()

    fun queueOpenChat(id: String) {
        _pendingChatOpen.value = id
    }

    fun consumePendingChatOpen(): String? {
        val v = _pendingChatOpen.value
        _pendingChatOpen.value = null
        return v
    }

    fun setContinueArchiveDraft(prompt: String, workspace: String?, agent: String?) {
        _continueDraft.value = Triple(prompt, workspace, agent)
    }

    fun consumeContinueDraft(): Triple<String, String?, String?>? {
        val v = _continueDraft.value
        _continueDraft.value = null
        return v
    }

    fun refreshPermissions() {
        val notif = if (Build.VERSION.SDK_INT >= 33) {
            ContextCompat.checkSelfPermission(app, Manifest.permission.POST_NOTIFICATIONS) == PackageManager.PERMISSION_GRANTED
        } else true
        val cam = ContextCompat.checkSelfPermission(app, Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED
        val mic = ContextCompat.checkSelfPermission(app, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        val pm = app.getSystemService(PowerManager::class.java)
        val battery = pm?.isIgnoringBatteryOptimizations(app.packageName) ?: true
        _permissions.value = PermissionSnapshot(notifications = notif, camera = cam, microphone = mic, batteryUnrestricted = battery)
    }

    fun syncBackgroundMonitoring(p: AppPreferences = _prefs.value) {
        if (p.notificationsEnabled && p.backgroundMonitorEnabled && isPaired()) {
            OrcaAlertDispatcher.schedulePeriodic(app)
            // Never show the ongoing foreground notification while the app is open on screen.
            if (app.isForeground) OrcaMonitorService.stop(app)
        } else {
            OrcaMonitorService.stop(app)
            OrcaAlertDispatcher.cancelPeriodic(app)
        }
    }

    /**
     * Called when the user leaves the app (`onStop`).
     * Starts the temporary active-work watcher ONLY if agents are actively working right now;
     * otherwise keeps zero persistent notification and relies on the silent periodic checker.
     */
    fun onAppBackgrounded() {
        val p = _prefs.value
        if (!isPaired() || !p.notificationsEnabled || !p.backgroundMonitorEnabled) {
            OrcaMonitorService.stop(app)
            OrcaAlertDispatcher.cancelPeriodic(app)
            return
        }
        OrcaAlertDispatcher.schedulePeriodic(app)
        val sessions = _sessions.value
        val activeWorking = OrcaAlertDispatcher.processAndNotify(
            context = app,
            state = _appState.value,
            sessions = sessions,
            allowAlerts = false,
        )
        if (activeWorking.isNotEmpty()) {
            OrcaMonitorService.startForActiveWork(app, activeWorking.size)
        } else {
            OrcaMonitorService.stop(app)
        }
    }

    fun stopMonitorForExit() {
        OrcaMonitorService.stop(app)
        OrcaAlertDispatcher.cancelPeriodic(app)
    }

    // ---- Preferences ----
    fun setLanguage(lang: AppLanguage) = viewModelScope.launch { prefsRepo.setLanguage(lang) }
    fun setAppearance(mode: AppearanceMode) = viewModelScope.launch { prefsRepo.setAppearance(mode) }
    fun setNotifications(enabled: Boolean) = viewModelScope.launch { prefsRepo.setNotificationsEnabled(enabled) }
    fun setBackgroundMonitor(enabled: Boolean) = viewModelScope.launch { prefsRepo.setBackgroundMonitorEnabled(enabled) }
    fun setDiagnosticRange(range: DiagnosticTimeRange) = viewModelScope.launch { prefsRepo.setDiagnosticTimeRange(range.name) }
    fun setVoicePrimary(engine: VoiceEngine) = viewModelScope.launch { prefsRepo.setVoicePrimary(engine) }
    fun setVoiceAutoFallback(enabled: Boolean) = viewModelScope.launch { prefsRepo.setVoiceAutoFallback(enabled) }
    fun setVoiceLanguage(lang: VoiceLanguage) = viewModelScope.launch { prefsRepo.setVoiceLanguage(lang) }

    fun refreshVoiceStatus() = viewModelScope.launch {
        if (!isPaired()) {
            _pcVoiceStatus.value = PcVoiceStatus()
            return@launch
        }
        callPc { h, pref, port, tok -> remote.getVoiceStatus(h, pref, port, tok) }
            .onSuccess { _pcVoiceStatus.value = it }
            .onFailure { _pcVoiceStatus.value = PcVoiceStatus(available = false, checked = true) }
    }

    suspend fun transcribeAudioOnPc(
        audioBytes: ByteArray,
        ext: String = "m4a",
        language: String? = null,
    ): Result<PcTranscribeResult> {
        val result = callPc { h, pref, port, tok ->
            remote.transcribeAudio(h, pref, port, tok, audioBytes, ext, language)
        }
        result.onFailure { err ->
            if (err is RemoteApiException && err.code == "PC_STT_UNAVAILABLE") {
                _pcVoiceStatus.value = PcVoiceStatus(available = false, checked = true)
            }
        }
        return result
    }

    fun clearPairingError() {
        _pairingError.value = null
    }

    fun pairWithPc(hosts: List<String>, port: Int, code: String, onSuccess: () -> Unit) {
        if (_pairingBusy.value) return
        _pairingBusy.value = true
        _pairingError.value = null
        viewModelScope.launch {
            val outcome = withContext(Dispatchers.IO) {
                runCatching { remote.pair(hosts, port, code) }
            }
            _pairingBusy.value = false
            outcome.onSuccess { res ->
                prefsRepo.savePcConnection(res.pcName, res.port, res.hosts, res.activeHost, res.token)
                updateRouteState()
                refreshAll(force = true)
                onSuccess()
            }.onFailure { err ->
                _pairingError.value = when (err) {
                    is RemoteForbiddenNetworkException -> "PUBLIC_IP"
                    is RemoteApiException -> err.code
                    else -> "UNREACHABLE"
                }
            }
        }
    }

    fun disconnectPc() = viewModelScope.launch {
        val p = _prefs.value
        val token = prefsRepo.loadToken()
        if (!token.isNullOrBlank() && p.pcHosts.isNotEmpty()) {
            withContext(Dispatchers.IO) {
                runCatching { remote.unpair(p.pcHosts, p.lastWorkingHost, p.pcPort, token) }
            }
        }
        OrcaMonitorService.stop(app)
        OrcaAlertDispatcher.cancelPeriodic(app)
        prefsRepo.clearPcConnection()
        _outbox.value = outboxStore.clear()
        _sessions.value = emptyList()
        _detail.value = null
        _appState.value = AppStateSnapshot()
        _pcVoiceStatus.value = PcVoiceStatus()
        _connection.value = ConnectionState.UNPAIRED
    }

    private fun updateRouteState() {
        val route = remote.lastRoute
        if (route != null) {
            _latencyMs.value = route.latencyMs
            _connection.value = if (route.isTailscale) ConnectionState.CONNECTED_TAILSCALE else ConnectionState.CONNECTED_WIFI
            if (route.host != _prefs.value.lastWorkingHost) {
                viewModelScope.launch { prefsRepo.saveLastWorkingHost(route.host) }
            }
            if (_outbox.value.isNotEmpty() && flushOutboxJob?.isActive != true) {
                flushOutbox()
            }
        }
    }

    private suspend fun <T> callPc(block: (List<String>, String, Int, String) -> T): Result<T> {
        val p = _prefs.value
        val token = prefsRepo.loadToken()
        if (token.isNullOrBlank() || p.pcHosts.isEmpty()) {
            _connection.value = ConnectionState.UNPAIRED
            return Result.failure(RemoteUnauthorizedException())
        }
        return withContext(Dispatchers.IO) {
            runCatching { block(p.pcHosts, p.lastWorkingHost, p.pcPort, token) }
        }.onSuccess {
            updateRouteState()
        }.onFailure { err ->
            when (err) {
                is RemoteUnauthorizedException -> _connection.value = ConnectionState.UNAUTHORIZED
                is RemoteApiException -> updateRouteState()
                else -> _connection.value = ConnectionState.OFFLINE
            }
        }
    }

    fun refreshAll(force: Boolean = false) {
        if (!isPaired()) return
        if (!force && refreshAllJob?.isActive == true) return
        refreshAllJob = viewModelScope.launch {
            val stateRes = callPc { h, pref, port, tok -> remote.getAppState(h, pref, port, tok, force) }
            val state = stateRes.getOrNull() ?: return@launch
            _appState.value = state
            syncCleanHosts(state.mobileHosts)

            val sessRes = callPc { h, pref, port, tok -> remote.getSessions(h, pref, port, tok, force) }
            sessRes.onSuccess {
                _sessions.value = it
                _sessionsLoaded.value = true
            }
            if (force || !_pcVoiceStatus.value.checked) {
                callPc { h, pref, port, tok -> remote.getVoiceStatus(h, pref, port, tok) }
                    .onSuccess { _pcVoiceStatus.value = it }
            }
        }
    }

    private fun syncCleanHosts(reported: List<String>) {
        val clean = reported.map(String::trim).filter(String::isNotEmpty).distinct()
        if (clean.isEmpty()) return
        val cur = _prefs.value.pcHosts
        val active = remote.lastRoute?.host.orEmpty()
        // Keep current active host included so we never drop the host that just answered us
        val merged = if (active.isNotBlank() && active !in clean) listOf(active) + clean else clean
        if (merged != cur) {
            viewModelScope.launch { prefsRepo.updatePcHosts(merged, active.ifBlank { null }) }
        }
    }

    fun refreshSessionsOnly(force: Boolean = false) {
        if (!isPaired()) return
        if (!force && (refreshSessionsJob?.isActive == true || refreshAllJob?.isActive == true)) return
        refreshSessionsJob = viewModelScope.launch {
            callPc { h, pref, port, tok -> remote.getSessions(h, pref, port, tok, force) }
                .onSuccess {
                    _sessions.value = it
                    _sessionsLoaded.value = true
                }
        }
    }

    fun manualRefreshSessions() {
        if (!isPaired() || _refreshingSessions.value) return
        viewModelScope.launch {
            _refreshingSessions.value = true
            val started = System.currentTimeMillis()
            try {
                val stateRes = callPc { h, pref, port, tok -> remote.getAppState(h, pref, port, tok, true) }
                stateRes.onSuccess { state ->
                    _appState.value = state
                    syncCleanHosts(state.mobileHosts)
                }
                callPc { h, pref, port, tok -> remote.getSessions(h, pref, port, tok, true) }
                    .onSuccess {
                        _sessions.value = it
                        _sessionsLoaded.value = true
                    }
            } finally {
                val elapsed = System.currentTimeMillis() - started
                if (elapsed < 450L) delay(450L - elapsed)
                _refreshingSessions.value = false
            }
        }
    }

    fun manualRefreshLimits() {
        if (!isPaired() || _refreshingLimits.value) return
        viewModelScope.launch {
            _refreshingLimits.value = true
            val started = System.currentTimeMillis()
            try {
                val stateRes = callPc { h, pref, port, tok -> remote.getAppState(h, pref, port, tok, true) }
                stateRes.onSuccess { state ->
                    _appState.value = state
                    syncCleanHosts(state.mobileHosts)
                }
                callPc { h, pref, port, tok -> remote.getSessions(h, pref, port, tok, false) }
                    .onSuccess {
                        _sessions.value = it
                        _sessionsLoaded.value = true
                    }
            } finally {
                val elapsed = System.currentTimeMillis() - started
                if (elapsed < 450L) delay(450L - elapsed)
                _refreshingLimits.value = false
            }
        }
    }

    fun manualRefreshDetail(id: String) {
        if (!isPaired() || _refreshingDetail.value) return
        viewModelScope.launch {
            _refreshingDetail.value = true
            val started = System.currentTimeMillis()
            try {
                callPc { h, pref, port, tok -> remote.getSessionDetail(h, pref, port, tok, id) }
                    .onSuccess {
                        _detail.value = it
                        _detailLoading.value = false
                    }
            } finally {
                val elapsed = System.currentTimeMillis() - started
                if (elapsed < 450L) delay(450L - elapsed)
                _refreshingDetail.value = false
            }
        }
    }

    fun loadSessionDetail(id: String, showSpinner: Boolean = false) {
        if (!showSpinner && detailJob?.isActive == true && detailJobId == id) return
        if (showSpinner && _detail.value?.id != id) {
            _detail.value = null
            _detailLoading.value = true
        }
        detailJobId = id
        detailJob = viewModelScope.launch {
            callPc { h, pref, port, tok -> remote.getSessionDetail(h, pref, port, tok, id) }
                .onSuccess {
                    _detail.value = it
                    _detailLoading.value = false
                }
                .onFailure {
                    _detailLoading.value = false
                }
        }
    }

    suspend fun loadVisual(
        kind: String,
        sessionId: String?,
        file: String?,
        src: String?,
        theme: String,
        visualId: String,
    ): Result<VisualDocument> {
        val key = "$kind|${sessionId.orEmpty()}|${file.orEmpty()}|${src.orEmpty()}|$theme"
        synchronized(visualCache) { visualCache[key] }?.let { return Result.success(it) }
        val res = callPc { h, pref, port, tok ->
            remote.readVisual(h, pref, port, tok, kind, sessionId, file, src, theme, visualId)
        }
        res.onSuccess { doc ->
            if (doc.html.isNotBlank()) synchronized(visualCache) { visualCache[key] = doc }
        }
        return res
    }

    suspend fun loadChatImage(
        sessionId: String?,
        src: String,
        workspacePath: String?,
    ): Result<ChatImageData> {
        val key = "${sessionId.orEmpty()}|${workspacePath.orEmpty()}|$src"
        synchronized(imageCache) { imageCache[key] }?.let { return Result.success(it) }
        val res = callPc { h, pref, port, tok ->
            remote.readChatImage(h, pref, port, tok, sessionId, src, workspacePath)
        }
        res.onSuccess { data ->
            if (data.dataUrl.isNotBlank()) synchronized(imageCache) { imageCache[key] = data }
        }
        return res
    }

    private val fileCacheMeta = mutableMapOf<String, DownloadedChatFile>()

    suspend fun loadChatFile(
        sessionId: String?,
        src: String,
        workspacePath: String?,
    ): Result<DownloadedChatFile> {
        val key = "${sessionId.orEmpty()}|${workspacePath.orEmpty()}|$src"
        synchronized(fileCacheMeta) { fileCacheMeta[key] }?.let { cached ->
            if (cached.file.isFile && cached.file.length() > 0L) return Result.success(cached)
        }
        val cacheDir = File(app.cacheDir, "media_cache").apply { mkdirs() }
        val cleanPath = src.substringBefore('?').substringBefore('#')
        val ext = cleanPath.substringAfterLast('.', "").lowercase()
            .takeIf { it.length in 1..6 && it.all(Char::isLetterOrDigit) }
            .orEmpty()
        val digest = MessageDigest.getInstance("SHA-256")
            .digest(key.toByteArray(Charsets.UTF_8))
            .take(12)
            .joinToString("") { "%02x".format(it) }
        val destFile = File(cacheDir, if (ext.isNotEmpty()) "$digest.$ext" else digest)
        val res = callPc { h, pref, port, tok ->
            remote.downloadChatFile(h, pref, port, tok, sessionId, src, workspacePath, destFile)
        }
        res.onSuccess { item ->
            synchronized(fileCacheMeta) { fileCacheMeta[key] = item }
        }
        return res
    }

    fun clearDetail() {
        _detail.value = null
    }

    fun ensureModels(agent: String, force: Boolean = false) = viewModelScope.launch {
        if (!force && _models.value.containsKey(agent)) return@launch
        callPc { h, pref, port, tok -> remote.getAgentModels(h, pref, port, tok, agent, force) }
            .onSuccess { cat -> _models.value = _models.value + (agent to cat) }
    }

    fun browseFolders(path: String? = null) = viewModelScope.launch {
        callPc { h, pref, port, tok -> remote.listFolders(h, pref, port, tok, path) }
            .onSuccess { _folders.value = it }
    }

    fun loadWorkspaces(force: Boolean = false) = viewModelScope.launch {
        callPc { h, pref, port, tok -> remote.getWorkspaces(h, pref, port, tok, force) }
            .onSuccess { _workspaces.value = it }
    }

    fun setWorkspaceSources(mode: String, agents: List<String>) {
        _workspaces.value = _workspaces.value?.copy(sourceMode = mode, sourceAgents = agents)
        viewModelScope.launch {
            callPc { h, pref, port, tok -> remote.setWorkspaceSources(h, pref, port, tok, mode, agents) }
                .onSuccess { _workspaces.value = it }
                .onFailure { emitError(it) }
        }
    }

    fun hideWorkspace(path: String) = viewModelScope.launch {
        callPc { h, pref, port, tok -> remote.hideWorkspace(h, pref, port, tok, path) }
            .onSuccess {
                _workspaces.value = it
                _toast.tryEmit(app.getString(R.string.ws_hidden_toast))
            }
            .onFailure { emitError(it) }
    }

    fun unhideWorkspace(path: String) = viewModelScope.launch {
        callPc { h, pref, port, tok -> remote.unhideWorkspace(h, pref, port, tok, path) }
            .onSuccess {
                _workspaces.value = it
                _toast.tryEmit(app.getString(R.string.ws_restored_toast))
            }
            .onFailure { emitError(it) }
    }

    fun clearHiddenWorkspaces() = viewModelScope.launch {
        callPc { h, pref, port, tok -> remote.clearHiddenWorkspaces(h, pref, port, tok) }
            .onSuccess {
                _workspaces.value = it
                _toast.tryEmit(app.getString(R.string.ws_restored_toast))
            }
            .onFailure { emitError(it) }
    }

    suspend fun uploadAttachment(name: String, bytes: ByteArray): Result<UploadedAttachment> =
        callPc { h, pref, port, tok -> remote.uploadAttachment(h, pref, port, tok, name, bytes) }

    suspend fun loadSessionFiles(id: String): Result<SessionFilesResult> =
        callPc { h, pref, port, tok -> remote.getSessionFiles(h, pref, port, tok, id) }

    suspend fun readSessionFile(id: String, path: String): Result<SessionFilePreview> =
        callPc { h, pref, port, tok -> remote.readSessionFile(h, pref, port, tok, id, path) }

    fun flushOutbox() {
        if (!isPaired() || _outbox.value.isEmpty() || flushOutboxJob?.isActive == true) return
        flushOutboxJob = viewModelScope.launch {
            var sentAny = false
            val snapshot = outboxStore.snapshot()
            for (entry in snapshot) {
                val res = callPc { h, pref, port, tok ->
                    if (entry.isRoom) {
                        remote.sendRoomMessage(
                            h, pref, port, tok,
                            roomId = entry.chatId,
                            text = entry.text,
                            targetAgents = entry.targets,
                            attachments = entry.attachments,
                            clientMessageId = entry.id,
                        )
                    } else {
                        remote.sendMessage(
                            h, pref, port, tok,
                            id = entry.chatId,
                            text = entry.text,
                            agent = entry.agent,
                            model = entry.model,
                            effort = entry.effort,
                            attachments = entry.attachments,
                            clientMessageId = entry.id,
                        )
                    }
                }
                if (res.isSuccess) {
                    _outbox.value = outboxStore.remove(entry.id)
                    sentAny = true
                    if (_detail.value?.id == entry.chatId) {
                        loadSessionDetail(entry.chatId)
                    }
                } else {
                    val err = res.exceptionOrNull()
                    if (err != null && !PromptOutboxStore.isTransientNetworkError(err)) {
                        _outbox.value = outboxStore.remove(entry.id)
                        emitError(err)
                    } else {
                        break
                    }
                }
            }
            if (sentAny) {
                refreshSessionsOnly(false)
                _toast.tryEmit(app.getString(R.string.outbox_sent_toast))
            }
        }
    }

    fun retryOutboxEntry(entryId: String) {
        if (_outbox.value.any { it.id == entryId }) {
            flushOutbox()
        }
    }

    fun cancelOutboxEntry(entryId: String) {
        _outbox.value = outboxStore.remove(entryId)
    }

    private fun newClientOperationId(): String =
        "${System.currentTimeMillis()}-${UUID.randomUUID().toString().replace("-", "")}"

    fun launchNewSession(
        agent: String, workspace: String?, prompt: String, model: String?, effort: String?,
        attachments: List<String> = emptyList(),
        onOpened: (String) -> Unit,
    ) = runAction {
        val msgId = newClientOperationId()
        callPc { h, pref, port, tok -> remote.launchSession(h, pref, port, tok, agent, workspace, prompt, model, effort, attachments, msgId) }
            .onSuccess { id ->
                refreshSessionsOnly(true)
                onOpened(id)
            }
            .onFailure { emitError(it) }
    }

    fun createNewRoom(
        participants: List<Triple<String, String?, Pair<String?, String>>>,
        workspace: String?, prompt: String, mode: String, autoExecute: Boolean,
        attachments: List<String> = emptyList(),
        onOpened: (String) -> Unit,
    ) = runAction {
        val msgId = newClientOperationId()
        callPc { h, pref, port, tok -> remote.createRoom(h, pref, port, tok, participants, workspace, prompt, mode, autoExecute, attachments, msgId) }
            .onSuccess { id ->
                refreshSessionsOnly(true)
                onOpened(id)
            }
            .onFailure { emitError(it) }
    }

    fun sendSingleMessage(
        id: String, text: String, agent: String? = null, model: String? = null, effort: String? = null,
        attachments: List<String> = emptyList(),
        onSent: () -> Unit = {},
    ) = runAction {
        val msgId = newClientOperationId()
        callPc { h, pref, port, tok -> remote.sendMessage(h, pref, port, tok, id, text, agent, model, effort, attachments, msgId) }
            .onSuccess {
                onSent()
                loadSessionDetail(id)
                refreshSessionsOnly(false)
            }
            .onFailure { err ->
                if (PromptOutboxStore.isTransientNetworkError(err)) {
                    _outbox.value = outboxStore.enqueue(
                        OutboxEntry(
                            id = msgId,
                            chatId = id,
                            isRoom = false,
                            text = text,
                            agent = agent,
                            model = model,
                            effort = effort,
                            attachments = attachments,
                        ),
                    )
                    onSent()
                    _toast.tryEmit(app.getString(R.string.outbox_queued_toast))
                } else {
                    emitError(err)
                }
            }
    }

    fun sendRoomMessage(
        roomId: String, text: String, targets: List<String>? = null,
        attachments: List<String> = emptyList(),
        onSent: () -> Unit = {},
    ) = runAction {
        val msgId = newClientOperationId()
        callPc { h, pref, port, tok -> remote.sendRoomMessage(h, pref, port, tok, roomId, text, targets, attachments, msgId) }
            .onSuccess {
                onSent()
                loadSessionDetail(roomId)
                refreshSessionsOnly(false)
            }
            .onFailure { err ->
                if (PromptOutboxStore.isTransientNetworkError(err)) {
                    _outbox.value = outboxStore.enqueue(
                        OutboxEntry(
                            id = msgId,
                            chatId = roomId,
                            isRoom = true,
                            text = text,
                            targets = targets,
                            attachments = attachments,
                        ),
                    )
                    onSent()
                    _toast.tryEmit(app.getString(R.string.outbox_queued_toast))
                } else {
                    emitError(err)
                }
            }
    }

    fun stopChat(id: String) = runAction {
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "cancel_chat", JSONObject().put("id", id)) }
            .onSuccess {
                loadSessionDetail(id)
                refreshSessionsOnly(false)
            }
            .onFailure { emitError(it) }
    }

    fun renameChat(id: String, newTitle: String) = runAction {
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "rename_chat", JSONObject().put("id", id).put("title", newTitle)) }
            .onSuccess {
                loadSessionDetail(id)
                refreshSessionsOnly(true)
            }
            .onFailure { emitError(it) }
    }

    fun deleteRoom(roomId: String, onDeleted: () -> Unit) = runAction {
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "delete_room", JSONObject().put("roomId", roomId)) }
            .onSuccess {
                _detail.value = null
                refreshSessionsOnly(true)
                onDeleted()
            }
            .onFailure { emitError(it) }
    }

    fun roomAction(roomId: String, cmd: String) = runAction {
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, cmd, JSONObject().put("roomId", roomId)) }
            .onSuccess {
                loadSessionDetail(roomId)
                refreshSessionsOnly(false)
            }
            .onFailure { emitError(it) }
    }

    fun roomDoIdeas(roomId: String, messageId: String, picks: List<Int>) = runAction {
        val args = JSONObject().put("roomId", roomId).put("messageId", messageId).put("picks", JSONArray(picks))
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "room_do_ideas", args) }
            .onSuccess {
                loadSessionDetail(roomId)
                refreshSessionsOnly(false)
            }
            .onFailure { emitError(it) }
    }

    fun setRoomMode(roomId: String, mode: String?, autoExecute: Boolean?) = runAction {
        val args = JSONObject().put("roomId", roomId).apply {
            if (mode != null) put("mode", mode)
            if (autoExecute != null) put("autoExecute", autoExecute)
        }
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "set_room_mode", args) }
            .onSuccess { loadSessionDetail(roomId) }
            .onFailure { emitError(it) }
    }

    fun setRoomChain(roomId: String, enabled: Boolean, deputies: List<String>) = runAction {
        val args = JSONObject().put("roomId", roomId).put("enabled", enabled).put("deputies", JSONArray(deputies))
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "set_room_chain", args) }
            .onSuccess { loadSessionDetail(roomId) }
            .onFailure { emitError(it) }
    }

    fun updateRoomParticipant(
        roomId: String, action: String, agent: String,
        model: String? = null, effort: String? = null, active: Boolean? = null, role: String? = null,
    ) = runAction {
        val args = JSONObject().put("roomId", roomId).put("action", action).put("agent", agent).apply {
            if (model != null) put("model", model)
            if (effort != null) put("effort", effort)
            if (active != null) put("active", active)
            if (role != null) put("role", role)
        }
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "update_room_participant", args) }
            .onSuccess { loadSessionDetail(roomId) }
            .onFailure { emitError(it) }
    }

    fun promoteToRoom(orcaId: String, agent: String, model: String?, effort: String?, onPromoted: (String) -> Unit) = runAction {
        val args = JSONObject().put("orcaId", orcaId).put("agent", agent).apply {
            if (!model.isNullOrBlank()) put("model", model)
            if (!effort.isNullOrBlank()) put("effort", effort)
        }
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "promote_to_room", args) }
            .onSuccess { res ->
                val newId = res.optJSONObject("result")?.optString("id").orEmpty()
                refreshSessionsOnly(true)
                if (newId.isNotBlank()) onPromoted(newId)
            }
            .onFailure { emitError(it) }
    }

    fun togglePinSession(id: String) {
        if (id.isBlank()) return
        val current = _sessions.value.firstOrNull { it.id == id }?.pinned ?: false
        val next = !current
        _sessions.value = _sessions.value
            .map { if (it.id == id) it.copy(pinned = next) else it }
            .sortedWith(compareByDescending<SessionSummary> { it.pinned }.thenByDescending { it.updatedAt })
        viewModelScope.launch {
            callPc { h, pref, port, tok ->
                remote.invokeRaw(
                    h, pref, port, tok,
                    "set_session_pinned",
                    JSONObject().put("id", id).put("pinned", next),
                )
            }.onSuccess {
                refreshSessionsOnly(false)
            }.onFailure { err ->
                refreshSessionsOnly(false)
                emitError(err)
            }
        }
    }

    fun respondApproval(chatId: String, sessionId: String, itemId: String, revision: Long, optionId: String) = runAction {
        val args = JSONObject()
            .put("sessionId", sessionId)
            .put("itemId", itemId)
            .put("revision", revision)
            .put("optionId", optionId)
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "respond_approval", args) }
            .onSuccess {
                loadSessionDetail(chatId)
                refreshAll(false)
            }
            .onFailure { emitError(it) }
    }

    fun respondQuestion(chatId: String, sessionId: String, itemId: String, revision: Long, answers: JSONArray) = runAction {
        val args = JSONObject()
            .put("sessionId", sessionId)
            .put("itemId", itemId)
            .put("revision", revision)
            .put("answers", answers)
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "respond_question", args) }
            .onSuccess {
                loadSessionDetail(chatId)
                refreshAll(false)
            }
            .onFailure { emitError(it) }
    }

    fun cancelQueuedMessage(chatId: String, msgId: String) = runAction {
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "cancel_queued_message", JSONObject().put("id", chatId).put("msgId", msgId)) }
            .onSuccess { loadSessionDetail(chatId) }
            .onFailure { emitError(it) }
    }

    fun sendQueuedNow(chatId: String, msgId: String) = runAction {
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "send_queued_now", JSONObject().put("id", chatId).put("msgId", msgId)) }
            .onSuccess { loadSessionDetail(chatId) }
            .onFailure { emitError(it) }
    }

    fun saveAutoContinue(
        chatId: String, mode: String, backupAgent: String?, backupModel: String?,
        backupEffort: String?, prompt: String, keepAwake: Boolean, maxRounds: Int,
    ) = runAction {
        val input = JSONObject()
            .put("id", chatId)
            .put("enabled", true)
            .put("mode", mode)
            .put("prompt", prompt)
            .put("keepAwake", keepAwake)
            .put("maxRounds", maxRounds)
            .apply {
                if (!backupAgent.isNullOrBlank()) put("backupAgent", backupAgent)
                if (!backupModel.isNullOrBlank()) put("backupModel", backupModel)
                if (!backupEffort.isNullOrBlank()) put("backupEffort", backupEffort)
            }
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "save_auto_continue", JSONObject().put("input", input)) }
            .onSuccess {
                loadSessionDetail(chatId)
                refreshAll(false)
            }
            .onFailure { emitError(it) }
    }

    fun clearAutoContinue(chatId: String) = runAction {
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "clear_auto_continue", JSONObject().put("id", chatId)) }
            .onSuccess {
                loadSessionDetail(chatId)
                refreshAll(false)
            }
            .onFailure { emitError(it) }
    }

    fun startOrca(mode: String) = runAction {
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "start_orca", JSONObject().put("mode", mode), timeoutMs = 35_000) }
            .onSuccess { refreshAll(true) }
            .onFailure { emitError(it) }
    }

    fun stopOrca() = runAction {
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "stop_orca", JSONObject(), timeoutMs = 20_000) }
            .onSuccess { refreshAll(true) }
            .onFailure { emitError(it) }
    }

    fun repairAndOptimizeOrca(repairPaths: Boolean, applyLowRam: Boolean) = runAction {
        val args = JSONObject().put("repairPaths", repairPaths).put("applyLowRam", applyLowRam)
        callPc { h, pref, port, tok -> remote.invokeRaw(h, pref, port, tok, "repair_and_optimize_orca", args, timeoutMs = 35_000) }
            .onSuccess { refreshAll(true) }
            .onFailure { emitError(it) }
    }

    // ---- Diagnostics Center ----
    fun refreshDiagnosticConnection() = DiagnosticCenter.refreshConnection(app)
    fun connectDiagnosticGitHub() = DiagnosticCenter.connectGitHub(app)
    fun cancelDiagnosticGitHub() = DiagnosticCenter.cancelGitHub()
    fun disconnectDiagnosticGitHub() = viewModelScope.launch { DiagnosticCenter.disconnect(app) }
    fun sendDiagnosticReport() = viewModelScope.launch {
        val range = runCatching { DiagnosticTimeRange.valueOf(_prefs.value.diagnosticTimeRange) }.getOrDefault(DiagnosticTimeRange.LAST_7_DAYS)
        DiagnosticCenter.send(app, diagnosticConfig(), range)
    }
    fun retryDiagnosticReports() = viewModelScope.launch { DiagnosticCenter.retryPending(app) }

    fun diagnosticConfig(): Map<String, String> = reportConfig(_prefs.value) + mapOf(
        "connectionState" to _connection.value.name,
        "desktopVersion" to _appState.value.desktopVersion,
    )

    fun showToast(msg: String) {
        _toast.tryEmit(msg)
    }

    private fun emitError(err: Throwable) {
        val raw = when (err) {
            is RemoteUnauthorizedException -> "UNAUTHORIZED"
            is RemoteApiException -> err.code
            else -> err.message ?: "ERROR"
        }
        val lower = raw.lowercase()
        val msg = when {
            raw == "UNAUTHORIZED" -> app.getString(R.string.connect_err_unauthorized)
            lower.contains("orca_not_running") -> app.getString(R.string.err_orca_down)
            lower.contains("orca_timeout") -> app.getString(R.string.err_orca_timeout)
            lower.contains("unreachable") || lower.contains("failed to connect") || lower.contains("timeout") ->
                app.getString(R.string.status_offline)
            lower.contains("journal") && lower.contains("closed") -> app.getString(R.string.err_chat_reloading)
            lower.contains("codex_desktop_busy") || lower.contains("codex_chat_busy") || lower.contains("codex_thread_locked") || lower.contains("room_busy") ->
                app.getString(R.string.err_agent_busy)
            lower.contains("does not support effort") -> app.getString(R.string.err_effort_unsupported)
            lower.contains("usage limit") || lower.contains("rate limit") || lower.contains("quota") ->
                app.getString(R.string.err_limit_reached)
            lower.contains("claude_signin_required") -> app.getString(R.string.err_claude_signin)
            lower.contains("orca_prompt_desktop_only") || lower.contains("only a person using orca") ->
                app.getString(R.string.err_prompt_desktop_only)
            err is RemoteApiException && raw.isNotBlank() && raw != "ERROR" && !raw.startsWith("HTTP_") ->
                "${app.getString(R.string.err_action_failed)} (${raw.take(90)})"
            else -> app.getString(R.string.err_action_failed)
        }
        _toast.tryEmit(msg)
    }

    private fun runAction(block: suspend () -> Unit) {
        viewModelScope.launch {
            _busyAction.value = true
            try { block() } finally { _busyAction.value = false }
        }
    }
}

internal fun reportConfig(preferences: AppPreferences): Map<String, String> = mapOf(
    "language" to preferences.language.name,
    "appearance" to preferences.appearance.name,
    "notifications" to preferences.notificationsEnabled.toString(),
    "backgroundMonitor" to preferences.backgroundMonitorEnabled.toString(),
    "hostCount" to preferences.pcHosts.size.toString(),
    "voicePrimary" to preferences.voicePrimary.name,
    "voiceAutoFallback" to preferences.voiceAutoFallback.toString(),
    "voiceLanguage" to preferences.voiceLanguage.name,
)
