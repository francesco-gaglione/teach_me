package com.teachme.feature.lesson

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AttemptOutcome
import com.teachme.core.model.CallEnd
import com.teachme.core.model.CallStart
import com.teachme.core.model.CallsApi
import com.teachme.core.model.InMemoryTopicTabInbox
import com.teachme.core.model.LessonStatus
import com.teachme.core.model.LessonView
import com.teachme.feature.lesson.call.CallPhase
import com.teachme.feature.lesson.call.CallVoiceFactory
import com.teachme.feature.lesson.call.ClientToolHandler
import com.teachme.feature.lesson.call.VoiceConversation
import com.teachme.feature.lesson.call.VoiceStatus
import com.teachme.sdui.logic.Outcome
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestResult
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlinx.serialization.json.JsonObject
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Before
import org.junit.Test
import java.time.Instant
import java.util.Optional

private const val CALL_LESSON =
    """{"catalog_version":1,"title":"Ownership","objective":"Capire il move.","estimated_minutes":5,
        "glossary":[],"sources":[],"blocks":[
        {"id":"h1","type":"heading","level":1,"text":"Ownership"},
        {"id":"s1","type":"heading","level":2,"text":"Uno"},
        {"id":"p1","type":"paragraph","text":"Primo."},
        {"id":"q1","type":"quiz_single","question":"?","options":[{"id":"a","text":"A","feedback":"f"},{"id":"b","text":"B","feedback":"f"}],"correct":"a"},
        {"id":"s2","type":"heading","level":2,"text":"Due"},
        {"id":"q2","type":"quiz_single","question":"?","options":[{"id":"a","text":"A","feedback":"f"},{"id":"b","text":"B","feedback":"f"}],"correct":"a"}]}"""

private class StubCalls : CallsApi {
    override suspend fun startCall(lessonId: String) =
        ApiResult.Success(
            CallStart("call-1", "tok", JsonObject(emptyMap()), Instant.EPOCH, 1800, 0, 120, false),
        )

    override suspend fun endCall(
        callId: String,
        conversationId: String?,
    ) = ApiResult.Success(CallEnd(callId, 1, 1, 120, false))
}

private class StubVoice : VoiceConversation {
    override val status = MutableStateFlow(VoiceStatus.Idle)
    override var conversationId: String? = null
    var tools: ClientToolHandler? = null

    override suspend fun connect(
        token: String,
        sessionConfig: JsonObject,
        tools: ClientToolHandler,
    ) {
        this.tools = tools
        status.value = VoiceStatus.Connected
    }

    override fun setMicMuted(muted: Boolean) = Unit

    override suspend fun sendUserMessage(text: String) = Unit

    override suspend fun end(afterSpeech: Boolean) {
        status.value = VoiceStatus.Disconnected
    }

    suspend fun tool(
        name: String,
        blockId: String,
    ) = tools!!.onClientTool(name, mapOf("block_id" to blockId))
}

/** The open lesson as the call sees it: block lookup, completed, and the step switch of `show_block` / `start_exercise`. */
@OptIn(ExperimentalCoroutinesApi::class)
class LessonCallHostTest {
    private val backend = FakeLessons()
    private val queue = MemoryQueue()
    private val created = mutableListOf<LessonViewModel>()
    private val voice = StubVoice()

    @Before
    fun setUp() = Dispatchers.setMain(StandardTestDispatcher())

    @After
    fun tearDown() = Dispatchers.resetMain()

    private fun vmTest(body: suspend TestScope.() -> Unit): TestResult =
        runTest {
            try {
                body()
            } finally {
                created.forEach { it.viewModelScope.cancel() }
            }
        }

    private fun vm() =
        LessonViewModel(
            SavedStateHandle(mapOf("key" to "L1")),
            FakeSource(null),
            FakeStore(),
            FakeLogger(),
            ImmediateDispatchers(),
            backend,
            AttemptSyncer(
                backend,
                queue,
                com.teachme.core.model
                    .ManualUserScopes(),
            ),
            HighlightSyncer(
                backend,
                MemoryHighlightStore(),
                com.teachme.core.model
                    .ManualUserScopes(),
            ),
            StrokeSyncer(
                backend,
                MemoryStrokeStore(),
                com.teachme.core.model
                    .ManualUserScopes(),
            ),
            queue,
            InMemoryTopicTabInbox(),
            NoSkillsRepository,
            NoNextStepRepository,
            CreditTrackingMonitor(),
            callsApi = StubCalls(),
            voiceFactory = Optional.of(CallVoiceFactory { voice }),
        ).also { created += it }

    private fun ready(vm: LessonViewModel) = vm.state.value as LessonUiState.Ready

    /** A lesson with a call running; only the first section is revealed. */
    private fun TestScope.inCall(status: LessonStatus = LessonStatus.InProgress): LessonViewModel {
        backend.view = ApiResult.Success(LessonView(lesson(status = status), CALL_LESSON, emptyList(), null))
        val vm = vm()
        runCurrent()
        vm.startCall()
        runCurrent()
        return vm
    }

    @Test
    fun `a call starts on the open lesson and ends on request`() =
        vmTest {
            val vm = inCall()
            assertEquals(CallPhase.Active, vm.callState.value.phase)
            vm.endCall()
            runCurrent()
            assertEquals(CallPhase.Ended, vm.callState.value.phase)
        }

    @Test
    fun `blocks are found by id, exercises included, and a block of a later step too`() =
        vmTest {
            val vm = inCall()
            assertEquals("ok", voice.tool("show_block", "h1"))
            assertEquals("error: unknown_block", voice.tool("show_block", "nope"))
            assertEquals("error: not_an_exercise", voice.tool("start_exercise", "p1"))
            assertEquals("paused, waiting: end your turn now without speaking or calling tools; the outcome will arrive as [exercise_result]", voice.tool("start_exercise", "q1"))
            runCurrent()
            assertEquals("q1", vm.callState.value.focusedBlockId)
        }

    @Test
    fun `a block of the same step only asks the screen to scroll`() =
        vmTest {
            val vm = inCall()
            vm.continueLesson()
            val revealed = ready(vm).saved.revealedCount
            assertEquals("ok", voice.tool("show_block", "p1"))
            assertEquals(revealed, ready(vm).saved.revealedCount)
            assertEquals("p1", vm.callScrollRequests.first().blockId)
        }

    @Test
    fun `a block of a step not shown yet reveals the step and then scrolls to it`() =
        vmTest {
            val vm = inCall()
            val before = ready(vm).saved.revealedCount
            val section = sectionIndexOf(ready(vm), "q2")!!
            assertEquals(true, section >= before)
            assertEquals("paused, waiting: end your turn now without speaking or calling tools; the outcome will arrive as [exercise_result]", voice.tool("start_exercise", "q2"))
            assertEquals(section + 1, ready(vm).saved.revealedCount)
            assertEquals(section, ready(vm).justRevealed)
            assertEquals("q2", vm.callScrollRequests.first().blockId)
            runCurrent()
            assertEquals("q2", vm.callState.value.focusedBlockId)
        }

    @Test
    fun `an answered exercise is not started again and a closed lesson refuses it`() =
        vmTest {
            val vm = inCall()
            vm.continueLesson()
            vm.updateExercise("q1") { it.copy(checked = true, outcome = Outcome.Correct) }
            val info = callBlockInfo(ready(vm), "q1")
            assertEquals("quiz_single", info?.type)
            assertEquals(AttemptOutcome.Correct, info?.lastOutcome)
            assertEquals("already_answered outcome=correct", voice.tool("start_exercise", "q1"))
            assertNull(callBlockInfo(ready(vm), "nope"))
        }

    @Test
    fun `a completed lesson is reported as completed`() =
        vmTest {
            val vm = inCall(LessonStatus.Completed)
            assertEquals("error: lesson_completed", voice.tool("start_exercise", "q1"))
        }
}
