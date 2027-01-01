package com.mahmoud.orcacontrol.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.NotificationsActive
import androidx.compose.material.icons.rounded.PushPin
import androidx.compose.material.icons.rounded.Search
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.AppStateSnapshot
import com.mahmoud.orcacontrol.core.model.ConnectionState
import com.mahmoud.orcacontrol.core.model.PendingPrompt
import com.mahmoud.orcacontrol.core.model.SessionSummary
import com.mahmoud.orcacontrol.ui.components.AgentMark
import com.mahmoud.orcacontrol.ui.components.OrcaDivider
import com.mahmoud.orcacontrol.ui.components.OrcaGroup
import com.mahmoud.orcacontrol.ui.components.OrcaSegmentedControl
import com.mahmoud.orcacontrol.ui.components.SpinningRefreshButton
import com.mahmoud.orcacontrol.ui.components.StatusDot
import com.mahmoud.orcacontrol.ui.components.fmtResetSmart
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SessionsScreen(
    connection: ConnectionState,
    appState: AppStateSnapshot,
    sessions: List<SessionSummary>,
    sessionsLoaded: Boolean,
    refreshing: Boolean,
    onRefresh: () -> Unit,
    onOpenChat: (String) -> Unit,
    onTogglePin: (String) -> Unit,
    onNewChat: () -> Unit,
    onRepairConnection: () -> Unit,
    onStartOrca: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    var query by rememberSaveable { mutableStateOf("") }
    var scope by rememberSaveable { mutableStateOf("all") }

    val askingIds = remember(appState.pendingPrompts) { appState.pendingPrompts.map { it.id }.toSet() }
    val filtered = remember(sessions, scope, query) {
        val q = query.trim().lowercase()
        sessions.filter { s ->
            val scopeMatch = when (scope) {
                "live" -> s.live
                "rooms" -> s.isRoom
                "archive" -> !s.live
                else -> true
            }
            scopeMatch && (q.isEmpty() ||
                s.title.lowercase().contains(q) ||
                s.workspace.lowercase().contains(q) ||
                s.agentName.lowercase().contains(q))
        }
    }

    val grouped = remember(filtered, askingIds) { groupSessions(filtered, askingIds) }

    Column(Modifier.fillMaxSize()) {
        // Apple Large Title Header
        Row(
            Modifier.fillMaxWidth().padding(start = 18.dp, end = 12.dp, top = 8.dp, bottom = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(stringResource(R.string.app_name), style = OrcaType.largeTitle, color = colors.text)
                ConnectionPill(connection, appState.orca.running, onRepairConnection)
            }
            SpinningRefreshButton(
                refreshing = refreshing,
                tint = colors.secondary,
                onClick = onRefresh,
            )
            Spacer(Modifier.width(4.dp))
            Box(
                Modifier.size(40.dp).clip(CircleShape).background(colors.ink)
                    .clickable(role = Role.Button, onClick = onNewChat),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Rounded.Add, stringResource(R.string.new_chat), tint = colors.onInk, modifier = Modifier.size(24.dp))
            }
        }

        // Search & Segmented Scope
        Column(Modifier.padding(horizontal = 16.dp, vertical = 6.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Row(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(colors.raised)
                    .padding(horizontal = 12.dp, vertical = 9.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.Rounded.Search, null, tint = colors.tertiary, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Box(Modifier.weight(1f)) {
                    if (query.isEmpty()) Text(stringResource(R.string.search_chats), style = OrcaType.callout, color = colors.tertiary)
                    BasicTextField(
                        value = query,
                        onValueChange = { query = it },
                        singleLine = true,
                        textStyle = OrcaType.callout.copy(color = colors.text, textDirection = TextDirection.Content),
                        cursorBrush = SolidColor(colors.live),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
                if (query.isNotEmpty()) {
                    Icon(
                        Icons.Rounded.Close, null, tint = colors.tertiary,
                        modifier = Modifier.size(18.dp).clickable { query = "" },
                    )
                }
            }
            OrcaSegmentedControl(
                items = listOf(
                    "all" to stringResource(R.string.scope_all),
                    "live" to stringResource(R.string.scope_live),
                    "rooms" to stringResource(R.string.scope_rooms),
                    "archive" to stringResource(R.string.scope_archive),
                ),
                selected = scope,
                onSelect = { scope = it },
            )
        }

        PullToRefreshBox(
            isRefreshing = refreshing,
            onRefresh = onRefresh,
            modifier = Modifier.weight(1f).fillMaxWidth(),
        ) {
            LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
            // Urgent Approval Banners
            if (appState.pendingPrompts.isNotEmpty()) {
                item {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        appState.pendingPrompts.distinctBy { it.id }.forEach { prompt ->
                            ApprovalAlertCard(prompt) { onOpenChat(prompt.id) }
                        }
                    }
                }
            }

            // Orca Engine Stopped Notice
            if ((connection == ConnectionState.CONNECTED_WIFI || connection == ConnectionState.CONNECTED_TAILSCALE) &&
                !appState.orca.running && !appState.orca.starting
            ) {
                item {
                    Row(
                        Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.surface)
                            .padding(horizontal = 14.dp, vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        StatusDot(colors.danger)
                        Text(stringResource(R.string.engine_stopped), style = OrcaType.callout, color = colors.text, modifier = Modifier.weight(1f))
                        Box(
                            Modifier.clip(RoundedCornerShape(10.dp)).background(colors.ink)
                                .clickable(onClick = onStartOrca).padding(horizontal = 12.dp, vertical = 7.dp),
                        ) {
                            Text(stringResource(R.string.start_button), style = OrcaType.footnote.copy(fontWeight = FontWeight.SemiBold), color = colors.onInk)
                        }
                    }
                }
            }

            if (!sessionsLoaded && sessions.isEmpty()) {
                item {
                    Box(Modifier.fillMaxWidth().padding(vertical = 48.dp), contentAlignment = Alignment.Center) {
                        CircularProgressIndicator(Modifier.size(26.dp), strokeWidth = 2.5.dp, color = colors.ink)
                    }
                }
            } else if (grouped.isEmpty()) {
                item {
                    Box(Modifier.fillMaxWidth().padding(vertical = 48.dp), contentAlignment = Alignment.Center) {
                        Text(
                            stringResource(if (query.isNotBlank()) R.string.no_matches else R.string.empty_chats),
                            style = OrcaType.callout,
                            color = colors.secondary,
                        )
                    }
                }
            } else {
                grouped.forEach { (groupKey, items) ->
                    item(key = "grp_$groupKey") {
                        OrcaGroup(title = groupLabel(groupKey)) {
                            items.forEachIndexed { idx, session ->
                                if (idx > 0) OrcaDivider(start = 54.dp)
                                SessionRow(
                                    session = session,
                                    isAsking = askingIds.contains(session.id),
                                    onClick = { onOpenChat(session.id) },
                                    onTogglePin = { onTogglePin(session.id) },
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

@Composable
private fun ConnectionPill(state: ConnectionState, orcaRunning: Boolean, onTap: () -> Unit) {
    val colors = LocalOrcaColors.current
    val (dotColor, label, pulsing) = when (state) {
        ConnectionState.CONNECTED_WIFI -> Triple(if (orcaRunning) colors.ok else colors.warn, stringResource(R.string.status_connected_wifi), false)
        ConnectionState.CONNECTED_TAILSCALE -> Triple(if (orcaRunning) colors.ok else colors.warn, stringResource(R.string.status_connected_tailscale), false)
        ConnectionState.CONNECTING -> Triple(colors.live, stringResource(R.string.status_connecting), true)
        ConnectionState.UNAUTHORIZED -> Triple(colors.danger, stringResource(R.string.status_unauthorized), false)
        else -> Triple(colors.danger, stringResource(R.string.status_offline), false)
    }
    Row(
        Modifier.padding(top = 2.dp).clip(RoundedCornerShape(8.dp))
            .clickable(enabled = state == ConnectionState.UNAUTHORIZED || state == ConnectionState.OFFLINE, onClick = onTap),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        StatusDot(dotColor, pulsing = pulsing, size = 7.dp)
        Text(label, style = OrcaType.footnote, color = colors.secondary)
    }
}

@Composable
private fun ApprovalAlertCard(prompt: PendingPrompt, onOpen: () -> Unit) {
    val colors = LocalOrcaColors.current
    Row(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.warnBg)
            .clickable(onClick = onOpen).padding(horizontal = 14.dp, vertical = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Icon(Icons.Rounded.NotificationsActive, null, tint = colors.warn, modifier = Modifier.size(20.dp))
        Text(
            stringResource(R.string.approval_banner_text, prompt.agentName, prompt.sessionTitle.ifBlank { prompt.title }),
            style = OrcaType.subhead.copy(fontWeight = FontWeight.Medium),
            color = colors.text,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        Text(stringResource(R.string.review_ask), style = OrcaType.footnote.copy(fontWeight = FontWeight.SemiBold), color = colors.warn)
    }
}

@Composable
private fun SessionRow(
    session: SessionSummary,
    isAsking: Boolean,
    onClick: () -> Unit,
    onTogglePin: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    val working = session.state == "working"
    val waitingYou = isAsking || session.state == "waiting"
    val stateText = when {
        waitingYou -> stringResource(R.string.state_waiting_you)
        working -> buildString {
            append(stringResource(R.string.state_working))
            if (session.atWork.isNotEmpty()) append(": ${session.atWork.joinToString(", ")}")
        }
        session.awaitingGo -> stringResource(if (session.openPlan) R.string.state_plan_waits else R.string.state_go_waits)
        session.state == "waiting_reset" -> session.resumeAt?.let {
            stringResource(
                R.string.state_resumes_at,
                fmtResetSmart(it, stringResource(R.string.group_today), stringResource(R.string.tomorrow_label)),
            )
        } ?: stringResource(R.string.state_waiting_reset)
        session.state == "limit" -> stringResource(R.string.state_limit)
        session.state == "error" -> stringResource(R.string.state_stopped)
        else -> null
    }
    val stateColor = when {
        waitingYou || session.awaitingGo || session.state == "waiting_reset" -> colors.warn
        working -> colors.live
        session.state == "limit" || session.state == "error" -> colors.danger
        else -> colors.secondary
    }

    Row(
        Modifier.fillMaxWidth().clickable(role = Role.Button, onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 11.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        if (session.isRoom) {
            Row(horizontalArrangement = Arrangement.spacedBy((-6).dp)) {
                session.agentsUsed.take(3).forEach { aid -> AgentMark(aid, size = 24.dp) }
            }
        } else {
            AgentMark(session.agent, size = 32.dp)
        }
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(
                session.title.ifBlank { stringResource(R.string.new_chat) },
                style = OrcaType.body.copy(fontWeight = FontWeight.Medium, textDirection = TextDirection.Content),
                color = colors.text,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                if (stateText != null) {
                    Text(stateText, style = OrcaType.footnote, color = stateColor, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                val place = session.workspace.takeIf { it.isNotBlank() && it != "~" } ?: if (stateText == null) session.agentName else null
                if (!place.isNullOrBlank()) {
                    if (stateText != null) Text("·", style = OrcaType.footnote, color = colors.tertiary)
                    Text(
                        place,
                        style = OrcaType.footnote.copy(textDirection = TextDirection.Ltr),
                        color = colors.tertiary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
            if (working && !session.activity.isNullOrBlank()) {
                Text(
                    session.activity,
                    style = OrcaType.caption.copy(textDirection = TextDirection.Ltr),
                    color = colors.tertiary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
        when {
            working -> CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp, color = colors.live)
            waitingYou || session.awaitingGo -> StatusDot(colors.warn, size = 9.dp)
            else -> Text(fmtRelativeTime(session.updatedAt), style = OrcaType.caption, color = colors.tertiary)
        }
        Box(
            Modifier.size(28.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onTogglePin),
            contentAlignment = Alignment.Center,
        ) {
            Icon(
                Icons.Rounded.PushPin,
                contentDescription = stringResource(if (session.pinned) R.string.unpin_chat else R.string.pin_chat),
                tint = if (session.pinned) colors.live else colors.tertiary.copy(alpha = 0.4f),
                modifier = Modifier.size(15.dp),
            )
        }
    }
}

private fun groupSessions(items: List<SessionSummary>, askingIds: Set<String>): List<Pair<String, List<SessionSummary>>> {
    val buckets = linkedMapOf(
        "needsYou" to mutableListOf<SessionSummary>(),
        "pinned" to mutableListOf(),
        "working" to mutableListOf(),
        "today" to mutableListOf(),
        "yesterday" to mutableListOf(),
        "week" to mutableListOf(),
        "older" to mutableListOf(),
    )
    val startOfToday = Calendar.getInstance().apply {
        set(Calendar.HOUR_OF_DAY, 0); set(Calendar.MINUTE, 0); set(Calendar.SECOND, 0); set(Calendar.MILLISECOND, 0)
    }.timeInMillis
    val recentLimit = System.currentTimeMillis() - 2L * 86_400_000L

    items.forEach { s ->
        val key = when {
            askingIds.contains(s.id) || s.state == "waiting" -> "needsYou"
            s.awaitingGo && s.updatedAt >= recentLimit -> "needsYou"
            s.pinned -> "pinned"
            s.state == "working" -> "working"
            s.updatedAt >= startOfToday -> "today"
            s.updatedAt >= startOfToday - 86_400_000L -> "yesterday"
            s.updatedAt >= startOfToday - 6L * 86_400_000L -> "week"
            else -> "older"
        }
        buckets.getValue(key) += s
    }
    return buckets.entries.filter { it.value.isNotEmpty() }.map { it.key to it.value }
}

@Composable
private fun groupLabel(key: String): String = when (key) {
    "needsYou" -> stringResource(R.string.group_needs_you)
    "pinned" -> stringResource(R.string.group_pinned)
    "working" -> stringResource(R.string.group_working)
    "today" -> stringResource(R.string.group_today)
    "yesterday" -> stringResource(R.string.group_yesterday)
    "week" -> stringResource(R.string.group_week)
    else -> stringResource(R.string.group_older)
}

fun fmtTimeShort(ms: Long): String = runCatching {
    SimpleDateFormat("h:mm a", Locale.getDefault()).format(Date(ms))
}.getOrDefault("")

fun fmtRelativeTime(ms: Long): String {
    if (ms <= 0L) return ""
    val diff = (System.currentTimeMillis() - ms).coerceAtLeast(0L)
    val isAr = Locale.getDefault().language == "ar"
    return when {
        diff < 45_000L -> if (isAr) "الآن" else "now"
        diff < 3_600_000L -> {
            val mins = (diff / 60_000L).coerceAtLeast(1L)
            if (isAr) "$mins د" else "${mins}m"
        }
        diff < 86_400_000L -> {
            val hrs = (diff / 3_600_000L).coerceAtLeast(1L)
            if (isAr) "$hrs س" else "${hrs}h"
        }
        else -> runCatching { SimpleDateFormat("d MMM", Locale.getDefault()).format(Date(ms)) }.getOrDefault("")
    }
}
