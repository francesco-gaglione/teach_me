package com.teachme.feature.lesson

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.viewModelScope
import com.teachme.core.model.ApiResult
import com.teachme.core.model.InMemoryTopicTabInbox
import com.teachme.core.model.LessonStatus
import com.teachme.core.model.LessonView
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.LessonSavedState
import com.teachme.sdui.logic.PredictionLogic
import com.teachme.sdui.logic.SectionBuilder
import com.teachme.sdui.logic.SummaryBuilder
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
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Test

private const val PREDICTION_LESSON =
    """{"catalog_version":1,"title":"Ownership","objective":"Capire il move.","estimated_minutes":5,
        "glossary":[],"sources":[],"blocks":[
        {"id":"h1","type":"heading","level":1,"text":"Ownership"},
        {"id":"s1","type":"heading","level":2,"text":"Uno"},
        {"id":"pr","type":"prediction","prompt":"Cosa succede dopo `let b = a;`?"},
        {"id":"p1","type":"paragraph","text":"Molti si aspettano una copia."},
        {"id":"q1","type":"quiz_single","question":"?","options":[{"id":"a","text":"A","feedback":"f"},{"id":"b","text":"B","feedback":"f"}],"correct":"a"},
        {"id":"s2","type":"heading","level":2,"text":"Due"},
        {"id":"p2","type":"paragraph","text":"Secondo."}]}"""

/** The local-only prediction block in a lesson: hiding, gating, persistence, nothing sent (prediction.md). */
@OptIn(ExperimentalCoroutinesApi::class)
class PredictionLessonTest {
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

    private fun serve(status: LessonStatus = LessonStatus.InProgress) {
        backend.view = ApiResult.Success(LessonView(lesson(status = status), PREDICTION_LESSON, emptyList(), null))
    }

    private fun vm() =
        LessonViewModel(
            SavedStateHandle(mapOf("key" to "L1")),
            FakeSource(null),
            store,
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
        ).also { created += it }

    private fun ready(vm: LessonViewModel) = vm.state.value as LessonUiState.Ready

    /** The lesson opened on its first numbered section, where the prediction is. */
    private fun TestScope.opened(): LessonViewModel {
        serve()
        val vm = vm()
        runCurrent()
        vm.continueLesson()
        return vm
    }

    private fun itemIds(ready: LessonUiState.Ready) =
        buildLessonItems(
            ready.document,
            ready.sections,
            ready.saved.revealedCount,
            shown = { s -> ready.shownSections.first { it.index == s.index }.items },
        ).filterIsInstance<LessonItem.BlockItem>().map { it.block.id }

    @Test
    fun `the rest of the section is not composed and Continua is locked until the prediction is fixed`() =
        vmTest {
            val vm = opened()
            val ready = ready(vm)
            assertEquals("pr", ready.predictionPending?.id)
            val ids = itemIds(ready)
            assertTrue("pr" in ids)
            assertFalse("p1" in ids || "q1" in ids)
            assertFalse(ready.isUnlocked())
            vm.continueLesson()
            assertEquals(2, ready(vm).saved.revealedCount)
        }

    @Test
    fun `fixing the prediction reveals the rest in place and unlocks only the exercise lock`() =
        vmTest {
            val vm = opened()
            vm.updateExercise("pr") { PredictionLogic.setDraft(it, "  Una copia.  ") }
            vm.updateExercise("pr") { PredictionLogic.fix(it) }
            runCurrent()
            val ready = ready(vm)
            assertNull(ready.predictionPending)
            assertEquals("Una copia.", PredictionLogic.fixedText(ready.exercise("pr")))
            assertTrue(itemIds(ready).containsAll(listOf("pr", "p1", "q1")))
            // The required quiz still locks the bar: the prediction is not an exercise.
            assertFalse(ready.isUnlocked())
        }

    @Test
    fun `skipping reveals the rest too and keeps no text`() =
        vmTest {
            val vm = opened()
            vm.updateExercise("pr") { PredictionLogic.setDraft(it, "bozza") }
            vm.updateExercise("pr") { PredictionLogic.skip(it) }
            val ready = ready(vm)
            assertNull(ready.predictionPending)
            assertTrue("q1" in itemIds(ready))
            assertNull(PredictionLogic.fixedText(ready.exercise("pr")))
            assertNull(ready.exercise("pr").texts[PredictionLogic.TEXT_KEY])
        }

    @Test
    fun `nothing is sent to the backend or queued`() =
        vmTest {
            val vm = opened()
            vm.updateExercise("pr") { PredictionLogic.setDraft(it, "Una copia.") }
            vm.updateExercise("pr") { PredictionLogic.fix(it) }
            runCurrent()
            assertTrue(queue.pending("L1").isEmpty())
            assertTrue(backend.requests.isEmpty())
        }

    @Test
    fun `the draft, the fixed text and the skip survive a reopen`() =
        vmTest {
            val first = opened()
            first.updateExercise("pr") { PredictionLogic.setDraft(it, "Una bozza") }
            first.flushState()
            val second = vm()
            runCurrent()
            val reopened = ready(second)
            assertEquals("Una bozza", reopened.exercise("pr").texts[PredictionLogic.TEXT_KEY])
            assertEquals("pr", reopened.predictionPending?.id)

            first.updateExercise("pr") { PredictionLogic.fix(it) }
            first.flushState()
            val again = vm()
            runCurrent()
            assertEquals("Una bozza", PredictionLogic.fixedText(ready(again).exercise("pr")))
            assertNull(ready(again).predictionPending)
            assertTrue("p1" in itemIds(ready(again)))
        }

    @Test
    fun `a section the learner already passed is never hidden again`() =
        vmTest {
            val vm = opened()
            vm.updateExercise("pr") { PredictionLogic.skip(it) }
            vm.updateExercise("q1") { ExerciseReducers.selectSingle(it, "a") }
            vm.updateExercise("q1") { it.copy(attempts = 1, checked = true) }
            vm.continueLesson()
            // Even with the prediction state gone, the passed section keeps all of its blocks.
            vm.updateExercise("pr") {
                com.teachme.sdui.logic
                    .ExerciseState()
            }
            val ready = ready(vm)
            assertEquals(3, ready.saved.revealedCount)
            assertNull(ready.predictionPending)
            assertTrue(itemIds(ready).containsAll(listOf("pr", "p1", "q1", "p2")))
        }

    @Test
    fun `local state lost is not a lock when answers after the prediction already exist`() {
        val sections =
            SectionBuilder.build(
                com.teachme.sdui.model.LessonParser.let {
                    (it.parse(PREDICTION_LESSON) as com.teachme.sdui.model.ParseResult.Usable).document
                },
            )
        val section = sections.sections[1]
        val answered =
            LessonSavedState().withExercise(
                "q1",
                com.teachme.sdui.logic
                    .ExerciseState(attempts = 1),
            )
        assertNull(PredictionLogic.pending(section, true) { answered.exercise(it) })
        assertNotNull(PredictionLogic.pending(section, true) { LessonSavedState().exercise(it) })
    }

    @Test
    fun `a completed lesson hides nothing and has no lock`() =
        vmTest {
            serve(LessonStatus.Completed)
            val vm = vm()
            runCurrent()
            val ready = ready(vm)
            assertTrue(ready.readOnly)
            assertNull(ready.predictionPending)
            assertTrue(itemIds(ready).containsAll(listOf("pr", "p1", "q1", "p2")))
        }

    @Test
    fun `the recap keeps a fixed prediction and forgets a skipped one`() {
        val document =
            (
                com.teachme.sdui.model.LessonParser.parse(
                    PREDICTION_LESSON,
                ) as com.teachme.sdui.model.ParseResult.Usable
            ).document
        val sections = SectionBuilder.build(document)
        val fixed =
            PredictionLogic.fix(
                PredictionLogic.setDraft(
                    com.teachme.sdui.logic
                        .ExerciseState(),
                    "Una copia.",
                ),
            )
        assertEquals("Una copia.", SummaryBuilder.build(sections, { fixed }).prediction)
        val skipped =
            PredictionLogic.skip(
                com.teachme.sdui.logic
                    .ExerciseState(),
            )
        assertNull(SummaryBuilder.build(sections, { skipped }).prediction)
        assertNull(
            SummaryBuilder
                .build(sections, {
                    com.teachme.sdui.logic
                        .ExerciseState()
                })
                .prediction,
        )
    }

    @Test
    fun `a lesson without a prediction is listed exactly as before`() =
        vmTest {
            backend.view = ApiResult.Success(LessonView(lesson(), SMALL_LESSON, emptyList(), null))
            val vm = vm()
            runCurrent()
            vm.continueLesson()
            val ready = ready(vm)
            assertNull(ready.predictionPending)
            assertEquals(ready.sections.sections.take(2), ready.shownSections)
            assertEquals(
                buildLessonItems(ready.document, ready.sections, ready.saved.revealedCount),
                buildLessonItems(
                    ready.document,
                    ready.sections,
                    ready.saved.revealedCount,
                    shown = { s -> ready.shownSections.first { it.index == s.index }.items },
                ),
            )
        }

    @Test
    fun `the text is cut at 400 characters`() {
        val long = "x".repeat(450)
        val state =
            PredictionLogic.setDraft(
                com.teachme.sdui.logic
                    .ExerciseState(),
                long,
            )
        assertEquals(400, state.texts.getValue(PredictionLogic.TEXT_KEY).length)
        assertFalse(
            PredictionLogic.canFix(
                PredictionLogic.setDraft(
                    com.teachme.sdui.logic
                        .ExerciseState(),
                    "   ",
                ),
            ),
        )
    }
}
