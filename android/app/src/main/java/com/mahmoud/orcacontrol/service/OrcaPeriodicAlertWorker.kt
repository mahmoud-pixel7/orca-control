package com.mahmoud.orcacontrol.service

import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.NetworkType
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import com.mahmoud.orcacontrol.MainActivity
import com.mahmoud.orcacontrol.OrcaApplication
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.AppStateSnapshot
import com.mahmoud.orcacontrol.core.model.SessionSummary
import com.mahmoud.orcacontrol.data.remote.RemoteUnauthorizedException
import kotlinx.coroutines.flow.first
import java.util.concurrent.TimeUnit

/**
 * Shared alert deduplication and notification dispatcher used by both the short-lived
 * active-work foreground watcher ([OrcaMonitorService]) and the silent periodic background
 * checker ([OrcaPeriodicAlertWorker]), ensuring zero duplicate alerts and zero sticky
 * notifications when idle.
 */
object OrcaAlertDispatcher {
    private const val PREFS_NAME = "orca_alert_tracker"
    private const val KEY_PROMPTS = "seen_prompts"
    private const val KEY_PLANS = "seen_plans"
    private const val KEY_DONE = "seen_done"
    private const val KEY_WORKING = "prev_working"
    private const val MAX_STORED_DONE = 80
    private const val WORK_NAME = "orca_periodic_alerts"

    @Synchronized
    fun processAndNotify(
        context: Context,
        state: AppStateSnapshot,
        sessions: List<SessionSummary>,
        allowAlerts: Boolean,
    ): List<SessionSummary> {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val seenPrompts = prefs.getStringSet(KEY_PROMPTS, emptySet()).orEmpty().toMutableSet()
        val seenPlans = prefs.getStringSet(KEY_PLANS, emptySet()).orEmpty().toMutableSet()
        val seenDone = prefs.getStringSet(KEY_DONE, emptySet()).orEmpty().toMutableSet()
        val prevWorkingRaw = prefs.getStringSet(KEY_WORKING, emptySet()).orEmpty()
        val prevWorking = prevWorkingRaw.mapNotNull { entry ->
            val sep = entry.indexOf('|')
            if (sep <= 0) null else entry.substring(0, sep) to entry.substring(sep + 1)
        }.toMap()

        val nm = context.getSystemService(NotificationManager::class.java)
        val workingNow = sessions.filter { it.live && isActiveWorkState(it.state) }

        if (allowAlerts && nm != null) {
            OrcaMonitorService.ensureChannels(context)

            // 1. Approval / Question prompts
            val activePromptKeys = mutableSetOf<String>()
            state.pendingPrompts.forEach { p ->
                val key = "${p.sessionId}:${p.itemId}"
                activePromptKeys += key
                if (seenPrompts.add(key)) {
                    val notifId = key.hashCode()
                    val actions = if (p.kind == "approval" && p.options.isNotEmpty()) {
                        buildApprovalActions(context, p, notifId)
                    } else {
                        emptyList()
                    }
                    fireAlert(
                        context = context,
                        nm = nm,
                        id = notifId,
                        title = context.getString(R.string.notif_agent_waiting, p.agentName),
                        body = p.title.ifBlank { p.sessionTitle },
                        chatId = p.id,
                        actions = actions,
                    )
                }
            }
            seenPrompts.retainAll(activePromptKeys)

            // 2. Plan ready for approval in rooms
            val activePlanKeys = mutableSetOf<String>()
            sessions.filter { it.live && it.awaitingGo }.forEach { s ->
                val key = "${s.id}:${s.updatedAt}"
                activePlanKeys += key
                if (seenPlans.add(key)) {
                    fireAlert(
                        context = context,
                        nm = nm,
                        id = key.hashCode(),
                        title = context.getString(R.string.notif_plan_ready),
                        body = s.title,
                        chatId = s.id,
                    )
                }
            }
            seenPlans.retainAll(activePlanKeys)

            // 3. Previously active chats that just finished or hit an error/limit
            val byId = sessions.associateBy { it.id }
            prevWorking.forEach { (id, label) ->
                val now = byId[id] ?: return@forEach
                if (!isActiveWorkState(now.state) && now.state != "waiting_reset") {
                    val doneKey = "done:$id:${now.updatedAt}"
                    if (seenDone.add(doneKey)) {
                        val title = if (now.state == "error" || now.state == "limit") {
                            context.getString(R.string.notif_agent_issue, label.ifBlank { now.title })
                        } else {
                            context.getString(R.string.notif_agent_done, label.ifBlank { now.title })
                        }
                        fireAlert(context, nm, doneKey.hashCode(), title, now.title, id)
                    }
                }
            }
        } else {
            // Keep tracking current prompts/plans so returning to background doesn't re-alert old ones
            seenPrompts.clear()
            state.pendingPrompts.forEach { seenPrompts += "${it.sessionId}:${it.itemId}" }
            seenPlans.clear()
            sessions.filter { it.live && it.awaitingGo }.forEach { seenPlans += "${it.id}:${it.updatedAt}" }
        }

        val nextWorking = workingNow.map { s ->
            val label = s.agentName.ifBlank { s.title }.replace("|", " ")
            "${s.id}|$label"
        }.toSet()
        val trimmedDone = if (seenDone.size > MAX_STORED_DONE) {
            seenDone.toList().takeLast(MAX_STORED_DONE).toSet()
        } else seenDone

        prefs.edit()
            .putStringSet(KEY_PROMPTS, seenPrompts)
            .putStringSet(KEY_PLANS, seenPlans)
            .putStringSet(KEY_DONE, trimmedDone)
            .putStringSet(KEY_WORKING, nextWorking)
            .apply()

        return workingNow
    }

    fun isActiveWorkState(state: String): Boolean =
        state == "working" || state == "waiting"

    fun hasActiveWork(sessions: List<SessionSummary>): Boolean =
        sessions.any { it.live && isActiveWorkState(it.state) }

    private fun buildApprovalActions(
        context: Context,
        prompt: com.mahmoud.orcacontrol.core.model.PendingPrompt,
        notifId: Int,
    ): List<NotificationCompat.Action> {
        val approveOpt = prompt.options.firstOrNull { !it.isDanger } ?: prompt.options.firstOrNull() ?: return emptyList()
        val denyOpt = prompt.options.firstOrNull { it.isDanger }
            ?: prompt.options.lastOrNull()?.takeIf { it.id != approveOpt.id }

        fun makeAction(optId: String, label: String, isApprove: Boolean, reqOffset: Int): NotificationCompat.Action {
            val intent = Intent(context, ApprovalActionReceiver::class.java).apply {
                action = ApprovalActionReceiver.ACTION_APPROVAL_DECISION
                putExtra(ApprovalActionReceiver.EXTRA_SESSION_ID, prompt.sessionId)
                putExtra(ApprovalActionReceiver.EXTRA_ITEM_ID, prompt.itemId)
                putExtra(ApprovalActionReceiver.EXTRA_REVISION, prompt.revision)
                putExtra(ApprovalActionReceiver.EXTRA_OPTION_ID, optId)
                putExtra(ApprovalActionReceiver.EXTRA_NOTIF_ID, notifId)
                putExtra(ApprovalActionReceiver.EXTRA_IS_APPROVE, isApprove)
            }
            val pi = PendingIntent.getBroadcast(
                context,
                notifId * 31 + reqOffset,
                intent,
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            return NotificationCompat.Action.Builder(0, label, pi).build()
        }

        return buildList {
            add(makeAction(approveOpt.id, context.getString(R.string.notif_approve), isApprove = true, reqOffset = 1))
            if (denyOpt != null) {
                add(makeAction(denyOpt.id, context.getString(R.string.notif_deny), isApprove = false, reqOffset = 2))
            }
        }
    }

    fun fireAlert(
        context: Context,
        nm: NotificationManager,
        id: Int,
        title: String,
        body: String,
        chatId: String,
        actions: List<NotificationCompat.Action> = emptyList(),
    ) {
        val intent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            putExtra(OrcaMonitorService.EXTRA_CHAT_ID, chatId)
        }
        val pi = PendingIntent.getActivity(
            context,
            id,
            intent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val builder = NotificationCompat.Builder(context, OrcaMonitorService.CHANNEL_ALERTS)
            .setSmallIcon(R.drawable.ic_stat_orca)
            .setContentTitle(title)
            .setContentText(body)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setAutoCancel(true)
            .setContentIntent(pi)
        actions.forEach { builder.addAction(it) }
        nm.notify(id, builder.build())
    }

    fun schedulePeriodic(context: Context) {
        val req = PeriodicWorkRequestBuilder<OrcaPeriodicAlertWorker>(15, TimeUnit.MINUTES)
            .setConstraints(
                Constraints.Builder()
                    .setRequiredNetworkType(NetworkType.CONNECTED)
                    .build(),
            )
            .build()
        WorkManager.getInstance(context.applicationContext)
            .enqueueUniquePeriodicWork(WORK_NAME, ExistingPeriodicWorkPolicy.KEEP, req)
    }

    fun cancelPeriodic(context: Context) {
        WorkManager.getInstance(context.applicationContext).cancelUniqueWork(WORK_NAME)
    }
}

/**
 * Silent periodic background check (zero persistent notification) that catches newly finished
 * tasks or pending approvals started from the PC while the phone app is closed.
 */
class OrcaPeriodicAlertWorker(
    context: Context,
    params: WorkerParameters,
) : CoroutineWorker(context, params) {
    companion object {
        private const val BACKOFF_PREFS = "orca_periodic_backoff"
        private const val KEY_OFFLINE_STREAK = "offline_streak"
        private const val KEY_NEXT_ALLOWED_MS = "next_allowed_ms"
    }

    override suspend fun doWork(): Result {
        val app = applicationContext as? OrcaApplication ?: return Result.success()
        if (app.isForeground || OrcaMonitorService.isRunning) return Result.success()
        val prefs = app.prefsRepo.preferences.first()
        val token = app.prefsRepo.loadToken()
        if (!prefs.notificationsEnabled || !prefs.backgroundMonitorEnabled || token.isNullOrBlank() || prefs.pcHosts.isEmpty()) {
            OrcaAlertDispatcher.cancelPeriodic(app)
            return Result.success()
        }
        val backoff = app.getSharedPreferences(BACKOFF_PREFS, Context.MODE_PRIVATE)
        val now = System.currentTimeMillis()
        if (now < backoff.getLong(KEY_NEXT_ALLOWED_MS, 0L)) {
            return Result.success()
        }
        return try {
            val state = app.remote.getAppState(prefs.pcHosts, prefs.lastWorkingHost, prefs.pcPort, token, false)
            val sessions = app.remote.getSessions(prefs.pcHosts, prefs.lastWorkingHost, prefs.pcPort, token, false)
            backoff.edit().putInt(KEY_OFFLINE_STREAK, 0).putLong(KEY_NEXT_ALLOWED_MS, 0L).apply()
            OrcaAlertDispatcher.processAndNotify(app, state, sessions, allowAlerts = !app.isForeground)
            Result.success()
        } catch (_: RemoteUnauthorizedException) {
            OrcaAlertDispatcher.cancelPeriodic(app)
            Result.success()
        } catch (_: Exception) {
            // PC is likely asleep/off — back off up to 60 minutes to save battery overnight.
            val streak = (backoff.getInt(KEY_OFFLINE_STREAK, 0) + 1).coerceAtMost(4)
            val waitMin = when (streak) {
                1 -> 15L
                2 -> 30L
                else -> 60L
            }
            backoff.edit()
                .putInt(KEY_OFFLINE_STREAK, streak)
                .putLong(KEY_NEXT_ALLOWED_MS, now + waitMin * 60_000L - 60_000L)
                .apply()
            Result.success()
        }
    }
}
