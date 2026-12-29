package com.teachme.sdui.render

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasStateDescription
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.DictationSelection
import com.teachme.core.model.DictationState
import com.teachme.core.ui.LocalDictation
import com.teachme.core.ui.LocalDictationRefusal
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.model.OpenAnswer
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

private class DictationStates : ExerciseStates {
    val map = mutableStateMapOf<String, ExerciseState>()

    override fun get(blockId: String) = map[blockId] ?: ExerciseState()

    override fun update(
        blockId: String,
        transform: (ExerciseState) -> ExerciseState,
    ) {
        map[blockId] = transform(get(blockId))
    }

    override fun isLocked(blockId: String) = false
}

private object NoHost : SduiHost {
    override fun openTerm(key: String) = Unit

    override fun openSource(key: String) = Unit

    override fun openUrl(url: String) = Unit

    override fun askAgent(promptHint: String) = Unit

    override fun openLesson(lessonId: String) = Unit

    override fun lessonLinkTarget(lessonId: String) = null

    override fun copyText(text: String) = Unit
}

/** The microphone of the open answer field, and of its follow-up turns (dictation.md sections 1 and 2). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class OpenAnswerDictationTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val block = OpenAnswer("oa", question = "Spiega il borrow.", maxChars = 40)
    private val states = DictationStates()

    private fun show(
        host: FakeDictationHost?,
        initial: ExerciseState = ExerciseState(),
        onRefusal: () -> Unit = {},
    ) {
        states.map["oa"] = initial
        rule.setContent {
            TeachTheme(darkTheme = false) {
                val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
                val env = SduiEnvironment(doc, NoHost, states, socratic = true)
                CompositionLocalProvider(
                    LocalDictation provides host,
                    LocalDictationRefusal provides onRefusal,
                    LocalSdui provides env,
                ) { OpenAnswerBlock(block) }
            }
        }
        rule.waitForIdle()
    }

    private fun mics() = rule.onAllNodesWithContentDescription("Detta con la voce").fetchSemanticsNodes().size

    private val answer get() = states.get("oa").texts[ExerciseReducers.ANSWER_KEY].orEmpty()

    @Test fun `the microphone is hidden when dictation is unavailable or there is no host`() {
        show(FakeDictationHost(available = false))
        assertEquals(0, mics())
    }

    @Test fun `the microphone is shown when dictation is available`() {
        show(FakeDictationHost())
        assertEquals(1, mics())
    }

    @Test fun `during a call the microphone is disabled and a tap says why`() {
        val host = FakeDictationHost().apply { callActive = true }
        var refusals = 0
        show(host, onRefusal = { refusals++ })
        val mic = rule.onNodeWithContentDescription("Detta con la voce")
        mic.assertIsNotEnabled()
        mic.assert(hasStateDescription("Non disponibile durante la chiamata"))
        mic.performClick()
        assertEquals(1, refusals)
        assertEquals(null, host.startedField)
        rule.runOnIdle { host.callActive = false }
        mic.assertIsEnabled()
    }

    @Test fun `Invia is disabled while recording and transcribing`() {
        val host = FakeDictationHost()
        show(host)
        rule.onNodeWithText("Invia").assertIsNotEnabled() // empty answer
        rule
            .onNode(
                androidx.compose.ui.test
                    .hasSetTextAction(),
            ).performTextInput("Una risposta")
        rule.onNodeWithText("Invia").assertIsEnabled()
        rule.onNodeWithContentDescription("Detta con la voce").performClick()
        val id = host.startedField!!
        rule.runOnIdle { host.state = DictationState.Recording(id, 2_000, 0.3f, false, null) }
        rule.waitForIdle()
        rule.onNodeWithText("Invia").assertIsNotEnabled()
        rule.onNodeWithContentDescription("Registrazione in corso", substring = true).assertExists()
        rule.runOnIdle { host.state = DictationState.Transcribing(id, false) }
        rule.waitForIdle()
        rule.onNodeWithText("Invia").assertIsNotEnabled()
        rule.onNodeWithText("Sto trascrivendo…").assertExists()
    }

    @Test fun `the transcript is inserted, cut at the limit, and the info line says so`() {
        val host = FakeDictationHost()
        show(host)
        rule
            .onNode(
                androidx.compose.ui.test
                    .hasSetTextAction(),
            ).performTextInput("Il borrow presta")
        rule.onNodeWithContentDescription("Detta con la voce").performClick()
        val id = host.startedField!!
        val dictated = "un valore senza spostarlo e senza copiarlo mai"
        rule.runOnIdle { host.state = DictationState.Inserted(id, dictated, DictationSelection(16, 16), false) }
        rule.waitForIdle()
        assertEquals("Il borrow presta un valore senza", answer)
        rule.onNodeWithText("Ho inserito solo la parte che entra nel limite.").assertExists()
        assertEquals(1, host.acknowledged)
    }

    @Test fun `a follow-up turn gets the microphone too`() {
        val host = FakeDictationHost()
        show(
            host,
            ExerciseState(
                submitted = true,
                texts = mapOf(ExerciseReducers.ANSWER_KEY to "Perche e stata spostata."),
                outcome = com.teachme.sdui.logic.Outcome.Partial,
                feedback = "Hai scritto che e stata spostata.",
                firstOutcome = com.teachme.sdui.logic.Outcome.Partial,
                followUp = "Dopo il move, che cosa succede?",
            ),
        )
        assertEquals(1, mics())
    }
}
