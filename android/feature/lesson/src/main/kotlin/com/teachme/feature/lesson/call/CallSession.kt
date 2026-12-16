package com.teachme.feature.lesson.call

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AttemptOutcome
import com.teachme.core.model.CALL_CONVERSATION_ID_MAX_LENGTH
import com.teachme.core.model.CallsApi
import com.teachme.core.model.isCallUnavailable
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

enum class CallPhase { Idle, Connecting, Active, Paused, Ended, Error }

/** The `reason` of the `end_call` tool (`calls.md` section 5). */
enum class CallEndReason(
    val wire: String,
) {
    LessonFinished("lesson_finished"),
    LearnerRequest("learner_request"),
    TimeLimit("time_limit"),
    Silence("silence"),
    PausedTimeout("paused_timeout"),
    ;

    companion object {
        /** An unknown reason is read as the learner's own request: the call ends anyway, without a reason line. */
        fun fromWire(value: String?): CallEndReason = entries.firstOrNull { it.wire == value } ?: LearnerRequest
    }
}

/** Why the session is in [CallPhase.Error] (`lesson-call.md` section 4, error lines). */
enum class CallError {
    /** 503 `call_unavailable`: the server has the feature off. */
    Unavailable,

    /** The start request failed or the conversation did not open. */
    StartFailed,

    /** The conversation dropped and did not come back. */
    ConnectionLost,
}

/** The start_exercise result when the call pauses (calls.md §5, v1.1). */
internal const val PAUSED_WAITING =
    "paused, waiting: end your turn now without speaking or calling tools; " +
        "the outcome will arrive as [exercise_result]"

/** What the call bar (#118) and the lesson view render. */
data class CallSessionState(
    val phase: CallPhase = CallPhase.Idle,
    /** The exercise the teacher sent the learner to (transient focus; not the learner's text highlights). */
    val focusedBlockId: String? = null,
    val micMuted: Boolean = false,
    val endReason: CallEndReason? = null,
    val error: CallError? = null,
    val maxDurationSeconds: Int? = null,
    /** The `nowMillis` clock when the conversation connected: the 30 minutes count from here. */
    val connectedAtMillis: Long? = null,
)

/**
 * One voice call with the teacher inside a lesson (`docs/contracts/calls.md`). Single use: [start] once.
 *
 * [scope] must outlive the lesson screen (the end request is sent after the learner leaves); the 30-minute limit and
 * the retry delays run on it, so tests give it virtual time.
 */
class CallSession(
    private val api: CallsApi,
    private val conversation: VoiceConversation,
    private val scope: CoroutineScope,
    private val nowMillis: () -> Long = System::currentTimeMillis,
    private val endRetryDelays: List<Duration> = DefaultEndRetryDelays,
) {
    private val mutable = MutableStateFlow(CallSessionState())
    val state: StateFlow<CallSessionState> = mutable.asStateFlow()

    private val lock = Any()
    private var started = false
    private var ending = false

    /** True while [VoiceConversation.connect] runs: the end request waits so it can carry the conversation id. */
    private var connecting = false
    private var endLaunched = false
    private var callId: String? = null
    private var afterSpeech = false
    private var limitJob: Job? = null
    private var statusJob: Job? = null
    private var endJob: Job? = null

    @Volatile private var host: CallLessonHost? = null

    /** The lesson view; null when it is gone. Tools answer `error: unknown_block` without one. */
    fun attachHost(host: CallLessonHost?) {
        this.host = host
    }

    /** Starts the call: backend first, then the conversation. Returns when connected or when it failed or ended. */
    suspend fun start(lessonId: String) {
        synchronized(lock) {
            check(!started) { "A CallSession is single use" }
            started = true
        }
        mutable.update { it.copy(phase = CallPhase.Connecting) }
        val call =
            when (val result = api.startCall(lessonId)) {
                is ApiResult.Success -> result.value
                is ApiResult.Failure -> {
                    // Nothing was recorded by the backend: no end request.
                    synchronized(lock) { ending = true }
                    mutable.update {
                        it.copy(
                            phase = CallPhase.Error,
                            error =
                                if (result.failure.isCallUnavailable) CallError.Unavailable else CallError.StartFailed,
                        )
                    }
                    return
                }
            }
        val endedAlready =
            synchronized(lock) {
                callId = call.callId
                ending
            }
        mutable.update { it.copy(maxDurationSeconds = call.maxDurationSeconds) }
        if (endedAlready) {
            // The learner ended while the start request was in flight: the call exists on the backend, close it.
            launchEndOnce()
            return
        }
        synchronized(lock) { connecting = true }
        try {
            conversation.connect(
                call.conversationToken,
                call.sessionConfig,
            ) { name, parameters -> onTool(name, parameters) }
        } catch (e: CancellationException) {
            synchronized(lock) { connecting = false }
            finish(CallEndReason.LearnerRequest, CallError.StartFailed)
            launchEndOnce()
            throw e
        } catch (_: Exception) {
            synchronized(lock) { connecting = false }
            finish(CallEndReason.LearnerRequest, CallError.StartFailed)
            launchEndOnce()
            return
        }
        val connectedAt = nowMillis()
        val proceed =
            synchronized(lock) {
                connecting = false
                if (!ending) {
                    mutable.update { it.copy(phase = CallPhase.Active, connectedAtMillis = connectedAt) }
                }
                !ending
            }
        if (!proceed) {
            // Ended while connecting: the conversation is closed (or closing) now; send the end request once, with
            // the id that is known only after the connection settled.
            launchEndOnce()
            return
        }
        statusJob =
            scope.launch {
                conversation.status.collect {
                    if (it == VoiceStatus.Disconnected) finish(CallEndReason.LearnerRequest, CallError.ConnectionLost)
                }
            }
        limitJob =
            scope.launch {
                delay(call.maxDurationSeconds.seconds)
                finish(CallEndReason.TimeLimit, error = null)
            }
    }

    /** The learner's «End call» (or any caller that ends the call now). Safe to call any number of times. */
    fun end(reason: CallEndReason = CallEndReason.LearnerRequest) = finish(reason, error = null)

    /** Waits for the end request to be done (or given up). For tests and for a screen that must not leave before. */
    suspend fun awaitEnd() {
        endJob?.join()
    }

    fun setMicMuted(muted: Boolean) {
        conversation.setMicMuted(muted)
        mutable.update { it.copy(micMuted = muted) }
    }

    suspend fun sendUserMessage(text: String) = conversation.sendUserMessage(text)

    private suspend fun onTool(
        name: String,
        parameters: Map<String, String>,
    ): String {
        val blockId = parameters["block_id"].orEmpty()
        return when (name) {
            "show_block" -> showBlock(blockId)
            "start_exercise" -> startExercise(blockId)
            "end_call" -> {
                finish(CallEndReason.fromWire(parameters["reason"]), error = null, afterSpeech = true)
                "ok"
            }
            else -> "error: unknown_tool"
        }
    }

    private fun showBlock(blockId: String): String {
        val host = host ?: return "error: unknown_block"
        if (host.block(blockId) == null) return "error: unknown_block"
        host.bringIntoView(blockId)
        return "ok"
    }

    private fun startExercise(blockId: String): String {
        val host = host ?: return "error: unknown_block"
        val block = host.block(blockId) ?: return "error: unknown_block"
        if (block.type !in ExerciseTypes) return "error: not_an_exercise"
        if (host.lessonCompleted) return "error: lesson_completed"
        if (block.lastOutcome == AttemptOutcome.Correct) return "already_answered outcome=correct"
        val paused =
            synchronized(lock) {
                if (!ending) {
                    mutable.update {
                        it.copy(
                            phase = CallPhase.Paused,
                            focusedBlockId = blockId,
                            micMuted = true,
                        )
                    }
                }
                !ending
            }
        // Already ending: calls.md section 5 has no "ended" error, so answer as if the block were gone.
        if (!paused) return "error: unknown_block"
        host.bringIntoView(blockId)
        conversation.setMicMuted(true)
        return PAUSED_WAITING
    }

    /** Ends the session once: whoever comes first (tool, timer, learner, dropped connection) wins, the others do nothing. */
    private fun finish(
        reason: CallEndReason,
        error: CallError?,
        afterSpeech: Boolean = false,
    ) {
        val abortConnect: Boolean
        synchronized(lock) {
            if (ending) return
            ending = true
            this.afterSpeech = afterSpeech
            abortConnect = connecting
            mutable.update {
                it.copy(
                    phase = if (error != null) CallPhase.Error else CallPhase.Ended,
                    focusedBlockId = null,
                    endReason = if (error != null) null else reason,
                    error = error,
                )
            }
        }
        limitJob?.cancel()
        statusJob?.cancel()
        if (abortConnect) {
            // Connecting: tell the conversation to stop now (mic off); [start] sends the end request once the
            // connection has settled, so it carries the conversation id.
            scope.launch { runCatching { conversation.end(false) } }
        } else {
            // With no call id yet, [start] sends the end when the start answer arrives.
            launchEndOnce()
        }
    }

    private fun launchEndOnce() {
        val id =
            synchronized(lock) {
                val id = callId
                if (!ending || id == null || connecting || endLaunched) return
                endLaunched = true
                id
            }
        launchEnd(id)
    }

    private fun launchEnd(id: String) {
        endJob =
            scope.launch {
                try {
                    conversation.end(afterSpeech)
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    // The end request below is what matters.
                }
                val conversationId =
                    conversation.conversationId?.takeIf {
                        it.length in
                            1..CALL_CONVERSATION_ID_MAX_LENGTH
                    }
                sendEnd(id, conversationId)
            }
    }

    /** `calls.md` section 7.4: retried on network errors; the endpoint is idempotent; no retry on `call_unavailable`. */
    private suspend fun sendEnd(
        id: String,
        conversationId: String?,
    ) {
        var attempt = 0
        while (true) {
            when (val result = api.endCall(id, conversationId)) {
                is ApiResult.Success -> return
                is ApiResult.Failure -> if (!result.failure.isRetryable() || attempt >= endRetryDelays.size) return
            }
            delay(endRetryDelays[attempt++])
        }
    }

    private fun ApiFailure.isRetryable(): Boolean =
        when (this) {
            is ApiFailure.Network -> true
            is ApiFailure.Unexpected -> !isCallUnavailable && (httpStatus ?: 0) in 500..599
            else -> false
        }

    companion object {
        /** The block types that are exercises (`calls.md` section 5). */
        val ExerciseTypes =
            setOf("quiz_single", "quiz_multi", "fill_blank", "order_steps", "flashcard", "open_answer")

        val DefaultEndRetryDelays: List<Duration> = listOf(2.seconds, 5.seconds, 15.seconds, 30.seconds, 60.seconds)
    }
}
