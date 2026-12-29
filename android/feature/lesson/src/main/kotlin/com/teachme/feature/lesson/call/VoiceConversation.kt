package com.teachme.feature.lesson.call

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

/** Connection of a [VoiceConversation], as far as the call session cares. */
enum class VoiceStatus { Idle, Connecting, Connected, Disconnected }

/** Who holds the floor in the conversation. */
enum class VoiceMode { Listening, Speaking }

private val NoLevel: StateFlow<Float> = MutableStateFlow(0f).asStateFlow()

private val ListeningMode: StateFlow<VoiceMode> = MutableStateFlow(VoiceMode.Listening).asStateFlow()

/** Runs a teacher tool; the returned text is the tool result given to the teacher. */
fun interface ClientToolHandler {
    suspend fun onClientTool(
        name: String,
        parameters: Map<String, String>,
    ): String
}

/**
 * The voice conversation with the teacher, as the call session sees it. [BackendVoiceConversation] implements it on
 * the call connection with the project's backend. One instance per call.
 */
interface VoiceConversation {
    val status: StateFlow<VoiceStatus>

    /** [VoiceMode.Speaking] while the teacher's audio plays, [VoiceMode.Listening] otherwise. */
    val mode: StateFlow<VoiceMode> get() = ListeningMode

    /** Output level of the teacher's audio, 0..1 (`lesson-call.md` section 3.1). Constant 0 when the adapter has none. */
    val teacherLevel: StateFlow<Float> get() = NoLevel

    /**
     * Level of the learner's voice, 0..1, measured on the tablet by the end-of-utterance detector: from
     * [LEARNER_SPEAKING_THRESHOLD] up it counts as speech. 0 while muted and while the teacher's audio plays.
     * Constant 0 when the adapter has none.
     */
    val learnerLevel: StateFlow<Float> get() = NoLevel

    /**
     * Opens the conversation of the call [callId] and routes the teacher's tools to [tools]. Returns when connected;
     * throws when it cannot (the session then ends with an error).
     */
    suspend fun connect(
        callId: String,
        tools: ClientToolHandler,
    )

    fun setMicMuted(muted: Boolean)

    /** Sends [text] as a user message (the tagged messages of `calls.md` section 6). */
    suspend fun sendUserMessage(text: String)

    /** Ends the conversation; with [afterSpeech] first lets the teacher finish the sentence in progress. No-op when not open. */
    suspend fun end(afterSpeech: Boolean)
}
