package com.teachme.feature.lesson

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AttemptOutcome
import com.teachme.core.model.CallAvailability
import com.teachme.core.model.CallEnd
import com.teachme.core.model.CallStart
import com.teachme.core.model.CallsApi
import com.teachme.core.model.FollowUp
import com.teachme.core.model.InMemoryTopicTabInbox
import com.teachme.core.model.LessonStatus
import com.teachme.core.model.LessonView
import com.teachme.core.model.ReadAloudCoordinator
import com.teachme.core.model.TutoringMode
import com.teachme.core.model.UnreachableReason
import com.teachme.feature.lesson.call.CallPhase
import com.teachme.feature.lesson.call.CallPresence
import com.teachme.feature.lesson.call.CallVoiceFactory
import com.teachme.feature.lesson.call.ClientToolHandler
import com.teachme.feature.lesson.call.ExerciseResultOutcome
import com.teachme.feature.lesson.call.PAUSED_WAITING
import com.teachme.feature.lesson.call.SAY_GOT_IT_RIGHT
import com.teachme.feature.lesson.call.SAY_HOW_IT_WENT_NO_RETRY
import com.teachme.feature.lesson.call.SAY_HOW_IT_WENT_OR_RETRY
import com.teachme.feature.lesson.call.SAY_STILL_NOT_RIGHT
import com.teachme.feature.lesson.call.VoiceConversation
import com.teachme.feature.lesson.call.VoiceStatus
import com.teachme.feature.lesson.call.canTakeNewAttempt
import com.teachme.feature.lesson.call.finalOutcome
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.logic.Rating
import com.teachme.sdui.model.Flashcard
import com.teachme.sdui.model.QuizMulti
import kotlinx.coroutines.CompletableDeferred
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
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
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
        {"id":"q1","type":"quiz_multi","question":"?","options":[{"id":"a","text":"A","feedback":"f"},{"id":"b","text":"B","feedback":"f"},{"id":"c","text":"C","feedback":"f"}],"correct":["a","b"]},
        {"id":"s2","type":"heading","level":2,"text":"Due"},
        {"id":"q2","type":"quiz_single","question":"?","options":[{"id":"a","text":"A","feedback":"f"},{"id":"b","text":"B","feedback":"f"}],"correct":"a"},
        {"id":"f1","type":"flashcard","front":"F","back":"B"}]}"""

private class StubCalls : CallsApi {
    var availabilityResult: ApiResult<CallAvailability> = ApiResult.Success(CallAvailability.Unavailable)
    var availabilityLoads = 0

    override suspend fun availability(): ApiResult<CallAvailability> {
        availabilityLoads++
        return availabilityResult
    }

    override suspend fun startCall(lessonId: String) =
        ApiResult.Success(
            CallStart("call-1", Instant.EPOCH, 1800, 0, 120, false),
        )

    override suspend fun endCall(callId: String) = ApiResult.Success(CallEnd(callId, 1, 1, 120, false))
}

private class RecordingPresence : CallPresence {
    val phases = mutableListOf<CallPhase>()
    var title: String? = null
    var end: (() -> Unit)? = null
    var owner: Any? = null
    var released: Any? = null

    override fun onPhase(
        owner: Any,
        phase: CallPhase,
        title: String?,
        onEnd: () -> Unit,
    ) {
        this.owner = owner
        phases += phase
        this.title = title
        end = onEnd
    }

    override fun release(owner: Any) {
        released = owner
    }
}

private class StubVoice(
    private val readAloud: ReadAloudCoordinator,
) : VoiceConversation {
    /** Whether the call already held the audio when the connection was opened. */
    var heldAtConnect: Boolean? = null

    override val status = MutableStateFlow(VoiceStatus.Idle)
    var tools: ClientToolHandler? = null

    override suspend fun connect(
        callId: String,
        tools: ClientToolHandler,
    ) {
        heldAtConnect = readAloud.callActive.value
        this.tools = tools
        status.value = VoiceStatus.Connected
    }

    val muted = mutableListOf<Boolean>()
    val messages = mutableListOf<String>()

    override fun setMicMuted(muted: Boolean) {
        this.muted += muted
    }

    override suspend fun sendUserMessage(text: String) {
        messages += text
    }

    val ended = mutableListOf<Boolean>()

    /** When set, a goodbye is still playing until it completes. */
    var goodbye: CompletableDeferred<Unit>? = null

    override suspend fun end(afterSpeech: Boolean) {
        if (afterSpeech) goodbye?.await()
        ended += afterSpeech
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
    private val readAloud = ReadAloudCoordinator()
    private val voice = StubVoice(readAloud)
    private val calls = StubCalls()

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

    private val presence = RecordingPresence()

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
            callsApi = calls,
            voiceFactory = Optional.of(CallVoiceFactory { voice }),
            presence = presence,
            readAloud = readAloud,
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
    fun `a call holds the audio from before it connects until it ends`() =
        vmTest {
            val vm = inCall()
            assertEquals(true, voice.heldAtConnect)
            assertEquals(true, readAloud.callActive.value)
            vm.endCall()
            runCurrent()
            assertEquals(false, readAloud.callActive.value)
            vm.startCall()
            runCurrent()
            assertEquals(true, readAloud.callActive.value)
            ViewModelStore().apply { put("lesson", vm) }.clear()
            runCurrent()
            assertEquals(false, readAloud.callActive.value)
        }

    @Test
    fun `the audio stays held while the goodbye is still playing`() =
        vmTest {
            val vm = inCall()
            val goodbye = CompletableDeferred<Unit>()
            voice.goodbye = goodbye
            voice.tools!!.onClientTool("end_call", emptyMap())
            runCurrent()
            assertEquals(CallPhase.Ended, vm.callState.value.phase)
            assertEquals(true, readAloud.callActive.value)
            goodbye.complete(Unit)
            runCurrent()
            assertEquals(false, readAloud.callActive.value)
        }

    @Test
    fun `leaving the lesson releases the notification of its own call`() =
        vmTest {
            val vm = inCall()
            ViewModelStore().apply { put("lesson", vm) }.clear()
            runCurrent()
            assertSame(presence.owner, presence.released)
        }

    @Test
    fun `calling again during the goodbye cuts it off`() =
        vmTest {
            val vm = inCall()
            voice.tools!!.onClientTool("end_call", emptyMap())
            runCurrent()
            assertEquals(listOf(true), voice.ended)
            vm.startCall()
            runCurrent()
            assertEquals(listOf(true, false), voice.ended)
        }

    @Test
    fun `leaving the lesson during the goodbye cuts it off`() =
        vmTest {
            val vm = inCall()
            voice.tools!!.onClientTool("end_call", emptyMap())
            runCurrent()
            ViewModelStore().apply { put("lesson", vm) }.clear()
            runCurrent()
            assertEquals(listOf(true, false), voice.ended)
        }

    @Test
    fun `availability is loaded once when the lesson opens`() =
        vmTest {
            val available = CallAvailability(true, 42, 120, true, 1800)
            calls.availabilityResult = ApiResult.Success(available)
            backend.view = ApiResult.Success(LessonView(lesson(), CALL_LESSON, emptyList(), null))
            val vm = vm()
            assertEquals(false, vm.callAvailability.value.available)
            runCurrent()
            assertEquals(available, vm.callAvailability.value)
            assertEquals(1, calls.availabilityLoads)
        }

    @Test
    fun `a failed availability request means not available`() =
        vmTest {
            calls.availabilityResult = ApiResult.Failure(ApiFailure.Network(UnreachableReason.ConnectionRefused))
            backend.view = ApiResult.Success(LessonView(lesson(), CALL_LESSON, emptyList(), null))
            val vm = vm()
            runCurrent()
            assertEquals(false, vm.callAvailability.value.available)
            assertEquals(1, calls.availabilityLoads)
        }

    @Test
    fun `dismissing a finished call removes the bar and a new call can start`() =
        vmTest {
            val vm = inCall()
            vm.dismissCall()
            assertEquals(CallPhase.Active, vm.callState.value.phase)
            vm.endCall()
            runCurrent()
            assertEquals(CallPhase.Ended, vm.callState.value.phase)
            vm.dismissCall()
            runCurrent()
            assertEquals(CallPhase.Idle, vm.callState.value.phase)
            vm.startCall()
            runCurrent()
            assertEquals(CallPhase.Active, vm.callState.value.phase)
        }

    @Test
    fun `a finished call can be restarted without dismissing it`() =
        vmTest {
            val vm = inCall()
            vm.endCall()
            runCurrent()
            vm.startCall()
            runCurrent()
            assertEquals(CallPhase.Active, vm.callState.value.phase)
        }

    @Test
    fun `the presence follows the call and the notification action ends it`() =
        vmTest {
            val vm = inCall()
            assertEquals(CallPhase.Active, presence.phases.last())
            presence.end?.invoke()
            runCurrent()
            assertEquals(CallPhase.Ended, vm.callState.value.phase)
            assertEquals(CallPhase.Ended, presence.phases.last())
            assertEquals("Ownership", presence.title)
        }

    @Test
    fun `the mic switch reaches the call`() =
        vmTest {
            val vm = inCall()
            vm.setCallMicMuted(true)
            runCurrent()
            assertEquals(true, vm.callState.value.micMuted)
            assertEquals(false, vm.callState.value.micMutedByApp)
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
            assertEquals(PAUSED_WAITING, voice.tool("start_exercise", "q1"))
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
            assertEquals(PAUSED_WAITING, voice.tool("start_exercise", "q2"))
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
            vm.updateExercise("q1") { it.copy(attempts = 1, checked = true, outcome = Outcome.Correct) }
            val info = callBlockInfo(ready(vm), "q1")
            assertEquals("quiz_multi", info?.type)
            assertEquals(ExerciseResultOutcome.Correct, info?.lastOutcome)
            assertEquals(
                "already_answered outcome=correct retry=no: $SAY_GOT_IT_RIGHT",
                voice.tool("start_exercise", "q1"),
            )
            assertNull(callBlockInfo(ready(vm), "nope"))
        }

    private fun wrongCheck(vm: LessonViewModel) =
        vm.updateExercise("q1") {
            it.copy(attempts = 1, checked = true, outcome = Outcome.Incorrect)
        }

    @Test
    fun `the first final attempt during the pause resumes the call with the result, once`() =
        vmTest {
            val vm = inCall()
            voice.tool("start_exercise", "q1")
            runCurrent()
            assertEquals(CallPhase.Paused, vm.callState.value.phase)
            assertEquals(emptyList<String>(), voice.messages)
            wrongCheck(vm)
            runCurrent()
            vm.updateExercise("q1") { it.copy(attempts = 2, checked = true, outcome = Outcome.Correct) }
            runCurrent()
            assertEquals(listOf("[exercise_result] block=q1 outcome=wrong feedback=\"\""), voice.messages)
            val call = vm.callState.value
            assertEquals(CallPhase.Active, call.phase)
            assertNull(call.focusedBlockId)
            assertEquals(true, call.teacherCommenting)
            assertEquals(listOf(true, false), voice.muted)
        }

    @Test
    fun `an attempt landing right after the pause starts is reported once`() =
        vmTest {
            val vm = inCall()
            voice.tool("start_exercise", "q1")
            // No emission has run yet: the attempt lands before the controller saw the pause.
            wrongCheck(vm)
            runCurrent()
            vm.updateExercise("q1") { it.copy(attempts = 2, checked = true, outcome = Outcome.Correct) }
            runCurrent()
            assertEquals(listOf("[exercise_result] block=q1 outcome=wrong feedback=\"\""), voice.messages)
        }

    @Test
    fun `an attempt made before the pause is not reported`() =
        vmTest {
            val vm = inCall()
            wrongCheck(vm)
            runCurrent()
            assertEquals(
                "already_answered outcome=wrong: $SAY_HOW_IT_WENT_OR_RETRY",
                voice.tool("start_exercise", "q1"),
            )
            assertEquals(PAUSED_WAITING, voice.tool("start_exercise", "q1"))
            runCurrent()
            assertEquals(CallPhase.Paused, vm.callState.value.phase)
            assertEquals(emptyList<String>(), voice.messages)
            vm.updateExercise("q1") { it.copy(attempts = 2, checked = true, outcome = Outcome.Incorrect) }
            runCurrent()
            assertEquals(
                listOf("[exercise_result] block=q1 outcome=wrong feedback=\"\": $SAY_STILL_NOT_RIGHT"),
                voice.messages,
            )
        }

    @Test
    fun `a flashcard rating reopened and given again unchanged resumes the call`() =
        vmTest {
            val vm = inCall()
            voice.tool("start_exercise", "f1")
            runCurrent()
            vm.updateExercise("f1") { it.copy(revealed = true, rating = Rating.Good) }
            runCurrent()
            assertEquals(PAUSED_WAITING, voice.tool("start_exercise", "f1"))
            runCurrent()
            vm.updateExercise("f1", ExerciseReducers::reopenRating)
            runCurrent()
            assertEquals(CallPhase.Paused, vm.callState.value.phase)
            vm.updateExercise("f1") { ExerciseReducers.rate(it, Rating.Good) }
            runCurrent()
            assertEquals(CallPhase.Active, vm.callState.value.phase)
            assertEquals(2, voice.messages.size)
            assertEquals("[exercise_result] block=f1 outcome=correct feedback=\"\"", voice.messages[1])
        }

    @Test
    fun `a checked single choice quiz is never paused on`() =
        vmTest {
            val vm = inCall()
            vm.updateExercise("q2") { it.copy(attempts = 1, checked = true, outcome = Outcome.Incorrect) }
            runCurrent()
            repeat(2) {
                assertEquals(
                    "already_answered outcome=wrong retry=no: $SAY_HOW_IT_WENT_NO_RETRY",
                    voice.tool("start_exercise", "q2"),
                )
            }
            runCurrent()
            assertEquals(CallPhase.Active, vm.callState.value.phase)
        }

    @Test
    fun `an exercise of a section already left takes no new attempt`() =
        vmTest {
            val vm = inCall()
            vm.continueLesson()
            wrongCheck(vm)
            runCurrent()
            assertEquals(true, callBlockInfo(ready(vm), "q1")?.canTakeNewAttempt)
            vm.continueLesson()
            runCurrent()
            assertEquals(
                "already_answered outcome=wrong retry=no: $SAY_HOW_IT_WENT_NO_RETRY",
                voice.tool("start_exercise", "q1"),
            )
        }

    @Test
    fun `the app retry rule decides whether a block takes a new attempt`() {
        val wrong = ExerciseState(attempts = 1, checked = true, outcome = Outcome.Incorrect)
        val multi = QuizMulti(id = "m", question = "?", options = emptyList(), correct = emptyList())
        assertEquals(true, canTakeNewAttempt(multi, wrong, locked = false))
        assertEquals(false, canTakeNewAttempt(multi, wrong, locked = true))
        assertEquals(false, canTakeNewAttempt(multi, wrong.copy(attempts = 2), locked = false))
        assertEquals(false, canTakeNewAttempt(multi, wrong.copy(outcome = Outcome.Correct), locked = false))
        val card = Flashcard(id = "f", front = "F", back = "B")
        val rated = ExerciseState(rating = Rating.Again)
        assertEquals(true, canTakeNewAttempt(card, rated, locked = false))
        assertEquals(false, canTakeNewAttempt(card, rated, locked = true))
    }

    @Test
    fun `a rated flashcard is reported from its rating`() {
        val rated = { rating: Rating -> finalOutcome("flashcard", ExerciseState(rating = rating)) }
        assertEquals(ExerciseResultOutcome.Wrong, rated(Rating.Again))
        assertEquals(ExerciseResultOutcome.Partial, rated(Rating.Hard))
        assertEquals(ExerciseResultOutcome.Correct, rated(Rating.Good))
        assertEquals(ExerciseResultOutcome.Correct, rated(Rating.Easy))
        assertNull(finalOutcome("flashcard", ExerciseState(revealed = true)))
    }

    @Test
    fun `an open answer that is not settled has no final result`() {
        val graded = ExerciseState(submitted = true, outcome = Outcome.Partial, feedback = "Quasi.")
        assertEquals(ExerciseResultOutcome.Partial, finalOutcome("open_answer", graded))
        assertNull(finalOutcome("open_answer", graded.copy(followUp = "Perché?")))
        assertNull(finalOutcome("open_answer", graded.copy(evaluating = true)))
        assertNull(finalOutcome("open_answer", ExerciseState()))
    }

    @Test
    fun `a submitted open answer with an outcome and no feedback is never paused on`() =
        vmTest {
            val vm = inOpenAnswerCall()
            vm.updateExercise("oa") { it.copy(submitted = true, outcome = Outcome.Partial) }
            runCurrent()
            assertEquals(
                "already_answered outcome=partial retry=no: $SAY_HOW_IT_WENT_NO_RETRY",
                voice.tool("start_exercise", "oa"),
            )
            runCurrent()
            assertEquals(CallPhase.Active, vm.callState.value.phase)
        }

    @Test
    fun `a submitted open answer still waiting for its grade is never paused on`() =
        vmTest {
            val vm = inOpenAnswerCall()
            vm.updateExercise("oa") { it.copy(submitted = true, serverPending = true) }
            runCurrent()
            repeat(2) {
                assertEquals(
                    "already_answered outcome=pending retry=no: say in one short sentence that their answer is " +
                        "still waiting to be graded, then go on to the next block",
                    voice.tool("start_exercise", "oa"),
                )
            }
            runCurrent()
            assertEquals(CallPhase.Active, vm.callState.value.phase)
        }

    @Test
    fun `an open answer being evaluated pauses the call until its grade`() =
        vmTest {
            backend.grade = { _ -> AttemptOutcome.Partial to "Quasi." }
            val vm = inOpenAnswerCall()
            // Grading is in flight: the grader has not answered yet.
            answer(vm, "Prima.", followUp = false)
            assertEquals(true, ready(vm).exercise("oa").evaluating)
            assertEquals(PAUSED_WAITING, voice.tool("start_exercise", "oa"))
            // The grade of the attempt that was in flight when the pause began ends it.
            runCurrent()
            assertEquals(listOf("[exercise_result] block=oa outcome=partial feedback=\"Quasi.\""), voice.messages)
            assertEquals(CallPhase.Active, vm.callState.value.phase)
        }

    @Test
    fun `an open answer being evaluated that ends pending resumes the call`() =
        vmTest {
            // The default grader answers null: the server stores it as pending.
            val vm = inOpenAnswerCall()
            answer(vm, "Prima.", followUp = false)
            assertEquals(PAUSED_WAITING, voice.tool("start_exercise", "oa"))
            runCurrent()
            assertEquals(listOf("[exercise_result] block=oa outcome=pending feedback=\"\""), voice.messages)
            assertEquals(CallPhase.Active, vm.callState.value.phase)
        }

    @Test
    fun `a new start_exercise after the result pauses again`() =
        vmTest {
            val vm = inCall()
            voice.tool("start_exercise", "q1")
            runCurrent()
            wrongCheck(vm)
            runCurrent()
            assertEquals(CallPhase.Active, vm.callState.value.phase)
            assertEquals(PAUSED_WAITING, voice.tool("start_exercise", "q1"))
            runCurrent()
            assertEquals(CallPhase.Paused, vm.callState.value.phase)
            assertEquals("q1", vm.callState.value.focusedBlockId)
            vm.updateExercise("q1") { it.copy(attempts = 2, checked = true, outcome = Outcome.Correct) }
            runCurrent()
            assertEquals(2, voice.messages.size)
            assertEquals("[exercise_result] block=q1 outcome=correct feedback=\"\"", voice.messages[1])
        }

    @Test
    fun `ending the call while paused clears the ring and leaves the exercise answerable`() =
        vmTest {
            val vm = inCall()
            voice.tool("start_exercise", "q1")
            runCurrent()
            vm.endCall()
            runCurrent()
            assertEquals(CallPhase.Ended, vm.callState.value.phase)
            assertNull(vm.callState.value.focusedBlockId)
            wrongCheck(vm)
            runCurrent()
            assertEquals(Outcome.Incorrect, ready(vm).exercise("q1").outcome)
            assertEquals(emptyList<String>(), voice.messages)
        }

    /** A socratic lesson with the open answer "oa" in the first section and a call running. */
    private fun TestScope.inOpenAnswerCall(): LessonViewModel {
        backend.view =
            ApiResult.Success(
                LessonView(lesson().copy(tutoringMode = TutoringMode.Socratic), SMALL_LESSON, emptyList(), null),
            )
        val vm = vm()
        runCurrent()
        vm.startCall()
        runCurrent()
        return vm
    }

    /** [inOpenAnswerCall], paused on "oa". */
    private suspend fun TestScope.pausedOnOpenAnswer(): LessonViewModel {
        val vm = inOpenAnswerCall()
        voice.tool("start_exercise", "oa")
        runCurrent()
        assertEquals(CallPhase.Paused, vm.callState.value.phase)
        return vm
    }

    private fun TestScope.answer(
        vm: LessonViewModel,
        text: String,
        followUp: Boolean,
    ) {
        if (followUp) {
            vm.updateExercise("oa") { ExerciseReducers.setFollowUpDraft(it, text, 300) }
            vm.updateExercise("oa") { ExerciseReducers.submitFollowUp(it) }
        } else {
            vm.updateExercise("oa") { ExerciseReducers.setAnswer(it, text, 300) }
            vm.updateExercise("oa") { ExerciseReducers.submit(it) }
        }
    }

    @Test
    fun `an open answer with a follow-up sends nothing until the next attempt is final`() =
        vmTest {
            backend.grade =
                { q ->
                    if (q.attemptNumber ==
                        1
                    ) {
                        AttemptOutcome.Partial to "Quasi."
                    } else {
                        AttemptOutcome.Correct to "Bene."
                    }
                }
            backend.followUpOf = { q -> if (q.attemptNumber == 1) FollowUp(1, "Perché?") else null }
            val vm = pausedOnOpenAnswer()
            answer(vm, "Prima.", followUp = false)
            // Grading is in flight: the grader has not answered yet.
            assertEquals(true, ready(vm).exercise("oa").evaluating)
            assertEquals(emptyList<String>(), voice.messages)
            runCurrent()
            // Graded with a Socratic follow-up: not final, the call stays paused and muted.
            assertEquals(true, ready(vm).exercise("oa").awaitingFollowUp)
            assertEquals(emptyList<String>(), voice.messages)
            assertEquals(CallPhase.Paused, vm.callState.value.phase)
            assertEquals(listOf(true), voice.muted)
            answer(vm, "Seconda.", followUp = true)
            assertEquals(emptyList<String>(), voice.messages)
            runCurrent()
            assertEquals(listOf("[exercise_result] block=oa outcome=correct feedback=\"Bene.\""), voice.messages)
            assertEquals(CallPhase.Active, vm.callState.value.phase)
            assertNull(vm.callState.value.focusedBlockId)
            assertEquals(false, vm.callState.value.micMuted)
            assertEquals(listOf(true, false), voice.muted)
        }

    @Test
    fun `an open answer the grader leaves pending is reported as pending, once`() =
        vmTest {
            // The default grader answers null: the server stores it as pending.
            val vm = pausedOnOpenAnswer()
            answer(vm, "Prima.", followUp = false)
            assertEquals(emptyList<String>(), voice.messages)
            runCurrent()
            assertEquals(listOf("[exercise_result] block=oa outcome=pending feedback=\"\""), voice.messages)
            assertEquals(CallPhase.Active, vm.callState.value.phase)
            assertEquals(listOf(true, false), voice.muted)
            runCurrent()
            assertEquals(1, voice.messages.size)
        }

    @Test
    fun `a completed lesson is reported as completed`() =
        vmTest {
            val vm = inCall(LessonStatus.Completed)
            assertEquals("error: lesson_completed", voice.tool("start_exercise", "q1"))
        }
}
