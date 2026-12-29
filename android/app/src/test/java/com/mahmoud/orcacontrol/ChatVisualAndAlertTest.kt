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
}
