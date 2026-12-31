package com.mahmoud.orcacontrol.ui.components

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ChatMediaParserTest {
    @Test
    fun parsesAudioVideoAndGroupedLocalFileLinks() {
        val md = """
            Listen to the preview:

            ![Audio preview](C:/projects/demo%20app/builds/preview.wav)

            [Download MP3](C:/projects/demo%20app/builds/preview.mp3) · [Download WAV](C:/projects/demo%20app/builds/preview.wav)

            ![Demo clip](C:/projects/demo%20app/builds/clip.mp4)

            External [docs](https://example.com/docs) stay text.
        """.trimIndent()

        val blocks = ChatContentParser.split(md)
        val audio = blocks.filterIsInstance<ChatContentBlock.Audio>()
        val video = blocks.filterIsInstance<ChatContentBlock.Video>()
        val fileGroups = blocks.filterIsInstance<ChatContentBlock.FileLinks>()

        assertEquals(1, audio.size)
        assertEquals("C:/projects/demo%20app/builds/preview.wav", audio.first().src)
        assertEquals("Audio preview", audio.first().alt)

        assertEquals(1, video.size)
        assertEquals("C:/projects/demo%20app/builds/clip.mp4", video.first().src)

        assertEquals(1, fileGroups.size)
        assertEquals(2, fileGroups.first().links.size)
        assertEquals("Download MP3" to "C:/projects/demo%20app/builds/preview.mp3", fileGroups.first().links[0])
        assertEquals("Download WAV" to "C:/projects/demo%20app/builds/preview.wav", fileGroups.first().links[1])

        val text = blocks.filterIsInstance<ChatContentBlock.Text>().joinToString("\n") { it.content }
        assertTrue(text.contains("https://example.com/docs"))
    }
}
