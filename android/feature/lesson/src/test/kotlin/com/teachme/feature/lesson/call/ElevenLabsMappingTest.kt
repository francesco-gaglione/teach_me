package com.teachme.feature.lesson.call

import io.elevenlabs.models.ConversationStatus
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ElevenLabsMappingTest {
    @Test
    fun statusesMapToVoiceStatus() {
        assertEquals(VoiceStatus.Connecting, ConversationStatus.CONNECTING.toVoiceStatus())
        assertEquals(VoiceStatus.Connected, ConversationStatus.CONNECTED.toVoiceStatus())
        assertEquals(VoiceStatus.Disconnected, ConversationStatus.DISCONNECTING.toVoiceStatus())
        assertEquals(VoiceStatus.Disconnected, ConversationStatus.DISCONNECTED.toVoiceStatus())
        assertEquals(VoiceStatus.Disconnected, ConversationStatus.ERROR.toVoiceStatus())
    }

    @Test
    fun parametersBecomeStrings() {
        val out =
            mapOf<String, Any?>(
                "block_id" to "b1",
                "n" to 3.0,
                "x" to 1.5,
                "skip" to null,
                "i" to 7,
            ).toToolParameters()
        assertEquals(mapOf("block_id" to "b1", "n" to "3", "x" to "1.5", "i" to "7"), out)
    }

    @Test
    fun toolResultIsTheHandlerString() =
        runTest {
            var seen: Pair<String, Map<String, String>>? = null
            val result =
                runClientTool("show_block", mapOf("block_id" to "b1"), { n, p ->
                    seen = n to p
                    "shown"
                })
            assertEquals("show_block" to mapOf("block_id" to "b1"), seen)
            assertTrue(result.success)
            assertEquals("shown", result.result)
        }

    @Test
    fun toolFailureIsAFailedResult() =
        runTest {
            val result = runClientTool("end_call", emptyMap(), { _, _ -> error("boom") })
            assertFalse(result.success)
            assertEquals("boom", result.error)
        }
}
