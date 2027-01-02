package com.mahmoud.orcacontrol.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ArrowBack
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Folder
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Visibility
import androidx.compose.material.icons.rounded.VisibilityOff
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.AgentModelsCatalog
import com.mahmoud.orcacontrol.core.model.AppPreferences
import com.mahmoud.orcacontrol.core.model.AppStateSnapshot
import com.mahmoud.orcacontrol.core.model.ConnectionState
import com.mahmoud.orcacontrol.core.model.FolderListing
import com.mahmoud.orcacontrol.core.model.PcTranscribeResult
import com.mahmoud.orcacontrol.core.model.PcVoiceStatus
import com.mahmoud.orcacontrol.core.model.SessionSummary
import com.mahmoud.orcacontrol.core.model.UploadedAttachment
import com.mahmoud.orcacontrol.core.model.WorkspaceCatalog
import com.mahmoud.orcacontrol.core.model.WorkspaceProjectItem
import com.mahmoud.orcacontrol.ui.components.AgentMark
import com.mahmoud.orcacontrol.ui.components.AttachButtonWithMenu
import com.mahmoud.orcacontrol.ui.components.AttachmentChipsStrip
import com.mahmoud.orcacontrol.ui.components.OrcaAlertPanel
import com.mahmoud.orcacontrol.ui.components.OrcaDivider
import com.mahmoud.orcacontrol.ui.components.OrcaGroup
import com.mahmoud.orcacontrol.ui.components.OrcaNavRow
import com.mahmoud.orcacontrol.ui.components.OrcaPage
import com.mahmoud.orcacontrol.ui.components.OrcaPrimaryButton
import com.mahmoud.orcacontrol.ui.components.OrcaSegmentedControl
import com.mahmoud.orcacontrol.ui.components.OrcaSwitchRow
import com.mahmoud.orcacontrol.ui.components.VoiceMicButton
import com.mahmoud.orcacontrol.ui.components.VoiceStatusBanner
import com.mahmoud.orcacontrol.ui.components.rememberAttachmentPicker
import com.mahmoud.orcacontrol.ui.components.rememberVoiceBinding
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType
import com.mahmoud.orcacontrol.voice.VoiceRouting
import com.mahmoud.orcacontrol.voice.VoiceUiState

private data class PickedAgent(
    val id: String,
    val model: String = "",
    val effort: String = "",
    val role: String = "advisor",
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun NewSessionScreen(
    appState: AppStateSnapshot,
    sessions: List<SessionSummary>,
    models: Map<String, AgentModelsCatalog>,
    folders: FolderListing?,
    workspaces: WorkspaceCatalog?,
    prefs: AppPreferences,
    connection: ConnectionState,
    pcVoiceStatus: PcVoiceStatus,
    busy: Boolean,
    initialDraft: Triple<String, String?, String?>?,
    onEnsureModels: (String) -> Unit,
    onBrowseFolders: (String?) -> Unit,
    onLoadWorkspaces: (Boolean) -> Unit,
    onSetWorkspaceSources: (mode: String, agents: List<String>) -> Unit,
    onHideWorkspace: (String) -> Unit,
    onUnhideWorkspace: (String) -> Unit,
    onClearHiddenWorkspaces: () -> Unit,
    onLaunchSingle: (agent: String, workspace: String?, prompt: String, model: String?, effort: String?, attachments: List<String>) -> Unit,
    onCreateRoom: (participants: List<Triple<String, String?, Pair<String?, String>>>, workspace: String?, prompt: String, mode: String, autoExecute: Boolean, attachments: List<String>) -> Unit,
    onUploadAttachment: suspend (name: String, bytes: ByteArray) -> Result<UploadedAttachment>,
    onTranscribePc: suspend (ByteArray, String, String?) -> Result<PcTranscribeResult>,
    onVoiceToast: (String) -> Unit,
    onRefreshPermissions: () -> Unit,
    onBack: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    val availableAgents = remember(appState.agents) { appState.agents.filter { it.available } }
    val picked = remember { mutableStateListOf<PickedAgent>() }
    val attachments = remember { mutableStateListOf<UploadedAttachment>() }
    var roomMode by rememberSaveable { mutableStateOf("team") }
    var autoExecute by rememberSaveable { mutableStateOf(false) }
    var workspace by rememberSaveable { mutableStateOf(initialDraft?.second ?: appState.lastWorkspace) }
    var prompt by rememberSaveable { mutableStateOf(initialDraft?.first.orEmpty()) }
    var showFolderBrowser by rememberSaveable { mutableStateOf(false) }
    var confirmBusyFolder by remember { mutableStateOf(false) }

    val attachmentPicker = rememberAttachmentPicker(
        onUpload = onUploadAttachment,
        onAdded = { att -> if (attachments.none { it.path == att.path }) attachments.add(att) },
        onToast = onVoiceToast,
        onPermissionChanged = onRefreshPermissions,
    )

    val voice = rememberVoiceBinding(
        prefs = prefs,
        connection = connection,
        pcVoiceStatus = pcVoiceStatus,
        onTranscribePc = onTranscribePc,
        onTextReady = { spoken -> prompt = VoiceRouting.mergeDictatedText(prompt, spoken) },
        onToast = onVoiceToast,
        onPermissionChanged = onRefreshPermissions,
    )
    val voiceState by voice.controller.state.collectAsStateWithLifecycle()

    LaunchedEffect(availableAgents) {
        if (picked.isEmpty() && availableAgents.isNotEmpty()) {
            val preferred = initialDraft?.third?.let { id -> availableAgents.firstOrNull { it.id == id } }
                ?: availableAgents.firstOrNull { it.isDefault }
                ?: availableAgents.first()
            picked += PickedAgent(preferred.id, role = "lead")
        }
    }

    LaunchedEffect(Unit) {
        onLoadWorkspaces(false)
    }

    LaunchedEffect(picked.map { it.id }) {
        picked.forEach { onEnsureModels(it.id) }
    }

    val isRoom = picked.size > 1
    val title = stringResource(if (isRoom) R.string.new_room_title else R.string.new_chat_title)

    fun doStart() {
        val cleanPrompt = prompt.trim()
        val attPaths = attachments.map { it.path }
        if ((cleanPrompt.isEmpty() && attPaths.isEmpty()) || picked.isEmpty()) return
        val ws = workspace.trim().ifEmpty { null }
        if (picked.size == 1) {
            val a = picked.first()
            onLaunchSingle(a.id, ws, cleanPrompt, a.model.ifBlank { null }, a.effort.ifBlank { null }, attPaths)
        } else {
            val list = picked.map { p ->
                Triple(p.id, p.model.ifBlank { null }, p.effort.ifBlank { null } to p.role)
            }
            onCreateRoom(list, ws, cleanPrompt, roomMode, autoExecute, attPaths)
        }
    }

    OrcaPage(title, "new_session_page", onBack = onBack, spacing = 16.dp) {
        // Agent Selection Cards
        item {
            OrcaGroup(title = stringResource(R.string.pick_agents)) {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(stringResource(R.string.pick_agents_hint), style = OrcaType.footnote, color = colors.secondary)
                    FlowRow(
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        availableAgents.forEach { agent ->
                            val selected = picked.any { it.id == agent.id }
                            val accent = colors.agentColor(agent.id)
                            Row(
                                Modifier.clip(RoundedCornerShape(12.dp))
                                    .background(if (selected) accent.copy(alpha = 0.16f) else colors.raised)
                                    .border(
                                        width = if (selected) 1.4.dp else 0.6.dp,
                                        color = if (selected) accent else colors.separator,
                                        shape = RoundedCornerShape(12.dp),
                                    )
                                    .clickable {
                                        val idx = picked.indexOfFirst { it.id == agent.id }
                                        if (idx >= 0) {
                                            if (picked.size > 1) {
                                                val wasLead = picked[idx].role == "lead"
                                                picked.removeAt(idx)
                                                if (wasLead && picked.isNotEmpty()) picked[0] = picked[0].copy(role = "lead")
                                            }
                                        } else {
                                            picked += PickedAgent(agent.id, role = if (picked.isEmpty()) "lead" else "advisor")
                                        }
                                    }
                                    .padding(horizontal = 12.dp, vertical = 9.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                AgentMark(agent.id, size = 22.dp)
                                Text(agent.name, style = OrcaType.subhead.copy(fontWeight = FontWeight.Medium), color = colors.text)
                                if (selected) {
                                    Box(Modifier.size(16.dp).clip(CircleShape).background(accent), contentAlignment = Alignment.Center) {
                                        Icon(Icons.Rounded.Check, null, tint = Color.White, modifier = Modifier.size(11.dp))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Room Mode (when 2+ agents selected)
        if (isRoom) {
            item {
                OrcaGroup(title = stringResource(R.string.room_mode)) {
                    Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        OrcaSegmentedControl(
                            items = listOf(
                                "team" to stringResource(R.string.mode_team),
                                "equal" to stringResource(R.string.mode_equal),
                                "parallel" to stringResource(R.string.mode_parallel),
                            ),
                            selected = roomMode,
                            onSelect = { roomMode = it },
                        )
                    }
                    if (roomMode != "parallel") {
                        OrcaDivider()
                        OrcaSwitchRow(stringResource(R.string.auto_execute), autoExecute, onChange = { autoExecute = it })
                    }
                }
            }
        }

        // Per-agent Model / Effort / Lead settings
        if (picked.isNotEmpty()) {
            item {
                OrcaGroup {
                    picked.forEachIndexed { idx, p ->
                        if (idx > 0) OrcaDivider()
                        val agentName = availableAgents.firstOrNull { it.id == p.id }?.name ?: p.id
                        val catalog = models[p.id]
                        Column(Modifier.fillMaxWidth().padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                AgentMark(p.id, size = 24.dp)
                                Text(agentName, style = OrcaType.headline, color = colors.text, modifier = Modifier.weight(1f))
                                if (isRoom && roomMode == "team") {
                                    val isLead = p.role == "lead"
                                    Box(
                                        Modifier.clip(RoundedCornerShape(8.dp))
                                            .background(if (isLead) colors.ink else colors.raised)
                                            .clickable {
                                                for (i in picked.indices) {
                                                    picked[i] = picked[i].copy(role = if (i == idx) "lead" else "advisor")
                                                }
                                            }
                                            .padding(horizontal = 10.dp, vertical = 5.dp),
                                    ) {
                                        Text(
                                            stringResource(if (isLead) R.string.role_lead else R.string.make_lead),
                                            style = OrcaType.caption.copy(fontWeight = FontWeight.SemiBold),
                                            color = if (isLead) colors.onInk else colors.secondary,
                                        )
                                    }
                                }
                            }
                            if (catalog != null && !catalog.fixedModel && catalog.models.isNotEmpty()) {
                                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    PickerChip(
                                        label = stringResource(R.string.model_label),
                                        value = catalog.models.firstOrNull { it.id == p.model }?.label ?: stringResource(R.string.default_choice),
                                        options = listOf("" to stringResource(R.string.default_choice)) + catalog.models.map { it.id to it.label },
                                        modifier = Modifier.weight(1f),
                                        onPick = { picked[idx] = picked[idx].copy(model = it, effort = "") },
                                    )
                                    val selectedModel = catalog.models.firstOrNull { it.id == p.model }
                                        ?: catalog.models.firstOrNull { it.isDefault }
                                    val efforts = selectedModel?.efforts.orEmpty()
                                    if (efforts.isNotEmpty()) {
                                        PickerChip(
                                            label = stringResource(R.string.effort_label),
                                            value = efforts.firstOrNull { it.value == p.effort }?.label ?: stringResource(R.string.default_choice),
                                            options = listOf("" to stringResource(R.string.default_choice)) + efforts.map { it.value to it.label },
                                            modifier = Modifier.weight(0.75f),
                                            onPick = { picked[idx] = picked[idx].copy(effort = it) },
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Workspace Folder Picker
        item {
            val shortName = workspace.trimEnd('\\', '/').substringAfterLast('\\').substringAfterLast('/').ifBlank { "~" }
            OrcaGroup(title = stringResource(R.string.workspace_folder)) {
                OrcaNavRow(
                    label = shortName,
                    subtitle = workspace.ifBlank { null },
                    icon = Icons.Rounded.FolderOpen,
                    iconTint = colors.live,
                    onClick = {
                        onLoadWorkspaces(false)
                        onBrowseFolders(workspace.ifBlank { null })
                        showFolderBrowser = true
                    },
                )
            }
        }

        // Prompt Input & Start Button
        item {
            OrcaGroup {
                Column(Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                    if (voiceState !is VoiceUiState.Idle) {
                        VoiceStatusBanner(
                            state = voiceState,
                            onStop = voice.controller::stop,
                            onCancel = voice.controller::cancel,
                            onRetryPc = voice.controller::retryPcTranscription,
                            onUseAndroid = { voice.controller.startAndroidDirectly(isBackup = true) },
                            onDiscard = voice.controller::discardKeptRecording,
                        )
                    }
                    AttachmentChipsStrip(
                        attachments = attachments,
                        uploading = attachmentPicker.uploading,
                        onRemove = { path -> attachments.removeAll { it.path == path } },
                    )
                    Row(
                        Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.Bottom,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        AttachButtonWithMenu(binding = attachmentPicker, enabled = !busy)
                        OutlinedTextField(
                            value = prompt,
                            onValueChange = { prompt = it },
                            placeholder = { Text(stringResource(R.string.prompt_hint)) },
                            minLines = 3,
                            maxLines = 8,
                            textStyle = OrcaType.body.copy(textDirection = TextDirection.Content),
                            colors = OutlinedTextFieldDefaults.colors(
                                focusedBorderColor = colors.live,
                                unfocusedBorderColor = colors.separator,
                                focusedTextColor = colors.text,
                                unfocusedTextColor = colors.text,
                            ),
                            modifier = Modifier.weight(1f),
                        )
                        VoiceMicButton(
                            state = voiceState,
                            enabled = !busy,
                            onClick = voice.onMicTap,
                        )
                    }
                    OrcaPrimaryButton(
                        label = stringResource(R.string.start_button),
                        icon = Icons.Rounded.PlayArrow,
                        enabled = !busy && !attachmentPicker.uploading && (prompt.isNotBlank() || attachments.isNotEmpty()) && picked.isNotEmpty(),
                        onClick = {
                            val norm = workspace.trim().trimEnd('\\', '/').lowercase()
                            val isBusy = norm.isNotEmpty() && sessions.any { s ->
                                s.state == "working" && s.workspacePath.trim().trimEnd('\\', '/').lowercase() == norm
                            }
                            if (isBusy) confirmBusyFolder = true else doStart()
                        },
                    )
                }
            }
        }
    }

    if (showFolderBrowser) {
        FolderBrowserDialog(
            currentWorkspace = workspace,
            listing = folders,
            catalog = workspaces,
            fallbackRecent = appState.recentWorkspaces,
            onNavigate = onBrowseFolders,
            onSetSources = onSetWorkspaceSources,
            onHide = onHideWorkspace,
            onUnhide = onUnhideWorkspace,
            onRestoreAll = onClearHiddenWorkspaces,
            onSelect = { chosen -> workspace = chosen; showFolderBrowser = false },
            onDismiss = { showFolderBrowser = false },
        )
    }

    if (confirmBusyFolder) {
        OrcaAlertPanel(
            title = stringResource(R.string.folder_busy_title),
            message = stringResource(R.string.folder_busy_body),
            cancel = stringResource(R.string.cancel),
            confirm = stringResource(R.string.start_anyway),
            confirmColor = colors.warn,
            onCancel = { confirmBusyFolder = false },
            onConfirm = { confirmBusyFolder = false; doStart() },
        )
    }
}

@Composable
fun PickerChip(
    label: String,
    value: String,
    options: List<Pair<String, String>>,
    modifier: Modifier = Modifier,
    onPick: (String) -> Unit,
) {
    val colors = LocalOrcaColors.current
    var expanded by remember { mutableStateOf(false) }
    Box(modifier) {
        Column(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(colors.raised)
                .clickable { expanded = true }.padding(horizontal = 10.dp, vertical = 7.dp),
        ) {
            Text(label, style = OrcaType.caption, color = colors.tertiary, maxLines = 1)
            Text(value, style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium, textDirection = TextDirection.Ltr), color = colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }, containerColor = colors.surface) {
            options.forEach { (id, text) ->
                DropdownMenuItem(
                    text = { Text(text, style = OrcaType.callout.copy(textDirection = TextDirection.Ltr), color = colors.text) },
                    onClick = { expanded = false; onPick(id) },
                )
            }
        }
    }
}

private val WS_AGENT_ORDER = listOf("orca", "codex", "claude", "opencode", "antigravity")

private fun wsNormPath(path: String): String =
    path.trim().replace('/', '\\').trimEnd('\\').lowercase()

@Composable
private fun wsSourceLabel(id: String): String = when (id) {
    "orca" -> stringResource(R.string.ws_source_orca)
    "codex" -> "Codex"
    "claude" -> "Claude"
    "opencode" -> "OpenCode"
    "antigravity" -> "Antigravity"
    else -> id
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun FolderBrowserDialog(
    currentWorkspace: String,
    listing: FolderListing?,
    catalog: WorkspaceCatalog?,
    fallbackRecent: List<String>,
    onNavigate: (String?) -> Unit,
    onSetSources: (mode: String, agents: List<String>) -> Unit,
    onHide: (String) -> Unit,
    onUnhide: (String) -> Unit,
    onRestoreAll: () -> Unit,
    onSelect: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    var activeTab by rememberSaveable { mutableStateOf("projects") }
    var searchQuery by rememberSaveable { mutableStateOf("") }
    var showHidden by rememberSaveable { mutableStateOf(false) }

    val sourceMode = catalog?.sourceMode ?: "all"
    val sourceAgents = catalog?.sourceAgents.orEmpty()
    val countsBySource = remember(catalog) {
        catalog?.sources?.associate { it.id to it.count }.orEmpty()
    }
    val curNorm = remember(currentWorkspace) { wsNormPath(currentWorkspace) }

    val filteredProjects = remember(catalog, fallbackRecent, sourceMode, sourceAgents, searchQuery) {
        val allItems: List<WorkspaceProjectItem> = catalog?.items ?: fallbackRecent.mapIndexed { idx, p ->
            val name = p.trimEnd('\\', '/').substringAfterLast('\\').substringAfterLast('/').ifBlank { p }
            WorkspaceProjectItem(
                path = p,
                name = name,
                parent = p,
                sources = listOf("app"),
                sourceTimes = emptyMap(),
                lastUsedAt = 0L,
                appRank = idx,
            )
        }
        val activeSources = when (sourceMode) {
            "app" -> listOf("app")
            "agents" -> sourceAgents.ifEmpty { WS_AGENT_ORDER }
            else -> listOf("app") + WS_AGENT_ORDER
        }
        val activeSet = activeSources.toSet()
        val q = searchQuery.trim().lowercase()
        allItems
            .filter { item ->
                item.sources.any { it in activeSet } &&
                    (q.isEmpty() ||
                        item.name.lowercase().contains(q) ||
                        item.parent.lowercase().contains(q) ||
                        item.path.lowercase().contains(q))
            }
            .sortedWith(
                compareBy<WorkspaceProjectItem> { if (sourceMode == "app") (it.appRank ?: Int.MAX_VALUE) else 0 }
                    .thenByDescending { item ->
                        activeSources.maxOfOrNull { item.sourceTimes[it] ?: 0L }
                            ?.takeIf { it > 0L }
                            ?: item.lastUsedAt
                    }
                    .thenBy { it.name.lowercase() },
            )
    }

    val showSourceBadges = sourceMode == "all" || (sourceMode == "agents" && sourceAgents.size != 1)
    val hiddenItems = catalog?.hidden.orEmpty()

    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 28.dp)
                .heightIn(max = 640.dp).clip(RoundedCornerShape(18.dp)).background(colors.background),
        ) {
            // Header
            Row(
                Modifier.fillMaxWidth().background(colors.surface).padding(horizontal = 14.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (activeTab == "browse" && listing?.parent != null) {
                    Icon(
                        Icons.AutoMirrored.Rounded.ArrowBack, null, tint = colors.live,
                        modifier = Modifier.size(22.dp).clickable { onNavigate(listing.parent) },
                    )
                }
                Column(Modifier.weight(1f)) {
                    Text(
                        stringResource(if (activeTab == "projects") R.string.workspace_folder else R.string.browse_pc_folders),
                        style = OrcaType.headline,
                        color = colors.text,
                    )
                    if (activeTab == "browse" && listing != null) {
                        Text(
                            listing.current,
                            style = OrcaType.caption.copy(textDirection = TextDirection.Ltr),
                            color = colors.secondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                Text(stringResource(R.string.close), style = OrcaType.callout, color = colors.live, modifier = Modifier.clickable(onClick = onDismiss))
            }
            OrcaDivider(0.dp)

            // Mode Tabs: Projects vs Browse PC
            Box(Modifier.fillMaxWidth().background(colors.surface).padding(horizontal = 14.dp, vertical = 10.dp)) {
                OrcaSegmentedControl(
                    items = listOf(
                        "projects" to stringResource(R.string.ws_tab_projects),
                        "browse" to stringResource(R.string.ws_tab_browse),
                    ),
                    selected = activeTab,
                    onSelect = { tab ->
                        activeTab = tab
                        if (tab == "browse" && listing == null) onNavigate(currentWorkspace.ifBlank { null })
                    },
                )
            }
            OrcaDivider(0.dp)

            if (activeTab == "projects") {
                Column(Modifier.weight(1f).padding(horizontal = 14.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                    OutlinedTextField(
                        value = searchQuery,
                        onValueChange = { searchQuery = it },
                        placeholder = { Text(stringResource(R.string.ws_search_hint), style = OrcaType.footnote) },
                        leadingIcon = { Icon(Icons.Rounded.Search, null, tint = colors.tertiary, modifier = Modifier.size(18.dp)) },
                        singleLine = true,
                        textStyle = OrcaType.callout.copy(textDirection = TextDirection.Content),
                        colors = OutlinedTextFieldDefaults.colors(
                            focusedBorderColor = colors.live,
                            unfocusedBorderColor = colors.separator,
                            focusedTextColor = colors.text,
                            unfocusedTextColor = colors.text,
                        ),
                        modifier = Modifier.fillMaxWidth(),
                    )

                    if (catalog != null) {
                        OrcaSegmentedControl(
                            items = listOf(
                                "all" to stringResource(R.string.ws_source_all),
                                "app" to stringResource(R.string.ws_source_app),
                                "agents" to stringResource(R.string.ws_source_agents),
                            ),
                            selected = sourceMode,
                            onSelect = { mode -> onSetSources(mode, sourceAgents) },
                        )

                        if (sourceMode == "agents") {
                            val shownAgents = WS_AGENT_ORDER.filter { (countsBySource[it] ?: 0) > 0 || it in sourceAgents }
                            val allAgentsOn = sourceAgents.isEmpty()
                            FlowRow(
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                WorkspaceSourceChip(
                                    label = stringResource(R.string.ws_all_agents),
                                    selected = allAgentsOn,
                                    accent = colors.ink,
                                    agentId = null,
                                    count = null,
                                    onClick = { onSetSources("agents", emptyList()) },
                                )
                                shownAgents.forEach { id ->
                                    val selected = !allAgentsOn && id in sourceAgents
                                    val accent = if (id == "orca") colors.live else colors.agentColor(id)
                                    WorkspaceSourceChip(
                                        label = wsSourceLabel(id),
                                        selected = selected,
                                        accent = accent,
                                        agentId = if (id == "orca") null else id,
                                        count = countsBySource[id],
                                        onClick = {
                                            val next = when {
                                                sourceAgents.isEmpty() -> listOf(id)
                                                id in sourceAgents -> sourceAgents.filterNot { it == id }
                                                else -> sourceAgents + id
                                            }
                                            onSetSources("agents", next)
                                        },
                                    )
                                }
                            }
                        }
                    }

                    LazyColumn(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        if (filteredProjects.isEmpty()) {
                            item {
                                Box(Modifier.fillMaxWidth().padding(vertical = 28.dp), contentAlignment = Alignment.Center) {
                                    Text(
                                        stringResource(if (searchQuery.isNotBlank()) R.string.ws_no_matches else R.string.ws_empty),
                                        style = OrcaType.footnote,
                                        color = colors.secondary,
                                    )
                                }
                            }
                        } else {
                            items(filteredProjects, key = { it.path.lowercase() }) { item ->
                                val isCur = curNorm.isNotEmpty() && wsNormPath(item.path) == curNorm
                                Row(
                                    Modifier.fillMaxWidth()
                                        .clip(RoundedCornerShape(12.dp))
                                        .background(if (isCur) colors.live.copy(alpha = 0.14f) else colors.surface)
                                        .clickable(role = Role.Button) { onSelect(item.path) }
                                        .padding(start = 12.dp, end = 4.dp, top = 8.dp, bottom = 8.dp),
                                    verticalAlignment = Alignment.CenterVertically,
                                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                                ) {
                                    Icon(
                                        if (isCur) Icons.Rounded.Check else Icons.Rounded.FolderOpen,
                                        null,
                                        tint = if (isCur) colors.live else colors.secondary,
                                        modifier = Modifier.size(20.dp),
                                    )
                                    Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                        Text(
                                            item.name.ifBlank { item.path },
                                            style = OrcaType.callout.copy(fontWeight = FontWeight.Medium, textDirection = TextDirection.Ltr),
                                            color = colors.text,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        if (item.parent.isNotBlank()) {
                                            Text(
                                                item.parent,
                                                style = OrcaType.caption.copy(textDirection = TextDirection.Ltr),
                                                color = colors.tertiary,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                            )
                                        }
                                    }
                                    if (showSourceBadges) {
                                        val badges = item.sources.filter { it != "app" && it != "orca" }.take(3)
                                        if (badges.isNotEmpty()) {
                                            Row(horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.CenterVertically) {
                                                badges.forEach { ag -> AgentMark(ag, size = 16.dp) }
                                            }
                                        }
                                    }
                                    if (catalog != null) {
                                        IconButton(
                                            onClick = { onHide(item.path) },
                                            modifier = Modifier.size(34.dp),
                                        ) {
                                            Icon(
                                                Icons.Rounded.VisibilityOff,
                                                contentDescription = stringResource(R.string.ws_hide_action),
                                                tint = colors.tertiary,
                                                modifier = Modifier.size(18.dp),
                                            )
                                        }
                                    }
                                }
                            }
                        }

                        if (hiddenItems.isNotEmpty()) {
                            item {
                                Column(Modifier.fillMaxWidth().padding(top = 6.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                    OrcaDivider(0.dp)
                                    Row(
                                        Modifier.fillMaxWidth().padding(top = 2.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                    ) {
                                        Row(
                                            Modifier.clip(RoundedCornerShape(8.dp))
                                                .clickable { showHidden = !showHidden }
                                                .padding(horizontal = 6.dp, vertical = 4.dp),
                                            verticalAlignment = Alignment.CenterVertically,
                                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                                        ) {
                                            Icon(Icons.Rounded.VisibilityOff, null, tint = colors.tertiary, modifier = Modifier.size(15.dp))
                                            Text(
                                                stringResource(R.string.ws_hidden_count, hiddenItems.size),
                                                style = OrcaType.footnote,
                                                color = colors.secondary,
                                            )
                                        }
                                        Text(
                                            stringResource(R.string.ws_restore_all),
                                            style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium),
                                            color = colors.live,
                                            modifier = Modifier.clip(RoundedCornerShape(8.dp))
                                                .clickable { showHidden = false; onRestoreAll() }
                                                .padding(horizontal = 8.dp, vertical = 4.dp),
                                        )
                                    }
                                    if (showHidden) {
                                        hiddenItems.forEach { h ->
                                            Row(
                                                Modifier.fillMaxWidth()
                                                    .clip(RoundedCornerShape(10.dp))
                                                    .background(colors.raised)
                                                    .padding(start = 12.dp, end = 4.dp, top = 6.dp, bottom = 6.dp),
                                                verticalAlignment = Alignment.CenterVertically,
                                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                                            ) {
                                                Column(Modifier.weight(1f)) {
                                                    Text(
                                                        h.name.ifBlank { h.path },
                                                        style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium, textDirection = TextDirection.Ltr),
                                                        color = colors.secondary,
                                                        maxLines = 1,
                                                        overflow = TextOverflow.Ellipsis,
                                                    )
                                                    if (h.parent.isNotBlank()) {
                                                        Text(
                                                            h.parent,
                                                            style = OrcaType.caption.copy(textDirection = TextDirection.Ltr),
                                                            color = colors.tertiary,
                                                            maxLines = 1,
                                                            overflow = TextOverflow.Ellipsis,
                                                        )
                                                    }
                                                }
                                                IconButton(
                                                    onClick = { onUnhide(h.path) },
                                                    modifier = Modifier.size(32.dp),
                                                ) {
                                                    Icon(
                                                        Icons.Rounded.Visibility,
                                                        contentDescription = stringResource(R.string.ws_restore_action),
                                                        tint = colors.live,
                                                        modifier = Modifier.size(18.dp),
                                                    )
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                LazyColumn(Modifier.weight(1f).padding(horizontal = 14.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (listing != null && listing.drives.size > 1) {
                        item {
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                listing.drives.forEach { d ->
                                    Box(
                                        Modifier.clip(RoundedCornerShape(8.dp)).background(colors.surface)
                                            .clickable { onNavigate(d) }.padding(horizontal = 12.dp, vertical = 6.dp),
                                    ) {
                                        Text(d, style = OrcaType.footnote.copy(textDirection = TextDirection.Ltr), color = colors.text)
                                    }
                                }
                            }
                        }
                    }
                    if (listing != null) {
                        items(listing.folders, key = { it.path }) { folder ->
                            Row(
                                Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(colors.surface)
                                    .clickable(role = Role.Button) { onNavigate(folder.path) }
                                    .padding(horizontal = 12.dp, vertical = 10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                Icon(Icons.Rounded.Folder, null, tint = colors.secondary, modifier = Modifier.size(20.dp))
                                Text(folder.name, style = OrcaType.callout.copy(textDirection = TextDirection.Ltr), color = colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                }
                if (listing != null && listing.current.isNotBlank()) {
                    Box(Modifier.fillMaxWidth().background(colors.surface).padding(12.dp)) {
                        OrcaPrimaryButton(stringResource(R.string.use_this_folder), onClick = { onSelect(listing.current) })
                    }
                }
            }
        }
    }
}

@Composable
private fun WorkspaceSourceChip(
    label: String,
    selected: Boolean,
    accent: Color,
    agentId: String?,
    count: Int?,
    onClick: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    Row(
        Modifier.clip(RoundedCornerShape(999.dp))
            .background(if (selected) accent.copy(alpha = 0.16f) else colors.surface)
            .border(
                width = if (selected) 1.2.dp else 0.6.dp,
                color = if (selected) accent else colors.separator,
                shape = RoundedCornerShape(999.dp),
            )
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(5.dp),
    ) {
        if (agentId != null) {
            AgentMark(agentId, size = 15.dp)
        }
        Text(label, style = OrcaType.caption.copy(fontWeight = FontWeight.Medium), color = colors.text)
        if (count != null && count > 0) {
            Text(count.toString(), style = OrcaType.caption, color = colors.tertiary)
        }
    }
}
