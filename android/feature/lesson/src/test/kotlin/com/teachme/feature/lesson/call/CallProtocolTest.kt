package com.teachme.feature.lesson.call

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class CallProtocolTest {
    @Test
    fun parsesEveryBackendFrame() {
        assertEquals(
            ServerFrame.TeacherAudio(turn = 1, seq = 2, durationMs = 1500),
            parseServerFrame("""{"type":"teacher_audio","turn":1,"seq":2,"duration_ms":1500}"""),
        )
        assertEquals(ServerFrame.TurnEnd(3), parseServerFrame("""{"type":"turn_end","turn":3}"""))
        assertEquals(
            ServerFrame.ToolCall("a", "show_block", JsonObject(mapOf("block_id" to JsonPrimitive("b1")))),
            parseServerFrame("""{"type":"tool_call","id":"a","name":"show_block","arguments":{"block_id":"b1"}}"""),
        )
        CallEndedBy.entries.forEach {
            assertEquals(ServerFrame.End(it), parseServerFrame("""{"type":"end","reason":"${it.wire}"}"""))
        }
        assertEquals(ServerFrame.End(CallEndedBy.Error), parseServerFrame("""{"type":"end","reason":"new"}"""))
    }

    @Test
    fun ignoresWhatItCannotUse() {
        listOf(
            """{"type":"speech_started"}""",
            """{"type":"teacher_audio","turn":1}""",
            """{"type":"turn_end","turn":"1"}""",
            """{"type":"tool_call","name":"show_block"}""",
            """{"turn":1}""",
            "[1]",
            "not json",
        ).forEach { assertNull(it, parseServerFrame(it)) }
    }

    @Test
    fun encodesEveryAppFrame() {
        assertEquals("""{"type":"playback_finished","turn":2}""", ClientFrames.playbackFinished(2))
        assertEquals("""{"type":"tool_result","id":"a","result":"ok"}""", ClientFrames.toolResult("a", "ok"))
        assertEquals(
            """{"type":"app_message","text":"[exercise_result] \"x\""}""",
            ClientFrames.appMessage("[exercise_result] \"x\""),
        )
        assertEquals("""{"type":"end"}""", ClientFrames.end())
    }

    @Test
    fun buildsTheSocketUrl() {
        assertEquals("http://host:8080/api/v1/calls/c%2F1/ws", callSocketUrl("http://host:8080/", "c/1").toString())
        assertEquals("https://host/teach/api/v1/calls/c1/ws", callSocketUrl("https://host/teach", "c1").toString())
        assertNull(callSocketUrl("", "c1"))
    }
}
