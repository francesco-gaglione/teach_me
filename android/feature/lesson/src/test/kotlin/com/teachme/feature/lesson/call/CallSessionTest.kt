package com.teachme.feature.lesson.call

import com.teachme.core.model.ApiError
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.CallAvailability
import com.teachme.core.model.CallEnd
import com.teachme.core.model.CallStart
import com.teachme.core.model.CallsApi
import com.teachme.core.model.UnreachableReason
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.currentTime
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant
import kotlin.time.Duration.Companion.hours
import kotlin.time.Duration.Companion.seconds

private class FakeCallsApi : CallsApi {
    var startResult: ApiResult<CallStart> = ApiResult.Success(sampleStart())
    val endResults = ArrayDeque<ApiResult<CallEnd>>()
    val starts = mutableListOf<String>()
    val ends = mutableListOf<String>()
    var startGate: CompletableDeferred<Unit>? = null

    override suspend fun availability(): ApiResult<CallAvailability> = ApiResult.Success(CallAvailability.Unavailable)

    override suspend fun startCall(lessonId: String): ApiResult<CallStart> {
        starts += lessonId
        startGate?.await()
        return startResult
    }

    override suspend fun endCall(callId: String): ApiResult<CallEnd> {
        ends += callId
        return endResults.removeFirstOrNull() ?: ApiResult.Success(CallEnd(callId, 10, 1, 120, false))
    }
}

private fun sampleStart(max: Int = 1800) =
    CallStart(
        callId = "call-1",
        startedAt = Instant.parse("2026-12-16T18:02:11.204Z"),
        maxDurationSeconds = max,
        minutesUsedThisMonth = 0,
        monthlyThresholdMinutes = 120,
        overThreshold = false,
    )

private class FakeConversation : VoiceConversation {
    override val status = MutableStateFlow(VoiceStatus.Idle)
    override val mode = MutableStateFlow(VoiceMode.Listening)
    override val learnerLevel = MutableStateFlow(0f)
    var connectError: Exception? = null
    var connectGate: CompletableDeferred<Unit>? = null
    val events = mutableListOf<String>()
    var connected: Pair<String, ClientToolHandler>? = null
    val muted = mutableListOf<Boolean>()
    val messages = mutableListOf<String>()
    val ended = mutableListOf<Boolean>()

    /** Mic switches and messages in the order they happened: "mute=true", "message=...". */
    val ordered = mutableListOf<String>()
    var sendError: Exception? = null

    override suspend fun connect(
        callId: String,
        tools: ClientToolHandler,
    ) {
        events += "connect-start"
        connectGate?.await()
        connectError?.let { throw it }
        events += "connect-done"
        connected = callId to tools
        status.value = VoiceStatus.Connected
    }

    override fun setMicMuted(muted: Boolean) {
        this.muted += muted
        ordered += "mute=$muted"
    }

    override suspend fun sendUserMessage(text: String) {
        ordered += "message=$text"
        sendError?.let { throw it }
        messages += text
    }

    override suspend fun end(afterSpeech: Boolean) {
        events += "end"
        ended += afterSpeech
        status.value = VoiceStatus.Disconnected
    }

    suspend fun tool(
        name: String,
        vararg params: Pair<String, String>,
    ) = connected!!.second.onClientTool(name, params.toMap())
}

private class FakeHost(
    var completed: Boolean = false,
    val blocks: Map<String, CallBlockInfo> =
        mapOf(
            "h1" to CallBlockInfo("heading", null, canTakeNewAttempt = false),
            "q1" to CallBlockInfo("quiz_single", null, canTakeNewAttempt = false),
            "q2" to CallBlockInfo("fill_blank", ExerciseResultOutcome.Correct, canTakeNewAttempt = false),
            "q3" to CallBlockInfo("fill_blank", ExerciseResultOutcome.Wrong, canTakeNewAttempt = true),
            "q4" to CallBlockInfo("quiz_multi", ExerciseResultOutcome.Partial, canTakeNewAttempt = true),
            "q5" to CallBlockInfo("open_answer", ExerciseResultOutcome.Partial, canTakeNewAttempt = false),
            "q6" to CallBlockInfo("flashcard", ExerciseResultOutcome.Correct, canTakeNewAttempt = true),
        ),
) : CallLessonHost {
    val shown = mutableListOf<String>()
    override val lessonCompleted get() = completed

    override fun block(blockId: String) = blocks[blockId]

    override fun bringIntoView(blockId: String) {
        shown += blockId
    }
}

@OptIn(ExperimentalCoroutinesApi::class)
class CallSessionTest {
    private class Rig(
        val scope: TestScope,
        guards: Boolean = false,
    ) {
        val api = FakeCallsApi()
        val conv = FakeConversation()
        val host = FakeHost()
        val session =
            CallSession(
                api,
                conv,
                scope.backgroundScope,
                nowMillis = { scope.currentTime },
                // The abandonment guards would end the long-running tests below: they are off unless asked for.
                silenceCheckAfter = if (guards) CallSession.SILENCE_CHECK_AFTER else OFF,
                silenceTimeoutAfter = if (guards) CallSession.SILENCE_TIMEOUT_AFTER else OFF,
                pauseCheckAfter = if (guards) CallSession.PAUSE_CHECK_AFTER else OFF,
                pauseTimeoutAfter = if (guards) CallSession.PAUSE_TIMEOUT_AFTER else OFF,
            ).also { it.attachHost(host) }
    }

    /** Background-scope work (retry delays) is not run by advanceUntilIdle: move the clock instead. */
    private fun TestScope.settle() {
        advanceTimeBy(300.seconds)
        runCurrent()
    }

    private fun TestScope.rig() = Rig(this)

    private fun TestScope.guardRig() = Rig(this, guards = true)

    /** Moves the virtual clock by [seconds] and runs what is due at the new time. */
    private fun TestScope.pass(seconds: Int) {
        advanceTimeBy(seconds.seconds)
        runCurrent()
    }

    /** The learner says something: voice activity above the shared threshold, then back to quiet. */
    private fun TestScope.learnerSpeaks(r: Rig) {
        r.conv.learnerLevel.value = 0.9f
        runCurrent()
        r.conv.learnerLevel.value = 0f
        runCurrent()
    }

    private suspend fun Rig.started(): Rig {
        session.start("lesson-1")
        return this
    }

    @Test
    fun startConnectsWithTheCallId() =
        runTest {
            val r = rig().started()
            assertEquals(listOf("lesson-1"), r.api.starts)
            assertEquals("call-1", r.conv.connected!!.first)
            assertEquals(CallPhase.Active, r.session.state.value.phase)
            assertEquals(1800, r.session.state.value.maxDurationSeconds)
        }

    @Test
    fun startFailureUnavailableSendsNoEnd() =
        runTest {
            val r = rig()
            r.api.startResult =
                ApiResult.Failure(ApiFailure.Unexpected(503, ApiError("call_unavailable")))
            r.session.start("lesson-1")
            settle()
            assertEquals(CallError.Unavailable, r.session.state.value.error)
            assertEquals(CallPhase.Error, r.session.state.value.phase)
            assertEquals(0, r.api.ends.size)
        }

    @Test
    fun connectFailureEndsTheCall() =
        runTest {
            val r = rig()
            r.conv.connectError = IllegalStateException("boom")
            r.session.start("lesson-1")
            settle()
            assertEquals(CallError.StartFailed, r.session.state.value.error)
            assertEquals(listOf("call-1"), r.api.ends)
        }

    @Test
    fun connectionNotOpenAfterTwentySecondsIsAnError() =
        runTest {
            val r = rig()
            r.conv.connectGate = CompletableDeferred()
            launch { r.session.start("lesson-1") }
            pass(19)
            assertEquals(CallPhase.Connecting, r.session.state.value.phase)
            pass(1)
            assertEquals(CallPhase.Error, r.session.state.value.phase)
            assertEquals(CallError.StartFailed, r.session.state.value.error)
            r.session.awaitEnd()
            assertEquals(1, r.api.ends.size)
        }

    @Test
    fun hangUpCutsTheGoodbyeAfterEndCall() =
        runTest {
            val r = rig().started()
            r.conv.tool("end_call")
            r.session.hangUp()
            runCurrent()
            assertEquals(listOf(true, false), r.conv.ended)
            assertEquals(1, r.api.ends.size)
        }

    @Test
    fun hangUpDoesNothingUnlessSayingGoodbye() =
        runTest {
            val r = rig().started()
            r.session.hangUp()
            runCurrent()
            assertEquals(emptyList<Boolean>(), r.conv.ended)
            assertEquals(CallPhase.Active, r.session.state.value.phase)
            r.session.end()
            r.session.hangUp()
            runCurrent()
            assertEquals(listOf(false), r.conv.ended)
        }

    @Test
    fun showBlock() =
        runTest {
            val r = rig().started()
            assertEquals("ok", r.conv.tool("show_block", "block_id" to "h1"))
            assertEquals(listOf("h1"), r.host.shown)
            assertEquals("error: unknown_block", r.conv.tool("show_block", "block_id" to "nope"))
            assertEquals("error: unknown_block", r.conv.tool("show_block"))
            assertEquals(listOf("h1"), r.host.shown)
        }

    @Test
    fun startExercisePausesAndMutes() =
        runTest {
            val r = rig().started()
            assertEquals(PAUSED_WAITING, r.conv.tool("start_exercise", "block_id" to "q1"))
            assertEquals(CallPhase.Paused, r.session.state.value.phase)
            assertEquals("q1", r.session.state.value.focusedBlockId)
            assertEquals(listOf("q1"), r.host.shown)
            assertEquals(listOf(true), r.conv.muted)
        }

    @Test
    fun startExerciseReportsAnEarlierWrongOneThenPausesOnRetry() =
        runTest {
            val r = rig().started()
            assertEquals(
                "already_answered outcome=wrong: say in one short sentence " +
                    "how it went last time, with no solution, then either call " +
                    "start_exercise on this block once more for one retry or go on to the next block",
                r.conv.tool("start_exercise", "block_id" to "q3"),
            )
            assertEquals(CallPhase.Active, r.session.state.value.phase)
            assertEquals(emptyList<Boolean>(), r.conv.muted)
            assertEquals(emptyList<String>(), r.host.shown)
            assertEquals(PAUSED_WAITING, r.conv.tool("start_exercise", "block_id" to "q3"))
            assertEquals(CallPhase.Paused, r.session.state.value.phase)
        }

    @Test
    fun resultOfAMissedRetryAfterAlreadyAnsweredCarriesTheInstruction() =
        runTest {
            val r = rig().started()
            val instruction =
                ": say kindly it is still not right, explain the key idea in one or two sentences " +
                    "without the solution, then go on to the next block"
            listOf(
                Triple("q3", ExerciseResultOutcome.Wrong, instruction),
                Triple("q4", ExerciseResultOutcome.Partial, instruction),
                Triple("q3", ExerciseResultOutcome.Correct, ""),
                Triple("q4", ExerciseResultOutcome.Pending, ""),
                // Never answered before the call: no already_answered, so no instruction.
                Triple("q1", ExerciseResultOutcome.Wrong, ""),
            ).forEach { (block, outcome, suffix) ->
                if (r.conv.tool("start_exercise", "block_id" to block) != PAUSED_WAITING) {
                    assertEquals(PAUSED_WAITING, r.conv.tool("start_exercise", "block_id" to block))
                }
                r.session.resumeFromPause("[exercise_result] $block", outcome)
                assertEquals("[exercise_result] $block$suffix", r.conv.messages.last())
            }
        }

    @Test
    fun aMissedRetryAfterACorrectEarlierResultCarriesNoInstruction() =
        runTest {
            val r = rig().started()
            val earlier = r.conv.tool("start_exercise", "block_id" to "q6")
            assertEquals("already_answered outcome=correct: $SAY_GOT_IT_RIGHT", earlier)
            assertEquals(PAUSED_WAITING, r.conv.tool("start_exercise", "block_id" to "q6"))
            r.session.resumeFromPause("[exercise_result] q6", ExerciseResultOutcome.Wrong)
            assertEquals("[exercise_result] q6", r.conv.messages.last())
        }

    @Test
    fun startExerciseNeverPausesOnABlockThatTakesNoNewAttempt() =
        runTest {
            val r = rig().started()
            repeat(2) {
                assertEquals(
                    "already_answered outcome=partial retry=no: say in one short sentence " +
                        "how it went last time, with no solution (one short hint on the method is allowed), " +
                        "then go on to the next block",
                    r.conv.tool("start_exercise", "block_id" to "q5"),
                )
            }
            assertEquals(CallPhase.Active, r.session.state.value.phase)
            assertEquals(emptyList<Boolean>(), r.conv.muted)
            assertEquals(emptyList<String>(), r.host.shown)
            r.conv.tool("end_call")
            assertEquals("error: unknown_block", r.conv.tool("start_exercise", "block_id" to "q5"))
        }

    @Test
    fun startExerciseReportsAnEarlierPartialOne() =
        runTest {
            val r = rig().started()
            assertEquals(
                "already_answered outcome=partial: say in one short sentence " +
                    "how it went last time, with no solution, then either call " +
                    "start_exercise on this block once more for one retry or go on to the next block",
                r.conv.tool("start_exercise", "block_id" to "q4"),
            )
            assertEquals(CallPhase.Active, r.session.state.value.phase)
        }

    @Test
    fun startExerciseErrorBranchesDoNotPause() =
        runTest {
            val r = rig().started()
            assertEquals("error: unknown_block", r.conv.tool("start_exercise", "block_id" to "nope"))
            assertEquals("error: not_an_exercise", r.conv.tool("start_exercise", "block_id" to "h1"))
            assertEquals(
                "already_answered outcome=correct retry=no: say in one short sentence that they got it right " +
                    "last time, then go on to the next block",
                r.conv.tool("start_exercise", "block_id" to "q2"),
            )
            r.host.completed = true
            assertEquals("error: lesson_completed", r.conv.tool("start_exercise", "block_id" to "q1"))
            assertEquals("error: not_an_exercise", r.conv.tool("start_exercise", "block_id" to "h1"))
            assertEquals(CallPhase.Active, r.session.state.value.phase)
            assertNull(r.session.state.value.focusedBlockId)
            assertEquals(emptyList<Boolean>(), r.conv.muted)
            assertEquals(emptyList<String>(), r.host.shown)
        }

    @Test
    fun unknownToolIsAnError() =
        runTest {
            val r = rig().started()
            assertEquals("error: unknown_tool", r.conv.tool("dance"))
        }

    @Test
    fun endCallReturnsOkEndsAfterSpeechAndSendsOnce() =
        runTest {
            val r = rig().started()
            assertEquals("ok", r.conv.tool("end_call", "reason" to "lesson_finished"))
            r.session.awaitEnd()
            assertEquals(listOf(true), r.conv.ended)
            assertEquals(listOf("call-1"), r.api.ends)
            assertEquals(CallPhase.Ended, r.session.state.value.phase)
            assertEquals(CallEndReason.LessonFinished, r.session.state.value.endReason)
        }

    @Test
    fun concurrentEndTriggersSendOneRequest() =
        runTest {
            val r = rig().started()
            r.conv.tool("end_call", "reason" to "silence")
            r.session.end()
            r.conv.status.value = VoiceStatus.Disconnected
            advanceTimeBy(1800.seconds)
            settle()
            assertEquals(1, r.api.ends.size)
            assertEquals(CallEndReason.Silence, r.session.state.value.endReason)
        }

    @Test
    fun timeLimitEndsAfterThirtyMinutesFromConnection() =
        runTest {
            val r = rig()
            r.api.startResult = ApiResult.Success(sampleStart(max = 1800))
            advanceTimeBy(5_000)
            r.session.start("lesson-1")
            assertEquals(5_000L, r.session.state.value.connectedAtMillis)
            advanceTimeBy(1799.seconds)
            runCurrent()
            assertEquals(CallPhase.Active, r.session.state.value.phase)
            assertEquals(0, r.api.ends.size)
            advanceTimeBy(1.seconds)
            runCurrent()
            // At the limit the teacher is asked to say goodbye; the call is still open.
            assertEquals(listOf(CallSession.TIME_LIMIT), r.conv.messages)
            assertEquals(CallPhase.Active, r.session.state.value.phase)
            assertEquals(0, r.api.ends.size)
        }

    @Test
    fun withoutAGoodbyeTheAppEndsTwentySecondsAfterTheTimeLimit() =
        runTest {
            val r = rig().started()
            pass(1800)
            pass(19)
            assertEquals(CallPhase.Active, r.session.state.value.phase)
            pass(1)
            assertEquals(CallPhase.Ended, r.session.state.value.phase)
            assertEquals(CallEndReason.TimeLimit, r.session.state.value.endReason)
            assertEquals(listOf("call-1"), r.api.ends)
            assertEquals(listOf(false), r.conv.ended)
        }

    @Test
    fun theTeachersGoodbyeEndsTheCallAsATimeLimitAndCancelsTheFallback() =
        runTest {
            val r = rig().started()
            pass(1800)
            r.conv.tool("end_call", "reason" to "learner_request")
            runCurrent()
            assertEquals(CallEndReason.TimeLimit, r.session.state.value.endReason)
            settle()
            assertEquals(listOf(true), r.conv.ended)
            assertEquals(listOf("call-1"), r.api.ends)
        }

    @Test
    fun timeLimitStillCountsWhilePaused() =
        runTest {
            val r = rig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            pass(1800)
            assertEquals(listOf(CallSession.TIME_LIMIT), r.conv.messages)
            // A result arriving during the goodbye does not restart the lesson.
            r.session.resumeFromPause("[exercise_result] block=q1")
            assertEquals(listOf(CallSession.TIME_LIMIT), r.conv.messages)
            pass(20)
            assertEquals(CallPhase.Ended, r.session.state.value.phase)
            assertEquals(1, r.api.ends.size)
        }

    @Test
    fun noGuardOrExerciseStartsDuringTheGoodbye() =
        runTest {
            val r = guardRig()
            // The silence check would fall 10 seconds after the limit.
            r.api.startResult = ApiResult.Success(sampleStart(max = 110))
            r.session.start("lesson-1")
            pass(110)
            assertEquals("error: unknown_block", r.conv.tool("start_exercise", "block_id" to "q1"))
            learnerSpeaks(r)
            pass(19)
            assertEquals(listOf(CallSession.TIME_LIMIT), r.conv.messages)
            pass(1)
            assertEquals(CallEndReason.TimeLimit, r.session.state.value.endReason)
        }

    @Test
    fun endRequestRetriedOnNetworkError() =
        runTest {
            val r = rig().started()
            val net = ApiResult.Failure(ApiFailure.Network(UnreachableReason.Timeout))
            r.api.endResults += net
            r.api.endResults += net
            r.session.end()
            settle()
            assertEquals(3, r.api.ends.size)
            assertEquals(
                1,
                r.api.ends
                    .map { it }
                    .distinct()
                    .size,
            )
        }

    @Test
    fun endRequestNotRetriedOnCallUnavailable() =
        runTest {
            val r = rig().started()
            r.api.endResults += ApiResult.Failure(ApiFailure.Unexpected(503, ApiError("call_unavailable")))
            r.session.end()
            settle()
            assertEquals(1, r.api.ends.size)
        }

    @Test
    fun endRequestRetriesAreBounded() =
        runTest {
            val r = rig().started()
            repeat(50) { r.api.endResults += ApiResult.Failure(ApiFailure.Network(UnreachableReason.Other)) }
            r.session.end()
            settle()
            assertEquals(1 + CallSession.DefaultEndRetryDelays.size, r.api.ends.size)
        }

    @Test
    fun endWhileStartIsInFlightClosesTheCall() =
        runTest {
            val r = rig()
            r.api.startGate = CompletableDeferred()
            val starting = async { r.session.start("lesson-1") }
            runCurrent()
            r.session.end()
            assertEquals(0, r.api.ends.size)
            r.api.startGate!!.complete(Unit)
            starting.await()
            settle()
            assertEquals(listOf("call-1"), r.api.ends)
            assertNull(r.conv.connected)
        }

    @Test
    fun endWhileConnectingClosesTheConversationAfterConnectAndSendsOnce() =
        runTest {
            val r = rig()
            r.conv.connectGate = CompletableDeferred()
            val starting = async { r.session.start("lesson-1") }
            runCurrent()
            r.session.end()
            runCurrent()
            assertEquals(0, r.api.ends.size)
            r.conv.connectGate!!.complete(Unit)
            starting.await()
            settle()
            assertEquals(listOf("call-1"), r.api.ends)
            assertEquals("end", r.conv.events.last())
            assert(r.conv.events.indexOf("connect-done") < r.conv.events.lastIndexOf("end"))
            assertEquals(CallPhase.Ended, r.session.state.value.phase)
        }

    @Test
    fun cancelledWhileConnectingStillSendsTheEndRequestOnce() =
        runTest {
            val r = rig()
            r.conv.connectGate = CompletableDeferred()
            val starting = async { r.session.start("lesson-1") }
            runCurrent()
            starting.cancel()
            settle()
            assertEquals(listOf("call-1"), r.api.ends)
            assertEquals(CallPhase.Error, r.session.state.value.phase)
            assertEquals(CallError.StartFailed, r.session.state.value.error)
        }

    @Test
    fun connectFailureSendsTheEndRequest() =
        runTest {
            val r = rig()
            r.conv.connectError = IllegalStateException("boom")
            r.session.start("lesson-1")
            settle()
            assertEquals(CallError.StartFailed, r.session.state.value.error)
            assertEquals(1, r.api.ends.size)
        }

    @Test
    fun startExerciseWhileEndingAnswersUnknownBlock() =
        runTest {
            val r = rig().started()
            val tools = r.conv.connected!!.second
            r.session.end()
            assertEquals("error: unknown_block", tools.onClientTool("start_exercise", mapOf("block_id" to "q1")))
        }

    @Test
    fun lostConnectionEndsWithError() =
        runTest {
            val r = rig().started()
            r.conv.status.value = VoiceStatus.Disconnected
            settle()
            assertEquals(CallPhase.Error, r.session.state.value.phase)
            assertEquals(CallError.ConnectionLost, r.session.state.value.error)
            assertEquals(1, r.api.ends.size)
            // No resume: the conversation was opened once, and only a new call can follow.
            assertEquals(1, r.conv.events.count { it == "connect-start" })
            assertEquals(listOf("lesson-1"), r.api.starts)
        }

    @Test
    fun micAndUserMessagePassThrough() =
        runTest {
            val r = rig().started()
            r.session.setMicMuted(true)
            r.session.sendUserMessage("[x]")
            assertEquals(true, r.session.state.value.micMuted)
            assertEquals(listOf("[x]"), r.conv.messages)
        }

    @Test
    fun speakerFollowsModeAndLearnerVoice() =
        runTest {
            val r = rig().started()
            runCurrent()
            assertEquals(CallSpeaker.None, r.session.state.value.speaker)
            r.conv.mode.value = VoiceMode.Speaking
            runCurrent()
            assertEquals(CallSpeaker.Teacher, r.session.state.value.speaker)
            // Barge-in: the teacher stops, the learner's voice is heard.
            r.conv.learnerLevel.value = 0.9f
            r.conv.mode.value = VoiceMode.Listening
            runCurrent()
            assertEquals(CallSpeaker.Learner, r.session.state.value.speaker)
            r.session.setMicMuted(true)
            assertEquals(CallSpeaker.None, r.session.state.value.speaker)
            r.session.end()
            assertEquals(CallSpeaker.None, r.session.state.value.speaker)
        }

    @Test
    fun learnerMuteIsNotByApp() =
        runTest {
            val r = rig().started()
            r.session.setMicMuted(true)
            assertEquals(true, r.session.state.value.micMuted)
            assertEquals(false, r.session.state.value.micMutedByApp)
        }

    @Test
    fun muteChosenWhileConnectingIsPassedToTheConversation() =
        runTest {
            val r = rig()
            r.conv.connectGate = CompletableDeferred()
            val job = launch { r.session.start("lesson-1") }
            runCurrent()
            assertEquals(CallPhase.Connecting, r.session.state.value.phase)
            r.session.setMicMuted(true)
            assertEquals(listOf(true), r.conv.muted)
            assertEquals(true, r.session.state.value.micMuted)
            r.conv.connectGate!!.complete(Unit)
            job.join()
            assertEquals(true, r.session.state.value.micMuted)
        }

    @Test
    fun pauseMutesByAppAndResumeRestoresTheLearnersChoice() =
        runTest {
            val r = rig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            assertEquals(true, r.session.state.value.micMuted)
            assertEquals(true, r.session.state.value.micMutedByApp)
            r.session.restoreMicAfterPause()
            assertEquals(false, r.session.state.value.micMuted)
            assertEquals(false, r.session.state.value.micMutedByApp)
            assertEquals(listOf(true, false), r.conv.muted)
        }

    @Test
    fun resumeKeepsTheMicMutedWhenTheLearnerHadMutedIt() =
        runTest {
            val r = rig().started()
            r.session.setMicMuted(true)
            r.conv.tool("start_exercise", "block_id" to "q1")
            r.session.restoreMicAfterPause()
            assertEquals(true, r.session.state.value.micMuted)
            assertEquals(false, r.session.state.value.micMutedByApp)
        }

    @Test
    fun unmutingDuringThePauseSticksAfterResume() =
        runTest {
            val r = rig().started()
            r.session.setMicMuted(true)
            r.conv.tool("start_exercise", "block_id" to "q1")
            r.session.setMicMuted(false)
            assertEquals(false, r.session.state.value.micMutedByApp)
            r.session.setMicMuted(true)
            r.session.setMicMuted(false)
            r.session.restoreMicAfterPause()
            assertEquals(false, r.session.state.value.micMuted)
            assertEquals(listOf(true, true, false, true, false), r.conv.muted)
        }

    @Test
    fun aSecondPauseDoesNotForgetTheFirstChoice() =
        runTest {
            val r = rig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            r.conv.tool("start_exercise", "block_id" to "q3")
            r.session.restoreMicAfterPause()
            assertEquals(false, r.session.state.value.micMuted)
        }

    @Test
    fun resumeClearsThePauseRestoresTheMicAndSendsTheMessageOnce() =
        runTest {
            val r = rig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            r.session.resumeFromPause("[exercise_result] one")
            r.session.resumeFromPause("[exercise_result] two")
            val s = r.session.state.value
            assertEquals(CallPhase.Active, s.phase)
            assertNull(s.focusedBlockId)
            assertEquals(false, s.micMuted)
            assertEquals(true, s.teacherCommenting)
            assertEquals(listOf("[exercise_result] one"), r.conv.messages)
            assertEquals(listOf(true, false), r.conv.muted)
            // The message goes out before the learner's voice can: the unmute comes last.
            assertEquals(
                listOf("mute=true", "message=[exercise_result] one", "mute=false"),
                r.conv.ordered,
            )
        }

    @Test
    fun aFailedSendStillGivesTheMicBack() =
        runTest {
            val r = rig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            r.conv.sendError = IllegalStateException("socket closed")
            r.session.resumeFromPause("[exercise_result] one")
            val s = r.session.state.value
            assertEquals(CallPhase.Active, s.phase)
            assertEquals(false, s.micMuted)
            assertEquals(false, s.teacherCommenting)
            assertEquals(listOf("mute=true", "message=[exercise_result] one", "mute=false"), r.conv.ordered)
        }

    @Test
    fun teacherCommentingEndsWhenTheTeacherSpeaks() =
        runTest {
            val r = rig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            r.session.resumeFromPause("[exercise_result] x")
            runCurrent()
            assertEquals(true, r.session.state.value.teacherCommenting)
            r.conv.mode.value = VoiceMode.Speaking
            runCurrent()
            assertEquals(false, r.session.state.value.teacherCommenting)
            assertEquals(CallSpeaker.Teacher, r.session.state.value.speaker)
        }

    @Test
    fun teacherCommentingEndsWhenTheLearnerSpeaks() =
        runTest {
            val r = rig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            r.session.resumeFromPause("[exercise_result] x")
            runCurrent()
            r.conv.learnerLevel.value = 0.9f
            runCurrent()
            assertEquals(CallSpeaker.Learner, r.session.state.value.speaker)
            assertEquals(false, r.session.state.value.teacherCommenting)
        }

    @Test
    fun teacherCommentingEndsAfterTheTimeoutWithoutSpeech() =
        runTest {
            val r = rig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            r.session.resumeFromPause("[exercise_result] x")
            advanceTimeBy(CallSession.TEACHER_COMMENTING_TIMEOUT - 1.seconds)
            runCurrent()
            assertEquals(true, r.session.state.value.teacherCommenting)
            advanceTimeBy(2.seconds)
            runCurrent()
            assertEquals(false, r.session.state.value.teacherCommenting)
        }

    @Test
    fun resumeDoesNothingWhenNotPausedOrEnded() =
        runTest {
            val r = rig().started()
            r.session.resumeFromPause("[exercise_result] early")
            r.conv.tool("start_exercise", "block_id" to "q1")
            r.session.end()
            r.session.resumeFromPause("[exercise_result] late")
            assertEquals(emptyList<String>(), r.conv.messages)
            assertEquals(false, r.session.state.value.teacherCommenting)
        }

    @Test
    fun aNewStartExerciseAfterTheResultPausesAgain() =
        runTest {
            val r = rig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            r.session.resumeFromPause("[exercise_result] a")
            assertEquals(PAUSED_WAITING, r.conv.tool("start_exercise", "block_id" to "q1"))
            val s = r.session.state.value
            assertEquals(CallPhase.Paused, s.phase)
            assertEquals("q1", s.focusedBlockId)
            assertEquals(false, s.teacherCommenting)
            assertEquals(true, s.micMuted)
        }

    // --- Abandonment guards (calls.md section 6.2) ---

    @Test
    fun silenceCheckAfterTwoMinutes() =
        runTest {
            val r = guardRig().started()
            pass(119)
            assertEquals(emptyList<String>(), r.conv.messages)
            pass(1)
            assertEquals(listOf("[silence_check]"), r.conv.messages)
            assertEquals(CallPhase.Active, r.session.state.value.phase)
        }

    @Test
    fun silenceTimeoutOneMinuteAfterTheCheck() =
        runTest {
            val r = guardRig().started()
            pass(179)
            assertEquals(listOf("[silence_check]"), r.conv.messages)
            pass(1)
            assertEquals(listOf("[silence_check]", "[silence_timeout]"), r.conv.messages)
            assertEquals(CallPhase.Active, r.session.state.value.phase)
        }

    @Test
    fun learnerSpeechBeforeTheCheckRestartsTheWindow() =
        runTest {
            val r = guardRig().started()
            pass(100)
            learnerSpeaks(r)
            pass(119)
            assertEquals(emptyList<String>(), r.conv.messages)
            pass(1)
            assertEquals(listOf("[silence_check]"), r.conv.messages)
        }

    @Test
    fun learnerSpeechBetweenCheckAndTimeoutCancelsTheTimeout() =
        runTest {
            val r = guardRig().started()
            pass(150)
            learnerSpeaks(r)
            pass(119)
            assertEquals(listOf("[silence_check]"), r.conv.messages)
            pass(1)
            assertEquals(listOf("[silence_check]", "[silence_check]"), r.conv.messages)
            assertEquals(CallPhase.Active, r.session.state.value.phase)
        }

    @Test
    fun theTeacherSpeakingOrAMutedMicIsNotLearnerSpeech() =
        runTest {
            val r = guardRig().started()
            pass(100)
            r.conv.mode.value = VoiceMode.Speaking
            learnerSpeaks(r)
            r.conv.mode.value = VoiceMode.Listening
            runCurrent()
            r.session.setMicMuted(true)
            learnerSpeaks(r)
            pass(19)
            assertEquals(emptyList<String>(), r.conv.messages)
            pass(1)
            assertEquals(listOf("[silence_check]"), r.conv.messages)
        }

    @Test
    fun learnerSpeechAfterTheTimeoutDoesNotRestartTheGuard() =
        runTest {
            val r = guardRig().started()
            pass(185)
            learnerSpeaks(r)
            pass(15)
            assertEquals(CallPhase.Ended, r.session.state.value.phase)
            assertEquals(CallEndReason.Silence, r.session.state.value.endReason)
        }

    @Test
    fun noSilenceGuardWhilePaused() =
        runTest {
            val r = guardRig().started()
            pass(10)
            r.conv.tool("start_exercise", "block_id" to "q1")
            pass(589)
            assertEquals(emptyList<String>(), r.conv.messages)
            assertEquals(CallPhase.Paused, r.session.state.value.phase)
        }

    @Test
    fun pauseCheckAfterTenMinutesOpensTheMicAndStaysPaused() =
        runTest {
            val r = guardRig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            pass(599)
            assertEquals(emptyList<String>(), r.conv.messages)
            assertEquals(false, r.session.state.value.pauseCheckAsked)
            pass(1)
            assertEquals(listOf("[pause_check] block=q1"), r.conv.messages)
            val s = r.session.state.value
            assertEquals(CallPhase.Paused, s.phase)
            assertEquals("q1", s.focusedBlockId)
            assertEquals(false, s.micMuted)
            assertEquals(false, s.micMutedByApp)
            assertEquals(true, s.pauseCheckAsked)
            assertEquals(listOf(true, false), r.conv.muted)
            assertEquals(CallBarStatus.PauseCheck, callBarStatus(s))
        }

    @Test
    fun pauseTimeoutOneMinuteAfterTheCheck() =
        runTest {
            val r = guardRig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            pass(659)
            assertEquals(listOf("[pause_check] block=q1"), r.conv.messages)
            pass(1)
            assertEquals(listOf("[pause_check] block=q1", "[pause_timeout] block=q1"), r.conv.messages)
            assertEquals(CallPhase.Paused, r.session.state.value.phase)
        }

    @Test
    fun learnerSpeechAfterThePauseCheckRestartsTheTenMinutes() =
        runTest {
            val r = guardRig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            pass(630)
            learnerSpeaks(r)
            assertEquals(false, r.session.state.value.pauseCheckAsked)
            assertEquals(false, r.session.state.value.micMuted)
            pass(599)
            assertEquals(listOf("[pause_check] block=q1"), r.conv.messages)
            assertEquals(CallPhase.Paused, r.session.state.value.phase)
            pass(1)
            assertEquals(listOf("[pause_check] block=q1", "[pause_check] block=q1"), r.conv.messages)
        }

    @Test
    fun resumingFromThePauseRestartsTheSilenceWindowAndDropsThePauseTimers() =
        runTest {
            val r = guardRig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            pass(100)
            r.session.resumeFromPause("[exercise_result] block=q1 outcome=correct feedback=\"\"")
            val result = r.conv.messages.toList()
            assertEquals(1, result.size)
            pass(119)
            assertEquals(result, r.conv.messages)
            pass(1)
            assertEquals(result + "[silence_check]", r.conv.messages)
            pass(1000)
            assertTrue(r.conv.messages.none { it.startsWith("[pause_") })
        }

    @Test
    fun resumingAfterThePauseCheckGivesTheMicBackToTheLearnersChoice() =
        runTest {
            val r = guardRig().started()
            r.session.setMicMuted(true)
            r.conv.tool("start_exercise", "block_id" to "q1")
            pass(600)
            assertEquals(false, r.session.state.value.micMuted)
            r.session.resumeFromPause("[exercise_result] x")
            assertEquals(true, r.session.state.value.micMuted)
            assertEquals(false, r.session.state.value.micMutedByApp)
            assertEquals(true, r.conv.muted.last())
        }

    @Test
    fun silenceFallbackEndsTheCallTwentySecondsAfterTheTimeout() =
        runTest {
            val r = guardRig().started()
            pass(199)
            assertEquals(CallPhase.Active, r.session.state.value.phase)
            pass(1)
            assertEquals(CallPhase.Ended, r.session.state.value.phase)
            assertEquals(CallEndReason.Silence, r.session.state.value.endReason)
            r.session.awaitEnd()
            assertEquals(listOf("call-1"), r.api.ends)
        }

    @Test
    fun pausedFallbackEndsTheCallWithPausedTimeout() =
        runTest {
            val r = guardRig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            pass(679)
            assertEquals(CallPhase.Paused, r.session.state.value.phase)
            pass(1)
            assertEquals(CallPhase.Ended, r.session.state.value.phase)
            assertEquals(CallEndReason.PausedTimeout, r.session.state.value.endReason)
            r.session.awaitEnd()
            assertEquals(1, r.api.ends.size)
        }

    @Test
    fun theTeachersEndCallWinsOverTheFallback() =
        runTest {
            val r = guardRig().started()
            pass(190)
            r.conv.tool("end_call", "reason" to "silence")
            pass(30)
            r.session.awaitEnd()
            assertEquals(CallEndReason.Silence, r.session.state.value.endReason)
            assertEquals(listOf(true), r.conv.ended)
            assertEquals(1, r.api.ends.size)
        }

    @Test
    fun nothingFiresAfterTheEnd() =
        runTest {
            val r = guardRig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            pass(10)
            r.session.end()
            pass(2000)
            assertEquals(emptyList<String>(), r.conv.messages)
            assertEquals(1, r.api.ends.size)
            assertEquals(CallEndReason.LearnerRequest, r.session.state.value.endReason)
            assertEquals(false, r.session.state.value.pauseCheckAsked)
        }

    @Test
    fun aFailedGuardMessageDoesNotStopTheTimers() =
        runTest {
            val r = guardRig().started()
            r.conv.sendError = IllegalStateException("socket closed")
            pass(200)
            assertEquals(emptyList<String>(), r.conv.messages)
            assertEquals(CallEndReason.Silence, r.session.state.value.endReason)
        }
}

private val OFF = 1000.hours
