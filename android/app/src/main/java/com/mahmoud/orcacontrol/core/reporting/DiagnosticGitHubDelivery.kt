package com.mahmoud.orcacontrol.core.reporting

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import com.mahmoud.orcacontrol.BuildConfig
import com.mahmoud.orcacontrol.OrcaApplication
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FilterOutputStream
import java.io.IOException
import java.io.OutputStream
import java.net.HttpURLConnection
import java.net.URL
import java.net.URLEncoder
import java.security.KeyStore
import java.security.MessageDigest
import java.time.Instant
import java.time.ZoneOffset
import java.util.Properties
import java.util.UUID
import java.util.concurrent.TimeUnit
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

enum class DiagnosticConnectionStatus { DISCONNECTED, CONNECTING, CONNECTED, EXPIRED, FAILED }

data class DiagnosticConnectionState(
    val status: DiagnosticConnectionStatus = DiagnosticConnectionStatus.DISCONNECTED,
    val account: String? = null,
    val reason: String? = null,
    val deviceCode: String? = null,
    val verificationUrl: String? = null,
)

data class SubmissionStatus(
    val state: String = "idle",
    val pendingCount: Int = 0,
    val reportId: String? = null,
    val failureCategory: String = "",
)

class DiagnosticProviderException(val category: String, val retryAfterSeconds: Long? = null) : Exception(category)

internal object DiagnosticCredentials {
    data class Access(
        val token: String,
        val account: String,
        val accountId: String,
        val expiresAt: Long = 0,
        val refreshToken: String? = null,
        val refreshExpiresAt: Long = 0,
    )

    private const val ALIAS = "orca_control.diagnostics.github.v1"
    private fun prefs(context: Context) = context.getSharedPreferences("diagnostic_oauth_github", Context.MODE_PRIVATE)

    @Synchronized
    fun save(context: Context, access: Access) {
        val plain = JSONObject()
            .put("token", access.token)
            .put("account", access.account)
            .put("accountId", access.accountId)
            .put("expiresAt", access.expiresAt)
            .put("refreshToken", access.refreshToken)
            .put("refreshExpiresAt", access.refreshExpiresAt)
            .toString()
            .toByteArray(Charsets.UTF_8)
        try {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, key()) }
            cipher.updateAAD("GITHUB".toByteArray(Charsets.UTF_8))
            check(
                prefs(context).edit()
                    .putString("iv", Base64.encodeToString(cipher.iv, Base64.NO_WRAP))
                    .putString("ct", Base64.encodeToString(cipher.doFinal(plain), Base64.NO_WRAP))
                    .commit(),
            )
        } finally {
            plain.fill(0)
        }
    }

    @Synchronized
    fun load(context: Context): Access? {
        val p = prefs(context)
        val ct = p.getString("ct", null) ?: return null
        val iv = p.getString("iv", null) ?: return null
        return try {
            val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply {
                init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, Base64.decode(iv, Base64.NO_WRAP)))
            }
            cipher.updateAAD("GITHUB".toByteArray(Charsets.UTF_8))
            val plain = cipher.doFinal(Base64.decode(ct, Base64.NO_WRAP))
            try {
                val j = JSONObject(String(plain, Charsets.UTF_8))
                Access(
                    token = j.getString("token"),
                    account = j.getString("account"),
                    accountId = j.getString("accountId"),
                    expiresAt = j.optLong("expiresAt"),
                    refreshToken = j.optString("refreshToken").takeIf { it.isNotEmpty() && it != "null" },
                    refreshExpiresAt = j.optLong("refreshExpiresAt"),
                )
            } finally {
                plain.fill(0)
            }
        } catch (_: Exception) {
            clear(context)
            null
        }
    }

    @Synchronized
    fun clear(context: Context) {
        prefs(context).edit().clear().commit()
    }

    private fun key(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (ks.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
        gen.init(
            KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return gen.generateKey()
    }
}

private data class HttpResp(val status: Int, val body: String, val headers: Map<String, String>) {
    fun json(): JSONObject = try { JSONObject(body) } catch (_: Exception) { throw DiagnosticProviderException("rejected") }
    fun requireSuccess(): HttpResp {
        if (status !in 200..299) {
            val retry = headers["retry-after"]?.toLongOrNull()?.coerceIn(1, 86400)
            val cat = when {
                status == 429 || (status == 403 && (retry != null || headers["x-ratelimit-remaining"] == "0")) -> "rate_limited"
                status == 401 || status == 403 -> "auth_required"
                status in setOf(408, 409, 425) || status in 500..599 -> "transient"
                else -> "rejected"
            }
            throw DiagnosticProviderException(cat, retry)
        }
        return this
    }
}

private fun githubHttps(method: String, url: String, headers: Map<String, String>, body: ((OutputStream) -> Unit)? = null): HttpResp {
    val target = URL(url)
    require(target.protocol == "https" && target.host in setOf("api.github.com", "github.com"))
    val conn = target.openConnection() as HttpURLConnection
    return try {
        conn.requestMethod = method
        conn.instanceFollowRedirects = false
        conn.connectTimeout = 15_000
        conn.readTimeout = 60_000
        conn.setRequestProperty("User-Agent", "OrcaControl-Diagnostics-V1")
        headers.forEach { (k, v) -> conn.setRequestProperty(k, v) }
        if (body != null) {
            conn.doOutput = true
            conn.setChunkedStreamingMode(32 * 1024)
            conn.outputStream.use(body)
        }
        val status = conn.responseCode
        val stream = if (status in 200..399) conn.inputStream else conn.errorStream
        val out = ByteArrayOutputStream()
        stream?.use { input ->
            val buf = ByteArray(8192)
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                if (out.size() + n > 1024 * 1024) throw DiagnosticProviderException("rejected")
                out.write(buf, 0, n)
            }
        }
        val hdrs = conn.headerFields.entries.filter { it.key != null }
            .associate { it.key.lowercase() to it.value.joinToString(",") }
        HttpResp(status, out.toString(Charsets.UTF_8.name()), hdrs)
    } catch (e: IOException) {
        throw DiagnosticProviderException("transient")
    } finally {
        conn.disconnect()
    }
}

private fun encParam(v: String) = URLEncoder.encode(v, "UTF-8")

/** GitHub App public-client device flow + atomic upload to mahmoud-pixel7/Diagnostics-Center. */
internal object GitHubDiagnosticsClient {
    const val REPOSITORY = "mahmoud-pixel7/Diagnostics-Center"
    private const val API = "https://api.github.com/repos/$REPOSITORY"

    data class Device(val deviceCode: String, val userCode: String, val expiresAt: Long, val intervalSeconds: Long)
    sealed interface Poll {
        data class Pending(val intervalSeconds: Long) : Poll
        data class Approved(val access: DiagnosticCredentials.Access) : Poll
    }

    private fun oauth(path: String, fields: Map<String, String>): JSONObject {
        val bytes = fields.entries.joinToString("&") { "${encParam(it.key)}=${encParam(it.value)}" }.toByteArray()
        return githubHttps(
            "POST",
            "https://github.com/login/$path",
            mapOf("Accept" to "application/json", "Content-Type" to "application/x-www-form-urlencoded"),
        ) { it.write(bytes) }.requireSuccess().json()
    }

    fun begin(clientId: String): Device {
        if (clientId.isBlank()) throw DiagnosticProviderException("configuration")
        val res = oauth("device/code", mapOf("client_id" to clientId, "scope" to "offline_access"))
        if (res.has("error")) throw DiagnosticProviderException("configuration")
        val code = res.getString("device_code")
        val user = res.getString("user_code")
        return Device(
            code,
            user,
            System.currentTimeMillis() + res.getLong("expires_in").coerceIn(1, 1800) * 1000,
            res.optLong("interval", 5).coerceIn(5, 60),
        )
    }

    fun poll(clientId: String, device: Device, currentInterval: Long): Poll {
        if (System.currentTimeMillis() >= device.expiresAt) throw DiagnosticProviderException("auth_required")
        val res = oauth(
            "oauth/access_token",
            mapOf(
                "client_id" to clientId,
                "device_code" to device.deviceCode,
                "grant_type" to "urn:ietf:params:oauth:grant-type:device_code",
            ),
        )
        return when (res.optString("error")) {
            "authorization_pending" -> Poll.Pending(currentInterval)
            "slow_down" -> Poll.Pending(maxOf(currentInterval + 5, res.optLong("interval", currentInterval + 5)).coerceAtMost(900))
            "expired_token", "token_expired", "incorrect_device_code" -> throw DiagnosticProviderException("auth_required")
            "access_denied" -> throw DiagnosticProviderException("rejected")
            "device_flow_disabled", "incorrect_client_credentials", "unsupported_grant_type" -> throw DiagnosticProviderException("configuration")
            "" -> Poll.Approved(parseTokens(res))
            else -> throw DiagnosticProviderException("rejected")
        }
    }

    fun refresh(clientId: String, old: DiagnosticCredentials.Access): DiagnosticCredentials.Access {
        val rt = old.refreshToken ?: throw DiagnosticProviderException("auth_required")
        if (old.refreshExpiresAt > 0 && System.currentTimeMillis() >= old.refreshExpiresAt) throw DiagnosticProviderException("auth_required")
        val res = oauth("oauth/access_token", mapOf("client_id" to clientId, "grant_type" to "refresh_token", "refresh_token" to rt))
        if (res.has("error")) throw DiagnosticProviderException("auth_required")
        return parseTokens(res).copy(account = old.account, accountId = old.accountId)
    }

    private fun parseTokens(json: JSONObject): DiagnosticCredentials.Access {
        val token = json.getString("access_token")
        if (!token.startsWith("ghu_") || token.length !in 10..8192) throw DiagnosticProviderException("rejected")
        val now = System.currentTimeMillis()
        val exp = json.optLong("expires_in", 0)
        val rt = json.optString("refresh_token").takeIf { it.startsWith("ghr_") }
        val rExp = json.optLong("refresh_token_expires_in", 0)
        return DiagnosticCredentials.Access(
            token, "", "",
            if (exp > 0) now + exp.coerceAtMost(86400) * 1000 else 0,
            rt,
            if (rExp > 0) now + rExp.coerceAtMost(366L * 86400) * 1000 else 0,
        )
    }

    fun validate(access: DiagnosticCredentials.Access): DiagnosticCredentials.Access {
        val hdrs = mapOf(
            "Authorization" to "Bearer ${access.token}",
            "Accept" to "application/vnd.github+json",
            "X-GitHub-Api-Version" to "2022-11-28",
        )
        fun get(path: String) = githubHttps("GET", "https://api.github.com$path", hdrs).requireSuccess().json()
        val user = get("/user")
        val repo = get("/repos/$REPOSITORY")
        if (!repo.optBoolean("private") || repo.optString("full_name") != REPOSITORY ||
            repo.optJSONObject("permissions")?.optBoolean("push") != true
        ) throw DiagnosticProviderException("configuration")
        return access.copy(account = user.getString("login"), accountId = user.getLong("id").toString())
    }

    fun reportPath(report: DiagnosticReportPackage): String {
        val time = Instant.ofEpochMilli(report.createdAt).atZone(ZoneOffset.UTC)
        return String.format(java.util.Locale.ROOT, "reports/orca-control/%04d/%02d/%s", time.year, time.monthValue, report.id)
    }

    private fun blobSha(file: File): String {
        val digest = MessageDigest.getInstance("SHA-1")
        digest.update("blob ${file.length()}\u0000".toByteArray(Charsets.UTF_8))
        file.inputStream().use { input ->
            val buf = ByteArray(32768)
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                digest.update(buf, 0, n)
            }
        }
        return digest.digest().joinToString("") { "%02x".format(it) }
    }

    fun deliver(token: String, report: DiagnosticReportPackage): String {
        val hdrs = mapOf(
            "Authorization" to "Bearer $token",
            "Accept" to "application/vnd.github+json",
            "X-GitHub-Api-Version" to "2022-11-28",
            "Content-Type" to "application/json",
        )
        fun call(method: String, suffix: String, json: JSONObject? = null) =
            githubHttps(method, API + suffix, hdrs, json?.let { j -> { it.write(j.toString().toByteArray(Charsets.UTF_8)) } })
        val repo = call("GET", "").requireSuccess().json()
        if (!repo.optBoolean("private") || repo.optString("full_name") != REPOSITORY ||
            repo.optJSONObject("permissions")?.optBoolean("push") != true
        ) throw DiagnosticProviderException("configuration")
        val branch = repo.getString("default_branch")
        val branchRef = encParam(branch)
        val location = reportPath(report)
        val expected = report.files.associate { it.name to blobSha(it) }

        report.files.forEach { file ->
            val resp = githubHttps("POST", "$API/git/blobs", hdrs) { out ->
                out.write("{\"encoding\":\"base64\",\"content\":\"".toByteArray(Charsets.UTF_8))
                val nonClosing = object : FilterOutputStream(out) {
                    override fun write(b: ByteArray, off: Int, len: Int) = out.write(b, off, len)
                    override fun close() = flush()
                }
                java.util.Base64.getEncoder().wrap(nonClosing).use { enc -> file.inputStream().use { it.copyTo(enc, 32768) } }
                out.write("\"}".toByteArray(Charsets.UTF_8))
            }.requireSuccess().json()
            if (resp.optString("sha") != expected[file.name]) throw DiagnosticProviderException("rejected")
        }

        repeat(3) {
            val head = call("GET", "/git/ref/heads/$branchRef").requireSuccess().json().getJSONObject("object").getString("sha")
            val base = call("GET", "/git/commits/$head").requireSuccess().json().getJSONObject("tree").getString("sha")
            val entries = JSONArray()
            report.files.forEach { file ->
                entries.put(
                    JSONObject()
                        .put("path", "$location/${file.name}")
                        .put("mode", "100644")
                        .put("type", "blob")
                        .put("sha", expected[file.name]),
                )
            }
            val tree = call("POST", "/git/trees", JSONObject().put("base_tree", base).put("tree", entries))
                .requireSuccess().json().getString("sha")
            val commit = call(
                "POST",
                "/git/commits",
                JSONObject().put("message", "Diagnostics orca-control ${report.id}").put("tree", tree).put("parents", JSONArray().put(head)),
            ).requireSuccess().json().getString("sha")
            val update = call("PATCH", "/git/refs/heads/$branchRef", JSONObject().put("sha", commit).put("force", false))
            if (update.status in 200..299) return report.id
            if (update.status !in setOf(409, 422)) update.requireSuccess()
        }
        throw DiagnosticProviderException("transient")
    }
}

/** Manages GitHub Diagnostics-Center connection, local durable outbox, and background retries. */
object DiagnosticCenter {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val mutex = Mutex()
    private var connectJob: Job? = null
    private var generation = 0L

    private val _connection = MutableStateFlow(DiagnosticConnectionState())
    val connection: StateFlow<DiagnosticConnectionState> = _connection.asStateFlow()

    private val _submission = MutableStateFlow(SubmissionStatus())
    val submission: StateFlow<SubmissionStatus> = _submission.asStateFlow()

    private val _confirmations = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val confirmations: SharedFlow<String> = _confirmations

    private fun outboxDir(context: Context) = File(context.noBackupFilesDir, "diagnostic_outbox").apply { mkdirs() }

    private data class QueuedReport(val id: String, val version: String, val createdAt: Long, val state: String, val category: String)

    private fun listQueue(context: Context): List<QueuedReport> {
        val dir = outboxDir(context)
        return dir.listFiles().orEmpty()
            .filter { it.isFile && it.extension == "properties" }
            .mapNotNull { f ->
                runCatching {
                    val p = Properties().apply { f.inputStream().use(::load) }
                    QueuedReport(
                        f.nameWithoutExtension,
                        p.getProperty("version", ""),
                        p.getProperty("createdAt", "0").toLong(),
                        p.getProperty("state", "queued"),
                        p.getProperty("category", ""),
                    )
                }.getOrNull()
            }
            .sortedBy { it.createdAt }
    }

    private fun saveQueueEntry(context: Context, q: QueuedReport) {
        val f = File(outboxDir(context), "${q.id}.properties")
        val p = Properties().apply {
            setProperty("version", q.version)
            setProperty("createdAt", q.createdAt.toString())
            setProperty("state", q.state)
            setProperty("category", q.category)
        }
        f.outputStream().use { p.store(it, null) }
    }

    private fun refreshSubmission(context: Context, active: String? = null) {
        val entries = listQueue(context)
        val pending = entries.filter { it.state in setOf("queued", "auth_required", "not_configured") }
        val first = pending.firstOrNull()
        val lastSent = entries.lastOrNull { it.state == "sent" }
        _submission.value = SubmissionStatus(
            state = active ?: first?.state ?: if (lastSent != null) "sent" else "idle",
            pendingCount = pending.size,
            reportId = lastSent?.id,
            failureCategory = first?.category.orEmpty(),
        )
    }

    fun initialize(context: Context) {
        val app = context.applicationContext
        scope.launch {
            refreshSubmission(app)
            refreshConnection(app)
        }
    }

    fun refreshConnection(context: Context) {
        val app = context.applicationContext
        if (_connection.value.status == DiagnosticConnectionStatus.CONNECTING) return
        scope.launch {
            val saved = DiagnosticCredentials.load(app)
            if (saved == null) {
                if (_connection.value.status != DiagnosticConnectionStatus.FAILED) {
                    _connection.value = DiagnosticConnectionState(DiagnosticConnectionStatus.DISCONNECTED)
                }
                return@launch
            }
            runCatching { obtainFreshAccess(app) }
                .onSuccess {
                    _connection.value = DiagnosticConnectionState(DiagnosticConnectionStatus.CONNECTED, account = it.account)
                    schedulePending(app)
                }
                .onFailure { err ->
                    val cat = (err as? DiagnosticProviderException)?.category ?: "network"
                    if (cat == "auth_required") {
                        _connection.value = DiagnosticConnectionState(DiagnosticConnectionStatus.EXPIRED, reason = cat)
                    }
                }
        }
    }

    fun connectGitHub(context: Context) {
        val app = context.applicationContext
        connectJob?.cancel()
        val myGen = ++generation
        _connection.value = DiagnosticConnectionState(DiagnosticConnectionStatus.CONNECTING)
        connectJob = scope.launch {
            try {
                val clientId = BuildConfig.DIAGNOSTICS_GITHUB_CLIENT_ID
                if (clientId.isBlank()) {
                    _connection.value = DiagnosticConnectionState(DiagnosticConnectionStatus.FAILED, reason = "not_configured")
                    return@launch
                }
                val device = GitHubDiagnosticsClient.begin(clientId)
                if (myGen != generation) return@launch
                _connection.value = DiagnosticConnectionState(
                    status = DiagnosticConnectionStatus.CONNECTING,
                    deviceCode = device.userCode,
                    verificationUrl = "https://github.com/login/device",
                )
                var interval = device.intervalSeconds
                while (myGen == generation) {
                    delay(interval * 1000)
                    val poll = try {
                        GitHubDiagnosticsClient.poll(clientId, device, interval)
                    } catch (e: DiagnosticProviderException) {
                        if (e.category in setOf("rate_limited", "transient") && System.currentTimeMillis() < device.expiresAt) {
                            interval = maxOf(interval, e.retryAfterSeconds ?: 10).coerceAtMost(900)
                            continue
                        }
                        throw e
                    }
                    when (poll) {
                        is GitHubDiagnosticsClient.Poll.Pending -> interval = poll.intervalSeconds
                        is GitHubDiagnosticsClient.Poll.Approved -> {
                            val verified = GitHubDiagnosticsClient.validate(poll.access)
                            if (myGen != generation) return@launch
                            DiagnosticCredentials.save(app, verified)
                            _connection.value = DiagnosticConnectionState(DiagnosticConnectionStatus.CONNECTED, account = verified.account)
                            schedulePending(app)
                            return@launch
                        }
                    }
                }
            } catch (_: CancellationException) {
                // Cancelled explicitly
            } catch (e: Exception) {
                if (myGen != generation) return@launch
                val reason = (e as? DiagnosticProviderException)?.category ?: "network"
                _connection.value = DiagnosticConnectionState(
                    status = if (reason == "auth_required") DiagnosticConnectionStatus.EXPIRED else DiagnosticConnectionStatus.FAILED,
                    reason = reason,
                )
            }
        }
    }

    fun cancelGitHub() {
        generation++
        connectJob?.cancel()
        _connection.value = DiagnosticConnectionState(DiagnosticConnectionStatus.DISCONNECTED)
    }

    suspend fun disconnect(context: Context) = withContext(Dispatchers.IO) {
        mutex.withLock {
            generation++
            connectJob?.cancel()
            DiagnosticCredentials.clear(context.applicationContext)
            _connection.value = DiagnosticConnectionState(DiagnosticConnectionStatus.DISCONNECTED)
            listQueue(context.applicationContext).filter { it.state == "queued" }.forEach {
                saveQueueEntry(context.applicationContext, it.copy(state = "not_configured"))
            }
            refreshSubmission(context.applicationContext)
        }
    }

    suspend fun send(context: Context, config: Map<String, String>, timeRange: DiagnosticTimeRange) = withContext(Dispatchers.IO) {
        val app = context.applicationContext
        mutex.withLock {
            refreshSubmission(app, "sending")
            val pending = listQueue(app).count { it.state !in setOf("sent", "rejected") }
            if (pending >= 5) {
                _submission.value = _submission.value.copy(state = "queue_full")
                return@withLock
            }
            val reportId = UUID.randomUUID().toString()
            val targetDir = File(outboxDir(app), reportId)
            val pkg = try {
                val store = (app as OrcaApplication).reports
                DiagnosticReportPackage.create(store, targetDir, config, timeRange, reportId = reportId)
            } catch (e: Exception) {
                targetDir.deleteRecursively()
                val errState = when (e) {
                    is EmptyDiagnosticReportException -> "empty"
                    is OversizedDiagnosticReportException -> "oversized"
                    else -> "export_failed"
                }
                _submission.value = _submission.value.copy(state = errState)
                return@withLock
            }
            val q = QueuedReport(pkg.id, pkg.version, pkg.createdAt, "queued", "")
            saveQueueEntry(app, q)
            attemptUpload(app, q)
        }
    }

    suspend fun retryPending(context: Context) = withContext(Dispatchers.IO) {
        val app = context.applicationContext
        mutex.withLock {
            listQueue(app).filter { it.state in setOf("queued", "auth_required", "not_configured") }.forEach { q ->
                attemptUpload(app, q.copy(state = "queued"))
            }
        }
    }

    internal suspend fun runWorker(context: Context, id: String): Boolean = withContext(Dispatchers.IO) {
        val app = context.applicationContext
        mutex.withLock {
            val q = listQueue(app).firstOrNull { it.id == id } ?: return@withLock true
            if (q.state != "queued") return@withLock true
            attemptUpload(app, q)
            listQueue(app).firstOrNull { it.id == id }?.state != "queued"
        }
    }

    private fun obtainFreshAccess(app: Context): DiagnosticCredentials.Access {
        var saved = DiagnosticCredentials.load(app) ?: throw DiagnosticProviderException("auth_required")
        if (saved.expiresAt > 0 && System.currentTimeMillis() >= saved.expiresAt - 60_000) {
            saved = GitHubDiagnosticsClient.refresh(BuildConfig.DIAGNOSTICS_GITHUB_CLIENT_ID, saved)
            DiagnosticCredentials.save(app, saved)
        }
        val verified = GitHubDiagnosticsClient.validate(saved)
        DiagnosticCredentials.save(app, verified)
        return verified
    }

    private fun attemptUpload(app: Context, entry: QueuedReport) {
        refreshSubmission(app, "sending")
        val dir = File(outboxDir(app), entry.id)
        val pkg = DiagnosticReportPackage(entry.id, dir, entry.version, entry.createdAt)
        if (!pkg.files.all { it.isFile && it.length() > 0 }) {
            saveQueueEntry(app, entry.copy(state = "rejected", category = "missing_files"))
            refreshSubmission(app)
            return
        }
        try {
            val access = obtainFreshAccess(app)
            _connection.value = DiagnosticConnectionState(DiagnosticConnectionStatus.CONNECTED, account = access.account)
            val id = GitHubDiagnosticsClient.deliver(access.token, pkg)
            saveQueueEntry(app, entry.copy(state = "sent", category = ""))
            dir.deleteRecursively()
            _confirmations.tryEmit(id)
            (app as? OrcaApplication)?.reports?.report("diagnostics_delivered", mapOf("reportId" to id))
        } catch (e: Exception) {
            val cat = (e as? DiagnosticProviderException)?.category ?: "transient"
            val nextState = when (cat) {
                "auth_required" -> {
                    _connection.value = DiagnosticConnectionState(DiagnosticConnectionStatus.EXPIRED, reason = cat)
                    "auth_required"
                }
                "configuration", "not_configured" -> "not_configured"
                "rejected" -> "rejected"
                else -> "queued"
            }
            saveQueueEntry(app, entry.copy(state = nextState, category = cat))
            if (nextState == "queued") scheduleWork(app, entry.id)
        }
        refreshSubmission(app)
    }

    private fun schedulePending(app: Context) {
        listQueue(app).filter { it.state in setOf("queued", "auth_required", "not_configured") }.forEach {
            saveQueueEntry(app, it.copy(state = "queued"))
            scheduleWork(app, it.id)
        }
        refreshSubmission(app)
    }

    private fun scheduleWork(app: Context, id: String) {
        val req = OneTimeWorkRequestBuilder<DiagnosticUploadWorker>()
            .setInputData(workDataOf("entry_id" to id))
            .setConstraints(Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build())
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
            .build()
        WorkManager.getInstance(app).enqueueUniqueWork("orca-diag-$id", ExistingWorkPolicy.REPLACE, req)
    }
}

class DiagnosticUploadWorker(context: Context, params: WorkerParameters) : CoroutineWorker(context, params) {
    override suspend fun doWork(): Result {
        val id = inputData.getString("entry_id") ?: return Result.failure()
        return try {
            if (DiagnosticCenter.runWorker(applicationContext, id)) Result.success() else Result.retry()
        } catch (_: Exception) {
            Result.retry()
        }
    }
}
