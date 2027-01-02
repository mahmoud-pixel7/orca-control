package com.mahmoud.orcacontrol.data.remote

import android.os.Build
import android.util.Base64
import com.mahmoud.orcacontrol.core.model.AgentModelsCatalog
import com.mahmoud.orcacontrol.core.model.AppStateSnapshot
import com.mahmoud.orcacontrol.core.model.ChatImageData
import com.mahmoud.orcacontrol.core.model.DownloadedChatFile
import com.mahmoud.orcacontrol.core.model.FolderListing
import com.mahmoud.orcacontrol.core.model.OrcaParsers
import com.mahmoud.orcacontrol.core.model.PcTranscribeResult
import com.mahmoud.orcacontrol.core.model.PcVoiceStatus
import com.mahmoud.orcacontrol.core.model.SessionDetail
import com.mahmoud.orcacontrol.core.model.SessionFilePreview
import com.mahmoud.orcacontrol.core.model.SessionFilesResult
import com.mahmoud.orcacontrol.core.model.SessionSummary
import com.mahmoud.orcacontrol.core.model.UploadedAttachment
import com.mahmoud.orcacontrol.core.model.VisualDocument
import com.mahmoud.orcacontrol.core.model.WorkspaceCatalog
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.net.HttpURLConnection
import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.net.URL
import java.net.URLDecoder

class RemoteUnauthorizedException : IOException("UNAUTHORIZED")
class RemoteForbiddenNetworkException : IOException("PUBLIC_IP_BLOCKED")
class RemoteApiException(val code: String) : IOException(code)

data class PairResult(
    val deviceId: String,
    val token: String,
    val pcName: String,
    val activeHost: String,
    val hosts: List<String>,
    val port: Int,
)

data class RouteInfo(
    val host: String,
    val isTailscale: Boolean,
    val latencyMs: Long,
)

/**
 * Dual-host (Wi-Fi LAN + Tailscale) HTTP JSON client for Orca Control PC.
 * Refuses to transmit pairing codes or bearer tokens to public internet IPs.
 */
class OrcaRemoteClient(
    private val onDiagnostic: (type: String, fields: Map<String, String>) -> Unit = { _, _ -> },
) {
    @Volatile var lastRoute: RouteInfo? = null
        private set

    private val diagLock = Any()
    private var offlineSinceMs: Long = 0L
    private var lastOfflineLogMs: Long = 0L
    private var suppressedOfflineCount: Int = 0

    private fun noteOnline(host: String) {
        val logFields: Map<String, String>? = synchronized(diagLock) {
            if (offlineSinceMs > 0L) {
                val secs = ((System.currentTimeMillis() - offlineSinceMs) / 1000L).coerceAtLeast(0L)
                val suppressed = suppressedOfflineCount
                offlineSinceMs = 0L
                lastOfflineLogMs = 0L
                suppressedOfflineCount = 0
                mapOf(
                    "route" to routeType(host),
                    "offlineSec" to secs.toString(),
                    "suppressed" to suppressed.toString(),
                )
            } else null
        }
        if (logFields != null) onDiagnostic("rpc_reconnected", logFields)
    }

    private fun noteUnreachable(cmd: String, hostCount: Int) {
        val now = System.currentTimeMillis()
        var eventType: String? = null
        var fields: Map<String, String>? = null
        synchronized(diagLock) {
            if (offlineSinceMs == 0L) {
                offlineSinceMs = now
                lastOfflineLogMs = now
                suppressedOfflineCount = 0
                eventType = "rpc_unreachable"
                fields = mapOf("cmd" to cmd, "hostCount" to hostCount.toString())
            } else if (now - lastOfflineLogMs >= 15 * 60 * 1000L) {
                val suppressed = suppressedOfflineCount
                lastOfflineLogMs = now
                suppressedOfflineCount = 0
                eventType = "rpc_offline_still"
                fields = mapOf(
                    "cmd" to cmd,
                    "hostCount" to hostCount.toString(),
                    "suppressed" to suppressed.toString(),
                )
            } else {
                suppressedOfflineCount++
            }
        }
        if (eventType != null && fields != null) onDiagnostic(eventType!!, fields!!)
    }

    fun isTailscaleIp(host: String): Boolean {
        val parts = host.trim().split('.')
        if (parts.size != 4) return false
        val a = parts[0].toIntOrNull() ?: return false
        val b = parts[1].toIntOrNull() ?: return false
        return a == 100 && b in 64..127
    }

    fun isAllowedHost(host: String): Boolean {
        val clean = host.trim().removePrefix("[").removeSuffix("]")
        if (clean.isEmpty()) return false
        // Allow Tailscale MagicDNS (*.ts.net) as well as literal private/Tailscale/loopback IPs.
        if (clean.endsWith(".ts.net", ignoreCase = true)) return true
        val v4 = clean.split('.')
        if (v4.size == 4 && v4.all { it.toIntOrNull() in 0..255 }) {
            val a = v4[0].toInt()
            val b = v4[1].toInt()
            return a == 127 || a == 10 || (a == 172 && b in 16..31) || (a == 192 && b == 168) ||
                (a == 100 && b in 64..127) || (a == 169 && b == 254)
        }
        return runCatching {
            val addr = InetAddress.getByName(clean)
            when (addr) {
                is Inet4Address -> {
                    val b = addr.address.map { it.toInt() and 0xFF }
                    b[0] == 127 || b[0] == 10 || (b[0] == 172 && b[1] in 16..31) ||
                        (b[0] == 192 && b[1] == 168) || (b[0] == 100 && b[1] in 64..127)
                }
                is Inet6Address -> {
                    addr.isLoopbackAddress || addr.isLinkLocalAddress ||
                        ((addr.address[0].toInt() and 0xFE) == 0xFC)
                }
                else -> false
            }
        }.getOrDefault(false)
    }

    fun pair(hosts: List<String>, port: Int, code: String, deviceName: String = defaultDeviceName()): PairResult {
        val validHosts = hosts.map(String::trim).filter(String::isNotEmpty).distinct()
        if (validHosts.isEmpty() || validHosts.none(::isAllowedHost)) {
            throw RemoteForbiddenNetworkException()
        }
        val body = JSONObject().put("code", code.trim()).put("deviceName", deviceName).toString()
        var lastError: Exception = IOException("UNREACHABLE")
        for (host in validHosts) {
            if (!isAllowedHost(host)) continue
            try {
                val start = System.currentTimeMillis()
                val (status, respBody) = postJson(host, port, "/api/v1/pair", body, token = null, timeoutMs = 6_000)
                val latency = (System.currentTimeMillis() - start).coerceAtLeast(1)
                val json = runCatching { JSONObject(respBody) }.getOrElse { JSONObject() }
                if (status == 200 && json.optBoolean("ok", false)) {
                    lastRoute = RouteInfo(host, isTailscaleIp(host), latency)
                    onDiagnostic("pair_success", mapOf("route" to routeType(host), "latencyMs" to latency.toString()))
                    return PairResult(
                        deviceId = json.getString("deviceId"),
                        token = json.getString("token"),
                        pcName = json.optString("pcName", "Orca PC"),
                        activeHost = host,
                        hosts = validHosts,
                        port = port,
                    )
                }
                val errCode = json.optString("error", "HTTP_$status")
                onDiagnostic("pair_rejected", mapOf("route" to routeType(host), "status" to status.toString(), "reason" to errCode))
                throw RemoteApiException(errCode)
            } catch (e: RemoteApiException) {
                throw e
            } catch (e: Exception) {
                lastError = e
            }
        }
        onDiagnostic("pair_unreachable", mapOf("hostCount" to validHosts.size.toString()))
        throw lastError
    }

    fun unpair(hosts: List<String>, preferredHost: String, port: Int, token: String) {
        val ordered = orderHosts(hosts, preferredHost)
        for (host in ordered) {
            if (!isAllowedHost(host)) continue
            runCatching { postJson(host, port, "/api/v1/unpair", "{}", token = token, timeoutMs = 4_000) }
                .onSuccess { return }
        }
    }

    fun invokeRaw(
        hosts: List<String>,
        preferredHost: String,
        port: Int,
        token: String,
        cmd: String,
        args: JSONObject = JSONObject(),
        timeoutMs: Int = 25_000,
    ): JSONObject {
        val ordered = orderHosts(hosts, preferredHost)
        if (ordered.isEmpty()) throw IOException("NO_HOSTS")
        val payload = JSONObject().put("cmd", cmd).put("args", args).toString()
        var lastErr: Exception = IOException("UNREACHABLE")
        for (host in ordered) {
            if (!isAllowedHost(host)) continue
            val connectTimeout = if (ordered.size > 1) {
                if (host == ordered.first()) 2_500 else 1_800
            } else 4_500
            try {
                val start = System.currentTimeMillis()
                val (status, respBody) = postJson(host, port, "/api/v1/invoke", payload, token, timeoutMs, connectTimeout)
                val latency = (System.currentTimeMillis() - start).coerceAtLeast(1)
                if (status == 401) {
                    onDiagnostic("rpc_unauthorized", mapOf("cmd" to cmd, "route" to routeType(host)))
                    throw RemoteUnauthorizedException()
                }
                val json = runCatching { JSONObject(respBody) }.getOrElse {
                    throw RemoteApiException("INVALID_RESPONSE")
                }
                if (status == 200 && json.optBoolean("ok", false)) {
                    lastRoute = RouteInfo(host, isTailscaleIp(host), latency)
                    noteOnline(host)
                    return json
                }
                val err = json.optString("error", "HTTP_$status")
                onDiagnostic("rpc_error", mapOf("cmd" to cmd, "status" to status.toString(), "reason" to err.take(64)))
                throw RemoteApiException(err)
            } catch (e: RemoteUnauthorizedException) {
                throw e
            } catch (e: RemoteApiException) {
                throw e
            } catch (e: Exception) {
                lastErr = e
            }
        }
        noteUnreachable(cmd, ordered.size)
        throw lastErr
    }

    // Typed high-level Orca Control operations

    fun getAppState(hosts: List<String>, preferred: String, port: Int, token: String, force: Boolean = false): AppStateSnapshot {
        val res = invokeRaw(hosts, preferred, port, token, "get_app_state", JSONObject().put("force", force))
        return OrcaParsers.parseAppState(res.optJSONObject("result") ?: JSONObject())
    }

    fun getSessions(hosts: List<String>, preferred: String, port: Int, token: String, force: Boolean = false): List<SessionSummary> {
        val res = invokeRaw(hosts, preferred, port, token, "get_sessions", JSONObject().put("force", force))
        return OrcaParsers.parseSessions(res.optJSONObject("result") ?: JSONObject())
    }

    fun getSessionDetail(hosts: List<String>, preferred: String, port: Int, token: String, id: String): SessionDetail {
        val res = invokeRaw(hosts, preferred, port, token, "get_session_detail", JSONObject().put("id", id))
        return OrcaParsers.parseSessionDetail(res.optJSONObject("result") ?: JSONObject())
    }

    fun getAgentModels(hosts: List<String>, preferred: String, port: Int, token: String, agent: String, force: Boolean = false): AgentModelsCatalog {
        val res = invokeRaw(hosts, preferred, port, token, "get_agent_models", JSONObject().put("agent", agent).put("force", force))
        return OrcaParsers.parseAgentModels(res.optJSONObject("result") ?: JSONObject())
    }

    fun listFolders(hosts: List<String>, preferred: String, port: Int, token: String, path: String? = null): FolderListing {
        val args = JSONObject().apply { if (!path.isNullOrBlank()) put("path", path) }
        val res = invokeRaw(hosts, preferred, port, token, "list_folders", args)
        return OrcaParsers.parseFolderListing(res.optJSONObject("result") ?: JSONObject())
    }

    fun getWorkspaces(hosts: List<String>, preferred: String, port: Int, token: String, force: Boolean = false): WorkspaceCatalog {
        val res = invokeRaw(hosts, preferred, port, token, "get_workspaces", JSONObject().put("force", force))
        return OrcaParsers.parseWorkspaceCatalog(res.optJSONObject("result") ?: JSONObject())
    }

    fun hideWorkspace(hosts: List<String>, preferred: String, port: Int, token: String, path: String): WorkspaceCatalog {
        val res = invokeRaw(hosts, preferred, port, token, "hide_workspace", JSONObject().put("path", path))
        return OrcaParsers.parseWorkspaceCatalog(res.optJSONObject("result") ?: JSONObject())
    }

    fun unhideWorkspace(hosts: List<String>, preferred: String, port: Int, token: String, path: String): WorkspaceCatalog {
        val res = invokeRaw(hosts, preferred, port, token, "unhide_workspace", JSONObject().put("path", path))
        return OrcaParsers.parseWorkspaceCatalog(res.optJSONObject("result") ?: JSONObject())
    }

    fun clearHiddenWorkspaces(hosts: List<String>, preferred: String, port: Int, token: String): WorkspaceCatalog {
        val res = invokeRaw(hosts, preferred, port, token, "clear_hidden_workspaces", JSONObject())
        return OrcaParsers.parseWorkspaceCatalog(res.optJSONObject("result") ?: JSONObject())
    }

    fun setWorkspaceSources(
        hosts: List<String>, preferred: String, port: Int, token: String,
        mode: String, agents: List<String>,
    ): WorkspaceCatalog {
        val args = JSONObject().put("mode", mode).put("agents", JSONArray(agents))
        val res = invokeRaw(hosts, preferred, port, token, "set_workspace_sources", args)
        return OrcaParsers.parseWorkspaceCatalog(res.optJSONObject("result") ?: JSONObject())
    }

    fun launchSession(
        hosts: List<String>, preferred: String, port: Int, token: String,
        agent: String, workspace: String?, prompt: String, model: String?, effort: String?,
        attachments: List<String> = emptyList(), clientMessageId: String? = null,
    ): String {
        val args = JSONObject().put("agent", agent).put("prompt", prompt).apply {
            if (!workspace.isNullOrBlank()) put("workspace", workspace)
            if (!model.isNullOrBlank()) put("model", model)
            if (!effort.isNullOrBlank()) put("effort", effort)
            if (attachments.isNotEmpty()) put("attachments", JSONArray(attachments))
            if (!clientMessageId.isNullOrBlank()) put("clientMessageId", clientMessageId)
        }
        val result = invokeRaw(hosts, preferred, port, token, "launch_session", args, timeoutMs = 35_000).optJSONObject("result") ?: JSONObject()
        val id = result.optString("id")
        return id.ifBlank { "orca:${result.optString("sessionId")}" }
    }

    fun createRoom(
        hosts: List<String>, preferred: String, port: Int, token: String,
        participants: List<Triple<String, String?, Pair<String?, String>>>,
        workspace: String?, prompt: String, mode: String, autoExecute: Boolean,
        attachments: List<String> = emptyList(), clientMessageId: String? = null,
    ): String {
        val arr = JSONArray()
        participants.forEach { (agent, model, effortRole) ->
            arr.put(
                JSONObject().put("agent", agent).put("role", effortRole.second).apply {
                    if (!model.isNullOrBlank()) put("model", model)
                    if (!effortRole.first.isNullOrBlank()) put("effort", effortRole.first)
                },
            )
        }
        val args = JSONObject()
            .put("participants", arr)
            .put("prompt", prompt)
            .put("mode", mode)
            .put("autoExecute", autoExecute)
            .apply {
                if (!workspace.isNullOrBlank()) put("workspace", workspace)
                if (attachments.isNotEmpty()) put("attachments", JSONArray(attachments))
                if (!clientMessageId.isNullOrBlank()) put("clientMessageId", clientMessageId)
            }
        val result = invokeRaw(hosts, preferred, port, token, "create_room", args, timeoutMs = 35_000).optJSONObject("result") ?: JSONObject()
        return result.optString("id")
    }

    fun sendMessage(
        hosts: List<String>, preferred: String, port: Int, token: String,
        id: String, text: String, agent: String? = null, model: String? = null, effort: String? = null,
        attachments: List<String> = emptyList(), clientMessageId: String? = null,
    ) {
        val args = JSONObject().put("id", id).put("text", text).apply {
            if (!agent.isNullOrBlank()) put("agent", agent)
            if (!model.isNullOrBlank()) put("model", model)
            if (!effort.isNullOrBlank()) put("effort", effort)
            if (attachments.isNotEmpty()) put("attachments", JSONArray(attachments))
            if (!clientMessageId.isNullOrBlank()) put("clientMessageId", clientMessageId)
        }
        invokeRaw(hosts, preferred, port, token, "send_message", args, timeoutMs = 30_000)
    }

    fun sendRoomMessage(
        hosts: List<String>, preferred: String, port: Int, token: String,
        roomId: String, text: String, targetAgents: List<String>? = null,
        attachments: List<String> = emptyList(), clientMessageId: String? = null,
    ) {
        val args = JSONObject().put("roomId", roomId).put("text", text).apply {
            if (!targetAgents.isNullOrEmpty()) put("targetAgents", JSONArray(targetAgents))
            if (attachments.isNotEmpty()) put("attachments", JSONArray(attachments))
            if (!clientMessageId.isNullOrBlank()) put("clientMessageId", clientMessageId)
        }
        invokeRaw(hosts, preferred, port, token, "send_room_message", args, timeoutMs = 30_000)
    }

    fun uploadAttachment(
        hosts: List<String>, preferred: String, port: Int, token: String,
        name: String, bytes: ByteArray,
    ): UploadedAttachment {
        val b64 = Base64.encodeToString(bytes, Base64.NO_WRAP)
        val args = JSONObject().put("name", name).put("dataBase64", b64)
        val res = invokeRaw(hosts, preferred, port, token, "upload_attachment", args, timeoutMs = 45_000)
        return OrcaParsers.parseUploadedAttachment(res.optJSONObject("result") ?: JSONObject())
    }

    fun getSessionFiles(
        hosts: List<String>, preferred: String, port: Int, token: String,
        id: String,
    ): SessionFilesResult {
        val res = invokeRaw(hosts, preferred, port, token, "get_session_files", JSONObject().put("id", id), timeoutMs = 15_000)
        return OrcaParsers.parseSessionFiles(res.optJSONObject("result") ?: JSONObject())
    }

    fun readSessionFile(
        hosts: List<String>, preferred: String, port: Int, token: String,
        id: String, path: String,
    ): SessionFilePreview {
        val args = JSONObject().put("id", id).put("path", path)
        val res = invokeRaw(hosts, preferred, port, token, "read_session_file", args, timeoutMs = 20_000)
        return OrcaParsers.parseSessionFilePreview(res.optJSONObject("result") ?: JSONObject())
    }

    fun getVoiceStatus(
        hosts: List<String>,
        preferred: String,
        port: Int,
        token: String,
    ): PcVoiceStatus {
        val res = invokeRaw(hosts, preferred, port, token, "voice_status", JSONObject(), timeoutMs = 6_000)
        val obj = res.optJSONObject("result") ?: JSONObject()
        return PcVoiceStatus(
            available = obj.optBoolean("available", false),
            hexRunning = obj.optBoolean("hexRunning", false),
            model = obj.optString("model", ""),
            checked = true,
        )
    }

    fun transcribeAudio(
        hosts: List<String>,
        preferred: String,
        port: Int,
        token: String,
        audioBytes: ByteArray,
        ext: String = "m4a",
        language: String? = null,
    ): PcTranscribeResult {
        val b64 = Base64.encodeToString(audioBytes, Base64.NO_WRAP)
        val args = JSONObject()
            .put("audioBase64", b64)
            .put("ext", ext)
            .apply {
                if (!language.isNullOrBlank()) put("language", language)
            }
        val res = invokeRaw(hosts, preferred, port, token, "transcribe_audio", args, timeoutMs = 95_000)
        val obj = res.optJSONObject("result") ?: JSONObject()
        return PcTranscribeResult(
            transcript = obj.optString("transcript", "").trim(),
            noSpeech = obj.optBoolean("noSpeech", false),
            engine = obj.optString("engine", "hex"),
        )
    }

    fun readVisual(
        hosts: List<String>,
        preferred: String,
        port: Int,
        token: String,
        kind: String,
        sessionId: String?,
        file: String?,
        src: String?,
        theme: String,
        visualId: String,
    ): VisualDocument {
        val args = JSONObject()
            .put("kind", kind)
            .put("theme", theme)
            .put("id", visualId)
            .apply {
                if (!sessionId.isNullOrBlank()) put("sessionId", sessionId)
                if (!file.isNullOrBlank()) put("file", file)
                if (!src.isNullOrBlank()) put("src", src)
            }
        val res = invokeRaw(hosts, preferred, port, token, "read_visual", args, timeoutMs = 20_000)
        val obj = res.optJSONObject("result") ?: JSONObject()
        return VisualDocument(
            html = obj.optString("html", ""),
            hasLocalFile = obj.optBoolean("hasLocalFile", false),
        )
    }

    fun readChatImage(
        hosts: List<String>,
        preferred: String,
        port: Int,
        token: String,
        sessionId: String?,
        src: String,
        workspacePath: String?,
    ): ChatImageData {
        val args = JSONObject()
            .put("src", src)
            .apply {
                if (!sessionId.isNullOrBlank()) put("sessionId", sessionId)
                if (!workspacePath.isNullOrBlank()) put("workspacePath", workspacePath)
            }
        val res = invokeRaw(hosts, preferred, port, token, "read_chat_image", args, timeoutMs = 20_000)
        val obj = res.optJSONObject("result") ?: JSONObject()
        return ChatImageData(
            dataUrl = obj.optString("dataUrl", ""),
            mime = obj.optString("mime", ""),
        )
    }

    fun downloadChatFile(
        hosts: List<String>,
        preferred: String,
        port: Int,
        token: String,
        sessionId: String?,
        src: String,
        workspacePath: String?,
        destFile: File,
    ): DownloadedChatFile {
        val ordered = orderHosts(hosts, preferred)
        if (ordered.isEmpty()) throw IOException("NO_HOSTS")
        val payload = JSONObject()
            .put("src", src)
            .apply {
                if (!sessionId.isNullOrBlank()) put("sessionId", sessionId)
                if (!workspacePath.isNullOrBlank()) put("workspacePath", workspacePath)
            }
            .toString()
        val payloadBytes = payload.toByteArray(Charsets.UTF_8)
        var lastErr: Exception = IOException("UNREACHABLE")

        for (host in ordered) {
            if (!isAllowedHost(host)) continue
            val urlHost = if (host.contains(":") && !host.startsWith("[")) "[$host]" else host
            val conn = URL("http://$urlHost:$port/api/v1/file").openConnection() as HttpURLConnection
            val tmpFile = File(destFile.parentFile, "${destFile.name}.part")
            try {
                val start = System.currentTimeMillis()
                conn.requestMethod = "POST"
                conn.connectTimeout = if (ordered.size > 1) 2_500 else 4_500
                conn.readTimeout = 60_000
                conn.doOutput = true
                conn.useCaches = false
                conn.setRequestProperty("Content-Type", "application/json; charset=utf-8")
                conn.setRequestProperty("Authorization", "Bearer $token")
                conn.setFixedLengthStreamingMode(payloadBytes.size)
                conn.outputStream.use { it.write(payloadBytes) }

                val status = conn.responseCode
                val latency = (System.currentTimeMillis() - start).coerceAtLeast(1)
                if (status == 401) {
                    onDiagnostic("rpc_unauthorized", mapOf("cmd" to "download_file", "route" to routeType(host)))
                    throw RemoteUnauthorizedException()
                }
                if (status != 200) {
                    val errBody = conn.errorStream?.use { it.readBytes().toString(Charsets.UTF_8) }.orEmpty()
                    val errCode = runCatching { JSONObject(errBody).optString("error", "HTTP_$status") }.getOrDefault("HTTP_$status")
                    throw RemoteApiException(errCode)
                }

                destFile.parentFile?.mkdirs()
                var total = 0L
                conn.inputStream.use { input ->
                    FileOutputStream(tmpFile).use { output ->
                        val buf = ByteArray(32 * 1024)
                        while (true) {
                            val n = input.read(buf)
                            if (n < 0) break
                            output.write(buf, 0, n)
                            total += n
                        }
                    }
                }
                if (destFile.exists()) destFile.delete()
                if (!tmpFile.renameTo(destFile)) {
                    tmpFile.copyTo(destFile, overwrite = true)
                    tmpFile.delete()
                }

                val mime = conn.getHeaderField("Content-Type")?.substringBefore(';')?.trim()
                    .orEmpty().ifEmpty { "application/octet-stream" }
                val rawName = conn.getHeaderField("X-File-Name").orEmpty()
                val fileName = runCatching { URLDecoder.decode(rawName, "UTF-8") }
                    .getOrDefault(rawName)
                    .ifBlank { destFile.name }
                val mediaKind = conn.getHeaderField("X-Media-Kind").orEmpty().ifBlank { "file" }

                lastRoute = RouteInfo(host, isTailscaleIp(host), latency)
                noteOnline(host)
                return DownloadedChatFile(
                    file = destFile,
                    fileName = fileName,
                    mime = mime,
                    mediaKind = mediaKind,
                    sizeBytes = total,
                )
            } catch (e: RemoteUnauthorizedException) {
                tmpFile.delete()
                throw e
            } catch (e: RemoteApiException) {
                tmpFile.delete()
                throw e
            } catch (e: Exception) {
                tmpFile.delete()
                lastErr = e
            } finally {
                conn.disconnect()
            }
        }
        noteUnreachable("download_file", ordered.size)
        throw lastErr
    }

    private fun orderHosts(hosts: List<String>, preferred: String): List<String> = buildList {
        val cleanPref = preferred.trim()
        if (cleanPref.isNotEmpty()) add(cleanPref)
        hosts.map(String::trim).filter(String::isNotEmpty).forEach { if (it !in this) add(it) }
    }

    private fun routeType(host: String): String = if (isTailscaleIp(host) || host.endsWith(".ts.net", true)) "tailscale" else "lan"

    private fun defaultDeviceName(): String {
        val m = Build.MODEL.orEmpty().trim()
        val brand = Build.MANUFACTURER.orEmpty().trim()
        return when {
            m.isEmpty() -> "Android Phone"
            brand.isNotEmpty() && !m.startsWith(brand, ignoreCase = true) -> "$brand $m"
            else -> m
        }.take(40)
    }

    private fun postJson(
        host: String,
        port: Int,
        path: String,
        jsonBody: String,
        token: String?,
        timeoutMs: Int,
        connectTimeoutMs: Int = 5_000,
    ): Pair<Int, String> {
        val urlHost = if (host.contains(":") && !host.startsWith("[")) "[$host]" else host
        val conn = URL("http://$urlHost:$port$path").openConnection() as HttpURLConnection
        return try {
            conn.requestMethod = "POST"
            conn.connectTimeout = connectTimeoutMs
            conn.readTimeout = timeoutMs
            conn.doOutput = true
            conn.useCaches = false
            conn.setRequestProperty("Content-Type", "application/json; charset=utf-8")
            conn.setRequestProperty("Accept", "application/json")
            if (!token.isNullOrBlank()) conn.setRequestProperty("Authorization", "Bearer $token")
            val bytes = jsonBody.toByteArray(Charsets.UTF_8)
            conn.setFixedLengthStreamingMode(bytes.size)
            conn.outputStream.use { it.write(bytes) }
            val status = conn.responseCode
            val stream = if (status in 200..399) conn.inputStream else conn.errorStream
            val resp = stream?.use { input ->
                val out = ByteArrayOutputStream()
                val buf = ByteArray(8192)
                while (true) {
                    val n = input.read(buf)
                    if (n < 0) break
                    out.write(buf, 0, n)
                }
                out.toString(Charsets.UTF_8.name())
            }.orEmpty()
            status to resp
        } finally {
            conn.disconnect()
        }
    }
}
