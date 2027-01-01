package com.mahmoud.orcacontrol.ui.screens

import android.speech.SpeechRecognizer
import androidx.annotation.StringRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.BugReport
import androidx.compose.material.icons.rounded.Contrast
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.Language
import androidx.compose.material.icons.rounded.LinkOff
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.QrCodeScanner
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Security
import androidx.compose.material.icons.rounded.Sync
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import com.mahmoud.orcacontrol.BuildConfig
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.UpdateCenter
import com.mahmoud.orcacontrol.core.model.AppLanguage
import com.mahmoud.orcacontrol.core.model.AppPreferences
import com.mahmoud.orcacontrol.core.model.AppearanceMode
import com.mahmoud.orcacontrol.core.model.ConnectionState
import com.mahmoud.orcacontrol.core.model.PcVoiceStatus
import com.mahmoud.orcacontrol.core.model.PermissionSnapshot
import com.mahmoud.orcacontrol.core.model.VoiceEngine
import com.mahmoud.orcacontrol.core.model.VoiceLanguage
import com.mahmoud.orcacontrol.ui.components.OrcaAlertPanel
import com.mahmoud.orcacontrol.ui.components.OrcaCheckRow
import com.mahmoud.orcacontrol.ui.components.OrcaDivider
import com.mahmoud.orcacontrol.ui.components.OrcaGroup
import com.mahmoud.orcacontrol.ui.components.OrcaNavRow
import com.mahmoud.orcacontrol.ui.components.OrcaPage
import com.mahmoud.orcacontrol.ui.components.OrcaSwitchRow
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType

enum class PermissionKind(@StringRes val label: Int, @StringRes val use: Int) {
    NOTIFICATIONS(R.string.perm_notifications, R.string.perm_notifications_use),
    CAMERA(R.string.perm_camera, R.string.perm_camera_use),
    MICROPHONE(R.string.perm_microphone, R.string.perm_microphone_use),
    BATTERY(R.string.perm_battery, R.string.perm_battery_use);

    fun granted(s: PermissionSnapshot): Boolean = when (this) {
        NOTIFICATIONS -> s.notifications
        CAMERA -> s.camera
        MICROPHONE -> s.microphone
        BATTERY -> s.batteryUnrestricted
    }

    companion object {
        fun missingCount(s: PermissionSnapshot, prefs: AppPreferences): Int = entries.count {
            !it.granted(s) &&
                it != MICROPHONE &&
                (it != BATTERY || (prefs.notificationsEnabled && prefs.backgroundMonitorEnabled)) &&
                (it != NOTIFICATIONS || prefs.notificationsEnabled)
        }
    }
}

@StringRes
private fun VoiceEngine.shortLabel(): Int = when (this) {
    VoiceEngine.ANDROID -> R.string.voice_engine_android_short
    VoiceEngine.PC -> R.string.voice_engine_pc_short
}

@StringRes
private fun AppLanguage.label(): Int = when (this) {
    AppLanguage.SYSTEM -> R.string.language_system
    AppLanguage.ARABIC -> R.string.language_arabic
    AppLanguage.ENGLISH -> R.string.language_english
}

@StringRes
private fun AppearanceMode.label(): Int = when (this) {
    AppearanceMode.SYSTEM -> R.string.appearance_system
    AppearanceMode.LIGHT -> R.string.appearance_light
    AppearanceMode.DARK -> R.string.appearance_dark
}

@Composable
fun SettingsTabScreen(
    prefs: AppPreferences,
    missingPermissions: Int,
    onRepairPc: () -> Unit,
    onDisconnectPc: () -> Unit,
    onNotifications: (Boolean) -> Unit,
    onBackgroundMonitor: (Boolean) -> Unit,
    onVoiceSettings: () -> Unit,
    onPermissions: () -> Unit,
    onLanguage: () -> Unit,
    onAppearance: () -> Unit,
    onDiagnostics: () -> Unit,
    onAbout: () -> Unit,
    onRequestCloseApp: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    var confirmDisconnect by rememberSaveable { mutableStateOf(false) }

    Column(Modifier.fillMaxSize()) {
        Row(
            Modifier.fillMaxWidth().padding(start = 18.dp, end = 16.dp, top = 8.dp, bottom = 6.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(stringResource(R.string.settings_title), style = OrcaType.largeTitle, color = colors.text)
        }
        LazyColumn(
            Modifier.weight(1f).fillMaxWidth(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 8.dp, bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            item {
                OrcaGroup(title = stringResource(R.string.section_pc)) {
                    OrcaNavRow(
                        label = stringResource(R.string.repair_connection),
                        value = prefs.pcName.ifBlank { null },
                        icon = Icons.Rounded.QrCodeScanner,
                        iconTint = colors.live,
                        onClick = onRepairPc,
                    )
                    if (prefs.pcHosts.isNotEmpty()) {
                        OrcaDivider()
                        OrcaNavRow(
                            label = stringResource(R.string.disconnect_pc),
                            icon = Icons.Rounded.LinkOff,
                            iconTint = colors.danger,
                            labelColor = colors.danger,
                            showChevron = false,
                            onClick = { confirmDisconnect = true },
                        )
                    }
                }
            }
            item {
                OrcaGroup(title = stringResource(R.string.section_alerts)) {
                    OrcaSwitchRow(
                        label = stringResource(R.string.notify_enabled),
                        checked = prefs.notificationsEnabled,
                        icon = Icons.Rounded.Notifications,
                        onChange = onNotifications,
                    )
                    OrcaDivider()
                    OrcaSwitchRow(
                        label = stringResource(R.string.background_monitor),
                        subtitle = stringResource(R.string.background_monitor_desc),
                        checked = prefs.backgroundMonitorEnabled,
                        icon = Icons.Rounded.Sync,
                        onChange = onBackgroundMonitor,
                    )
                }
            }
            item {
                OrcaGroup(title = stringResource(R.string.section_general)) {
                    OrcaNavRow(
                        label = stringResource(R.string.voice_settings),
                        value = stringResource(prefs.voicePrimary.shortLabel()),
                        icon = Icons.Rounded.Mic,
                        iconTint = colors.live,
                        onClick = onVoiceSettings,
                    )
                    OrcaDivider()
                    OrcaNavRow(
                        label = stringResource(R.string.permissions),
                        icon = Icons.Rounded.Security,
                        badge = missingPermissions,
                        onClick = onPermissions,
                    )
                    OrcaDivider()
                    OrcaNavRow(
                        label = stringResource(R.string.language),
                        value = stringResource(prefs.language.label()),
                        icon = Icons.Rounded.Language,
                        onClick = onLanguage,
                    )
                    OrcaDivider()
                    OrcaNavRow(
                        label = stringResource(R.string.appearance),
                        value = stringResource(prefs.appearance.label()),
                        icon = Icons.Rounded.Contrast,
                        onClick = onAppearance,
                    )
                }
            }
            item {
                OrcaGroup(title = stringResource(R.string.section_support)) {
                    val context = LocalContext.current
                    if (UpdateCenter.isHere(context)) {
                        OrcaNavRow(
                            label = stringResource(R.string.app_update),
                            icon = Icons.Rounded.Sync,
                            onClick = { UpdateCenter.open(context) },
                        )
                        OrcaDivider()
                    }
                    OrcaNavRow(
                        label = stringResource(R.string.diagnostics_center),
                        icon = Icons.Rounded.BugReport,
                        iconTint = colors.warn,
                        onClick = onDiagnostics,
                    )
                    OrcaDivider()
                    OrcaNavRow(
                        label = stringResource(R.string.about),
                        value = BuildConfig.VERSION_NAME,
                        icon = Icons.Rounded.Info,
                        onClick = onAbout,
                    )
                }
            }
            item {
                OrcaGroup {
                    OrcaNavRow(
                        label = stringResource(R.string.exit_close_completely),
                        icon = Icons.Rounded.PowerSettingsNew,
                        iconTint = colors.danger,
                        labelColor = colors.danger,
                        showChevron = false,
                        onClick = onRequestCloseApp,
                    )
                }
            }
        }
    }

    if (confirmDisconnect) {
        OrcaAlertPanel(
            title = stringResource(R.string.disconnect_pc_title),
            message = stringResource(R.string.disconnect_pc_body),
            cancel = stringResource(R.string.cancel),
            confirm = stringResource(R.string.disconnect_pc),
            confirmColor = colors.danger,
            onCancel = { confirmDisconnect = false },
            onConfirm = { confirmDisconnect = false; onDisconnectPc() },
        )
    }
}

@Composable
fun PermissionsScreen(
    permissions: PermissionSnapshot,
    onRequest: (PermissionKind) -> Unit,
    onOpenAppInfo: () -> Unit,
    onBack: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    OrcaPage(stringResource(R.string.permissions), "permissions_page", onBack = onBack) {
        item {
            OrcaGroup {
                PermissionKind.entries.forEachIndexed { idx, kind ->
                    if (idx > 0) OrcaDivider()
                    val ok = kind.granted(permissions)
                    OrcaNavRow(
                        label = stringResource(kind.label),
                        subtitle = stringResource(kind.use),
                        value = stringResource(if (ok) R.string.enabled else R.string.enable),
                        labelColor = if (ok) colors.text else colors.text,
                        showChevron = !ok,
                        onClick = { if (!ok) onRequest(kind) },
                    )
                }
            }
        }
        item {
            OrcaGroup {
                OrcaNavRow(stringResource(R.string.app_info), onClick = onOpenAppInfo)
            }
        }
    }
}

@Composable
fun LanguageScreen(current: AppLanguage, onSelect: (AppLanguage) -> Unit, onBack: () -> Unit) {
    OrcaPage(stringResource(R.string.language), "language_page", onBack = onBack) {
        item {
            OrcaGroup {
                AppLanguage.entries.forEachIndexed { idx, lang ->
                    if (idx > 0) OrcaDivider()
                    OrcaCheckRow(stringResource(lang.label()), lang == current) { onSelect(lang) }
                }
            }
        }
    }
}

@Composable
fun AppearanceScreen(current: AppearanceMode, onSelect: (AppearanceMode) -> Unit, onBack: () -> Unit) {
    OrcaPage(stringResource(R.string.appearance), "appearance_page", onBack = onBack) {
        item {
            OrcaGroup {
                AppearanceMode.entries.forEachIndexed { idx, mode ->
                    if (idx > 0) OrcaDivider()
                    OrcaCheckRow(stringResource(mode.label()), mode == current) { onSelect(mode) }
                }
            }
        }
    }
}

@Composable
fun VoiceSettingsScreen(
    prefs: AppPreferences,
    permissions: PermissionSnapshot,
    connection: ConnectionState,
    pcVoiceStatus: PcVoiceStatus,
    onSelectPrimary: (VoiceEngine) -> Unit,
    onSelectVoiceLanguage: (VoiceLanguage) -> Unit,
    onToggleAutoFallback: (Boolean) -> Unit,
    onRequestMic: () -> Unit,
    onRefreshPcVoice: () -> Unit,
    onBack: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    val context = LocalContext.current
    val androidAvailable = remember(context) { SpeechRecognizer.isRecognitionAvailable(context) }
    val pcConnected = connection == ConnectionState.CONNECTED_WIFI || connection == ConnectionState.CONNECTED_TAILSCALE

    LaunchedEffect(pcConnected) {
        if (pcConnected) onRefreshPcVoice()
    }

    OrcaPage(stringResource(R.string.voice_settings), "voice_settings_page", onBack = onBack) {
        item {
            OrcaGroup(title = stringResource(R.string.voice_primary_section)) {
                OrcaCheckRow(
                    label = stringResource(R.string.voice_engine_android),
                    checked = prefs.voicePrimary == VoiceEngine.ANDROID,
                    subtitle = stringResource(R.string.voice_engine_android_desc),
                    onClick = { onSelectPrimary(VoiceEngine.ANDROID) },
                )
                OrcaDivider()
                OrcaCheckRow(
                    label = stringResource(R.string.voice_engine_pc),
                    checked = prefs.voicePrimary == VoiceEngine.PC,
                    subtitle = stringResource(R.string.voice_engine_pc_desc),
                    onClick = { onSelectPrimary(VoiceEngine.PC) },
                )
            }
        }
        item {
            OrcaGroup(title = stringResource(R.string.voice_language_section)) {
                OrcaCheckRow(
                    label = stringResource(R.string.voice_lang_arabic),
                    checked = prefs.voiceLanguage == VoiceLanguage.ARABIC,
                    onClick = { onSelectVoiceLanguage(VoiceLanguage.ARABIC) },
                )
                OrcaDivider()
                OrcaCheckRow(
                    label = stringResource(R.string.voice_lang_english),
                    checked = prefs.voiceLanguage == VoiceLanguage.ENGLISH,
                    onClick = { onSelectVoiceLanguage(VoiceLanguage.ENGLISH) },
                )
                OrcaDivider()
                OrcaCheckRow(
                    label = stringResource(R.string.voice_lang_system),
                    checked = prefs.voiceLanguage == VoiceLanguage.SYSTEM,
                    onClick = { onSelectVoiceLanguage(VoiceLanguage.SYSTEM) },
                )
            }
        }
        item {
            val backupHint = stringResource(
                if (prefs.voicePrimary == VoiceEngine.ANDROID) R.string.voice_backup_hint_pc
                else R.string.voice_backup_hint_android,
            )
            OrcaGroup(title = stringResource(R.string.voice_backup_section)) {
                OrcaSwitchRow(
                    label = stringResource(R.string.voice_auto_fallback),
                    subtitle = backupHint,
                    checked = prefs.voiceAutoFallback,
                    onChange = onToggleAutoFallback,
                )
            }
        }
        item {
            val pcValue = when {
                !pcConnected -> stringResource(R.string.voice_status_pc_offline)
                !pcVoiceStatus.checked -> stringResource(R.string.voice_status_checking)
                pcVoiceStatus.available -> pcVoiceStatus.model.ifBlank { stringResource(R.string.voice_status_ready) }
                else -> stringResource(R.string.voice_status_unavailable)
            }
            OrcaGroup(title = stringResource(R.string.voice_status_section)) {
                OrcaNavRow(
                    label = stringResource(R.string.perm_microphone),
                    value = stringResource(if (permissions.microphone) R.string.enabled else R.string.enable),
                    showChevron = !permissions.microphone,
                    onClick = { if (!permissions.microphone) onRequestMic() },
                )
                OrcaDivider()
                OrcaNavRow(
                    label = stringResource(R.string.voice_status_android_label),
                    value = stringResource(if (androidAvailable) R.string.voice_status_ready else R.string.voice_status_unavailable),
                    showChevron = false,
                    onClick = {},
                )
                OrcaDivider()
                OrcaNavRow(
                    label = stringResource(R.string.voice_status_pc_label),
                    value = pcValue,
                    icon = Icons.Rounded.Refresh,
                    iconTint = if (pcConnected && pcVoiceStatus.available) colors.ok else colors.secondary,
                    showChevron = false,
                    onClick = onRefreshPcVoice,
                )
            }
        }
    }
}

@Composable
fun AboutScreen(desktopVersion: String, onBack: () -> Unit) {
    val colors = LocalOrcaColors.current
    OrcaPage(stringResource(R.string.about), "about_page", onBack = onBack) {
        item {
            OrcaGroup {
                Column(
                    Modifier.fillMaxWidth().padding(22.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Image(
                        painterResource(R.drawable.ic_orca_mark),
                        null,
                        Modifier.size(64.dp).clip(RoundedCornerShape(16.dp)),
                    )
                    Text(stringResource(R.string.app_name), style = OrcaType.title, color = colors.text)
                    Text(stringResource(R.string.version_format, BuildConfig.VERSION_NAME), style = OrcaType.footnote, color = colors.secondary)
                    if (desktopVersion.isNotBlank()) {
                        Text("PC v$desktopVersion", style = OrcaType.caption, color = colors.tertiary)
                    }
                    Spacer(Modifier.height(4.dp))
                    Text(stringResource(R.string.about_description), style = OrcaType.callout, color = colors.secondary, textAlign = TextAlign.Center)
                }
            }
        }
    }
}
