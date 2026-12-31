package com.mahmoud.orcacontrol.data.outbox

import com.mahmoud.orcacontrol.data.remote.RemoteApiException
import com.mahmoud.orcacontrol.data.remote.RemoteForbiddenNetworkException
import com.mahmoud.orcacontrol.data.remote.RemoteUnauthorizedException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.io.IOException
import java.net.SocketTimeoutException

class PromptOutboxStoreTest {
    @Test
    fun persistsDeduplicatesAndRemovesEntriesAcrossRestarts() {
        val temp = File.createTempFile("orca_outbox_test", ".json")
        temp.delete()
        try {
            val store1 = PromptOutboxStore(temp)
            val entry = OutboxEntry(
                id = "msg-1",
                chatId = "orca:abc",
                isRoom = false,
                text = "Check the build",
                agent = "codex",
                attachments = listOf("C:\\Temp\\shot.png"),
                createdAt = 1_700_000_000_000L,
            )
            store1.enqueue(entry)
            // Enqueueing same ID twice does not duplicate
            store1.enqueue(entry)
            assertEquals(1, store1.snapshot().size)

            // Reload from disk in a fresh store instance
            val store2 = PromptOutboxStore(temp)
            assertEquals(1, store2.snapshot().size)
            assertEquals("Check the build", store2.snapshot()[0].text)
            assertEquals(listOf("C:\\Temp\\shot.png"), store2.snapshot()[0].attachments)

            store2.remove("msg-1")
            assertTrue(store2.snapshot().isEmpty())
            assertTrue(PromptOutboxStore(temp).snapshot().isEmpty())
        } finally {
            temp.delete()
        }
    }

    @Test
    fun transientErrorClassifierQueuesOnlyNetworkDrops() {
        assertTrue(PromptOutboxStore.isTransientNetworkError(IOException("unreachable")))
        assertTrue(PromptOutboxStore.isTransientNetworkError(SocketTimeoutException("timeout")))
        assertFalse(PromptOutboxStore.isTransientNetworkError(RemoteApiException("EMPTY_PROMPT")))
        assertFalse(PromptOutboxStore.isTransientNetworkError(RemoteUnauthorizedException()))
        assertFalse(PromptOutboxStore.isTransientNetworkError(RemoteForbiddenNetworkException()))
        assertFalse(PromptOutboxStore.isTransientNetworkError(IllegalArgumentException("bad")))
    }
}
