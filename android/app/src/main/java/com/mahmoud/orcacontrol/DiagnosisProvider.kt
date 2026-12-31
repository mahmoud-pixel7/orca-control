package com.mahmoud.orcacontrol

import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.database.Cursor
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import java.io.File
import java.io.FileNotFoundException
import java.security.MessageDigest
import java.util.Date
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/**
 * "Send diagnosis" in the owner's update center reads this app's problem report here. Nobody else can, and this app
 * never sends it by itself. It also keeps the last crashes, because Android does not keep their details.
 * The same file is in every app of the owner; what differs is in [ownReport].
 */
class DiagnosisProvider : ContentProvider() {
    /** Android calls this before the rest of the app starts, so a crash while starting is kept too. */
    override fun onCreate(): Boolean {
        val file = crashes(context ?: return false)
        val android = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, error ->
            runCatching {
                val before = if (file.isFile) file.readText().takeLast(LONGEST) else ""
                file.writeText("$before[${Date()}] ${thread.name}: ${error.stackTraceToString().take(LONGEST)}\n")
            }
            android?.uncaughtException(thread, error)
        }
        return true
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val app = requireNotNull(context).applicationContext
        if (mode != "r" || !isCenter(app)) throw SecurityException("Only the update center may read this")
        val file = File.createTempFile("diagnosis", null, app.cacheDir)
        try {
            // The app may have been started only for this, and is ready when its main thread is free.
            val ready = CountDownLatch(1)
            Handler(Looper.getMainLooper()).post(ready::countDown)
            ready.await(10, TimeUnit.SECONDS)
            ZipOutputStream(file.outputStream()).use { write(app, it) }
            return ParcelFileDescriptor.open(file, ParcelFileDescriptor.MODE_READ_ONLY)
        } catch (error: Exception) {
            throw FileNotFoundException(error.toString()) // the kind Android carries to the center
        } finally {
            file.delete() // what is open stays readable
        }
    }

    private fun write(app: Context, zip: ZipOutputStream) {
        fun add(name: String, data: ByteArray) {
            zip.putNextEntry(ZipEntry(name))
            zip.write(data)
            zip.closeEntry()
        }

        val exits = if (Build.VERSION.SDK_INT < 30) emptyList()
        else runCatching {
            app.getSystemService(ActivityManager::class.java).getHistoricalProcessExitReasons(null, 0, 20)
        }.getOrDefault(emptyList())
        val version = app.packageManager.getPackageInfo(app.packageName, 0)
        add("about.txt", buildString {
            appendLine("${app.packageName} ${version.versionName}")
            appendLine("${Build.MANUFACTURER} ${Build.MODEL}, Android ${Build.VERSION.RELEASE} (${Build.VERSION.SDK_INT})")
            appendLine("Written ${Date()}")
            exits.forEach { appendLine("Ended ${Date(it.timestamp)}: $it") }
        }.toByteArray())
        crashes(app).takeIf(File::isFile)?.let { add("crashes.txt", it.readBytes()) }
        if (Build.VERSION.SDK_INT >= 30) {
            val frozen = exits.firstOrNull { it.reason == ApplicationExitInfo.REASON_ANR }
            runCatching { frozen?.traceInputStream?.use { it.readBytes() } }.getOrNull()?.let { add("not-responding.txt", it) }
        }
        // Without the app's own part the rest is still worth sending.
        runCatching { ownReport(app) }.fold(
            onSuccess = { (name, data) -> add(name, data) },
            onFailure = { add("report-failed.txt", it.stackTraceToString().toByteArray()) },
        )
    }

    private fun isCenter(app: Context): Boolean {
        if (Build.VERSION.SDK_INT < 28 || callingPackage != CENTER) return false
        val center = runCatching { app.packageManager.getPackageInfo(CENTER, PackageManager.GET_SIGNING_CERTIFICATES) }.getOrNull()
        val seal = center?.signingInfo?.apkContentsSigners?.singleOrNull()?.toByteArray() ?: return false
        return MessageDigest.getInstance("SHA-256").digest(seal).joinToString("") { "%02x".format(it) } == SEAL
    }

    override fun getType(uri: Uri) = "application/zip"
    override fun query(uri: Uri, columns: Array<String>?, where: String?, values: Array<String>?, order: String?): Cursor? = null
    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun update(uri: Uri, values: ContentValues?, where: String?, arguments: Array<String>?) = 0
    override fun delete(uri: Uri, where: String?, arguments: Array<String>?) = 0

    private companion object {
        const val CENTER = "com.mahmoud.appcenter"
        const val SEAL = "cb41b976318c09ff2d2f8134291bae3fb377bdcf9adebd9e9637e1cab929191b"
        const val LONGEST = 32 * 1024

        fun crashes(context: Context) = File(context.filesDir, "crashes.txt")
    }
}
