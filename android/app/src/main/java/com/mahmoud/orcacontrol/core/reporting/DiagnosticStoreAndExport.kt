package com.mahmoud.orcacontrol.core.reporting

import java.io.BufferedOutputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileOutputStream
import java.io.OutputStream
import java.io.RandomAccessFile
import java.security.MessageDigest
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.UUID
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.FutureTask
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class EmptyDiagnosticReportException : IllegalStateException("No diagnostic events in the selected range")
class OversizedDiagnosticReportException : IllegalArgumentException("report_size")

data class DiagnosticReportSegment(val name: String, val bytes: ByteArray)

data class DiagnosticReportSnapshot(
    val segments: List<DiagnosticReportSegment>,
    val reportStart: Long?,
    val reportEnd: Long?,
    val eventCount: Long,
    val occurrenceCount: Long,
    val droppedEventCount: Long,
)

/** Persistent rotating JSONL event store (max 30 days, 16 MiB) with non-blocking producer queue. */
class DiagnosticReportStore(
    private val dir: File,
    val appVersion: String,
    val appVersionCode: Int,
    val androidRelease: String,
    val sdkInt: Int,
    val manufacturer: String,
    val model: String,
    val runId: String = UUID.randomUUID().toString(),
    private val clock: () -> Long = System::currentTimeMillis,
    synchronousForTests: Boolean = false,
) {
    private val ioLock = Any()
    private val nextSequence = AtomicLong()
    private val droppedEvents = AtomicLong()
    private var currentIndex = 0
    @Volatile private var closed = false
    private val executor = if (synchronousForTests) null else ThreadPoolExecutor(
        1, 1, 0L, TimeUnit.MILLISECONDS, ArrayBlockingQueue(256),
        { r -> Thread(r, "orca-diag-writer").apply { isDaemon = true } },
        ThreadPoolExecutor.AbortPolicy(),
    )

    init {
        submit {
            dir.mkdirs()
            currentIndex = existingSegments().maxOfOrNull { segmentIndex(it) ?: 0 } ?: 0
            enforceRetentionSync()
        }
    }

    fun report(type: String, fields: Map<String, String> = emptyMap(), correlationId: String? = null) {
        if (closed) return
        val seq = nextSequence.incrementAndGet()
        val now = clock()
        val event = ReportEvent(
            type = type.take(128),
            timestamp = now,
            runId = runId,
            appVersion = appVersion,
            appVersionCode = appVersionCode,
            androidRelease = androidRelease,
            sdkInt = sdkInt,
            manufacturer = manufacturer,
            model = model,
            fields = ReportEvent.sanitize(fields),
            eventId = "$runId:$seq",
            sequence = seq,
            monotonicNanos = System.nanoTime(),
            correlationId = correlationId?.take(256),
        )
        submit { writeEventSync(event) }
    }

    fun snapshot(timeoutMs: Long = 10_000L): DiagnosticReportSnapshot {
        val block = {
            enforceRetentionSync()
            val segments = existingSegments().map { DiagnosticReportSegment(it.name, it.readBytes()) }
            var start: Long? = null
            var end: Long? = null
            var count = 0L
            var occurrences = 0L
            for (seg in segments) {
                seg.bytes.toString(Charsets.UTF_8).lineSequence().filter(String::isNotBlank).forEach { line ->
                    count++
                    occurrences += ReportEvent.extractOccurrenceCount(line)
                    ReportEvent.extractTimestamp(line)?.let { start = minOf(start ?: it, it) }
                    ReportEvent.extractLastTimestamp(line)?.let { end = maxOf(end ?: it, it) }
                }
            }
            DiagnosticReportSnapshot(segments, start, end, count, occurrences, droppedEvents.get())
        }
        if (executor == null) return synchronized(ioLock) { block() }
        val task = FutureTask { synchronized(ioLock) { block() } }
        try {
            executor.execute(task)
        } catch (_: RejectedExecutionException) {
            check(executor.queue.offer(task, timeoutMs, TimeUnit.MILLISECONDS))
        }
        return task.get(timeoutMs, TimeUnit.MILLISECONDS)
    }

    private fun submit(block: () -> Unit) {
        val r = Runnable {
            synchronized(ioLock) {
                try { block() } catch (_: Exception) { droppedEvents.incrementAndGet() }
            }
        }
        if (executor == null) { r.run(); return }
        try { executor.execute(r) } catch (_: RejectedExecutionException) { droppedEvents.incrementAndGet() }
    }

    private fun writeEventSync(event: ReportEvent) {
        dir.mkdirs()
        val bytes = (event.toJsonLine() + "\n").toByteArray(Charsets.UTF_8)
        var target = File(dir, "report-%05d.jsonl".format(Locale.US, currentIndex))
        if (target.exists() && target.length() + bytes.size > SEGMENT_MAX_BYTES) {
            target = File(dir, "report-%05d.jsonl".format(Locale.US, ++currentIndex))
        }
        target.appendBytes(bytes)
        enforceRetentionSync()
    }

    private fun existingSegments(): List<File> =
        dir.listFiles { f -> f.isFile && SEGMENT_PATTERN.matches(f.name) }
            ?.sortedWith(compareBy<File> { segmentIndex(it) ?: Int.MAX_VALUE }.thenBy { it.name })
            ?: emptyList()

    private fun enforceRetentionSync() {
        dir.mkdirs()
        val cutoff = clock() - MAX_AGE_MS
        for (file in existingSegments()) {
            runCatching {
                val lines = file.readLines(Charsets.UTF_8)
                val valid = lines.filter { (ReportEvent.extractTimestamp(it) ?: Long.MAX_VALUE) >= cutoff }
                when {
                    valid.isEmpty() -> file.delete()
                    valid.size < lines.size -> file.writeText(valid.joinToString("\n", postfix = "\n"), Charsets.UTF_8)
                }
            }
        }
        var total = existingSegments().sumOf { it.length() }
        for (file in existingSegments()) {
            if (total > TOTAL_MAX_BYTES) {
                val sz = file.length()
                if (file.delete()) total -= sz
            }
        }
    }

    companion object {
        const val DIRECTORY_NAME = "diagnostic_reports"
        const val SEGMENT_MAX_BYTES = 1L * 1024L * 1024L
        const val TOTAL_MAX_BYTES = 16L * 1024L * 1024L
        const val MAX_AGE_MS = 30L * 24L * 60L * 60L * 1000L
        private val SEGMENT_PATTERN = Regex("report-\\p{Nd}+\\.jsonl")
        private fun segmentIndex(f: File): Int? =
            Regex("report-(\\p{Nd}+)\\.jsonl").matchEntire(f.name)?.groupValues?.get(1)?.toIntOrNull()
    }
}

data class DiagnosticReportPackage(
    val id: String,
    val directory: File,
    val version: String,
    val createdAt: Long,
) {
    val manifestFile: File get() = File(directory, "manifest.json")
    val eventsFile: File get() = File(directory, "events.jsonl")
    val zipFile: File get() = File(directory, "report.zip")
    val files: List<File> get() = listOf(manifestFile, eventsFile, zipFile)

    companion object {
        const val SCHEMA_VERSION = "diagnostics-report-v1"
        const val PROJECT_ID = "orca-control"
        const val MAX_PACKAGE_BYTES = 40L * 1024 * 1024

        fun create(
            store: DiagnosticReportStore,
            directory: File,
            config: Map<String, String> = emptyMap(),
            timeRange: DiagnosticTimeRange = DiagnosticTimeRange.ALL_AVAILABLE,
            now: Long = System.currentTimeMillis(),
            reportId: String = UUID.randomUUID().toString(),
        ): DiagnosticReportPackage {
            val prepared = DiagnosticReportExporter.prepare(store, config, timeRange, now, reportId)
            if (prepared.snapshot.eventCount == 0L) throw EmptyDiagnosticReportException()
            check(directory.isDirectory || directory.mkdirs())
            val pkg = DiagnosticReportPackage(reportId, directory, store.appVersion, now)
            writeSynced(pkg.manifestFile, prepared.manifest.toByteArray(Charsets.UTF_8))
            writeSynced(pkg.eventsFile, prepared.events)
            FileOutputStream(pkg.zipFile).use { DiagnosticReportExporter.writeArchive(it, prepared) }
            RandomAccessFile(pkg.zipFile, "rw").use { it.fd.sync() }
            if (pkg.files.sumOf { it.length() } > MAX_PACKAGE_BYTES) throw OversizedDiagnosticReportException()
            return pkg
        }

        private fun writeSynced(file: File, bytes: ByteArray) {
            FileOutputStream(file).use { it.write(bytes); it.fd.sync() }
        }

        fun sha256(bytes: ByteArray): String =
            MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }
    }
}

object DiagnosticReportExporter {
    fun exportFileName(now: Long = System.currentTimeMillis()): String {
        val stamp = SimpleDateFormat("yyyyMMdd-HHmm", Locale.US).format(Date(now))
        return "orca-control-report-$stamp.zip"
    }

    fun export(
        store: DiagnosticReportStore,
        output: OutputStream,
        config: Map<String, String>,
        exportTimestamp: Long = System.currentTimeMillis(),
        timeRange: DiagnosticTimeRange = DiagnosticTimeRange.ALL_AVAILABLE,
    ): DiagnosticReportSnapshot {
        val prepared = prepare(store, config, timeRange, exportTimestamp, UUID.randomUUID().toString())
        writeArchive(output, prepared)
        return prepared.snapshot
    }

    internal data class PreparedReport(
        val manifest: String,
        val events: ByteArray,
        val snapshot: DiagnosticReportSnapshot,
    )

    internal fun prepare(
        store: DiagnosticReportStore,
        config: Map<String, String>,
        timeRange: DiagnosticTimeRange,
        now: Long,
        reportId: String,
    ): PreparedReport {
        val retained = store.snapshot()
        data class Record(val json: String, val first: Long, val last: Long, val occurrences: Long)
        val available = mutableListOf<Record>()
        var invalid = 0L
        for (segment in retained.segments) {
            segment.bytes.toString(Charsets.UTF_8).lineSequence().filter(String::isNotBlank).forEach { line ->
                try {
                    val event = sanitizeObject(DiagnosticJson.parseObject(line))
                    val ts = event["timestamp"] as? Long ?: error("no ts")
                    val first = (event["firstTimestamp"] as? Long) ?: ts
                    val last = (event["lastTimestamp"] as? Long) ?: ts
                    val occ = (event["occurrenceCount"] as? Long) ?: 1L
                    available += Record(DiagnosticJson.encode(event), first, last, occ.coerceAtLeast(1))
                } catch (_: Exception) { invalid++ }
            }
        }
        val ordered = available.sortedBy { it.first }
        val start = timeRange.startTimestamp(now)
        var outside = 0L
        var boundary = 0L
        var boundaryOcc = 0L
        val selected = ordered.filter { r ->
            when {
                timeRange == DiagnosticTimeRange.ALL_AVAILABLE -> true
                r.last < start!! || r.first > now -> { outside++; false }
                r.first < start || r.last > now -> { boundary++; boundaryOcc += r.occurrences; false }
                else -> true
            }
        }
        val eventsBytes = selected.joinToString("\n", postfix = if (selected.isEmpty()) "" else "\n") { it.json }.toByteArray(Charsets.UTF_8)
        val segments = mutableListOf<DiagnosticReportSegment>()
        val buf = ByteArrayOutputStream()
        fun flush() {
            if (buf.size() == 0) return
            segments += DiagnosticReportSegment("report-%05d.jsonl".format(Locale.US, segments.size), buf.toByteArray())
            buf.reset()
        }
        selected.forEach { rec ->
            val line = (rec.json + "\n").toByteArray(Charsets.UTF_8)
            if (buf.size() > 0 && buf.size() + line.size > DiagnosticReportStore.SEGMENT_MAX_BYTES) flush()
            buf.write(line)
        }
        flush()

        val snapshot = DiagnosticReportSnapshot(
            segments,
            selected.minOfOrNull { it.first },
            selected.maxOfOrNull { it.last },
            selected.size.toLong(),
            selected.sumOf { it.occurrences },
            retained.droppedEventCount + invalid,
        )
        val payloadSha = DiagnosticReportPackage.sha256(eventsBytes)
        val manifest = linkedMapOf<String, Any?>(
            "schemaVersion" to DiagnosticReportPackage.SCHEMA_VERSION,
            "reportId" to reportId,
            "projectId" to DiagnosticReportPackage.PROJECT_ID,
            "sourceVersion" to store.appVersion,
            "createdAt" to now,
            "exportTimestamp" to now,
            "timestampUnit" to "unix-milliseconds-utc",
            "appVersion" to store.appVersion,
            "appVersionCode" to store.appVersionCode,
            "androidRelease" to store.androidRelease,
            "sdkInt" to store.sdkInt,
            "manufacturer" to store.manufacturer,
            "model" to store.model,
            "reportStart" to snapshot.reportStart,
            "reportEnd" to snapshot.reportEnd,
            "segmentCount" to snapshot.segments.size,
            "eventCount" to snapshot.eventCount,
            "occurrenceCount" to snapshot.occurrenceCount,
            "droppedEventCount" to snapshot.droppedEventCount,
            "droppedEventCountScope" to "current-collector-process-plus-invalid-export-records",
            "config" to ReportEvent.sanitize(config).toSortedMap(),
            "requestedRange" to linkedMapOf(
                "selection" to timeRange.name,
                "startTimestamp" to start,
                "endTimestamp" to if (timeRange == DiagnosticTimeRange.ALL_AVAILABLE) null else now,
            ),
            "actualCoverage" to linkedMapOf("earliestTimestamp" to snapshot.reportStart, "latestTimestamp" to snapshot.reportEnd),
            "availableHistory" to linkedMapOf(
                "earliestTimestamp" to ordered.minOfOrNull { it.first },
                "latestTimestamp" to ordered.maxOfOrNull { it.last },
                "eventCount" to ordered.size,
                "occurrenceCount" to ordered.sumOf { it.occurrences },
                "maxAgeMs" to DiagnosticReportStore.MAX_AGE_MS,
                "maxBytes" to DiagnosticReportStore.TOTAL_MAX_BYTES,
                "scope" to "locally-retained-records",
                "historicalCompleteness" to "unknown",
                "requestedStartBeforeAvailableHistory" to (start?.let { req -> ordered.firstOrNull()?.first?.let { req < it } } ?: false),
            ),
            "filtering" to linkedMapOf(
                "aggregateBoundaryPolicy" to "exclude-whole-record",
                "excludedOutsideRangeEventCount" to outside,
                "excludedBoundaryAggregateEventCount" to boundary,
                "excludedBoundaryAggregateOccurrenceCount" to boundaryOcc,
                "invalidEventCount" to invalid,
            ),
            "payloadSha256" to payloadSha,
            "files" to listOf(linkedMapOf("name" to "events.jsonl", "bytes" to eventsBytes.size, "sha256" to payloadSha)),
            "archive" to linkedMapOf(
                "name" to "report.zip",
                "format" to "zip",
                "entries" to listOf("manifest.json") + segments.map { it.name },
                "checksumReference" to "destination-receipt",
            ),
        )
        val manifestJson = manifest.entries.joinToString(",\n", "{\n", "\n}\n") {
            "  ${DiagnosticJson.encode(it.key)}: ${DiagnosticJson.encode(it.value)}"
        }
        return PreparedReport(manifestJson, eventsBytes, snapshot)
    }

    internal fun writeArchive(output: OutputStream, prepared: PreparedReport) {
        ZipOutputStream(BufferedOutputStream(output)).use { zip ->
            zip.putNextEntry(ZipEntry("manifest.json"))
            zip.write(prepared.manifest.toByteArray(Charsets.UTF_8))
            zip.closeEntry()
            for (seg in prepared.snapshot.segments) {
                zip.putNextEntry(ZipEntry(seg.name))
                zip.write(seg.bytes)
                zip.closeEntry()
            }
        }
    }

    private fun sanitizeObject(value: Map<String, Any?>): Map<String, Any?> = value.entries
        .filterNot { ReportEvent.isForbiddenKey(it.key) || (it.value is String && ReportEvent.isSensitiveValue(it.value as String)) }
        .associateTo(linkedMapOf()) { (k, v) -> k to sanitizeValue(v) }

    private fun sanitizeValue(value: Any?): Any? = when (value) {
        is Map<*, *> -> {
            @Suppress("UNCHECKED_CAST")
            sanitizeObject(value as Map<String, Any?>)
        }
        is List<*> -> value.filterNot { it is String && ReportEvent.isSensitiveValue(it) }.map(::sanitizeValue)
        else -> value
    }
}
