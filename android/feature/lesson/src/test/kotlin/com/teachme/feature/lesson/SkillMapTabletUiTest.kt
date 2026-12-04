package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-land-xxhdpi")
class SkillMapTabletUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()
    private val h = SkillMapHarness(rule)

    @Test
    fun `on the tablet mode, target and levels live in the pane and the header row is gone`() {
        h.show(sampleTreeMap())
        rule.onNodeWithText("Modalità e obiettivo").assertExists()
        rule.onNodeWithText("Socratica").assertExists()
        rule.onNodeWithText("Obiettivo: livello 4").assertExists()
        rule.onNodeWithText("0 Non lo conosci").assertExists()
        rule.onNodeWithText("5 Sai insegnarlo").assertExists()
        rule.onNodeWithText("Modalità socratica · Obiettivo: livello 4").assertDoesNotExist()
        rule.onNodeWithText("Cosa significano i livelli").assertDoesNotExist()
    }

    @Test
    fun `the three voices sit in one row at the tablet width`() {
        h.show(sampleTreeMap())
        rule.onNodeWithText("Mappa").assertIsSelected()
        rule.onNodeWithText("Ramo", substring = true).assertDoesNotExist()
        rule
            .onNodeWithContentDescription(
                "Ramo 1: Fondamenti del linguaggio. In studio. 62 per cento dell'obiettivo. Da rinforzare: Lifetimes. Aperto.",
            ).assertExists()
    }
}
