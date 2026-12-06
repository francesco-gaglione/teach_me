package com.teachme.feature.lesson

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiError
import com.teachme.core.model.ApiFailure
import com.teachme.core.model.ApiResult
import com.teachme.core.model.AttemptOutcome
import com.teachme.core.model.FollowUp
import com.teachme.core.model.InMemoryTopicTabInbox
import com.teachme.core.model.LessonView
import com.teachme.core.model.TutoringMode
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.Outcome
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.cancel
import kotlinx.coroutines.test.StandardTestDispatcher
import kotlinx.coroutines.test.TestResult
import kotlinx.coroutines.test.TestScope
import kotlinx.coroutines.test.resetMain
import kotlinx.coroutines.test.runCurrent
import kotlinx.coroutines.test.runTest
import kotlinx.coroutines.test.setMain
import kotlinx.serialization.json.put
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

/** The follow-up loop of a socratic open_answer against a backend (open_answer.md section S2, lesson.md section 5). */
@OptIn(ExperimentalCoroutinesApi::class)
class SocraticLoopTest {
    private val backend = FakeLessons()
    private val queue = MemoryQueue()
    private val store = FakeStore()
    private val created = mutableListOf<LessonViewModel>()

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

    private fun socraticLesson() {
        backend.view =
            ApiResult.Success(
                LessonView(lesson().copy(tutoringMode = TutoringMode.Socratic), SMALL_LESSON, emptyList(), null),
            )
    }

    private fun vm(
        syncQueue: MemoryQueue = queue,
        localStore: FakeStore = store,
    ) = LessonViewModel(
        SavedStateHandle(mapOf("key" to "L1")),
        FakeSource(null),
        localStore,
        FakeLogger(),
        ImmediateDispatchers(),
        backend,
        AttemptSyncer(
            backend,
            syncQueue,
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
        syncQueue,
        InMemoryTopicTabInbox(),
        NoSkillsRepository,
        NoNextStepRepository,
        CreditTrackingMonitor(),
    ).also { created += it }

    private fun TestScope.opened(): LessonViewModel {
        val vm = vm()
        runCurrent()
        vm.continueLesson()
        // The other required exercise of the section is done, so only the open answer decides "Continua".
        vm.updateExercise("q1") { ExerciseReducers.selectSingle(it, "a") }
        vm.updateExercise("q1") {
            ExerciseReducers.checkQuizSingle(
                com.teachme.sdui.model
                    .QuizSingle("q1", question = "?", options = emptyList(), correct = "a"),
                it,
                5,
            )
        }
        return vm
    }

    private fun ready(vm: LessonViewModel) = vm.state.value as LessonUiState.Ready

    private fun TestScope.firstAnswer(vm: LessonViewModel) {
        vm.updateExercise("oa") { ExerciseReducers.setAnswer(it, "Prima risposta.", 300) }
        vm.updateExercise("oa") { ExerciseReducers.submit(it) }
        runCurrent()
    }

    private fun TestScope.followUpAnswer(
        vm: LessonViewModel,
        text: String,
    ) {
        vm.updateExercise("oa") { ExerciseReducers.setFollowUpDraft(it, text, 300) }
        vm.updateExercise("oa") { ExerciseReducers.submitFollowUp(it) }
        runCurrent()
    }

    /** Partial with a follow-up until attempt 3; on the fourth the explanation. */
    private fun gradeLikeTheBackend() {
        backend.grade = { q ->
            if (q.attemptNumber >= 4) {
                AttemptOutcome.Incorrect to "Ecco l'idea."
            } else {
                AttemptOutcome.Partial to "Quasi ${q.attemptNumber}."
            }
        }
        backend.followUpOf = { q ->
            if (q.attemptNumber <= 3) FollowUp(q.attemptNumber, "Rilancio ${q.attemptNumber}?") else null
        }
        backend.explainedOf = { q -> q.attemptNumber >= 4 }
    }

    @Test
    fun `a graded wrong answer opens the follow-up and Continua stays locked`() =
        vmTest {
            socraticLesson()
            gradeLikeTheBackend()
            val vm = opened()
            firstAnswer(vm)
            val oa = ready(vm).exercise("oa")
            assertTrue(oa.awaitingFollowUp)
            assertEquals("Rilancio 1?", oa.followUp)
            assertFalse("a follow-up is open: not unlocked", ready(vm).isUnlocked())
            assertTrue(ready(vm).followUpLocked)
        }

    @Test
    fun `the answer to the follow-up goes out as attempt n+1 and the history keeps the earlier turns`() =
        vmTest {
            socraticLesson()
            gradeLikeTheBackend()
            val vm = opened()
            firstAnswer(vm)
            followUpAnswer(vm, "Seconda risposta.")
            assertEquals(
                listOf(1, 2),
                backend.requests
                    .flatten()
                    .filter { it.blockId == "oa" }
                    .map { it.attemptNumber },
            )
            val oa = ready(vm).exercise("oa")
            assertEquals(2, oa.openAttempt)
            assertEquals(listOf("Prima risposta."), oa.turns.map { it.answer })
            assertEquals(Outcome.Partial, oa.turns.single().outcome)
            assertEquals("Rilancio 2?", oa.followUp)
            assertFalse(ready(vm).isUnlocked())
        }

    @Test
    fun `the fourth error ends the loop with the explanation and unlocks Continua`() =
        vmTest {
            socraticLesson()
            gradeLikeTheBackend()
            val vm = opened()
            firstAnswer(vm)
            followUpAnswer(vm, "Seconda.")
            followUpAnswer(vm, "Terza.")
            followUpAnswer(vm, "Quarta.")
            assertEquals(
                listOf(1, 2, 3, 4),
                backend.requests
                    .flatten()
                    .filter { it.blockId == "oa" }
                    .map { it.attemptNumber },
            )
            val oa = ready(vm).exercise("oa")
            assertTrue(oa.explained)
            assertNull(oa.followUp)
            assertEquals(3, oa.turns.size)
            assertEquals("Ecco l'idea.", oa.feedback)
            assertTrue(ready(vm).isUnlocked())
            assertFalse(ExerciseReducers.canSubmitFollowUp(oa))
        }

    @Test
    fun `a follow-up answer that stays pending is registered and unlocks Continua`() =
        vmTest {
            socraticLesson()
            gradeLikeTheBackend()
            val vm = opened()
            firstAnswer(vm)
            backend.grade = { null }
            followUpAnswer(vm, "Seconda.")
            val oa = ready(vm).exercise("oa")
            assertTrue(oa.serverPending)
            assertFalse(oa.evaluating)
            assertEquals(2, oa.openAttempt)
            assertTrue("not the learner's fault: unlocked", ready(vm).isUnlocked())
            // "Valuta ora" sends the same attempt number again, not attempt 1.
            vm.reevaluate("oa")
            runCurrent()
            assertEquals(
                2,
                backend.requests
                    .last()
                    .single()
                    .attemptNumber,
            )
        }

    @Test
    fun `reopening rebuilds the turns from the attempts of the backend`() =
        vmTest {
            socraticLesson()
            gradeLikeTheBackend()
            val first = opened()
            firstAnswer(first)
            followUpAnswer(first, "Seconda risposta.")
            first.viewModelScope.cancel()
            // A new screen with no local state: everything comes from LessonView.attempts.
            val reopened = vm(MemoryQueue(), FakeStore())
            runCurrent()
            val oa = ready(reopened).exercise("oa")
            assertEquals(2, oa.openAttempt)
            assertEquals(listOf("Prima risposta."), oa.turns.map { it.answer })
            assertEquals("Seconda risposta.", oa.texts[ExerciseReducers.ANSWER_KEY])
            assertEquals("Rilancio 2?", oa.followUp)
            assertTrue(oa.awaitingFollowUp)
        }

    @Test
    fun `a follow-up that arrives after Continua is answerable and never locks the next section`() =
        vmTest {
            backend.view =
                ApiResult.Success(
                    LessonView(
                        lesson().copy(tutoringMode = TutoringMode.Socratic),
                        """{"catalog_version":1,"title":"T","objective":"O","estimated_minutes":5,"glossary":[],"sources":[],
                        "blocks":[{"id":"h1","type":"heading","level":1,"text":"T"},
                        {"id":"s1","type":"heading","level":2,"text":"Uno"},
                        {"id":"oa","type":"open_answer","question":"Perché?","max_chars":300},
                        {"id":"s2","type":"heading","level":2,"text":"Due"},
                        {"id":"p2","type":"paragraph","text":"Avanti."}]}""",
                        emptyList(),
                        null,
                    ),
                )
            val vm = vm()
            runCurrent()
            vm.continueLesson()
            // The Grader cannot answer: the answer is registered and "Continua" is free.
            firstAnswer(vm)
            assertTrue(ready(vm).exercise("oa").serverPending)
            assertTrue(ready(vm).isUnlocked())
            vm.continueLesson()
            runCurrent()
            // The grade comes late, with a follow-up: the field is answerable in the passed section.
            gradeLikeTheBackend()
            vm.reevaluate("oa")
            runCurrent()
            assertTrue(ready(vm).exercise("oa").awaitingFollowUp)
            assertTrue("no lock on the next section", ready(vm).isUnlocked())
            assertFalse(ready(vm).followUpLocked)
            followUpAnswer(vm, "Seconda.")
            assertEquals(2, ready(vm).exercise("oa").openAttempt)
            assertEquals(
                listOf(1, 1, 2),
                backend.requests
                    .flatten()
                    .filter { it.blockId == "oa" }
                    .map { it.attemptNumber },
            )
        }

    @Test
    fun `a standard lesson ignores a follow-up in the grade and keeps Continua unlocked`() =
        vmTest {
            gradeLikeTheBackend()
            val vm = opened()
            firstAnswer(vm)
            val oa = ready(vm).exercise("oa")
            assertTrue(oa.graded)
            assertNull(oa.followUp)
            assertFalse(oa.explained)
            assertEquals(1, oa.openAttempt)
            assertTrue(ready(vm).isUnlocked())
            assertFalse(ready(vm).followUpLocked)
        }

    @Test
    fun `attempt_pending from the backend drops the turn and rebuilds the block without a message`() =
        vmTest {
            socraticLesson()
            gradeLikeTheBackend()
            val vm = opened()
            firstAnswer(vm)
            backend.failures += ApiFailure.Unexpected(409, ApiError("attempt_pending", "pending"))
            followUpAnswer(vm, "Seconda.")
            val oa = ready(vm).exercise("oa")
            // The backend only knows attempt 1: the block is the open follow-up again, nothing is queued, nothing shown.
            assertEquals(1, oa.openAttempt)
            assertTrue(oa.awaitingFollowUp)
            assertFalse(oa.notEvaluable)
            assertFalse(oa.evaluating)
            assertEquals(0, queue.size)
            assertFalse(ready(vm).closedElsewhere)
        }

    private fun reconcileOn422(issue: String) =
        vmTest {
            socraticLesson()
            gradeLikeTheBackend()
            val vm = opened()
            firstAnswer(vm)
            backend.failures +=
                ApiFailure.Validation(
                    listOf(
                        com.teachme.core.model
                            .ApiErrorDetail("attempts[0].attempt_number", issue),
                    ),
                )
            followUpAnswer(vm, "Testo digitato.")
            val oa = ready(vm).exercise("oa")
            assertEquals(1, oa.openAttempt)
            assertTrue(oa.awaitingFollowUp)
            assertFalse(oa.notEvaluable)
            assertFalse(oa.evaluating)
            assertEquals("Testo digitato.", oa.texts[ExerciseReducers.FOLLOW_UP_KEY])
            assertEquals(0, queue.size)
        }

    @Test
    fun `a 422 out_of_order reconciles like attempt_pending and keeps the typed text`() = reconcileOn422("out_of_order")

    @Test
    fun `a 422 attempt_limit reconciles like attempt_pending and keeps the typed text`() =
        reconcileOn422("attempt_limit")

    @Test
    fun `a follow-up queued offline is sent in order when the network returns`() =
        vmTest {
            socraticLesson()
            gradeLikeTheBackend()
            val vm = opened()
            firstAnswer(vm)
            backend.failures += ApiFailure.Network(com.teachme.core.model.UnreachableReason.Timeout)
            followUpAnswer(vm, "Seconda.")
            var oa = ready(vm).exercise("oa")
            assertFalse(oa.evaluating)
            assertFalse(oa.serverPending)
            assertEquals(2, oa.openAttempt)
            assertEquals(1, queue.size)
            assertTrue("queued offline: not the learner's fault", ready(vm).isUnlocked())
            vm.retryQueueNow()
            runCurrent()
            oa = ready(vm).exercise("oa")
            assertEquals(0, queue.size)
            assertEquals("Rilancio 2?", oa.followUp)
            assertEquals(1, oa.turns.size)
        }

    @Test
    fun `a failed reload after a reconcile is retried and then rebuilds the block`() =
        vmTest {
            socraticLesson()
            gradeLikeTheBackend()
            val vm = opened()
            firstAnswer(vm)
            val good = backend.view
            backend.view = ApiResult.Failure(ApiFailure.Network(com.teachme.core.model.UnreachableReason.Timeout))
            backend.failures += ApiFailure.Unexpected(409, ApiError("attempt_pending", "pending"))
            followUpAnswer(vm, "Seconda.")
            // Nothing is queued, the reload failed: not the open follow-up yet, but not stuck either.
            assertFalse(ready(vm).exercise("oa").evaluating)
            backend.view = good
            vm.retryQueueNow()
            runCurrent()
            val oa = ready(vm).exercise("oa")
            assertEquals(1, oa.openAttempt)
            assertTrue(oa.awaitingFollowUp)
            assertEquals("Seconda.", oa.texts[ExerciseReducers.FOLLOW_UP_KEY])
        }

    @Test
    fun `a saved turn newer than the device knows does not leave the block evaluating`() =
        vmTest {
            socraticLesson()
            gradeLikeTheBackend()
            val vm = opened()
            firstAnswer(vm)
            vm.updateExercise("oa") { it.copy(evaluating = true) }
            queue.enqueue(
                com.teachme.core.model.QueuedAttempt(
                    "L1",
                    "oa",
                    "open_answer",
                    2,
                    kotlinx.serialization.json.buildJsonObject { put("text", "x") },
                    null,
                    1L,
                ),
            )
            vm.retryQueueNow()
            runCurrent()
            assertFalse(ready(vm).exercise("oa").evaluating)
        }

    private fun reloadStops(failure: ApiFailure) =
        vmTest {
            socraticLesson()
            gradeLikeTheBackend()
            val vm = opened()
            firstAnswer(vm)
            backend.view = ApiResult.Failure(failure)
            backend.failures += ApiFailure.Unexpected(409, ApiError("attempt_pending", "pending"))
            followUpAnswer(vm, "Seconda.")
            val calls = backend.getCalls
            // A permanent failure is not retried: no more reloads, however many flushes follow.
            vm.retryQueueNow()
            runCurrent()
            vm.onResume()
            runCurrent()
            assertEquals(calls, backend.getCalls)
        }

    @Test
    fun `a lesson that is gone stops the reconcile reloads`() = reloadStops(ApiFailure.NotFound)

    @Test
    fun `an expired session stops the reconcile reloads`() = reloadStops(ApiFailure.Unauthorized)
}
