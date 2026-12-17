package com.teachme.feature.lesson.call

import com.teachme.core.model.ApiError
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AttemptOutcome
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
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.Instant
import kotlin.time.Duration.Companion.seconds

private class FakeCallsApi : CallsApi {
    var startResult: ApiResult<CallStart> = ApiResult.Success(sampleStart())
    val endResults = ArrayDeque<ApiResult<CallEnd>>()
    val starts = mutableListOf<String>()
    val ends = mutableListOf<Pair<String, String?>>()
    var startGate: CompletableDeferred<Unit>? = null

    override suspend fun availability(): ApiResult<CallAvailability> = ApiResult.Success(CallAvailability.Unavailable)

    override suspend fun startCall(lessonId: String): ApiResult<CallStart> {
        starts += lessonId
        startGate?.await()
        return startResult
    }

    override suspend fun endCall(
        callId: String,
        conversationId: String?,
    ): ApiResult<CallEnd> {
        ends += callId to conversationId
        return endResults.removeFirstOrNull() ?: ApiResult.Success(CallEnd(callId, 10, 1, 120, false))
    }
}

private fun sampleStart(max: Int = 1800) =
    CallStart(
        callId = "call-1",
        conversationToken = "tok-secret",
        sessionConfig = JsonObject(mapOf("k" to JsonPrimitive("v"))),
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
    override var conversationId: String? = null
    var connectError: Exception? = null
    var connectGate: CompletableDeferred<Unit>? = null
    val events = mutableListOf<String>()
    var connected: Triple<String, JsonObject, ClientToolHandler>? = null
    val muted = mutableListOf<Boolean>()
    val messages = mutableListOf<String>()
    val ended = mutableListOf<Boolean>()

    /** Mic switches and messages in the order they happened: "mute=true", "message=...". */
    val ordered = mutableListOf<String>()
    var sendError: Exception? = null

    override suspend fun connect(
        token: String,
        sessionConfig: JsonObject,
        tools: ClientToolHandler,
    ) {
        events += "connect-start"
        connectGate?.await()
        connectError?.let { throw it }
        events += "connect-done"
        connected = Triple(token, sessionConfig, tools)
        conversationId = "conv_1"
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
    ) = connected!!.third.onClientTool(name, params.toMap())
}

private class FakeHost(
    var completed: Boolean = false,
    val blocks: Map<String, CallBlockInfo> =
        mapOf(
            "h1" to CallBlockInfo("heading", null),
            "q1" to CallBlockInfo("quiz_single", null),
            "q2" to CallBlockInfo("fill_blank", AttemptOutcome.Correct),
            "q3" to CallBlockInfo("open_answer", AttemptOutcome.Incorrect),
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
            ).also { it.attachHost(host) }
    }

    /** Background-scope work (retry delays) is not run by advanceUntilIdle: move the clock instead. */
    private fun TestScope.settle() {
        advanceTimeBy(300.seconds)
        runCurrent()
    }

    private fun TestScope.rig() = Rig(this)

    private suspend fun Rig.started(): Rig {
        session.start("lesson-1")
        return this
    }

    @Test
    fun startPassesTokenAndConfigUnchanged() =
        runTest {
            val r = rig().started()
            assertEquals(listOf("lesson-1"), r.api.starts)
            assertEquals("tok-secret", r.conv.connected!!.first)
            assertEquals(sampleStart().sessionConfig, r.conv.connected!!.second)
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
    fun connectFailureEndsWithNullConversationId() =
        runTest {
            val r = rig()
            r.conv.connectError = IllegalStateException("boom")
            r.session.start("lesson-1")
            settle()
            assertEquals(CallError.StartFailed, r.session.state.value.error)
            assertEquals(listOf("call-1" to null), r.api.ends)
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
    fun startExerciseRetriesAnIncorrectOne() =
        runTest {
            val r = rig().started()
            assertEquals(PAUSED_WAITING, r.conv.tool("start_exercise", "block_id" to "q3"))
        }

    @Test
    fun startExerciseErrorBranchesDoNotPause() =
        runTest {
            val r = rig().started()
            assertEquals("error: unknown_block", r.conv.tool("start_exercise", "block_id" to "nope"))
            assertEquals("error: not_an_exercise", r.conv.tool("start_exercise", "block_id" to "h1"))
            assertEquals("already_answered outcome=correct", r.conv.tool("start_exercise", "block_id" to "q2"))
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
            assertEquals(listOf("call-1" to "conv_1"), r.api.ends)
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
            assertEquals(CallPhase.Ended, r.session.state.value.phase)
            assertEquals(CallEndReason.TimeLimit, r.session.state.value.endReason)
            assertEquals(listOf("call-1" to "conv_1"), r.api.ends)
        }

    @Test
    fun timeLimitStillCountsWhilePaused() =
        runTest {
            val r = rig().started()
            r.conv.tool("start_exercise", "block_id" to "q1")
            advanceTimeBy(1800.seconds)
            runCurrent()
            assertEquals(CallPhase.Ended, r.session.state.value.phase)
            assertEquals(1, r.api.ends.size)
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
    fun endWhileStartIsInFlightClosesTheCallWithNullConversation() =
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
            assertEquals(listOf("call-1" to null), r.api.ends)
            assertNull(r.conv.connected)
        }

    @Test
    fun endWhileConnectingClosesTheConversationAfterConnectAndSendsOnceWithId() =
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
            assertEquals(listOf("call-1" to "conv_1"), r.api.ends)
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
            assertEquals(listOf("call-1" to null), r.api.ends)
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
            val tools = r.conv.connected!!.third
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
            assertEquals(PAUSED_WAITING, r.conv.tool("start_exercise", "block_id" to "q3"))
            val s = r.session.state.value
            assertEquals(CallPhase.Paused, s.phase)
            assertEquals("q3", s.focusedBlockId)
            assertEquals(false, s.teacherCommenting)
            assertEquals(true, s.micMuted)
        }
}
