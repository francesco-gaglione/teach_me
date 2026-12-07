package com.teachme.feature.chat

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assertIsEnabled
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onAllNodesWithContentDescription
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.performClick
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.DictationSelection
import com.teachme.core.model.DictationState
import com.teachme.core.ui.LocalDictation
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The microphone of the chat composer (dictation.md sections 1 to 5). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class ChatComposerDictationTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private var text by mutableStateOf(TextFieldValue("Ciao"))

    private fun show(
        host: FakeDictationHost?,
        state: ChatUiState = ChatUiState(load = ChatLoad.Ready),
        readOnly: Boolean = false,
    ) {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                CompositionLocalProvider(LocalDictation provides host) {
                    ChatComposer(text, { text = it }, state, 240.dp, {}, {}, {}, readOnly = readOnly)
                }
            }
        }
        rule.waitForIdle()
    }

    private fun mics() = rule.onAllNodesWithContentDescription("Detta con la voce").fetchSemanticsNodes().size

    @Test fun `no host or an unavailable server draws no microphone`() {
        show(null)
        assertEquals(0, mics())
    }

    @Test fun `an unavailable server hides the microphone`() {
        show(FakeDictationHost(available = false))
        assertEquals(0, mics())
    }

    @Test fun `a read-only composer hides the microphone`() {
        show(FakeDictationHost(), readOnly = true)
        assertEquals(0, mics())
    }

    @Test fun `a composer that is sending hides the microphone`() {
        show(FakeDictationHost(), state = ChatUiState(load = ChatLoad.Ready, sending = true))
        assertEquals(0, mics())
    }

    @Test fun `an available server shows one microphone and a tap starts the field`() {
        val host = FakeDictationHost()
        show(host)
        assertEquals(1, mics())
        rule.onNodeWithContentDescription("Detta con la voce").performClick()
        assertNotNull(host.startedField)
        text =
            TextFieldValue(
                "Ciao",
                androidx.compose.ui.text
                    .TextRange(2, 4),
            )
        rule.waitForIdle()
        assertEquals(DictationSelection(2, 4), host.startSelection!!.invoke())
    }

    @Test fun `Invia is disabled while recording and while transcribing`() {
        val host = FakeDictationHost()
        show(host)
        rule.onNodeWithContentDescription("Detta con la voce").performClick()
        val id = host.startedField!!
        rule.onNodeWithContentDescription("Invia").assertIsEnabled()
        rule.runOnIdle { host.state = DictationState.Recording(id, 3_000, 0.5f, false, null) }
        rule.waitForIdle()
        rule.onNodeWithContentDescription("Invia, aspetta la fine della dettatura").assertIsNotEnabled()
        rule.runOnIdle { host.state = DictationState.Transcribing(id, false) }
        rule.waitForIdle()
        rule.onNodeWithContentDescription("Invia, aspetta la fine della dettatura").assertIsNotEnabled()
        rule.runOnIdle { host.state = DictationState.Idle }
        rule.waitForIdle()
        rule.onNodeWithContentDescription("Invia").assertIsEnabled()
    }

    @Test fun `another field recording disables this microphone but not Invia`() {
        val host = FakeDictationHost()
        show(host)
        rule.runOnIdle { host.state = DictationState.Recording("elsewhere", 1_000, 0f, false, null) }
        rule.waitForIdle()
        rule.onNodeWithContentDescription("Detta con la voce").assertIsNotEnabled()
        rule.onNodeWithContentDescription("Invia").assertIsEnabled()
    }

    @Test fun `the transcript is inserted at the captured caret and acknowledged`() {
        val host = FakeDictationHost()
        show(host)
        rule.onNodeWithContentDescription("Detta con la voce").performClick()
        val id = host.startedField!!
        rule.runOnIdle { host.state = DictationState.Inserted(id, "mondo", DictationSelection(4, 4), false) }
        rule.waitForIdle()
        assertEquals("Ciao mondo", text.text)
        assertEquals(10, text.selection.start)
        assertEquals(1, host.acknowledged)
    }

    @Test fun `a network error shows the notice with Riprova and Scarta`() {
        val host = FakeDictationHost()
        show(host)
        rule.onNodeWithContentDescription("Detta con la voce").performClick()
        val id = host.startedField!!
        rule.runOnIdle {
            host.state = DictationState.Error(id, com.teachme.core.model.DictationErrorKind.Network, canRetry = true)
        }
        rule.waitForIdle()
        rule.onNodeWithText("Non riesco a raggiungere il server", substring = true).assertExists()
        rule.onNodeWithText("Riprova").assertExists()
        rule.onNodeWithText("Scarta").assertExists()
    }
}
