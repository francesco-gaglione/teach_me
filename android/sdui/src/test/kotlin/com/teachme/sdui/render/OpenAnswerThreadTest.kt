package com.teachme.sdui.render

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import com.teachme.core.designsystem.TeachTheme
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.OpenTurn
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.model.OpenAnswer
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

private class LiveStates(
    initial: Map<String, ExerciseState>,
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

private class RecordingHost : SduiHost {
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

/** The follow-up loop of a socratic open_answer, drawn (open_answer.md section S2), on a tablet in landscape. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class OpenAnswerThreadTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val block = OpenAnswer("oa", question = "Spiega perche la variabile non e piu valida.")
    private val host = RecordingHost()
    private lateinit var states: LiveStates

    private fun show(
        state: ExerciseState,
        socratic: Boolean = true,
        readOnly: Boolean = false,
    ) {
        states = LiveStates(mapOf("oa" to state))
        rule.setContent {
            TeachTheme(darkTheme = false) {
                val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
                val env = SduiEnvironment(doc, host, states, readOnly = readOnly, socratic = socratic)
                CompositionLocalProvider(LocalSdui provides env) { OpenAnswerBlock(block) }
            }
        }
        rule.mainClock.advanceTimeBy(1_000)
        rule.waitForIdle()
    }

    // The panel that asks a follow-up is read as one description (open_answer.md S2.8), so its words are there, not in a Text.
    private fun exists(text: String) =
        rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() ||
            rule.onAllNodesWithContentDescription(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private val firstWrong =
        ExerciseState(
            submitted = true,
            texts = mapOf(ExerciseReducers.ANSWER_KEY to "Perche e stata spostata."),
            outcome = Outcome.Partial,
            feedback = "Hai scritto che e stata spostata.",
            firstOutcome = Outcome.Partial,
            followUp = "Dopo il move, che cosa succede se la usi?",
        )

    @Test fun `a follow-up shows its question and an empty field with Invia disabled and no counter of turns`() {
        show(firstWrong)
        assertTrue(exists("Rilancio"))
        assertTrue(exists("Dopo il move, che cosa succede se la usi?"))
        assertTrue(exists("Hai scritto che e stata spostata."))
        rule.onNodeWithText("Invia").assertIsNotEnabled()
        assertTrue("the original question stays on top", exists("Spiega perche la variabile"))
        // The loop's number is never shown, and the Tutor button waits for the end of the loop.
        assertTrue(!exists(" di 3") && !exists("1/3") && !exists("tentativ"))
        assertTrue(!exists("Ne parlo col Tutor"))
    }

    @Test fun `typing the answer and sending it makes attempt two with the first turn collapsed`() {
        show(firstWrong)
        rule.onNode(hasSetTextAction()).performTextInput("Non si puo usare.")
        rule.onNodeWithText("Invia").assertIsEnabled().performClick()
        rule.waitForIdle()
        val s = states.get("oa")
        assertEquals(2, s.openAttempt)
        assertTrue(s.evaluating)
        assertEquals("Non si puo usare.", s.texts[ExerciseReducers.ANSWER_KEY])
        assertTrue(exists("Sto valutando la tua risposta"))
        assertTrue(exists("Risposta precedente · Quasi"))
        // The old feedback is one tap away, not shown.
        assertTrue(!exists("Hai scritto che e stata spostata."))
        rule.onNodeWithContentDescription("Risposta precedente, Quasi. Chiusa, tocca per aprire.").performClick()
        rule.waitForIdle()
        assertTrue(exists("Hai scritto che e stata spostata."))
    }

    @Test fun `the explanation of the fourth error has its own title, no verdict word and the Tutor button`() {
        show(
            ExerciseState(
                submitted = true,
                texts = mapOf(ExerciseReducers.ANSWER_KEY to "Ultima."),
                outcome = Outcome.Incorrect,
                feedback = "Ecco l'idea completa.",
                firstOutcome = Outcome.Partial,
                openAttempt = 4,
                explained = true,
                turns = (1..3).map { OpenTurn(it, "r$it", Outcome.Partial, "f$it") },
            ),
        )
        assertTrue(exists("Ecco come funziona"))
        assertTrue(exists("Ecco l'idea completa."))
        assertTrue(!exists("Non proprio"))
        assertTrue("no fifth attempt", rule.onAllNodesWithText("Invia").fetchSemanticsNodes().isEmpty())
        assertTrue(rule.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isEmpty())
        rule.onNodeWithText("Ne parlo col Tutor").performClick()
        assertEquals(1, host.asked.size)
        assertEquals(3, rule.onAllNodesWithText("Risposta precedente · Quasi").fetchSemanticsNodes().size)
    }

    @Test fun `a correct answer after a follow-up says so and offers no field and no Tutor`() {
        show(
            ExerciseState(
                submitted = true,
                texts = mapOf(ExerciseReducers.ANSWER_KEY to "Giusta."),
                outcome = Outcome.Correct,
                feedback = "Esatto.",
                firstOutcome = Outcome.Partial,
                openAttempt = 2,
                turns = listOf(OpenTurn(1, "r1", Outcome.Partial, "f1")),
            ),
        )
        assertTrue(exists("Corretto"))
        assertTrue(exists("La risposta è arrivata dopo un rilancio."))
        assertTrue(!exists("Ne parlo col Tutor"))
        assertTrue(rule.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isEmpty())
    }

    @Test fun `a registered follow-up answer keeps the history and offers Valuta ora`() {
        show(
            ExerciseState(
                submitted = true,
                texts = mapOf(ExerciseReducers.ANSWER_KEY to "Seconda."),
                serverPending = true,
                firstOutcome = Outcome.Partial,
                openAttempt = 2,
                turns = listOf(OpenTurn(1, "r1", Outcome.Partial, "f1")),
            ),
        )
        assertTrue(exists("Risposta registrata"))
        assertTrue(exists("Valuta ora"))
        assertTrue(exists("Risposta precedente · Quasi"))
        assertTrue(!exists("Ne parlo col Tutor"))
    }

    @Test fun `in a closed lesson the open follow-up is plain text with no field`() {
        show(firstWrong, readOnly = true)
        assertTrue(exists("Dopo il move, che cosa succede se la usi?"))
        assertTrue(exists("Questa lezione è chiusa"))
        assertTrue(rule.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isEmpty())
        assertTrue(rule.onAllNodesWithText("Invia").fetchSemanticsNodes().isEmpty())
    }

    @Test fun `a wrong verdict with no follow-up is drawn as registered, never without a way forward`() {
        show(firstWrong.copy(followUp = null))
        assertTrue(exists("Risposta registrata"))
        assertTrue(exists("Valuta ora"))
        assertTrue(!exists("Ne parlo col Tutor"))
    }

    @Test fun `a standard lesson draws a grade with a follow-up exactly as before`() {
        show(firstWrong.copy(explained = true), socratic = false)
        assertTrue(!exists("Rilancio"))
        assertTrue(!exists("Ecco come funziona"))
        assertTrue(!exists("Risposta precedente"))
        assertTrue(exists("Quasi"))
        assertTrue(exists("Ne parlo col Tutor"))
        assertTrue(exists("La tua risposta"))
    }

    @Test fun `the first attempt of a socratic lesson looks like any open answer`() {
        show(ExerciseState())
        assertTrue(exists("Rispondi con parole tue."))
        assertTrue(!exists("Rilancio"))
        rule.onNodeWithText("Invia").assertIsNotEnabled()
    }
}
