package com.teachme.feature.lesson.call

import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.CallsApi
import com.teachme.core.model.isCallUnavailable
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.getAndUpdate
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull
import kotlin.time.Duration
import kotlin.time.Duration.Companion.minutes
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

/** The start_exercise result when the call pauses (voice-call spec, "Exercise pauses the call"). */
internal const val PAUSED_WAITING =
    "paused, waiting: end your turn now; " +
        "the outcome arrives as [exercise_result], and then you speak again"

/** What the teacher is told to do, appended to every `already_answered` result (same spec, "start_exercise refusals"). */
internal const val SAY_GOT_IT_RIGHT =
    "say in one short sentence that they got it right last time, then go on to the next block"

internal const val SAY_HOW_IT_WENT_NO_RETRY =
    "say in one short sentence how it went last time, with no solution " +
        "(one short hint on the method is allowed), then go on to the next block"

internal const val SAY_HOW_IT_WENT_OR_RETRY =
    "say in one short sentence how it went last time, with no solution, " +
        "then either call start_exercise on this block once more for one retry or go on to the next block"

/** For an open answer submitted without a grade: `already_answered outcome=pending retry=no`. */
internal const val SAY_NOT_GRADED_YET =
    "say in one short sentence that their answer is still waiting to be graded, then go on to the next block"

/** Appended to the `[exercise_result]` of a partial or wrong retry that followed an `already_answered` (same spec). */
internal const val SAY_STILL_NOT_RIGHT =
    "say kindly it is still not right, explain the key idea in one or two sentences without the solution, " +
        "then go on to the next block"

/** Who is heard right now (`lesson-call.md` section 3.2); drives the waveform and the status text. */
enum class CallSpeaker { None, Teacher, Learner }

/** What the call bar (#118) and the lesson view render. */
data class CallSessionState(
    val phase: CallPhase = CallPhase.Idle,
    /** The exercise the teacher sent the learner to (transient focus; not the learner's text highlights). */
    val focusedBlockId: String? = null,
    /** The microphone is off, whoever turned it off. */
    val micMuted: Boolean = false,
    /** [micMuted] because the app muted it for the pause on an exercise (`lesson-call.md` section 8), not the learner. */
    val micMutedByApp: Boolean = false,
    val speaker: CallSpeaker = CallSpeaker.None,
    /** The pause ended with the exercise result and the teacher has not spoken yet (`lesson-call.md` section 5.7). */
    val teacherCommenting: Boolean = false,
    val endReason: CallEndReason? = null,
    val error: CallError? = null,
    val maxDurationSeconds: Int? = null,
    /** The `nowMillis` clock when the conversation connected: the 30 minutes count from here. */
    val connectedAtMillis: Long? = null,
    /** Paused: the 10-minute guard fired and the teacher asks whether the learner wants to go on (the mic is open). */
    val pauseCheckAsked: Boolean = false,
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
    private val silenceCheckAfter: Duration = SILENCE_CHECK_AFTER,
    private val silenceTimeoutAfter: Duration = SILENCE_TIMEOUT_AFTER,
    private val pauseCheckAfter: Duration = PAUSE_CHECK_AFTER,
    private val pauseTimeoutAfter: Duration = PAUSE_TIMEOUT_AFTER,
    private val guardEndFallback: Duration = GUARD_END_FALLBACK,
    private val connectTimeout: Duration = CONNECT_TIMEOUT,
) {
    private val mutable = MutableStateFlow(CallSessionState())
    val state: StateFlow<CallSessionState> = mutable.asStateFlow()

    /** Output level of the teacher's audio, 0..1: the bar's waveform while the teacher speaks. */
    val teacherLevel: StateFlow<Float> get() = conversation.teacherLevel

    /** Voice activity of the learner, 0..1: the bar's waveform while the learner speaks (not shown when muted). */
    val learnerLevel: StateFlow<Float> get() = conversation.learnerLevel

    private val closed = MutableStateFlow(false)

    /** True once nothing of this call can be heard or recorded any more: the teacher's goodbye has finished too. */
    val audioClosed: StateFlow<Boolean> = closed.asStateFlow()

    private val lock = Any()
    private var started = false
    private var ending = false

    /** True while [VoiceConversation.connect] runs: the end request waits until the connection has settled. */
    private var connecting = false
    private var endLaunched = false
    private var callId: String? = null

    /** Exercise blocks `start_exercise` already answered for in this call. Guarded by [lock]. */
    private val askedBlocks = mutableSetOf<String>()

    /** Blocks answered `already_answered` with a retry on offer in this call. Guarded by [lock]. */
    private val retryOfferedBlocks = mutableSetOf<String>()
    private var afterSpeech = false
    private var limitJob: Job? = null

    /** `[time_limit]` was sent: the teacher only says goodbye now. Guarded by [lock]. */
    private var timeLimitReached = false

    /** The silence guard (Active) or the paused guard (Paused): never both, so one job. Guarded by [lock]. */
    private var guardJob: Job? = null

    /** The `*_timeout` message was sent: the teacher is saying goodbye, speech no longer restarts the guard. */
    private var guardTimedOut = false
    private var statusJob: Job? = null
    private var speakerJob: Job? = null

    /** The learner's own mic choice before the app muted for a pause; null when none is waiting to be restored. */
    private var micBeforePause: Boolean? = null
    private var lastMode = VoiceMode.Listening
    private var lastLearnerLevel = 0f
    private var endJob: Job? = null
    private var commentingJob: Job? = null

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
                    closed.value = true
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
        // The teacher's opening turn may bring a tool before the session is Active: it waits until then.
        val settled = CompletableDeferred<Unit>()
        val opened =
            try {
                withTimeoutOrNull(connectTimeout) {
                    conversation.connect(call.callId) { name, parameters ->
                        settled.await()
                        onTool(name, parameters)
                    }
                }
            } catch (e: CancellationException) {
                connectFailed()
                throw e
            } catch (_: Exception) {
                null
            }
        if (opened == null) {
            connectFailed()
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
        settled.complete(Unit)
        if (!proceed) {
            // Ended while connecting: the conversation is closed (or closing) now; send the end request once.
            launchEndOnce()
            return
        }
        speakerJob =
            scope.launch {
                combine(conversation.mode, conversation.learnerLevel) { mode, level -> mode to level }
                    .collect { (mode, level) ->
                        lastMode = mode
                        lastLearnerLevel = level
                        recomputeSpeaker()
                    }
            }
        statusJob =
            scope.launch {
                conversation.status.collect {
                    if (it == VoiceStatus.Disconnected) finish(CallEndReason.LearnerRequest, CallError.ConnectionLost)
                }
            }
        limitJob =
            scope.launch {
                // Counted from the connection, pauses included.
                delay(call.maxDurationSeconds.seconds)
                if (!markTimeLimit()) return@launch
                sendGuardMessage(TIME_LIMIT)
                // The teacher ends with end_call, which cancels this job; if it does not, the app ends.
                delay(guardEndFallback)
                finish(CallEndReason.TimeLimit, error = null)
            }
        startSilenceGuard()
    }

    /** The conversation did not open (or not in time): the call exists on the backend and is closed. */
    private fun connectFailed() {
        synchronized(lock) { connecting = false }
        finish(CallEndReason.LearnerRequest, CallError.StartFailed)
        launchEndOnce()
    }

    /** The learner's «End call» (or any caller that ends the call now). Safe to call any number of times. */
    fun end(reason: CallEndReason = CallEndReason.LearnerRequest) = finish(reason, error = null)

    /**
     * Cuts off a goodbye still playing after the teacher's `end_call`, when the learner calls again or leaves the
     * lesson. No-op otherwise.
     */
    fun hangUp() {
        if (!synchronized(lock) { ending && afterSpeech }) return
        scope.launch { runCatching { conversation.end(false) } }
    }

    /** Waits for the end request to be done (or given up). For tests and for a screen that must not leave before. */
    suspend fun awaitEnd() {
        endJob?.join()
    }

    /**
     * The learner's mic switch (also valid while connecting: the adapter applies it once the audio starts). A choice
     * made during a pause is the learner's: it stays after the pause ([restoreMicAfterPause] leaves it alone).
     */
    fun setMicMuted(muted: Boolean) {
        // The hardware call stays under the lock with the state, so the last choice in state is the last on the mic.
        synchronized(lock) {
            micBeforePause = null
            mutable.update { it.copy(micMuted = muted, micMutedByApp = false) }
            conversation.setMicMuted(muted)
        }
        recomputeSpeaker()
    }

    /**
     * Gives the mic back to what the learner had chosen before the pause (`lesson-call.md` section 8). Does nothing
     * when the learner touched the switch during the pause or when the app did not mute.
     */
    fun restoreMicAfterPause() {
        synchronized(lock) {
            val before = micBeforePause ?: return
            micBeforePause = null
            mutable.update { it.copy(micMuted = before, micMutedByApp = false) }
            conversation.setMicMuted(before)
        }
        recomputeSpeaker()
    }

    private fun recomputeSpeaker() {
        val previous =
            mutable.getAndUpdate {
                if (it.phase != CallPhase.Active && it.phase != CallPhase.Paused) {
                    it
                } else {
                    val speaker = callSpeakerOf(lastMode, lastLearnerLevel, it.micMuted)
                    it.copy(
                        speaker = speaker,
                        teacherCommenting = it.teacherCommenting && speaker == CallSpeaker.None,
                    )
                }
            }
        val before = previous.speaker
        // The same definition of "learner speech" as the bar, so the timers and the bar agree. The window restarts
        // when the learner starts speaking and again when they stop (it counts from the end of the speech), not on
        // every level sample in between.
        val after = mutable.value.speaker
        if ((before == CallSpeaker.Learner) != (after == CallSpeaker.Learner)) onLearnerSpeech()
    }

    /** Learner speech restarts the guard window, unless the teacher already got the `*_timeout` message. */
    private fun onLearnerSpeech() {
        val s = mutable.value
        when (s.phase) {
            CallPhase.Active -> startSilenceGuard(onlyIfNotTimedOut = true)
            CallPhase.Paused -> if (s.pauseCheckAsked) startPauseGuard(s.focusedBlockId, onlyIfNotTimedOut = true)
            else -> Unit
        }
    }

    /** Starts (or restarts) the silence window: check after 2 min, timeout 1 min later, then the fallback end. */
    private fun startSilenceGuard(onlyIfNotTimedOut: Boolean = false) {
        synchronized(lock) {
            if (ending || timeLimitReached || mutable.value.phase != CallPhase.Active) return
            if (onlyIfNotTimedOut && guardTimedOut) return
            guardJob?.cancel()
            guardTimedOut = false
            guardJob =
                scope.launch {
                    delay(silenceCheckAfter)
                    if (!guardStillOn(CallPhase.Active)) return@launch
                    sendGuardMessage(SILENCE_CHECK)
                    delay(silenceTimeoutAfter)
                    if (!markTimedOut(CallPhase.Active)) return@launch
                    sendGuardMessage(SILENCE_TIMEOUT)
                    delay(guardEndFallback)
                    finish(CallEndReason.Silence, error = null)
                }
        }
    }

    /**
     * Starts (or restarts) the paused guard for [blockId]: after 10 min the mic opens and the teacher asks whether to
     * go on (the phase stays Paused); 1 min later it gets the timeout, then the fallback end.
     */
    private fun startPauseGuard(
        blockId: String?,
        onlyIfNotTimedOut: Boolean = false,
    ) {
        blockId ?: return
        synchronized(lock) {
            if (ending || timeLimitReached || mutable.value.phase != CallPhase.Paused) return
            if (onlyIfNotTimedOut && guardTimedOut) return
            guardJob?.cancel()
            guardTimedOut = false
            mutable.update { it.copy(pauseCheckAsked = false) }
            guardJob =
                scope.launch {
                    delay(pauseCheckAfter)
                    if (!openMicForPauseCheck()) return@launch
                    recomputeSpeaker()
                    sendGuardMessage("$PAUSE_CHECK block=$blockId")
                    delay(pauseTimeoutAfter)
                    if (!markTimedOut(CallPhase.Paused)) return@launch
                    sendGuardMessage("$PAUSE_TIMEOUT block=$blockId")
                    delay(guardEndFallback)
                    finish(CallEndReason.PausedTimeout, error = null)
                }
        }
    }

    /** The limit is reached: the abandonment guards stop, so only the goodbye or its fallback ends the call. */
    private fun markTimeLimit(): Boolean =
        synchronized(lock) {
            if (!ending) {
                timeLimitReached = true
                guardJob?.cancel()
            }
            !ending
        }

    private fun guardStillOn(phase: CallPhase): Boolean = synchronized(lock) { !ending && mutable.value.phase == phase }

    private fun markTimedOut(phase: CallPhase): Boolean =
        synchronized(lock) {
            val on = !ending && mutable.value.phase == phase
            if (on) guardTimedOut = true
            on
        }

    /**
     * `lesson-call.md` section 15.8: the app opens the mic for the teacher's question. It keeps [micBeforePause], so
     * the learner's own choice is still restored when the exercise ends; it does not go through [setMicMuted], which
     * would make the open mic the learner's choice.
     */
    private fun openMicForPauseCheck(): Boolean =
        synchronized(lock) {
            val on = !ending && mutable.value.phase == CallPhase.Paused
            if (on) {
                mutable.update { it.copy(micMuted = false, micMutedByApp = false, pauseCheckAsked = true) }
                // Under the same lock as the state: a learner's mute tap is ordered either before or after this.
                conversation.setMicMuted(false)
            }
            on
        }

    /** A guard message is the teacher's cue; if it cannot be sent the timers go on (the next stage still runs). */
    private suspend fun sendGuardMessage(text: String) {
        try {
            conversation.sendUserMessage(text)
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            // The teacher misses one message; the guard keeps its schedule.
        }
    }

    suspend fun sendUserMessage(text: String) = conversation.sendUserMessage(text)

    /**
     * The learner's final outcome on the exercise the call is paused on (`calls.md` section 6.1): clears the paused
     * state (the ring fades), sends [message] once, then gives the mic back. Only the first call while paused does
     * anything, so the result is never sent twice; a call that is not paused (ended, or already resumed) is ignored.
     * A partial or wrong [outcome] on a retry after `already_answered` adds [SAY_STILL_NOT_RIGHT] to [message].
     */
    suspend fun resumeFromPause(
        message: String,
        outcome: ExerciseResultOutcome? = null,
    ) {
        var sent = message
        val resumed =
            synchronized(lock) {
                // Past the limit the teacher is saying goodbye: a late result must not restart the lesson.
                if (ending || timeLimitReached || mutable.value.phase != CallPhase.Paused) {
                    false
                } else {
                    val missed =
                        outcome == ExerciseResultOutcome.Wrong || outcome == ExerciseResultOutcome.Partial
                    if (missed && mutable.value.focusedBlockId in retryOfferedBlocks) {
                        sent = "$message: $SAY_STILL_NOT_RIGHT"
                    }
                    mutable.update {
                        it.copy(
                            phase = CallPhase.Active,
                            focusedBlockId = null,
                            teacherCommenting = true,
                            pauseCheckAsked = false,
                        )
                    }
                    true
                }
            }
        if (!resumed) return
        startSilenceGuard()
        // The teacher may stay silent: the "commenting" state does not outlast the timeout.
        commentingJob?.cancel()
        commentingJob =
            scope.launch {
                delay(TEACHER_COMMENTING_TIMEOUT)
                mutable.update { it.copy(teacherCommenting = false) }
            }
        try {
            conversation.sendUserMessage(sent)
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            // The teacher misses one message; the learner can still talk to it.
            mutable.update { it.copy(teacherCommenting = false) }
        } finally {
            // Only after the message: learner speech must not reach the teacher before the result (calls.md 6.1).
            restoreMicAfterPause()
        }
    }

    private suspend fun onTool(
        name: String,
        parameters: Map<String, String>,
    ): String {
        val blockId = parameters["block_id"].orEmpty()
        return when (name) {
            "show_block" -> showBlock(blockId)
            "start_exercise" -> startExercise(blockId)
            "end_call" -> {
                val limit = synchronized(lock) { timeLimitReached }
                val reason = if (limit) CallEndReason.TimeLimit else CallEndReason.fromWire(parameters["reason"])
                finish(reason, error = null, afterSpeech = true)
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
        val earlier = synchronized(lock) { earlierResultAnswer(blockId, block) }
        if (earlier != null) return earlier
        val paused =
            synchronized(lock) {
                val open = !ending && !timeLimitReached
                if (open) {
                    // Remember the learner's own choice, unless the app already muted for an earlier pause.
                    if (!mutable.value.micMutedByApp && micBeforePause == null) {
                        micBeforePause = mutable.value.micMuted
                    }
                    host.onPauseStarted(blockId)
                    mutable.update {
                        it.copy(
                            phase = CallPhase.Paused,
                            focusedBlockId = blockId,
                            teacherCommenting = false,
                            micMuted = true,
                            micMutedByApp = true,
                            pauseCheckAsked = false,
                        )
                    }
                    conversation.setMicMuted(true)
                }
                open
            }
        if (paused) startPauseGuard(blockId)
        // Already ending: calls.md section 5 has no "ended" error, so answer as if the block were gone.
        if (!paused) return "error: unknown_block"
        host.bringIntoView(blockId)
        return PAUSED_WAITING
    }

    /**
     * The answer of `start_exercise` for a block that already has a final result, or null when the call has to pause.
     * A block that takes no new attempt never pauses, since that pause could not end. Otherwise only the first request
     * is turned down: asking again, also after its [exercise_result], is the teacher sending the learner back to retry.
     * Guarded by [lock].
     */
    private fun earlierResultAnswer(
        blockId: String,
        block: CallBlockInfo,
    ): String? {
        if (ending) return null
        // Recorded also without a result: that request pauses, and the next one follows its [exercise_result].
        val first = askedBlocks.add(blockId)
        val outcome = block.lastOutcome ?: return null
        val noRetry = !block.canTakeNewAttempt
        if (!noRetry && !first) return null
        val instruction =
            when {
                outcome == ExerciseResultOutcome.Correct -> SAY_GOT_IT_RIGHT
                outcome == ExerciseResultOutcome.Pending -> SAY_NOT_GRADED_YET
                noRetry -> SAY_HOW_IT_WENT_NO_RETRY
                else -> SAY_HOW_IT_WENT_OR_RETRY
            }
        if (!noRetry && outcome != ExerciseResultOutcome.Correct) retryOfferedBlocks.add(blockId)
        val retry = if (noRetry) " retry=no" else ""
        return "already_answered outcome=${outcome.wire}$retry: $instruction"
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
                    speaker = CallSpeaker.None,
                    teacherCommenting = false,
                    pauseCheckAsked = false,
                    endReason = if (error != null) null else reason,
                    error = error,
                )
            }
        }
        limitJob?.cancel()
        synchronized(lock) { guardJob?.cancel() }
        statusJob?.cancel()
        speakerJob?.cancel()
        if (abortConnect) {
            // Connecting: tell the conversation to stop now (mic off); [start] sends the end request once the
            // connection has settled.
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
                } finally {
                    closed.value = true
                }
                sendEnd(id)
            }
    }

    /** `calls.md` section 7.4: retried on network errors; the endpoint is idempotent; no retry on `call_unavailable`. */
    private suspend fun sendEnd(id: String) {
        var attempt = 0
        while (true) {
            when (val result = api.endCall(id)) {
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
        /** How long the bar waits for the teacher to start commenting on the result (`lesson-call.md` section 5.7). */
        val TEACHER_COMMENTING_TIMEOUT: Duration = 8.seconds

        /** The block types that are exercises (`calls.md` section 5). */
        val ExerciseTypes =
            setOf("quiz_single", "quiz_multi", "fill_blank", "order_steps", "flashcard", "open_answer")

        /** Without learner speech: the teacher is asked to check in (`calls.md` section 6.2). */
        val SILENCE_CHECK_AFTER: Duration = 2.minutes

        /** After the check, still no learner speech: the teacher says goodbye. */
        val SILENCE_TIMEOUT_AFTER: Duration = 1.minutes

        /** Paused on an exercise this long: the mic opens and the teacher asks whether to go on. */
        val PAUSE_CHECK_AFTER: Duration = 10.minutes

        /** After the pause check, still no learner speech: the teacher says goodbye. */
        val PAUSE_TIMEOUT_AFTER: Duration = 1.minutes

        /** The app ends the call itself if it is still open this long after `[time_limit]` or a `*_timeout` message. */
        val GUARD_END_FALLBACK: Duration = 20.seconds

        /** The connection that is not open after this long is a failed start. */
        val CONNECT_TIMEOUT: Duration = 20.seconds

        const val TIME_LIMIT = "[time_limit]"
        const val SILENCE_CHECK = "[silence_check]"
        const val SILENCE_TIMEOUT = "[silence_timeout]"
        const val PAUSE_CHECK = "[pause_check]"
        const val PAUSE_TIMEOUT = "[pause_timeout]"

        val DefaultEndRetryDelays: List<Duration> = listOf(2.seconds, 5.seconds, 15.seconds, 30.seconds, 60.seconds)
    }
}
