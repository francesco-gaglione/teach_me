package com.teachme.feature.lesson.call

import android.content.Context
import io.elevenlabs.ClientTool
import io.elevenlabs.ClientToolResult
import io.elevenlabs.ConversationClient
import io.elevenlabs.ConversationConfig
import io.elevenlabs.ConversationSession
import io.elevenlabs.models.ConversationMode
import io.elevenlabs.models.ConversationStatus
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonObject

/** The client tools of `calls.md` section 5 that the agent can call. */
internal val CALL_CLIENT_TOOLS = listOf("show_block", "start_exercise", "end_call")

/** Longest wait for the connection to open, in milliseconds. */
internal const val CONNECT_TIMEOUT_MS = 20_000L

/** How long [VoiceConversation.end] waits for the teacher to start speaking before it concludes there is no goodbye. */
internal const val END_SPEECH_START_GRACE_MS = 1_500L

/** Longest wait for the teacher to finish the sentence in progress before [VoiceConversation.end] closes anyway. */
internal const val END_AFTER_SPEECH_CAP_MS = 15_000L

/** The SDK status as the call session sees it. The SDK has no "reconnecting" state, so none is reported. */
internal fun ConversationStatus.toVoiceStatus(): VoiceStatus =
    when (this) {
        ConversationStatus.CONNECTING -> VoiceStatus.Connecting
        ConversationStatus.CONNECTED -> VoiceStatus.Connected
        ConversationStatus.DISCONNECTING,
        ConversationStatus.DISCONNECTED,
        ConversationStatus.ERROR,
        -> VoiceStatus.Disconnected
    }

/** The SDK mode as the call session sees it. */
internal fun ConversationMode.toVoiceMode(): VoiceMode =
    when (this) {
        ConversationMode.SPEAKING -> VoiceMode.Speaking
        ConversationMode.LISTENING -> VoiceMode.Listening
    }

/** Tool parameters arrive as parsed JSON (numbers as Int/Long/Double); the handler takes plain strings. */
internal fun Map<String, Any?>.toToolParameters(): Map<String, String> =
    mapNotNull { (key, value) -> value?.let { key to it.toToolText() } }.toMap()

private fun Any.toToolText(): String {
    val whole = this is Double && this % 1.0 == 0.0 && kotlin.math.abs(this) < MAX_EXACT_DOUBLE
    return if (whole) (this as Double).toLong().toString() else toString()
}

private const val MAX_EXACT_DOUBLE = 1e15

/** Runs one tool through [handler]; a failure becomes a failed tool result (the agent hears it), never a crash. */
internal suspend fun runClientTool(
    name: String,
    parameters: Map<String, Any?>,
    handler: ClientToolHandler,
): ClientToolResult =
    try {
        ClientToolResult.success(handler.onClientTool(name, parameters.toToolParameters()))
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        ClientToolResult.failure(e.message ?: "tool failed")
    }

/**
 * [VoiceConversation] over the official ElevenLabs Android SDK (WebRTC through LiveKit). One instance per call.
 *
 * Needs the RECORD_AUDIO permission already granted when [connect] runs (the permission request is the call UI's job).
 * The conversation token is handed to the SDK and never logged or stored here.
 */
class ElevenLabsVoiceConversation(
    private val context: Context,
    private val scope: CoroutineScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate),
) : VoiceConversation {
    private val _status = MutableStateFlow(VoiceStatus.Idle)
    override val status: StateFlow<VoiceStatus> = _status.asStateFlow()

    private val _mode = MutableStateFlow(VoiceMode.Listening)
    override val mode: StateFlow<VoiceMode> = _mode.asStateFlow()

    private val _teacherLevel = MutableStateFlow(0f)
    override val teacherLevel: StateFlow<Float> = _teacherLevel.asStateFlow()

    private val _learnerLevel = MutableStateFlow(0f)
    override val learnerLevel: StateFlow<Float> = _learnerLevel.asStateFlow()

    @Volatile private var session: ConversationSession? = null

    /** The learner's mic choice; kept here because it may be set while connecting, before there is a session. */
    @Volatile private var micMuted = false

    @Volatile private var connectedId: String? = null

    /** Set by [end]; [connect] checks it after each suspension so an end during connecting never leaves a live session. */
    @Volatile private var ended = false

    override val conversationId: String?
        get() = connectedId?.takeIf { it.isNotBlank() } ?: session?.getId()?.takeIf { it.isNotBlank() }

    override suspend fun connect(
        token: String,
        sessionConfig: JsonObject,
        tools: ClientToolHandler,
    ) {
        check(session == null) { "A VoiceConversation is used for one call only" }
        try {
            doConnect(token, tools)
        } catch (e: CancellationException) {
            // Scope or caller cancelled mid-connect: do not leak a live WebRTC session (mic on).
            release()
            throw e
        }
    }

    private suspend fun doConnect(
        token: String,
        tools: ClientToolHandler,
    ) {
        // calls.md section 3.1: session_config is opaque and its shape is still undefined (prototype #109 not run), so
        // only the token goes to the SDK. TODO(#109): map session_config to the SDK Overrides / dynamic variables once
        // the backend defines its content. Until then it is intentionally ignored.
        _status.value = VoiceStatus.Connecting
        val config =
            ConversationConfig(
                conversationToken = token,
                textOnly = false,
                clientTools = CALL_CLIENT_TOOLS.associateWith { name -> tool(name, tools) },
                onConnect = { id -> connectedId = id },
                onStatusChange = { _status.value = it.toVoiceStatus() },
                onModeChange = { _mode.value = it.toVoiceMode() },
                // The server's voice activity score for the learner's audio (0..1): the SDK has no mic level.
                onVadScore = { _learnerLevel.value = it.coerceIn(0f, 1f) },
                onDisconnect = { _status.value = VoiceStatus.Disconnected },
            )
        val started =
            try {
                ConversationClient.startSession(config, context)
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                _status.value = VoiceStatus.Disconnected
                throw e
            }
        session = started
        // Output level of the teacher's audio (the SDK reads it from the remote participant), 0..1.
        scope.launch { started.audioLevel.collect { _teacherLevel.value = it.coerceIn(0f, 1f) } }
        if (ended) {
            // end() ran while the session was being created: close it, the caller sees an ended call.
            release()
            return
        }
        val opened =
            try {
                withTimeout(CONNECT_TIMEOUT_MS) {
                    started.status.first { it != ConversationStatus.CONNECTING }
                }
            } catch (e: kotlinx.coroutines.TimeoutCancellationException) {
                release()
                throw IllegalStateException("The voice conversation did not open in time", e)
            }
        if (opened != ConversationStatus.CONNECTED) {
            release()
            throw IllegalStateException("The voice conversation did not open ($opened)")
        }
        if (ended) {
            release()
            return
        }
        // A mute chosen while connecting (lesson-call.md section 8) applies now that the audio is up.
        if (micMuted) started.setMicMuted(true)
        _status.value = VoiceStatus.Connected
    }

    private fun tool(
        name: String,
        handler: ClientToolHandler,
    ) = object : ClientTool {
        override suspend fun execute(parameters: Map<String, Any>): ClientToolResult =
            runClientTool(name, parameters, handler)
    }

    override fun setMicMuted(muted: Boolean) {
        micMuted = muted
        val current = session ?: return
        scope.launch { current.setMicMuted(muted) }
    }

    override suspend fun sendUserMessage(text: String) {
        session?.sendUserMessage(text)
    }

    override suspend fun end(afterSpeech: Boolean) {
        ended = true
        val current = session ?: return
        session = null
        // Keep the id readable after the session is gone: the end request needs it.
        connectedId = connectedId?.takeIf { it.isNotBlank() } ?: current.getId()?.takeIf { it.isNotBlank() }
        if (afterSpeech) {
            // The SDK has no "speech finished" hook. end_call can arrive just before the goodbye starts, so first
            // give the mode a short grace to reach SPEAKING, then wait for it to leave SPEAKING. The whole wait is
            // capped so a stuck stream cannot hold the call open.
            withTimeoutOrNull(END_AFTER_SPEECH_CAP_MS) {
                withTimeoutOrNull(END_SPEECH_START_GRACE_MS) { current.mode.first { it == ConversationMode.SPEAKING } }
                current.mode.first { it != ConversationMode.SPEAKING }
            }
        }
        try {
            current.endSession()
        } finally {
            _status.value = VoiceStatus.Disconnected
            scope.cancel()
        }
    }

    private fun release() {
        val current = session ?: return
        session = null
        connectedId = connectedId?.takeIf { it.isNotBlank() } ?: current.getId()?.takeIf { it.isNotBlank() }
        _status.value = VoiceStatus.Disconnected
        scope.launch { runCatching { current.endSession() } }
    }
}
