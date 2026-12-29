package com.mahmoud.orcacontrol.ui.theme

import android.app.Activity
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import com.mahmoud.orcacontrol.core.model.AppearanceMode

/**
 * Apple System Design surfaces paired with Orca Control's monochrome black-and-white identity:
 * crisp ink/paper contrast, with color reserved for agent identities, live work, and states needing you.
 */
@Immutable
data class OrcaColors(
    val isDark: Boolean,
    val background: Color,
    val surface: Color,
    val raised: Color,
    val text: Color,
    val secondary: Color,
    val tertiary: Color,
    val separator: Color,
    val fill: Color,
    val ink: Color,
    val onInk: Color,
    val live: Color,
    val ok: Color,
    val warn: Color,
    val warnBg: Color,
    val danger: Color,
    val dangerBg: Color,
    val codex: Color,
    val claude: Color,
    val antigravity: Color,
    val opencode: Color,
    val hermes: Color,
    val gemini: Color,
    val otherAgent: Color,
) {
    fun agentColor(agentId: String?): Color = when (agentKey(agentId)) {
        "codex" -> codex
        "claude" -> claude
        "antigravity" -> antigravity
        "opencode" -> opencode
        "hermes" -> hermes
        "gemini" -> gemini
        else -> otherAgent
    }

    companion object {
        fun agentKey(agentId: String?): String {
            val low = agentId.orEmpty().lowercase()
            return when {
                low.startsWith("codex") -> "codex"
                low.startsWith("claude") -> "claude"
                low.startsWith("antigravity") -> "antigravity"
                low.startsWith("opencode") -> "opencode"
                low.startsWith("hermes") -> "hermes"
                low.startsWith("gemini") -> "gemini"
                else -> "other"
            }
        }
    }
}

private val LightPalette = OrcaColors(
    isDark = false,
    background = Color(0xFFF2F2F7),
    surface = Color(0xFFFFFFFF),
    raised = Color(0xFFE8EBEE),
    text = Color(0xFF121519),
    secondary = Color(0xFF5A636E),
    tertiary = Color(0xFF818B96),
    separator = Color(0x3D3C3C43),
    fill = Color(0x1E767680),
    ink = Color(0xFF15191D),
    onInk = Color(0xFFFFFFFF),
    live = Color(0xFF007AFF),
    ok = Color(0xFF28A745),
    warn = Color(0xFFB57600),
    warnBg = Color(0xFFFBF1DC),
    danger = Color(0xFFD70015),
    dangerBg = Color(0xFFFCEAE8),
    codex = Color(0xFF1F66B0),
    claude = Color(0xFFB4501F),
    antigravity = Color(0xFF6A45C9),
    opencode = Color(0xFF0D7A63),
    hermes = Color(0xFF856200),
    gemini = Color(0xFF3558C0),
    otherAgent = Color(0xFF5C6771),
)

private val DarkPalette = OrcaColors(
    isDark = true,
    background = Color(0xFF0A0C0F),
    surface = Color(0xFF161A20),
    raised = Color(0xFF22272F),
    text = Color(0xFFEDF0F2),
    secondary = Color(0xFFA0AAB4),
    tertiary = Color(0xFF747F8A),
    separator = Color(0x8A3E4652),
    fill = Color(0x3D767680),
    ink = Color(0xFFEDF0F2),
    onInk = Color(0xFF0A0C0F),
    live = Color(0xFF5B9DFF),
    ok = Color(0xFF34C759),
    warn = Color(0xFFF0B429),
    warnBg = Color(0xFF2A2215),
    danger = Color(0xFFFF6961),
    dangerBg = Color(0xFF2D1919),
    codex = Color(0xFF7DB6F2),
    claude = Color(0xFFEC9A74),
    antigravity = Color(0xFFB39CF5),
    opencode = Color(0xFF62CDB4),
    hermes = Color(0xFFE7C25C),
    gemini = Color(0xFF86A4F7),
    otherAgent = Color(0xFFA7B0B9),
)

val LocalOrcaColors = staticCompositionLocalOf { DarkPalette }

object OrcaType {
    val largeTitle = TextStyle(fontSize = 32.sp, lineHeight = 38.sp, fontWeight = FontWeight.Bold)
    val title = TextStyle(fontSize = 20.sp, lineHeight = 26.sp, fontWeight = FontWeight.SemiBold)
    val headline = TextStyle(fontSize = 17.sp, lineHeight = 22.sp, fontWeight = FontWeight.SemiBold)
    val body = TextStyle(fontSize = 16.sp, lineHeight = 22.sp, fontWeight = FontWeight.Normal)
    val callout = TextStyle(fontSize = 15.sp, lineHeight = 21.sp, fontWeight = FontWeight.Normal)
    val subhead = TextStyle(fontSize = 14.sp, lineHeight = 19.sp, fontWeight = FontWeight.Normal)
    val footnote = TextStyle(fontSize = 13.sp, lineHeight = 18.sp, fontWeight = FontWeight.Normal)
    val caption = TextStyle(fontSize = 12.sp, lineHeight = 16.sp, fontWeight = FontWeight.Medium)
    val mono = TextStyle(fontSize = 13.sp, lineHeight = 19.sp, fontFamily = FontFamily.Monospace)
}

@Composable
fun OrcaTheme(appearance: AppearanceMode, content: @Composable () -> Unit) {
    val dark = when (appearance) {
        AppearanceMode.SYSTEM -> isSystemInDarkTheme()
        AppearanceMode.LIGHT -> false
        AppearanceMode.DARK -> true
    }
    val colors = if (dark) DarkPalette else LightPalette
    val view = LocalView.current
    val activity = view.context as? Activity
    if (activity != null && !view.isInEditMode) SideEffect {
        WindowCompat.getInsetsController(activity.window, view).apply {
            isAppearanceLightStatusBars = !dark
            isAppearanceLightNavigationBars = !dark
        }
    }
    val base = if (dark) darkColorScheme() else lightColorScheme()
    MaterialTheme(
        colorScheme = base.copy(
            primary = colors.ink,
            onPrimary = colors.onInk,
            secondary = colors.live,
            background = colors.background,
            onBackground = colors.text,
            surface = colors.surface,
            onSurface = colors.text,
            surfaceVariant = colors.raised,
            onSurfaceVariant = colors.secondary,
            error = colors.danger,
        ),
        typography = Typography(
            titleLarge = OrcaType.title,
            titleMedium = OrcaType.headline,
            bodyLarge = OrcaType.body,
            bodyMedium = OrcaType.callout,
            bodySmall = OrcaType.footnote,
        ),
    ) {
        CompositionLocalProvider(LocalOrcaColors provides colors, content = content)
    }
}
