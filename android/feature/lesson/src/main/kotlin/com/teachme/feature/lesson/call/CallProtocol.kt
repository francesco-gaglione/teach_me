package com.teachme.feature.lesson.call

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.intOrNull
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** Why the backend ended the call (the `reason` of its `end` event). */
enum class CallEndedBy(
    val wire: String,
) {
    Teacher("teacher"),
    TimeLimit("time_limit"),
    App("app"),
    Error("error"),
}

/** A JSON text frame sent by the backend (the wire format of the call protocol). */
internal sealed interface ServerFrame {
    /** Header of one sentence of teacher speech: the next binary frame is its Ogg Opus clip. */
    data class TeacherAudio(
        val turn: Int,
        val seq: Int,
        val durationMs: Long,
    ) : ServerFrame

    data class TurnEnd(
        val turn: Int,
    ) : ServerFrame

    data class ToolCall(
        val id: String,
        val name: String,
        val arguments: JsonObject,
    ) : ServerFrame

    data class End(
        val reason: CallEndedBy,
    ) : ServerFrame
}

/** Returns null for anything that cannot be used (unknown `type`, missing field, not JSON): the caller ignores it. */
internal fun parseServerFrame(text: String): ServerFrame? {
    val frame = runCatching { Json.parseToJsonElement(text) }.getOrNull() as? JsonObject ?: return null
    return when (frame.string("type")) {
        "teacher_audio" -> {
            val turn = frame.number("turn")?.intOrNull
            val seq = frame.number("seq")?.intOrNull
            val duration = frame.number("duration_ms")?.longOrNull
            if (turn == null || seq == null || duration == null) null else ServerFrame.TeacherAudio(turn, seq, duration)
        }

        "turn_end" -> frame.number("turn")?.intOrNull?.let { ServerFrame.TurnEnd(it) }

        "tool_call" -> {
            val id = frame.string("id")
            val name = frame.string("name")
            val arguments = frame["arguments"] as? JsonObject ?: JsonObject(emptyMap())
            if (id == null || name == null) null else ServerFrame.ToolCall(id, name, arguments)
        }

        "end" -> {
            val reason = frame.string("reason")
            ServerFrame.End(CallEndedBy.entries.firstOrNull { it.wire == reason } ?: CallEndedBy.Error)
        }

        else -> null
    }
}

private fun JsonObject.string(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content

private fun JsonObject.number(key: String): JsonPrimitive? = (this[key] as? JsonPrimitive)?.takeUnless { it.isString }

/** The JSON text frames the app sends. A learner utterance is not one of them: it is a binary frame. */
internal object ClientFrames {
    fun playbackFinished(turn: Int): String =
        buildJsonObject {
            put("type", "playback_finished")
            put("turn", turn)
        }.toString()

    fun toolResult(
        id: String,
        result: String,
    ): String =
        buildJsonObject {
            put("type", "tool_result")
            put("id", id)
            put("result", result)
        }.toString()

    fun appMessage(text: String): String =
        buildJsonObject {
            put("type", "app_message")
            put("text", text)
        }.toString()

    fun end(): String = buildJsonObject { put("type", "end") }.toString()
}
