package com.teachme.feature.mission

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.ResearchPointer
import com.teachme.core.model.ResearchStatus
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.time.Instant

/** The confirmed card says what comes after the sources, in socratic mode only (socratic-flow.md T1). */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w360dp-h900dp-xxhdpi")
class MissionCardSocraticLineUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(
        research: ResearchPointer,
        socratic: Boolean,
        darkTheme: Boolean = false,
    ) {
        rule.setContent {
            TeachTheme(darkTheme = darkTheme) {
                MissionCard(
                    mission = PreviewData.confirmed1,
                    state = MissionCardState.Confirmed,
                    topicTitle = "Rust",
                    replacesVersion = null,
                    confirmedAt = Instant.parse("2026-11-08T10:00:00Z"),
                    diff = null,
                    previousConfirmedAt = null,
                    research = research,
                    onConfirm = {},
                    onEdit = {},
                    onOpenMission = {},
                    onOpenResources = {},
                    socratic = socratic,
                )
            }
        }
    }

    private val inProgress = ResearchPointer(ResearchStatus.InProgress)

    @Test
    fun `socratic with the research running shows the research line and the sentence about the skills`() {
        show(inProgress, socratic = true)
        rule.onNodeWithText("Sto cercando le fonti per la tua mission.").assertIsDisplayed()
        rule.onNodeWithTag("mission-research-next").assertIsDisplayed()
        rule
            .onNodeWithText(
                "Poi scompongo l'argomento in abilità: le confermi tu prima di cominciare.",
            ).assertIsDisplayed()
    }

    @Test
    fun `socratic in the dark theme shows it too`() {
        show(inProgress, socratic = true, darkTheme = true)
        rule.onNodeWithTag("mission-research-next").assertIsDisplayed()
    }

    @Test
    fun `standard mode never has the sentence`() {
        show(inProgress, socratic = false)
        rule.onNodeWithText("Sto cercando le fonti per la tua mission.").assertIsDisplayed()
        rule.onNodeWithTag("mission-research-next").assertDoesNotExist()
    }

    @Test
    fun `once the sources are found the sentence is gone`() {
        show(ResearchPointer(ResearchStatus.Ready, 8, 1), socratic = true)
        rule.onNodeWithTag("mission-research-next").assertDoesNotExist()
    }
}
