package com.mahmoud.orcacontrol.ui.components

import android.annotation.SuppressLint
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.util.Base64
import android.util.LruCache
import android.view.MotionEvent
import android.webkit.JavascriptInterface
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebSettings
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Close
import androidx.compose.material.icons.rounded.OpenInFull
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.ChatImageData
import com.mahmoud.orcacontrol.core.model.VisualDocument
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.ByteArrayInputStream
import java.net.HttpURLConnection
import java.net.URL
import kotlin.math.abs

sealed interface ChatContentBlock {
    data class Text(val content: String) : ChatContentBlock
    data class Code(val lang: String, val content: String) : ChatContentBlock
    data class Visual(
        val kind: String, // "orca" | "embed"
        val file: String?,
        val src: String?,
        val title: String,
    ) : ChatContentBlock
    data class Image(val src: String, val alt: String) : ChatContentBlock
    data class Audio(val src: String, val alt: String) : ChatContentBlock
    data class Video(val src: String, val alt: String) : ChatContentBlock
    data class FileLinks(val links: List<Pair<String, String>>) : ChatContentBlock
}

object ChatContentParser {
    private val ATTR_RE = Regex("""([a-zA-Z_-]+)\s*=\s*(?:"([^"]*)"|'([^']*)')""")
    private val ORCA_VISUAL_RE = Regex("""^::orca-visual\{([^}\n]*)\}$""")
    private val AGENT_EMBED_RE = Regex("""^<agent-embed\b([^>\n]*?)(?:/>|>\s*</agent-embed>)$""", RegexOption.IGNORE_CASE)
    private val MD_EMBED_OR_LINK_RE = Regex("""(!?)\[([^\]\n]*)\]\(([^)\n]+?)(?:\s+"[^"]*")?\)""")
    private val IMAGE_EXT_RE = Regex("""\.(png|jpe?g|gif|webp|avif|bmp|svg)$""", RegexOption.IGNORE_CASE)
    private val AUDIO_EXT_RE = Regex("""\.(wav|mp3|ogg|opus|m4a|aac|flac)$""", RegexOption.IGNORE_CASE)
    private val VIDEO_EXT_RE = Regex("""\.(mp4|m4v|webm|mov|mkv|ogv)$""", RegexOption.IGNORE_CASE)
    private val LOCAL_PATH_PREFIX_RE = Regex("""^(file://|[a-zA-Z]:[\\/]|/|\.\.?[\\/])""", RegexOption.IGNORE_CASE)
    private val FILE_EXT_RE = Regex("""\.[a-zA-Z0-9]{1,8}$""")
    private val LINK_SEP_RE = Regex("""^[\s·•|,/\\-]+$""")

    private fun parseAttrs(raw: String): Map<String, String> {
        val map = mutableMapOf<String, String>()
        ATTR_RE.findAll(raw).forEach { m ->
            val key = m.groupValues[1].lowercase()
            val value = m.groups[2]?.value ?: m.groups[3]?.value ?: ""
            map[key] = value
        }
        return map
    }

    private fun matchVisualLine(line: String): ChatContentBlock.Visual? {
        val trimmed = line.trim()
        ORCA_VISUAL_RE.matchEntire(trimmed)?.let { m ->
            val attrs = parseAttrs(m.groupValues[1])
            val file = attrs["file"]?.trim().orEmpty()
            if (file.isNotEmpty()) {
                return ChatContentBlock.Visual(
                    kind = "orca",
                    file = file,
                    src = null,
                    title = attrs["title"]?.trim().orEmpty(),
                )
            }
        }
        AGENT_EMBED_RE.matchEntire(trimmed)?.let { m ->
            val attrs = parseAttrs(m.groupValues[1])
            val src = attrs["src"]?.trim().orEmpty()
            if (src.isNotEmpty()) {
                return ChatContentBlock.Visual(
                    kind = "embed",
                    file = null,
                    src = src,
                    title = attrs["title"]?.trim().orEmpty(),
                )
            }
        }
        return null
    }

    private fun isRenderableImage(src: String): Boolean {
        val clean = src.trim().removePrefix("<").removeSuffix(">")
        val lower = clean.lowercase()
        if (lower.startsWith("https://") || lower.startsWith("http://") || lower.startsWith("data:image/")) {
            return true
        }
        val withoutQuery = clean.substringBefore('?').substringBefore('#')
        return IMAGE_EXT_RE.containsMatchIn(withoutQuery)
    }

    private fun isAudioSrc(src: String): Boolean {
        val clean = src.trim().removePrefix("<").removeSuffix(">")
        val lower = clean.lowercase()
        if (lower.startsWith("data:audio/")) return true
        val withoutQuery = clean.substringBefore('?').substringBefore('#')
        return AUDIO_EXT_RE.containsMatchIn(withoutQuery)
    }

    private fun isVideoSrc(src: String): Boolean {
        val clean = src.trim().removePrefix("<").removeSuffix(">")
        val lower = clean.lowercase()
        if (lower.startsWith("data:video/")) return true
        val withoutQuery = clean.substringBefore('?').substringBefore('#')
        return VIDEO_EXT_RE.containsMatchIn(withoutQuery)
    }

    private fun isLocalFileLink(src: String): Boolean {
        val clean = src.trim().removePrefix("<").removeSuffix(">")
        val lower = clean.lowercase()
        if (clean.isEmpty() || clean.startsWith("#") ||
            lower.startsWith("http://") || lower.startsWith("https://") ||
            lower.startsWith("mailto:") || lower.startsWith("tel:") ||
            lower.startsWith("javascript:") || lower.startsWith("data:")
        ) return false
        if (LOCAL_PATH_PREFIX_RE.containsMatchIn(clean)) return true
        val withoutQuery = clean.substringBefore('?').substringBefore('#')
        return FILE_EXT_RE.containsMatchIn(withoutQuery)
    }

    fun split(raw: String): List<ChatContentBlock> {
        val lines = raw.replace("\r\n", "\n").replace("\r", "\n").split("\n")
        val out = mutableListOf<ChatContentBlock>()
        val textBuf = StringBuilder()
        var inCode = false
        var codeLang = ""

        fun flushText() {
            val chunk = textBuf.toString().trimEnd()
            textBuf.clear()
            if (chunk.isBlank()) return
            var cursor = 0
            for (match in MD_EMBED_OR_LINK_RE.findAll(chunk)) {
                val isBang = match.groupValues[1] == "!"
                val label = match.groupValues[2].trim()
                val src = match.groupValues[3].trim().removePrefix("<").removeSuffix(">")

                val block: ChatContentBlock? = if (isBang) {
                    when {
                        isAudioSrc(src) -> ChatContentBlock.Audio(src = src, alt = label)
                        isVideoSrc(src) -> ChatContentBlock.Video(src = src, alt = label)
                        isRenderableImage(src) -> ChatContentBlock.Image(src = src, alt = label)
                        else -> null
                    }
                } else if (isLocalFileLink(src)) {
                    ChatContentBlock.FileLinks(listOf(label to src))
                } else null

                if (block == null) continue
                val beforeRaw = chunk.substring(cursor, match.range.first)
                val before = beforeRaw.trim()
                if (block is ChatContentBlock.FileLinks && out.lastOrNull() is ChatContentBlock.FileLinks &&
                    (before.isEmpty() || LINK_SEP_RE.matches(before))
                ) {
                    val prev = out.removeAt(out.lastIndex) as ChatContentBlock.FileLinks
                    out += ChatContentBlock.FileLinks(prev.links + block.links)
                } else {
                    if (before.isNotEmpty()) out += ChatContentBlock.Text(before)
                    out += block
                }
                cursor = match.range.last + 1
            }
            val tail = chunk.substring(cursor).trim()
            if (tail.isNotEmpty()) out += ChatContentBlock.Text(tail)
        }

        for (line in lines) {
            val trimmedStart = line.trimStart()
            if (trimmedStart.startsWith("```")) {
                if (!inCode) {
                    flushText()
                    inCode = true
                    codeLang = trimmedStart.removePrefix("```").trim()
                } else {
                    out += ChatContentBlock.Code(codeLang, textBuf.toString().trimEnd())
                    textBuf.clear()
                    inCode = false
                    codeLang = ""
                }
                continue
            }
            if (!inCode) {
                val vis = matchVisualLine(line)
                if (vis != null) {
                    flushText()
                    out += vis
                    continue
                }
            }
            if (textBuf.isNotEmpty()) textBuf.append('\n')
            textBuf.append(line)
        }
        if (inCode) {
            if (textBuf.isNotBlank()) out += ChatContentBlock.Code(codeLang, textBuf.toString().trimEnd())
        } else {
            flushText()
        }
        return out
    }
}

private val ALLOWED_VISUAL_CDN_HOSTS = setOf(
    "cdn.jsdelivr.net",
    "unpkg.com",
    "cdnjs.cloudflare.com",
    "esm.sh",
    "fonts.googleapis.com",
    "fonts.gstatic.com",
    "www.gstatic.com",
)

private fun isAllowedVisualRequest(uri: Uri?): Boolean {
    if (uri == null) return false
    val scheme = uri.scheme?.lowercase().orEmpty()
    if (scheme in setOf("about", "data", "blob")) return true
    if (scheme == "https") {
        val host = uri.host?.lowercase().orEmpty()
        return host in ALLOWED_VISUAL_CDN_HOSTS
    }
    return false
}

private class VisualHeightBridge(private val onHeightPx: (Int) -> Unit) {
    private val mainHandler = Handler(Looper.getMainLooper())

    @JavascriptInterface
    fun onHeight(px: Int) {
        if (px in 40..4000) {
            mainHandler.post { onHeightPx(px) }
        }
    }
}

@Composable
fun VisualEmbedCard(
    visual: ChatContentBlock.Visual,
    sessionId: String?,
    onLoadVisual: suspend (kind: String, sessionId: String?, file: String?, src: String?, theme: String, visualId: String) -> Result<VisualDocument>,
) {
    val colors = LocalOrcaColors.current
    val theme = if (colors.isDark) "dark" else "light"
    val visualKey = remember(visual, sessionId, theme) {
        "${visual.kind}|${sessionId.orEmpty()}|${visual.file.orEmpty()}|${visual.src.orEmpty()}|$theme"
    }

    var html by remember(visualKey) { mutableStateOf<String?>(null) }
    var failed by remember(visualKey) { mutableStateOf(false) }
    var loading by remember(visualKey) { mutableStateOf(true) }
    var heightDp by remember(visualKey) { mutableIntStateOf(300) }
    var showFullScreen by remember { mutableStateOf(false) }

    LaunchedEffect(visualKey) {
        loading = true
        failed = false
        val res = onLoadVisual(visual.kind, sessionId, visual.file, visual.src, theme, visualKey.hashCode().toString())
        res.onSuccess { doc ->
            if (doc.html.isNotBlank()) {
                html = doc.html
            } else {
                failed = true
            }
        }.onFailure {
            failed = true
        }
        loading = false
    }

    val titleText = visual.title.ifBlank { stringResource(R.string.visual_title) }

    Column(
        Modifier.fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(colors.background)
            .border(0.8.dp, colors.separator, RoundedCornerShape(12.dp)),
    ) {
        Row(
            Modifier.fillMaxWidth()
                .background(colors.raised)
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text(
                titleText,
                style = OrcaType.footnote.copy(fontWeight = FontWeight.SemiBold, textDirection = TextDirection.Content),
                color = colors.text,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f),
            )
            if (html != null) {
                Row(
                    Modifier.clip(RoundedCornerShape(8.dp))
                        .clickable { showFullScreen = true }
                        .padding(horizontal = 8.dp, vertical = 3.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Icon(Icons.Rounded.OpenInFull, null, tint = colors.live, modifier = Modifier.size(14.dp))
                    Text(
                        stringResource(R.string.visual_expand),
                        style = OrcaType.caption.copy(fontWeight = FontWeight.SemiBold),
                        color = colors.live,
                    )
                }
            }
        }
        OrcaDivider(0.dp)

        when {
            loading -> {
                Row(
                    Modifier.fillMaxWidth().padding(vertical = 26.dp, horizontal = 14.dp),
                    horizontalArrangement = Arrangement.Center,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp, color = colors.live)
                    Spacer(Modifier.width(10.dp))
                    Text(stringResource(R.string.visual_loading), style = OrcaType.footnote, color = colors.secondary)
                }
            }
            failed || html.isNullOrBlank() -> {
                Box(Modifier.fillMaxWidth().padding(14.dp)) {
                    Text(stringResource(R.string.visual_unavailable), style = OrcaType.footnote, color = colors.secondary)
                }
            }
            else -> {
                SandboxedVisualWebView(
                    html = html!!,
                    allowZoom = false,
                    onHeightChanged = { px -> heightDp = px.coerceIn(180, 520) },
                    modifier = Modifier.fillMaxWidth().height(heightDp.dp),
                )
            }
        }
    }

    if (showFullScreen && html != null) {
        Dialog(
            onDismissRequest = { showFullScreen = false },
            properties = DialogProperties(usePlatformDefaultWidth = false),
        ) {
            Column(
                Modifier.fillMaxSize().background(colors.background),
            ) {
                Row(
                    Modifier.fillMaxWidth().background(colors.surface)
                        .padding(horizontal = 14.dp, vertical = 10.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    Text(
                        titleText,
                        style = OrcaType.headline.copy(textDirection = TextDirection.Content),
                        color = colors.text,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    Box(
                        Modifier.size(36.dp).clip(RoundedCornerShape(18.dp))
                            .background(colors.raised)
                            .clickable { showFullScreen = false },
                        contentAlignment = Alignment.Center,
                    ) {
                        Icon(Icons.Rounded.Close, stringResource(R.string.close), tint = colors.text, modifier = Modifier.size(20.dp))
                    }
                }
                OrcaDivider(0.dp)
                SandboxedVisualWebView(
                    html = html!!,
                    allowZoom = true,
                    onHeightChanged = {},
                    modifier = Modifier.fillMaxWidth().weight(1f),
                )
            }
        }
    }
}

@SuppressLint("SetJavaScriptEnabled", "ClickableViewAccessibility")
@Composable
private fun SandboxedVisualWebView(
    html: String,
    allowZoom: Boolean,
    onHeightChanged: (Int) -> Unit,
    modifier: Modifier = Modifier,
) {
    AndroidView(
        modifier = modifier,
        factory = { ctx ->
            WebView(ctx).apply {
                setBackgroundColor(android.graphics.Color.TRANSPARENT)
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = false
                settings.allowFileAccess = false
                settings.allowContentAccess = false
                settings.cacheMode = WebSettings.LOAD_DEFAULT
                settings.mixedContentMode = WebSettings.MIXED_CONTENT_NEVER_ALLOW
                settings.setSupportZoom(allowZoom)
                settings.builtInZoomControls = allowZoom
                settings.displayZoomControls = false
                settings.useWideViewPort = true
                settings.loadWithOverviewMode = true

                addJavascriptInterface(VisualHeightBridge(onHeightChanged), "OrcaVisualBridge")

                webViewClient = object : WebViewClient() {
                    override fun shouldOverrideUrlLoading(view: WebView?, request: WebResourceRequest?): Boolean = true

                    override fun shouldInterceptRequest(
                        view: WebView?,
                        request: WebResourceRequest?,
                    ): WebResourceResponse? {
                        val uri = request?.url
                        if (isAllowedVisualRequest(uri)) return null
                        return WebResourceResponse("text/plain", "utf-8", 403, "Blocked", emptyMap(), ByteArrayInputStream(ByteArray(0)))
                    }
                }

                // Allow horizontal dragging of sliders/charts inside LazyColumn without fighting vertical scroll
                var downX = 0f
                var downY = 0f
                setOnTouchListener { v, ev ->
                    when (ev.actionMasked) {
                        MotionEvent.ACTION_DOWN -> {
                            downX = ev.x
                            downY = ev.y
                            if (!allowZoom) v.parent?.requestDisallowInterceptTouchEvent(true)
                        }
                        MotionEvent.ACTION_MOVE -> {
                            if (!allowZoom) {
                                val dx = abs(ev.x - downX)
                                val dy = abs(ev.y - downY)
                                // Release back to LazyColumn only on clear vertical scroll
                                if (dy > dx * 1.4f && dy > 24f) {
                                    v.parent?.requestDisallowInterceptTouchEvent(false)
                                } else {
                                    v.parent?.requestDisallowInterceptTouchEvent(true)
                                }
                            }
                        }
                        MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                            v.parent?.requestDisallowInterceptTouchEvent(false)
                        }
                    }
                    false
                }

                tag = html
                loadDataWithBaseURL("https://orca-visual.invalid/", html, "text/html", "utf-8", null)
            }
        },
        update = { wv ->
            if (wv.tag != html) {
                wv.tag = html
                wv.loadDataWithBaseURL("https://orca-visual.invalid/", html, "text/html", "utf-8", null)
            }
        },
        onRelease = { wv ->
            wv.stopLoading()
            wv.removeJavascriptInterface("OrcaVisualBridge")
            wv.destroy()
        },
    )
}

private object ChatBitmapCache {
    // Cache up to ~18 MiB of decoded chat & reviewed-tool thumbnails across LazyColumn scrolls.
    private val cache = object : LruCache<String, Bitmap>(18 * 1024) {
        override fun sizeOf(key: String, value: Bitmap): Int = (value.byteCount / 1024).coerceAtLeast(1)
    }

    fun get(key: String): Bitmap? = cache.get(key)
    fun put(key: String, bmp: Bitmap) {
        cache.put(key, bmp)
    }
}

private suspend fun loadChatBitmapCached(
    src: String,
    sessionId: String?,
    workspacePath: String?,
    onLoadChatImage: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<ChatImageData>,
): Bitmap? {
    val key = "${sessionId.orEmpty()}|${workspacePath.orEmpty()}|$src"
    ChatBitmapCache.get(key)?.let { return it }
    val bmp = withContext(Dispatchers.IO) {
        runCatching {
            val lower = src.lowercase()
            val bytes = when {
                lower.startsWith("data:image/") -> decodeDataUrlBytes(src)
                lower.startsWith("https://") || lower.startsWith("http://") -> downloadBoundedBytes(src)
                else -> {
                    val res = onLoadChatImage(sessionId, src, workspacePath).getOrNull()
                    res?.dataUrl?.let(::decodeDataUrlBytes)
                }
            }
            bytes?.let { decodeScaledBitmap(it, maxDim = 1400) }
        }.getOrNull()
    }
    if (bmp != null) ChatBitmapCache.put(key, bmp)
    return bmp
}

@Composable
fun ChatImageThumb(
    src: String,
    alt: String,
    sessionId: String?,
    workspacePath: String?,
    size: Dp = 34.dp,
    onLoadChatImage: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<ChatImageData>,
) {
    val colors = LocalOrcaColors.current
    val cacheKey = remember(src, sessionId, workspacePath) { "${sessionId.orEmpty()}|${workspacePath.orEmpty()}|$src" }
    var bitmap by remember(cacheKey) { mutableStateOf(ChatBitmapCache.get(cacheKey)) }
    var failed by remember(cacheKey) { mutableStateOf(false) }
    var fullscreen by remember { mutableStateOf(false) }

    LaunchedEffect(cacheKey) {
        if (bitmap != null) return@LaunchedEffect
        failed = false
        val loaded = loadChatBitmapCached(src, sessionId, workspacePath, onLoadChatImage)
        bitmap = loaded
        failed = loaded == null
    }

    if (failed) return
    val shape = RoundedCornerShape(if (size >= 44.dp) 8.dp else 6.dp)
    if (bitmap == null) {
        Box(
            Modifier.size(size).clip(shape)
                .background(colors.raised)
                .border(0.6.dp, colors.separator, shape),
        )
        return
    }
    Image(
        bitmap = bitmap!!.asImageBitmap(),
        contentDescription = alt.ifBlank { null },
        contentScale = ContentScale.Crop,
        modifier = Modifier
            .size(size)
            .clip(shape)
            .background(colors.background)
            .border(0.6.dp, colors.separator, shape)
            .clickable { fullscreen = true },
    )
    if (fullscreen) {
        ImageLightboxDialog(bitmap = bitmap!!, alt = alt, onDismiss = { fullscreen = false })
    }
}

@Composable
private fun ImageLightboxDialog(bitmap: Bitmap, alt: String, onDismiss: () -> Unit) {
    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false),
    ) {
        Box(
            Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.94f))
                .clickable(onClick = onDismiss),
            contentAlignment = Alignment.Center,
        ) {
            Image(
                bitmap = bitmap.asImageBitmap(),
                contentDescription = alt.ifBlank { null },
                contentScale = ContentScale.Fit,
                modifier = Modifier.fillMaxSize().padding(16.dp),
            )
            Box(
                Modifier.align(Alignment.TopEnd).padding(18.dp)
                    .size(40.dp).clip(RoundedCornerShape(20.dp))
                    .background(Color.White.copy(alpha = 0.18f))
                    .clickable(onClick = onDismiss),
                contentAlignment = Alignment.Center,
            ) {
                Icon(Icons.Rounded.Close, stringResource(R.string.close), tint = Color.White, modifier = Modifier.size(22.dp))
            }
        }
    }
}

@Composable
fun ChatImageCard(
    src: String,
    alt: String,
    sessionId: String?,
    workspacePath: String?,
    onLoadChatImage: suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<ChatImageData>,
) {
    val colors = LocalOrcaColors.current
    val cacheKey = remember(src, sessionId, workspacePath) { "${sessionId.orEmpty()}|${workspacePath.orEmpty()}|$src" }
    var bitmap by remember(cacheKey) { mutableStateOf(ChatBitmapCache.get(cacheKey)) }
    var failed by remember(cacheKey) { mutableStateOf(false) }
    var loading by remember(cacheKey) { mutableStateOf(bitmap == null) }
    var fullscreen by remember { mutableStateOf(false) }

    LaunchedEffect(cacheKey) {
        if (bitmap != null) {
            loading = false
            failed = false
            return@LaunchedEffect
        }
        loading = true
        failed = false
        val loaded = loadChatBitmapCached(src, sessionId, workspacePath, onLoadChatImage)
        bitmap = loaded
        failed = loaded == null
        loading = false
    }

    when {
        loading -> {
            Box(
                Modifier.fillMaxWidth().height(110.dp)
                    .clip(RoundedCornerShape(12.dp)).background(colors.raised),
                contentAlignment = Alignment.Center,
            ) {
                CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp, color = colors.secondary)
            }
        }
        failed || bitmap == null -> {
            Box(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp))
                    .background(colors.raised).padding(10.dp),
            ) {
                Text(
                    alt.ifBlank { stringResource(R.string.image_unavailable) },
                    style = OrcaType.caption,
                    color = colors.secondary,
                )
            }
        }
        else -> {
            Image(
                bitmap = bitmap!!.asImageBitmap(),
                contentDescription = alt.ifBlank { null },
                contentScale = ContentScale.Fit,
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(max = 360.dp)
                    .clip(RoundedCornerShape(12.dp))
                    .background(colors.background)
                    .border(0.6.dp, colors.separator, RoundedCornerShape(12.dp))
                    .clickable { fullscreen = true },
            )
            if (fullscreen) {
                ImageLightboxDialog(bitmap = bitmap!!, alt = alt, onDismiss = { fullscreen = false })
            }
        }
    }
}

private fun decodeDataUrlBytes(dataUrl: String): ByteArray? {
    val comma = dataUrl.indexOf(',')
    if (comma < 0) return null
    val header = dataUrl.substring(0, comma).lowercase()
    val payload = dataUrl.substring(comma + 1)
    return if (header.contains(";base64")) {
        runCatching { Base64.decode(payload, Base64.DEFAULT) }.getOrNull()
    } else null
}

private fun downloadBoundedBytes(urlStr: String, maxBytes: Int = 6 * 1024 * 1024): ByteArray? {
    val conn = URL(urlStr).openConnection() as HttpURLConnection
    return try {
        conn.connectTimeout = 6_000
        conn.readTimeout = 10_000
        if (conn.responseCode !in 200..299) return null
        conn.inputStream.use { input ->
            val buf = ByteArray(8192)
            val out = java.io.ByteArrayOutputStream()
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                if (out.size() + n > maxBytes) return null
                out.write(buf, 0, n)
            }
            out.toByteArray()
        }
    } finally {
        conn.disconnect()
    }
}

private fun decodeScaledBitmap(bytes: ByteArray, maxDim: Int = 1800): Bitmap? {
    val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
    if (bounds.outWidth <= 0 || bounds.outHeight <= 0) return null
    var sample = 1
    while (bounds.outWidth / sample > maxDim || bounds.outHeight / sample > maxDim) {
        sample *= 2
    }
    val opts = BitmapFactory.Options().apply { inSampleSize = sample }
    return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
}
