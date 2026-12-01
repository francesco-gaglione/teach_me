package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.input.InputMode
import androidx.compose.ui.input.InputModeManager
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.platform.LocalInputModeManager
import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.pressKey
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.JobStatus
import com.teachme.core.model.LessonStatus
import com.teachme.core.model.StepVia
import com.teachme.core.model.TopicState
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The Lessons tab in socratic mode (next-step.md section 2): the step replaces the card, nothing out of the path is offered. */
@OptIn(ExperimentalTestApi::class)
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xhdpi")
class NextStepLessonsTabUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()
    private val h = NextStepHarness(rule)
    private var legacyGenerate = 0
    private var reviewOpened = 0
    private lateinit var inputMode: InputModeManager
    private val ready = LessonsUiState(load = LessonsLoad.Ready)

    private fun show(
        state: LessonsUiState,
        next: NextStepUiState,
        review: TopicReviewEntry? = TopicReviewEntry(5, 2),
    ) {
        val actions =
            LessonsTabActions({ legacyGenerate++ }, {}, {}, {}, {}, {}, {}, {}, {}, {}, {}, { reviewOpened++ })
        rule.setContent {
            inputMode = LocalInputModeManager.current
            TeachTheme {
                LessonsTab(
                    TopicState.Ready,
                    false,
                    state,
                    null,
                    emptyList(),
                    actions,
                    review = review,
                    nextStep = NextStepSlot(next, h.actions),
                )
            }
        }
    }

    @Test
    fun `the step replaces the card, with no other lesson, no reviews row and a way to the map`() {
        val unfinished = lesson(status = LessonStatus.InProgress)
        show(ready.copy(lessons = listOf(unfinished)), NextStepUiState(NextStepLoad.Ready, lessonStep(), "Fondamenti"))
        rule.onNodeWithTag("next-step-card").assertIsDisplayed()
        rule.onNodeWithText("Genera un'altra lezione").assertDoesNotExist()
        rule.onNodeWithText("Ripassa questo argomento", substring = true).assertDoesNotExist()
        rule.onNodeWithText("Lezioni").assertIsDisplayed()
        rule.onNodeWithTag("next-step-map-link").performClick()
        assertEquals(1, h.map)
        assertEquals(0, legacyGenerate)
        assertEquals(0, reviewOpened)
    }

    @Test
    fun `while a generation runs its panel keeps the place of the card`() {
        show(
            ready.copy(job = job("lesson_generation", JobStatus.Running, step = "writing")),
            NextStepUiState(NextStepLoad.Ready, lessonStep(), "Fondamenti"),
        )
        rule.onNodeWithText("Sto preparando la lezione", substring = true).assertIsDisplayed()
        rule.onNodeWithTag("next-step-card").assertDoesNotExist()
        rule.onNodeWithTag("next-step-map-link").assertIsDisplayed()
    }

    @Test
    fun `a failed generation keeps its panel with the retry of the job, nothing else is offered`() {
        show(
            ready.copy(job = job("lesson_generation", JobStatus.Failed, errorCode = "internal")),
            NextStepUiState(NextStepLoad.Ready, lessonStep(), "Fondamenti"),
        )
        rule.onNodeWithTag("next-step-card").assertDoesNotExist()
        rule.onNodeWithText("Genera un'altra lezione").assertDoesNotExist()
        rule.onNodeWithText("Riprova").assertIsDisplayed()
    }

    @Test
    fun `alt r does nothing in socratic mode, where the reviews row is not drawn`() {
        show(ready, NextStepUiState(NextStepLoad.Ready, lessonStep(), "Fondamenti"))
        rule.onRoot().performKeyInput {
            keyDown(Key.AltLeft)
            pressKey(Key.R)
            keyUp(Key.AltLeft)
        }
        assertEquals(0, reviewOpened)
    }

    @Test
    fun `the skeleton shows while the step is read, the map link already there`() {
        show(ready, NextStepUiState())
        rule.onNodeWithTag("next-step-skeleton").assertIsDisplayed()
        rule.onNodeWithTag("next-step-map-link").assertIsDisplayed()
    }

    @OptIn(ExperimentalComposeUiApi::class)
    private fun altG() {
        rule.runOnIdle { inputMode.requestInputMode(InputMode.Keyboard) }
        rule
            .onNode(
                hasClickAction() and hasText("Genera lezione"),
            ).performSemanticsAction(SemanticsActions.RequestFocus)
        rule.onRoot().performKeyInput {
            keyDown(Key.AltLeft)
            pressKey(Key.G)
            keyUp(Key.AltLeft)
        }
    }

    @Test
    fun `alt g starts the lesson of the step, not the old generation`() {
        show(ready, NextStepUiState(NextStepLoad.Ready, lessonStep(), "Fondamenti"))
        altG()
        assertEquals(listOf(StepVia.Lesson), h.started)
        assertEquals(0, legacyGenerate)
    }

    @Test
    fun `alt g does nothing on a step that is not a lesson to generate`() {
        show(ready, NextStepUiState(NextStepLoad.Ready, diagnostic(), "Fondamenti"))
        rule.onRoot().performKeyInput {
            keyDown(Key.AltLeft)
            pressKey(Key.G)
            keyUp(Key.AltLeft)
        }
        assertTrue(h.started.isEmpty())
        assertEquals(0, legacyGenerate)
    }

    @Test
    fun `without a slot the tab is the old one, with Genera un'altra lezione and the reviews row`() {
        val actions = LessonsTabActions({}, {}, {}, {}, {}, {}, {}, {}, {}, {}, {})
        rule.setContent {
            TeachTheme {
                LessonsTab(
                    TopicState.Ready,
                    false,
                    ready.copy(lessons = listOf(lesson(status = LessonStatus.InProgress))),
                    null,
                    emptyList(),
                    actions,
                    review = TopicReviewEntry(5, 2),
                )
            }
        }
        rule.onNodeWithText("Genera un'altra lezione").assertIsDisplayed()
        rule.onNodeWithText("Ripassa questo argomento", substring = true).assertIsDisplayed()
        rule.onNodeWithTag("next-step-card").assertDoesNotExist()
    }
}
