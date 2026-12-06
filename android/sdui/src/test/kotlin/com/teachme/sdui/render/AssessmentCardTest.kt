package com.teachme.sdui.render

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.LessonKind
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

private class MapStates(
    initial: Map<String, ExerciseState> = emptyMap(),
) : ExerciseStates {
    val map = mutableStateMapOf<String, ExerciseState>().apply { putAll(initial) }

    override fun get(blockId: String) = map[blockId] ?: ExerciseState()

    override fun update(
        blockId: String,
        transform: (ExerciseState) -> ExerciseState,
    ) {
        map[blockId] = transform(get(blockId))
    }

    override fun isLocked(blockId: String) = false
}

private object Quiet : SduiHost {
    val asked = mutableListOf<String>()

    override fun openTerm(key: String) = Unit

    override fun openSource(key: String) = Unit

    override fun openUrl(url: String) = Unit

    override fun askAgent(promptHint: String) {
        asked += promptHint
    }

    override fun openLesson(lessonId: String) = Unit

    override fun lessonLinkTarget(lessonId: String) = null

    override fun copyText(text: String) = Unit
}

/** Diagnostic card, held assessment cards and the integrated problem (assessment-lessons.md sections 3-5). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class AssessmentCardTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private fun block(purpose: OpenAnswerPurpose) =
        OpenAnswer("oa", question = "Che cosa succede ad a?", purpose = purpose)

    private fun show(
        purpose: OpenAnswerPurpose,
        state: ExerciseState,
        kind: LessonKind,
        held: Boolean = false,
        states: MapStates = MapStates(mapOf("oa" to state)),
    ): MapStates {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
                val env = SduiEnvironment(doc, Quiet, states, kind = kind, assessmentHeld = held)
                CompositionLocalProvider(LocalSdui provides env) { OpenAnswerBlock(block(purpose)) }
            }
        }
        rule.mainClock.advanceTimeBy(1_000)
        rule.waitForIdle()
        return states
    }

    private fun exists(text: String) =
        rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private val sentPending =
        ExerciseState(
            submitted = true,
            evaluating = true,
            texts = mapOf(ExerciseReducers.ANSWER_KEY to "Passa a b."),
        )

    @Test fun `a diagnostic card offers I do not know yet, other purposes do not`() {
        show(OpenAnswerPurpose.Diagnostic, ExerciseState(), LessonKind.Diagnostic)
        assertTrue(exists("Non lo so ancora"))
    }

    @Test fun `no I do not know yet outside the diagnostic purpose`() {
        show(OpenAnswerPurpose.Practice, ExerciseState(), LessonKind.Lesson)
        assertFalse(exists("Non lo so ancora"))
    }

    @Test fun `I do not know yet sends the fixed answer as a normal attempt`() {
        val states = show(OpenAnswerPurpose.Diagnostic, ExerciseState(), LessonKind.Diagnostic)
        rule.onNodeWithText("Non lo so ancora").performClick()
        rule.waitForIdle()
        val state = states.get("oa")
        assertTrue(state.submitted)
        assertEquals("Non lo so.", state.texts[ExerciseReducers.ANSWER_KEY])
        assertTrue(exists("Risposta salvata. La vedremo alla fine."))
    }

    private fun assertOnlySavedLine(state: ExerciseState) {
        show(OpenAnswerPurpose.Diagnostic, state, LessonKind.Diagnostic)
        assertTrue(exists("Risposta salvata. La vedremo alla fine."))
        assertFalse(exists("Valuta ora"))
        assertFalse(exists("Risposta registrata"))
        assertFalse(exists("Sto valutando"))
        assertFalse(exists("Sbagliato"))
        assertFalse(exists("Non lo so ancora"))
    }

    @Test fun `a diagnostic answer being sent shows only the saved line`() = assertOnlySavedLine(sentPending)

    @Test fun `a diagnostic answer saved pending shows only the saved line`() =
        assertOnlySavedLine(sentPending.copy(evaluating = false, serverPending = true))

    @Test fun `a diagnostic answer never shows a verdict, even a graded one`() =
        assertOnlySavedLine(sentPending.copy(evaluating = false, outcome = Outcome.Incorrect, feedback = "Sbagliato."))

    @Test fun `a held assessment card shows the saved line and no verdict`() {
        val graded = sentPending.copy(evaluating = false, outcome = Outcome.Correct, feedback = "Esatto, passa a b.")
        show(OpenAnswerPurpose.Assessment, graded, LessonKind.BranchAssessment, held = true)
        assertTrue(exists("Risposta salvata. Vedrai l'esito alla fine della verifica."))
        assertFalse(exists("Esatto, passa a b."))
        assertFalse(exists("Valuta ora"))
        assertFalse(exists("Ne parlo col Tutor"))
    }

    @Test fun `a released assessment card shows its verdict and never the Tutor button`() {
        val wrong = sentPending.copy(evaluating = false, outcome = Outcome.Incorrect, feedback = "Passa a b.")
        show(OpenAnswerPurpose.Assessment, wrong, LessonKind.BranchAssessment, held = false)
        assertTrue(exists("Passa a b."))
        assertFalse(exists("Risposta salvata"))
        assertFalse(exists("Ne parlo col Tutor"))
    }

    @Test fun `a released assessment answer still pending offers Valuta ora`() {
        show(
            OpenAnswerPurpose.Assessment,
            sentPending.copy(evaluating = false, serverPending = true),
            LessonKind.BranchAssessment,
        )
        assertTrue(exists("Risposta registrata"))
        assertTrue(exists("Valuta ora"))
    }

    @Test fun `the integrated problem has its own header and instruction`() {
        show(OpenAnswerPurpose.Integrated, ExerciseState(), LessonKind.FinalAssessment, held = true)
        assertTrue(exists("Problema"))
        assertTrue(exists("Risolvi il problema scrivendo i passaggi, non solo il risultato."))
        assertFalse(exists("Risposta aperta"))
    }

    @Test fun `an ordinary lesson keeps its open answer card`() {
        show(
            OpenAnswerPurpose.Practice,
            sentPending.copy(evaluating = false, outcome = Outcome.Incorrect, feedback = "Passa a b."),
            LessonKind.Lesson,
        )
        assertTrue(exists("Passa a b."))
        assertTrue(exists("Ne parlo col Tutor"))
        assertFalse(exists("Risposta salvata"))
    }
}
