package com.mahmoud.orcacontrol.ui.screens

import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.mahmoud.orcacontrol.BuildConfig
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.reporting.DiagnosticConnectionStatus
import com.mahmoud.orcacontrol.core.reporting.DiagnosticReportExporter
import com.mahmoud.orcacontrol.core.reporting.DiagnosticTimeRange
import com.mahmoud.orcacontrol.ui.MainViewModel
import com.mahmoud.orcacontrol.ui.components.OrcaCheckRow
import com.mahmoud.orcacontrol.ui.components.OrcaDivider
import com.mahmoud.orcacontrol.ui.components.OrcaGroup
import com.mahmoud.orcacontrol.ui.components.OrcaNavRow
import com.mahmoud.orcacontrol.ui.components.OrcaPage
import com.mahmoud.orcacontrol.ui.components.OrcaPrimaryButton
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

@Composable
fun DiagnosticsScreen(viewModel: MainViewModel, onBack: () -> Unit) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val colors = LocalOrcaColors.current
    val prefs by viewModel.prefs.collectAsStateWithLifecycle()
    val conn by viewModel.diagnosticConnection.collectAsStateWithLifecycle()
    val sub by viewModel.diagnosticSubmission.collectAsStateWithLifecycle()
    val range = remember(prefs.diagnosticTimeRange) {
        runCatching { DiagnosticTimeRange.valueOf(prefs.diagnosticTimeRange) }.getOrDefault(DiagnosticTimeRange.LAST_7_DAYS)
    }

    var receipt by remember { mutableStateOf<String?>(null) }
    var exportFailed by remember { mutableStateOf(false) }

    LaunchedEffect(viewModel) {
        viewModel.refreshDiagnosticConnection()
        viewModel.diagnosticConfirmations.collectLatest { id ->
            receipt = id
            delay(6_000)
            receipt = null
        }
    }

    val exportLauncher = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { uri ->
        if (uri != null) scope.launch {
            exportFailed = withContext(Dispatchers.IO) {
                runCatching {
                    requireNotNull(context.contentResolver.openOutputStream(uri)).use {
                        DiagnosticReportExporter.export(viewModel.reportStore, it, viewModel.diagnosticConfig(), timeRange = range)
                    }
                }.isFailure
            }
        }
    }

    val provider = stringResource(R.string.diagnostic_github)
    val busy = sub.state == "sending" || sub.state == "retrying"
    val connected = conn.status == DiagnosticConnectionStatus.CONNECTED
    val connecting = conn.status == DiagnosticConnectionStatus.CONNECTING

    OrcaPage(stringResource(R.string.diagnostics_center), "diagnostics_page", onBack = onBack) {
        // Send to GitHub button + confirmation/status
        item {
            Column(Modifier.fillMaxWidth()) {
                OrcaPrimaryButton(
                    label = stringResource(R.string.diagnostic_send_github),
                    enabled = connected && !busy,
                    onClick = viewModel::sendDiagnosticReport,
                )
                if (receipt != null) {
                    DiagNote(stringResource(R.string.diagnostic_received_confirmation, provider), colors.ok)
                    SelectionContainer {
                        Text(
                            receipt!!,
                            style = OrcaType.footnote.copy(textDirection = TextDirection.Ltr),
                            color = colors.secondary,
                            modifier = Modifier.padding(horizontal = 16.dp, vertical = 2.dp),
                        )
                    }
                }
                val statusRes = when (sub.state) {
                    "sending" -> R.string.diagnostic_sending
                    "retrying" -> R.string.diagnostic_retrying
                    "queued" -> if (sub.failureCategory == "rate_limited") R.string.diagnostic_provider_limit else R.string.diagnostic_queued
                    "auth_required", "not_configured" -> R.string.diagnostic_authorization_required
                    "rejected" -> R.string.diagnostic_rejected
                    "queue_full" -> R.string.diagnostic_queue_full
                    "export_failed" -> R.string.diagnostic_export_failed
                    "empty" -> R.string.diagnostic_empty
                    "oversized" -> R.string.diagnostic_oversized
                    else -> null
                }
                if (statusRes != null) {
                    val isErr = sub.state !in setOf("sending", "retrying", "queued", "empty")
                    DiagNote(stringResource(statusRes), if (isErr) colors.danger else colors.secondary)
                }
                if (sub.pendingCount > 0) {
                    OrcaGroup(Modifier.padding(top = 12.dp)) {
                        Text(
                            stringResource(R.string.diagnostic_pending_count, sub.pendingCount),
                            style = OrcaType.body,
                            color = colors.text,
                            modifier = Modifier.padding(16.dp),
                        )
                        if (connected && !busy) {
                            OrcaDivider()
                            OrcaNavRow(stringResource(R.string.diagnostic_retry), onClick = viewModel::retryDiagnosticReports)
                        }
                    }
                }
            }
        }

        // GitHub Diagnostics-Center Connection
        item {
            val clientConfigured = BuildConfig.DIAGNOSTICS_GITHUB_CLIENT_ID.isNotBlank()
            val statusText = when {
                !clientConfigured && !connected -> stringResource(R.string.diagnostic_github_setup_required)
                connected -> stringResource(R.string.diagnostic_connected_short)
                connecting -> stringResource(R.string.diagnostic_connecting)
                conn.status == DiagnosticConnectionStatus.EXPIRED -> stringResource(R.string.diagnostic_github_expired)
                conn.status == DiagnosticConnectionStatus.FAILED -> when (conn.reason) {
                    "network" -> stringResource(R.string.diagnostic_connection_network, provider)
                    "rate_limited" -> stringResource(R.string.diagnostic_connection_rate_limited, provider)
                    else -> stringResource(R.string.diagnostic_connection_failed, provider)
                }
                else -> stringResource(R.string.diagnostic_disconnected)
            }
            val isError = conn.status == DiagnosticConnectionStatus.EXPIRED || conn.status == DiagnosticConnectionStatus.FAILED

            OrcaGroup(title = provider) {
                Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(statusText, style = OrcaType.body, color = if (isError) colors.danger else colors.text)
                    if (connected && !conn.account.isNullOrBlank()) {
                        Text(conn.account!!, style = OrcaType.callout.copy(textDirection = TextDirection.Ltr), color = colors.secondary)
                    }
                    if (!connected && !connecting) {
                        Text(
                            stringResource(if (clientConfigured) R.string.diagnostic_github_phone_help else R.string.diagnostic_github_owner_help),
                            style = OrcaType.footnote,
                            color = colors.secondary,
                        )
                    }
                    if (connecting && !conn.deviceCode.isNullOrBlank()) {
                        Text(stringResource(R.string.diagnostic_github_device_help), style = OrcaType.footnote, color = colors.secondary)
                        SelectionContainer {
                            Text(conn.deviceCode!!, style = OrcaType.largeTitle.copy(textDirection = TextDirection.Ltr), color = colors.text)
                        }
                    }
                }
                if (connecting) {
                    conn.verificationUrl?.let { url ->
                        OrcaDivider()
                        OrcaNavRow(stringResource(R.string.diagnostic_open_github_authorization), labelColor = colors.live) {
                            runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
                        }
                    }
                    OrcaDivider()
                    OrcaNavRow(stringResource(R.string.diagnostic_cancel_connection), showChevron = false, onClick = viewModel::cancelDiagnosticGitHub)
                } else if (!connected) {
                    OrcaDivider()
                    OrcaNavRow(stringResource(R.string.diagnostic_connect_github), labelColor = colors.live, showChevron = false, onClick = viewModel::connectDiagnosticGitHub)
                } else {
                    OrcaDivider()
                    OrcaNavRow(stringResource(R.string.diagnostic_disconnect_github), labelColor = colors.danger, showChevron = false, onClick = viewModel::disconnectDiagnosticGitHub)
                }
            }
        }

        // Time Range Selector
        item {
            OrcaGroup(title = stringResource(R.string.diagnostic_history_range)) {
                DiagnosticTimeRange.entries.forEachIndexed { idx, r ->
                    if (idx > 0) OrcaDivider()
                    OrcaCheckRow(stringResource(r.label()), r == range) { viewModel.setDiagnosticRange(r) }
                }
            }
            DiagNote(stringResource(R.string.diagnostic_retained_history), colors.secondary)
        }

        // Export ZIP
        item {
            OrcaGroup {
                OrcaNavRow(stringResource(R.string.export_diagnostic_report)) {
                    exportLauncher.launch(DiagnosticReportExporter.exportFileName())
                }
            }
            if (exportFailed) DiagNote(stringResource(R.string.diagnostic_export_failed), colors.danger)
        }
    }
}

@Composable
private fun DiagNote(text: String, color: Color) {
    Text(text, style = OrcaType.footnote, color = color, modifier = Modifier.padding(start = 16.dp, end = 16.dp, top = 7.dp))
}

@StringRes
private fun DiagnosticTimeRange.label(): Int = when (this) {
    DiagnosticTimeRange.LAST_24_HOURS -> R.string.diagnostic_range_24_hours
    DiagnosticTimeRange.LAST_7_DAYS -> R.string.diagnostic_range_7_days
    DiagnosticTimeRange.LAST_30_DAYS -> R.string.diagnostic_range_30_days
    DiagnosticTimeRange.ALL_AVAILABLE -> R.string.diagnostic_range_all
}
