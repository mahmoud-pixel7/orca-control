package com.mahmoud.orcacontrol.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import androidx.core.app.NotificationCompat
import com.mahmoud.orcacontrol.MainActivity
import com.mahmoud.orcacontrol.OrcaApplication
import com.mahmoud.orcacontrol.R
import com.mahmoud.orcacontrol.core.model.SessionSummary
import com.mahmoud.orcacontrol.data.remote.RemoteUnauthorizedException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/**
 * Lightweight background monitor that watches Orca Control on PC and fires real Android
 * notifications when an agent requests approval, finishes a task, hits a limit, or a plan is ready.
 */
class OrcaMonitorService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var pollJob: Job? = null
    private val seenPrompts = mutableSetOf<String>()
    private val seenPlans = mutableSetOf<String>()
    private var prevWorking = mapOf<String, SessionSummary>()

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        ensureChannels(this)
        isRunning = true
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopSelf()
            return START_NOT_STICKY
        }
        val initial = buildOngoingNotification(getString(R.string.notif_monitor_idle))
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(ONGOING_ID, initial, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(ONGOING_ID, initial)
        }
        if (pollJob == null) {
            pollJob = scope.launch { monitorLoop() }
        }
        return START_STICKY
    }

    override fun onDestroy() {
        isRunning = false
        pollJob?.cancel()
        scope.cancel()
        super.onDestroy()
    }

    private suspend fun monitorLoop() {
        val app = application as OrcaApplication
        val nm = getSystemService(NotificationManager::class.java)
        var backoffMs = 8_000L
        while (scope.isActive) {
            try {
                val prefs = app.prefsRepo.preferences.first()
                val token = app.prefsRepo.loadToken()
                if (!prefs.backgroundMonitorEnabled || token.isNullOrBlank() || prefs.pcHosts.isEmpty()) {
                    stopSelf()
                    return
                }
                val state = app.remote.getAppState(prefs.pcHosts, prefs.lastWorkingHost, prefs.pcPort, token, false)
                val sessions = app.remote.getSessions(prefs.pcHosts, prefs.lastWorkingHost, prefs.pcPort, token, false)
                backoffMs = 8_000L

                val workingNow = sessions.filter { it.live && (it.state == "working" || it.state == "waiting") }
                val summaryText = if (workingNow.isNotEmpty()) {
                    getString(R.string.notif_monitor_working, workingNow.size)
                } else {
                    getString(R.string.notif_monitor_idle)
                }
                nm.notify(ONGOING_ID, buildOngoingNotification(summaryText))

                if (prefs.notificationsEnabled && !app.isForeground) {
                    // 1. Approval / Question prompts
                    val activePromptKeys = mutableSetOf<String>()
                    state.pendingPrompts.forEach { p ->
                        val key = "${p.sessionId}:${p.itemId}"
                        activePromptKeys += key
                        if (seenPrompts.add(key)) {
                            fireAlert(
                                nm,
                                key.hashCode(),
                                getString(R.string.notif_agent_waiting, p.agentName),
                                p.title.ifBlank { p.sessionTitle },
                                p.id,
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
                            fireAlert(nm, key.hashCode(), getString(R.string.notif_plan_ready), s.title, s.id)
                        }
                    }
                    seenPlans.retainAll(activePlanKeys)

                    // 3. Previously working chats that just finished or hit an error/limit
                    val byId = sessions.associateBy { it.id }
                    prevWorking.forEach { (id, old) ->
                        val now = byId[id] ?: return@forEach
                        if (now.state != "working" && now.state != "waiting" && now.state != "waiting_reset") {
                            val title = if (now.state == "error" || now.state == "limit") {
                                getString(R.string.notif_agent_issue, old.agentName.ifBlank { old.title })
                            } else {
                                getString(R.string.notif_agent_done, old.agentName.ifBlank { old.title })
                            }
                            fireAlert(nm, ("done:$id:${now.updatedAt}").hashCode(), title, now.title, id)
                        }
                    }
                }
                prevWorking = workingNow.associateBy { it.id }
            } catch (_: RemoteUnauthorizedException) {
                stopSelf()
                return
            } catch (_: Exception) {
                nm.notify(ONGOING_ID, buildOngoingNotification(getString(R.string.notif_monitor_offline)))
                backoffMs = (backoffMs * 2).coerceAtMost(30_000L)
            }
            delay(backoffMs)
        }
    }

    private fun buildOngoingNotification(text: String): Notification {
        val openIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val pi = PendingIntent.getActivity(this, 0, openIntent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        return NotificationCompat.Builder(this, CHANNEL_MONITOR)
            .setSmallIcon(R.drawable.ic_stat_orca)
            .setContentTitle(getString(R.string.notif_monitor_title))
            .setContentText(text)
            .setOngoing(true)
            .setSilent(true)
            .setContentIntent(pi)
            .build()
    }

    private fun fireAlert(nm: NotificationManager, id: Int, title: String, body: String, chatId: String) {
        val intent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
            putExtra(EXTRA_CHAT_ID, chatId)
        }
        val pi = PendingIntent.getActivity(this, id, intent, PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT)
        val notif = NotificationCompat.Builder(this, CHANNEL_ALERTS)
            .setSmallIcon(R.drawable.ic_stat_orca)
            .setContentTitle(title)
            .setContentText(body)
            .setPriority(NotificationCompat.PRIORITY_HIGH)
            .setAutoCancel(true)
            .setContentIntent(pi)
            .build()
        nm.notify(id, notif)
    }

    companion object {
        const val CHANNEL_MONITOR = "orca_monitor"
        const val CHANNEL_ALERTS = "orca_alerts"
        const val EXTRA_CHAT_ID = "open_chat_id"
        private const val ONGOING_ID = 1001
        private const val ACTION_STOP = "com.mahmoud.orcacontrol.STOP_MONITOR"

        @Volatile var isRunning: Boolean = false
            private set

        fun ensureChannels(context: Context) {
            val nm = context.getSystemService(NotificationManager::class.java)
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_MONITOR, context.getString(R.string.notif_channel_monitor), NotificationManager.IMPORTANCE_LOW).apply {
                    setShowBadge(false)
                },
            )
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_ALERTS, context.getString(R.string.notif_channel_alerts), NotificationManager.IMPORTANCE_HIGH),
            )
        }

        fun start(context: Context) {
            ensureChannels(context)
            val intent = Intent(context, OrcaMonitorService::class.java)
            runCatching { context.startForegroundService(intent) }
        }

        fun stop(context: Context) {
            runCatching { context.stopService(Intent(context, OrcaMonitorService::class.java)) }
        }
    }
}
