package com.mahmoud.orcacontrol

import android.app.Application
import android.os.Build
import com.mahmoud.orcacontrol.core.reporting.DiagnosticCenter
import com.mahmoud.orcacontrol.core.reporting.DiagnosticReportStore
import com.mahmoud.orcacontrol.data.preferences.PreferencesRepository
import com.mahmoud.orcacontrol.data.remote.OrcaRemoteClient
import com.mahmoud.orcacontrol.service.OrcaMonitorService
import java.io.File

class OrcaApplication : Application() {
    lateinit var prefsRepo: PreferencesRepository
        private set
    lateinit var reports: DiagnosticReportStore
        private set
    lateinit var remote: OrcaRemoteClient
        private set

    @Volatile var isForeground: Boolean = false

    override fun onCreate() {
        super.onCreate()
        prefsRepo = PreferencesRepository(this)
        reports = DiagnosticReportStore(
            dir = File(noBackupFilesDir, DiagnosticReportStore.DIRECTORY_NAME),
            appVersion = BuildConfig.VERSION_NAME,
            appVersionCode = BuildConfig.VERSION_CODE,
            androidRelease = Build.VERSION.RELEASE.orEmpty(),
            sdkInt = Build.VERSION.SDK_INT,
            manufacturer = Build.MANUFACTURER.orEmpty(),
            model = Build.MODEL.orEmpty(),
        )
        remote = OrcaRemoteClient { type, fields -> reports.report(type, fields) }
        OrcaMonitorService.ensureChannels(this)
        DiagnosticCenter.initialize(this)
        reports.report("app_start")
    }
}
