package com.mahmoud.orcacontrol.service

import android.app.NotificationManager
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Handler
import android.os.Looper
import android.widget.Toast
import com.mahmoud.orcacontrol.OrcaApplication
import com.mahmoud.orcacontrol.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import org.json.JSONObject

/**
 * Handles one-tap Approve / Deny action buttons directly from Android approval notifications
 * without opening the full app UI.
 */
class ApprovalActionReceiver : BroadcastReceiver() {
    companion object {
        const val ACTION_APPROVAL_DECISION = "com.mahmoud.orcacontrol.ACTION_APPROVAL_DECISION"
        const val EXTRA_SESSION_ID = "extra_session_id"
        const val EXTRA_ITEM_ID = "extra_item_id"
        const val EXTRA_REVISION = "extra_revision"
        const val EXTRA_OPTION_ID = "extra_option_id"
        const val EXTRA_NOTIF_ID = "extra_notif_id"
        const val EXTRA_IS_APPROVE = "extra_is_approve"
    }

    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != ACTION_APPROVAL_DECISION) return
        val app = context.applicationContext as? OrcaApplication ?: return
        val sessionId = intent.getStringExtra(EXTRA_SESSION_ID).orEmpty().trim()
        val itemId = intent.getStringExtra(EXTRA_ITEM_ID).orEmpty().trim()
        val revision = intent.getLongExtra(EXTRA_REVISION, -1L)
        val optionId = intent.getStringExtra(EXTRA_OPTION_ID).orEmpty().trim()
        val notifId = intent.getIntExtra(EXTRA_NOTIF_ID, 0)
        val isApprove = intent.getBooleanExtra(EXTRA_IS_APPROVE, true)
        if (sessionId.isEmpty() || itemId.isEmpty() || revision < 0L || optionId.isEmpty()) return

        val pending = goAsync()
        CoroutineScope(Dispatchers.IO).launch {
            try {
                val prefs = app.prefsRepo.preferences.first()
                val token = app.prefsRepo.loadToken()
                if (token.isNullOrBlank() || prefs.pcHosts.isEmpty()) {
                    showMainToast(app, app.getString(R.string.notif_action_failed))
                    return@launch
                }
                val args = JSONObject()
                    .put("sessionId", sessionId)
                    .put("itemId", itemId)
                    .put("revision", revision)
                    .put("optionId", optionId)
                val outcome = runCatching {
                    app.remote.invokeRaw(
                        hosts = prefs.pcHosts,
                        preferredHost = prefs.lastWorkingHost,
                        port = prefs.pcPort,
                        token = token,
                        cmd = "respond_approval",
                        args = args,
                        timeoutMs = 12_000,
                    )
                }
                if (outcome.isSuccess) {
                    app.getSystemService(NotificationManager::class.java)?.cancel(notifId)
                    app.reports.report(
                        "notif_approval_sent",
                        mapOf("decision" to if (isApprove) "approve" else "deny"),
                    )
                    showMainToast(
                        app,
                        app.getString(if (isApprove) R.string.notif_approved_done else R.string.notif_denied_done),
                    )
                } else {
                    app.reports.report("notif_approval_failed", mapOf("decision" to if (isApprove) "approve" else "deny"))
                    showMainToast(app, app.getString(R.string.notif_action_failed))
                }
            } finally {
                pending.finish()
            }
        }
    }

    private fun showMainToast(context: Context, text: String) {
        Handler(Looper.getMainLooper()).post {
            Toast.makeText(context, text, Toast.LENGTH_SHORT).show()
        }
    }
}
