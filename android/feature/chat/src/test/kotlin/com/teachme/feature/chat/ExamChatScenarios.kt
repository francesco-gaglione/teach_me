package com.teachme.feature.chat

import androidx.activity.ComponentActivity
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.height
import com.teachme.core.model.AssessmentKind
import com.teachme.core.model.JobStatus
import com.teachme.core.model.TutorSession
import com.teachme.core.model.TutorSessionMode
import com.teachme.core.model.TutorSessionStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test

/**
 * The UI scenarios of chat.md section 14. The tablet and the phone classes only differ in their Robolectric qualifiers,
 * so the same behaviour is checked on both window sizes.
 */
abstract class ExamChatScenarios {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()
    internal val h = ExamChatHarness(rule)

    /** The button of the strip: its description is "Abbandona la diagnosi/verifica" (the label alone is not a node). */
    private fun abandonButton(any: Boolean = false) =
        rule.onNode(
            androidx.compose.ui.test
                .hasContentDescription("Abbandona la diagnosi") or
                androidx.compose.ui.test
                    .hasContentDescription("Abbandona la verifica"),
        )

    private fun hasText(
        text: String,
        substring: Boolean = false,
    ) = rule.onNodeWithText(text, substring = substring)

    @Test
    fun `the indicator shows for an open diagnosis or assessment`() {
        h.show(readyState(diagnostic()))
        hasText("Diagnosi in corso").assertIsDisplayed()
        abandonButton().assertIsDisplayed()
        h.update(readyState(finalCheck()))
        hasText("Verifica finale in corso").assertIsDisplayed()
        h.update(readyState(session("s3", TutorSessionMode.Assessment, kind = AssessmentKind.Branch)))
        hasText("Verifica del ramo in corso").assertIsDisplayed()
    }

    @Test
    fun `nothing is drawn for surprise, free, interview, ended sessions or no session`() {
        h.show(readyState(null))
        val silent =
            listOf<TutorSession?>(
                null,
                session(mode = TutorSessionMode.Surprise),
                session(mode = TutorSessionMode.Free),
                session(mode = TutorSessionMode.Interview),
                session(status = TutorSessionStatus.Finished),
                session(status = TutorSessionStatus.Abandoned),
            )
        for (s in silent) {
            h.update(readyState(s))
            abandonButton(any = true).assertDoesNotExist()
            hasText("Diagnosi in corso").assertDoesNotExist()
            hasText("Quando vuoi, cominciamo").assertDoesNotExist()
        }
        // The chat is the plain one: its empty state is there, with the normal placeholder.
        hasText(h.string(R.string.chat_composer_hint)).assertIsDisplayed()
    }

    @Test
    fun `the strip sits on one row, with the chip before the button, and the button is at least 48 dp`() {
        h.show(readyState(diagnostic()))
        val chip = hasText("Diagnosi in corso").getBoundsInRoot()
        val button = rule.onNodeWithContentDescription("Abbandona la diagnosi").getBoundsInRoot()
        assertTrue(chip.left < button.left)
        assertTrue(button.height.value >= 48f)
    }

    @Test
    fun `at a large font the chip goes above the button`() {
        h.show(readyState(diagnostic()), fontScale = 2f)
        val chip = hasText("Diagnosi in corso").getBoundsInRoot()
        val button = rule.onNodeWithContentDescription("Abbandona la diagnosi").getBoundsInRoot()
        assertTrue(chip.bottom <= button.top)
    }

    @Test
    fun `the abandon dialog asks with the copy of the diagnosis, and keeping it closes the dialog`() {
        h.show(readyState(diagnostic()))
        abandonButton().performClick()
        hasText("Abbandonare la diagnosi?").assertIsDisplayed()
        hasText("Le risposte già date restano registrate. La diagnosi però non viene applicata", substring = true)
            .assertIsDisplayed()
        hasText("Continua la diagnosi").performClick()
        hasText("Abbandonare la diagnosi?").assertDoesNotExist()
        assertEquals(0, h.confirmed)
        hasText("Diagnosi in corso").assertIsDisplayed()
    }

    @Test
    fun `the abandon dialog of an assessment has its own copy, and confirming asks the owner once`() {
        h.show(readyState(finalCheck()))
        abandonButton().performClick()
        hasText("Abbandonare la verifica?").assertIsDisplayed()
        hasText("La verifica però non risulta superata", substring = true).assertIsDisplayed()
        hasText("Continua la verifica").assertIsDisplayed()
        hasText("Abbandona la verifica").performClick()
        assertEquals(1, h.confirmed)
    }

    @Test
    fun `while abandoning the button and the dialog show the loading label, and a failure keeps the dialog open`() {
        h.show(readyState(finalCheck()))
        abandonButton().performClick()
        h.update(readyState(finalCheck(), abandoning = true))
        // The dialog's confirm reads "Abbandono…" and the safe action is disabled while the request is in flight.
        assertEquals(1, rule.onAllNodesWithTextCount("Abbandono…"))
        hasText("Continua la verifica").assertIsNotEnabled()
        rule.runOnIdle { h.ui = h.ui.copy(dialogError = true) }
        h.update(readyState(finalCheck()))
        hasText("Non sono riuscito ad abbandonare.").assertIsDisplayed()
        hasText("Controlla la connessione e riprova.").assertIsDisplayed()
        hasText("Abbandonare la verifica?").assertIsDisplayed()
    }

    @Test
    fun `a preparing assessment shows its panel, a read-only composer and the reason`() {
        h.show(readyState(finalCheck(TutorSessionStatus.Preparing), prepJob(JobStatus.Running)))
        // The chip and the panel both say it.
        assertEquals(2, rule.onAllNodesWithTextCount("Preparo la verifica finale"))
        hasText("Ci vuole un momento. Potrai scrivere appena è pronta.").assertIsDisplayed()
        hasText("La verifica si sta preparando. Potrai scrivere appena è pronta.").assertIsDisplayed()
        rule
            .onNodeWithContentDescription(h.string(R.string.chat_composer_label))
            .assert(SemanticsMatcher.keyNotDefined(SemanticsActions.SetText))
        // A disabled Send reads the reason instead of "Invia".
        rule.onNodeWithContentDescription("La verifica si sta preparando", substring = true).assertIsNotEnabled()
        abandonButton().assertIsDisplayed()
    }

    @Test
    fun `a failed preparation offers Riprova, and retry in flight shows Riprovo`() {
        h.show(readyState(finalCheck(TutorSessionStatus.Preparing), failedPreparation()))
        hasText("Preparazione non riuscita").assertIsDisplayed()
        hasText("Riprova").performClick()
        assertEquals(1, h.retried)
        h.update(readyState(finalCheck(TutorSessionStatus.Preparing), failedPreparation(), retrying = true))
        hasText("Riprovo…").assertIsDisplayed()
        hasText("Preparazione non riuscita").assertIsDisplayed()
    }

    @Test
    fun `a failed preparation caused by the key shows the key notice instead of the danger panel`() {
        h.show(readyState(finalCheck(TutorSessionStatus.Preparing), failedPreparation("llm_key_missing")))
        hasText("Manca la tua chiave LLM").assertIsDisplayed()
        hasText("Preparazione non riuscita").assertDoesNotExist()
        hasText("La verifica si sta preparando. Potrai scrivere appena è pronta.").assertIsDisplayed()
    }

    @Test
    fun `an active exam with no message yet invites the person to write first, with no suggestions`() {
        h.show(readyState(diagnostic()))
        hasText("Quando vuoi, cominciamo").assertIsDisplayed()
        hasText("Scrivi un messaggio, anche solo «Sono pronto»: il Tutor farà la prima domanda dopo il tuo.")
            .assertIsDisplayed()
        hasText("Scrivi per cominciare…").assertIsDisplayed()
        hasText("Rispondi con parole tue.", substring = true).assertDoesNotExist()
    }

    @Test
    fun `the hint of an assessment adds the words request and goes away at the first message of the session`() {
        h.show(readyState(finalCheck()))
        hasText("Rispondi con parole tue.", substring = true).assertIsDisplayed()
        h.update(readyState(finalCheck(), messages = listOf(ownMessage("s2"))))
        hasText("Quando vuoi, cominciamo").assertDoesNotExist()
        hasText("Verifica finale in corso").assertIsDisplayed()
        hasText(h.string(R.string.chat_composer_hint)).assertIsDisplayed()
    }

    private fun androidx.compose.ui.test.junit4.AndroidComposeTestRule<*, ComponentActivity>.onAllNodesWithTextCount(
        text: String,
    ): Int = onAllNodesWithText(text).fetchSemanticsNodes().size
}
