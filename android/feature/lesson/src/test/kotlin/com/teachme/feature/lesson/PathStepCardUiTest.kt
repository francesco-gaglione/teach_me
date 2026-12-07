package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import com.teachme.core.designsystem.TeachTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The pointer of the chat in each of its states, light and dark (socratic-flow.md 3.2). */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w360dp-h900dp-xxhdpi")
class PathStepCardUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()
    private var opened = 0

    private fun show(
        step: PathStep,
        darkTheme: Boolean = false,
    ) {
        rule.setContent { TeachTheme(darkTheme = darkTheme) { PathStepCard(step, onOpenMap = { opened++ }) } }
    }

    @Test
    fun `a change that happened while the card was hidden is announced when it comes back`() {
        val memory = PathStepMemory()
        var step by mutableStateOf(PathStep.Generating)
        var visible by mutableStateOf(true)
        rule.setContent {
            TeachTheme { if (visible) PathStepCard(step, onOpenMap = {}, memory = memory) }
        }
        rule.onNodeWithText("Sto scomponendo l'argomento in abilità", useUnmergedTree = true).assertIsDisplayed()
        // The opening state is not announced.
        rule.onNodeWithContentDescription("Sto scomponendo l'argomento in abilità.").assertDoesNotExist()
        rule.runOnIdle { visible = false }
        rule.runOnIdle { step = PathStep.Proposed }
        rule.runOnIdle { visible = true }
        rule.onNodeWithContentDescription("Le abilità sono pronte da confermare.", substring = true).assertExists()
    }

    @Test
    fun `generating says what is happening and links to the map`() {
        show(PathStep.Generating)
        rule.onNodeWithText("Prossimo passo").assertIsDisplayed()
        rule.onNodeWithText("Sto scomponendo l'argomento in abilità").assertIsDisplayed()
        rule
            .onNodeWithText(
                "Ho trovato le fonti. Preparo l'elenco di ciò che devi imparare, poi te lo mostro da confermare. Puoi lasciare l'app.",
            ).assertIsDisplayed()
        rule.onNodeWithText("Vedi la mappa").performClick()
        assertEquals(1, opened)
    }

    @Test
    fun `proposed has one primary action to the skills, in the dark theme too`() {
        show(PathStep.Proposed, darkTheme = true)
        rule.onNodeWithText("Conferma le abilità da imparare").assertIsDisplayed()
        rule
            .onNodeWithText("Ho scomposto l'argomento in abilità. Guardale e confermale prima di cominciare.")
            .assertIsDisplayed()
        rule.onNodeWithText("Vedi la mappa").assertDoesNotExist()
        rule.onNodeWithText("Guarda le abilità").performClick()
        assertEquals(1, opened)
    }

    @Test
    fun `stalled explains the missing key without a spinner promise and links to the map`() {
        show(PathStep.Stalled)
        rule.onNodeWithText("La mappa non è ancora partita").assertIsDisplayed()
        rule
            .onNodeWithText(
                "Non riesco a prepararla adesso. Controlla che la chiave del modello sia impostata e riprova.",
            ).assertIsDisplayed()
        rule.onNodeWithTag("path-step-action").performClick()
        assertEquals(1, opened)
    }

    @Test
    fun `failed sends the retry to the map`() {
        show(PathStep.Failed, darkTheme = true)
        rule.onNodeWithText("Non sono riuscito a scomporre l'argomento").assertIsDisplayed()
        rule.onNodeWithText("Puoi riprovare dalla mappa.").assertIsDisplayed()
        rule.onNodeWithText("Vedi la mappa").performClick()
        assertEquals(1, opened)
    }
}
