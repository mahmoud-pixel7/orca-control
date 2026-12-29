package com.mahmoud.orcacontrol.core.reporting

/** UTC Unix milliseconds; finite windows are closed at both ends. */
enum class DiagnosticTimeRange(val durationMs: Long?) {
    LAST_24_HOURS(24L * 60 * 60 * 1000),
    LAST_7_DAYS(7L * 24 * 60 * 60 * 1000),
    LAST_30_DAYS(30L * 24 * 60 * 60 * 1000),
    ALL_AVAILABLE(null);

    fun startTimestamp(now: Long): Long? = durationMs?.let { now - it }
}

/** Strict minimal JSON codec for Diagnostics Center packages (zero external dependencies). */
object DiagnosticJson {
    fun parseObject(json: String): Map<String, Any?> {
        require(json.length <= 2 * 1024 * 1024) { "JSON object exceeds limit" }
        val parsed = Parser(json).parse()
        require(parsed is Map<*, *>) { "Expected JSON object" }
        @Suppress("UNCHECKED_CAST")
        return parsed as Map<String, Any?>
    }

    fun encode(value: Any?): String = when (value) {
        null -> "null"
        is String -> "\"${ReportEvent.escape(value)}\""
        is Boolean, is Byte, is Short, is Int, is Long -> value.toString()
        is Float -> { require(value.isFinite()); value.toString() }
        is Double -> { require(value.isFinite()); value.toString() }
        is Map<*, *> -> value.entries.joinToString(",", "{", "}") {
            require(it.key is String)
            encode(it.key) + ":" + encode(it.value)
        }
        is Iterable<*> -> value.joinToString(",", "[", "]") { encode(it) }
        else -> error("Unsupported JSON value")
    }

    private class Parser(private val text: String) {
        private var pos = 0
        fun parse(): Any? = value(0).also { ws(); require(pos == text.length) }
        private fun ws() { while (pos < text.length && text[pos] in " \r\n\t") pos++ }
        private fun take(c: Char) { ws(); require(pos < text.length && text[pos++] == c) }
        private fun value(depth: Int): Any? {
            require(depth < 32)
            ws()
            require(pos < text.length)
            return when (text[pos]) {
                '{' -> {
                    pos++
                    val out = linkedMapOf<String, Any?>()
                    ws()
                    if (pos < text.length && text[pos] == '}') { pos++; out } else {
                        while (true) {
                            ws()
                            val key = str()
                            require(!out.containsKey(key))
                            take(':')
                            out[key] = value(depth + 1)
                            ws()
                            require(pos < text.length)
                            if (text[pos] == '}') { pos++; break }
                            take(',')
                        }
                        out
                    }
                }
                '[' -> {
                    pos++
                    val out = mutableListOf<Any?>()
                    ws()
                    if (pos < text.length && text[pos] == ']') { pos++; out } else {
                        while (true) {
                            out += value(depth + 1)
                            ws()
                            require(pos < text.length)
                            if (text[pos] == ']') { pos++; break }
                            take(',')
                        }
                        out
                    }
                }
                '"' -> str()
                't' -> lit("true", true)
                'f' -> lit("false", false)
                'n' -> lit("null", null)
                else -> num()
            }
        }

        private fun lit(tok: String, v: Any?): Any? { require(text.startsWith(tok, pos)); pos += tok.length; return v }
        private fun str(): String {
            require(pos < text.length && text[pos++] == '"')
            val sb = StringBuilder()
            while (pos < text.length) {
                val c = text[pos++]
                if (c == '"') return sb.toString()
                require(c >= ' ')
                if (c != '\\') sb.append(c) else {
                    require(pos < text.length)
                    when (val esc = text[pos++]) {
                        '"', '\\', '/' -> sb.append(esc)
                        'b' -> sb.append('\b')
                        'f' -> sb.append('\u000c')
                        'n' -> sb.append('\n')
                        'r' -> sb.append('\r')
                        't' -> sb.append('\t')
                        'u' -> {
                            require(pos + 4 <= text.length)
                            sb.append(text.substring(pos, pos + 4).toInt(16).toChar())
                            pos += 4
                        }
                        else -> error("Invalid JSON escape")
                    }
                }
            }
            error("Unterminated string")
        }

        private fun num(): Number {
            val start = pos
            if (text[pos] == '-') pos++
            require(pos < text.length)
            if (text[pos] == '0') pos++ else {
                require(text[pos] in '1'..'9')
                while (pos < text.length && text[pos].isDigit()) pos++
            }
            var dec = false
            if (pos < text.length && text[pos] == '.') {
                dec = true; pos++
                val d = pos; while (pos < text.length && text[pos].isDigit()) pos++; require(pos > d)
            }
            if (pos < text.length && text[pos] in "eE") {
                dec = true; pos++
                if (pos < text.length && text[pos] in "+-") pos++
                val d = pos; while (pos < text.length && text[pos].isDigit()) pos++; require(pos > d)
            }
            val raw = text.substring(start, pos)
            return if (dec) raw.toDouble().also { require(it.isFinite()) } else raw.toLong()
        }
    }
}

/** Privacy-enforced structured diagnostic event matching Diagnostics-Center v2 JSONL format. */
data class ReportEvent(
    val type: String,
    val timestamp: Long,
    val runId: String,
    val appVersion: String,
    val appVersionCode: Int,
    val androidRelease: String,
    val sdkInt: Int,
    val manufacturer: String,
    val model: String,
    val fields: Map<String, String> = emptyMap(),
    val eventId: String? = null,
    val sequence: Long? = null,
    val monotonicNanos: Long? = null,
    val correlationId: String? = null,
    val occurrenceCount: Long = 1,
    val firstTimestamp: Long = timestamp,
    val lastTimestamp: Long = timestamp,
) {
    fun toJsonLine(): String {
        val sb = StringBuilder()
        sb.append("{\"v\":2")
        fun strF(k: String, v: String) { sb.append(",\"").append(k).append("\":\"").append(escape(v)).append('"') }
        fun longF(k: String, v: Long) { sb.append(",\"").append(k).append("\":").append(v) }
        fun intF(k: String, v: Int) { sb.append(",\"").append(k).append("\":").append(v) }
        strF("type", type)
        longF("timestamp", timestamp)
        strF("runId", runId)
        strF("appVersion", appVersion)
        intF("appVersionCode", appVersionCode)
        strF("androidRelease", androidRelease)
        intF("sdkInt", sdkInt)
        strF("manufacturer", manufacturer)
        strF("model", model)
        eventId?.let { strF("eventId", it) }
        sequence?.let { longF("sequence", it) }
        monotonicNanos?.let { longF("monotonicNanos", it) }
        correlationId?.let { strF("correlationId", it) }
        longF("occurrenceCount", occurrenceCount)
        longF("firstTimestamp", firstTimestamp)
        longF("lastTimestamp", lastTimestamp)
        val safe = sanitize(fields)
        if (safe.isNotEmpty()) {
            sb.append(",\"fields\":{")
            safe.toSortedMap().entries.forEachIndexed { idx, (k, v) ->
                if (idx > 0) sb.append(',')
                sb.append('"').append(escape(k)).append("\":\"").append(escape(v)).append('"')
            }
            sb.append('}')
        }
        sb.append('}')
        return sb.toString()
    }

    companion object {
        private val FORBIDDEN_SUBSTRINGS = listOf(
            "prompt", "reply", "transcript", "message_text", "message_body", "notification_text",
            "password", "passwd", "secret", "credential", "authorization", "authentication",
            "bearer", "cookie", "token", "apikey", "privatekey", "encryptionkey", "paircode",
            "pairingcode", "emailaddress",
        )
        private val FORBIDDEN_NORMALIZED = FORBIDDEN_SUBSTRINGS.map { normalizeKey(it) }
        private val FORBIDDEN_EXACT = setOf("title", "text", "body", "content", "message", "email", "key", "code")
        private val SENSITIVE_VALUE = Regex(
            "(?i)(\\bbearer\\s+\\S+|\\bgh[pousr]_[a-z0-9_]{8,}|\\bgithub_pat_[a-z0-9_]{8,}|" +
                "\\beyJ[a-z0-9_-]+\\.[a-z0-9_-]+\\.[a-z0-9_-]+|-----BEGIN [A-Z ]*PRIVATE KEY-----|" +
                "(?:access_token|refresh_token|client_secret|password|api_key)\\s*[=:]\\s*[^\\s&,]+)",
        )
        private val EMAIL_VALUE = Regex("(?i)[a-z0-9.!#%&'*+/=?^_`{|}~-]+@[a-z0-9-]+(?:\\.[a-z0-9-]+)+")

        private fun normalizeKey(key: String): String = key.lowercase().filter(Char::isLetterOrDigit)
        fun isForbiddenKey(key: String): Boolean {
            val n = normalizeKey(key)
            return n in FORBIDDEN_EXACT || FORBIDDEN_NORMALIZED.any { n.contains(it) }
        }
        fun isSensitiveValue(value: String): Boolean = SENSITIVE_VALUE.containsMatchIn(value) ||
            ('@' in value && EMAIL_VALUE.containsMatchIn(value))

        fun sanitize(fields: Map<String, String>): Map<String, String> {
            val safe = linkedMapOf<String, String>()
            var length = 0
            for ((k, v) in fields) {
                if (isForbiddenKey(k) || k.length > 128 || isSensitiveValue(v)) continue
                if (safe.size >= 48 || length >= 32_768) break
                val bounded = v.take(minOf(4096, 32_768 - length))
                safe[k] = bounded
                length += k.length + bounded.length
            }
            return safe
        }

        fun escape(value: String): String = buildString(value.length + 8) {
            for (c in value) {
                when (c) {
                    '\\' -> append("\\\\")
                    '"' -> append("\\\"")
                    '\n' -> append("\\n")
                    '\r' -> append("\\r")
                    '\t' -> append("\\t")
                    else -> if (c < ' ') append(String.format("\\u%04x", c.code)) else append(c)
                }
            }
        }

        fun extractTimestamp(line: String): Long? = Regex("\\\"timestamp\\\"\\s*:\\s*(-?\\d+)").find(line)?.groupValues?.get(1)?.toLongOrNull()
        fun extractLastTimestamp(line: String): Long? =
            Regex("\\\"lastTimestamp\\\"\\s*:\\s*(-?\\d+)").find(line)?.groupValues?.get(1)?.toLongOrNull() ?: extractTimestamp(line)
        fun extractOccurrenceCount(line: String): Long =
            Regex("\\\"occurrenceCount\\\"\\s*:\\s*(-?\\d+)").find(line)?.groupValues?.get(1)?.toLongOrNull()?.coerceAtLeast(1) ?: 1L
    }
}
