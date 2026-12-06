package com.teachme.sdui.render

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.requestFocus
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

private class LoopStates(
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

private object LoopNoHost : SduiHost {
    override fun openTerm(key: String) = Unit

    override fun openSource(key: String) = Unit

    override fun openUrl(url: String) = Unit

    override fun askAgent(promptHint: String) = Unit

    override fun openLesson(lessonId: String) = Unit

    override fun lessonLinkTarget(lessonId: String) = null

    override fun copyText(text: String) = Unit
}

/** The accessibility and scroll hooks of the follow-up loop and of the question steps (open_answer.md S2.6, S2.8). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class LoopScrollUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val followUp = "Dopo il move, che cosa succede se la usi?"
    private val graded =
        ExerciseState(
            submitted = true,
            texts = mapOf(ExerciseReducers.ANSWER_KEY to "Perche e stata spostata."),
            outcome = Outcome.Partial,
            feedback = "Hai scritto che e stata spostata.",
            firstOutcome = Outcome.Partial,
            followUp = followUp,
        )
    private lateinit var states: LoopStates
    private val env get() = envHolder!!
    private var envHolder: SduiEnvironment? = null

    private fun show(
        block: OpenAnswer,
        state: ExerciseState,
        kind: LessonKind = LessonKind.Lesson,
        socratic: Boolean = true,
        readOnly: Boolean = false,
    ) {
        states = LoopStates(mapOf(block.id to state))
        rule.setContent {
            TeachTheme(darkTheme = false) {
                val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
                val e = SduiEnvironment(doc, LoopNoHost, states, socratic = socratic, kind = kind, readOnly = readOnly)
                envHolder = e
                CompositionLocalProvider(LocalSdui provides e) { OpenAnswerBlock(block) }
            }
        }
        rule.mainClock.advanceTimeBy(1_000)
        rule.waitForIdle()
    }

    private val liveRegion = SemanticsMatcher.keyIsDefined(SemanticsProperties.LiveRegion)

    private fun readAloud(matcher: SemanticsMatcher): String {
        val config = rule.onNode(matcher).fetchSemanticsNode().config
        val text = config.getOrNull(SemanticsProperties.Text).orEmpty().joinToString(" ") { it.text }
        val description = config.getOrNull(SemanticsProperties.ContentDescription).orEmpty().joinToString(" ")
        return "$text $description"
    }

    @Test fun `the panel that asks a follow-up reads the verdict, the feedback and the follow-up`() {
        show(OpenAnswer("oa", question = "Spiega."), graded)
        assertEquals(
            "Quasi. Hai scritto che e stata spostata. Rilancio: $followUp.",
            readAloud(liveRegion).trim(),
        )
    }

    @Test fun `the follow-up question is a heading and the field is labelled with it`() {
        show(OpenAnswer("oa", question = "Spiega."), graded)
        rule.onNode(SemanticsMatcher.keyIsDefined(SemanticsProperties.Heading)).assertExists()
        rule
            .onNodeWithContentDescription(
                "$followUp. Risposta al rilancio, modifica testo, 0 caratteri",
                substring = true,
            ).assertExists()
    }

    @Test fun `a grade awaited here that opens a follow-up asks the list to scroll to the panel, once`() {
        val block = OpenAnswer("oa", question = "Spiega.")
        val calls = mutableListOf<String>()
        show(
            block,
            ExerciseState(submitted = true, evaluating = true, texts = mapOf(ExerciseReducers.ANSWER_KEY to "x")),
        )
        env.anchors.onGraded = { calls += it }
        states.update("oa") { graded }
        rule.waitForIdle()
        assertEquals(listOf("oa"), calls)
        states.update("oa") { it.copy(feedback = "Altro testo.") }
        rule.waitForIdle()
        assertEquals("a later change of the same grade does not scroll again", 1, calls.size)
    }

    @Test fun `a late follow-up in a closed lesson never asks the list to scroll`() {
        val calls = mutableListOf<String>()
        show(
            OpenAnswer("oa", question = "Spiega."),
            ExerciseState(submitted = true, evaluating = true, texts = mapOf(ExerciseReducers.ANSWER_KEY to "x")),
            readOnly = true,
        )
        env.anchors.onGraded = { calls += it }
        states.update("oa") { graded }
        rule.waitForIdle()
        assertTrue(calls.isEmpty())
    }

    @Test fun `a block that opens already graded, a restore or a scroll back, never moves the list`() {
        val calls = mutableListOf<String>()
        states = LoopStates(mapOf("oa" to graded))
        rule.setContent {
            TeachTheme(darkTheme = false) {
                val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
                val e = SduiEnvironment(doc, LoopNoHost, states, socratic = true)
                e.anchors.onGraded = { calls += it }
                CompositionLocalProvider(
                    LocalSdui provides e,
                ) { OpenAnswerBlock(OpenAnswer("oa", question = "Spiega.")) }
            }
        }
        rule.waitForIdle()
        assertTrue(calls.isEmpty())
    }

    @Test fun `focusing the follow-up field asks the list to place the follow-up`() {
        show(OpenAnswer("oa", question = "Spiega."), graded)
        val calls = mutableListOf<Triple<String, Int, Boolean>>()
        env.anchors.onFieldFocused = { id, lines, fu -> calls += Triple(id, lines, fu) }
        rule.onNode(hasSetTextAction()).requestFocus()
        rule.waitForIdle()
        assertEquals(listOf(Triple("oa", 0, true)), calls)
    }

    @Test fun `a question step of an assessment keeps two lines of the question above the field`() {
        val calls = mutableListOf<Pair<Int, Boolean>>()
        show(
            OpenAnswer("q", question = "Domanda?", purpose = OpenAnswerPurpose.Assessment),
            ExerciseState(),
            LessonKind.FinalAssessment,
        )
        env.anchors.onFieldFocused = { _, lines, fu -> calls += lines to fu }
        rule.onNode(hasSetTextAction()).requestFocus()
        rule.waitForIdle()
        assertEquals(listOf(2 to false), calls)
    }

    @Test fun `the integrated problem of an assessment keeps no line of the question above its field`() {
        val calls = mutableListOf<Pair<Int, Boolean>>()
        show(
            OpenAnswer("p", question = "Problema?", purpose = OpenAnswerPurpose.Integrated),
            ExerciseState(),
            LessonKind.FinalAssessment,
        )
        env.anchors.onFieldFocused = { _, lines, fu -> calls += lines to fu }
        rule.onNode(hasSetTextAction()).requestFocus()
        rule.waitForIdle()
        assertEquals(listOf(0 to false), calls)
    }

    @Test fun `a standard lesson never asks the list to move for a first answer`() {
        show(OpenAnswer("q", question = "Domanda?"), ExerciseState(), LessonKind.Lesson)
        var called = false
        env.anchors.onFieldFocused = { _, _, _ -> called = true }
        rule.onNode(hasSetTextAction()).requestFocus()
        rule.waitForIdle()
        assertFalse(called)
    }

    @Test fun `the saved line of a held card is a polite live region that says nothing about right or wrong`() {
        show(
            OpenAnswer("q", question = "Domanda?", purpose = OpenAnswerPurpose.Diagnostic),
            ExerciseState(submitted = true, texts = mapOf(ExerciseReducers.ANSWER_KEY to "x")),
            LessonKind.Diagnostic,
        )
        val read = readAloud(liveRegion)
        assertTrue(read, read.contains("Risposta salvata"))
        assertFalse(read, read.contains("Corretto") || read.contains("Non proprio"))
    }
}
