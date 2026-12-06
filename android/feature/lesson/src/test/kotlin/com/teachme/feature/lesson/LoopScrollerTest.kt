package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachTheme
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.Paragraph
import com.teachme.sdui.render.BlockGap
import com.teachme.sdui.render.DefaultBlockRegistry
import com.teachme.sdui.render.ExerciseStates
import com.teachme.sdui.render.LocalSdui
import com.teachme.sdui.render.SduiEnvironment
import com.teachme.sdui.render.SduiHost
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The list scrolls of open_answer.md S2.6 on a real layout: a long list with the block in the middle. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class LoopScrollerTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val block = OpenAnswer("oa", question = "Spiega perche la variabile non e piu valida.")
    private val graded =
        ExerciseState(
            submitted = true,
            texts = mapOf(ExerciseReducers.ANSWER_KEY to "Perche e stata spostata."),
            outcome = Outcome.Partial,
            feedback = "Hai scritto che e stata spostata.",
            firstOutcome = Outcome.Partial,
            followUp = "Dopo il move, che cosa succede se la usi?",
        )
    private val states =
        object : ExerciseStates {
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
    private val host =
        object : SduiHost {
            override fun openTerm(key: String) = Unit

            override fun openSource(key: String) = Unit

            override fun openUrl(url: String) = Unit

            override fun askAgent(promptHint: String) = Unit

            override fun openLesson(lessonId: String) = Unit

            override fun lessonLinkTarget(lessonId: String) = null

            override fun copyText(text: String) = Unit
        }
    private val items: List<LessonItem> =
        listOf(
            LessonItem.BlockItem(Paragraph("pad", text = "x"), 0, BlockGap.Block, 0),
            LessonItem.BlockItem(block, 0, BlockGap.Block, 1),
        )
    private val viewport = ListViewport()
    private lateinit var env: SduiEnvironment
    private lateinit var scroller: LoopScroller
    private lateinit var scope: CoroutineScope
    private var gap = 0f

    private fun show(state: ExerciseState) {
        states.map["oa"] = state
        rule.setContent {
            TeachTheme(darkTheme = false) {
                val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
                env = SduiEnvironment(doc, host, states, socratic = true)
                val listState = rememberLazyListState()
                gap = with(LocalDensity.current) { 24.dp.toPx() }
                scope = rememberCoroutineScope()
                val itemsState = remember { mutableStateOf(items) }
                scroller = rememberLoopScroller(env.anchors, listState, viewport, itemsState, gap)
                CompositionLocalProvider(LocalSdui provides env) {
                    LazyColumn(Modifier.height(600.dp).trackViewport(viewport), listState) {
                        item(key = "pad") { Spacer(Modifier.height(1500.dp)) }
                        item(key = "block_oa") { DefaultBlockRegistry.Render(block) }
                        item(key = "tail") { Spacer(Modifier.height(1500.dp)) }
                    }
                }
            }
        }
        rule.mainClock.advanceTimeBy(1_000) // the entrance of the panel has ended: positions are final
        rule.waitForIdle()
    }

    @Test fun `a grade that opens a follow-up puts the top of the panel 24 dp under the top of the list`() {
        // The block is not on screen yet: bring it in, then let the Grader answer.
        val typed = mapOf(ExerciseReducers.ANSWER_KEY to "x")
        show(ExerciseState(submitted = true, evaluating = true, texts = typed))
        // No follow-up yet: this only brings the block into the list.
        rule.runOnIdle { scope.launch { scroller.toFollowUp("oa") } }
        rule.waitForIdle()
        rule.runOnIdle { states.update("oa") { graded } }
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(2_000)
        rule.waitForIdle()
        val panelTop = env.anchors.entry("oa").panelTop
        assertEquals(viewport.top + gap, panelTop, 2f)
    }

    @Test fun `a locked tap brings the follow-up turn to the top of the list when it fits`() {
        show(graded)
        var reached = false
        rule.runOnIdle { scope.launch { reached = scroller.toFollowUp("oa") } }
        rule.waitForIdle()
        rule.mainClock.advanceTimeBy(2_000)
        rule.waitForIdle()
        assertTrue(reached)
        val e = env.anchors.entry("oa")
        assertEquals(
            "h=${e.turnHeight} f=${e.fieldTop} l=${e.lineHeight} vb=${viewport.bottom}",
            viewport.top,
            e.turnTop,
            2f,
        )
    }
}
