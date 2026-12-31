package com.mahmoud.orcacontrol.data.outbox

import com.mahmoud.orcacontrol.data.remote.RemoteApiException
import com.mahmoud.orcacontrol.data.remote.RemoteForbiddenNetworkException
import com.mahmoud.orcacontrol.data.remote.RemoteUnauthorizedException
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.IOException

data class OutboxEntry(
    val id: String,
    val chatId: String,
    val isRoom: Boolean,
    val text: String,
    val agent: String? = null,
    val model: String? = null,
    val effort: String? = null,
    val targets: List<String>? = null,
    val attachments: List<String> = emptyList(),
    val createdAt: Long = System.currentTimeMillis(),
)

/**
 * Persistent local outbox for messages sent during temporary Wi-Fi / Tailscale drops.
 * Mirrors the OpenCode mobile PromptOutbox pattern: transient network drops queue safely
 * with a stable clientMessageId so reconnect retries never duplicate messages, while API 4xx
 * errors are never falsely queued.
 */
class PromptOutboxStore(private val file: File) {
    private val lock = Any()
    private val entries = mutableListOf<OutboxEntry>()

    init {
        loadFromDisk()
    }

    companion object {
        private const val MAX_ENTRIES = 50

        fun isTransientNetworkError(err: Throwable): Boolean {
            if (err is RemoteApiException) return false
            if (err is RemoteUnauthorizedException) return false
            if (err is RemoteForbiddenNetworkException) return false
            return err is IOException
        }
    }

    fun snapshot(): List<OutboxEntry> = synchronized(lock) { entries.toList() }

    fun enqueue(entry: OutboxEntry): List<OutboxEntry> = synchronized(lock) {
        if (entries.none { it.id == entry.id }) {
            entries.add(entry)
            if (entries.size > MAX_ENTRIES) {
                entries.removeAt(0)
            }
            persistLocked()
        }
        entries.toList()
    }

    fun remove(id: String): List<OutboxEntry> = synchronized(lock) {
        val changed = entries.removeAll { it.id == id }
        if (changed) persistLocked()
        entries.toList()
    }

    fun clear(): List<OutboxEntry> = synchronized(lock) {
        entries.clear()
        persistLocked()
        emptyList()
    }

    private fun loadFromDisk() = synchronized(lock) {
        entries.clear()
        if (!file.isFile) return@synchronized
        val raw = runCatching { file.readText() }.getOrNull() ?: return@synchronized
        val arr = runCatching { JSONArray(raw) }.getOrNull() ?: return@synchronized
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            val id = obj.optString("id", "").trim()
            val chatId = obj.optString("chatId", "").trim()
            if (id.isEmpty() || chatId.isEmpty()) continue
            val targets = obj.optJSONArray("targets")?.let { a ->
                buildList {
                    for (j in 0 until a.length()) {
                        val s = a.optString(j, "").trim()
                        if (s.isNotEmpty()) add(s)
                    }
                }
            }?.takeIf { it.isNotEmpty() }
            val atts = obj.optJSONArray("attachments")?.let { a ->
                buildList {
                    for (j in 0 until a.length()) {
                        val s = a.optString(j, "").trim()
                        if (s.isNotEmpty()) add(s)
                    }
                }
            }.orEmpty()
            entries.add(
                OutboxEntry(
                    id = id,
                    chatId = chatId,
                    isRoom = obj.optBoolean("isRoom", false),
                    text = obj.optString("text", ""),
                    agent = obj.optString("agent").takeIf { it.isNotBlank() && it != "null" },
                    model = obj.optString("model").takeIf { it.isNotBlank() && it != "null" },
                    effort = obj.optString("effort").takeIf { it.isNotBlank() && it != "null" },
                    targets = targets,
                    attachments = atts,
                    createdAt = obj.optLong("createdAt", System.currentTimeMillis()),
                ),
            )
        }
    }

    private fun persistLocked() {
        runCatching {
            file.parentFile?.mkdirs()
            val arr = JSONArray()
            entries.forEach { e ->
                arr.put(
                    JSONObject()
                        .put("id", e.id)
                        .put("chatId", e.chatId)
                        .put("isRoom", e.isRoom)
                        .put("text", e.text)
                        .put("createdAt", e.createdAt)
                        .apply {
                            if (!e.agent.isNullOrBlank()) put("agent", e.agent)
                            if (!e.model.isNullOrBlank()) put("model", e.model)
                            if (!e.effort.isNullOrBlank()) put("effort", e.effort)
                            if (!e.targets.isNullOrEmpty()) put("targets", JSONArray(e.targets))
                            if (e.attachments.isNotEmpty()) put("attachments", JSONArray(e.attachments))
                        },
                )
            }
            val tmp = File(file.parentFile, "${file.name}.tmp")
            tmp.writeText(arr.toString())
            if (!tmp.renameTo(file)) {
                file.writeText(arr.toString())
                tmp.delete()
            }
        }
    }
}
