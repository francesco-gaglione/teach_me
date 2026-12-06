package com.teachme.feature.lesson

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiResult
import com.teachme.core.model.Attempt
import com.teachme.core.model.AttemptOutcome
import com.teachme.core.model.InMemoryTopicTabInbox
import com.teachme.core.model.LessonKind
import com.teachme.core.model.LessonView
import com.teachme.sdui.logic.ExerciseReducers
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
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test
import java.time.Instant

private const val ASSESSMENT_DOC =
    """{"catalog_version":1,"title":"Verifica","objective":"","estimated_minutes":8,
        "glossary":[],"sources":[],"blocks":[
        {"id":"h1","type":"heading","level":1,"text":"Verifica"},
        {"id":"q1","type":"open_answer","question":"Uno?","purpose":"assessment","max_chars":300},
        {"id":"q2","type":"open_answer","question":"Due?","purpose":"assessment","max_chars":300},
        {"id":"q3","type":"open_answer","question":"Tre?","purpose":"assessment","max_chars":300}]}"""

private const val DIAGNOSTIC_DOC =
    """{"catalog_version":1,"title":"Diagnosi","objective":"","estimated_minutes":8,
        "glossary":[],"sources":[],"blocks":[
        {"id":"h1","type":"heading","level":1,"text":"Diagnosi"},
        {"id":"d1","type":"open_answer","question":"Uno?","purpose":"diagnostic","difficulty":"medium","max_chars":300},
        {"id":"d2","type":"open_answer","question":"Due?","purpose":"diagnostic","difficulty":"hard","max_chars":300}]}"""

/** The question flow of diagnostic and assessment lessons (assessment-lessons.md sections 2-5) against a backend. */
@OptIn(ExperimentalCoroutinesApi::class)
class AssessmentLessonTest {
    private val backend = FakeLessons()
    private val queue = MemoryQueue()
    private val store = FakeStore()
    private val dispatchers = ImmediateDispatchers()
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

    private fun open(
        kind: LessonKind,
        document: String,
        attempts: List<Attempt> = emptyList(),
    ) {
        backend.view = ApiResult.Success(LessonView(lesson().copy(kind = kind), document, attempts, null))
        attempts.forEach { backend.store[Triple("L1", it.blockId, it.attemptNumber)] = it }
    }

    private fun vm() =
        LessonViewModel(
            SavedStateHandle(mapOf("key" to "L1")),
            FakeSource(null),
            store,
            FakeLogger(),
            dispatchers,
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
        ).also { created += it }

    private fun ready(vm: LessonViewModel) = vm.state.value as LessonUiState.Ready

    private fun TestScope.answer(
        vm: LessonViewModel,
        id: String,
    ) {
        vm.updateExercise(id) { ExerciseReducers.setAnswer(it, "Risposta a $id.", 300) }
        vm.updateExercise(id) { ExerciseReducers.submit(it) }
        runCurrent()
    }

    private fun answered(
        id: String,
        number: Int = 1,
        outcome: AttemptOutcome = AttemptOutcome.Pending,
        at: Instant = Instant.ofEpochMilli(1_000),
    ) = Attempt(
        id = "$id-$number",
        blockId = id,
        blockType = "open_answer",
        attemptNumber = number,
        answer = buildJsonObject { put("text", "Risposta a $id.") },
        outcome = outcome,
        grade = null,
        answeredAt = at,
    )

    @Test fun `an assessment is paged with an introduction step and one numbered step per question`() =
        vmTest {
            open(LessonKind.BranchAssessment, ASSESSMENT_DOC)
            val vm = vm()
            runCurrent()
            val r = ready(vm)
            assertTrue(r.paged)
            assertEquals(4, r.sections.sections.size)
            assertEquals(3, r.sections.numberedCount)
            assertEquals(0, r.currentIndex)
            assertFalse(r.introSkipped)
            // "Inizia" reveals the first question; "Avanti" is locked until it is answered.
            vm.continueLesson()
            assertEquals(1, ready(vm).currentIndex)
            assertFalse(ready(vm).isUnlocked())
            answer(vm, "q1")
            assertTrue(ready(vm).isUnlocked())
        }

    @Test fun `the verdicts are held until the last question is sent`() =
        vmTest {
            backend.grade = { AttemptOutcome.Correct to "Esatto." }
            open(LessonKind.BranchAssessment, ASSESSMENT_DOC)
            val vm = vm()
            runCurrent()
            vm.continueLesson()
            answer(vm, "q1")
            // The grade is in the response and stored, but not drawn: some question has no attempt.
            assertEquals("Esatto.", ready(vm).exercise("q1").feedback)
            assertTrue(ready(vm).assessmentHeld)
            vm.continueLesson()
            answer(vm, "q2")
            assertTrue(ready(vm).assessmentHeld)
            vm.continueLesson()
            answer(vm, "q3")
            assertFalse(ready(vm).assessmentHeld)
        }

    @Test fun `the last answer only in the offline queue releases the verdicts`() =
        vmTest {
            backend.grade = { AttemptOutcome.Correct to "Esatto." }
            open(LessonKind.FinalAssessment, ASSESSMENT_DOC)
            val vm = vm()
            runCurrent()
            vm.continueLesson()
            answer(vm, "q1")
            vm.continueLesson()
            answer(vm, "q2")
            // Graded and stored, yet held: the card draws the saved line, not the feedback.
            assertEquals("Esatto.", ready(vm).exercise("q1").feedback)
            assertEquals("Esatto.", ready(vm).exercise("q2").feedback)
            assertTrue(ready(vm).assessmentHeld)
            assertEquals(0, queue.size)
            backend.failures +=
                com.teachme.core.model.ApiFailure
                    .Network(com.teachme.core.model.UnreachableReason.ConnectionRefused)
            vm.continueLesson()
            answer(vm, "q3")
            // The last answer is only in the queue: it counts as an attempt and releases the hold.
            assertEquals(1, queue.size)
            assertTrue(ready(vm).exercise("q3").submitted)
            assertFalse(ready(vm).assessmentHeld)
        }

    @Test fun `a held assessment reopened before the last question is still held`() =
        vmTest {
            open(
                LessonKind.BranchAssessment,
                ASSESSMENT_DOC,
                listOf(
                    answered("q1", outcome = AttemptOutcome.Correct),
                    answered("q2", outcome = AttemptOutcome.Incorrect),
                ),
            )
            val vm = vm()
            runCurrent()
            assertTrue(ready(vm).assessmentHeld)
        }

    @Test fun `reopening resumes at the first unanswered question and skips the introduction`() =
        vmTest {
            open(LessonKind.BranchAssessment, ASSESSMENT_DOC, listOf(answered("q1"), answered("q2")))
            val vm = vm()
            runCurrent()
            val r = ready(vm)
            assertTrue(r.introSkipped)
            assertEquals(4, r.saved.revealedCount)
            assertEquals(3, r.currentIndex)
            assertFalse(r.isUnlocked())
        }

    @Test fun `a late reopening of an unfinished assessment says the answers already count`() =
        vmTest {
            dispatchers.now = 3L * 24 * 60 * 60 * 1000
            open(LessonKind.BranchAssessment, ASSESSMENT_DOC, listOf(answered("q1", at = Instant.ofEpochMilli(1_000))))
            val vm = vm()
            runCurrent()
            assertTrue(ready(vm).lateReopenNote)
        }

    @Test fun `a recent reopening has no late line`() =
        vmTest {
            open(LessonKind.BranchAssessment, ASSESSMENT_DOC, listOf(answered("q1")))
            val vm = vm()
            runCurrent()
            assertFalse(ready(vm).lateReopenNote)
        }

    @Test fun `a diagnostic answer is saved pending and never graded again on resume`() =
        vmTest {
            open(LessonKind.Diagnostic, DIAGNOSTIC_DOC)
            val vm = vm()
            runCurrent()
            vm.continueLesson()
            answer(vm, "d1")
            assertTrue(ready(vm).exercise("d1").serverPending)
            assertFalse(ready(vm).assessmentHeld)
            val sent = backend.requests.size
            vm.onResume()
            runCurrent()
            assertEquals(sent, backend.requests.size)
        }

    @Test fun `an ordinary assessment answer still pending is graded once more on resume`() =
        vmTest {
            open(LessonKind.BranchAssessment, ASSESSMENT_DOC)
            val vm = vm()
            runCurrent()
            vm.continueLesson()
            answer(vm, "q1")
            val sent = backend.requests.size
            vm.onResume()
            runCurrent()
            assertEquals(sent + 1, backend.requests.size)
        }

    @Test fun `an ordinary lesson keeps its sections, its context and no hold`() =
        vmTest {
            val vm = vm()
            runCurrent()
            val r = ready(vm)
            assertFalse(r.paged)
            assertFalse(r.assessmentHeld)
            assertFalse(r.introSkipped)
            assertFalse(r.lateReopenNote)
            assertEquals(1, r.sections.numberedCount)
        }
}
