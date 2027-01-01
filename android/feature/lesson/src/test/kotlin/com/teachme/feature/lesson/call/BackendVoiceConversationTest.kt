package com.teachme.feature.lesson.call

import com.teachme.core.model.ApiResult
import com.teachme.core.model.CallAvailability
import com.teachme.core.model.CallEnd
import com.teachme.core.model.CallStart
import com.teachme.core.model.CallsApi
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.UnconfinedTestDispatcher
import kotlinx.coroutines.test.advanceTimeBy
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant
import kotlin.time.Duration.Companion.seconds

private class StartingCallsApi : CallsApi {
    val ends = mutableListOf<String>()

    override suspend fun availability(): ApiResult<CallAvailability> = ApiResult.Success(CallAvailability.Unavailable)

    override suspend fun startCall(lessonId: String): ApiResult<CallStart> =
        ApiResult.Success(CallStart("c1", Instant.EPOCH, 1800, 0, 120, false))

    override suspend fun endCall(callId: String): ApiResult<CallEnd> {
        ends += callId
        return ApiResult.Success(CallEnd(callId, 1, 1, 120, false))
    }
}

private class LessonHost : CallLessonHost {
    val shown = mutableListOf<String>()
    override val lessonCompleted = false

    override fun block(blockId: String) =
        mapOf("h1" to CallBlockInfo("heading", null, false), "q1" to CallBlockInfo("quiz_single", null, false))[blockId]

    override fun bringIntoView(blockId: String) {
        shown += blockId
    }
}

/** A [CallSession] on the real conversation and connection, with a fake socket, microphone and player. */
@OptIn(ExperimentalCoroutinesApi::class)
class BackendVoiceConversationTest {
    private class Rig(
        test: TestScope,
    ) {
        val socket = CallConnectionTest.FakeSocket()
        val microphone = CallConnectionTest.FakeMicrophone()
        val player = CallConnectionTest.FakePlayer()
        val api = StartingCallsApi()
        val host = LessonHost()
        private val callScope = CoroutineScope(SupervisorJob() + UnconfinedTestDispatcher(test.testScheduler))
        private val connection =
            CallConnection(
                CallConnectionTest.FakeSettings(),
                socket,
                microphone,
                player,
                SilenceEndOfUtteranceDetector(),
                callScope,
                log = {},
            )
        val conversation = BackendVoiceConversation(connection, callScope, log = {})
        val session = CallSession(api, conversation, test.backgroundScope).also { it.attachHost(host) }

        fun text(text: String) = socket.listener.onText(text)

        fun tool(
            name: String,
            arguments: String,
        ) = text("""{"type":"tool_call","id":"t","name":"$name","arguments":$arguments}""")

        fun sentence() {
            text("""{"type":"teacher_audio","turn":1,"seq":1,"duration_ms":100}""")
            socket.listener.onBinary(byteArrayOf(1))
        }
    }

    private fun connected(test: suspend TestScope.(Rig) -> Unit) =
        runTest(UnconfinedTestDispatcher()) {
            val rig = Rig(this)
            backgroundScope.launch { rig.session.start("lesson-1") }
            assertEquals(VoiceStatus.Connecting, rig.conversation.status.value)
            rig.socket.listener.onOpen()
            runCurrent()
            assertEquals(CallPhase.Active, rig.session.state.value.phase)
            test(rig)
            rig.session.end()
        }

    private fun result(text: String) = ClientFrames.toolResult("t", text)

    @Test
    fun showBlockScrollsAndAnswers() =
        connected { rig ->
            rig.tool("show_block", """{"block_id":"h1"}""")
            rig.tool("show_block", """{"block_id":"nope"}""")
            runCurrent()
            assertEquals(listOf("h1"), rig.host.shown)
            assertEquals(listOf(result("ok"), result("error: unknown_block")), rig.socket.texts)
        }

    @Test
    fun startExercisePausesAndAnswers() =
        connected { rig ->
            rig.tool("start_exercise", """{"block_id":"q1"}""")
            runCurrent()
            assertEquals(CallPhase.Paused, rig.session.state.value.phase)
            assertTrue(rig.session.state.value.micMutedByApp)
            assertEquals(listOf(result(PAUSED_WAITING)), rig.socket.texts)
        }

    @Test
    fun teacherAudioIsTheSpeakingMode() =
        connected { rig ->
            rig.sentence()
            runCurrent()
            assertEquals(CallSpeaker.Teacher, rig.session.state.value.speaker)
            rig.text("""{"type":"turn_end","turn":1}""")
            rig.player.finish()
            runCurrent()
            assertEquals(CallSpeaker.None, rig.session.state.value.speaker)
        }

    @Test
    fun theSilenceGuardSendsItsMessagesOnTheConnection() =
        connected { rig ->
            advanceTimeBy(CallSession.SILENCE_CHECK_AFTER + 1.seconds)
            runCurrent()
            assertEquals(listOf(ClientFrames.appMessage(CallSession.SILENCE_CHECK)), rig.socket.texts)
        }

    @Test
    fun aDroppedConnectionIsAnError() =
        connected { rig ->
            rig.socket.listener.onClosed()
            runCurrent()
            assertEquals(CallPhase.Error, rig.session.state.value.phase)
            assertEquals(CallError.ConnectionLost, rig.session.state.value.error)
            assertEquals(listOf("c1"), rig.api.ends)
        }

    @Test
    fun endCallLetsTheGoodbyePlayBeforeClosing() =
        connected { rig ->
            rig.tool("end_call", """{"reason":"lesson_finished"}""")
            runCurrent()
            rig.sentence()
            rig.text("""{"type":"turn_end","turn":1}""")
            advanceTimeBy(END_EVENT_GRACE + 1.seconds)
            runCurrent()
            assertFalse(rig.socket.closed)
            rig.player.finish()
            rig.text("""{"type":"end","reason":"teacher"}""")
            runCurrent()
            assertTrue(rig.socket.closed)
            assertEquals(CallEndReason.LessonFinished, rig.session.state.value.endReason)
            assertEquals(listOf("c1"), rig.api.ends)
            assertTrue(ClientFrames.playbackFinished(1) in rig.socket.texts)
        }

    @Test
    fun endCallDoesNotWaitForeverForTheBackendsEnd() =
        connected { rig ->
            rig.tool("end_call", "{}")
            runCurrent()
            assertFalse(rig.socket.closed)
            advanceTimeBy(END_EVENT_GRACE + 1.seconds)
            runCurrent()
            assertTrue(rig.socket.closed)
            assertEquals(listOf("c1"), rig.api.ends)
        }

    @Test
    fun theLearnerIsNotHeardDuringTheGoodbye() =
        connected { rig ->
            rig.text("""{"type":"turn_end","turn":1}""")
            val capture = checkNotNull(rig.microphone.onAudio)
            val loud = ByteArray(16_000) { if (it % 2 == 1) 0x20 else 0 }
            val silence = ByteArray(32_000)
            // Half an utterance before the end.
            capture(loud, loud.size)
            rig.tool("end_call", "{}")
            runCurrent()
            assertTrue(rig.microphone.onAudio == null)
            rig.sentence()
            rig.text("""{"type":"turn_end","turn":1}""")
            rig.player.finish()
            // Even a late chunk of the capture thread.
            capture(loud, loud.size)
            capture(silence, silence.size)
            runCurrent()
            assertFalse(rig.socket.closed)
            assertTrue(rig.socket.binaries.isEmpty())
        }

    @Test
    fun aGoodbyeThatNeverFinishesIsCutAtTheCap() =
        connected { rig ->
            rig.tool("end_call", "{}")
            rig.sentence()
            advanceTimeBy(END_AFTER_SPEECH_CAP - 1.seconds)
            runCurrent()
            assertFalse(rig.socket.closed)
            advanceTimeBy(2.seconds)
            runCurrent()
            assertTrue(rig.socket.closed)
            assertEquals(listOf("c1"), rig.api.ends)
        }

    @Test
    fun aTimeLimitEndWithoutEndCallIsATimeLimit() =
        connected { rig ->
            rig.text("""{"type":"end","reason":"time_limit"}""")
            runCurrent()
            assertEquals(CallPhase.Ended, rig.session.state.value.phase)
            assertEquals(CallEndReason.TimeLimit, rig.session.state.value.endReason)
            assertEquals(listOf("c1"), rig.api.ends)
        }

    @Test
    fun aTeacherEndWithoutEndCallIsANormalEnd() =
        connected { rig ->
            rig.text("""{"type":"end","reason":"teacher"}""")
            runCurrent()
            assertEquals(CallPhase.Ended, rig.session.state.value.phase)
            assertEquals(CallEndReason.LearnerRequest, rig.session.state.value.endReason)
            assertEquals(listOf("c1"), rig.api.ends)
        }

    @Test
    fun anErrorEndIsAnError() =
        connected { rig ->
            rig.text("""{"type":"end","reason":"error"}""")
            runCurrent()
            assertEquals(CallPhase.Error, rig.session.state.value.phase)
            assertEquals(CallError.ConnectionLost, rig.session.state.value.error)
            assertEquals(listOf("c1"), rig.api.ends)
        }

    @Test
    fun endingWhileConnectingClosesTheSocket() =
        runTest(UnconfinedTestDispatcher()) {
            val rig = Rig(this)
            backgroundScope.launch { rig.session.start("lesson-1") }
            rig.session.end()
            runCurrent()
            assertTrue(rig.socket.closed)
            assertTrue(rig.microphone.onAudio == null)
            assertTrue(rig.socket.texts.isEmpty())
            assertEquals(VoiceStatus.Disconnected, rig.conversation.status.value)
            assertEquals(CallPhase.Ended, rig.session.state.value.phase)
            assertEquals(listOf("c1"), rig.api.ends)
        }

    @Test
    fun aThrowingToolAnswersToolFailed() =
        runTest(UnconfinedTestDispatcher()) {
            val rig = Rig(this)
            backgroundScope.launch { rig.conversation.connect("c1") { _, _ -> error("boom") } }
            rig.socket.listener.onOpen()
            rig.tool("show_block", "{}")
            runCurrent()
            assertEquals(listOf(result("error: tool_failed")), rig.socket.texts)
            rig.conversation.end(afterSpeech = false)
        }

    @Test
    fun aToolThatArrivesWithTheOpeningWaitsForTheSession() =
        runTest(UnconfinedTestDispatcher()) {
            val rig = Rig(this)
            backgroundScope.launch { rig.session.start("lesson-1") }
            rig.socket.listener.onOpen()
            rig.tool("start_exercise", """{"block_id":"q1"}""")
            runCurrent()
            assertEquals(CallPhase.Paused, rig.session.state.value.phase)
            rig.session.end()
        }
}
