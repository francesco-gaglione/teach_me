package com.teachme.feature.lesson.call

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.serialization.json.JsonObject

/** Connection of a [VoiceConversation], as far as the call session cares. */
enum class VoiceStatus { Idle, Connecting, Connected, Reconnecting, Disconnected }

/** Who holds the floor in the conversation, as reported by the voice SDK. */
enum class VoiceMode { Listening, Speaking }

private val NoLevel: StateFlow<Float> = MutableStateFlow(0f).asStateFlow()

private val ListeningMode: StateFlow<VoiceMode> = MutableStateFlow(VoiceMode.Listening).asStateFlow()

/** Runs a client tool of `calls.md` section 5; the returned text is the tool result given to the agent. */
fun interface ClientToolHandler {
    suspend fun onClientTool(
        name: String,
        parameters: Map<String, String>,
    ): String
}

/**
 * The realtime voice conversation with the teacher, as the call session sees it. SDK-agnostic: the ElevenLabs Agents
 * adapter (WebRTC, conversation token, client tools returning a string) implements it. One instance per call.
 */
interface VoiceConversation {
    val status: StateFlow<VoiceStatus>

    /** [VoiceMode.Speaking] while the teacher's audio plays, [VoiceMode.Listening] otherwise. */
    val mode: StateFlow<VoiceMode> get() = ListeningMode

    /** Output level of the teacher's audio, 0..1 (`lesson-call.md` section 3.1). Constant 0 when the adapter has none. */
    val teacherLevel: StateFlow<Float> get() = NoLevel

    /**
     * Voice activity of the learner, 0..1 (a probability from the server, not a microphone level). Constant 0 when
     * the adapter has none.
     */
    val learnerLevel: StateFlow<Float> get() = NoLevel

    /** The id of the conversation given by the SDK once it opened; null before that. Never blank. */
    val conversationId: String?

    /**
     * Opens the conversation with [token] and [sessionConfig] exactly as the backend sent them and routes the agent's
     * client tools to [tools]. Returns when connected; throws when it cannot (the session then ends with an error).
     */
    suspend fun connect(
        token: String,
        sessionConfig: JsonObject,
        tools: ClientToolHandler,
    )

    fun setMicMuted(muted: Boolean)

    /** Sends [text] as a user message (the tagged messages of `calls.md` section 6). */
    suspend fun sendUserMessage(text: String)

    /** Ends the conversation; with [afterSpeech] first lets the teacher finish the sentence in progress. No-op when not open. */
    suspend fun end(afterSpeech: Boolean)
}
