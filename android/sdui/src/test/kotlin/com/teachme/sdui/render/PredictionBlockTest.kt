package com.teachme.sdui.render

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import com.teachme.core.designsystem.TeachTheme
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.PredictionLogic
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.model.Prediction
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

private class PredictionStates(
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

private object QuietHost : SduiHost {
    override fun openTerm(key: String) = Unit

    override fun openSource(key: String) = Unit

    override fun openUrl(url: String) = Unit

    override fun askAgent(promptHint: String) = Unit

    override fun openLesson(lessonId: String) = Unit

    override fun lessonLinkTarget(lessonId: String) = null

    override fun copyText(text: String) = Unit
}

/** The prediction block (prediction.md), on a tablet in landscape. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class PredictionBlockTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val block = Prediction("pr", prompt = "Cosa succede dopo la copia?")
    private lateinit var states: PredictionStates

    private fun show(
        state: ExerciseState = ExerciseState(),
        readOnly: Boolean = false,
    ) {
        states = PredictionStates(mapOf("pr" to state))
        rule.setContent {
            TeachTheme(darkTheme = false) {
                val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
                val env = SduiEnvironment(doc, QuietHost, states, readOnly = readOnly)
                CompositionLocalProvider(LocalSdui provides env) { PredictionBlock(block) }
            }
        }
        rule.mainClock.advanceTimeBy(1_000)
        rule.waitForIdle()
    }

    private fun exists(text: String) =
        rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    private val stored get() = states.get("pr")

    @Test fun `the idle card has the label, the prompt, the hint and a disabled fix button with its reason`() {
        show()
        assertTrue(exists("Un'idea tua, prima della lezione"))
        assertTrue(exists("Non è un test"))
        assertFalse(exists("Prima di spiegarti"))
        assertTrue(exists("Cosa succede dopo la copia?"))
        assertTrue(exists("Non è valutata e non cambia i tuoi livelli: serve a te, per confrontare dopo."))
        assertFalse(exists("Dopo ne parliamo"))
        assertTrue(exists("Scrivi cosa ti aspetti, o scegli «Non ne ho idea»."))
        rule.onNodeWithText("Fissa la previsione").assertIsNotEnabled()
        rule.onNodeWithText("Non ne ho idea").assertIsEnabled()
        assertTrue(exists("0 / 400"))
        // Not an exercise: no exercise header, no chip.
        assertFalse(exists("Risposta aperta"))
        assertFalse(exists("Facoltativo"))
    }

    @Test fun `the label and the not-a-test pill are one heading read together`() {
        show()
        val heading =
            rule.onNode(
                androidx.compose.ui.test
                    .hasText("Un'idea tua, prima della lezione") and
                    androidx.compose.ui.test
                        .hasText("Non è un test"),
                useUnmergedTree = false,
            )
        heading.assertExists()
        assertTrue(
            heading.fetchSemanticsNode().config.contains(androidx.compose.ui.semantics.SemanticsProperties.Heading),
        )
    }

    @Test fun `the hint is gone once the prediction is fixed, the label and the pill stay`() {
        show(ExerciseState(texts = mapOf(PredictionLogic.TEXT_KEY to "x"), predictionFixed = true))
        assertTrue(exists("Un'idea tua, prima della lezione"))
        assertTrue(exists("Non è un test"))
        assertFalse(exists("Non è valutata"))
    }

    @Test fun `typing saves the draft and enables the button, fixing shows the quiet line and the text`() {
        show()
        rule.onNode(hasSetTextAction()).performTextInput("Una copia")
        rule.waitForIdle()
        assertEquals("Una copia", stored.texts[PredictionLogic.TEXT_KEY])
        rule.onNodeWithText("Fissa la previsione").assertIsEnabled()
        rule.onNodeWithText("Fissa la previsione").performClick()
        rule.waitForIdle()
        assertTrue(stored.predictionFixed)
        assertTrue(exists("Previsione fissata."))
        assertFalse(exists("Fissa la previsione"))
        assertFalse(exists("Non ne ho idea"))
        assertTrue(exists("Una copia"))
        // No verdict, no feedback, no Tutor button.
        assertFalse(exists("Ne parlo col Tutor"))
        assertFalse(exists("Corretto"))
    }

    @Test fun `the text cannot pass 400 characters and says so`() {
        show()
        rule.onNode(hasSetTextAction()).performTextInput("x".repeat(450))
        rule.waitForIdle()
        assertEquals(400, stored.texts.getValue(PredictionLogic.TEXT_KEY).length)
        assertTrue(exists("Limite raggiunto"))
        assertTrue(exists("400 / 400"))
    }

    @Test fun `skipping leaves one line and no field`() {
        show(ExerciseState(texts = mapOf(PredictionLogic.TEXT_KEY to "bozza")))
        rule.onNodeWithText("Non ne ho idea").performClick()
        rule.waitForIdle()
        assertTrue(stored.predictionSkipped)
        assertNull(stored.texts[PredictionLogic.TEXT_KEY])
        assertTrue(exists("Va bene: partiamo da zero."))
        assertTrue(rule.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isEmpty())
        assertFalse(exists("Fissa la previsione"))
    }

    @Test fun `a restored fixed prediction is shown fixed, with no controls`() {
        show(ExerciseState(predictionFixed = true, texts = mapOf(PredictionLogic.TEXT_KEY to "Una copia")))
        assertTrue(exists("Previsione fissata."))
        assertTrue(exists("Una copia"))
        assertFalse(exists("Fissa la previsione"))
    }

    @Test fun `in a closed lesson without a local prediction there is only the prompt`() {
        show(readOnly = true)
        assertTrue(exists("Cosa succede dopo la copia?"))
        assertTrue(rule.onAllNodes(hasSetTextAction()).fetchSemanticsNodes().isEmpty())
        assertFalse(exists("Fissa la previsione"))
        assertFalse(exists("Non ne ho idea"))
    }
}
