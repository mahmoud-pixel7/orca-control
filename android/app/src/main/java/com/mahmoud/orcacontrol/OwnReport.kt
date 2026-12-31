package com.mahmoud.orcacontrol

import android.content.Context
import com.mahmoud.orcacontrol.core.reporting.DiagnosticReportExporter
import com.mahmoud.orcacontrol.ui.reportConfig
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import java.io.ByteArrayOutputStream

/** What this app itself adds to its diagnosis: the same report as its own diagnosis page. */
internal fun ownReport(context: Context): Pair<String, ByteArray> {
    val app = context as OrcaApplication
    val preferences = runBlocking { app.prefsRepo.preferences.first() }
    val report = ByteArrayOutputStream()
    DiagnosticReportExporter.export(app.reports, report, reportConfig(preferences))
    return "report.zip" to report.toByteArray()
}
