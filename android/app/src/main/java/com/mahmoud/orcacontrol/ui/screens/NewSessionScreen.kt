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
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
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
    prefs: AppPreferences,
    connection: ConnectionState,
    pcVoiceStatus: PcVoiceStatus,
    busy: Boolean,
    initialDraft: Triple<String, String?, String?>?,
    onEnsureModels: (String) -> Unit,
    onBrowseFolders: (String?) -> Unit,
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
            listing = folders,
            recent = appState.recentWorkspaces,
            onNavigate = onBrowseFolders,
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

@Composable
private fun FolderBrowserDialog(
    listing: FolderListing?,
    recent: List<String>,
    onNavigate: (String?) -> Unit,
    onSelect: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 32.dp)
                .heightIn(max = 580.dp).clip(RoundedCornerShape(18.dp)).background(colors.background),
        ) {
            Row(
                Modifier.fillMaxWidth().background(colors.surface).padding(horizontal = 14.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (listing?.parent != null) {
                    Icon(
                        Icons.AutoMirrored.Rounded.ArrowBack, null, tint = colors.live,
                        modifier = Modifier.size(22.dp).clickable { onNavigate(listing.parent) },
                    )
                }
                Column(Modifier.weight(1f)) {
                    Text(stringResource(R.string.browse_pc_folders), style = OrcaType.headline, color = colors.text)
                    if (listing != null) {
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
            LazyColumn(Modifier.weight(1f).padding(horizontal = 14.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                val recents = (listing?.recent ?: recent).distinct()
                if (recents.isNotEmpty()) {
                    item {
                        OrcaGroup(title = stringResource(R.string.recent_folders)) {
                            recents.take(5).forEachIndexed { idx, path ->
                                if (idx > 0) OrcaDivider()
                                val name = path.trimEnd('\\', '/').substringAfterLast('\\').substringAfterLast('/').ifBlank { path }
                                OrcaNavRow(name, subtitle = path, icon = Icons.Rounded.FolderOpen, iconTint = colors.live, showChevron = false) {
                                    onSelect(path)
                                }
                            }
                        }
                    }
                }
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
