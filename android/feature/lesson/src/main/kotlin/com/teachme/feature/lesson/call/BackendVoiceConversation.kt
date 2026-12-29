package com.teachme.feature.lesson.call

import android.util.Log
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.cancel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

private const val TAG = "VoiceConversation"

/** After `end_call`, this long without any teacher audio and without the backend's `end`: stop waiting for it. */
internal val END_EVENT_GRACE: Duration = 10.seconds

/** Longest wait for the teacher's last words, so that a stuck connection cannot hold the call open. */
internal val END_AFTER_SPEECH_CAP: Duration = 60.seconds

/**
 * [VoiceConversation] on the call connection with the backend. [scope] is the one of [connection] (single-threaded,
 * the main thread in the app) and belongs to this call: [end] cancels it. Every method is called on that thread.
 */
class BackendVoiceConversation(
    private val connection: CallConnection,
    private val scope: CoroutineScope,
    private val log: (String) -> Unit = { Log.w(TAG, it) },
) : VoiceConversation {
    private val mutableStatus = MutableStateFlow(VoiceStatus.Idle)
    override val status: StateFlow<VoiceStatus> = mutableStatus.asStateFlow()

    private val mutableMode = MutableStateFlow(VoiceMode.Listening)
    override val mode: StateFlow<VoiceMode> = mutableMode.asStateFlow()

    override val teacherLevel: StateFlow<Float> get() = connection.teacherLevel

    override val learnerLevel: StateFlow<Float> get() = connection.learnerLevel

    /** Completed when the connection has nothing more to say: ended, failed or closed. */
    private val over = CompletableDeferred<Unit>()

    override suspend fun connect(
        callId: String,
        tools: ClientToolHandler,
    ) {
        check(mutableStatus.value == VoiceStatus.Idle) { "A VoiceConversation is used for one call only" }
        mutableStatus.value = VoiceStatus.Connecting
        scope.launch {
            connection.teacherSpeaking.collect {
                mutableMode.value = if (it) VoiceMode.Speaking else VoiceMode.Listening
            }
        }
        var connected = false
        try {
            connection.connect(callId)
            connected = true
        } finally {
            if (!connected) close()
        }
        mutableStatus.value = VoiceStatus.Connected
        scope.launch { connection.events.collect { onEvent(it, tools) } }
    }

    private suspend fun onEvent(
        event: CallEvent,
        tools: ClientToolHandler,
    ) {
        when (event) {
            is CallEvent.ToolCall ->
                connection.sendToolResult(event.id, run(tools, event.name, event.arguments.toToolArguments()))

            is CallEvent.Ended -> {
                over.complete(Unit)
                // The teacher's `end_call` normally came first and the session is already ending. If it did not,
                // this is still a normal end and not a lost connection.
                val reason =
                    when (event.reason) {
                        CallEndedBy.Teacher -> emptyMap()
                        CallEndedBy.TimeLimit -> mapOf("reason" to CallEndReason.TimeLimit.wire)
                        CallEndedBy.App, CallEndedBy.Error -> null
                    }
                if (reason != null) run(tools, "end_call", reason)
                mutableStatus.value = VoiceStatus.Disconnected
            }

            CallEvent.Failed -> {
                over.complete(Unit)
                mutableStatus.value = VoiceStatus.Disconnected
            }
        }
    }

    private suspend fun run(
        tools: ClientToolHandler,
        name: String,
        parameters: Map<String, String>,
    ): String =
        try {
            tools.onClientTool(name, parameters)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            // Only the class: a message could carry lesson content.
            log("Tool $name failed: ${e.javaClass.simpleName}")
            "error: tool_failed"
        }

    override fun setMicMuted(muted: Boolean) = connection.setMicMuted(muted)

    override suspend fun sendUserMessage(text: String) = connection.sendAppMessage(text)

    override suspend fun end(afterSpeech: Boolean) {
        if (afterSpeech && mutableStatus.value == VoiceStatus.Connected) awaitLastWords()
        close()
    }

    /**
     * The connection reports the end once the teacher has stopped speaking. It stays open meanwhile, so that
     * "playback finished" reaches the backend, which waits for it before ending.
     */
    private suspend fun awaitLastWords() {
        connection.stopListening()
        withTimeoutOrNull(END_AFTER_SPEECH_CAP) {
            coroutineScope {
                val quiet =
                    launch {
                        connection.teacherSpeaking.collectLatest { speaking ->
                            if (!speaking) {
                                delay(END_EVENT_GRACE)
                                over.complete(Unit)
                            }
                        }
                    }
                over.await()
                quiet.cancel()
            }
        }
    }

    private fun close() {
        connection.close()
        over.complete(Unit)
        mutableMode.value = VoiceMode.Listening
        mutableStatus.value = VoiceStatus.Disconnected
        scope.cancel()
    }
}

/** The arguments of a tool call as the plain strings the handler takes; JSON nulls are left out. */
internal fun JsonObject.toToolArguments(): Map<String, String> =
    entries
        .filter { it.value !is JsonNull }
        .associate { (key, value) -> key to ((value as? JsonPrimitive)?.content ?: value.toString()) }
