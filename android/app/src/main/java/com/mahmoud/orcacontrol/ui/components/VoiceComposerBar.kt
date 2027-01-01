package com.mahmoud.orcacontrol.ui.components

import android.Manifest
import android.content.pm.PackageManager
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material.icons.rounded.Stop
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import com.mahmoud.orcacontrol.OrcaApplication
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.AppPreferences
import com.mahmoud.orcacontrol.core.model.ConnectionState
import com.mahmoud.orcacontrol.core.model.PcTranscribeResult
import com.mahmoud.orcacontrol.core.model.PcVoiceStatus
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType
import com.mahmoud.orcacontrol.voice.VoiceDictationController
import com.mahmoud.orcacontrol.voice.VoiceUiState
import java.util.Locale

data class VoiceBinding(
    val controller: VoiceDictationController,
    val onMicTap: () -> Unit,
)

@Composable
fun rememberVoiceBinding(
    prefs: AppPreferences,
    connection: ConnectionState,
    pcVoiceStatus: PcVoiceStatus,
    onTranscribePc: suspend (ByteArray, String, String?) -> Result<PcTranscribeResult>,
    onTextReady: (String) -> Unit,
    onToast: (String) -> Unit,
    onPermissionChanged: () -> Unit,
): VoiceBinding {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val prefsState by rememberUpdatedState(prefs)
    val connState by rememberUpdatedState(connection)
    val pcStatusState by rememberUpdatedState(pcVoiceStatus)
    val textReadyState by rememberUpdatedState(onTextReady)
    val toastState by rememberUpdatedState(onToast)
    val transcribeState by rememberUpdatedState(onTranscribePc)

    val controller = remember(context) {
        VoiceDictationController(
            context = context,
            scope = scope,
            getPrimary = { prefsState.voicePrimary },
            getAutoFallback = { prefsState.voiceAutoFallback },
            getVoiceLanguage = { prefsState.voiceLanguage },
            isPcConnected = {
                connState == ConnectionState.CONNECTED_WIFI ||
                    connState == ConnectionState.CONNECTED_TAILSCALE
            },
            getPcVoiceStatus = { pcStatusState },
            transcribeOnPc = { bytes, ext, lang -> transcribeState(bytes, ext, lang) },
            onTextReady = { textReadyState(it) },
            onToast = { toastState(it) },
            onDiagnostic = { type, fields ->
                (context.applicationContext as? OrcaApplication)?.reports?.report(type, fields)
            },
        )
    }

    DisposableEffect(controller) {
        onDispose { controller.release() }
    }

    val micPermDeniedMsg = stringResource(R.string.voice_mic_permission_needed)
    val permLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        onPermissionChanged()
        if (granted) {
            controller.start()
        } else {
            toastState(micPermDeniedMsg)
        }
    }

    val onMicTap = remember(controller, context, permLauncher) {
        {
            val cur = controller.state.value
            if (cur is VoiceUiState.ListeningAndroid || cur is VoiceUiState.RecordingPc) {
                controller.stop()
            } else if (cur is VoiceUiState.TranscribingPc) {
                // Busy transcribing; ignore duplicate taps.
            } else {
                val granted = ContextCompat.checkSelfPermission(
                    context,
                    Manifest.permission.RECORD_AUDIO,
                ) == PackageManager.PERMISSION_GRANTED
                if (granted) {
                    controller.start()
                } else {
                    permLauncher.launch(Manifest.permission.RECORD_AUDIO)
                }
            }
        }
    }

    return remember(controller, onMicTap) { VoiceBinding(controller, onMicTap) }
}

@Composable
fun VoiceMicButton(
    state: VoiceUiState,
    enabled: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalOrcaColors.current
    val isActive = state is VoiceUiState.ListeningAndroid || state is VoiceUiState.RecordingPc
    val isTranscribing = state is VoiceUiState.TranscribingPc
    val bg = when {
        isActive -> colors.danger
        else -> colors.raised
    }
    val tint = when {
        isActive -> Color.White
        enabled -> colors.text
        else -> colors.tertiary
    }
    Box(
        modifier
            .size(40.dp)
            .clip(CircleShape)
            .background(bg)
            .clickable(enabled = enabled && !isTranscribing, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        when {
            isTranscribing -> CircularProgressIndicator(
                color = colors.live,
                strokeWidth = 2.dp,
                modifier = Modifier.size(18.dp),
            )
            isActive -> Icon(
                Icons.Rounded.Stop,
                contentDescription = stringResource(R.string.voice_mic_stop),
                tint = tint,
                modifier = Modifier.size(20.dp),
            )
            else -> Icon(
                Icons.Rounded.Mic,
                contentDescription = stringResource(R.string.voice_mic_start),
                tint = tint,
                modifier = Modifier.size(20.dp),
            )
        }
    }
}

@Composable
fun VoiceStatusBanner(
    state: VoiceUiState,
    onStop: () -> Unit,
    onCancel: () -> Unit,
    onRetryPc: () -> Unit,
    onUseAndroid: () -> Unit,
    onDiscard: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalOrcaColors.current
    when (state) {
        VoiceUiState.Idle -> Unit

        is VoiceUiState.ListeningAndroid -> {
            VoiceActiveRow(
                label = stringResource(
                    if (state.isBackup) R.string.voice_listening_android_backup
                    else R.string.voice_listening_android,
                ),
                preview = state.partialText,
                elapsedSec = state.elapsedSec,
                level = state.level,
                isBackup = state.isBackup,
                onCancel = onCancel,
                onStop = onStop,
                modifier = modifier,
            )
        }

        is VoiceUiState.RecordingPc -> {
            VoiceActiveRow(
                label = stringResource(
                    if (state.isBackup) R.string.voice_recording_pc_backup
                    else R.string.voice_recording_pc,
                ),
                preview = "",
                elapsedSec = state.elapsedSec,
                level = state.level,
                isBackup = state.isBackup,
                onCancel = onCancel,
                onStop = onStop,
                modifier = modifier,
            )
        }

        is VoiceUiState.TranscribingPc -> {
            Row(
                modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(14.dp))
                    .background(colors.raised)
                    .border(0.8.dp, colors.live.copy(alpha = 0.4f), RoundedCornerShape(14.dp))
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                CircularProgressIndicator(
                    color = colors.live,
                    strokeWidth = 2.dp,
                    modifier = Modifier.size(18.dp),
                )
                Text(
                    stringResource(R.string.voice_transcribing_pc),
                    style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium),
                    color = colors.text,
                    modifier = Modifier.weight(1f),
                )
                Box(
                    Modifier
                        .size(28.dp)
                        .clip(CircleShape)
                        .background(colors.surface)
                        .clickable(onClick = onCancel),
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Rounded.Close, stringResource(R.string.cancel), tint = colors.secondary, modifier = Modifier.size(16.dp))
                }
            }
        }

        is VoiceUiState.PcFailed -> {
            Column(
                modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(14.dp))
                    .background(colors.dangerBg)
                    .border(0.8.dp, colors.danger.copy(alpha = 0.35f), RoundedCornerShape(14.dp))
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    stringResource(state.messageRes),
                    style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium),
                    color = colors.danger,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (state.canFallbackToAndroid) {
                        SmallVoiceChip(
                            label = stringResource(R.string.voice_use_android_now),
                            icon = Icons.Rounded.Mic,
                            bg = colors.ink,
                            fg = colors.onInk,
                            onClick = onUseAndroid,
                        )
                    }
                    if (state.hasKeptRecording) {
                        SmallVoiceChip(
                            label = stringResource(R.string.voice_retry_pc),
                            icon = Icons.Rounded.Refresh,
                            bg = colors.surface,
                            fg = colors.text,
                            onClick = onRetryPc,
                        )
                    }
                    SmallVoiceChip(
                        label = stringResource(R.string.voice_discard),
                        icon = Icons.Rounded.Close,
                        bg = colors.surface,
                        fg = colors.secondary,
                        onClick = onDiscard,
                    )
                }
            }
        }
    }
}

@Composable
private fun VoiceActiveRow(
    label: String,
    preview: String,
    elapsedSec: Int,
    level: Float,
    isBackup: Boolean,
    onCancel: () -> Unit,
    onStop: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalOrcaColors.current
    val pulse by rememberInfiniteTransition(label = "micPulse").animateFloat(
        initialValue = 0.35f,
        targetValue = 1f,
        animationSpec = infiniteRepeatable(tween(650), RepeatMode.Reverse),
        label = "pulseAlpha",
    )
    Column(
        modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(colors.raised)
            .border(0.8.dp, colors.danger.copy(alpha = 0.4f), RoundedCornerShape(14.dp))
            .padding(horizontal = 12.dp, vertical = 9.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                Modifier
                    .size(9.dp)
                    .alpha(pulse)
                    .clip(CircleShape)
                    .background(colors.danger),
            )
            AudioBars(level = level, color = colors.danger)
            Text(
                label,
                style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium),
                color = colors.text,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (isBackup) {
                Box(
                    Modifier
                        .clip(RoundedCornerShape(6.dp))
                        .background(colors.warn.copy(alpha = 0.18f))
                        .padding(horizontal = 6.dp, vertical = 2.dp),
                ) {
                    Text(
                        stringResource(R.string.voice_backup_badge),
                        style = OrcaType.caption.copy(fontWeight = FontWeight.SemiBold),
                        color = colors.warn,
                    )
                }
            }
            Text(
                formatDuration(elapsedSec),
                style = OrcaType.caption.copy(fontWeight = FontWeight.SemiBold, textDirection = TextDirection.Ltr),
                color = colors.secondary,
            )
            Box(
                Modifier
                    .size(28.dp)
                    .clip(CircleShape)
                    .background(colors.surface)
                    .clickable(onClick = onCancel),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Rounded.Close, stringResource(R.string.voice_mic_cancel), tint = colors.secondary, modifier = Modifier.size(16.dp))
            }
            Box(
                Modifier
                    .size(28.dp)
                    .clip(CircleShape)
                    .background(colors.ok)
                    .clickable(onClick = onStop),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Rounded.Check, stringResource(R.string.voice_mic_stop), tint = Color.White, modifier = Modifier.size(16.dp))
            }
        }
        if (preview.isNotBlank()) {
            Text(
                preview,
                style = OrcaType.footnote.copy(textDirection = TextDirection.Content),
                color = colors.secondary,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

@Composable
private fun AudioBars(level: Float, color: Color) {
    val scales = listOf(0.55f, 1f, 0.75f, 0.9f)
    Row(
        horizontalArrangement = Arrangement.spacedBy(2.dp),
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.height(16.dp),
    ) {
        scales.forEach { factor ->
            val h = (4f + (12f * level * factor)).coerceIn(4f, 16f)
            Box(
                Modifier
                    .width(2.5.dp)
                    .height(h.dp)
                    .clip(RoundedCornerShape(2.dp))
                    .background(color),
            )
        }
    }
}

@Composable
private fun SmallVoiceChip(
    label: String,
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    bg: Color,
    fg: Color,
    onClick: () -> Unit,
) {
    Row(
        Modifier
            .clip(RoundedCornerShape(9.dp))
            .background(bg)
            .clickable(onClick = onClick)
            .padding(horizontal = 9.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Icon(icon, null, tint = fg, modifier = Modifier.size(14.dp))
        Text(label, style = OrcaType.caption.copy(fontWeight = FontWeight.SemiBold), color = fg)
    }
}

private fun formatDuration(sec: Int): String {
    val m = sec / 60
    val s = sec % 60
    return String.format(Locale.US, "%d:%02d", m, s)
}
