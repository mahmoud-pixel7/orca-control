package com.mahmoud.orcacontrol.ui.components

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateDpAsState
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowLeft
import androidx.compose.material.icons.automirrored.rounded.KeyboardArrowRight
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.ContentCopy
import androidx.compose.material.icons.rounded.Refresh
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.rotate
import androidx.compose.ui.draw.shadow
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ColorFilter
import androidx.compose.ui.graphics.ColorMatrix
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalClipboardManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextDirection
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.ChatImageData
import com.mahmoud.orcacontrol.core.model.DownloadedChatFile
import com.mahmoud.orcacontrol.core.model.VisualDocument
import com.mahmoud.orcacontrol.ui.theme.LocalOrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaColors
import com.mahmoud.orcacontrol.ui.theme.OrcaType
import java.text.SimpleDateFormat
import java.util.Calendar
import java.util.Date
import java.util.Locale

@Composable
fun OrcaGroup(modifier: Modifier = Modifier, title: String? = null, content: @Composable ColumnScope.() -> Unit) {
    val colors = LocalOrcaColors.current
    Column(modifier.fillMaxWidth()) {
        if (title != null) OrcaSectionTitle(title)
        Column(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(colors.surface),
            content = content,
        )
    }
}

@Composable
fun OrcaSectionTitle(title: String, modifier: Modifier = Modifier) {
    Text(
        title,
        style = OrcaType.footnote.copy(fontWeight = FontWeight.Medium),
        color = LocalOrcaColors.current.secondary,
        modifier = modifier.padding(start = 16.dp, end = 16.dp, bottom = 7.dp).semantics { heading() },
    )
}

@Composable
fun OrcaDivider(start: Dp = 16.dp) {
    Box(
        Modifier.fillMaxWidth().padding(start = start).height(0.6.dp)
            .background(LocalOrcaColors.current.separator),
    )
}

@Composable
fun OrcaNavRow(
    label: String,
    tag: String = "",
    value: String? = null,
    subtitle: String? = null,
    icon: ImageVector? = null,
    iconTint: Color? = null,
    labelColor: Color? = null,
    badge: Int = 0,
    showChevron: Boolean = true,
    onClick: () -> Unit,
) {
    val colors = LocalOrcaColors.current
    Row(
        Modifier.fillMaxWidth()
            .clickable(role = Role.Button, onClick = onClick)
            .let { if (tag.isNotEmpty()) it.testTag(tag) else it }
            .heightIn(min = 52.dp)
            .padding(start = 16.dp, end = 12.dp, top = 10.dp, bottom = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Box(
                Modifier.size(30.dp).clip(RoundedCornerShape(8.dp))
                    .background((iconTint ?: colors.ink).copy(alpha = 0.12f)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(icon, null, tint = iconTint ?: colors.ink, modifier = Modifier.size(18.dp))
            }
            Spacer(Modifier.width(12.dp))
        }
        Column(Modifier.weight(1f)) {
            Text(label, style = OrcaType.body, color = labelColor ?: colors.text)
            if (!subtitle.isNullOrBlank()) {
                Text(subtitle, style = OrcaType.footnote, color = colors.secondary, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
        }
        if (badge > 0) {
            Box(
                Modifier.padding(horizontal = 6.dp).heightIn(min = 22.dp).widthIn(min = 22.dp)
                    .clip(CircleShape).background(colors.danger),
                contentAlignment = Alignment.Center,
            ) {
                Text(badge.toString(), style = OrcaType.caption.copy(fontWeight = FontWeight.Bold), color = Color.White)
            }
        }
        if (value != null) {
            Text(
                value,
                style = OrcaType.callout,
                color = colors.secondary,
                textAlign = TextAlign.End,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 8.dp, end = 2.dp).widthIn(max = 170.dp),
            )
        }
        if (showChevron) {
            Icon(
                Icons.AutoMirrored.Rounded.KeyboardArrowRight,
                null,
                tint = colors.tertiary,
                modifier = Modifier.size(20.dp),
            )
        }
    }
}

@Composable
fun OrcaSwitchRow(
    label: String,
    checked: Boolean,
    tag: String = "",
    subtitle: String? = null,
    icon: ImageVector? = null,
    onChange: (Boolean) -> Unit,
) {
    val colors = LocalOrcaColors.current
    Row(
        Modifier.fillMaxWidth()
            .toggleable(checked, role = Role.Switch, onValueChange = onChange)
            .let { if (tag.isNotEmpty()) it.testTag(tag) else it }
            .heightIn(min = 52.dp)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Box(
                Modifier.size(30.dp).clip(RoundedCornerShape(8.dp))
                    .background(colors.ink.copy(alpha = 0.1f)),
                contentAlignment = Alignment.Center,
            ) {
                Icon(icon, null, tint = colors.ink, modifier = Modifier.size(18.dp))
            }
            Spacer(Modifier.width(12.dp))
        }
        Column(Modifier.weight(1f)) {
            Text(label, style = OrcaType.body, color = colors.text)
            if (!subtitle.isNullOrBlank()) {
                Text(subtitle, style = OrcaType.footnote, color = colors.secondary)
            }
        }
        Spacer(Modifier.width(12.dp))
        AppleSwitch(checked)
    }
}

@Composable
fun AppleSwitch(checked: Boolean) {
    val colors = LocalOrcaColors.current
    val track by animateColorAsState(if (checked) colors.ok else colors.fill, label = "track")
    val position by animateDpAsState(if (checked) 22.dp else 2.dp, label = "thumb")
    Box(
        Modifier.size(51.dp, 31.dp).clip(CircleShape).background(track),
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(
            Modifier.offset { IntOffset(position.roundToPx(), 0) }
                .size(27.dp).shadow(2.dp, CircleShape).background(Color.White, CircleShape),
        )
    }
}

@Composable
fun OrcaCheckRow(label: String, checked: Boolean, tag: String = "", subtitle: String? = null, onClick: () -> Unit) {
    val colors = LocalOrcaColors.current
    Row(
        Modifier.fillMaxWidth()
            .selectable(checked, role = Role.RadioButton, onClick = onClick)
            .let { if (tag.isNotEmpty()) it.testTag(tag) else it }
            .heightIn(min = 52.dp)
            .padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.weight(1f)) {
            Text(label, style = OrcaType.body, color = colors.text)
            if (!subtitle.isNullOrBlank()) Text(subtitle, style = OrcaType.footnote, color = colors.secondary)
        }
        if (checked) Icon(Icons.Rounded.Check, null, tint = colors.live, modifier = Modifier.size(22.dp))
    }
}

@Composable
fun OrcaPrimaryButton(
    label: String,
    tag: String = "",
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    container: Color = LocalOrcaColors.current.ink,
    content: Color = LocalOrcaColors.current.onInk,
    icon: ImageVector? = null,
    onClick: () -> Unit,
) {
    Row(
        modifier.fillMaxWidth().alpha(if (enabled) 1f else 0.4f)
            .clip(RoundedCornerShape(14.dp)).background(container)
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .let { if (tag.isNotEmpty()) it.testTag(tag) else it }
            .heightIn(min = 52.dp).padding(horizontal = 16.dp, vertical = 12.dp),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        if (icon != null) {
            Icon(icon, null, tint = content, modifier = Modifier.size(20.dp))
            Spacer(Modifier.width(8.dp))
        }
        Text(label, style = OrcaType.headline, color = content, textAlign = TextAlign.Center)
    }
}

@Composable
fun OrcaSegmentedControl(
    items: List<Pair<String, String>>,
    selected: String,
    onSelect: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = LocalOrcaColors.current
    Row(
        modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp)).background(colors.raised).padding(3.dp),
        horizontalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        items.forEach { (key, label) ->
            val active = key == selected
            Box(
                Modifier.weight(1f).clip(RoundedCornerShape(8.dp))
                    .background(if (active) colors.surface else Color.Transparent)
                    .clickable(role = Role.Tab) { onSelect(key) }
                    .padding(vertical = 7.dp, horizontal = 6.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    label,
                    style = OrcaType.footnote.copy(fontWeight = if (active) FontWeight.SemiBold else FontWeight.Medium),
                    color = if (active) colors.text else colors.secondary,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
}

@Composable
fun OrcaPage(
    title: String,
    tag: String = "",
    onBack: () -> Unit,
    spacing: Dp = 20.dp,
    trailing: (@Composable () -> Unit)? = null,
    content: LazyListScope.() -> Unit,
) {
    val colors = LocalOrcaColors.current
    Column(Modifier.fillMaxSize().let { if (tag.isNotEmpty()) it.testTag(tag) else it }) {
        Row(
            Modifier.fillMaxWidth().padding(start = 6.dp, end = 12.dp).heightIn(min = 48.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Row(
                Modifier.clip(RoundedCornerShape(10.dp)).clickable(role = Role.Button, onClick = onBack)
                    .testTag("back").heightIn(min = 44.dp).padding(end = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.AutoMirrored.Rounded.KeyboardArrowLeft, null, tint = colors.live, modifier = Modifier.size(30.dp))
                Text(stringResource(R.string.back), style = OrcaType.body, color = colors.live)
            }
            Spacer(Modifier.weight(1f))
            trailing?.invoke()
        }
        LazyColumn(
            Modifier.fillMaxSize(),
            contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 28.dp),
            verticalArrangement = Arrangement.spacedBy(spacing),
        ) {
            item {
                Text(title, style = OrcaType.largeTitle, color = colors.text, modifier = Modifier.semantics { heading() })
            }
            content()
        }
    }
}

/** Apple-style centered modal dialog with hairline-divided two-action row. */
@Composable
fun OrcaAlertPanel(
    title: String,
    tag: String = "",
    message: String? = null,
    cancel: String,
    confirm: String,
    confirmColor: Color = LocalOrcaColors.current.live,
    confirmEnabled: Boolean = true,
    secondaryAction: Pair<String, () -> Unit>? = null,
    onCancel: () -> Unit,
    onConfirm: () -> Unit,
    body: @Composable ColumnScope.() -> Unit = {},
) {
    val colors = LocalOrcaColors.current
    Dialog(onDismissRequest = onCancel, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Column(
            Modifier.padding(horizontal = 24.dp).widthIn(max = 320.dp).fillMaxWidth()
                .clip(RoundedCornerShape(18.dp)).background(colors.surface)
                .let { if (tag.isNotEmpty()) it.testTag(tag) else it },
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Column(Modifier.padding(horizontal = 20.dp, vertical = 20.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(title, style = OrcaType.headline, color = colors.text, textAlign = TextAlign.Center)
                if (!message.isNullOrBlank()) {
                    Text(
                        message,
                        style = OrcaType.footnote,
                        color = colors.secondary,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.padding(top = 6.dp),
                    )
                }
                body()
            }
            if (secondaryAction != null) {
                // Stacked Apple action sheet style for 3 choices (e.g., Keep in background / Close completely / Cancel)
                OrcaDivider(0.dp)
                AlertActionRow(secondaryAction.first, colors.live, FontWeight.Medium, true, secondaryAction.second)
                OrcaDivider(0.dp)
                AlertActionRow(confirm, confirmColor, FontWeight.SemiBold, confirmEnabled, onConfirm)
                OrcaDivider(0.dp)
                AlertActionRow(cancel, colors.secondary, FontWeight.Normal, true, onCancel)
            } else {
                OrcaDivider(0.dp)
                Row(Modifier.fillMaxWidth().height(50.dp)) {
                    Box(
                        Modifier.weight(1f).height(50.dp).clickable(role = Role.Button, onClick = onCancel),
                        contentAlignment = Alignment.Center,
                    ) { Text(cancel, style = OrcaType.body, color = colors.secondary, maxLines = 1) }
                    Box(Modifier.width(0.6.dp).height(50.dp).background(colors.separator))
                    Box(
                        Modifier.weight(1f).height(50.dp).clickable(enabled = confirmEnabled, role = Role.Button, onClick = onConfirm),
                        contentAlignment = Alignment.Center,
                    ) {
                        Text(
                            confirm,
                            style = OrcaType.body.copy(fontWeight = FontWeight.SemiBold),
                            color = confirmColor.copy(alpha = if (confirmEnabled) 1f else 0.35f),
                            maxLines = 1,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun AlertActionRow(label: String, color: Color, weight: FontWeight, enabled: Boolean, onClick: () -> Unit) {
    Box(
        Modifier.fillMaxWidth().height(50.dp).clickable(enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, style = OrcaType.body.copy(fontWeight = weight), color = color.copy(alpha = if (enabled) 1f else 0.35f))
    }
}

@Composable
fun AgentMark(agentId: String?, size: Dp = 28.dp) {
    val colors = LocalOrcaColors.current
    val key = OrcaColors.agentKey(agentId)
    val accent = colors.agentColor(agentId)
    val resId = when (key) {
        "codex" -> R.drawable.ic_agent_codex
        "claude" -> R.drawable.ic_agent_claude
        "antigravity" -> R.drawable.ic_agent_antigravity
        "opencode" -> R.drawable.ic_agent_opencode
        "hermes" -> R.drawable.ic_agent_hermes
        else -> null
    }
    val radius = if (size <= 22.dp) 6.dp else 9.dp
    if (resId != null) {
        val invertForLight = !colors.isDark && key == "codex"
        val filter = if (invertForLight) ColorFilter.colorMatrix(
            ColorMatrix(
                floatArrayOf(
                    -1f, 0f, 0f, 0f, 255f,
                    0f, -1f, 0f, 0f, 255f,
                    0f, 0f, -1f, 0f, 255f,
                    0f, 0f, 0f, 1f, 0f,
                ),
            ),
        ) else null
        val isFlatLogo = key == "codex" || key == "claude"
        Box(
            Modifier.size(size).clip(RoundedCornerShape(radius))
                .background(if (isFlatLogo) Color.Transparent else colors.raised)
                .let { if (isFlatLogo) it else it.border(0.5.dp, colors.separator, RoundedCornerShape(radius)) },
            contentAlignment = Alignment.Center,
        ) {
            Image(
                painter = painterResource(resId),
                contentDescription = null,
                modifier = Modifier.fillMaxSize().padding(if (isFlatLogo) 1.5.dp else 0.dp),
                contentScale = ContentScale.Fit,
                colorFilter = filter,
            )
        }
    } else {
        val letter = when (key) {
            "claude" -> "CL"
            "gemini" -> "G"
            else -> agentId.orEmpty().take(2).uppercase().ifEmpty { "AI" }
        }
        Box(
            Modifier.size(size).clip(RoundedCornerShape(radius))
                .background(accent.copy(alpha = 0.18f)),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                letter,
                style = OrcaType.caption.copy(
                    fontSize = if (size <= 22.dp) 9.sp else 11.sp,
                    fontWeight = FontWeight.Bold,
                ),
                color = accent,
                maxLines = 1,
            )
        }
    }
}

@Composable
fun StatusDot(color: Color, pulsing: Boolean = false, size: Dp = 8.dp) {
    val alpha = if (pulsing) {
        val transition = rememberInfiniteTransition(label = "pulse")
        val anim by transition.animateFloat(
            initialValue = 1f,
            targetValue = 0.25f,
            animationSpec = infiniteRepeatable(tween(900), RepeatMode.Reverse),
            label = "dot",
        )
        anim
    } else 1f
    Box(Modifier.size(size).alpha(alpha).clip(CircleShape).background(color))
}

@Composable
fun SpinningRefreshButton(
    refreshing: Boolean,
    enabled: Boolean = true,
    tint: Color = LocalOrcaColors.current.secondary,
    size: Dp = 40.dp,
    iconSize: Dp = 22.dp,
    onClick: () -> Unit,
) {
    val rotation = if (refreshing) {
        val transition = rememberInfiniteTransition(label = "refreshSpin")
        val angle by transition.animateFloat(
            initialValue = 0f,
            targetValue = 360f,
            animationSpec = infiniteRepeatable(tween(durationMillis = 720, easing = LinearEasing)),
            label = "refreshAngle",
        )
        angle
    } else 0f
    Box(
        Modifier.size(size).clip(CircleShape)
            .clickable(enabled = enabled && !refreshing, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Icon(
            Icons.Rounded.Refresh,
            stringResource(R.string.refresh),
            tint = if (refreshing) LocalOrcaColors.current.live else tint,
            modifier = Modifier.size(iconSize).rotate(rotation),
        )
    }
}

fun fmtResetSmart(
    ms: Long,
    todayLabel: String,
    tomorrowLabel: String,
    nowMs: Long = System.currentTimeMillis(),
    locale: Locale = Locale.getDefault(),
): String {
    if (ms <= 0L) return ""
    val target = Calendar.getInstance(locale).apply { timeInMillis = ms }
    val today = Calendar.getInstance(locale).apply { timeInMillis = nowMs }
    val tomorrow = Calendar.getInstance(locale).apply {
        timeInMillis = nowMs
        add(Calendar.DAY_OF_YEAR, 1)
    }
    val timeStr = runCatching { SimpleDateFormat("h:mm a", locale).format(Date(ms)) }.getOrDefault("")
    val sameDay = target.get(Calendar.YEAR) == today.get(Calendar.YEAR) &&
        target.get(Calendar.DAY_OF_YEAR) == today.get(Calendar.DAY_OF_YEAR)
    if (sameDay) return if (todayLabel.isNotBlank()) "$todayLabel · $timeStr" else timeStr
    val isTomorrow = target.get(Calendar.YEAR) == tomorrow.get(Calendar.YEAR) &&
        target.get(Calendar.DAY_OF_YEAR) == tomorrow.get(Calendar.DAY_OF_YEAR)
    if (isTomorrow) return "$tomorrowLabel · $timeStr"
    val dateStr = runCatching { SimpleDateFormat("EEE d MMM", locale).format(Date(ms)) }.getOrDefault("")
    return if (dateStr.isNotBlank()) "$dateStr · $timeStr" else timeStr
}

fun dayKey(ms: Long, locale: Locale = Locale.getDefault()): String {
    if (ms <= 0L) return ""
    val c = Calendar.getInstance(locale).apply { timeInMillis = ms }
    return "${c.get(Calendar.YEAR)}-${c.get(Calendar.DAY_OF_YEAR)}"
}

fun fmtDayDivider(
    ms: Long,
    todayLabel: String,
    yesterdayLabel: String,
    nowMs: Long = System.currentTimeMillis(),
    locale: Locale = Locale.getDefault(),
): String {
    if (ms <= 0L) return ""
    val target = Calendar.getInstance(locale).apply { timeInMillis = ms }
    val today = Calendar.getInstance(locale).apply { timeInMillis = nowMs }
    val yesterday = Calendar.getInstance(locale).apply {
        timeInMillis = nowMs
        add(Calendar.DAY_OF_YEAR, -1)
    }
    val sameDay = target.get(Calendar.YEAR) == today.get(Calendar.YEAR) &&
        target.get(Calendar.DAY_OF_YEAR) == today.get(Calendar.DAY_OF_YEAR)
    if (sameDay) return todayLabel
    val isYesterday = target.get(Calendar.YEAR) == yesterday.get(Calendar.YEAR) &&
        target.get(Calendar.DAY_OF_YEAR) == yesterday.get(Calendar.DAY_OF_YEAR)
    if (isYesterday) return yesterdayLabel
    val sameYear = target.get(Calendar.YEAR) == today.get(Calendar.YEAR)
    val pattern = if (sameYear) "EEE d MMM" else "d MMM yyyy"
    return runCatching { SimpleDateFormat(pattern, locale).format(Date(ms)) }.getOrDefault("")
}

@Composable
fun LimitMeter(percent: Int, modifier: Modifier = Modifier) {
    val colors = LocalOrcaColors.current
    val clamped = percent.coerceIn(0, 100)
    val barColor = when {
        clamped >= 90 -> colors.danger
        clamped >= 70 -> colors.warn
        else -> colors.live
    }
    Box(modifier.fillMaxWidth().height(5.dp).clip(CircleShape).background(colors.raised)) {
        if (clamped > 0) {
            Box(Modifier.fillMaxWidth(clamped / 100f).height(5.dp).clip(CircleShape).background(barColor))
        }
    }
}

/** Lightweight clean markdown renderer supporting code fences, headings, bullets, bold, inline code,
 *  interactive visuals (`::orca-visual`, `<agent-embed>`), and inline images. */
@Composable
fun MarkdownBlock(
    text: String,
    textColor: Color = LocalOrcaColors.current.text,
    sessionId: String? = null,
    workspacePath: String? = null,
    onLoadVisual: (suspend (kind: String, sessionId: String?, file: String?, src: String?, theme: String, visualId: String) -> Result<VisualDocument>)? = null,
    onLoadChatImage: (suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<ChatImageData>)? = null,
    onLoadChatFile: (suspend (sessionId: String?, src: String, workspacePath: String?) -> Result<DownloadedChatFile>)? = null,
    onToast: (String) -> Unit = {},
    onCopied: () -> Unit = {},
) {
    val colors = LocalOrcaColors.current
    val clipboard = LocalClipboardManager.current
    val blocks = remember(text) { ChatContentParser.split(text) }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        blocks.forEach { block ->
            when (block) {
                is ChatContentBlock.Code -> {
                    Column(
                        Modifier.fillMaxWidth().clip(RoundedCornerShape(10.dp))
                            .background(colors.background)
                            .border(0.6.dp, colors.separator, RoundedCornerShape(10.dp)),
                    ) {
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 10.dp, vertical = 5.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                block.lang.ifBlank { "code" },
                                style = OrcaType.caption.copy(fontFamily = FontFamily.Monospace, textDirection = TextDirection.Ltr),
                                color = colors.tertiary,
                                modifier = Modifier.weight(1f),
                            )
                            Row(
                                Modifier.clip(RoundedCornerShape(6.dp)).clickable {
                                    clipboard.setText(AnnotatedString(block.content))
                                    onCopied()
                                }.padding(horizontal = 6.dp, vertical = 2.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Icon(Icons.Rounded.ContentCopy, null, tint = colors.secondary, modifier = Modifier.size(13.dp))
                                Spacer(Modifier.width(4.dp))
                                Text(stringResource(R.string.copy), style = OrcaType.caption, color = colors.secondary)
                            }
                        }
                        OrcaDivider(0.dp)
                        Box(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()).padding(10.dp)) {
                            Text(
                                block.content,
                                style = OrcaType.mono.copy(textDirection = TextDirection.Ltr),
                                color = colors.text,
                            )
                        }
                    }
                }
                is ChatContentBlock.Visual -> {
                    if (onLoadVisual != null) {
                        VisualEmbedCard(
                            visual = block,
                            sessionId = sessionId,
                            onLoadVisual = onLoadVisual,
                        )
                    }
                }
                is ChatContentBlock.Image -> {
                    if (onLoadChatImage != null) {
                        ChatImageCard(
                            src = block.src,
                            alt = block.alt,
                            sessionId = sessionId,
                            workspacePath = workspacePath,
                            onLoadChatImage = onLoadChatImage,
                        )
                    }
                }
                is ChatContentBlock.Audio -> {
                    if (onLoadChatFile != null) {
                        ChatAudioCard(
                            src = block.src,
                            alt = block.alt,
                            sessionId = sessionId,
                            workspacePath = workspacePath,
                            onLoadChatFile = onLoadChatFile,
                            onToast = onToast,
                        )
                    }
                }
                is ChatContentBlock.Video -> {
                    if (onLoadChatFile != null) {
                        ChatVideoCard(
                            src = block.src,
                            alt = block.alt,
                            sessionId = sessionId,
                            workspacePath = workspacePath,
                            onLoadChatFile = onLoadChatFile,
                            onToast = onToast,
                        )
                    }
                }
                is ChatContentBlock.FileLinks -> {
                    if (onLoadChatFile != null) {
                        ChatFileLinksRow(
                            links = block.links,
                            sessionId = sessionId,
                            workspacePath = workspacePath,
                            onLoadChatFile = onLoadChatFile,
                            onToast = onToast,
                        )
                    }
                }
                is ChatContentBlock.Text -> {
                    val annotated = formatInlineMarkdown(block.content, colors.raised, colors.text)
                    Text(
                        annotated,
                        style = OrcaType.callout.copy(textDirection = TextDirection.Content),
                        color = textColor,
                    )
                }
            }
        }
    }
}

private fun formatInlineMarkdown(text: String, codeBg: Color, ink: Color): AnnotatedString {
    return buildAnnotatedString {
        val lines = text.split("\n")
        lines.forEachIndexed { idx, rawLine ->
            if (idx > 0) append('\n')
            val line = when {
                rawLine.startsWith("### ") -> {
                    pushStyle(SpanStyle(fontWeight = FontWeight.SemiBold, fontSize = 16.sp))
                    rawLine.removePrefix("### ")
                }
                rawLine.startsWith("## ") -> {
                    pushStyle(SpanStyle(fontWeight = FontWeight.Bold, fontSize = 17.sp))
                    rawLine.removePrefix("## ")
                }
                rawLine.startsWith("# ") -> {
                    pushStyle(SpanStyle(fontWeight = FontWeight.Bold, fontSize = 18.sp))
                    rawLine.removePrefix("# ")
                }
                rawLine.trimStart().startsWith("- ") -> rawLine.replaceFirst("- ", "• ")
                rawLine.trimStart().startsWith("* ") -> rawLine.replaceFirst("* ", "• ")
                else -> rawLine
            }
            val hadHeading = rawLine.startsWith("#")
            var i = 0
            while (i < line.length) {
                when {
                    line.startsWith("**", i) -> {
                        val end = line.indexOf("**", i + 2)
                        if (end > i + 2) {
                            pushStyle(SpanStyle(fontWeight = FontWeight.SemiBold))
                            append(line.substring(i + 2, end))
                            pop()
                            i = end + 2
                        } else {
                            append(line[i++])
                        }
                    }
                    line[i] == '`' -> {
                        val end = line.indexOf('`', i + 1)
                        if (end > i + 1) {
                            pushStyle(SpanStyle(fontFamily = FontFamily.Monospace, background = codeBg, color = ink, fontSize = 13.5.sp))
                            append(" ${line.substring(i + 1, end)} ")
                            pop()
                            i = end + 1
                        } else {
                            append(line[i++])
                        }
                    }
                    line[i] == '*' && (i == 0 || line[i - 1] != '*') -> {
                        val end = line.indexOf('*', i + 1)
                        if (end > i + 1 && !line.substring(i + 1, end).contains('\n')) {
                            pushStyle(SpanStyle(fontStyle = FontStyle.Italic))
                            append(line.substring(i + 1, end))
                            pop()
                            i = end + 1
                        } else {
                            append(line[i++])
                        }
                    }
                    else -> append(line[i++])
                }
            }
            if (hadHeading) pop()
        }
    }
}
