package com.mahmoud.orcacontrol

import com.mahmoud.orcacontrol.core.model.OrcaParsers
import com.mahmoud.orcacontrol.service.OrcaAlertDispatcher
import com.mahmoud.orcacontrol.ui.components.ChatContentBlock
import com.mahmoud.orcacontrol.ui.components.ChatContentParser
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatVisualAndAlertTest {

    @Test
    fun parsesOrcaVisualEmbedAndImagesOutsideCodeBlocks() {
        val sample = """
            مرحبا، دي معاينة:

            ::orca-visual{file="mashwar-speed-gauge-v1.html" title="معاينة مؤشر السرعة — مشوار"}

            <agent-embed src="file:///C:/brain/widget.html" title="Widget"></agent-embed>

            ![لقطة شاشة](shot.png)

            ```
            ::orca-visual{file="ignored.html"}
            ```
        """.trimIndent()

        val blocks = ChatContentParser.split(sample)
        assertEquals(5, blocks.size)
        assertTrue(blocks[0] is ChatContentBlock.Text)
        val vis = blocks[1] as ChatContentBlock.Visual
        assertEquals("orca", vis.kind)
        assertEquals("mashwar-speed-gauge-v1.html", vis.file)
        assertEquals("معاينة مؤشر السرعة — مشوار", vis.title)

        val embed = blocks[2] as ChatContentBlock.Visual
        assertEquals("embed", embed.kind)
        assertEquals("file:///C:/brain/widget.html", embed.src)
        assertEquals("Widget", embed.title)

        val img = blocks[3] as ChatContentBlock.Image
        assertEquals("shot.png", img.src)
        assertEquals("لقطة شاشة", img.alt)

        val code = blocks[4] as ChatContentBlock.Code
        assertTrue(code.content.contains("ignored.html"))
    }

    @Test
    fun parsesMobileHostsAndItemImagesAndItemIdFallback() {
        val appState = OrcaParsers.parseAppState(
            JSONObject().put("mobileHosts", JSONArray().put("192.168.1.4").put("100.91.35.75")),
        )
        assertEquals(listOf("192.168.1.4", "100.91.35.75"), appState.mobileHosts)

        val detail = OrcaParsers.parseSessionDetail(
            JSONObject()
                .put("id", "orca:abc")
                .put("sessionId", "abc")
                .put(
                    "items",
                    JSONArray().put(
                        JSONObject()
                            .put("itemId", "item-99")
                            .put("type", "message")
                            .put("role", "assistant")
                            .put("sessionId", "child-1")
                            .put("text", "Hello")
                            .put(
                                "images",
                                JSONArray().put(JSONObject().put("src", "shot.png").put("alt", "Shot")),
                            ),
                    ),
                ),
        )
        assertEquals(1, detail.items.size)
        assertEquals("item-99", detail.items[0].id)
        assertEquals("child-1", detail.items[0].sessionId)
        assertEquals(1, detail.items[0].images.size)
        assertEquals("shot.png", detail.items[0].images[0].src)
    }

    @Test
    fun activeWorkStateOnlyMatchesWorkingAndWaiting() {
        assertTrue(OrcaAlertDispatcher.isActiveWorkState("working"))
        assertTrue(OrcaAlertDispatcher.isActiveWorkState("waiting"))
        assertFalse(OrcaAlertDispatcher.isActiveWorkState("done"))
        assertFalse(OrcaAlertDispatcher.isActiveWorkState("idle"))
        assertFalse(OrcaAlertDispatcher.isActiveWorkState("error"))
        assertFalse(OrcaAlertDispatcher.isActiveWorkState("limit"))
    }

    @Test
    fun parsesProgressActivityAndCompactionItems() {
        val itemsArr = JSONArray()
            .put(
                JSONObject()
                    .put("id", "act-1")
                    .put("type", "activity")
                    .put("running", false)
                    .put(
                        "counts",
                        JSONObject().put("commands", 6).put("reads", 1).put("failed", 1),
                    )
                    .put("files", JSONArray().put("seen-olives.jpg"))
                    .put(
                        "steps",
                        JSONArray().put(
                            JSONObject().put("kind", "read").put("name", "Read").put("label", "seen-olives.jpg"),
                        ),
                    )
                    .put(
                        "images",
                        JSONArray().put(
                            JSONObject().put("src", "claude-tool-img:s1:t1").put("alt", "seen-olives.jpg"),
                        ),
                    ),
            )
            .put(
                JSONObject()
                    .put("itemId", "prog-1")
                    .put("type", "progress")
                    .put("role", "progress")
                    .put("text", "الفحص كشف مشكلتين."),
            )
            .put(
                JSONObject()
                    .put("itemId", "comp-1")
                    .put("type", "compaction")
                    .put("idle", true)
                    .put("at", 1798603279731L),
            )

        val detail = OrcaParsers.parseSessionDetail(
            JSONObject().put("id", "orca:abc").put("sessionId", "abc").put("items", itemsArr),
        )
        assertEquals(3, detail.items.size)

        val act = detail.items[0]
        assertEquals("activity", act.type)
        assertEquals(6, act.activityCounts?.commands)
        assertEquals(1, act.activityCounts?.reads)
        assertEquals(1, act.activityCounts?.failed)
        assertEquals(listOf("seen-olives.jpg"), act.activityFiles)
        assertEquals(1, act.activitySteps.size)
        assertEquals("claude-tool-img:s1:t1", act.images[0].src)

        val prog = detail.items[1]
        assertEquals("progress", prog.type)
        assertEquals("الفحص كشف مشكلتين.", prog.text)

        val comp = detail.items[2]
        assertEquals("compaction", comp.type)
        assertTrue(comp.idle)
    }
}
