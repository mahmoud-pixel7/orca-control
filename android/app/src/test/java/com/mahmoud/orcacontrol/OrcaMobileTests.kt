package com.mahmoud.orcacontrol

import com.mahmoud.orcacontrol.core.model.OrcaParsers
import com.mahmoud.orcacontrol.core.reporting.DiagnosticJson
import com.mahmoud.orcacontrol.core.reporting.DiagnosticReportPackage
import com.mahmoud.orcacontrol.core.reporting.DiagnosticReportStore
import com.mahmoud.orcacontrol.core.reporting.DiagnosticTimeRange
import com.mahmoud.orcacontrol.core.reporting.ReportEvent
import com.mahmoud.orcacontrol.data.remote.OrcaRemoteClient
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.nio.file.Files

class OrcaMobileTests {

    @Test
    fun pairingQrParsesValidPayloadAndRejectsGarbage() {
        val raw = """{"v":1,"p":38471,"c":"482913","h":["192.168.1.5","100.88.12.4"],"n":"Mahmoud"}"""
        val parsed = OrcaParsers.parsePairingQr(raw)
        assertNotNull(parsed)
        assertEquals(38471, parsed!!.port)
        assertEquals("482913", parsed.code)
        assertEquals(listOf("192.168.1.5", "100.88.12.4"), parsed.hosts)
        assertEquals("Mahmoud", parsed.pcName)

        assertNull(OrcaParsers.parsePairingQr("https://example.com"))
        assertNull(OrcaParsers.parsePairingQr("""{"v":1,"p":38471,"c":"12","h":["192.168.1.5"]}"""))
        assertNull(OrcaParsers.parsePairingQr("""{"v":2,"p":38471,"c":"123456","h":["192.168.1.5"]}"""))
    }

    @Test
    fun remoteClientAllowsOnlyLanTailscaleAndBlocksPublicIps() {
        val client = OrcaRemoteClient()
        assertTrue(client.isAllowedHost("192.168.1.25"))
        assertTrue(client.isAllowedHost("10.0.0.8"))
        assertTrue(client.isAllowedHost("172.20.1.3"))
        assertTrue(client.isAllowedHost("100.64.0.1"))
        assertTrue(client.isAllowedHost("100.127.255.250"))
        assertTrue(client.isAllowedHost("mahmoud.tail1234.ts.net"))
        assertTrue(client.isTailscaleIp("100.88.10.2"))
        assertFalse(client.isTailscaleIp("192.168.1.2"))

        assertFalse(client.isAllowedHost("8.8.8.8"))
        assertFalse(client.isAllowedHost("1.1.1.1"))
        assertFalse(client.isAllowedHost("100.128.0.1"))
        assertFalse(client.isAllowedHost("172.32.0.1"))
    }

    @Test
    fun diagnosticSanitizerStripsSecretsAndCreatesValidPackage() {
        val sanitized = ReportEvent.sanitize(
            mapOf(
                "route" to "tailscale",
                "status" to "200",
                "token" to "ghu_supersecretvalue12345",
                "prompt" to "private user prompt",
                "reason" to "Bearer abcdef123456",
                "contact" to "user@example.com",
            ),
        )
        assertEquals("tailscale", sanitized["route"])
        assertEquals("200", sanitized["status"])
        assertFalse(sanitized.containsKey("token"))
        assertFalse(sanitized.containsKey("prompt"))
        assertFalse(sanitized.containsKey("reason"))
        assertFalse(sanitized.containsKey("contact"))

        val tmp = Files.createTempDirectory("orca-diag-test").toFile()
        try {
            val store = DiagnosticReportStore(
                dir = tmp.resolve("logs"),
                appVersion = "1.1.0",
                appVersionCode = 110,
                androidRelease = "15",
                sdkInt = 35,
                manufacturer = "Google",
                model = "Pixel 7",
                synchronousForTests = true,
            )
            store.report("app_start")
            store.report("pair_success", mapOf("route" to "tailscale", "latencyMs" to "42"))
            val pkg = DiagnosticReportPackage.create(
                store = store,
                directory = tmp.resolve("pkg"),
                config = mapOf("language" to "ARABIC"),
                timeRange = DiagnosticTimeRange.ALL_AVAILABLE,
            )
            assertTrue(pkg.manifestFile.isFile)
            assertTrue(pkg.eventsFile.isFile)
            assertTrue(pkg.zipFile.isFile)
            val manifest = DiagnosticJson.parseObject(pkg.manifestFile.readText())
            assertEquals("orca-control", manifest["projectId"])
            assertEquals("diagnostics-report-v1", manifest["schemaVersion"])
            assertEquals(2L, manifest["eventCount"])
        } finally {
            tmp.deleteRecursively()
        }
    }

    @Test
    fun sessionDetailParserHandlesRoomsWorkflowAndIdeas() {
        val sample = JSONObject(
            """
            {
              "id": "room:abc",
              "source": "room",
              "isRoom": true,
              "roomMode": "team",
              "live": true,
              "title": "Mobile app room",
              "workspace": "Orca",
              "workspacePath": "C:\\Orca",
              "working": false,
              "state": "done",
              "workflow": { "stage": "awaiting_user", "awaitingUser": true, "openPlan": true, "leadAgent": "codex" },
              "participants": [
                { "agent": "codex", "name": "Codex", "role": "lead", "active": true, "working": false, "turnState": "done" }
              ],
              "items": [
                {
                  "type": "stage",
                  "id": "m1",
                  "stage": "ideas",
                  "agent": "codex",
                  "agentName": "Codex",
                  "text": "",
                  "at": 1700000000000,
                  "ideas": [
                    { "by": ["claude"], "text": "Add dark mode", "leadAgrees": true, "leadSays": "Great idea", "taken": false }
                  ]
                }
              ],
              "pendingPrompts": []
            }
            """.trimIndent(),
        )
        val detail = OrcaParsers.parseSessionDetail(sample)
        assertTrue(detail.isRoom)
        assertEquals("team", detail.roomMode)
        assertEquals(true, detail.workflow?.openPlan)
        assertEquals(1, detail.items.size)
        assertEquals(1, detail.items.first().ideas.size)
        assertEquals(true, detail.items.first().ideas.first().leadAgrees)
    }

    @Test
    fun workspaceCatalogParserHandlesSourcesAndHiddenItems() {
        val sample = JSONObject(
            """
            {
              "current": "C:\\Users\\Mahmoud\\Downloads\\Orca",
              "home": "C:\\Users\\Mahmoud",
              "sourceMode": "agents",
              "sourceAgents": ["codex", "claude"],
              "sources": [
                { "id": "app", "count": 2 },
                { "id": "codex", "count": 5 },
                { "id": "claude", "count": 3 }
              ],
              "items": [
                {
                  "path": "C:\\Users\\Mahmoud\\Downloads\\Orca",
                  "name": "Orca",
                  "parent": "~\\Downloads",
                  "sources": ["app", "codex"],
                  "sourceTimes": { "app": 2000, "codex": 1500 },
                  "lastUsedAt": 2000,
                  "appRank": 0
                }
              ],
              "hidden": [
                {
                  "path": "C:\\Users\\Mahmoud\\Downloads\\Old",
                  "name": "Old",
                  "parent": "~\\Downloads"
                }
              ]
            }
            """.trimIndent(),
        )
        val cat = OrcaParsers.parseWorkspaceCatalog(sample)
        assertEquals("agents", cat.sourceMode)
        assertEquals(listOf("codex", "claude"), cat.sourceAgents)
        assertEquals(3, cat.sources.size)
        assertEquals(1, cat.items.size)
        assertEquals("Orca", cat.items.first().name)
        assertEquals(2000L, cat.items.first().sourceTimes["app"])
        assertEquals(0, cat.items.first().appRank)
        assertEquals(1, cat.hidden.size)
        assertEquals("Old", cat.hidden.first().name)
    }
}
