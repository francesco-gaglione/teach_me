package com.teachme.sdui.render

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.teachme.core.designsystem.TeachTheme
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

private class SurpriseStates(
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

private class AskingHost : SduiHost {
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

/** The surprise check and the strict verdicts of a socratic lesson (open_answer.md sections S3 and S4). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class SurpriseCheckTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val host = AskingHost()

    private fun block(purpose: OpenAnswerPurpose) =
        OpenAnswer("oa", question = "Che cosa succede ad a?", purpose = purpose)

    private fun show(
        purpose: OpenAnswerPurpose,
        state: ExerciseState,
        socratic: Boolean = true,
    ) {
        val states = SurpriseStates(mapOf("oa" to state))
        rule.setContent {
            TeachTheme(darkTheme = false) {
                val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
                val env = SduiEnvironment(doc, host, states, socratic = socratic)
                CompositionLocalProvider(LocalSdui provides env) { OpenAnswerBlock(block(purpose)) }
            }
        }
        rule.mainClock.advanceTimeBy(1_000)
        rule.waitForIdle()
    }

    private fun exists(text: String) =
        rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private fun graded(
        outcome: Outcome,
        followUp: String? = null,
    ) = ExerciseState(
        submitted = true,
        texts = mapOf(ExerciseReducers.ANSWER_KEY to "Passa a b."),
        outcome = outcome,
        feedback = "Il feedback del Grader.",
        firstOutcome = outcome,
        followUp = followUp,
    )

    private val disclosure = "Questa era una domanda a sorpresa su qualcosa che avevi già visto."
    private val strict = "In questa domanda «quasi» conta come da rivedere."

    private fun texts(): List<String> =
        rule
            .onAllNodesWithText("", substring = true)
            .fetchSemanticsNodes()
            .flatMap { node ->
                node.config
                    .getOrNull(SemanticsProperties.Text)
                    .orEmpty()
                    .map { it.text }
            }.sorted()

    @Test fun `before the answer a surprise check draws exactly the nodes of a practice question`() {
        var purpose by mutableStateOf(OpenAnswerPurpose.Practice)
        val states = SurpriseStates(mapOf("oa" to ExerciseState()))
        rule.setContent {
            TeachTheme(darkTheme = false) {
                val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
                val env = SduiEnvironment(doc, host, states, socratic = true)
                CompositionLocalProvider(LocalSdui provides env) { OpenAnswerBlock(block(purpose)) }
            }
        }
        rule.waitForIdle()
        val practice = texts()
        assertTrue("Risposta aperta" in practice)
        purpose = OpenAnswerPurpose.SurpriseCheck
        rule.waitForIdle()
        assertEquals(practice, texts())
        assertFalse(exists(disclosure))
    }

    @Test fun `a right answer gets the neutral line and no Tutor button`() {
        show(OpenAnswerPurpose.SurpriseCheck, graded(Outcome.Correct))
        assertTrue(exists("Corretto"))
        assertTrue(exists(disclosure))
        assertFalse(exists(strict))
        assertFalse(exists("Ne parlo col Tutor"))
    }

    @Test fun `a partial answer says Quasi, the fixed line follows the neutral one and the Tutor is offered`() {
        show(OpenAnswerPurpose.SurpriseCheck, graded(Outcome.Partial))
        assertTrue(exists("Quasi"))
        assertTrue(exists(disclosure))
        assertTrue(exists(strict))
        val top = { text: String ->
            rule
                .onNodeWithText(text, substring = true)
                .fetchSemanticsNode()
                .boundsInRoot.top
        }
        assertTrue("the fixed line follows the neutral one", top(strict) > top(disclosure))
        rule.onNodeWithText("Ne parlo col Tutor").performClick()
        assertEquals(1, host.asked.size)
    }

    @Test fun `a wrong answer gets the neutral line, the Tutor and no fixed line`() {
        show(OpenAnswerPurpose.SurpriseCheck, graded(Outcome.Incorrect))
        assertTrue(exists("Non proprio"))
        assertTrue(exists(disclosure))
        assertFalse(exists(strict))
        assertTrue(exists("Ne parlo col Tutor"))
    }

    @Test fun `a follow-up on a surprise check is ignored, no thread and the Tutor is offered`() {
        show(OpenAnswerPurpose.SurpriseCheck, graded(Outcome.Incorrect, followUp = "Un rilancio?"))
        assertFalse(exists("Un rilancio?"))
        assertFalse(exists("Rilancio"))
        assertTrue(exists("Ne parlo col Tutor"))
    }

    @Test fun `an assessment partial gets the fixed line under the panel and no neutral line`() {
        show(OpenAnswerPurpose.Assessment, graded(Outcome.Partial))
        assertTrue(exists("Quasi"))
        assertTrue(exists(strict))
        assertFalse(exists(disclosure))
    }

    @Test fun `an integrated partial says the steps are all needed`() {
        show(OpenAnswerPurpose.Integrated, graded(Outcome.Partial))
        assertTrue(exists("Nel problema servono tutti i passaggi: «quasi» conta come da riprovare."))
        assertFalse(exists(strict))
    }

    @Test fun `a standard lesson gets the strict line by purpose but no neutral line`() {
        show(OpenAnswerPurpose.SurpriseCheck, graded(Outcome.Partial), socratic = false)
        assertTrue(exists("Quasi"))
        assertFalse(exists(disclosure))
        assertTrue(exists(strict))
    }

    @Test fun `an assessment partial of a standard lesson gets the fixed line`() {
        show(OpenAnswerPurpose.Assessment, graded(Outcome.Partial), socratic = false)
        assertTrue(exists("Quasi"))
        assertTrue(exists(strict))
        assertFalse(exists(disclosure))
    }

    @Test fun `an integrated partial of a standard lesson gets its own line`() {
        show(OpenAnswerPurpose.Integrated, graded(Outcome.Partial), socratic = false)
        assertTrue(exists("Nel problema servono tutti i passaggi: «quasi» conta come da riprovare."))
        assertFalse(exists(strict))
    }

    @Test fun `a standard practice answer is untouched`() {
        show(OpenAnswerPurpose.Practice, graded(Outcome.Partial), socratic = false)
        assertTrue(exists("Quasi"))
        assertFalse(exists(strict))
        assertFalse(exists(disclosure))
    }

    @Test fun `practice has no extra lines`() {
        show(
            OpenAnswerPurpose.Practice,
            graded(Outcome.Partial, followUp = null).copy(openAttempt = 4, explained = true),
        )
        assertFalse(exists(disclosure))
        assertFalse(exists(strict))
    }
}
