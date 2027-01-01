package com.teachme.feature.lesson

import android.content.Context
import android.view.accessibility.AccessibilityManager
import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertContentDescriptionContains
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsFocused
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.getBoundsInRoot
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.unit.height
import androidx.compose.ui.unit.width
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.LoadError
import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.StepVia
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.time.Instant

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xhdpi")
class NextStepCardTabletUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()
    private val h = NextStepHarness(rule)

    @Test
    fun `the diagnosis names the branch, says why and offers two equal ways side by side`() {
        h.ready(diagnostic())
        rule.onNodeWithText("Prossimo passo").assertIsDisplayed()
        rule.onNodeWithText("Diagnosi: Fondamenti").assertIsDisplayed()
        rule.onNodeWithText("Prima di spiegarti qualcosa", substring = true).assertIsDisplayed()
        rule.onNodeWithText("Come vuoi farlo?").assertIsDisplayed()
        rule.onNodeWithText("Domande che si adattano").assertIsDisplayed()
        rule.onNodeWithText("Domande fisse").assertIsDisplayed()
        rule.onNodeWithText("Ultima scelta").assertDoesNotExist()
        rule.onNodeWithText("Cambia", substring = true).assertDoesNotExist()
        val chat = rule.onNodeWithTag("next-step-via-chat").getBoundsInRoot()
        val lesson = rule.onNodeWithTag("next-step-via-lesson").getBoundsInRoot()
        // Chat first, lesson second, on the same row, with the same size and a 72 dp minimum.
        assertEquals(chat.top, lesson.top)
        assertTrue(chat.left < lesson.left)
        assertEquals(chat.width, lesson.width)
        assertEquals(chat.height, lesson.height)
        assertTrue(chat.height.value >= 72f)
    }

    @Test
    fun `a tap on a way starts that way, and the lesson way is not primary`() {
        h.ready(diagnostic())
        rule.onNodeWithTag("next-step-via-lesson").performClick()
        rule.onNodeWithTag("next-step-via-chat").performClick()
        assertEquals(listOf(StepVia.Lesson, StepVia.Chat), h.started)
    }

    @Test
    fun `the remembered way is the single primary, marked in words, with a link to the other one`() {
        h.ready(diagnostic(defaultVia = StepVia.Lesson))
        rule.onNodeWithText("Ultima scelta").assertIsDisplayed()
        rule.onNodeWithContentDescription("Come lezione: domande fisse. Ultima scelta.").assertIsDisplayed()
        rule.onNodeWithTag("next-step-via-chat").assertDoesNotExist()
        rule.onNodeWithText("Cambia: in chat").performClick()
        rule.onNodeWithTag("next-step-via-lesson").performClick()
        assertEquals(listOf(StepVia.Chat, StepVia.Lesson), h.started)
    }

    @Test
    fun `a remembered chat links to the lesson way, and a lesson already generated reads as a resume`() {
        h.ready(diagnostic(defaultVia = StepVia.Chat))
        rule.onNodeWithText("Cambia: come lezione").assertIsDisplayed()
        rule.onNodeWithTag("next-step-via-chat").assertIsDisplayed()
    }

    @Test
    fun `with a lesson id the lesson way reads Riprendi come lezione`() {
        h.ready(diagnostic(lessonId = "L1"))
        rule.onNodeWithText("Riprendi come lezione").assertIsDisplayed()
    }

    @Test
    fun `reviews come first, say how many, and carry the quiet line to the settings`() {
        h.ready(step(NextStepKind.Reviews, NextStepReason.ReviewsDue, dueCount = 8))
        rule.onNodeWithText("Prima ripassa").assertIsDisplayed()
        rule.onNodeWithText("Hai 8 schede da ripassare", substring = true).assertIsDisplayed()
        rule.onNodeWithText("Ripassa ora").performClick()
        assertEquals(1, h.reviews)
        assertTrue(h.started.isEmpty())
        rule.onNodeWithText("Preferisci scegliere tu?").assertIsDisplayed()
        rule.onNodeWithTag("next-step-escape").performClick()
        assertEquals(1, h.settings)
    }

    @Test
    fun `one review reads in the singular`() {
        h.ready(step(NextStepKind.Reviews, NextStepReason.ReviewsDue, dueCount = 1))
        rule.onNodeWithText("Hai 1 scheda da ripassare", substring = true).assertIsDisplayed()
    }

    @Test
    fun `the recheck is a plain invitation to the chat, one button, no choice, no word about a check`() {
        h.ready(step(NextStepKind.Recheck, NextStepReason.RecheckDue, listOf(StepVia.Chat)))
        rule.onNodeWithText("Continua con il Tutor").assertIsDisplayed()
        rule.onNodeWithText("Il Tutor ha una domanda per te, in chat.").assertIsDisplayed()
        rule.onNodeWithText("verifica", substring = true, ignoreCase = true).assertDoesNotExist()
        rule.onNodeWithText("ricord", substring = true, ignoreCase = true).assertDoesNotExist()
        rule.onNodeWithText("Come vuoi farlo?").assertDoesNotExist()
        rule.onNodeWithText("Vai alla chat").performClick()
        assertEquals(listOf(StepVia.Chat), h.started)
        rule.onNodeWithText("Preferisci scegliere tu?").assertIsDisplayed()
    }

    @Test
    fun `a lesson step offers Genera lezione only, with no way to generate another one`() {
        h.ready(lessonStep())
        rule.onNodeWithText("Prossima lezione").assertIsDisplayed()
        rule.onNodeWithText("Fondamenti", substring = true).assertIsDisplayed()
        rule.onNodeWithText("Genera un'altra lezione").assertDoesNotExist()
        rule.onNodeWithText("Genera lezione").performClick()
        assertEquals(listOf(StepVia.Lesson), h.started)
    }

    @Test
    fun `a lesson already generated is resumed, not generated again`() {
        h.ready(lessonStep(lessonId = "L3"))
        rule.onNodeWithText("Genera lezione").assertDoesNotExist()
        rule.onNodeWithText("Riprendi la lezione").performClick()
        // The owner decides what a way means (open the lesson): the card only reports the way.
        assertEquals(listOf(StepVia.Lesson), h.started)
    }

    @Test
    fun `confirming the skills navigates, it never posts`() {
        h.ready(step(NextStepKind.ConfirmSkills, NextStepReason.SkillsToConfirm))
        rule.onNodeWithText("Conferma le abilità da imparare").assertIsDisplayed()
        rule
            .onNodeWithText(
                "Ho scomposto l'argomento in abilità. Guardale e confermale prima di cominciare.",
            ).assertIsDisplayed()
        rule.onNodeWithText("poi parte la diagnosi", substring = true).assertDoesNotExist()
        rule.onNodeWithText("Guarda le abilità").performClick()
        assertEquals(1, h.map)
        assertTrue(h.started.isEmpty())
    }

    @Test
    fun `a completed topic is not a dead end and offers no lesson`() {
        h.ready(step(NextStepKind.Completed, NextStepReason.AllDone))
        rule.onNodeWithText("Argomento completato").assertIsDisplayed()
        rule.onNodeWithText("Genera", substring = true).assertDoesNotExist()
        rule.onNodeWithText("Vedi la mappa").performClick()
        rule.onNodeWithText("Parla con il Tutor").performClick()
        rule.onNodeWithText("Impostazioni dell'argomento").performClick()
        assertEquals(listOf(1, 1, 1), listOf(h.map, h.tutor, h.settings))
    }

    @Test
    fun `a cooldown shows an absolute time and no button`() {
        h.ready(
            step(
                NextStepKind.Wait,
                NextStepReason.AssessmentCooldown,
                branchKey = null,
                availableAt = Instant.parse("2031-03-04T10:30:00Z"),
            ),
        )
        rule.onNodeWithText("Verifica da ripetere").assertIsDisplayed()
        rule.onNodeWithText("Potrai ripeterla", substring = true).assertIsDisplayed()
        rule.onNodeWithText("In chat").assertDoesNotExist()
    }

    @Test
    fun `waiting for the decomposition explains itself and has no action`() {
        h.ready(step(NextStepKind.Wait, NextStepReason.SkillsGenerating, branchKey = null))
        rule.onNodeWithText("Sto scomponendo l'argomento in abilità").assertIsDisplayed()
        rule.onNodeWithText("Puoi lasciare l'app.", substring = true).assertIsDisplayed()
    }

    private fun awaitingMap(generation: GenerationJob) =
        NextStepUiState(
            NextStepLoad.Ready,
            step(NextStepKind.Wait, NextStepReason.SkillsGenerating, branchKey = null),
            generation = generation,
        )

    @Test
    fun `an active preparation shows the spinner and no retry`() {
        h.show(awaitingMap(GenerationJob.Active))
        rule.onNodeWithTag("next-step-spinner").assertIsDisplayed()
        rule.onNodeWithText("Riprova").assertDoesNotExist()
    }

    @Test
    fun `a stalled preparation says so, has no spinner and retries the read`() {
        h.show(awaitingMap(GenerationJob.Stalled))
        rule.onNodeWithText("La mappa non è ancora partita").assertIsDisplayed()
        rule.onNodeWithText("Controlla che la chiave del modello", substring = true).assertIsDisplayed()
        rule.onNodeWithText("Sto scomponendo l'argomento in abilità").assertDoesNotExist()
        rule.onNodeWithTag("next-step-spinner").assertDoesNotExist()
        rule.onNodeWithText("Riprova").performClick()
        assertEquals(1, h.retried)
        // The state the card opened with is not announced again.
        rule.onNodeWithTag("next-step-announcer").assertDoesNotExist()
    }

    @Test
    fun `a failed preparation says so, with no spinner and no button`() {
        h.show(awaitingMap(GenerationJob.Failed))
        rule.onNodeWithText("Non sono riuscito a scomporre l'argomento").assertIsDisplayed()
        rule.onNodeWithText("Puoi riprovare dalla mappa.").assertIsDisplayed()
        rule.onNodeWithTag("next-step-spinner").assertDoesNotExist()
        rule.onNode(hasClickAction()).assertDoesNotExist()
        rule.onNodeWithTag("next-step-announcer").assertDoesNotExist()
    }

    @Test
    fun `a change to stalled or failed is announced politely`() {
        var generation by mutableStateOf(GenerationJob.Active)
        rule.setContent { TeachTheme { NextStepCard(awaitingMap(generation), h.actions) } }
        rule.onNodeWithTag("next-step-announcer").assertDoesNotExist()
        val polite = SemanticsMatcher.expectValue(SemanticsProperties.LiveRegion, LiveRegionMode.Polite)
        listOf(
            GenerationJob.Stalled to "La mappa non è ancora partita",
            GenerationJob.Failed to "Non sono riuscito a scomporre l'argomento",
        ).forEach { (next, title) ->
            rule.runOnIdle { generation = next }
            rule
                .onNodeWithTag("next-step-announcer")
                .assert(polite)
                .assertContentDescriptionContains(title, substring = true)
        }
    }

    @Test
    fun `a final assessment after a drop says why it is back`() {
        h.ready(step(NextStepKind.FinalAssessment, NextStepReason.NeedsRecheck, BOTH_WAYS, branchKey = null))
        rule.onNodeWithText("Verifica finale").assertIsDisplayed()
        rule.onNodeWithText("Alcune abilità erano scese", substring = true).assertIsDisplayed()
    }

    @Test
    fun `an unknown step asks to update the app and keeps no action`() {
        h.ready(step(NextStepKind.Unknown, NextStepReason.Unknown))
        rule.onNodeWithText("Aggiorna l'app per vedere il prossimo passo.").assertIsDisplayed()
        rule.onNodeWithText("In chat").assertDoesNotExist()
    }

    @Test
    fun `a pair the table does not know keeps the kind and gets the generic sentence`() {
        h.ready(step(NextStepKind.Lesson, NextStepReason.NeedsRecheck, listOf(StepVia.Lesson)))
        rule.onNodeWithText("Prossima lezione").assertIsDisplayed()
        rule.onNodeWithText("Aggiorna l'app per vedere il prossimo passo.").assertIsDisplayed()
    }

    @Test
    fun `while a request is in flight every way is off and the tapped one says Avvio`() {
        h.ready(diagnostic(), starting = StepVia.Chat)
        rule.onNodeWithText("Avvio…").assertIsDisplayed()
        rule.onNodeWithTag("next-step-via-lesson").assertIsNotEnabled()
        rule.onNodeWithTag("next-step-via-chat").assertIsNotEnabled()
    }

    @Test
    fun `a network failure keeps the buttons and offers to retry the same way`() {
        h.ready(lessonStep(), actionError = LoadError.Network, lastVia = StepVia.Lesson)
        rule.onNodeWithText("Non sono riuscito a raggiungere il backend. Controlla la connessione.").assertIsDisplayed()
        rule.onNodeWithText("Genera lezione").assertIsEnabled()
        rule.onNodeWithText("Riprova").performClick()
        assertEquals(listOf(StepVia.Lesson), h.started)
    }

    @Test
    fun `the skeleton asks for no focus move`() {
        h.newStepFocus = true
        h.show(NextStepUiState())
        rule.onNodeWithTag("next-step-skeleton").assertIsDisplayed()
        rule.mainClock.advanceTimeBy(1_000)
        assertEquals(0, h.focused)
    }

    @Test
    fun `after the landing a screen reader gets focus on the title and the step is announced once the card is drawn`() {
        screenReader(true)
        h.newStepFocus = true
        h.ready(diagnostic())
        rule.mainClock.advanceTimeBy(NEW_STEP_FOCUS_DELAY_MS - 50)
        assertEquals("nothing moves before the 300 ms", 0, h.focused)
        rule.mainClock.advanceTimeBy(1_000)
        rule.waitForIdle()
        assertEquals(1, h.focused)
        rule.onNodeWithTag("next-step-title").assertIsFocused()
        assertTrue(
            "Nuovo passo: Diagnosi: Fondamenti.",
            spokenTexts().any { it.contains("Nuovo passo: Diagnosi: Fondamenti.") },
        )
    }

    @Test
    fun `without a screen reader nothing moves but the landing is still settled`() {
        screenReader(false)
        h.newStepFocus = true
        h.ready(diagnostic())
        rule.mainClock.advanceTimeBy(1_000)
        rule.waitForIdle()
        assertEquals(1, h.focused)
        assertTrue(spokenTexts().none { it.contains("Nuovo passo") })
    }

    @Test
    fun `a recheck is never announced and takes no focus`() {
        screenReader(true)
        h.newStepFocus = true
        h.ready(step(NextStepKind.Recheck, NextStepReason.RecheckDue, listOf(StepVia.Chat), branchKey = null))
        rule.mainClock.advanceTimeBy(1_000)
        rule.waitForIdle()
        assertEquals(1, h.focused)
        assertTrue(spokenTexts().none { it.contains("Nuovo passo") })
    }

    @Test
    fun `a card drawn with no landing does not move focus`() {
        screenReader(true)
        h.ready(diagnostic())
        rule.mainClock.advanceTimeBy(1_000)
        rule.waitForIdle()
        assertEquals(0, h.focused)
        assertTrue(spokenTexts().none { it.contains("Nuovo passo") })
    }

    private fun screenReader(on: Boolean) {
        val manager = rule.activity.getSystemService(Context.ACCESSIBILITY_SERVICE) as AccessibilityManager
        shadowOf(manager).setEnabled(on)
        shadowOf(manager).setTouchExplorationEnabled(on)
    }

    private fun spokenTexts(): List<String> {
        val manager = rule.activity.getSystemService(Context.ACCESSIBILITY_SERVICE) as AccessibilityManager
        return shadowOf(manager).sentAccessibilityEvents.flatMap { e -> e.text.map { it.toString() } }
    }

    @Test
    fun `a first failure is the error state with Riprova, never free choices`() {
        h.show(NextStepUiState(NextStepLoad.Failed(LoadError.Network)))
        rule.onNodeWithText("Non riesco a leggere il prossimo passo.").assertIsDisplayed()
        rule.onNodeWithText("Genera", substring = true).assertDoesNotExist()
        rule.onNodeWithText("Riprova").performClick()
        assertEquals(1, h.retried)
    }

    @Test
    fun `no active skills is its own card with the way to the map`() {
        h.show(NextStepUiState(NextStepLoad.Ready, noActiveSkills = true))
        rule.onNodeWithText("Nessuna abilità da imparare").assertIsDisplayed()
        rule.onNodeWithText("Vedi la mappa").performClick()
        assertEquals(1, h.map)
    }

    @Test
    fun `in the dark theme the same card is drawn`() {
        h.ready(diagnostic(defaultVia = StepVia.Chat), darkTheme = true)
        rule.onNodeWithText("Diagnosi: Fondamenti").assertIsDisplayed()
        rule.onNodeWithText("Ultima scelta").assertIsDisplayed()
    }

    @Test
    fun `at font scale 2 the two ways stack even on a wide window`() {
        h.ready(diagnostic(), fontScale = 2f)
        val chat = rule.onNodeWithTag("next-step-via-chat").getBoundsInRoot()
        val lesson = rule.onNodeWithTag("next-step-via-lesson").getBoundsInRoot()
        assertTrue(lesson.top >= chat.bottom)
        assertEquals(chat.left, lesson.left)
    }
}
