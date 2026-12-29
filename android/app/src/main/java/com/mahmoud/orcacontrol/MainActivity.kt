package com.mahmoud.orcacontrol

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.appcompat.app.AppCompatActivity
import androidx.appcompat.app.AppCompatDelegate
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.core.os.LocaleListCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.mahmoud.orcacontrol.service.OrcaMonitorService
import com.mahmoud.orcacontrol.ui.MainViewModel
import com.mahmoud.orcacontrol.ui.OrcaApp
import com.mahmoud.orcacontrol.ui.screens.PermissionKind
import com.mahmoud.orcacontrol.ui.theme.OrcaTheme

class MainActivity : AppCompatActivity() {
    private val viewModel by viewModels<MainViewModel>()
    private var lastRequestedPerm: String = ""

    private val permissionLauncher = registerForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        viewModel.refreshPermissions()
        if (!granted && lastRequestedPerm.isNotEmpty() && !shouldShowRequestPermissionRationale(lastRequestedPerm)) {
            openAppInfo()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        handleIntent(intent)
        setContent {
            val prefs by viewModel.prefs.collectAsStateWithLifecycle()
            val loaded by viewModel.prefsLoaded.collectAsStateWithLifecycle()
            LaunchedEffect(loaded, prefs.language) {
                val tags = prefs.language.languageTags
                if (loaded && AppCompatDelegate.getApplicationLocales().toLanguageTags() != tags) {
                    AppCompatDelegate.setApplicationLocales(LocaleListCompat.forLanguageTags(tags))
                }
            }
            OrcaTheme(prefs.appearance) {
                OrcaApp(
                    viewModel = viewModel,
                    onRequestPermission = ::requestPermission,
                    onOpenAppInfo = ::openAppInfo,
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleIntent(intent)
    }

    override fun onStart() {
        super.onStart()
        (application as OrcaApplication).isForeground = true
        // Stop any temporary active-work status notification while the user is inside the app
        OrcaMonitorService.stop(this)
        viewModel.refreshPermissions()
        viewModel.refreshAll(force = false)
    }

    override fun onStop() {
        (application as OrcaApplication).isForeground = false
        viewModel.onAppBackgrounded()
        super.onStop()
    }

    private fun handleIntent(intent: Intent?) {
        val chatId = intent?.getStringExtra(OrcaMonitorService.EXTRA_CHAT_ID)
        if (!chatId.isNullOrBlank()) {
            intent.removeExtra(OrcaMonitorService.EXTRA_CHAT_ID)
            viewModel.queueOpenChat(chatId)
        }
    }

    private fun requestPermission(kind: PermissionKind) {
        when (kind) {
            PermissionKind.NOTIFICATIONS -> if (Build.VERSION.SDK_INT >= 33) {
                lastRequestedPerm = Manifest.permission.POST_NOTIFICATIONS
                permissionLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
            } else {
                openIntent(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName))
            }
            PermissionKind.CAMERA -> {
                lastRequestedPerm = Manifest.permission.CAMERA
                permissionLauncher.launch(Manifest.permission.CAMERA)
            }
            PermissionKind.MICROPHONE -> {
                lastRequestedPerm = Manifest.permission.RECORD_AUDIO
                permissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
            }
            PermissionKind.BATTERY -> requestBatteryExemption()
        }
    }

    @SuppressLint("BatteryLife")
    private fun requestBatteryExemption() {
        openIntent(
            Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, packageUri()),
            Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS),
        )
    }

    private fun openAppInfo() {
        openIntent(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, packageUri()))
    }

    private fun openIntent(vararg intents: Intent) {
        (intents.toList() + Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, packageUri()))
            .any { runCatching { startActivity(it) }.isSuccess }
    }

    private fun packageUri(): Uri = Uri.fromParts("package", packageName, null)
}
