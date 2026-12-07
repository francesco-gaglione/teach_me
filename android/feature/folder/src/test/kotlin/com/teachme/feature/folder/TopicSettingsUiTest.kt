package com.teachme.feature.folder

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performScrollTo
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.SkillCompletion
import com.teachme.core.model.SkillsState
import com.teachme.core.model.Topic
import com.teachme.core.model.TopicState
import com.teachme.core.model.TutoringMode
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.time.Instant

/** Settings and introduction on a tablet in landscape (the 480 dp sheet), then on a phone (the full-window page). */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xhdpi")
class TopicSettingsUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private fun topic(
        mode: TutoringMode = TutoringMode.Standard,
        target: Int = 4,
        completion: SkillCompletion = SkillCompletion.InProgress,
    ) = Topic(
        "t1",
        "f1",
        "Rust",
        TopicState.Ready,
        Instant.EPOCH,
        Instant.EPOCH,
        tutoringMode = mode,
        targetLevel = target,
        completion = completion,
        skillsState = SkillsState.Confirmed,
    )

    private var state by mutableStateOf(TopicSettingsUiState())
    private var saves = 0
    private var closes = 0
    private var intros = 0

    private fun show(saved: Topic) {
        state = TopicSettingsUiState(saved, saved.tutoringMode, saved.targetLevel)
        rule.setContent {
            TeachTheme {
                TopicSettingsOverlay(
                    state = state,
                    onSelectMode = { state = state.copy(mode = it) },
                    onSelectTarget = { state = state.copy(target = it) },
                    onSave = { saves++ },
                    onClose = { closes++ },
                    onOpenIntro = { intros++ },
                )
            }
        }
    }

    @Test
    fun `the saved mode is selected and marked in use, level 4 is the default and Salva waits for a change`() {
        show(topic(TutoringMode.Socratic))
        rule.onNodeWithText("Socratica").assertIsSelected()
        rule.onNodeWithText("Standard").assertExists()
        rule.onNodeWithText("In uso").assertExists()
        rule.onNodeWithText("Livello 4: sai farlo da solo.").assertExists()
        rule.onNodeWithText("Salva").assertIsNotEnabled()
        rule.onNodeWithText("Cambia la modalità o il livello per salvare.").assertExists()
        rule.onNodeWithText("Cosa cambia").assertDoesNotExist()
    }

    @Test
    fun `choosing the other mode selects it, shows what changes and enables Salva`() {
        show(topic(TutoringMode.Socratic))
        rule.onNodeWithText("Standard").performScrollTo().performClick()
        rule.onNodeWithText("Standard").assertIsSelected()
        rule.onNodeWithText("Cosa cambia").assertExists()
        rule.onNodeWithText("Vale dalla prossima lezione: quelle già pronte restano come sono.").assertExists()
        rule.onNodeWithText("La verifica finale diventa facoltativa.").assertExists()
        rule
            .onNodeWithText("Salva")
            .performScrollTo()
            .assertIsEnabled()
            .performClick()
        assertEquals(1, saves)
    }

    @Test
    fun `level 5 is one tap away and its line explains the two extra proofs`() {
        show(topic())
        rule.onNodeWithText("5").performScrollTo().performClick()
        rule.onNodeWithText("5").assertIsSelected()
        rule
            .onNodeWithText(
                "Livello 5: sai insegnarlo e gestire i casi limite. Servono due prove in più per ogni abilità: un caso limite e una spiegazione a parole tue.",
            ).assertExists()
        rule
            .onNodeWithText(
                "Servono due prove in più per abilità: un caso limite e una spiegazione a parole tue.",
            ).assertExists()
    }

    @Test
    fun `raising the target of a completed topic says it may go back to be checked`() {
        show(topic(completion = SkillCompletion.Completed))
        rule.onNodeWithText("5").performScrollTo().performClick()
        rule
            .onNodeWithText(
                "L'argomento può tornare «da verificare»: succede se due o più abilità risultano sotto l'obiettivo.",
            ).assertExists()
    }

    @Test
    fun `going back to the saved values hides the panel again`() {
        show(topic())
        rule.onNodeWithText("5").performScrollTo().performClick()
        rule.onNodeWithText("4").performScrollTo().performClick()
        rule.onNodeWithText("Cosa cambia").assertDoesNotExist()
        rule.onNodeWithText("Salva").assertIsNotEnabled()
    }

    @Test
    fun `closing with unsaved changes asks before discarding, closing without changes just closes`() {
        show(topic())
        rule.onNodeWithContentDescription("Chiudi").performClick()
        assertEquals(1, closes)
        rule.onNodeWithText("5").performScrollTo().performClick()
        rule.onNodeWithContentDescription("Chiudi").performClick()
        rule.onNodeWithText("Scartare le modifiche?").assertExists()
        rule.onNodeWithText("Continua a modificare").performClick()
        assertEquals(1, closes)
        rule.onNodeWithContentDescription("Chiudi").performClick()
        rule.onNodeWithText("Scarta").performClick()
        assertEquals(2, closes)
    }

    @Test
    fun `the introduction link shows only in socratic mode`() {
        show(topic(TutoringMode.Socratic))
        rule.onNodeWithText("Come funziona il metodo").performScrollTo().performClick()
        assertEquals(1, intros)
    }

    @Test
    fun `the introduction link is absent in standard mode`() {
        show(topic(TutoringMode.Standard))
        rule.onNodeWithText("Come funziona il metodo").assertDoesNotExist()
    }

    @Test
    fun `a failed save shows the error above Salva and keeps the draft`() {
        show(topic())
        state = state.copy(target = 5, error = SettingsSaveError.Generic)
        rule.onNodeWithText("Non sono riuscito a salvare. Riprova.").assertExists()
        rule.onNodeWithText("5").assertIsSelected()
    }

    @Test
    fun `the introduction shows the four ideas with the target level of the topic`() {
        var done = 0
        var reverted = 0
        rule.setContent {
            TeachTheme {
                MethodIntroOverlay(5, IntroOrigin.Switch, onDone = { done++ }, onRevert = { reverted++ })
            }
        }
        rule.onNodeWithText("Come funziona la modalità socratica").assertExists()
        rule.onNodeWithText("1  Un ramo alla volta").assertExists()
        rule.onNodeWithText("L'argomento è diviso in rami. Ogni ramo ha lo stesso percorso:").assertExists()
        rule.onNodeWithText("1. Diagnosi", substring = true).assertExists()
        rule.onNodeWithText("2. Lezioni, finché le abilità del ramo arrivano all'obiettivo.").assertExists()
        rule.onNodeWithText("3. Verifica del ramo.").assertExists()
        rule.onNodeWithText("Poi passi al ramo successivo", substring = true).assertExists()
        rule.onNodeWithText("2  Rilanci, non risposte").assertExists()
        rule.onNodeWithText("3  Verifiche a sorpresa").assertExists()
        rule.onNodeWithText("4  Livelli").assertExists()
        rule
            .onNodeWithText(
                "Ogni abilità ha un livello da 0 a 5. Sale dopo due prove indipendenti, in giorni diversi. Il tuo obiettivo: livello 5.",
            ).assertExists()
        rule.onNodeWithText("Torna alla modalità standard").performScrollTo().performClick()
        assertEquals(1, reverted)
        rule.onNodeWithText("Ho capito, continua").performScrollTo().performClick()
        assertEquals(1, done)
    }

    @Test
    fun `on a flat map the first idea is the path, with no branches in it`() {
        rule.setContent { TeachTheme { MethodIntroOverlay(4, IntroOrigin.Flow, {}, {}, flat = true) } }
        rule.onNodeWithText("1  Il percorso").assertExists()
        rule.onNodeWithText("Prima una diagnosi", substring = true).assertExists()
        rule.onNodeWithText("Alla fine, una verifica finale.", substring = true).assertExists()
        rule.onNodeWithText("Un ramo alla volta", substring = true).assertDoesNotExist()
        rule.onNodeWithText("rami", substring = true).assertDoesNotExist()
        rule.onNodeWithText("Torna alla modalità standard").assertDoesNotExist()
        rule.onNodeWithText("Ho capito, continua").assertExists()
    }

    @Test
    fun `a re-read of the introduction offers Chiudi and no way back to standard`() {
        rule.setContent { TeachTheme { MethodIntroOverlay(4, IntroOrigin.Reopened, {}, {}) } }
        rule.onNodeWithText("Torna alla modalità standard").assertDoesNotExist()
        rule.onNodeWithText("Ho capito, continua").assertDoesNotExist()
        rule.onNodeWithText("Chiudi", useUnmergedTree = true).assertExists()
    }
}

/** The same screens on a phone: the full-window page, with Indietro in the top bar and Salva anchored. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w360dp-h800dp-xxhdpi")
class TopicSettingsPhoneUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    @Test
    fun `on a phone the settings are a page with Indietro and Salva always visible`() {
        val saved =
            Topic(
                "t1",
                "f1",
                "Rust",
                TopicState.Ready,
                Instant.EPOCH,
                Instant.EPOCH,
                tutoringMode = TutoringMode.Socratic,
            )
        var closes = 0
        rule.setContent {
            TeachTheme {
                TopicSettingsOverlay(
                    state = TopicSettingsUiState(saved, TutoringMode.Socratic, 4),
                    onSelectMode = {},
                    onSelectTarget = {},
                    onSave = {},
                    onClose = { closes++ },
                    onOpenIntro = {},
                )
            }
        }
        rule.onNodeWithText("Salva").assertExists()
        rule.onNodeWithText("Impostazioni dell'argomento").assertExists()
        rule.onNodeWithContentDescription("Indietro").performClick()
        assertEquals(1, closes)
    }
}
