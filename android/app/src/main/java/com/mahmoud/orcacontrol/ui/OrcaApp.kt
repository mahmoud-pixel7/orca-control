package com.mahmoud.orcacontrol.ui

import androidx.activity.compose.BackHandler
import androidx.activity.compose.LocalActivity
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.Chat
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.ConnectionState
import com.mahmoud.orcacontrol.service.OrcaMonitorService
import com.mahmoud.orcacontrol.ui.components.OrcaAlertPanel
import com.mahmoud.orcacontrol.ui.components.OrcaDivider
import com.mahmoud.orcacontrol.ui.screens.AboutScreen
import com.mahmoud.orcacontrol.ui.screens.AppearanceScreen
import com.mahmoud.orcacontrol.ui.screens.ChatScreen
import com.mahmoud.orcacontrol.ui.screens.ConnectScreen
import com.mahmoud.orcacontrol.ui.screens.DiagnosticsScreen
import com.mahmoud.orcacontrol.ui.screens.LanguageScreen
import com.mahmoud.orcacontrol.ui.screens.LimitsEngineScreen
import com.mahmoud.orcacontrol.ui.screens.NewSessionScreen
import com.mahmoud.orcacontrol.ui.screens.PermissionKind
import com.mahmoud.orcacontrol.ui.screens.PermissionsScreen
import com.mahmoud.orcacontrol.ui.screens.SessionsScreen
import com.mahmoud.orcacontrol.ui.screens.SettingsTabScreen
import com.mahmoud.orcacontrol.ui.screens.VoiceSettingsScreen
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest

enum class MainTab { CHATS, LIMITS, SETTINGS }
enum class SubRoute { NONE, CONNECT, NEW_SESSION, CHAT, VOICE, PERMISSIONS, LANGUAGE, APPEARANCE, DIAGNOSTICS, ABOUT }

@Composable
fun OrcaApp(
    viewModel: MainViewModel,
    onRequestPermission: (PermissionKind) -> Unit,
    onOpenAppInfo: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    val loaded by viewModel.prefsLoaded.collectAsStateWithLifecycle()
    val prefs by viewModel.prefs.collectAsStateWithLifecycle()
    val connection by viewModel.connection.collectAsStateWithLifecycle()
    val latencyMs by viewModel.latencyMs.collectAsStateWithLifecycle()
    val appState by viewModel.appState.collectAsStateWithLifecycle()
    val sessions by viewModel.sessions.collectAsStateWithLifecycle()
    val sessionsLoaded by viewModel.sessionsLoaded.collectAsStateWithLifecycle()
    val detail by viewModel.detail.collectAsStateWithLifecycle()
    val detailLoading by viewModel.detailLoading.collectAsStateWithLifecycle()
    val refreshingSessions by viewModel.refreshingSessions.collectAsStateWithLifecycle()
    val refreshingLimits by viewModel.refreshingLimits.collectAsStateWithLifecycle()
    val refreshingDetail by viewModel.refreshingDetail.collectAsStateWithLifecycle()
    val outbox by viewModel.outbox.collectAsStateWithLifecycle()
    val models by viewModel.models.collectAsStateWithLifecycle()
    val folders by viewModel.folders.collectAsStateWithLifecycle()
    val workspaces by viewModel.workspaces.collectAsStateWithLifecycle()
    val permissions by viewModel.permissions.collectAsStateWithLifecycle()
    val pcVoiceStatus by viewModel.pcVoiceStatus.collectAsStateWithLifecycle()
    val pairingBusy by viewModel.pairingBusy.collectAsStateWithLifecycle()
    val pairingError by viewModel.pairingError.collectAsStateWithLifecycle()
    val busyAction by viewModel.busyAction.collectAsStateWithLifecycle()
    val pendingOpen by viewModel.pendingChatOpen.collectAsStateWithLifecycle()

    var activeTab by rememberSaveable { mutableStateOf(MainTab.CHATS) }
    var subRoute by rememberSaveable { mutableStateOf(SubRoute.NONE) }
    var activeChatId by rememberSaveable { mutableStateOf<String?>(null) }
    var showExitDialog by rememberSaveable { mutableStateOf(false) }
    var toastMsg by remember { mutableStateOf<String?>(null) }
    val activity = LocalActivity.current

    val isPaired = connection != ConnectionState.UNPAIRED
    val missingPerms = PermissionKind.missingCount(permissions, prefs)
    val copiedText = stringResource(R.string.copied)

    fun openChat(id: String) {
        activeChatId = id
        subRoute = SubRoute.CHAT
        viewModel.loadSessionDetail(id, showSpinner = true)
    }

    LaunchedEffect(pendingOpen, isPaired) {
        if (isPaired && !pendingOpen.isNullOrBlank()) {
            val id = viewModel.consumePendingChatOpen()
            if (!id.isNullOrBlank()) openChat(id)
        }
    }

    LaunchedEffect(viewModel) {
        viewModel.toast.collectLatest { msg ->
            toastMsg = msg
            delay(3_200)
            toastMsg = null
        }
    }

    // Live polling ONLY while the app is visible on screen (pauses completely when minimized/locked)
    val lifecycleOwner = LocalLifecycleOwner.current
    LaunchedEffect(lifecycleOwner, isPaired, subRoute, activeChatId) {
        if (!isPaired) return@LaunchedEffect
        lifecycleOwner.lifecycle.repeatOnLifecycle(Lifecycle.State.STARTED) {
            var tick = 0
            var offlineStep = 0
            while (true) {
                val isOffline = viewModel.connection.value == ConnectionState.OFFLINE
                val waitMs = if (isOffline) {
                    offlineStep = (offlineStep + 1).coerceAtMost(3)
                    when (offlineStep) {
                        1 -> 6_000L
                        2 -> 12_000L
                        else -> 20_000L
                    }
                } else {
                    offlineStep = 0
                    if (subRoute == SubRoute.CHAT) 2_200L else 4_500L
                }
                delay(waitMs)
                tick++
                if (isOffline) {
                    viewModel.refreshAll(false)
                    continue
                }
                if (subRoute == SubRoute.CHAT && !activeChatId.isNullOrBlank()) {
                    viewModel.loadSessionDetail(activeChatId!!, showSpinner = false)
                }
                if (tick % 4 == 0) {
                    viewModel.refreshAll(false)
                } else if (tick % 2 == 0) {
                    viewModel.refreshSessionsOnly(false)
                }
            }
        }
    }

    // Back handler: pops sub-screen, or returns to CHATS tab, or opens Exit Confirmation Menu on Home!
    BackHandler {
        when {
            subRoute != SubRoute.NONE -> {
                if (subRoute == SubRoute.CHAT) viewModel.clearDetail()
                subRoute = SubRoute.NONE
            }
            isPaired && activeTab != MainTab.CHATS -> activeTab = MainTab.CHATS
            else -> showExitDialog = true
        }
    }

    Box(Modifier.fillMaxSize().background(colors.background).safeDrawingPadding(), contentAlignment = Alignment.TopCenter) {
        if (!loaded) return@Box

        Box(Modifier.fillMaxSize().widthIn(max = 640.dp)) {
            if (!isPaired || subRoute == SubRoute.CONNECT) {
                ConnectScreen(
                    cameraGranted = permissions.camera,
                    pairingBusy = pairingBusy,
                    pairingError = pairingError,
                    canGoBack = isPaired,
                    onRequestCamera = { onRequestPermission(PermissionKind.CAMERA) },
                    onClearError = viewModel::clearPairingError,
                    onPair = { hosts, port, code ->
                        viewModel.pairWithPc(hosts, port, code) {
                            subRoute = SubRoute.NONE
                            activeTab = MainTab.CHATS
                        }
                    },
                    onBack = if (isPaired) ({ subRoute = SubRoute.NONE }) else null,
                )
            } else when (subRoute) {
                SubRoute.CHAT -> ChatScreen(
                    detail = detail,
                    loading = detailLoading,
                    refreshing = refreshingDetail,
                    appState = appState,
                    models = models,
                    prefs = prefs,
                    connection = connection,
                    pcVoiceStatus = pcVoiceStatus,
                    outbox = outbox,
                    busy = busyAction,
                    isPinned = sessions.any { it.id == activeChatId && it.pinned },
                    onTogglePin = { activeChatId?.let { viewModel.togglePinSession(it) } },
                    onBack = { viewModel.clearDetail(); subRoute = SubRoute.NONE },
                    onRefresh = { activeChatId?.let { viewModel.manualRefreshDetail(it) } },
                    onEnsureModels = { viewModel.ensureModels(it) },
                    onSendSingle = { text, a, m, e, atts -> activeChatId?.let { viewModel.sendSingleMessage(it, text, a, m, e, atts) } },
                    onSendRoom = { text, targets, atts -> activeChatId?.let { viewModel.sendRoomMessage(it, text, targets, atts) } },
                    onRetryOutbox = viewModel::retryOutboxEntry,
                    onCancelOutbox = viewModel::cancelOutboxEntry,
                    onUploadAttachment = viewModel::uploadAttachment,
                    onLoadSessionFiles = {
                        val id = activeChatId.orEmpty()
                        if (id.isBlank()) Result.failure(IllegalStateException("NO_CHAT"))
                        else viewModel.loadSessionFiles(id)
                    },
                    onReadSessionFile = { path ->
                        val id = activeChatId.orEmpty()
                        if (id.isBlank()) Result.failure(IllegalStateException("NO_CHAT"))
                        else viewModel.readSessionFile(id, path)
                    },
                    onBranchMessage = { pr, ws, ag ->
                        viewModel.setContinueArchiveDraft(pr, ws, ag)
                        subRoute = SubRoute.NEW_SESSION
                    },
                    onStop = { activeChatId?.let { viewModel.stopChat(it) } },
                    onRename = { name -> activeChatId?.let { viewModel.renameChat(it, name) } },
                    onDeleteRoom = { activeChatId?.let { viewModel.deleteRoom(it) { subRoute = SubRoute.NONE } } },
                    onRoomAction = { cmd -> activeChatId?.let { viewModel.roomAction(it, cmd) } },
                    onDoIdeas = { msgId, picks -> activeChatId?.let { viewModel.roomDoIdeas(it, msgId, picks) } },
                    onSetRoomMode = { m, auto -> activeChatId?.let { viewModel.setRoomMode(it, m, auto) } },
                    onSetRoomChain = { en, deps -> activeChatId?.let { viewModel.setRoomChain(it, en, deps) } },
                    onUpdateParticipant = { act, ag, m, e, on, r -> activeChatId?.let { viewModel.updateRoomParticipant(it, act, ag, m, e, on, r) } },
                    onPromoteToRoom = { ag, m, e -> activeChatId?.let { viewModel.promoteToRoom(it, ag, m, e, ::openChat) } },
                    onRespondApproval = { sid, iid, rev, opt -> activeChatId?.let { viewModel.respondApproval(it, sid, iid, rev, opt) } },
                    onRespondQuestion = { sid, iid, rev, ans -> activeChatId?.let { viewModel.respondQuestion(it, sid, iid, rev, ans) } },
                    onCancelQueued = { mid -> activeChatId?.let { viewModel.cancelQueuedMessage(it, mid) } },
                    onSendQueuedNow = { mid -> activeChatId?.let { viewModel.sendQueuedNow(it, mid) } },
                    onSaveAutoContinue = { mode, backup, bm, be, pr, awake, r -> activeChatId?.let { viewModel.saveAutoContinue(it, mode, backup, bm, be, pr, awake, r) } },
                    onClearAutoContinue = { activeChatId?.let { viewModel.clearAutoContinue(it) } },
                    onContinueArchive = { pr, ws, ag ->
                        viewModel.setContinueArchiveDraft(pr, ws, ag)
                        subRoute = SubRoute.NEW_SESSION
                    },
                    onCopied = { viewModel.showToast(copiedText) },
                    onTranscribePc = viewModel::transcribeAudioOnPc,
                    onLoadVisual = viewModel::loadVisual,
                    onLoadChatImage = viewModel::loadChatImage,
                    onLoadChatFile = viewModel::loadChatFile,
                    onVoiceToast = viewModel::showToast,
                    onRefreshPermissions = viewModel::refreshPermissions,
                )
                SubRoute.NEW_SESSION -> {
                    val draft = remember { viewModel.consumeContinueDraft() }
                    NewSessionScreen(
                        appState = appState,
                        sessions = sessions,
                        models = models,
                        folders = folders,
                        workspaces = workspaces,
                        prefs = prefs,
                        connection = connection,
                        pcVoiceStatus = pcVoiceStatus,
                        busy = busyAction,
                        initialDraft = draft,
                        onEnsureModels = { viewModel.ensureModels(it) },
                        onBrowseFolders = { viewModel.browseFolders(it) },
                        onLoadWorkspaces = { viewModel.loadWorkspaces(it) },
                        onSetWorkspaceSources = viewModel::setWorkspaceSources,
                        onHideWorkspace = viewModel::hideWorkspace,
                        onUnhideWorkspace = viewModel::unhideWorkspace,
                        onClearHiddenWorkspaces = viewModel::clearHiddenWorkspaces,
                        onLaunchSingle = { a, ws, pr, m, e, atts -> viewModel.launchNewSession(a, ws, pr, m, e, atts, ::openChat) },
                        onCreateRoom = { p, ws, pr, mode, auto, atts -> viewModel.createNewRoom(p, ws, pr, mode, auto, atts, ::openChat) },
                        onUploadAttachment = viewModel::uploadAttachment,
                        onTranscribePc = viewModel::transcribeAudioOnPc,
                        onVoiceToast = viewModel::showToast,
                        onRefreshPermissions = viewModel::refreshPermissions,
                        onBack = { subRoute = SubRoute.NONE },
                    )
                }
                SubRoute.VOICE -> VoiceSettingsScreen(
                    prefs = prefs,
                    permissions = permissions,
                    connection = connection,
                    pcVoiceStatus = pcVoiceStatus,
                    onSelectPrimary = viewModel::setVoicePrimary,
                    onSelectVoiceLanguage = viewModel::setVoiceLanguage,
                    onToggleAutoFallback = viewModel::setVoiceAutoFallback,
                    onRequestMic = { onRequestPermission(PermissionKind.MICROPHONE) },
                    onRefreshPcVoice = viewModel::refreshVoiceStatus,
                    onBack = { subRoute = SubRoute.NONE },
                )
                SubRoute.PERMISSIONS -> PermissionsScreen(permissions, onRequestPermission, onOpenAppInfo) { subRoute = SubRoute.NONE }
                SubRoute.LANGUAGE -> LanguageScreen(prefs.language, viewModel::setLanguage) { subRoute = SubRoute.NONE }
                SubRoute.APPEARANCE -> AppearanceScreen(prefs.appearance, viewModel::setAppearance) { subRoute = SubRoute.NONE }
                SubRoute.DIAGNOSTICS -> DiagnosticsScreen(viewModel) { subRoute = SubRoute.NONE }
                SubRoute.ABOUT -> AboutScreen(appState.desktopVersion) { subRoute = SubRoute.NONE }
                SubRoute.NONE -> Column(Modifier.fillMaxSize()) {
                    Box(Modifier.weight(1f).fillMaxWidth()) {
                        when (activeTab) {
                            MainTab.CHATS -> SessionsScreen(
                                connection = connection,
                                appState = appState,
                                sessions = sessions,
                                sessionsLoaded = sessionsLoaded,
                                refreshing = refreshingSessions,
                                onRefresh = viewModel::manualRefreshSessions,
                                onOpenChat = ::openChat,
                                onTogglePin = viewModel::togglePinSession,
                                onNewChat = { subRoute = SubRoute.NEW_SESSION },
                                onRepairConnection = { subRoute = SubRoute.CONNECT },
                                onStartOrca = { viewModel.startOrca("headless") },
                            )
                            MainTab.LIMITS -> LimitsEngineScreen(
                                prefs = prefs,
                                connection = connection,
                                latencyMs = latencyMs,
                                appState = appState,
                                busy = busyAction,
                                refreshing = refreshingLimits,
                                onRefresh = viewModel::manualRefreshLimits,
                                onStartOrca = viewModel::startOrca,
                                onStopOrca = viewModel::stopOrca,
                                onRepairPaths = { viewModel.repairAndOptimizeOrca(repairPaths = true, applyLowRam = false) },
                                onApplyLowRam = { viewModel.repairAndOptimizeOrca(repairPaths = false, applyLowRam = true) },
                                onRepairPc = { subRoute = SubRoute.CONNECT },
                            )
                            MainTab.SETTINGS -> SettingsTabScreen(
                                prefs = prefs,
                                missingPermissions = missingPerms,
                                onRepairPc = { subRoute = SubRoute.CONNECT },
                                onDisconnectPc = viewModel::disconnectPc,
                                onNotifications = viewModel::setNotifications,
                                onBackgroundMonitor = viewModel::setBackgroundMonitor,
                                onVoiceSettings = { subRoute = SubRoute.VOICE },
                                onPermissions = { subRoute = SubRoute.PERMISSIONS },
                                onLanguage = { subRoute = SubRoute.LANGUAGE },
                                onAppearance = { subRoute = SubRoute.APPEARANCE },
                                onDiagnostics = { subRoute = SubRoute.DIAGNOSTICS },
                                onAbout = { subRoute = SubRoute.ABOUT },
                                onRequestCloseApp = { showExitDialog = true },
                            )
                        }
                    }
                    AppleBottomTabBar(activeTab, appState.pendingPrompts.size) { activeTab = it }
                }
                SubRoute.CONNECT -> Unit
            }

            // Floating Toast
            if (toastMsg != null) {
                Box(
                    Modifier.align(Alignment.BottomCenter).padding(bottom = 84.dp, start = 24.dp, end = 24.dp)
                        .clip(RoundedCornerShape(14.dp)).background(colors.ink)
                        .padding(horizontal = 16.dp, vertical = 10.dp),
                ) {
                    Text(toastMsg!!, style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium), color = colors.onInk)
                }
            }
        }

        // Back-button Exit Confirmation Menu (Close completely vs Keep in background vs Cancel)
        if (showExitDialog) {
            val monitorEnabled = isPaired && prefs.notificationsEnabled && prefs.backgroundMonitorEnabled
            OrcaAlertPanel(
                title = stringResource(R.string.exit_dialog_title),
                tag = "exit_dialog",
                message = stringResource(if (monitorEnabled) R.string.exit_dialog_message else R.string.exit_dialog_message_simple),
                cancel = stringResource(R.string.cancel),
                confirm = stringResource(R.string.exit_close_completely),
                confirmColor = colors.danger,
                secondaryAction = if (monitorEnabled) {
                    stringResource(R.string.exit_keep_background) to {
                        showExitDialog = false
                        activity?.moveTaskToBack(true)
                    }
                } else null,
                onCancel = { showExitDialog = false },
                onConfirm = {
                    showExitDialog = false
                    viewModel.stopMonitorForExit()
                    activity?.finishAndRemoveTask()
                },
            )
        }
    }
}

@Composable
private fun AppleBottomTabBar(selected: MainTab, urgentCount: Int, onSelect: (MainTab) -> Unit) {
    val colors = LocalOrcaColors.current
    Column(Modifier.fillMaxWidth().background(colors.surface)) {
        OrcaDivider(0.dp)
        Row(
            Modifier.fillMaxWidth().padding(vertical = 6.dp, horizontal = 8.dp),
            horizontalArrangement = Arrangement.SpaceEvenly,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            TabItem(stringResource(R.string.tab_chats), Icons.AutoMirrored.Rounded.Chat, selected == MainTab.CHATS, urgentCount, Modifier.weight(1f)) {
                onSelect(MainTab.CHATS)
            }
            TabItem(stringResource(R.string.tab_limits), Icons.Rounded.Speed, selected == MainTab.LIMITS, 0, Modifier.weight(1f)) {
                onSelect(MainTab.LIMITS)
            }
            TabItem(stringResource(R.string.tab_settings), Icons.Rounded.Tune, selected == MainTab.SETTINGS, 0, Modifier.weight(1f)) {
                onSelect(MainTab.SETTINGS)
            }
        }
    }
}

@Composable
private fun TabItem(label: String, icon: ImageVector, selected: Boolean, badge: Int, modifier: Modifier, onClick: () -> Unit) {
    val colors = LocalOrcaColors.current
    val tint = if (selected) colors.ink else colors.tertiary
    Column(
        modifier.clip(RoundedCornerShape(10.dp)).clickable(role = Role.Tab, onClick = onClick).padding(vertical = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Box {
            Icon(icon, label, tint = tint, modifier = Modifier.size(23.dp))
            if (badge > 0) {
                Box(
                    Modifier.align(Alignment.TopEnd).size(8.dp).clip(RoundedCornerShape(4.dp)).background(colors.warn),
                )
            }
        }
        Text(label, style = OrcaType.caption.copy(fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal), color = tint)
    }
}
