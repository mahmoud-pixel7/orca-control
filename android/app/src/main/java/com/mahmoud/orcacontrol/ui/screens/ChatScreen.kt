package com.mahmoud.orcacontrol.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.CallSplit
import androidx.compose.material.icons.automirrored.rounded.FormatListBulleted
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.AlternateEmail
import androidx.compose.material.icons.rounded.ArrowUpward
import androidx.compose.material.icons.rounded.Autorenew
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.CloudOff
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.Delete
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material.icons.rounded.FolderOpen
import androidx.compose.material.icons.rounded.FormatQuote
import androidx.compose.material.icons.rounded.GroupAdd
import androidx.compose.material.icons.rounded.Image
import androidx.compose.material.icons.rounded.KeyboardArrowDown
import androidx.compose.material.icons.rounded.KeyboardArrowUp
import androidx.compose.material.icons.rounded.MoreVert
import androidx.compose.material.icons.rounded.PushPin
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material.icons.rounded.Stop
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.RadioButtonDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.ActivityCounts
import com.mahmoud.orcacontrol.core.model.AgentModelsCatalog
import com.mahmoud.orcacontrol.core.model.AppPreferences
import com.mahmoud.orcacontrol.core.model.AppStateSnapshot
import com.mahmoud.orcacontrol.core.model.ChatImageData
import com.mahmoud.orcacontrol.core.model.ChatItem
import com.mahmoud.orcacontrol.core.model.ConnectionState
import com.mahmoud.orcacontrol.core.model.DownloadedChatFile
import com.mahmoud.orcacontrol.core.model.PcTranscribeResult
import com.mahmoud.orcacontrol.core.model.PcVoiceStatus
import com.mahmoud.orcacontrol.core.model.PendingPrompt
import com.mahmoud.orcacontrol.core.model.RoomParticipant
import com.mahmoud.orcacontrol.core.model.SessionDetail
import com.mahmoud.orcacontrol.core.model.SessionFileEntry
import com.mahmoud.orcacontrol.core.model.SessionFilePreview
import com.mahmoud.orcacontrol.core.model.SessionFilesResult
import com.mahmoud.orcacontrol.core.model.UploadedAttachment
import com.mahmoud.orcacontrol.core.model.VisualDocument
import com.mahmoud.orcacontrol.data.outbox.OutboxEntry
import com.mahmoud.orcacontrol.ui.components.AgentMark
import com.mahmoud.orcacontrol.ui.components.AttachButtonWithMenu
import com.mahmoud.orcacontrol.ui.components.AttachmentChipsStrip
import com.mahmoud.orcacontrol.ui.components.ChatImageCard
import com.mahmoud.orcacontrol.ui.components.ChatImageThumb
import com.mahmoud.orcacontrol.ui.components.MarkdownBlock
import com.mahmoud.orcacontrol.ui.components.OrcaAlertPanel
import com.mahmoud.orcacontrol.ui.components.OrcaDivider
import com.mahmoud.orcacontrol.ui.components.OrcaGroup
import com.mahmoud.orcacontrol.ui.components.OrcaNavRow
import com.mahmoud.orcacontrol.ui.components.OrcaPrimaryButton
import com.mahmoud.orcacontrol.ui.components.OrcaSegmentedControl
import com.mahmoud.orcacontrol.ui.components.OrcaSwitchRow
import com.mahmoud.orcacontrol.ui.components.SpinningRefreshButton
import com.mahmoud.orcacontrol.ui.components.StatusDot
import com.mahmoud.orcacontrol.ui.components.VoiceMicButton
import com.mahmoud.orcacontrol.ui.components.VoiceStatusBanner
import com.mahmoud.orcacontrol.ui.components.dayKey
import com.mahmoud.orcacontrol.ui.components.fmtDayDivider
import com.mahmoud.orcacontrol.ui.components.fmtResetSmart
import com.mahmoud.orcacontrol.ui.components.rememberAttachmentPicker
import com.mahmoud.orcacontrol.ui.components.rememberVoiceBinding
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType
import com.mahmoud.orcacontrol.voice.VoiceRouting
import com.mahmoud.orcacontrol.voice.VoiceUiState
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

private sealed interface TranscriptRow {
    data class DayDivider(val key: String, val at: Long) : TranscriptRow
    data class Item(val itemIndex: Int, val item: ChatItem) : TranscriptRow
}

@Composable
fun ChatScreen(
    detail: SessionDetail?,
    loading: Boolean,
    refreshing: Boolean,
    appState: AppStateSnapshot,
    models: Map<String, AgentModelsCatalog>,
    prefs: AppPreferences,
    connection: ConnectionState,
    pcVoiceStatus: PcVoiceStatus,
    outbox: List<OutboxEntry>,
    busy: Boolean,
    isPinned: Boolean,
    onTogglePin: () -> Unit,
    onBack: () -> Unit,
    onRefresh: () -> Unit,
    onEnsureModels: (String) -> Unit,
    onSendSingle: (text: String, agent: String?, model: String?, effort: String?, attachments: List<String>) -> Unit,
    onSendRoom: (text: String, targets: List<String>?, attachments: List<String>) -> Unit,
    onRetryOutbox: (String) -> Unit,
    onCancelOutbox: (String) -> Unit,
    onUploadAttachment: suspend (name: String, bytes: ByteArray) -> Result<UploadedAttachment>,
    onLoadSessionFiles: suspend () -> Result<SessionFilesResult>,
    onReadSessionFile: suspend (path: String) -> Result<SessionFilePreview>,
    onBranchMessage: (prompt: String, workspace: String?, agent: String?) -> Unit,
    onStop: () -> Unit,
    onRename: (String) -> Unit,
    onDeleteRoom: () -> Unit,
    onRoomAction: (String) -> Unit,
    onDoIdeas: (messageId: String, picks: List<Int>) -> Unit,
    onSetRoomMode: (mode: String?, autoExecute: Boolean?) -> Unit,
    onSetRoomChain: (enabled: Boolean, deputies: List<String>) -> Unit,
    onUpdateParticipant: (action: String, agent: String, model: String?, effort: String?, active: Boolean?, role: String?) -> Unit,
    onPromoteToRoom: (agent: String, model: String?, effort: String?) -> Unit,
    onRespondApproval: (sessionId: String, itemId: String, revision: Long, optionId: String) -> Unit,
    onRespondQuestion: (sessionId: String, itemId: String, revision: Long, answers: JSONArray) -> Unit,
    onCancelQueued: (msgId: String) -> Unit,
    onSendQueuedNow: (msgId: String) -> Unit,
    onSaveAutoContinue: (mode: String, backupAgent: String?, backupModel: String?, backupEffort: String?, prompt: String, keepAwake: Boolean, maxRounds: Int) -> Unit,
    onClearAutoContinue: () -> Unit,
    onContinueArchive: (prompt: String, workspace: String?, agent: String?) -> Unit,
    onCopied: () -> Unit,
    onTranscribePc: suspend (ByteArray, String, String?) -> Result<PcTranscribeResult>,
    onLoadVisual: suspend (kind: String, sessionId: String?, file: String?, src: String?, theme: String, visualId: String) -> Result<VisualDocument>,
    onLoadChatImage: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<ChatImageData>,
    onLoadChatFile: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<DownloadedChatFile>,
    onVoiceToast: (String) -> Unit,
    onRefreshPermissions: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    val listState = rememberLazyListState()
    val scope = rememberCoroutineScope()
    var inputText by rememberSaveable(detail?.id) { mutableStateOf("") }
    val attachments = remember(detail?.id) { mutableStateListOf<UploadedAttachment>() }
    var quotedExcerpt by remember(detail?.id) { mutableStateOf<Pair<String, String>?>(null) }

    val voice = rememberVoiceBinding(
        prefs = prefs,
        connection = connection,
        pcVoiceStatus = pcVoiceStatus,
        onTranscribePc = onTranscribePc,
        onTextReady = { spoken -> inputText = VoiceRouting.mergeDictatedText(inputText, spoken) },
        onToast = onVoiceToast,
        onPermissionChanged = onRefreshPermissions,
    )
    val voiceState by voice.controller.state.collectAsStateWithLifecycle()

    val attachmentPicker = rememberAttachmentPicker(
        onUpload = onUploadAttachment,
        onAdded = { att -> if (attachments.none { it.path == att.path }) attachments.add(att) },
        onToast = onVoiceToast,
        onPermissionChanged = onRefreshPermissions,
    )

    var menuExpanded by remember { mutableStateOf(false) }
    var showRename by remember { mutableStateOf(false) }
    var showDelete by remember { mutableStateOf(false) }
    var showRoomSettings by remember { mutableStateOf(false) }
    var showAutoContinue by remember { mutableStateOf(false) }
    var showAddAgent by remember { mutableStateOf(false) }
    var editingMember by remember { mutableStateOf<RoomParticipant?>(null) }
    var showMentionPicker by remember { mutableStateOf(false) }

    // Search, Jump, & Changed Files state
    var showSearch by rememberSaveable(detail?.id) { mutableStateOf(false) }
    var searchQuery by rememberSaveable(detail?.id) { mutableStateOf("") }
    var searchCursor by remember { mutableIntStateOf(0) }
    var showMyMessages by remember { mutableStateOf(false) }
    var showFilesDialog by remember { mutableStateOf(false) }
    var previewFileEntry by remember { mutableStateOf<SessionFileEntry?>(null) }

    // Single-chat override state
    var selAgent by rememberSaveable(detail?.id) { mutableStateOf("") }
    var selModel by rememberSaveable(detail?.id) { mutableStateOf("") }
    var selEffort by rememberSaveable(detail?.id) { mutableStateOf("") }

    val effectiveAgent = selAgent.ifBlank { detail?.agent.orEmpty() }
    LaunchedEffect(effectiveAgent) {
        if (effectiveAgent.isNotBlank()) onEnsureModels(effectiveAgent)
    }

    val transcriptRows = remember(detail?.items) {
        val raw = detail?.items.orEmpty()
        buildList<TranscriptRow> {
            var lastDay = ""
            raw.forEachIndexed { idx, item ->
                if (item.at > 0L) {
                    val dk = dayKey(item.at)
                    if (dk.isNotEmpty() && dk != lastDay) {
                        add(TranscriptRow.DayDivider(dk, item.at))
                        lastDay = dk
                    }
                }
                add(TranscriptRow.Item(idx, item))
            }
        }
    }

    val searchMatches = remember(transcriptRows, searchQuery) {
        val q = searchQuery.trim().lowercase()
        if (q.isEmpty()) emptyList()
        else transcriptRows.mapIndexedNotNull { rowIdx, row ->
            if (row !is TranscriptRow.Item) return@mapIndexedNotNull null
            val hit = row.item.text.lowercase().contains(q) ||
                row.item.activitySteps.any { it.label.lowercase().contains(q) || it.name.lowercase().contains(q) }
            if (hit) rowIdx else null
        }
    }

    LaunchedEffect(searchMatches.size, searchQuery) {
        searchCursor = if (searchMatches.isEmpty()) 0 else (searchMatches.size - 1)
    }

    val focusedMatchRow = searchMatches.getOrNull(searchCursor)

    val rowCount = transcriptRows.size + (detail?.pendingPrompts?.size ?: 0)
    LaunchedEffect(detail?.id, rowCount) {
        if (rowCount > 0 && !showSearch) {
            runCatching { listState.animateScrollToItem(rowCount - 1) }
        }
    }

    val chatOutbox = remember(outbox, detail?.id) {
        val cid = detail?.id ?: return@remember emptyList()
        outbox.filter { it.chatId == cid }
    }
    val branchReadyToast = stringResource(R.string.branch_ready_toast)

    Column(Modifier.fillMaxSize().imePadding()) {
        // Apple Navigation Top Bar
        Row(
            Modifier.fillMaxWidth().background(colors.surface)
                .padding(start = 4.dp, end = 6.dp, top = 6.dp, bottom = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                Modifier.size(38.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onBack),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.AutoMirrored.Rounded.KeyboardArrowLeft, stringResource(R.string.back), tint = colors.live, modifier = Modifier.size(28.dp))
            }
            if (detail != null && !detail.isRoom) {
                AgentMark(detail.agent, size = 26.dp)
                Spacer(Modifier.width(7.dp))
            }
            Column(Modifier.weight(1f)) {
                Text(
                    detail?.title?.ifBlank { stringResource(R.string.new_chat) } ?: stringResource(R.string.loading),
                    style = OrcaType.headline.copy(textDirection = TextDirection.Content),
                    color = colors.text,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                if (detail != null) {
                    val sub = buildList {
                        if (!detail.isRoom && !detail.agentName.isNullOrBlank()) add(detail.agentName)
                        if (detail.workspace.isNotBlank() && detail.workspace != "~") add(detail.workspace)
                        detail.contextPercent?.let { add(stringResource(R.string.context_usage, it)) }
                    }.joinToString(" · ")
                    if (sub.isNotBlank()) {
                        Text(sub, style = OrcaType.caption, color = colors.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
            if (detail != null) {
                Box(
                    Modifier.size(34.dp).clip(CircleShape).clickable(onClick = onTogglePin),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        Icons.Rounded.PushPin,
                        stringResource(if (isPinned) R.string.unpin_chat else R.string.pin_chat),
                        tint = if (isPinned) colors.live else colors.secondary,
                        modifier = Modifier.size(18.dp),
                    )
                }
                Box(
                    Modifier.size(34.dp).clip(CircleShape).clickable {
                        showSearch = !showSearch
                        if (!showSearch) searchQuery = ""
                    },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        Icons.Rounded.Search,
                        stringResource(R.string.chat_search_hint),
                        tint = if (showSearch) colors.live else colors.secondary,
                        modifier = Modifier.size(19.dp),
                    )
                }
                if (detail.workspacePath.isNotBlank()) {
                    Box(
                        Modifier.size(34.dp).clip(CircleShape).clickable { showFilesDialog = true },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(
                            Icons.Rounded.FolderOpen,
                            stringResource(R.string.files_title),
                            tint = colors.secondary,
                            modifier = Modifier.size(19.dp),
                        )
                    }
                }
                SpinningRefreshButton(
                    refreshing = refreshing,
                    tint = colors.secondary,
                    size = 34.dp,
                    iconSize = 19.dp,
                    onClick = onRefresh,
                )
                Box {
                    val ruleOn = !detail.isRoom && detail.autoContinue?.enabled == true
                    Box(Modifier.size(34.dp).clip(CircleShape).clickable { menuExpanded = true }, contentAlignment = Alignment.Center) {
                        Icon(Icons.Rounded.MoreVert, null, tint = if (ruleOn) colors.ok else colors.secondary, modifier = Modifier.size(20.dp))
                    }
                    DropdownMenu(expanded = menuExpanded, onDismissRequest = { menuExpanded = false }, containerColor = colors.surface) {
                        DropdownMenuItem(
                            text = { Text(stringResource(R.string.jump_my_messages), color = colors.text) },
                            leadingIcon = { Icon(Icons.AutoMirrored.Rounded.FormatListBulleted, null, tint = colors.text) },
                            onClick = { menuExpanded = false; showMyMessages = true },
                        )
                        if (detail.live) {
                            if (detail.isRoom) {
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.room_settings), color = colors.text) },
                                    leadingIcon = { Icon(Icons.Rounded.Tune, null, tint = colors.text) },
                                    onClick = { menuExpanded = false; showRoomSettings = true },
                                )
                            } else {
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.auto_continue), color = if (ruleOn) colors.ok else colors.text) },
                                    leadingIcon = { Icon(Icons.Rounded.Autorenew, null, tint = if (ruleOn) colors.ok else colors.text) },
                                    onClick = { menuExpanded = false; showAutoContinue = true },
                                )
                            }
                            if (!detail.directCodex) {
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.add_agent), color = colors.text) },
                                    leadingIcon = { Icon(Icons.Rounded.GroupAdd, null, tint = colors.text) },
                                    onClick = { menuExpanded = false; showAddAgent = true },
                                )
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.rename), color = colors.text) },
                                    leadingIcon = { Icon(Icons.Rounded.Edit, null, tint = colors.text) },
                                    onClick = { menuExpanded = false; showRename = true },
                                )
                            }
                            if (detail.isRoom) {
                                DropdownMenuItem(
                                    text = { Text(stringResource(R.string.delete_room), color = colors.danger) },
                                    leadingIcon = { Icon(Icons.Rounded.Delete, null, tint = colors.danger) },
                                    onClick = { menuExpanded = false; showDelete = true },
                                )
                            }
                        }
                    }
                }
            }
        }
        OrcaDivider(0.dp)

        // Inline In-Chat Search Bar
        if (showSearch && detail != null) {
            Row(
                Modifier.fillMaxWidth().background(colors.surface)
                    .padding(horizontal = 10.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                Row(
                    Modifier.weight(1f).clip(RoundedCornerShape(10.dp)).background(colors.raised)
                        .padding(horizontal = 10.dp, vertical = 7.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(Icons.Rounded.Search, null, tint = colors.tertiary, modifier = Modifier.size(16.dp))
                    Spacer(Modifier.width(6.dp))
                    Box(Modifier.weight(1f)) {
                        if (searchQuery.isEmpty()) {
                            Text(stringResource(R.string.chat_search_hint), style = OrcaType.footnote, color = colors.tertiary)
                        }
                        BasicTextField(
                            value = searchQuery,
                            onValueChange = { searchQuery = it },
                            singleLine = true,
                            textStyle = OrcaType.footnote.copy(color = colors.text, textDirection = TextDirection.Content),
                            cursorBrush = SolidColor(colors.live),
                            modifier = Modifier.fillMaxWidth(),
                        )
                    }
                    if (searchQuery.isNotBlank()) {
                        Text(
                            if (searchMatches.isEmpty()) stringResource(R.string.chat_search_no_match)
                            else "${searchCursor + 1}/${searchMatches.size}",
                            style = OrcaType.caption,
                            color = if (searchMatches.isEmpty()) colors.danger else colors.secondary,
                        )
                    }
                }
                Box(
                    Modifier.size(30.dp).clip(CircleShape).background(colors.raised)
                        .clickable(enabled = searchMatches.isNotEmpty()) {
                            searchCursor = if (searchCursor <= 0) searchMatches.lastIndex else searchCursor - 1
                            searchMatches.getOrNull(searchCursor)?.let { target ->
                                scope.launch { runCatching { listState.animateScrollToItem(target) } }
                            }
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Rounded.KeyboardArrowUp, null, tint = colors.text, modifier = Modifier.size(18.dp))
                }
                Box(
                    Modifier.size(30.dp).clip(CircleShape).background(colors.raised)
                        .clickable(enabled = searchMatches.isNotEmpty()) {
                            searchCursor = if (searchCursor >= searchMatches.lastIndex) 0 else searchCursor + 1
                            searchMatches.getOrNull(searchCursor)?.let { target ->
                                scope.launch { runCatching { listState.animateScrollToItem(target) } }
                            }
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Rounded.KeyboardArrowDown, null, tint = colors.text, modifier = Modifier.size(18.dp))
                }
                Box(
                    Modifier.size(30.dp).clip(CircleShape).background(colors.raised)
                        .clickable { showMyMessages = true },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.AutoMirrored.Rounded.FormatListBulleted, stringResource(R.string.jump_my_messages), tint = colors.secondary, modifier = Modifier.size(17.dp))
                }
                Box(
                    Modifier.size(30.dp).clip(CircleShape)
                        .clickable { showSearch = false; searchQuery = "" },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Rounded.Close, stringResource(R.string.close), tint = colors.secondary, modifier = Modifier.size(17.dp))
                }
            }
            OrcaDivider(0.dp)
        }

        // Room Members Strip
        if (detail != null && detail.isRoom && detail.participants.isNotEmpty()) {
            Row(
                Modifier.fillMaxWidth().background(colors.surface)
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                detail.participants.forEach { m ->
                    val isLead = detail.roomMode == "team" && m.role == "lead"
                    Row(
                        Modifier.clip(RoundedCornerShape(10.dp))
                            .background(if (m.active) colors.raised else colors.background)
                            .border(0.6.dp, if (m.editing) colors.live else colors.separator, RoundedCornerShape(10.dp))
                            .clickable { onEnsureModels(m.agent); editingMember = m }
                            .padding(horizontal = 10.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        AgentMark(m.agent, size = 18.dp)
                        Text(m.name, style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium), color = if (m.active) colors.text else colors.tertiary)
                        if (isLead) Text(stringResource(R.string.role_lead), style = OrcaType.caption.copy(fontWeight = FontWeight.Bold), color = colors.text)
                        if (m.working) CircularProgressIndicator(Modifier.size(12.dp), strokeWidth = 1.8.dp, color = colors.live)
                        if (m.editing) Text(stringResource(R.string.editing), style = OrcaType.caption, color = colors.live)
                        else if (m.turnState == "limit") Text(stringResource(R.string.state_limit), style = OrcaType.caption, color = colors.danger)
                        else if (m.turnState == "failed") Text(stringResource(R.string.state_failed), style = OrcaType.caption, color = colors.danger)
                    }
                }
            }
            OrcaDivider(0.dp)
        }

        // Main Transcript
        if (detail == null && loading) {
            Box(Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                CircularProgressIndicator(Modifier.size(28.dp), strokeWidth = 2.5.dp, color = colors.ink)
            }
        } else if (detail != null) {
            LazyColumn(
                state = listState,
                modifier = Modifier.weight(1f).fillMaxWidth(),
                contentPadding = PaddingValues(horizontal = 14.dp, vertical = 14.dp),
                verticalArrangement = Arrangement.spacedBy(14.dp),
            ) {
                itemsIndexed(
                    transcriptRows,
                    key = { idx, row ->
                        when (row) {
                            is TranscriptRow.DayDivider -> "day_${row.key}_$idx"
                            is TranscriptRow.Item -> "${row.itemIndex}_${row.item.id}_${row.item.type}"
                        }
                    },
                ) { rowIdx, row ->
                    when (row) {
                        is TranscriptRow.DayDivider -> {
                            val label = fmtDayDivider(
                                ms = row.at,
                                todayLabel = stringResource(R.string.group_today),
                                yesterdayLabel = stringResource(R.string.group_yesterday),
                            )
                            Row(
                                Modifier.fillMaxWidth().padding(vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                Box(Modifier.weight(1f).height(0.6.dp).background(colors.separator))
                                Box(
                                    Modifier.clip(RoundedCornerShape(12.dp)).background(colors.raised)
                                        .padding(horizontal = 10.dp, vertical = 3.dp),
                                ) {
                                    Text(label, style = OrcaType.caption.copy(fontWeight = FontWeight.Medium), color = colors.secondary)
                                }
                                Box(Modifier.weight(1f).height(0.6.dp).background(colors.separator))
                            }
                        }
                        is TranscriptRow.Item -> {
                            val isSearchHit = rowIdx in searchMatches
                            val isFocusedHit = rowIdx == focusedMatchRow
                            val wrapMod = if (isFocusedHit) {
                                Modifier.clip(RoundedCornerShape(14.dp)).border(1.6.dp, colors.warn, RoundedCornerShape(14.dp))
                            } else if (isSearchHit) {
                                Modifier.clip(RoundedCornerShape(14.dp)).border(0.9.dp, colors.warn.copy(alpha = 0.55f), RoundedCornerShape(14.dp))
                            } else {
                                Modifier
                            }
                            Box(wrapMod) {
                                TranscriptItemCard(
                                    item = row.item,
                                    defaultAgent = detail.agent,
                                    defaultSessionId = detail.sessionId,
                                    workspacePath = detail.workspacePath,
                                    busy = busy || detail.working,
                                    onDoIdeas = onDoIdeas,
                                    onLoadVisual = onLoadVisual,
                                    onLoadChatImage = onLoadChatImage,
                                    onLoadChatFile = onLoadChatFile,
                                    onToast = onVoiceToast,
                                    onCopied = onCopied,
                                    onQuote = if (detail.live && !detail.readOnly && row.item.text.isNotBlank()) {
                                        {
                                            val author = if (row.item.role == "user") "" else (row.item.agentName ?: row.item.agent ?: detail.agentName.orEmpty())
                                            val excerpt = row.item.text.trim().take(280)
                                            quotedExcerpt = author to excerpt
                                        }
                                    } else null,
                                    onBranch = {
                                        val prompt = buildBranchHandoffPrompt(detail, row.itemIndex)
                                        onVoiceToast(branchReadyToast)
                                        onBranchMessage(prompt, detail.workspacePath.ifBlank { null }, detail.agent)
                                    },
                                )
                            }
                        }
                    }
                }

                // Inline Pending Approvals & Questions
                items(detail.pendingPrompts, key = { "prompt_${it.sessionId}_${it.itemId}_${it.revision}" }) { prompt ->
                    PromptCard(
                        prompt = prompt,
                        busy = busy,
                        onApprove = { optId -> onRespondApproval(prompt.sessionId, prompt.itemId, prompt.revision, optId) },
                        onAnswer = { answers -> onRespondQuestion(prompt.sessionId, prompt.itemId, prompt.revision, answers) },
                    )
                }
            }

            // Bottom Action Dock (Status + Room Workflow Actions + Queue + Composer)
            Column(Modifier.fillMaxWidth().background(colors.surface)) {
                OrcaDivider(0.dp)

                // Working / Workflow / Archive Action Strip
                ActionStatusBar(
                    detail = detail,
                    busy = busy,
                    onStop = onStop,
                    onRoomAction = onRoomAction,
                    onClearAuto = onClearAutoContinue,
                    onContinueArchive = {
                        onContinueArchive(detail.handoffPrompt.orEmpty(), detail.workspacePath.ifBlank { null }, detail.agent)
                    },
                )

                // Local Offline Outbox Entries (waiting for reconnect)
                if (chatOutbox.isNotEmpty()) {
                    Column(Modifier.padding(horizontal = 12.dp, vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        chatOutbox.forEach { entry ->
                            Row(
                                Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(colors.warnBg)
                                    .padding(horizontal = 10.dp, vertical = 7.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Icon(Icons.Rounded.CloudOff, null, tint = colors.warn, modifier = Modifier.size(15.dp))
                                Column(Modifier.weight(1f)) {
                                    Text(stringResource(R.string.outbox_waiting), style = OrcaType.caption.copy(fontWeight = FontWeight.SemiBold), color = colors.warn)
                                    Text(entry.text, style = OrcaType.footnote, color = colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                                Text(
                                    stringResource(R.string.outbox_retry_now),
                                    style = OrcaType.caption.copy(fontWeight = FontWeight.SemiBold),
                                    color = colors.live,
                                    modifier = Modifier.clickable { onRetryOutbox(entry.id) },
                                )
                                Text(
                                    stringResource(R.string.remove),
                                    style = OrcaType.caption,
                                    color = colors.danger,
                                    modifier = Modifier.clickable { onCancelOutbox(entry.id) },
                                )
                            }
                        }
                    }
                }

                // Queued Messages
                if (detail.queuedMessages.isNotEmpty()) {
                    Column(Modifier.padding(horizontal = 12.dp, vertical = 4.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        detail.queuedMessages.forEach { q ->
                            Row(
                                Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(colors.raised)
                                    .padding(horizontal = 10.dp, vertical = 6.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                Text(stringResource(R.string.queued_label), style = OrcaType.caption, color = colors.tertiary)
                                Text(q.text, style = OrcaType.footnote, color = colors.text, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f))
                                Text(stringResource(R.string.send_now), style = OrcaType.caption.copy(fontWeight = FontWeight.SemiBold), color = colors.live, modifier = Modifier.clickable { onSendQueuedNow(q.id) })
                                Text(stringResource(R.string.remove), style = OrcaType.caption, color = colors.danger, modifier = Modifier.clickable { onCancelQueued(q.id) })
                            }
                        }
                    }
                }

                // Composer (for live chats/rooms)
                if (detail.live && !detail.readOnly) {
                    // Single-chat quick agent/model strip
                    if (!detail.isRoom) {
                        val availAgents = appState.agents.filter { it.available }
                        val catalog = models[effectiveAgent]
                        Row(
                            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())
                                .padding(horizontal = 12.dp, vertical = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            if (availAgents.size > 1) {
                                CompactPicker(
                                    text = availAgents.firstOrNull { it.id == effectiveAgent }?.name ?: effectiveAgent,
                                    options = availAgents.map { it.id to it.name },
                                    onPick = { selAgent = it; selModel = ""; selEffort = "" },
                                )
                            }
                            if (catalog != null && !catalog.fixedModel && catalog.models.isNotEmpty()) {
                                val activeModel = selModel.ifBlank { detail.model.orEmpty() }
                                CompactPicker(
                                    text = catalog.models.firstOrNull { it.id == activeModel }?.label
                                        ?: activeModel.ifBlank { stringResource(R.string.default_choice) },
                                    options = listOf("" to stringResource(R.string.default_choice)) + catalog.models.map { it.id to it.label },
                                    onPick = { selModel = it; selEffort = "" },
                                )
                                val mObj = catalog.models.firstOrNull { it.id == activeModel } ?: catalog.models.firstOrNull { it.isDefault }
                                if (mObj != null && mObj.efforts.isNotEmpty()) {
                                    val activeEff = selEffort.ifBlank { detail.effort.orEmpty() }
                                    CompactPicker(
                                        text = mObj.efforts.firstOrNull { it.value == activeEff }?.label
                                            ?: activeEff.ifBlank { stringResource(R.string.effort_label) },
                                        options = listOf("" to stringResource(R.string.default_choice)) + mObj.efforts.map { it.value to it.label },
                                        onPick = { selEffort = it },
                                    )
                                }
                            }
                        }
                    }

                    // @Mention picker bar for rooms
                    if (showMentionPicker && detail.isRoom) {
                        Row(
                            Modifier.fillMaxWidth().horizontalScroll(rememberScrollState())
                                .padding(horizontal = 12.dp, vertical = 4.dp),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            detail.participants.forEach { p ->
                                Box(
                                    Modifier.clip(RoundedCornerShape(8.dp)).background(colors.raised)
                                        .clickable {
                                            inputText = if (inputText.isBlank()) "@${p.name} " else "$inputText @${p.name} "
                                            showMentionPicker = false
                                        }
                                        .padding(horizontal = 10.dp, vertical = 6.dp),
                                ) {
                                    Text("@${p.name}", style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium), color = colors.agentColor(p.agent))
                                }
                            }
                        }
                    }

                    // Active voice status banner (Android live or PC recording / fallback)
                    if (voiceState !is VoiceUiState.Idle) {
                        VoiceStatusBanner(
                            state = voiceState,
                            onStop = voice.controller::stop,
                            onCancel = voice.controller::cancel,
                            onRetryPc = voice.controller::retryPcTranscription,
                            onUseAndroid = { voice.controller.startAndroidDirectly(isBackup = true) },
                            onDiscard = voice.controller::discardKeptRecording,
                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp),
                        )
                    }

                    // Active Quote Preview Card
                    if (quotedExcerpt != null) {
                        val (qAuthor, qText) = quotedExcerpt!!
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 4.dp)
                                .clip(RoundedCornerShape(10.dp)).background(colors.raised)
                                .border(0.6.dp, colors.live.copy(alpha = 0.45f), RoundedCornerShape(10.dp))
                                .padding(horizontal = 10.dp, vertical = 7.dp),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Icon(Icons.Rounded.FormatQuote, null, tint = colors.live, modifier = Modifier.size(16.dp))
                            Column(Modifier.weight(1f)) {
                                Text(
                                    if (qAuthor.isNotBlank()) "${stringResource(R.string.quoting_label)} · $qAuthor"
                                    else stringResource(R.string.quoting_label),
                                    style = OrcaType.caption.copy(fontWeight = FontWeight.SemiBold),
                                    color = colors.live,
                                )
                                Text(
                                    qText,
                                    style = OrcaType.caption.copy(textDirection = TextDirection.Content),
                                    color = colors.secondary,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                            Icon(
                                Icons.Rounded.Close,
                                stringResource(R.string.clear_quote),
                                tint = colors.tertiary,
                                modifier = Modifier.size(17.dp).clickable { quotedExcerpt = null },
                            )
                        }
                    }

                    // Uploaded Attachment Chips
                    if (attachments.isNotEmpty() || attachmentPicker.uploading) {
                        AttachmentChipsStrip(
                            attachments = attachments,
                            uploading = attachmentPicker.uploading,
                            onRemove = { path -> attachments.removeAll { it.path == path } },
                            modifier = Modifier.padding(horizontal = 12.dp, vertical = 4.dp),
                        )
                    }

                    // Text Input + Attach + Mic + Send
                    Row(
                        Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.Bottom,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        if (detail.isRoom) {
                            Box(
                                Modifier.size(38.dp).clip(CircleShape).background(colors.raised)
                                    .clickable { showMentionPicker = !showMentionPicker },
                                contentAlignment = Alignment.Center,
                            ) {
                                Icon(Icons.Rounded.AlternateEmail, stringResource(R.string.mention_who), tint = colors.secondary, modifier = Modifier.size(20.dp))
                            }
                        }
                        AttachButtonWithMenu(binding = attachmentPicker, enabled = !busy)
                        Box(
                            Modifier.weight(1f).clip(RoundedCornerShape(18.dp)).background(colors.raised)
                                .padding(horizontal = 14.dp, vertical = 10.dp),
                        ) {
                            if (inputText.isEmpty()) {
                                Text(
                                    stringResource(if (detail.isRoom) R.string.room_placeholder else R.string.chat_placeholder),
                                    style = OrcaType.callout,
                                    color = colors.tertiary,
                                )
                            }
                            BasicTextField(
                                value = inputText,
                                onValueChange = { inputText = it },
                                textStyle = OrcaType.callout.copy(color = colors.text, textDirection = TextDirection.Content),
                                cursorBrush = SolidColor(colors.live),
                                maxLines = 5,
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                        VoiceMicButton(
                            state = voiceState,
                            enabled = !busy,
                            onClick = voice.onMicTap,
                        )
                        val canSend = (inputText.isNotBlank() || attachments.isNotEmpty()) && !busy && !attachmentPicker.uploading
                        Box(
                            Modifier.size(40.dp).clip(CircleShape)
                                .background(if (canSend) colors.ink else colors.raised)
                                .clickable(enabled = canSend) {
                                    val msg = composeWithQuote(quotedExcerpt, inputText)
                                    val attPaths = attachments.map { it.path }
                                    if (detail.isRoom) {
                                        val mentioned = extractRoomMentions(msg, detail.participants)
                                        onSendRoom(msg, mentioned.ifEmpty { null }, attPaths)
                                    } else {
                                        onSendSingle(
                                            msg,
                                            selAgent.ifBlank { null },
                                            selModel.ifBlank { null },
                                            selEffort.ifBlank { null },
                                            attPaths,
                                        )
                                    }
                                    inputText = ""
                                    quotedExcerpt = null
                                    attachments.clear()
                                    showMentionPicker = false
                                },
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                Icons.Rounded.ArrowUpward,
                                stringResource(R.string.send),
                                tint = if (canSend) colors.onInk else colors.tertiary,
                                modifier = Modifier.size(21.dp),
                            )
                        }
                    }
                }
            }
        }
    }

    // Dialogs & Sheets
    if (showRename && detail != null) {
        var newName by remember { mutableStateOf(detail.title) }
        OrcaAlertPanel(
            title = stringResource(R.string.rename_title),
            cancel = stringResource(R.string.cancel),
            confirm = stringResource(R.string.save),
            confirmEnabled = newName.isNotBlank(),
            onCancel = { showRename = false },
            onConfirm = { showRename = false; onRename(newName.trim()) },
        ) {
            Spacer(Modifier.height(12.dp))
            OutlinedTextField(
                value = newName,
                onValueChange = { newName = it },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
        }
    }

    if (showDelete && detail != null) {
        OrcaAlertPanel(
            title = stringResource(R.string.delete_room_title, detail.title),
            message = stringResource(R.string.delete_room_body),
            cancel = stringResource(R.string.cancel),
            confirm = stringResource(R.string.delete_room),
            confirmColor = colors.danger,
            onCancel = { showDelete = false },
            onConfirm = { showDelete = false; onDeleteRoom() },
        )
    }

    if (showRoomSettings && detail != null && detail.isRoom) {
        RoomSettingsDialog(
            detail = detail,
            onSetMode = onSetRoomMode,
            onSetChain = onSetRoomChain,
            onDismiss = { showRoomSettings = false },
        )
    }

    if (editingMember != null && detail != null && detail.isRoom) {
        MemberEditDialog(
            member = editingMember!!,
            detail = detail,
            catalog = models[editingMember!!.agent],
            onUpdate = { action, m, e, active, role ->
                onUpdateParticipant(action, editingMember!!.agent, m, e, active, role)
                editingMember = null
            },
            onDismiss = { editingMember = null },
        )
    }

    if (showAddAgent && detail != null) {
        AddAgentDialog(
            detail = detail,
            available = appState.agents.filter { it.available },
            models = models,
            onEnsureModels = onEnsureModels,
            onConfirm = { agent, m, e ->
                showAddAgent = false
                if (detail.isRoom) onUpdateParticipant("add", agent, m, e, true, "advisor")
                else onPromoteToRoom(agent, m, e)
            },
            onDismiss = { showAddAgent = false },
        )
    }

    if (showAutoContinue && detail != null && !detail.isRoom) {
        AutoContinueDialog(
            detail = detail,
            available = appState.agents.filter { it.available && it.id != detail.agent },
            onSave = { mode, backup, prompt, awake ->
                showAutoContinue = false
                onSaveAutoContinue(mode, backup, null, null, prompt, awake, 3)
            },
            onClear = { showAutoContinue = false; onClearAutoContinue() },
            onDismiss = { showAutoContinue = false },
        )
    }

    if (showMyMessages && detail != null) {
        MyMessagesJumpDialog(
            rows = transcriptRows,
            onJump = { rowIdx ->
                showMyMessages = false
                scope.launch { runCatching { listState.animateScrollToItem(rowIdx) } }
            },
            onDismiss = { showMyMessages = false },
        )
    }

    if (showFilesDialog && detail != null) {
        SessionFilesDialog(
            onLoad = onLoadSessionFiles,
            onPickFile = { entry -> previewFileEntry = entry },
            onDismiss = { showFilesDialog = false },
        )
    }

    if (previewFileEntry != null && detail != null) {
        SessionFilePreviewDialog(
            entry = previewFileEntry!!,
            onLoadPreview = { onReadSessionFile(previewFileEntry!!.relativePath.ifBlank { previewFileEntry!!.path }) },
            onLoadChatImage = onLoadChatImage,
            onDismiss = { previewFileEntry = null },
        )
    }
}

@Composable
private fun TranscriptItemCard(
    item: ChatItem,
    defaultAgent: String?,
    defaultSessionId: String?,
    workspacePath: String?,
    busy: Boolean,
    onDoIdeas: (String, List<Int>) -> Unit,
    onLoadVisual: suspend (kind: String, sessionId: String?, file: String?, src: String?, theme: String, visualId: String) -> Result<VisualDocument>,
    onLoadChatImage: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<ChatImageData>,
    onLoadChatFile: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<DownloadedChatFile>,
    onToast: (String) -> Unit,
    onCopied: () -> Unit,
    onQuote: (() -> Unit)? = null,
    onBranch: (() -> Unit)? = null,
) {
    val colors = LocalOrcaColors.current
    val clipboard = LocalClipboardManager.current
    val effectiveSessionId = item.sessionId ?: defaultSessionId

    when {
        item.type == "divider" -> {
            Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Box(Modifier.weight(1f).height(0.6.dp).background(colors.separator))
                Text("… ${item.hiddenCount} …", style = OrcaType.caption, color = colors.tertiary)
                Box(Modifier.weight(1f).height(0.6.dp).background(colors.separator))
            }
        }
        item.type == "compaction" -> {
            val label = when {
                item.idle && item.at > 0L -> stringResource(R.string.compacted_idle_at, fmtTimeShort(item.at))
                item.idle -> stringResource(R.string.compacted_idle)
                else -> stringResource(R.string.compacted_manual)
            }
            Row(Modifier.fillMaxWidth().padding(vertical = 4.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Box(Modifier.weight(1f).height(0.6.dp).background(colors.separator))
                Text(
                    label,
                    style = OrcaType.caption,
                    color = colors.tertiary,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.padding(horizontal = 4.dp),
                )
                Box(Modifier.weight(1f).height(0.6.dp).background(colors.separator))
            }
        }
        item.type == "activity" -> {
            ActivityGroupRow(
                item = item,
                sessionId = effectiveSessionId,
                workspacePath = workspacePath,
                onLoadChatImage = onLoadChatImage,
            )
        }
        item.type == "progress" -> {
            if (item.text.isNotBlank()) {
                Column(
                    Modifier.fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(colors.surface.copy(alpha = 0.72f))
                        .padding(horizontal = 13.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    MarkdownBlock(
                        text = item.text,
                        sessionId = effectiveSessionId,
                        workspacePath = workspacePath,
                        onLoadVisual = onLoadVisual,
                        onLoadChatImage = onLoadChatImage,
                        onLoadChatFile = onLoadChatFile,
                        onToast = onToast,
                        onCopied = onCopied,
                    )
                    if (item.at > 0L) {
                        Text(
                            fmtTimeShort(item.at),
                            style = OrcaType.caption,
                            color = colors.tertiary,
                            modifier = Modifier.align(Alignment.End),
                        )
                    }
                }
            }
        }
        item.type == "note" -> {
            Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(colors.dangerBg).padding(12.dp)) {
                Text(item.text, style = OrcaType.footnote, color = colors.danger)
            }
        }
        item.type == "stage" && item.ideas.isNotEmpty() -> {
            IdeasCard(item, busy, onDoIdeas)
        }
        item.type == "stage" -> {
            val tone = when (item.stage) {
                "approved", "completed", "plan_agreed", "vote_result" -> colors.ok
                "agent_failed", "limit_paused", "stop_failed" -> colors.danger
                else -> colors.secondary
            }
            val label = listOfNotNull(item.stage?.replace('_', ' '), item.agentName, item.text.takeIf { it.isNotBlank() })
                .joinToString(" · ")
            Row(Modifier.fillMaxWidth().padding(vertical = 2.dp), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                Box(Modifier.weight(1f).height(0.6.dp).background(colors.separator))
                Text(label, style = OrcaType.caption, color = tone, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Box(Modifier.weight(1f).height(0.6.dp).background(colors.separator))
            }
        }
        item.role == "user" -> {
            Column(
                Modifier.fillMaxWidth(),
                horizontalAlignment = Alignment.End,
                verticalArrangement = Arrangement.spacedBy(3.dp),
            ) {
                Column(
                    Modifier.fillMaxWidth(0.86f).clip(RoundedCornerShape(16.dp, 16.dp, 4.dp, 16.dp))
                        .background(colors.raised).padding(horizontal = 14.dp, vertical = 10.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    if (item.text.isNotBlank()) {
                        MarkdownBlock(
                            text = item.text,
                            textColor = colors.text,
                            sessionId = effectiveSessionId,
                            workspacePath = workspacePath,
                            onLoadVisual = onLoadVisual,
                            onLoadChatImage = onLoadChatImage,
                            onLoadChatFile = onLoadChatFile,
                            onToast = onToast,
                            onCopied = onCopied,
                        )
                    }
                    item.images.forEach { img ->
                        ChatImageCard(
                            src = img.src,
                            alt = img.alt,
                            sessionId = effectiveSessionId,
                            workspacePath = workspacePath,
                            onLoadChatImage = onLoadChatImage,
                        )
                    }
                }
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    if (item.at > 0L) {
                        Text(fmtTimeShort(item.at), style = OrcaType.caption, color = colors.tertiary)
                    }
                    if (item.text.isNotBlank()) {
                        Box(
                            Modifier.size(28.dp).clip(RoundedCornerShape(8.dp))
                                .clickable(role = Role.Button) {
                                    clipboard.setText(AnnotatedString(item.text))
                                    onCopied()
                                },
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(Icons.Rounded.ContentCopy, stringResource(R.string.copy), tint = colors.tertiary, modifier = Modifier.size(14.dp))
                        }
                    }
                    if (onQuote != null) {
                        Box(
                            Modifier.size(28.dp).clip(RoundedCornerShape(8.dp))
                                .clickable(role = Role.Button, onClick = onQuote),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(Icons.Rounded.FormatQuote, stringResource(R.string.quote_action), tint = colors.tertiary, modifier = Modifier.size(15.dp))
                        }
                    }
                    if (onBranch != null) {
                        Box(
                            Modifier.size(28.dp).clip(RoundedCornerShape(8.dp))
                                .clickable(role = Role.Button, onClick = onBranch),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(Icons.AutoMirrored.Rounded.CallSplit, stringResource(R.string.branch_from_here), tint = colors.tertiary, modifier = Modifier.size(14.dp))
                        }
                    }
                }
            }
        }
        else -> {
            val agentId = item.agent ?: defaultAgent
            val accent = colors.agentColor(agentId)
            val cardModifier = if (item.isPlan) {
                Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.surface)
                    .border(1.dp, colors.ink.copy(alpha = 0.25f), RoundedCornerShape(14.dp)).padding(14.dp)
            } else {
                Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.surface).padding(14.dp)
            }
            Column(cardModifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    AgentMark(agentId, size = 22.dp)
                    Text(
                        item.agentName ?: agentId.orEmpty(),
                        style = OrcaType.subhead.copy(fontWeight = FontWeight.SemiBold),
                        color = accent,
                    )
                    val badge = when {
                        item.verdict == "approved" -> stringResource(R.string.verdict_approved) to colors.ok
                        item.verdict == "changes" -> stringResource(R.string.verdict_changes) to colors.warn
                        item.planVerdict == "ok" -> stringResource(R.string.verdict_plan_ok) to colors.ok
                        item.planVerdict == "change" -> stringResource(R.string.verdict_plan_change) to colors.warn
                        item.isPlan -> stringResource(R.string.verdict_plan) to colors.live
                        else -> null
                    }
                    if (badge != null) {
                        Box(Modifier.clip(RoundedCornerShape(20.dp)).background(badge.second.copy(alpha = 0.16f)).padding(horizontal = 8.dp, vertical = 2.dp)) {
                            Text(badge.first, style = OrcaType.caption.copy(fontWeight = FontWeight.SemiBold), color = badge.second)
                        }
                    }
                    Spacer(Modifier.weight(1f))
                    if (item.at > 0L) Text(fmtTimeShort(item.at), style = OrcaType.caption, color = colors.tertiary)
                    if (onQuote != null) {
                        Icon(
                            Icons.Rounded.FormatQuote,
                            stringResource(R.string.quote_action),
                            tint = colors.tertiary,
                            modifier = Modifier.size(16.dp).clickable(onClick = onQuote),
                        )
                    }
                    if (onBranch != null) {
                        Icon(
                            Icons.AutoMirrored.Rounded.CallSplit,
                            stringResource(R.string.branch_from_here),
                            tint = colors.tertiary,
                            modifier = Modifier.size(15.dp).clickable(onClick = onBranch),
                        )
                    }
                    Icon(
                        Icons.Rounded.ContentCopy,
                        stringResource(R.string.copy),
                        tint = colors.tertiary,
                        modifier = Modifier.size(15.dp).clickable {
                            clipboard.setText(AnnotatedString(item.text))
                            onCopied()
                        },
                    )
                }
                if (item.text.isNotBlank()) {
                    MarkdownBlock(
                        text = item.text,
                        sessionId = effectiveSessionId,
                        workspacePath = workspacePath,
                        onLoadVisual = onLoadVisual,
                        onLoadChatImage = onLoadChatImage,
                        onLoadChatFile = onLoadChatFile,
                        onToast = onToast,
                        onCopied = onCopied,
                    )
                }
                item.images.forEach { img ->
                    ChatImageCard(
                        src = img.src,
                        alt = img.alt,
                        sessionId = effectiveSessionId,
                        workspacePath = workspacePath,
                        onLoadChatImage = onLoadChatImage,
                    )
                }
            }
        }
    }
}

@Composable
private fun formatActivitySummary(item: ChatItem): String {
    val c = item.activityCounts ?: ActivityCounts()
    val parts = buildList {
        if (c.commands > 0) {
            add(
                when {
                    c.commands == 1 -> stringResource(R.string.act_cmd_1)
                    c.commands == 2 -> stringResource(R.string.act_cmd_2)
                    c.commands <= 10 -> stringResource(R.string.act_cmd_few, c.commands)
                    else -> stringResource(R.string.act_cmd_many, c.commands)
                },
            )
        }
        if (c.reads > 0) {
            add(
                when {
                    c.reads == 1 && item.activityFiles.size == 1 -> stringResource(R.string.act_read_one, item.activityFiles.first())
                    c.reads == 1 -> stringResource(R.string.act_read_1)
                    c.reads == 2 -> stringResource(R.string.act_read_2)
                    c.reads <= 10 -> stringResource(R.string.act_read_few, c.reads)
                    else -> stringResource(R.string.act_read_many, c.reads)
                },
            )
        }
        if (c.edits > 0) {
            add(
                when {
                    c.edits == 1 -> stringResource(R.string.act_edit_1)
                    c.edits == 2 -> stringResource(R.string.act_edit_2)
                    c.edits <= 10 -> stringResource(R.string.act_edit_few, c.edits)
                    else -> stringResource(R.string.act_edit_many, c.edits)
                },
            )
        }
        if (c.searches > 0) {
            add(
                when (c.searches) {
                    1 -> stringResource(R.string.act_search_1)
                    2 -> stringResource(R.string.act_search_2)
                    else -> stringResource(R.string.act_search_many, c.searches)
                },
            )
        }
        if (c.stoppedTasks > 0) {
            add(
                if (c.stoppedTasks == 1) stringResource(R.string.act_stopped_1)
                else stringResource(R.string.act_stopped_many, c.stoppedTasks),
            )
        }
        if (c.agents > 0) {
            add(
                if (c.agents == 1) stringResource(R.string.act_agent_1)
                else stringResource(R.string.act_agent_many, c.agents),
            )
        }
        if (c.other > 0) {
            add(
                when {
                    c.other == 1 -> stringResource(R.string.act_other_1)
                    c.other == 2 -> stringResource(R.string.act_other_2)
                    c.other <= 10 -> stringResource(R.string.act_other_few, c.other)
                    else -> stringResource(R.string.act_other_many, c.other)
                },
            )
        }
        if (c.failed > 0) add(stringResource(R.string.act_failed, c.failed))
    }
    if (parts.isEmpty()) return if (item.running) stringResource(R.string.act_working) else ""
    return parts.joinToString(stringResource(R.string.act_sep))
}

@Composable
private fun ActivityGroupRow(
    item: ChatItem,
    sessionId: String?,
    workspacePath: String?,
    onLoadChatImage: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<ChatImageData>,
) {
    val colors = LocalOrcaColors.current
    var expanded by rememberSaveable(item.id) { mutableStateOf(false) }
    val summary = formatActivitySummary(item)
    val previewImages = item.images.takeLast(3)
    val extraCount = (item.images.size - 3).coerceAtLeast(0)

    Column(Modifier.fillMaxWidth().padding(vertical = 2.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(
            Modifier.fillMaxWidth()
                .clip(RoundedCornerShape(10.dp))
                .clickable(enabled = item.activitySteps.isNotEmpty() || item.images.size > 3) { expanded = !expanded }
                .padding(horizontal = 4.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Row(
                Modifier.weight(1f),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                if (item.running) {
                    CircularProgressIndicator(Modifier.size(13.dp), strokeWidth = 1.8.dp, color = colors.live)
                }
                Text(
                    summary,
                    style = OrcaType.footnote,
                    color = colors.secondary,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f, fill = false),
                )
                if (item.activitySteps.isNotEmpty() || item.images.size > 3) {
                    Icon(
                        Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                        null,
                        tint = colors.tertiary,
                        modifier = Modifier.size(16.dp).rotate(if (expanded) 90f else 0f),
                    )
                }
            }
            if (item.at > 0L) {
                Text(fmtTimeShort(item.at), style = OrcaType.caption, color = colors.tertiary)
            }
            if (previewImages.isNotEmpty()) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    if (extraCount > 0) {
                        Text(
                            "+$extraCount",
                            style = OrcaType.caption.copy(fontWeight = FontWeight.Medium),
                            color = colors.tertiary,
                            modifier = Modifier.padding(end = 2.dp),
                        )
                    }
                    previewImages.forEach { im ->
                        ChatImageThumb(
                            src = im.src,
                            alt = im.alt,
                            sessionId = sessionId,
                            workspacePath = workspacePath,
                            size = 34.dp,
                            onLoadChatImage = onLoadChatImage,
                        )
                    }
                }
            }
        }

        if (expanded && (item.activitySteps.isNotEmpty() || item.images.size > 3)) {
            Column(
                Modifier.fillMaxWidth()
                    .clip(RoundedCornerShape(10.dp))
                    .background(colors.surface)
                    .border(0.6.dp, colors.separator, RoundedCornerShape(10.dp))
                    .padding(horizontal = 12.dp, vertical = 9.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                item.activitySteps.forEach { step ->
                    Row(
                        Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        if (step.running) {
                            CircularProgressIndicator(Modifier.size(11.dp), strokeWidth = 1.6.dp, color = colors.live)
                        } else {
                            Box(
                                Modifier.size(6.dp).clip(CircleShape)
                                    .background(if (step.failed) colors.danger else colors.tertiary),
                            )
                        }
                        Text(
                            step.label.ifBlank { step.name },
                            style = OrcaType.caption.copy(textDirection = TextDirection.Content),
                            color = if (step.failed) colors.danger else colors.secondary,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                }
                if (item.images.size > 3) {
                    OrcaDivider(0.dp)
                    Row(
                        Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        item.images.forEach { im ->
                            ChatImageThumb(
                                src = im.src,
                                alt = im.alt,
                                sessionId = sessionId,
                                workspacePath = workspacePath,
                                size = 54.dp,
                                onLoadChatImage = onLoadChatImage,
                            )
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun IdeasCard(item: ChatItem, busy: Boolean, onDoIdeas: (String, List<Int>) -> Unit) {
    val colors = LocalOrcaColors.current
    val selected = remember(item.id) { mutableStateListOf<Int>() }
    val hasRemaining = item.ideas.any { !it.taken }

    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.surface)
            .border(1.dp, colors.live.copy(alpha = 0.4f), RoundedCornerShape(14.dp)).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text(stringResource(R.string.ideas_title), style = OrcaType.headline, color = colors.text)
        if (hasRemaining) Text(stringResource(R.string.ideas_hint), style = OrcaType.footnote, color = colors.secondary)
        item.ideas.forEachIndexed { idx, idea ->
            val checked = idea.taken || idx in selected
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp))
                    .clickable(enabled = !idea.taken) { if (idx in selected) selected.remove(idx) else selected.add(idx) }
                    .padding(vertical = 4.dp),
                verticalAlignment = Alignment.Top,
            ) {
                Checkbox(
                    checked = checked,
                    enabled = !idea.taken,
                    onCheckedChange = { if (idx in selected) selected.remove(idx) else selected.add(idx) },
                    colors = CheckboxDefaults.colors(checkedColor = colors.ink, checkmarkColor = colors.onInk),
                )
                Column(Modifier.weight(1f).padding(top = 6.dp), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                    Text(idea.text, style = OrcaType.callout.copy(textDirection = TextDirection.Content), color = if (idea.taken) colors.tertiary else colors.text)
                    val meta = if (idea.taken) stringResource(R.string.idea_taken) else stringResource(R.string.idea_from, idea.by.joinToString(", "))
                    Text(meta, style = OrcaType.caption, color = colors.secondary)
                    if (idea.leadAgrees != null) {
                        val leadLabel = stringResource(
                            if (idea.leadAgrees) R.string.idea_lead_for else R.string.idea_lead_against,
                            item.agentName.orEmpty(),
                        )
                        Text(
                            if (idea.leadSays.isNotBlank()) "$leadLabel: ${idea.leadSays}" else leadLabel,
                            style = OrcaType.caption,
                            color = if (idea.leadAgrees) colors.ok else colors.warn,
                        )
                    }
                }
            }
        }
        if (hasRemaining) {
            OrcaPrimaryButton(
                label = stringResource(R.string.do_ideas),
                enabled = !busy && selected.isNotEmpty(),
                onClick = { onDoIdeas(item.id, selected.toList()) },
            )
        }
    }
}

@Composable
private fun PromptCard(
    prompt: PendingPrompt,
    busy: Boolean,
    onApprove: (String) -> Unit,
    onAnswer: (JSONArray) -> Unit,
) {
    val colors = LocalOrcaColors.current
    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.surface)
            .border(1.2.dp, colors.warn, RoundedCornerShape(14.dp)).padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            AgentMark(prompt.agent, size = 22.dp)
            Text(
                stringResource(if (prompt.kind == "question") R.string.asks_you else R.string.asks_permission, prompt.agentName),
                style = OrcaType.subhead.copy(fontWeight = FontWeight.SemiBold),
                color = colors.warn,
            )
        }
        if (prompt.title.isNotBlank()) Text(prompt.title, style = OrcaType.headline, color = colors.text)
        if (prompt.body.isNotBlank()) Text(prompt.body, style = OrcaType.footnote, color = colors.secondary)
        if (!prompt.command.isNullOrBlank()) {
            Box(Modifier.fillMaxWidth().clip(RoundedCornerShape(8.dp)).background(colors.background).padding(10.dp)) {
                Text(prompt.command, style = OrcaType.mono.copy(textDirection = TextDirection.Ltr), color = colors.text)
            }
        }

        if (prompt.kind == "question" && prompt.questions.isNotEmpty()) {
            val singlePicks = remember(prompt.itemId) { mutableStateMapOf<String, String>() }
            val multiPicks = remember(prompt.itemId) { mutableStateMapOf<String, Set<String>>() }
            val customInputs = remember(prompt.itemId) { mutableStateMapOf<String, String>() }

            prompt.questions.forEach { q ->
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(q.question.ifBlank { q.header }, style = OrcaType.callout.copy(fontWeight = FontWeight.Medium), color = colors.text)
                    q.options.forEach { opt ->
                        if (q.multiSelect) {
                            val set = multiPicks[q.id].orEmpty()
                            val checked = opt.id in set
                            Row(
                                Modifier.fillMaxWidth().clickable {
                                    multiPicks[q.id] = if (checked) set - opt.id else set + opt.id
                                },
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Checkbox(checked = checked, onCheckedChange = { multiPicks[q.id] = if (checked) set - opt.id else set + opt.id })
                                Text(opt.label, style = OrcaType.callout, color = colors.text)
                            }
                        } else {
                            val selected = singlePicks[q.id] == opt.id
                            Row(
                                Modifier.fillMaxWidth().clickable { singlePicks[q.id] = opt.id },
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                RadioButton(selected = selected, onClick = { singlePicks[q.id] = opt.id }, colors = RadioButtonDefaults.colors(selectedColor = colors.live))
                                Text(opt.label, style = OrcaType.callout, color = colors.text)
                            }
                        }
                    }
                    OutlinedTextField(
                        value = customInputs[q.id].orEmpty(),
                        onValueChange = { customInputs[q.id] = it },
                        placeholder = { Text(stringResource(R.string.your_answer)) },
                        singleLine = true,
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
            OrcaPrimaryButton(
                label = stringResource(R.string.send_answer),
                enabled = !busy,
                onClick = {
                    val out = JSONArray()
                    prompt.questions.forEach { q ->
                        val custom = customInputs[q.id]?.trim().orEmpty()
                        val ids = JSONArray()
                        if (q.multiSelect) {
                            multiPicks[q.id].orEmpty().forEach { ids.put(it) }
                        } else {
                            singlePicks[q.id]?.takeIf { it.isNotBlank() }?.let { ids.put(it) }
                        }
                        if (ids.length() > 0 || custom.isNotEmpty()) {
                            val entry = JSONObject()
                                .put("questionId", q.id)
                                .put("optionIds", ids)
                            if (custom.isNotEmpty()) entry.put("other", custom)
                            out.put(entry)
                        }
                    }
                    if (out.length() > 0) onAnswer(out)
                },
            )
        } else if (prompt.options.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                prompt.options.forEachIndexed { idx, opt ->
                    OrcaPrimaryButton(
                        label = opt.label,
                        enabled = !busy,
                        container = when {
                            opt.isDanger -> colors.dangerBg
                            idx == 0 -> colors.ink
                            else -> colors.raised
                        },
                        content = when {
                            opt.isDanger -> colors.danger
                            idx == 0 -> colors.onInk
                            else -> colors.text
                        },
                        onClick = { onApprove(opt.id) },
                    )
                }
            }
        }
    }
}

@Composable
private fun ActionStatusBar(
    detail: SessionDetail,
    busy: Boolean,
    onStop: () -> Unit,
    onRoomAction: (String) -> Unit,
    onClearAuto: () -> Unit,
    onContinueArchive: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    val wf = detail.workflow

    if (!detail.live || detail.readOnly) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(stringResource(R.string.archive_note), style = OrcaType.footnote, color = colors.secondary, modifier = Modifier.weight(1f))
            Box(
                Modifier.clip(RoundedCornerShape(10.dp)).background(colors.ink)
                    .clickable(onClick = onContinueArchive).padding(horizontal = 12.dp, vertical = 8.dp),
            ) {
                Text(stringResource(R.string.continue_new), style = OrcaType.footnote.copy(fontWeight = FontWeight.SemiBold), color = colors.onInk)
            }
        }
        return
    }

    if (detail.working) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp, color = colors.live)
            Column(Modifier.weight(1f)) {
                val workingLabel = if (detail.isRoom && wf != null && wf.waitingNames.isNotEmpty()) {
                    "${stringResource(R.string.state_working)}: ${wf.waitingNames.joinToString(", ")}"
                } else {
                    stringResource(R.string.state_working)
                }
                Text(workingLabel, style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium), color = colors.live)
                if (!detail.activity.isNullOrBlank()) {
                    Text(detail.activity, style = OrcaType.caption.copy(textDirection = TextDirection.Ltr), color = colors.tertiary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            Row(
                Modifier.clip(RoundedCornerShape(10.dp)).background(colors.dangerBg)
                    .clickable(enabled = !busy, onClick = onStop)
                    .padding(horizontal = 12.dp, vertical = 7.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Icon(Icons.Rounded.Stop, null, tint = colors.danger, modifier = Modifier.size(16.dp))
                Text(stringResource(R.string.stop), style = OrcaType.footnote.copy(fontWeight = FontWeight.SemiBold), color = colors.danger)
            }
        }
        return
    }

    // Room Workflow Action Buttons (Approve Plan, Execute, Review Again, Continue)
    if (detail.isRoom && wf != null) {
        val actions = buildList {
            if (wf.awaitingUser || wf.openPlan) {
                val primaryLabel = if (detail.roomMode == "equal" && !wf.chosen.isNullOrBlank()) {
                    stringResource(R.string.let_execute, wf.chosen)
                } else {
                    stringResource(R.string.approve_plan)
                }
                add(Triple(primaryLabel, "room_execute_lead", true))
                add(Triple(stringResource(if (wf.openPlan) R.string.review_plan_again else R.string.discuss_more), "room_discuss_round", false))
            } else if (wf.canContinue) {
                add(Triple(stringResource(R.string.continue_work), "room_execute_lead", true))
            } else if (wf.canReview) {
                add(Triple(stringResource(R.string.review_again), "room_review", true))
            }
        }
        if (actions.isNotEmpty()) {
            Column(Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (wf.openPlan || wf.awaitingUser) {
                    Text(
                        stringResource(if (wf.openPlan) R.string.plan_open_hint else R.string.plan_ready_hint),
                        style = OrcaType.footnote,
                        color = colors.warn,
                    )
                }
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    actions.forEach { (label, cmd, primary) ->
                        Box(
                            Modifier.weight(1f).clip(RoundedCornerShape(10.dp))
                                .background(if (primary) colors.ink else colors.raised)
                                .clickable(enabled = !busy) { onRoomAction(cmd) }
                                .padding(vertical = 9.dp, horizontal = 10.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                label,
                                style = OrcaType.footnote.copy(fontWeight = FontWeight.SemiBold),
                                color = if (primary) colors.onInk else colors.text,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }
                }
            }
        }
    }

    // Waiting for limit reset
    if (detail.state == "waiting_reset" || wf?.waitingReset == true) {
        val resumeAt = wf?.resumeAt ?: detail.autoContinue?.resumeAt
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 14.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            StatusDot(colors.warn)
            Text(
                resumeAt?.let {
                    stringResource(
                        R.string.state_resumes_at,
                        fmtResetSmart(it, stringResource(R.string.group_today), stringResource(R.string.tomorrow_label)),
                    )
                } ?: stringResource(R.string.state_waiting_reset),
                style = OrcaType.footnote,
                color = colors.warn,
                modifier = Modifier.weight(1f),
            )
            if (!detail.isRoom) {
                Text(stringResource(R.string.dont_wait), style = OrcaType.footnote.copy(fontWeight = FontWeight.SemiBold), color = colors.danger, modifier = Modifier.clickable(onClick = onClearAuto))
            }
        }
    }
}

@Composable
private fun CompactPicker(text: String, options: List<Pair<String, String>>, onPick: (String) -> Unit) {
    val colors = LocalOrcaColors.current
    var expanded by remember { mutableStateOf(false) }
    Box {
        Box(
            Modifier.clip(RoundedCornerShape(8.dp)).background(colors.raised)
                .clickable { expanded = true }.padding(horizontal = 10.dp, vertical = 5.dp),
        ) {
            Text(text, style = OrcaType.caption.copy(textDirection = TextDirection.Ltr), color = colors.secondary, maxLines = 1)
        }
        DropdownMenu(expanded = expanded, onDismissRequest = { expanded = false }, containerColor = colors.surface) {
            options.forEach { (id, label) ->
                DropdownMenuItem(
                    text = { Text(label, style = OrcaType.callout.copy(textDirection = TextDirection.Ltr), color = colors.text) },
                    onClick = { expanded = false; onPick(id) },
                )
            }
        }
    }
}

private fun extractRoomMentions(text: String, participants: List<RoomParticipant>): List<String> {
    val lower = text.lowercase()
    return participants.filter { p ->
        lower.contains("@${p.agent.lowercase()}") || lower.contains("@${p.name.lowercase()}")
    }.map { it.agent }
}

@Composable
private fun RoomSettingsDialog(
    detail: SessionDetail,
    onSetMode: (String?, Boolean?) -> Unit,
    onSetChain: (Boolean, List<String>) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    val mode = detail.roomMode ?: "team"
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp).clip(RoundedCornerShape(18.dp))
                .background(colors.background).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Text(stringResource(R.string.room_settings), style = OrcaType.title, color = colors.text)
            OrcaSegmentedControl(
                items = listOf("team" to stringResource(R.string.mode_team), "equal" to stringResource(R.string.mode_equal), "parallel" to stringResource(R.string.mode_parallel)),
                selected = mode,
                onSelect = { onSetMode(it, null) },
            )
            if (mode != "parallel") {
                OrcaGroup {
                    OrcaSwitchRow(stringResource(R.string.auto_execute), detail.autoExecute, onChange = { onSetMode(null, it) })
                    if (mode == "team" && detail.participants.size > 1) {
                        OrcaDivider()
                        val deputies = detail.leaderChain.ifEmpty { detail.participants.filter { it.role != "lead" }.map { it.agent } }
                        OrcaSwitchRow(stringResource(R.string.chain_enable), detail.chainEnabled, onChange = { onSetChain(it, deputies) })
                    }
                }
            }
            OrcaPrimaryButton(stringResource(R.string.done), onClick = onDismiss)
        }
    }
}

@Composable
private fun MemberEditDialog(
    member: RoomParticipant,
    detail: SessionDetail,
    catalog: AgentModelsCatalog?,
    onUpdate: (action: String, model: String?, effort: String?, active: Boolean?, role: String?) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    var selModel by remember { mutableStateOf(member.model.orEmpty()) }
    var selEffort by remember { mutableStateOf(member.effort.orEmpty()) }
    val isTeamLead = detail.roomMode == "team" && member.role == "lead"

    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp).clip(RoundedCornerShape(18.dp))
                .background(colors.background).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                AgentMark(member.agent, size = 28.dp)
                Text(member.name, style = OrcaType.title, color = colors.text)
            }
            if (catalog != null && !catalog.fixedModel && catalog.models.isNotEmpty()) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    PickerChip(
                        stringResource(R.string.model_label),
                        catalog.models.firstOrNull { it.id == selModel }?.label ?: stringResource(R.string.default_choice),
                        listOf("" to stringResource(R.string.default_choice)) + catalog.models.map { it.id to it.label },
                        Modifier.weight(1f),
                    ) { selModel = it; selEffort = "" }
                    val mObj = catalog.models.firstOrNull { it.id == selModel } ?: catalog.models.firstOrNull { it.isDefault }
                    if (mObj != null && mObj.efforts.isNotEmpty()) {
                        PickerChip(
                            stringResource(R.string.effort_label),
                            mObj.efforts.firstOrNull { it.value == selEffort }?.label ?: stringResource(R.string.default_choice),
                            listOf("" to stringResource(R.string.default_choice)) + mObj.efforts.map { it.value to it.label },
                            Modifier.weight(0.75f),
                        ) { selEffort = it }
                    }
                }
                OrcaPrimaryButton(stringResource(R.string.save)) {
                    onUpdate("update", selModel.ifBlank { null }, selEffort.ifBlank { null }, null, null)
                }
            }
            OrcaGroup {
                if (!isTeamLead) {
                    OrcaSwitchRow(stringResource(R.string.takes_part), member.active) { active ->
                        onUpdate("update", null, null, active, null)
                    }
                    OrcaDivider()
                    OrcaNavRow(stringResource(if (detail.roomMode == "team") R.string.make_lead else R.string.give_work), showChevron = false) {
                        onUpdate("set_lead", null, null, true, "lead")
                    }
                }
                if (detail.participants.size > 1) {
                    if (!isTeamLead) OrcaDivider()
                    OrcaNavRow(stringResource(R.string.remove_member), labelColor = colors.danger, showChevron = false) {
                        onUpdate("remove", null, null, null, null)
                    }
                }
            }
            OrcaPrimaryButton(stringResource(R.string.close), container = colors.surface, content = colors.text, onClick = onDismiss)
        }
    }
}

@Composable
private fun AddAgentDialog(
    detail: SessionDetail,
    available: List<com.mahmoud.orcacontrol.core.model.AgentOption>,
    models: Map<String, AgentModelsCatalog>,
    onEnsureModels: (String) -> Unit,
    onConfirm: (agent: String, model: String?, effort: String?) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    val existing = if (detail.isRoom) detail.participants.map { it.agent }.toSet() else setOfNotNull(detail.agent)
    val free = available.filter { it.id !in existing }
    var chosen by remember { mutableStateOf(free.firstOrNull()?.id.orEmpty()) }
    var selModel by remember { mutableStateOf("") }
    LaunchedEffect(chosen) { if (chosen.isNotBlank()) onEnsureModels(chosen) }

    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp).clip(RoundedCornerShape(18.dp))
                .background(colors.background).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Text(stringResource(R.string.add_agent), style = OrcaType.title, color = colors.text)
            if (free.isEmpty()) {
                Text(stringResource(R.string.none), style = OrcaType.callout, color = colors.secondary)
            } else {
                PickerChip(
                    stringResource(R.string.pick_agents),
                    free.firstOrNull { it.id == chosen }?.name ?: chosen,
                    free.map { it.id to it.name },
                ) { chosen = it; selModel = "" }
                val catalog = models[chosen]
                if (catalog != null && !catalog.fixedModel && catalog.models.isNotEmpty()) {
                    PickerChip(
                        stringResource(R.string.model_label),
                        catalog.models.firstOrNull { it.id == selModel }?.label ?: stringResource(R.string.default_choice),
                        listOf("" to stringResource(R.string.default_choice)) + catalog.models.map { it.id to it.label },
                    ) { selModel = it }
                }
                OrcaPrimaryButton(stringResource(R.string.add_agent)) { onConfirm(chosen, selModel.ifBlank { null }, null) }
            }
            OrcaPrimaryButton(stringResource(R.string.cancel), container = colors.surface, content = colors.text, onClick = onDismiss)
        }
    }
}

@Composable
private fun AutoContinueDialog(
    detail: SessionDetail,
    available: List<com.mahmoud.orcacontrol.core.model.AgentOption>,
    onSave: (mode: String, backupAgent: String?, prompt: String, keepAwake: Boolean) -> Unit,
    onClear: () -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    val rule = detail.autoContinue?.takeIf { it.enabled }
    var mode by remember { mutableStateOf(rule?.mode ?: if (available.isNotEmpty()) "smart" else "wait") }
    var backup by remember { mutableStateOf(rule?.backupAgent ?: available.firstOrNull()?.id.orEmpty()) }
    var prompt by remember { mutableStateOf(rule?.prompt.orEmpty()) }
    var awake by remember { mutableStateOf(rule?.keepAwake ?: true) }

    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 20.dp).clip(RoundedCornerShape(18.dp))
                .background(colors.background).padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text(stringResource(R.string.auto_title), style = OrcaType.title, color = colors.text)
            val modes = if (available.isNotEmpty()) {
                listOf("smart" to stringResource(R.string.auto_smart), "wait" to stringResource(R.string.auto_wait), "handoff" to stringResource(R.string.auto_handoff))
            } else listOf("wait" to stringResource(R.string.auto_wait))
            OrcaSegmentedControl(modes, mode, { mode = it })
            if (mode != "wait" && available.isNotEmpty()) {
                PickerChip(stringResource(R.string.auto_backup), available.firstOrNull { it.id == backup }?.name ?: backup, available.map { it.id to it.name }) {
                    backup = it
                }
            }
            OutlinedTextField(
                value = prompt,
                onValueChange = { prompt = it },
                placeholder = { Text(stringResource(R.string.auto_prompt_hint)) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth(),
            )
            OrcaGroup { OrcaSwitchRow(stringResource(R.string.auto_keep_awake), awake, onChange = { awake = it }) }
            OrcaPrimaryButton(stringResource(if (rule != null) R.string.save else R.string.turn_on)) {
                onSave(mode, if (mode == "wait") null else backup.ifBlank { null }, prompt, awake)
            }
            if (rule != null) {
                OrcaPrimaryButton(stringResource(R.string.turn_off), container = colors.dangerBg, content = colors.danger, onClick = onClear)
            }
            OrcaPrimaryButton(stringResource(R.string.cancel), container = colors.surface, content = colors.text, onClick = onDismiss)
        }
    }
}

private fun composeWithQuote(quote: Pair<String, String>?, text: String): String {
    if (quote == null) return text.trim()
    val (_, excerpt) = quote
    val quotedLines = excerpt.trim().lines().filter { it.isNotBlank() }.take(4).joinToString("\n") { "> $it" }
    val body = text.trim()
    return if (body.isEmpty()) quotedLines else "$quotedLines\n\n$body"
}

private fun buildBranchHandoffPrompt(detail: SessionDetail, upToIndex: Int): String {
    val slice = detail.items
        .take((upToIndex + 1).coerceAtMost(detail.items.size))
        .filter { it.type == "message" && it.text.isNotBlank() }
        .takeLast(14)
    val lines = buildList {
        add("Continue from an earlier point in \"${detail.title.ifBlank { "previous conversation" }}\" (ignoring later turns):")
        add("")
        slice.forEach { m ->
            val who = if (m.role == "user") "User" else (m.agentName ?: m.agent ?: detail.agentName ?: "Assistant")
            val body = m.text.trim().let { if (it.length > 900) "${it.take(900)}…" else it }
            add("$who:\n$body")
        }
        add("")
        add("Next step:")
    }
    return lines.joinToString("\n")
}

@Composable
private fun MyMessagesJumpDialog(
    rows: List<TranscriptRow>,
    onJump: (Int) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    val myTurns = remember(rows) {
        rows.mapIndexedNotNull { idx, row ->
            if (row is TranscriptRow.Item && row.item.role == "user" && row.item.text.isNotBlank()) idx to row.item else null
        }
    }
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 32.dp)
                .heightIn(max = 540.dp).clip(RoundedCornerShape(18.dp)).background(colors.background),
        ) {
            Row(
                Modifier.fillMaxWidth().background(colors.surface).padding(horizontal = 16.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(stringResource(R.string.jump_my_messages), style = OrcaType.headline, color = colors.text, modifier = Modifier.weight(1f))
                Text(stringResource(R.string.close), style = OrcaType.callout, color = colors.live, modifier = Modifier.clickable(onClick = onDismiss))
            }
            OrcaDivider(0.dp)
            if (myTurns.isEmpty()) {
                Box(Modifier.fillMaxWidth().padding(28.dp), contentAlignment = Alignment.Center) {
                    Text(stringResource(R.string.no_my_messages), style = OrcaType.callout, color = colors.secondary)
                }
            } else {
                LazyColumn(
                    Modifier.fillMaxWidth().weight(1f, fill = false),
                    contentPadding = PaddingValues(12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    items(myTurns, key = { it.first }) { (rowIdx, item) ->
                        Column(
                            Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(colors.surface)
                                .clickable { onJump(rowIdx) }
                                .padding(horizontal = 12.dp, vertical = 10.dp),
                            verticalArrangement = Arrangement.spacedBy(4.dp),
                        ) {
                            Text(
                                item.text.trim(),
                                style = OrcaType.callout.copy(textDirection = TextDirection.Content),
                                color = colors.text,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                            )
                            if (item.at > 0L) {
                                Text(fmtTimeShort(item.at), style = OrcaType.caption, color = colors.tertiary)
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SessionFilesDialog(
    onLoad: suspend () -> Result<SessionFilesResult>,
    onPickFile: (SessionFileEntry) -> Unit,
    onDismiss: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    var loading by remember { mutableStateOf(true) }
    var result by remember { mutableStateOf<SessionFilesResult?>(null) }
    var failed by remember { mutableStateOf(false) }

    LaunchedEffect(Unit) {
        loading = true
        failed = false
        onLoad()
            .onSuccess { result = it }
            .onFailure { failed = true }
        loading = false
    }

    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 28.dp)
                .heightIn(max = 580.dp).clip(RoundedCornerShape(18.dp)).background(colors.background),
        ) {
            Row(
                Modifier.fillMaxWidth().background(colors.surface).padding(horizontal = 16.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Column(Modifier.weight(1f)) {
                    Text(stringResource(R.string.files_title), style = OrcaType.headline, color = colors.text)
                    val ws = result?.workspacePath.orEmpty()
                    if (ws.isNotBlank()) {
                        Text(ws, style = OrcaType.caption.copy(textDirection = TextDirection.Ltr), color = colors.secondary, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
                Text(stringResource(R.string.close), style = OrcaType.callout, color = colors.live, modifier = Modifier.clickable(onClick = onDismiss))
            }
            OrcaDivider(0.dp)
            when {
                loading -> {
                    Box(Modifier.fillMaxWidth().padding(36.dp), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.2.dp, color = colors.live)
                    }
                }
                failed || result == null -> {
                    Box(Modifier.fillMaxWidth().padding(28.dp), contentAlignment = Alignment.Center) {
                        Text(stringResource(R.string.err_action_failed), style = OrcaType.callout, color = colors.secondary)
                    }
                }
                !result!!.isGitRepo -> {
                    Box(Modifier.fillMaxWidth().padding(28.dp), contentAlignment = Alignment.Center) {
                        Text(stringResource(R.string.files_not_git), style = OrcaType.callout, color = colors.secondary, textAlign = TextAlign.Center)
                    }
                }
                result!!.files.isEmpty() -> {
                    Box(Modifier.fillMaxWidth().padding(28.dp), contentAlignment = Alignment.Center) {
                        Text(stringResource(R.string.files_empty), style = OrcaType.callout, color = colors.secondary, textAlign = TextAlign.Center)
                    }
                }
                else -> {
                    LazyColumn(
                        Modifier.fillMaxWidth().weight(1f, fill = false),
                        contentPadding = PaddingValues(12.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        items(result!!.files, key = { it.relativePath.ifBlank { it.path } }) { f ->
                            val (statusLabel, statusColor) = when (f.status) {
                                "added" -> stringResource(R.string.file_status_added) to colors.ok
                                "deleted" -> stringResource(R.string.file_status_deleted) to colors.danger
                                "renamed" -> stringResource(R.string.file_status_renamed) to colors.live
                                else -> stringResource(R.string.file_status_modified) to colors.warn
                            }
                            Row(
                                Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(colors.surface)
                                    .clickable(enabled = f.status != "deleted") { onPickFile(f) }
                                    .padding(horizontal = 12.dp, vertical = 10.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(10.dp),
                            ) {
                                Icon(
                                    if (f.isImage) Icons.Rounded.Image else Icons.Rounded.Description,
                                    null,
                                    tint = if (f.isImage) colors.live else colors.secondary,
                                    modifier = Modifier.size(20.dp),
                                )
                                Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Text(
                                        f.name.ifBlank { f.relativePath },
                                        style = OrcaType.callout.copy(fontWeight = FontWeight.Medium, textDirection = TextDirection.Ltr),
                                        color = colors.text,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Text(
                                        f.relativePath,
                                        style = OrcaType.caption.copy(textDirection = TextDirection.Ltr),
                                        color = colors.tertiary,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                }
                                Column(horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(2.dp)) {
                                    Box(
                                        Modifier.clip(RoundedCornerShape(6.dp)).background(statusColor.copy(alpha = 0.14f))
                                            .padding(horizontal = 6.dp, vertical = 2.dp),
                                    ) {
                                        Text(statusLabel, style = OrcaType.caption.copy(fontWeight = FontWeight.SemiBold), color = statusColor)
                                    }
                                    if (f.added > 0 || f.removed > 0) {
                                        Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                            if (f.added > 0) Text("+${f.added}", style = OrcaType.caption, color = colors.ok)
                                            if (f.removed > 0) Text("-${f.removed}", style = OrcaType.caption, color = colors.danger)
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun SessionFilePreviewDialog(
    entry: SessionFileEntry,
    onLoadPreview: suspend () -> Result<SessionFilePreview>,
    onLoadChatImage: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<ChatImageData>,
    onDismiss: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    var loading by remember { mutableStateOf(true) }
    var preview by remember { mutableStateOf<SessionFilePreview?>(null) }
    var failed by remember { mutableStateOf(false) }
    var tab by remember { mutableStateOf("diff") }

    LaunchedEffect(entry.relativePath) {
        loading = true
        failed = false
        onLoadPreview()
            .onSuccess { p ->
                preview = p
                tab = if (!p.diff.isNullOrBlank()) "diff" else "content"
            }
            .onFailure { failed = true }
        loading = false
    }

    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier.fillMaxSize().padding(14.dp).clip(RoundedCornerShape(18.dp)).background(colors.background),
        ) {
            Row(
                Modifier.fillMaxWidth().background(colors.surface).padding(horizontal = 14.dp, vertical = 12.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Column(Modifier.weight(1f)) {
                    Text(
                        entry.name.ifBlank { entry.relativePath },
                        style = OrcaType.headline.copy(textDirection = TextDirection.Ltr),
                        color = colors.text,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    Text(
                        entry.relativePath,
                        style = OrcaType.caption.copy(textDirection = TextDirection.Ltr),
                        color = colors.secondary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
                Text(stringResource(R.string.close), style = OrcaType.callout, color = colors.live, modifier = Modifier.clickable(onClick = onDismiss))
            }
            OrcaDivider(0.dp)
            when {
                loading -> {
                    Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator(Modifier.size(26.dp), strokeWidth = 2.4.dp, color = colors.live)
                    }
                }
                failed || preview == null -> {
                    Box(Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
                        Text(stringResource(R.string.err_action_failed), style = OrcaType.callout, color = colors.secondary)
                    }
                }
                preview!!.isImage && !preview!!.dataUrl.isNullOrBlank() -> {
                    Box(Modifier.fillMaxSize().padding(14.dp), contentAlignment = Alignment.Center) {
                        ChatImageCard(
                            src = preview!!.dataUrl!!,
                            alt = preview!!.name,
                            sessionId = null,
                            workspacePath = null,
                            onLoadChatImage = onLoadChatImage,
                        )
                    }
                }
                preview!!.isBinary -> {
                    Box(Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
                        Text(stringResource(R.string.file_binary), style = OrcaType.callout, color = colors.secondary, textAlign = TextAlign.Center)
                    }
                }
                else -> {
                    val p = preview!!
                    if (!p.diff.isNullOrBlank()) {
                        Box(Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 8.dp)) {
                            OrcaSegmentedControl(
                                items = listOf(
                                    "diff" to stringResource(R.string.file_diff),
                                    "content" to stringResource(R.string.file_content),
                                ),
                                selected = tab,
                                onSelect = { tab = it },
                            )
                        }
                    }
                    if (p.truncated && tab == "content") {
                        Text(
                            stringResource(R.string.file_truncated),
                            style = OrcaType.caption,
                            color = colors.warn,
                            modifier = Modifier.padding(horizontal = 14.dp, vertical = 4.dp),
                        )
                    }
                    val bodyText = if (tab == "diff" && !p.diff.isNullOrBlank()) p.diff else p.content
                    Column(
                        Modifier.fillMaxSize().verticalScroll(rememberScrollState())
                            .horizontalScroll(rememberScrollState())
                            .padding(12.dp),
                        verticalArrangement = Arrangement.spacedBy(1.dp),
                    ) {
                        if (tab == "diff" && !p.diff.isNullOrBlank()) {
                            bodyText.lines().forEach { line ->
                                val lineColor = when {
                                    line.startsWith("+") && !line.startsWith("+++") -> colors.ok
                                    line.startsWith("-") && !line.startsWith("---") -> colors.danger
                                    line.startsWith("@@") -> colors.live
                                    else -> colors.text
                                }
                                Text(
                                    line,
                                    style = OrcaType.mono.copy(textDirection = TextDirection.Ltr),
                                    color = lineColor,
                                )
                            }
                        } else {
                            Text(
                                bodyText,
                                style = OrcaType.mono.copy(textDirection = TextDirection.Ltr),
                                color = colors.text,
                            )
                        }
                    }
                }
            }
        }
    }
}
