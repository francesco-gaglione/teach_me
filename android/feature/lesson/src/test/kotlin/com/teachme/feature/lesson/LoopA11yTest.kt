package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.remember
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.semantics.getOrNull
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.performClick
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.LessonKind
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.LessonSavedState
import com.teachme.sdui.logic.PagedSections
import com.teachme.sdui.model.Heading
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import com.teachme.sdui.model.Paragraph
import com.teachme.sdui.model.Prediction
import com.teachme.sdui.render.BlockGap
import com.teachme.sdui.render.ExerciseStates
import com.teachme.sdui.render.LocalSdui
import com.teachme.sdui.render.SduiEnvironment
import com.teachme.sdui.render.SduiHost
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** Scroll, focus and announcement rules of the follow-up loop that live in the lesson screen (open_answer.md S2.6, S2.8). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class LoopA11yTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private fun exists(text: String) =
        rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    @Test fun `a tap on the locked bar keeps saying that the follow-up is the thing to answer`() {
        var tapped = 0
        rule.setContent {
            TeachTheme(darkTheme = false) {
                ContinueBar(
                    isLast = false,
                    missing = 1,
                    onContinue = {},
                    onLockedTap = { tapped++ },
                    followUpOpen = true,
                )
            }
        }
        assertTrue(exists("Rispondi al rilancio per continuare."))
        rule.onAllNodesWithText("Continua")[0].performClick()
        rule.waitForIdle()
        assertEquals(1, tapped)
        assertTrue(exists("Rispondi al rilancio per continuare."))
        assertFalse(exists("Manca ancora"))
    }

    @Test fun `an exercise that is not a follow-up still points at the question above after a tap`() {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                ContinueBar(isLast = false, missing = 1, onContinue = {}, onLockedTap = {})
            }
        }
        rule.onAllNodesWithText("Continua")[0].performClick()
        rule.waitForIdle()
        assertTrue(exists("Manca ancora: la domanda qui sopra."))
    }

    private fun row(
        block: com.teachme.sdui.model.Block,
        section: Int,
        ordinal: Int,
    ) = LessonItem.BlockItem(block, section, BlockGap.Block, ordinal)

    @Test fun `only the blocks after the prediction of their own section fade in when it is fixed`() {
        val items: List<LessonItem> =
            listOf(
                row(Heading("h", level = 2, text = "Uno"), 0, 0),
                row(Prediction("p", prompt = "Che cosa pensi?"), 0, 1),
                row(Paragraph("a", text = "dopo"), 0, 2),
                LessonItem.Continue(0),
                row(Paragraph("b", text = "altra sezione"), 1, 3),
            )
        assertFalse(followsPrediction(items, 0))
        assertFalse("the prediction itself stays put", followsPrediction(items, 1))
        assertTrue(followsPrediction(items, 2))
        assertFalse("not a block row", followsPrediction(items, 3))
        assertFalse("another section", followsPrediction(items, 4))
    }

    @Test fun `a lesson without a prediction animates no row`() {
        val items: List<LessonItem> = (0..3).map { row(Paragraph("p$it", text = "x"), 0, it) }
        assertTrue(items.indices.none { followsPrediction(items, it) })
    }

    @Test fun `each question of a paged lesson is a group titled Domanda k di N`() {
        val doc =
            LessonDocument(
                1,
                "Verifica",
                "",
                8,
                emptyList(),
                emptyList(),
                listOf<com.teachme.sdui.model.Block>(Heading("h1", level = 1, text = "Verifica")) +
                    (1..3).map { OpenAnswer("q$it", question = "D$it?", purpose = OpenAnswerPurpose.Assessment) },
            )
        val sections = PagedSections.build(doc)
        val ready =
            LessonUiState.Ready(
                document = doc,
                sections = sections,
                saved = LessonSavedState(revealedCount = 3),
                lesson = lesson().copy(kind = LessonKind.FinalAssessment),
            )
        val items = buildLessonItems(doc, sections, 3, paged = PagedItems(intro = null))
        val states =
            object : ExerciseStates {
                override fun get(blockId: String) = ExerciseState()

                override fun update(
                    blockId: String,
                    transform: (ExerciseState) -> ExerciseState,
                ) = Unit

                override fun isLocked(blockId: String) = false
            }
        val host =
            object : SduiHost {
                override fun openTerm(key: String) = Unit

                override fun openSource(key: String) = Unit

                override fun openUrl(url: String) = Unit

                override fun askAgent(promptHint: String) = Unit

                override fun openLesson(lessonId: String) = Unit

                override fun lessonLinkTarget(lessonId: String) = null

                override fun copyText(text: String) = Unit
            }
        rule.setContent {
            TeachTheme(darkTheme = false) {
                CompositionLocalProvider(
                    LocalSdui provides SduiEnvironment(doc, host, states, kind = LessonKind.FinalAssessment),
                ) {
                    items.indices.forEach { i ->
                        LessonItemRow(
                            index = i,
                            items = items,
                            ready = ready,
                            audio = LessonAudioUiState(),
                            qualityNote = buildQualityNote(emptyList()) { true },
                            qualityFocus = remember { FocusRequester() },
                            qualityFocusKey = null,
                            blockLabel = { it },
                            goToBlock = {},
                            missingCount = 0,
                            onContinue = {},
                            onLockedTap = {},
                        )
                    }
                }
            }
        }
        rule.waitForIdle()
        val titles =
            rule
                .onAllNodes(SemanticsMatcher.keyIsDefined(SemanticsProperties.PaneTitle))
                .fetchSemanticsNodes()
                .map { it.config.getOrNull(SemanticsProperties.PaneTitle) }
        assertTrue(titles.toString(), titles.any { it?.startsWith("Domanda ") == true && it.endsWith(" di 3") })
    }
}
