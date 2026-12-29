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
 * Short-lived background watcher that ONLY runs while the app is minimized AND at least one
 * agent is actively working on the PC. Automatically stops itself (clearing its notification)
 * as soon as all active work finishes, the user returns to the app, the user swipes the app away,
 * or the PC stays unreachable.
 */
class OrcaMonitorService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private var pollJob: Job? = null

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
        val app = application as? OrcaApplication
        if (app?.isForeground == true) {
            stopSelf()
            return START_NOT_STICKY
        }
        val activeCount = intent?.getIntExtra(EXTRA_ACTIVE_COUNT, 1)?.coerceAtLeast(1) ?: 1
        val initial = buildOngoingNotification(getString(R.string.notif_monitor_working, activeCount))
        if (Build.VERSION.SDK_INT >= 29) {
            startForeground(ONGOING_ID, initial, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC)
        } else {
            startForeground(ONGOING_ID, initial)
        }
        if (pollJob == null) {
            pollJob = scope.launch { monitorLoop() }
        }
        // START_NOT_STICKY ensures Android never resurrects a lingering notification at random times.
        return START_NOT_STICKY
    }

    override fun onTaskRemoved(rootIntent: Intent?) {
        // User swiped the app away from Recents — stop the active watcher cleanly.
        stopSelf()
        super.onTaskRemoved(rootIntent)
    }

    override fun onTimeout(startId: Int, fgsType: Int) {
        // Required on Android 15+ (SDK 35+) for dataSync foreground services to avoid OS crash.
        stopSelf()
    }

    override fun onDestroy() {
        isRunning = false
        pollJob?.cancel()
        scope.cancel()
        runCatching { stopForeground(STOP_FOREGROUND_REMOVE) }
        super.onDestroy()
    }

    private suspend fun monitorLoop() {
        val app = application as OrcaApplication
        val nm = getSystemService(NotificationManager::class.java)
        var backoffMs = 8_000L
        var consecutiveIdle = 0
        var consecutiveOffline = 0

        while (scope.isActive) {
            if (app.isForeground) {
                stopSelf()
                return
            }
            try {
                val prefs = app.prefsRepo.preferences.first()
                val token = app.prefsRepo.loadToken()
                if (!prefs.notificationsEnabled || !prefs.backgroundMonitorEnabled || token.isNullOrBlank() || prefs.pcHosts.isEmpty()) {
                    stopSelf()
                    return
                }
                val state = app.remote.getAppState(prefs.pcHosts, prefs.lastWorkingHost, prefs.pcPort, token, false)
                val sessions = app.remote.getSessions(prefs.pcHosts, prefs.lastWorkingHost, prefs.pcPort, token, false)
                backoffMs = 8_000L
                consecutiveOffline = 0

                val workingNow = OrcaAlertDispatcher.processAndNotify(
                    context = this,
                    state = state,
                    sessions = sessions,
                    allowAlerts = prefs.notificationsEnabled && !app.isForeground,
                )

                if (workingNow.isNotEmpty()) {
                    consecutiveIdle = 0
                    nm?.notify(
                        ONGOING_ID,
                        buildOngoingNotification(getString(R.string.notif_monitor_working, workingNow.size)),
                    )
                } else {
                    consecutiveIdle++
                    // Wait one brief grace cycle (15s) in case a multi-agent room launches its next round,
                    // then shut down automatically so no ongoing notification lingers when nothing is running.
                    if (consecutiveIdle >= 2) {
                        stopSelf()
                        return
                    }
                    nm?.notify(ONGOING_ID, buildOngoingNotification(getString(R.string.notif_monitor_idle)))
                    backoffMs = 15_000L
                }
            } catch (_: RemoteUnauthorizedException) {
                stopSelf()
                return
            } catch (_: Exception) {
                consecutiveOffline++
                if (consecutiveOffline >= 3) {
                    // PC is offline or unreachable — stop cleanly instead of holding a stuck notification forever.
                    stopSelf()
                    return
                }
                nm?.notify(ONGOING_ID, buildOngoingNotification(getString(R.string.notif_monitor_offline)))
                backoffMs = (backoffMs * 2).coerceAtMost(20_000L)
            }
            delay(backoffMs)
        }
    }

    private fun buildOngoingNotification(text: String): Notification {
        val openIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val pi = PendingIntent.getActivity(
            this,
            0,
            openIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stopIntent = Intent(this, OrcaMonitorService::class.java).apply { action = ACTION_STOP }
        val stopPi = PendingIntent.getService(
            this,
            1,
            stopIntent,
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        return NotificationCompat.Builder(this, CHANNEL_MONITOR)
            .setSmallIcon(R.drawable.ic_stat_orca)
            .setContentTitle(getString(R.string.notif_monitor_title))
            .setContentText(text)
            .setOngoing(true)
            .setSilent(true)
            .setContentIntent(pi)
            .addAction(0, getString(R.string.notif_monitor_stop), stopPi)
            .build()
    }

    companion object {
        const val CHANNEL_MONITOR = "orca_monitor"
        const val CHANNEL_ALERTS = "orca_alerts"
        const val EXTRA_CHAT_ID = "open_chat_id"
        private const val EXTRA_ACTIVE_COUNT = "active_count"
        private const val ONGOING_ID = 1001
        private const val ACTION_STOP = "com.mahmoud.orcacontrol.STOP_MONITOR"

        @Volatile var isRunning: Boolean = false
            private set

        fun ensureChannels(context: Context) {
            val nm = context.getSystemService(NotificationManager::class.java) ?: return
            nm.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_MONITOR,
                    context.getString(R.string.notif_channel_monitor),
                    NotificationManager.IMPORTANCE_LOW,
                ).apply {
                    setShowBadge(false)
                },
            )
            nm.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_ALERTS,
                    context.getString(R.string.notif_channel_alerts),
                    NotificationManager.IMPORTANCE_HIGH,
                ),
            )
        }

        fun startForActiveWork(context: Context, activeCount: Int) {
            if (activeCount <= 0) return
            ensureChannels(context)
            val intent = Intent(context, OrcaMonitorService::class.java).apply {
                putExtra(EXTRA_ACTIVE_COUNT, activeCount)
            }
            runCatching { context.startForegroundService(intent) }
        }

        fun stop(context: Context) {
            runCatching { context.stopService(Intent(context, OrcaMonitorService::class.java)) }
        }
    }
}
