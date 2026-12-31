package com.mahmoud.orcacontrol.ui.components

import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.media.AudioAttributes
import android.media.MediaPlayer
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.widget.MediaController
import android.widget.VideoView
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.Description
import androidx.compose.material.icons.rounded.Download
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.OpenInFull
import androidx.compose.material.icons.rounded.Pause
import androidx.compose.material.icons.rounded.PlayArrow
import androidx.compose.material.icons.rounded.Videocam
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.FileProvider
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.DownloadedChatFile
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.net.URLDecoder

private fun extractDisplayFileName(src: String, fallback: String): String {
    val clean = src.substringBefore('?').substringBefore('#').trim()
    val raw = clean.substringAfterLast('/').substringAfterLast('\\')
    val decoded = runCatching { URLDecoder.decode(raw, "UTF-8") }.getOrDefault(raw)
    return decoded.ifBlank { fallback }
}

private fun extractExtUpper(src: String): String {
    val clean = src.substringBefore('?').substringBefore('#').trim()
    return clean.substringAfterLast('.', "").uppercase().takeIf { it.length in 1..6 }.orEmpty()
}

private fun fmtMediaClock(ms: Int): String {
    val totalSec = (ms / 1000).coerceAtLeast(0)
    val min = totalSec / 60
    val sec = totalSec % 60
    return "$min:${sec.toString().padStart(2, '0')}"
}

private suspend fun saveAndOpenChatFile(
    context: Context,
    downloaded: DownloadedChatFile,
    onToast: (String) -> Unit,
) {
    val saved = withContext(Dispatchers.IO) {
        saveCopyToDownloads(context, downloaded.file, downloaded.fileName, downloaded.mime)
    }
    if (saved) {
        onToast(context.getString(R.string.file_saved_downloads, downloaded.fileName))
    }
    runCatching {
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", downloaded.file)
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, downloaded.mime)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        context.startActivity(intent)
    }
}

private fun saveCopyToDownloads(context: Context, source: File, fileName: String, mime: String): Boolean {
    return runCatching {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val values = ContentValues().apply {
                put(MediaStore.Downloads.DISPLAY_NAME, fileName)
                put(MediaStore.Downloads.MIME_TYPE, mime)
                put(MediaStore.Downloads.RELATIVE_PATH, "${Environment.DIRECTORY_DOWNLOADS}/OrcaControl")
            }
            val resolver = context.contentResolver
            val uri = resolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values) ?: return false
            resolver.openOutputStream(uri)?.use { out ->
                source.inputStream().use { input -> input.copyTo(out) }
            } ?: return false
            true
        } else {
            val dir = context.getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS) ?: return false
            dir.mkdirs()
            source.copyTo(File(dir, fileName), overwrite = true)
            true
        }
    }.getOrDefault(false)
}

@Composable
fun ChatAudioCard(
    src: String,
    alt: String,
    sessionId: String?,
    workspacePath: String?,
    onLoadChatFile: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<DownloadedChatFile>,
    onToast: (String) -> Unit,
) {
    val colors = LocalOrcaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    val fileName = remember(src, alt) { extractDisplayFileName(src, alt.ifBlank { "audio" }) }
    val ext = remember(src) { extractExtUpper(src) }
    val audioKindLabel = stringResource(R.string.media_audio_label)
    val subtitle = if (ext.isNotEmpty()) "$ext · $audioKindLabel" else audioKindLabel
    val unavailableMsg = stringResource(R.string.media_unavailable)
    val downloadFailedMsg = stringResource(R.string.file_download_failed)

    var loading by remember(src) { mutableStateOf(false) }
    var saving by remember(src) { mutableStateOf(false) }
    var failed by remember(src) { mutableStateOf(false) }
    var playing by remember(src) { mutableStateOf(false) }
    var durationMs by remember(src) { mutableIntStateOf(0) }
    var positionMs by remember(src) { mutableIntStateOf(0) }
    var downloaded by remember(src) { mutableStateOf<DownloadedChatFile?>(null) }
    var player by remember(src) { mutableStateOf<MediaPlayer?>(null) }

    DisposableEffect(src) {
        onDispose {
            runCatching {
                player?.stop()
                player?.release()
            }
            player = null
        }
    }

    LaunchedEffect(playing, player) {
        while (playing && player != null) {
            positionMs = runCatching { player?.currentPosition ?: positionMs }.getOrDefault(positionMs)
            delay(200L)
        }
    }

    fun startOrTogglePlay() {
        val current = player
        if (current != null) {
            if (playing) {
                runCatching { current.pause() }
                playing = false
            } else {
                runCatching { current.start() }
                playing = true
            }
            return
        }
        scope.launch {
            loading = true
            failed = false
            val fileRes = downloaded?.let { Result.success(it) }
                ?: onLoadChatFile(sessionId, src, workspacePath)
            fileRes.onSuccess { item ->
                downloaded = item
                val mp = runCatching {
                    MediaPlayer().apply {
                        setAudioAttributes(
                            AudioAttributes.Builder()
                                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                                .setUsage(AudioAttributes.USAGE_MEDIA)
                                .build(),
                        )
                        setDataSource(item.file.absolutePath)
                        prepare()
                    }
                }.getOrNull()
                if (mp == null) {
                    failed = true
                    onToast(unavailableMsg)
                } else {
                    mp.setOnCompletionListener {
                        playing = false
                        positionMs = 0
                        runCatching { mp.seekTo(0) }
                    }
                    durationMs = mp.duration.coerceAtLeast(0)
                    positionMs = 0
                    player = mp
                    runCatching { mp.start() }
                    playing = true
                }
            }.onFailure {
                failed = true
                onToast(unavailableMsg)
            }
            loading = false
        }
    }

    Column(
        Modifier.fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(colors.raised)
            .border(0.7.dp, colors.separator, RoundedCornerShape(14.dp))
            .padding(horizontal = 12.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Box(
                Modifier.size(38.dp).clip(RoundedCornerShape(10.dp))
                    .background(colors.live.copy(alpha = 0.14f)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Rounded.GraphicEq, null, tint = colors.live, modifier = Modifier.size(20.dp))
            }
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(1.dp)) {
                Text(
                    fileName,
                    style = OrcaType.subhead.copy(fontWeight = FontWeight.SemiBold, textDirection = TextDirection.Ltr),
                    color = colors.text,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(subtitle, style = OrcaType.caption, color = colors.secondary)
            }
            Box(
                Modifier.size(34.dp).clip(CircleShape).background(colors.surface)
                    .clickable(enabled = !saving) {
                        scope.launch {
                            saving = true
                            val res = downloaded?.let { Result.success(it) }
                                ?: onLoadChatFile(sessionId, src, workspacePath)
                            res.onSuccess { item ->
                                downloaded = item
                                saveAndOpenChatFile(context, item, onToast)
                            }.onFailure { onToast(downloadFailedMsg) }
                            saving = false
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                if (saving) {
                    CircularProgressIndicator(Modifier.size(15.dp), strokeWidth = 1.8.dp, color = colors.live)
                } else {
                    Icon(Icons.Rounded.Download, stringResource(R.string.save_file), tint = colors.secondary, modifier = Modifier.size(18.dp))
                }
            }
            Box(
                Modifier.size(38.dp).clip(CircleShape).background(colors.ink)
                    .clickable(enabled = !loading) { startOrTogglePlay() },
                contentAlignment = Alignment.Center,
            ) {
                if (loading) {
                    CircularProgressIndicator(Modifier.size(17.dp), strokeWidth = 2.dp, color = colors.onInk)
                } else {
                    Icon(
                        if (playing) Icons.Rounded.Pause else Icons.Rounded.PlayArrow,
                        stringResource(if (playing) R.string.media_pause else R.string.media_play),
                        tint = colors.onInk,
                        modifier = Modifier.size(21.dp),
                    )
                }
            }
        }

        if (failed) {
            Text(unavailableMsg, style = OrcaType.caption, color = colors.danger)
        } else {
            val dur = durationMs.coerceAtLeast(1)
            val progress = (positionMs.toFloat() / dur.toFloat()).coerceIn(0f, 1f)
            Row(
                Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Slider(
                    value = if (durationMs > 0) progress else 0f,
                    onValueChange = { frac ->
                        if (player != null && durationMs > 0) {
                            val target = (frac * durationMs).toInt().coerceIn(0, durationMs)
                            positionMs = target
                            runCatching { player?.seekTo(target) }
                        }
                    },
                    enabled = player != null && durationMs > 0,
                    colors = SliderDefaults.colors(
                        thumbColor = colors.live,
                        activeTrackColor = colors.live,
                        inactiveTrackColor = colors.surface,
                    ),
                    modifier = Modifier.weight(1f).height(26.dp),
                )
                Text(
                    if (durationMs > 0) "${fmtMediaClock(positionMs)} / ${fmtMediaClock(durationMs)}" else "0:00",
                    style = OrcaType.caption.copy(textDirection = TextDirection.Ltr),
                    color = colors.secondary,
                )
            }
        }
    }
}

@Composable
fun ChatVideoCard(
    src: String,
    alt: String,
    sessionId: String?,
    workspacePath: String?,
    onLoadChatFile: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<DownloadedChatFile>,
    onToast: (String) -> Unit,
) {
    val colors = LocalOrcaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    val fileName = remember(src, alt) { extractDisplayFileName(src, alt.ifBlank { "video" }) }
    val ext = remember(src) { extractExtUpper(src) }
    val videoKindLabel = stringResource(R.string.media_video_label)
    val subtitle = if (ext.isNotEmpty()) "$ext · $videoKindLabel" else videoKindLabel
    val unavailableMsg = stringResource(R.string.media_unavailable)
    val downloadFailedMsg = stringResource(R.string.file_download_failed)

    var loading by remember(src) { mutableStateOf(false) }
    var saving by remember(src) { mutableStateOf(false) }
    var failed by remember(src) { mutableStateOf(false) }
    var downloaded by remember(src) { mutableStateOf<DownloadedChatFile?>(null) }
    var showFullscreen by remember(src) { mutableStateOf(false) }

    Column(
        Modifier.fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(colors.raised)
            .border(0.7.dp, colors.separator, RoundedCornerShape(14.dp)),
    ) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 12.dp, vertical = 9.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Icon(Icons.Rounded.Videocam, null, tint = colors.live, modifier = Modifier.size(19.dp))
            Column(Modifier.weight(1f)) {
                Text(
                    fileName,
                    style = OrcaType.footnote.copy(fontWeight = FontWeight.SemiBold, textDirection = TextDirection.Ltr),
                    color = colors.text,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
                Text(subtitle, style = OrcaType.caption, color = colors.secondary)
            }
            if (downloaded != null) {
                Box(
                    Modifier.size(30.dp).clip(CircleShape).background(colors.surface)
                        .clickable { showFullscreen = true },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Rounded.OpenInFull, stringResource(R.string.visual_expand), tint = colors.live, modifier = Modifier.size(15.dp))
                }
            }
            Box(
                Modifier.size(30.dp).clip(CircleShape).background(colors.surface)
                    .clickable(enabled = !saving) {
                        scope.launch {
                            saving = true
                            val res = downloaded?.let { Result.success(it) }
                                ?: onLoadChatFile(sessionId, src, workspacePath)
                            res.onSuccess { item ->
                                downloaded = item
                                saveAndOpenChatFile(context, item, onToast)
                            }.onFailure { onToast(downloadFailedMsg) }
                            saving = false
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                if (saving) {
                    CircularProgressIndicator(Modifier.size(14.dp), strokeWidth = 1.8.dp, color = colors.live)
                } else {
                    Icon(Icons.Rounded.Download, stringResource(R.string.save_file), tint = colors.secondary, modifier = Modifier.size(16.dp))
                }
            }
        }
        OrcaDivider(0.dp)
        if (downloaded != null) {
            InlineVideoSurface(
                file = downloaded!!.file,
                modifier = Modifier.fillMaxWidth().height(210.dp).background(Color.Black),
            )
        } else {
            Box(
                Modifier.fillMaxWidth().height(150.dp).background(Color.Black.copy(alpha = 0.78f))
                    .clickable(enabled = !loading) {
                        scope.launch {
                            loading = true
                            failed = false
                            onLoadChatFile(sessionId, src, workspacePath)
                                .onSuccess { downloaded = it }
                                .onFailure {
                                    failed = true
                                    onToast(unavailableMsg)
                                }
                            loading = false
                        }
                    },
                contentAlignment = Alignment.Center,
            ) {
                when {
                    loading -> CircularProgressIndicator(Modifier.size(28.dp), strokeWidth = 2.4.dp, color = Color.White)
                    failed -> Text(unavailableMsg, style = OrcaType.footnote, color = Color.White.copy(alpha = 0.85f))
                    else -> Box(
                        Modifier.size(52.dp).clip(CircleShape).background(Color.White.copy(alpha = 0.22f)),
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(Icons.Rounded.PlayArrow, stringResource(R.string.media_play), tint = Color.White, modifier = Modifier.size(30.dp))
                    }
                }
            }
        }
    }

    if (showFullscreen && downloaded != null) {
        Dialog(
            onDismissRequest = { showFullscreen = false },
            properties = DialogProperties(usePlatformDefaultWidth = false),
        ) {
            Box(Modifier.fillMaxSize().background(Color.Black)) {
                InlineVideoSurface(
                    file = downloaded!!.file,
                    modifier = Modifier.fillMaxSize(),
                )
                Box(
                    Modifier.align(Alignment.TopEnd).padding(18.dp)
                        .size(40.dp).clip(CircleShape).background(Color.White.copy(alpha = 0.22f))
                        .clickable { showFullscreen = false },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(Icons.Rounded.Close, stringResource(R.string.close), tint = Color.White, modifier = Modifier.size(22.dp))
                }
            }
        }
    }
}

@Composable
private fun InlineVideoSurface(file: File, modifier: Modifier = Modifier) {
    AndroidView(
        modifier = modifier,
        factory = { ctx ->
            VideoView(ctx).apply {
                val ctrl = MediaController(ctx)
                ctrl.setAnchorView(this)
                setMediaController(ctrl)
                setVideoURI(Uri.fromFile(file))
                setOnPreparedListener { mp ->
                    mp.isLooping = false
                    start()
                }
            }
        },
        onRelease = { vv -> runCatching { vv.stopPlayback() } },
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ChatFileLinksRow(
    links: List<Pair<String, String>>,
    sessionId: String?,
    workspacePath: String?,
    onLoadChatFile: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<DownloadedChatFile>,
    onToast: (String) -> Unit,
) {
    val colors = LocalOrcaColors.current
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    var downloadingSrc by remember { mutableStateOf<String?>(null) }
    val failedMsg = stringResource(R.string.file_download_failed)

    FlowRow(
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        links.forEach { (label, src) ->
            val busyThis = downloadingSrc == src
            Row(
                Modifier.clip(RoundedCornerShape(9.dp))
                    .background(colors.live.copy(alpha = 0.12f))
                    .border(0.7.dp, colors.live.copy(alpha = 0.35f), RoundedCornerShape(9.dp))
                    .clickable(enabled = downloadingSrc == null) {
                        scope.launch {
                            downloadingSrc = src
                            onLoadChatFile(sessionId, src, workspacePath)
                                .onSuccess { item -> saveAndOpenChatFile(context, item, onToast) }
                                .onFailure { onToast(failedMsg) }
                            downloadingSrc = null
                        }
                    }
                    .padding(horizontal = 10.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                if (busyThis) {
                    CircularProgressIndicator(Modifier.size(13.dp), strokeWidth = 1.8.dp, color = colors.live)
                } else {
                    Icon(Icons.Rounded.Description, null, tint = colors.live, modifier = Modifier.size(15.dp))
                }
                Text(
                    label.ifBlank { extractDisplayFileName(src, "file") },
                    style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium, textDirection = TextDirection.Content),
                    color = colors.live,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}
