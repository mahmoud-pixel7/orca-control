package com.mahmoud.orcacontrol.core.model

import org.json.JSONArray
import org.json.JSONObject

enum class AppLanguage(val languageTags: String) {
    SYSTEM(""),
    ARABIC("ar"),
    ENGLISH("en"),
}

enum class AppearanceMode { SYSTEM, LIGHT, DARK }

enum class VoiceEngine {
    ANDROID,
    PC;

    fun backup(): VoiceEngine = if (this == ANDROID) PC else ANDROID
}

enum class VoiceLanguage(val localeTag: String) {
    ARABIC("ar-EG"),
    ENGLISH("en-US"),
    SYSTEM(""),
}

data class PcVoiceStatus(
    val available: Boolean = false,
    val hexRunning: Boolean = false,
    val model: String = "",
    val checked: Boolean = false,
)

data class PcTranscribeResult(
    val transcript: String,
    val noSpeech: Boolean,
    val engine: String,
)

data class AppPreferences(
    val language: AppLanguage = AppLanguage.SYSTEM,
    val appearance: AppearanceMode = AppearanceMode.SYSTEM,
    val notificationsEnabled: Boolean = true,
    val backgroundMonitorEnabled: Boolean = true,
    val pcName: String = "",
    val pcPort: Int = 38471,
    val pcHosts: List<String> = emptyList(),
    val lastWorkingHost: String = "",
    val diagnosticTimeRange: String = "LAST_7_DAYS",
    val voicePrimary: VoiceEngine = VoiceEngine.ANDROID,
    val voiceAutoFallback: Boolean = true,
    val voiceLanguage: VoiceLanguage = VoiceLanguage.ARABIC,
)

data class PairingQrPayload(
    val version: Int,
    val port: Int,
    val code: String,
    val hosts: List<String>,
    val pcName: String,
)

enum class ConnectionState { UNPAIRED, CONNECTING, CONNECTED_WIFI, CONNECTED_TAILSCALE, OFFLINE, UNAUTHORIZED }

data class PermissionSnapshot(
    val notifications: Boolean = false,
    val camera: Boolean = false,
    val microphone: Boolean = false,
    val batteryUnrestricted: Boolean = false,
)

data class OrcaEngineState(
    val running: Boolean = false,
    val reachable: Boolean = false,
    val starting: Boolean = false,
    val mode: String = "stopped",
    val version: String = "",
    val ramMb: Int = 0,
    val stalePathsCount: Int = 0,
    val lowRamApplied: Boolean = true,
)

data class AgentOption(
    val id: String,
    val name: String,
    val available: Boolean,
    val isDefault: Boolean,
    val statusCode: String,
)

data class EffortOption(val value: String, val label: String)

data class ModelOption(
    val id: String,
    val label: String,
    val isDefault: Boolean,
    val efforts: List<EffortOption>,
)

data class AgentModelsCatalog(
    val models: List<ModelOption> = emptyList(),
    val fixedModel: Boolean = false,
    val error: String? = null,
)

data class LimitWindow(
    val label: String,
    val usedPercent: Int?,
    val resetsAt: Long?,
    val windowMinutes: Int?,
)

data class ProviderLimit(
    val id: String,
    val name: String,
    val plan: String?,
    val status: String,
    val stale: Boolean,
    val visible: Boolean,
    val session5h: LimitWindow?,
    val weekly: LimitWindow?,
    val buckets: List<LimitWindow>,
)

data class PendingPrompt(
    val id: String,
    val sessionId: String,
    val sessionTitle: String,
    val itemId: String,
    val revision: Long,
    val kind: String, // "approval" | "question"
    val agent: String,
    val agentName: String,
    val title: String,
    val body: String,
    val command: String?,
    val options: List<PromptOption>,
    val questions: List<AgentQuestionItem>,
)

data class PromptOption(
    val id: String,
    val label: String,
    val description: String?,
    val isDanger: Boolean = false,
)

data class AgentQuestionItem(
    val id: String,
    val header: String,
    val question: String,
    val multiSelect: Boolean,
    val options: List<PromptOption>,
)

data class AutoContinueRule(
    val sessionId: String,
    val enabled: Boolean,
    val mode: String, // "smart" | "wait" | "handoff"
    val backupAgent: String?,
    val backupModel: String?,
    val backupEffort: String?,
    val prompt: String,
    val keepAwake: Boolean,
    val maxRounds: Int,
    val status: String,
    val resumeAt: Long?,
)

data class AppStateSnapshot(
    val desktopVersion: String = "",
    val orca: OrcaEngineState = OrcaEngineState(),
    val agents: List<AgentOption> = emptyList(),
    val limits: List<ProviderLimit> = emptyList(),
    val pendingPrompts: List<PendingPrompt> = emptyList(),
    val autoContinue: Map<String, AutoContinueRule> = emptyMap(),
    val recentWorkspaces: List<String> = emptyList(),
    val lastWorkspace: String = "",
    val mobileHosts: List<String> = emptyList(),
)

data class SessionSummary(
    val id: String,
    val sessionId: String?,
    val source: String, // "room" | "orca" | archive
    val isRoom: Boolean,
    val live: Boolean,
    val directCodex: Boolean = false,
    val title: String,
    val agent: String,
    val agentName: String,
    val agentsUsed: List<String>,
    val workspace: String,
    val workspacePath: String,
    val state: String, // "working" | "waiting" | "waiting_reset" | "limit" | "error" | "done"
    val updatedAt: Long,
    val awaitingGo: Boolean,
    val openPlan: Boolean,
    val workflowStage: String?,
    val atWork: List<String>,
    val resumeAt: Long?,
    val activity: String?,
    val lastMessage: String?,
    val pinned: Boolean = false,
)

data class RoomParticipant(
    val agent: String,
    val name: String,
    val role: String, // "lead" | "advisor"
    val model: String?,
    val effort: String?,
    val active: Boolean,
    val working: Boolean,
    val turnState: String,
    val turnStartedAt: Long,
    val limitResetsAt: Long?,
    val editing: Boolean,
    val activity: String?,
    val lastError: String?,
)

data class RoomWorkflow(
    val stage: String,
    val active: Boolean,
    val waitingReset: Boolean,
    val awaitingUser: Boolean,
    val openPlan: Boolean,
    val chosen: String?,
    val canContinue: Boolean,
    val canReview: Boolean,
    val leadAgent: String,
    val resumeAt: Long?,
    val resumeAgentName: String?,
    val waitingNames: List<String>,
    val stepStartedAt: Long,
)

data class ImprovementIdea(
    val by: List<String>,
    val text: String,
    val leadAgrees: Boolean?,
    val leadSays: String,
    val taken: Boolean,
)

data class ChatImageAttachment(
    val src: String,
    val alt: String = "",
)

data class VisualDocument(
    val html: String,
    val hasLocalFile: Boolean = false,
)

data class ChatImageData(
    val dataUrl: String,
    val mime: String = "",
)

data class DownloadedChatFile(
    val file: java.io.File,
    val fileName: String,
    val mime: String,
    val mediaKind: String, // "audio" | "video" | "image" | "file"
    val sizeBytes: Long,
)

data class ActivityCounts(
    val commands: Int = 0,
    val reads: Int = 0,
    val edits: Int = 0,
    val searches: Int = 0,
    val stoppedTasks: Int = 0,
    val agents: Int = 0,
    val other: Int = 0,
    val failed: Int = 0,
)

data class ActivityStep(
    val kind: String,
    val name: String,
    val label: String,
    val failed: Boolean = false,
    val running: Boolean = false,
)

data class ChatItem(
    val id: String,
    val type: String, // "message" | "progress" | "activity" | "compaction" | "stage" | "note" | "divider"
    val role: String, // "user" | "assistant" | "progress" | "stage" | "note"
    val agent: String?,
    val agentName: String?,
    val sessionId: String? = null,
    val model: String?,
    val effort: String?,
    val stage: String?,
    val text: String,
    val at: Long,
    val isPlan: Boolean,
    val planVerdict: String?, // "ok" | "change"
    val verdict: String?, // "approved" | "changes"
    val isVote: Boolean,
    val ideas: List<ImprovementIdea>,
    val hiddenCount: Int,
    val images: List<ChatImageAttachment> = emptyList(),
    val idle: Boolean = false,
    val running: Boolean = false,
    val activityCounts: ActivityCounts? = null,
    val activityFiles: List<String> = emptyList(),
    val activitySteps: List<ActivityStep> = emptyList(),
)

data class QueuedMessage(
    val id: String,
    val text: String,
)

data class SessionDetail(
    val id: String,
    val sessionId: String?,
    val source: String,
    val isRoom: Boolean,
    val live: Boolean,
    val readOnly: Boolean,
    val directCodex: Boolean = false,
    val title: String,
    val agent: String?,
    val agentName: String?,
    val model: String?,
    val effort: String?,
    val workspace: String,
    val workspacePath: String,
    val state: String,
    val working: Boolean,
    val contextPercent: Int?,
    val activity: String?,
    val limitResetsAt: Long?,
    val roomMode: String?, // "team" | "equal" | "parallel"
    val autoExecute: Boolean,
    val chainEnabled: Boolean,
    val leaderChain: List<String>,
    val workflow: RoomWorkflow?,
    val participants: List<RoomParticipant>,
    val items: List<ChatItem>,
    val pendingPrompts: List<PendingPrompt>,
    val queuedMessages: List<QueuedMessage>,
    val autoContinue: AutoContinueRule?,
    val handoffPrompt: String?,
)

data class UploadedAttachment(
    val path: String,
    val name: String,
    val isImage: Boolean,
    val sizeBytes: Long,
)

data class SessionFileEntry(
    val path: String,
    val relativePath: String,
    val name: String,
    val status: String, // "added" | "modified" | "deleted" | "renamed"
    val added: Int = 0,
    val removed: Int = 0,
    val isImage: Boolean = false,
    val sizeBytes: Long = 0L,
)

data class SessionFilesResult(
    val workspacePath: String = "",
    val isGitRepo: Boolean = false,
    val files: List<SessionFileEntry> = emptyList(),
)

data class SessionFilePreview(
    val isImage: Boolean = false,
    val isBinary: Boolean = false,
    val name: String = "",
    val relativePath: String = "",
    val path: String = "",
    val diff: String? = null,
    val content: String = "",
    val dataUrl: String? = null,
    val truncated: Boolean = false,
)

data class FolderEntry(val name: String, val path: String)

data class FolderListing(
    val current: String,
    val parent: String?,
    val home: String,
    val recent: List<String>,
    val drives: List<String>,
    val folders: List<FolderEntry>,
)

data class WorkspaceSourceCount(
    val id: String,
    val count: Int,
)

data class WorkspaceProjectItem(
    val path: String,
    val name: String,
    val parent: String,
    val sources: List<String>,
    val sourceTimes: Map<String, Long>,
    val lastUsedAt: Long,
    val appRank: Int? = null,
)

data class HiddenWorkspaceItem(
    val path: String,
    val name: String,
    val parent: String,
)

data class WorkspaceCatalog(
    val current: String = "",
    val home: String = "",
    val sourceMode: String = "all",
    val sourceAgents: List<String> = emptyList(),
    val sources: List<WorkspaceSourceCount> = emptyList(),
    val items: List<WorkspaceProjectItem> = emptyList(),
    val hidden: List<HiddenWorkspaceItem> = emptyList(),
)

object OrcaParsers {
    fun parsePairingQr(raw: String): PairingQrPayload? = runCatching {
        val obj = JSONObject(raw.trim())
        val v = obj.optInt("v", 0)
        val port = obj.optInt("p", 38471)
        val code = obj.optString("c", "").trim()
        val pc = obj.optString("n", "").trim()
        val arr = obj.optJSONArray("h") ?: JSONArray()
        val hosts = buildList {
            for (i in 0 until arr.length()) {
                val h = arr.optString(i, "").trim()
                if (h.isNotEmpty()) add(h)
            }
        }
        if (v != 1 || code.length != 6 || hosts.isEmpty() || port !in 1024..65535) null
        else PairingQrPayload(v, port, code, hosts, pc.ifEmpty { "Orca PC" })
    }.getOrNull()

    fun parseAppState(obj: JSONObject): AppStateSnapshot {
        val orcaObj = obj.optJSONObject("orca") ?: JSONObject()
        val diagObj = obj.optJSONObject("diagnostics") ?: JSONObject()
        val orca = OrcaEngineState(
            running = orcaObj.optBoolean("running", false),
            reachable = orcaObj.optBoolean("reachable", false),
            starting = orcaObj.optBoolean("starting", false),
            mode = orcaObj.optString("mode", "stopped"),
            version = orcaObj.optString("version", "").takeIf { it != "null" }.orEmpty(),
            ramMb = orcaObj.optDouble("ramMb", 0.0).toInt(),
            stalePathsCount = diagObj.optInt("staleCount", 0),
            lowRamApplied = diagObj.optBoolean("lowRamApplied", true),
        )
        val agents = obj.optJSONArray("agents").mapObjects { a ->
            AgentOption(
                id = a.optString("id"),
                name = a.optString("name", a.optString("id")),
                available = a.optBoolean("available", true),
                isDefault = a.optBoolean("default", false),
                statusCode = a.optString("statusCode", "ready"),
            )
        }.filter { it.id.isNotEmpty() }

        val limitsArr = obj.optJSONObject("limits")?.optJSONArray("providers")
        val limits = limitsArr.mapObjects { p ->
            val session = parseLimitWindow("5h", p.optJSONObject("session"))
            val weekly = parseLimitWindow("week", p.optJSONObject("weekly"))
            val buckets = p.optJSONArray("buckets").mapObjects { b ->
                val name = b.optString("name")
                parseLimitWindow(name, b.optJSONObject("window"))
            }.filterNotNull()
            ProviderLimit(
                id = p.optString("id"),
                name = p.optString("name", p.optString("id")),
                plan = p.optString("plan").takeIf { it.isNotBlank() && it != "null" },
                status = p.optString("status", "unavailable"),
                stale = p.optBoolean("stale", false),
                visible = p.optBoolean("visible", true),
                session5h = session,
                weekly = weekly,
                buckets = buckets,
            )
        }.filter { it.id.isNotEmpty() }

        val prompts = obj.optJSONArray("pendingPrompts").mapObjects(::parsePrompt)
        val autoMap = mutableMapOf<String, AutoContinueRule>()
        obj.optJSONObject("autoContinue")?.let { ac ->
            val keys = ac.keys()
            while (keys.hasNext()) {
                val k = keys.next()
                ac.optJSONObject(k)?.let { autoMap[k] = parseAutoContinue(it) }
            }
        }
        val prefsObj = obj.optJSONObject("prefs")
        val recent = prefsObj?.optJSONArray("recentWorkspaces").toStringList()
        val lastWs = prefsObj?.optString("lastWorkspace").takeIf { !it.isNullOrBlank() && it != "null" }.orEmpty()

        return AppStateSnapshot(
            desktopVersion = obj.optString("version", ""),
            orca = orca,
            agents = agents,
            limits = limits,
            pendingPrompts = prompts,
            autoContinue = autoMap,
            recentWorkspaces = recent,
            lastWorkspace = lastWs,
            mobileHosts = obj.optJSONArray("mobileHosts").toStringList(),
        )
    }

    fun parseSessions(obj: JSONObject): List<SessionSummary> {
        return obj.optJSONArray("items").mapObjects { it ->
            val source = it.optString("source", "orca")
            val isRoom = it.optBoolean("isRoom", source == "room")
            val live = it.optBoolean("live", source == "orca" || source == "room")
            val act = extractActivity(it.opt("activity"))
            SessionSummary(
                id = it.optString("id"),
                sessionId = it.optString("sessionId").takeIf { s -> s.isNotBlank() && s != "null" },
                source = source,
                isRoom = isRoom,
                live = live,
                directCodex = it.optBoolean("directCodex", source == "codex"),
                title = it.optString("title", ""),
                agent = it.optString("agent", ""),
                agentName = it.optString("agentName", it.optString("agent", "")),
                agentsUsed = it.optJSONArray("agentsUsed").toStringList().ifEmpty {
                    listOfNotNull(it.optString("agent").takeIf(String::isNotBlank))
                },
                workspace = it.optString("workspace", ""),
                workspacePath = it.optString("workspacePath", ""),
                state = it.optString("state", "done"),
                updatedAt = it.optLong("updatedAt", 0L),
                awaitingGo = it.optBoolean("awaitingGo", false),
                openPlan = it.optBoolean("openPlan", false),
                workflowStage = it.optString("workflowStage").takeIf { s -> s.isNotBlank() && s != "null" },
                atWork = it.optJSONArray("atWork").toStringList(),
                resumeAt = it.optLong("resumeAt", 0L).takeIf { v -> v > 0L },
                activity = act,
                lastMessage = it.optString("lastMessage").takeIf { s -> s.isNotBlank() && s != "null" },
                pinned = it.optBoolean("pinned", false),
            )
        }.filter { it.id.isNotEmpty() }
    }

    fun parseSessionDetail(obj: JSONObject): SessionDetail {
        val isRoom = obj.optBoolean("isRoom", obj.optString("source") == "room")
        val participants = obj.optJSONArray("participants").mapObjects { p ->
            RoomParticipant(
                agent = p.optString("agent"),
                name = p.optString("name", p.optString("agent")),
                role = p.optString("role", "advisor"),
                model = p.optString("model").takeIf { it.isNotBlank() && it != "null" },
                effort = p.optString("effort").takeIf { it.isNotBlank() && it != "null" },
                active = p.optBoolean("active", true),
                working = p.optBoolean("working", false),
                turnState = p.optString("turnState", "idle"),
                turnStartedAt = p.optLong("turnStartedAt", 0L),
                limitResetsAt = p.optLong("limitResetsAt", 0L).takeIf { it > 0L },
                editing = p.optBoolean("editing", false),
                activity = extractActivity(p.opt("activity")),
                lastError = p.optString("lastError").takeIf { it.isNotBlank() && it != "null" },
            )
        }
        val wf = obj.optJSONObject("workflow")?.let { w ->
            RoomWorkflow(
                stage = w.optString("stage", ""),
                active = w.optBoolean("active", false),
                waitingReset = w.optBoolean("waitingReset", false),
                awaitingUser = w.optBoolean("awaitingUser", false),
                openPlan = w.optBoolean("openPlan", false),
                chosen = w.optString("chosen").takeIf { it.isNotBlank() && it != "null" },
                canContinue = w.optBoolean("canContinue", false),
                canReview = w.optBoolean("canReview", false),
                leadAgent = w.optString("leadAgent", ""),
                resumeAt = w.optLong("resumeAt", 0L).takeIf { it > 0L },
                resumeAgentName = w.optString("resumeAgentName").takeIf { it.isNotBlank() && it != "null" },
                waitingNames = w.optJSONArray("waitingNames").toStringList(),
                stepStartedAt = w.optLong("stepStartedAt", 0L),
            )
        }
        val items = obj.optJSONArray("items").mapObjects { it ->
            val ideas = it.optJSONArray("ideas").mapObjects { idea ->
                val agrees = if (idea.has("leadAgrees") && !idea.isNull("leadAgrees")) idea.optBoolean("leadAgrees") else null
                ImprovementIdea(
                    by = idea.optJSONArray("by").toStringList(),
                    text = idea.optString("text", ""),
                    leadAgrees = agrees,
                    leadSays = idea.optString("leadSays", ""),
                    taken = idea.optBoolean("taken", false),
                )
            }
            val images = it.optJSONArray("images").mapObjects { im ->
                ChatImageAttachment(
                    src = im.optString("src", "").trim(),
                    alt = im.optString("alt", ""),
                )
            }.filter { im -> im.src.isNotEmpty() }
            val countsObj = it.optJSONObject("counts")
            val activityCounts = countsObj?.let { c ->
                ActivityCounts(
                    commands = c.optInt("commands", 0),
                    reads = c.optInt("reads", 0),
                    edits = c.optInt("edits", 0),
                    searches = c.optInt("searches", 0),
                    stoppedTasks = c.optInt("stoppedTasks", 0),
                    agents = c.optInt("agents", 0),
                    other = c.optInt("other", 0),
                    failed = c.optInt("failed", 0),
                )
            }
            val activityFiles = it.optJSONArray("files").toStringList()
            val activitySteps = it.optJSONArray("steps").mapObjects { st ->
                ActivityStep(
                    kind = st.optString("kind", "other"),
                    name = st.optString("name", ""),
                    label = st.optString("label", st.optString("name", "")),
                    failed = st.optBoolean("failed", false),
                    running = st.optBoolean("running", false),
                )
            }
            val resolvedId = it.optString("id")
                .ifBlank { it.optString("itemId") }
                .ifBlank { "${it.optLong("at")}_${it.optString("type")}" }
            ChatItem(
                id = resolvedId,
                type = it.optString("type", "message"),
                role = it.optString("role", "assistant"),
                agent = it.optString("agent").takeIf { s -> s.isNotBlank() && s != "null" },
                agentName = it.optString("agentName").takeIf { s -> s.isNotBlank() && s != "null" },
                sessionId = it.optString("sessionId").takeIf { s -> s.isNotBlank() && s != "null" },
                model = it.optString("model").takeIf { s -> s.isNotBlank() && s != "null" },
                effort = it.optString("effort").takeIf { s -> s.isNotBlank() && s != "null" },
                stage = it.optString("stage").takeIf { s -> s.isNotBlank() && s != "null" },
                text = it.optString("text", ""),
                at = it.optLong("at", 0L),
                isPlan = it.optBoolean("plan", false),
                planVerdict = it.optString("planVerdict").takeIf { s -> s.isNotBlank() && s != "null" },
                verdict = it.optString("verdict").takeIf { s -> s.isNotBlank() && s != "null" },
                isVote = it.optBoolean("vote", false),
                ideas = ideas,
                hiddenCount = it.optInt("hiddenCount", 0),
                images = images,
                idle = it.optBoolean("idle", false),
                running = it.optBoolean("running", false),
                activityCounts = activityCounts,
                activityFiles = activityFiles,
                activitySteps = activitySteps,
            )
        }
        val queued = obj.optJSONArray("queuedMessages").mapObjects { q ->
            QueuedMessage(
                id = q.optString("messageId", q.optString("id")),
                text = q.optString("text", ""),
            )
        }.filter { it.id.isNotEmpty() }

        val ctxPct = obj.optJSONObject("contextUsage")?.let { c ->
            if (c.has("percentage") && !c.isNull("percentage")) c.optDouble("percentage", -1.0).toInt().takeIf { it >= 0 } else null
        }

        return SessionDetail(
            id = obj.optString("id"),
            sessionId = obj.optString("sessionId").takeIf { it.isNotBlank() && it != "null" },
            source = obj.optString("source", if (isRoom) "room" else "orca"),
            isRoom = isRoom,
            live = obj.optBoolean("live", true),
            readOnly = obj.optBoolean("readOnly", false),
            directCodex = obj.optBoolean("directCodex", obj.optString("source") == "codex"),
            title = obj.optString("title", ""),
            agent = obj.optString("agent").takeIf { it.isNotBlank() && it != "null" },
            agentName = obj.optString("agentName").takeIf { it.isNotBlank() && it != "null" },
            model = obj.optString("model").takeIf { it.isNotBlank() && it != "null" },
            effort = obj.optString("effort").takeIf { it.isNotBlank() && it != "null" },
            workspace = obj.optString("workspace", ""),
            workspacePath = obj.optString("workspacePath", ""),
            state = obj.optString("state", "done"),
            working = obj.optBoolean("working", false),
            contextPercent = ctxPct,
            activity = extractActivity(obj.opt("activity")),
            limitResetsAt = obj.optLong("limitResetsAt", 0L).takeIf { it > 0L },
            roomMode = obj.optString("roomMode").takeIf { it.isNotBlank() && it != "null" },
            autoExecute = obj.optBoolean("autoExecute", false),
            chainEnabled = obj.optBoolean("chainEnabled", false),
            leaderChain = obj.optJSONArray("leaderChain").toStringList(),
            workflow = wf,
            participants = participants,
            items = items,
            pendingPrompts = obj.optJSONArray("pendingPrompts").mapObjects(::parsePrompt),
            queuedMessages = queued,
            autoContinue = obj.optJSONObject("autoContinue")?.let(::parseAutoContinue),
            handoffPrompt = obj.optString("handoffPrompt").takeIf { it.isNotBlank() && it != "null" },
        )
    }

    fun parseAgentModels(obj: JSONObject): AgentModelsCatalog {
        val models = obj.optJSONArray("models").mapObjects { m ->
            val efforts = m.optJSONArray("efforts").mapObjects { e ->
                EffortOption(e.optString("value"), e.optString("label", e.optString("value")))
            }.filter { it.value.isNotEmpty() }
            ModelOption(
                id = m.optString("id"),
                label = m.optString("label", m.optString("id")),
                isDefault = m.optBoolean("isDefault", false),
                efforts = efforts,
            )
        }.filter { it.id.isNotEmpty() }
        return AgentModelsCatalog(
            models = models,
            fixedModel = obj.optBoolean("fixedModel", false),
            error = obj.optString("error").takeIf { it.isNotBlank() && it != "null" },
        )
    }

    fun parseFolderListing(obj: JSONObject): FolderListing = FolderListing(
        current = obj.optString("current", ""),
        parent = obj.optString("parent").takeIf { it.isNotBlank() && it != "null" },
        home = obj.optString("home", ""),
        recent = obj.optJSONArray("recent").toStringList(),
        drives = obj.optJSONArray("drives").toStringList(),
        folders = obj.optJSONArray("folders").mapObjects { f ->
            FolderEntry(f.optString("name"), f.optString("path"))
        }.filter { it.path.isNotEmpty() },
    )

    fun parseWorkspaceCatalog(obj: JSONObject): WorkspaceCatalog {
        val sources = obj.optJSONArray("sources").mapObjects { s ->
            WorkspaceSourceCount(
                id = s.optString("id"),
                count = s.optInt("count", 0),
            )
        }.filter { it.id.isNotEmpty() }

        val items = obj.optJSONArray("items").mapObjects { it ->
            val stMap = mutableMapOf<String, Long>()
            it.optJSONObject("sourceTimes")?.let { st ->
                val keys = st.keys()
                while (keys.hasNext()) {
                    val k = keys.next()
                    stMap[k] = st.optLong(k, 0L)
                }
            }
            val rank = if (it.has("appRank") && !it.isNull("appRank")) it.optInt("appRank", -1).takeIf { r -> r >= 0 } else null
            WorkspaceProjectItem(
                path = it.optString("path", ""),
                name = it.optString("name", ""),
                parent = it.optString("parent", ""),
                sources = it.optJSONArray("sources").toStringList(),
                sourceTimes = stMap,
                lastUsedAt = it.optLong("lastUsedAt", 0L),
                appRank = rank,
            )
        }.filter { it.path.isNotEmpty() }

        val hidden = obj.optJSONArray("hidden").mapObjects { h ->
            HiddenWorkspaceItem(
                path = h.optString("path", ""),
                name = h.optString("name", ""),
                parent = h.optString("parent", ""),
            )
        }.filter { it.path.isNotEmpty() }

        return WorkspaceCatalog(
            current = obj.optString("current", ""),
            home = obj.optString("home", ""),
            sourceMode = obj.optString("sourceMode", "all").ifBlank { "all" },
            sourceAgents = obj.optJSONArray("sourceAgents").toStringList(),
            sources = sources,
            items = items,
            hidden = hidden,
        )
    }

    fun parseUploadedAttachment(obj: JSONObject): UploadedAttachment = UploadedAttachment(
        path = obj.optString("path", ""),
        name = obj.optString("name", "attachment"),
        isImage = obj.optBoolean("isImage", false),
        sizeBytes = obj.optLong("sizeBytes", 0L),
    )

    fun parseSessionFiles(obj: JSONObject): SessionFilesResult = SessionFilesResult(
        workspacePath = obj.optString("workspacePath", ""),
        isGitRepo = obj.optBoolean("isGitRepo", false),
        files = obj.optJSONArray("files").mapObjects { f ->
            SessionFileEntry(
                path = f.optString("path", ""),
                relativePath = f.optString("relativePath", f.optString("name", "")),
                name = f.optString("name", ""),
                status = f.optString("status", "modified"),
                added = f.optInt("added", 0),
                removed = f.optInt("removed", 0),
                isImage = f.optBoolean("isImage", false),
                sizeBytes = f.optLong("sizeBytes", 0L),
            )
        }.filter { it.path.isNotEmpty() || it.relativePath.isNotEmpty() },
    )

    fun parseSessionFilePreview(obj: JSONObject): SessionFilePreview = SessionFilePreview(
        isImage = obj.optBoolean("isImage", false),
        isBinary = obj.optBoolean("isBinary", false),
        name = obj.optString("name", ""),
        relativePath = obj.optString("relativePath", ""),
        path = obj.optString("path", ""),
        diff = obj.optString("diff").takeIf { it.isNotBlank() && it != "null" },
        content = obj.optString("content", ""),
        dataUrl = obj.optString("dataUrl").takeIf { it.isNotBlank() && it != "null" },
        truncated = obj.optBoolean("truncated", false),
    )

    private fun parseLimitWindow(label: String, obj: JSONObject?): LimitWindow? {
        if (obj == null) return null
        val used = if (obj.has("usedPercent") && !obj.isNull("usedPercent")) obj.optDouble("usedPercent", -1.0).toInt().takeIf { it >= 0 } else null
        val resets = obj.optLong("resetsAt", 0L).takeIf { it > 0L }
        val mins = obj.optInt("windowMinutes", 0).takeIf { it > 0 }
        if (used == null && resets == null) return null
        return LimitWindow(label, used, resets, mins)
    }

    private fun parsePrompt(p: JSONObject): PendingPrompt {
        val options = p.optJSONArray("options").mapObjects { o ->
            val id = o.optString("optionId", o.optString("id"))
            val kind = o.optString("kind", "").lowercase()
            PromptOption(
                id = id,
                label = o.optString("label", o.optString("title", id)),
                description = o.optString("description").takeIf { it.isNotBlank() && it != "null" },
                isDanger = kind.contains("reject") || kind.contains("deny") || id.lowercase().contains("deny"),
            )
        }
        val questions = p.optJSONArray("questions").mapObjects { q ->
            val qOpts = q.optJSONArray("options").mapObjects { o ->
                val lbl = o.optString("label", o.optString("value"))
                PromptOption(
                    id = o.optString("value", o.optString("id", lbl)),
                    label = lbl,
                    description = o.optString("description").takeIf { it.isNotBlank() && it != "null" },
                )
            }
            AgentQuestionItem(
                id = q.optString("id", q.optString("header", q.optString("question"))),
                header = q.optString("header", ""),
                question = q.optString("question", q.optString("prompt", "")),
                multiSelect = q.optBoolean("multiSelect", false),
                options = qOpts,
            )
        }
        return PendingPrompt(
            id = p.optString("id", "orca:${p.optString("sessionId")}"),
            sessionId = p.optString("sessionId"),
            sessionTitle = p.optString("sessionTitle", ""),
            itemId = p.optString("itemId"),
            revision = p.optLong("revision", 0L),
            kind = p.optString("kind", "approval"),
            agent = p.optString("agent", ""),
            agentName = p.optString("agentName", p.optString("agent", "Agent")),
            title = p.optString("title", ""),
            body = p.optString("body", p.optString("description", "")),
            command = p.optString("command").takeIf { it.isNotBlank() && it != "null" },
            options = options,
            questions = questions,
        )
    }

    private fun parseAutoContinue(obj: JSONObject): AutoContinueRule = AutoContinueRule(
        sessionId = obj.optString("sessionId", ""),
        enabled = obj.optBoolean("enabled", false),
        mode = obj.optString("mode", "smart"),
        backupAgent = obj.optString("backupAgent").takeIf { it.isNotBlank() && it != "null" },
        backupModel = obj.optString("backupModel").takeIf { it.isNotBlank() && it != "null" },
        backupEffort = obj.optString("backupEffort").takeIf { it.isNotBlank() && it != "null" },
        prompt = obj.optString("prompt", ""),
        keepAwake = obj.optBoolean("keepAwake", true),
        maxRounds = obj.optInt("maxRounds", 3),
        status = obj.optString("status", "armed"),
        resumeAt = obj.optLong("resumeAt", 0L).takeIf { it > 0L },
    )

    private fun extractActivity(raw: Any?): String? = when (raw) {
        is String -> raw.takeIf { it.isNotBlank() && it != "null" }
        is JSONObject -> raw.optString("detail").ifBlank { raw.optString("label") }.ifBlank { raw.optString("tool") }
            .takeIf { it.isNotBlank() && it != "null" }
        else -> null
    }

    private inline fun <T> JSONArray?.mapObjects(transform: (JSONObject) -> T): List<T> {
        if (this == null) return emptyList()
        return buildList(length()) {
            for (i in 0 until length()) {
                optJSONObject(i)?.let { add(transform(it)) }
            }
        }
    }

    private fun JSONArray?.toStringList(): List<String> {
        if (this == null) return emptyList()
        return buildList(length()) {
            for (i in 0 until length()) {
                val s = optString(i, "").trim()
                if (s.isNotEmpty() && s != "null") add(s)
            }
        }
    }
}
