package com.mahmoud.orcacontrol.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.OpenInNew
import androidx.compose.material.icons.rounded.Build
import androidx.compose.material.icons.rounded.Computer
import androidx.compose.material.icons.rounded.Memory
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Stop
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Text
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.dp
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.AppPreferences
import com.mahmoud.orcacontrol.core.model.AppStateSnapshot
import com.mahmoud.orcacontrol.core.model.ConnectionState
import com.mahmoud.orcacontrol.core.model.LimitWindow
import com.mahmoud.orcacontrol.core.model.ProviderLimit
import com.mahmoud.orcacontrol.ui.components.LimitMeter
import com.mahmoud.orcacontrol.ui.components.OrcaAlertPanel
import com.mahmoud.orcacontrol.ui.components.OrcaDivider
import com.mahmoud.orcacontrol.ui.components.OrcaGroup
import com.mahmoud.orcacontrol.ui.components.OrcaNavRow
import com.mahmoud.orcacontrol.ui.components.SpinningRefreshButton
import com.mahmoud.orcacontrol.ui.components.StatusDot
import com.mahmoud.orcacontrol.ui.components.fmtResetSmart
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun LimitsEngineScreen(
    prefs: AppPreferences,
    connection: ConnectionState,
    latencyMs: Long?,
    appState: AppStateSnapshot,
    busy: Boolean,
    refreshing: Boolean,
    onRefresh: () -> Unit,
    onStartOrca: (String) -> Unit,
    onStopOrca: () -> Unit,
    onRepairPaths: () -> Unit,
    onApplyLowRam: () -> Unit,
    onRepairPc: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    var confirmStop by rememberSaveable { mutableStateOf(false) }

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(start = 18.dp, end = 12.dp, top = 8.dp, bottom = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(stringResource(R.string.limits_title), style = OrcaType.largeTitle, color = colors.text, modifier = Modifier.weight(1f))
            SpinningRefreshButton(
                refreshing = refreshing,
                enabled = !busy,
                tint = colors.live,
                onClick = onRefresh,
            )
        }

        PullToRefreshBox(
            isRefreshing = refreshing,
            onRefresh = onRefresh,
            modifier = Modifier.weight(1f).fillMaxWidth(),
        ) {
            LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 28.dp),
                verticalArrangement = Arrangement.spacedBy(20.dp),
            ) {
            // Usage Limits
            item {
                val visible = appState.limits.filter { it.visible }
                OrcaGroup(title = stringResource(R.string.section_limits)) {
                    if (visible.isEmpty()) {
                        Text(
                            stringResource(R.string.no_limits),
                            style = OrcaType.callout,
                            color = colors.secondary,
                            modifier = Modifier.padding(16.dp),
                        )
                    } else {
                        visible.forEachIndexed { idx, provider ->
                            if (idx > 0) OrcaDivider()
                            ProviderLimitCard(provider)
                        }
                    }
                }
            }

            // Orca Engine on PC
            item {
                val o = appState.orca
                val engineStatusText = when {
                    !o.running -> stringResource(R.string.engine_stopped)
                    o.mode == "desktop" -> stringResource(R.string.engine_desktop)
                    else -> stringResource(R.string.engine_headless)
                }
                val dotColor = if (o.running) colors.ok else colors.danger
                OrcaGroup(title = stringResource(R.string.section_engine)) {
                    Row(
                        Modifier.fillMaxWidth().padding(16.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        StatusDot(dotColor, size = 10.dp)
                        Column(Modifier.weight(1f)) {
                            Text(engineStatusText, style = OrcaType.headline, color = colors.text)
                            val meta = buildList {
                                if (o.version.isNotBlank()) add("${stringResource(R.string.engine_version)} ${o.version}")
                                if (o.running && o.ramMb > 0) add("${stringResource(R.string.engine_ram)} ${o.ramMb} MB")
                            }.joinToString(" · ")
                            if (meta.isNotBlank()) Text(meta, style = OrcaType.footnote, color = colors.secondary)
                        }
                    }
                    if (!o.running || o.mode != "headless") {
                        OrcaDivider()
                        OrcaNavRow(
                            label = stringResource(R.string.start_headless),
                            icon = Icons.Rounded.PlayArrow,
                            iconTint = colors.ok,
                            showChevron = false,
                            onClick = { if (!busy) onStartOrca("headless") },
                        )
                    }
                    if (!o.running || o.mode != "desktop") {
                        OrcaDivider()
                        OrcaNavRow(
                            label = stringResource(R.string.start_desktop),
                            icon = Icons.AutoMirrored.Rounded.OpenInNew,
                            iconTint = colors.live,
                            showChevron = false,
                            onClick = { if (!busy) onStartOrca("desktop") },
                        )
                    }
                    OrcaDivider()
                    OrcaNavRow(
                        label = stringResource(R.string.repair_paths),
                        badge = o.stalePathsCount,
                        icon = Icons.Rounded.Build,
                        iconTint = colors.secondary,
                        showChevron = false,
                        onClick = { if (!busy) onRepairPaths() },
                    )
                    if (!o.lowRamApplied) {
                        OrcaDivider()
                        OrcaNavRow(
                            label = stringResource(R.string.apply_lowram),
                            icon = Icons.Rounded.Memory,
                            iconTint = colors.secondary,
                            showChevron = false,
                            onClick = { if (!busy) onApplyLowRam() },
                        )
                    }
                    if (o.running) {
                        OrcaDivider()
                        OrcaNavRow(
                            label = stringResource(R.string.stop_orca),
                            icon = Icons.Rounded.Stop,
                            iconTint = colors.danger,
                            labelColor = colors.danger,
                            showChevron = false,
                            onClick = { confirmStop = true },
                        )
                    }
                }
            }

            // PC Connection Summary
            item {
                val routeLabel = when (connection) {
                    ConnectionState.CONNECTED_WIFI -> stringResource(R.string.route_wifi)
                    ConnectionState.CONNECTED_TAILSCALE -> stringResource(R.string.route_tailscale)
                    else -> stringResource(R.string.status_offline)
                }
                OrcaGroup(title = stringResource(R.string.section_connection)) {
                    OrcaNavRow(
                        label = stringResource(R.string.pc_name),
                        value = prefs.pcName.ifBlank { "Orca PC" },
                        icon = Icons.Rounded.Computer,
                        showChevron = false,
                        onClick = {},
                    )
                    OrcaDivider()
                    OrcaNavRow(
                        label = stringResource(R.string.connection_route),
                        value = if (latencyMs != null && (connection == ConnectionState.CONNECTED_WIFI || connection == ConnectionState.CONNECTED_TAILSCALE)) {
                            "$routeLabel · ${latencyMs}ms"
                        } else routeLabel,
                        onClick = onRepairPc,
                    )
                }
            }
            }
        }
    }

    if (confirmStop) {
        OrcaAlertPanel(
            title = stringResource(R.string.stop_orca_confirm),
            message = stringResource(R.string.stop_orca_busy),
            cancel = stringResource(R.string.cancel),
            confirm = stringResource(R.string.stop_orca),
            confirmColor = colors.danger,
            onCancel = { confirmStop = false },
            onConfirm = { confirmStop = false; onStopOrca() },
        )
    }
}

@Composable
private fun ProviderLimitCard(provider: ProviderLimit) {
    val colors = LocalOrcaColors.current
    val windows: List<Pair<String, LimitWindow>> = if (provider.buckets.isNotEmpty()) {
        provider.buckets.map { it.label to it }
    } else {
        buildList {
            provider.session5h?.let { add(stringResource(R.string.limit_5h) to it) }
            provider.weekly?.let { add(stringResource(R.string.limit_week) to it) }
        }
    }
    Column(Modifier.fillMaxWidth().padding(16.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
            Text(
                provider.name + (provider.plan?.let { " · $it" }.orEmpty()),
                style = OrcaType.headline.copy(textDirection = TextDirection.Ltr),
                color = colors.text,
                modifier = Modifier.weight(1f),
            )
            if (provider.stale) {
                Text(stringResource(R.string.limit_stale), style = OrcaType.caption, color = colors.warn)
            }
        }
        if (windows.isEmpty()) {
            Text(provider.status, style = OrcaType.footnote, color = colors.secondary)
        } else {
            windows.forEach { (label, w) ->
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                        Text(label, style = OrcaType.footnote, color = colors.secondary, modifier = Modifier.weight(1f))
                        val pct = w.usedPercent
                        if (pct != null) {
                            val pctColor = when {
                                pct >= 90 -> colors.danger
                                pct >= 70 -> colors.warn
                                else -> colors.text
                            }
                            Text("$pct%", style = OrcaType.footnote.copy(fontWeight = FontWeight.SemiBold), color = pctColor)
                        }
                    }
                    if (w.usedPercent != null) LimitMeter(w.usedPercent)
                    val reset = w.resetsAt
                    if (reset != null && reset > System.currentTimeMillis()) {
                        val resetText = fmtResetSmart(
                            ms = reset,
                            todayLabel = stringResource(R.string.group_today),
                            tomorrowLabel = stringResource(R.string.tomorrow_label),
                        )
                        Text(
                            stringResource(R.string.limit_resets, resetText),
                            style = OrcaType.caption,
                            color = colors.tertiary,
                        )
                    }
                }
            }
        }
    }
}
