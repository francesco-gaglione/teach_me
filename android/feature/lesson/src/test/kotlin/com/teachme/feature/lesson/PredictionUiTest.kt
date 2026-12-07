package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.teachme.core.designsystem.TeachTheme
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.LessonSummary
import com.teachme.sdui.model.LessonDocument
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

private object QuietHost : SduiHost {
    override fun openTerm(key: String) = Unit

    override fun openSource(key: String) = Unit

    override fun openUrl(url: String) = Unit

    override fun askAgent(promptHint: String) = Unit

    override fun openLesson(lessonId: String) = Unit

    override fun lessonLinkTarget(lessonId: String) = null

    override fun copyText(text: String) = Unit
}

private object NoStates : ExerciseStates {
    override fun get(blockId: String) = ExerciseState()

    override fun update(
        blockId: String,
        transform: (ExerciseState) -> ExerciseState,
    ) = Unit

    override fun isLocked(blockId: String) = false
}

/** "Continua" locked by a prediction, and the recap row "All'inizio avevi pensato…" (prediction.md). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class PredictionUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private fun exists(text: String) =
        rule.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty()

    @Test fun `the locked bar names the prediction and a tap goes to it`() {
        var taps = 0
        rule.setContent {
            TeachTheme(darkTheme = false) {
                ContinueBar(
                    isLast = false,
                    missing = 1,
                    onContinue = {},
                    onLockedTap = { taps++ },
                    predictionOpen = true,
                )
            }
        }
        assertTrue(
            exists(
                "Per continuare scrivi cosa ti aspetti, anche a intuito, o scegli «Non ne ho idea». Nessuna risposta è sbagliata.",
            ),
        )
        assertFalse(exists("Rispondi alla domanda per continuare."))
        rule.onNodeWithText("Continua").performClick()
        assertEquals(1, taps)
        // The line stays the prediction one after the tap: the "question above" pointer would be wrong here.
        assertTrue(exists("Per continuare scrivi cosa ti aspetti"))
    }

    private fun summary(prediction: String?) {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                val doc = LessonDocument(1, "t", "o", 1, emptyList(), emptyList(), emptyList())
                CompositionLocalProvider(LocalSdui provides SduiEnvironment(doc, QuietHost, NoStates)) {
                    LessonSummaryView(
                        objective = "Capire il move.",
                        summary = LessonSummary(emptyList(), emptyList(), prediction = prediction),
                        completion = CompletionUi.None,
                        closedElsewhere = false,
                        onBackToTopic = {},
                        onAskTutor = {},
                        onReview = {},
                        onReread = {},
                        onOpenTerm = {},
                        onSeeRegister = {},
                        onRetrySend = {},
                        onRetryJob = {},
                    )
                }
            }
        }
        rule.waitForIdle()
    }

    @Test fun `a fixed prediction is a closed row that opens on the text`() {
        summary("Credo che si copi.")
        assertTrue(exists("All'inizio avevi pensato…"))
        assertFalse(exists("Credo che si copi."))
        rule.onNodeWithText("All'inizio avevi pensato…").performClick()
        assertTrue(exists("«Credo che si copi.»"))
    }

    @Test fun `without a fixed prediction there is no row`() {
        summary(null)
        assertFalse(exists("All'inizio avevi pensato"))
    }
}
