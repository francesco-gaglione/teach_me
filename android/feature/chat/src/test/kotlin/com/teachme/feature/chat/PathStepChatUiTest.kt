package com.teachme.feature.chat

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.assertIsNotDisplayed
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.text.input.TextFieldValue
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.TeachText
import com.teachme.core.model.ChatMessageStatus
import com.teachme.core.model.ChatRole
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The pointer is the last item of the list, never part of a message, and absent while a turn runs (socratic-flow.md 3.3). */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w360dp-h900dp-xxhdpi")
class PathStepChatUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private var state by mutableStateOf(ChatUiState(load = ChatLoad.Ready))
    private var slot by mutableStateOf<PathStepSlot?>(PathStepSlot("generating") { TeachText("PATH-STEP") })
    private val inView = mutableListOf<Boolean>()

    private fun show(
        initial: ChatUiState,
        pathStep: PathStepSlot? = slot,
        draftText: String = "",
    ) {
        state = initial
        slot = pathStep
        rule.setContent {
            TeachTheme {
                ChatContent(
                    state = state,
                    topicTitle = "Rust",
                    draft = TextFieldValue(draftText),
                    onDraftChange = {},
                    scrollToBottomSignal = 0,
                    header = {},
                    headerScrolls = false,
                    copy = {},
                    onSend = {},
                    onRetryMessage = {},
                    onReconnectNow = {},
                    onLoadOlder = {},
                    onRetryLoad = {},
                    onDismissSendError = {},
                    onOpenSettings = {},
                    composerFocus = remember { FocusRequester() },
                    mission = previewMissionContext(),
                    pathStep = slot,
                    onPathStepInView = { inView += it },
                    modifier = Modifier.fillMaxSize(),
                )
            }
        }
    }

    private fun conversation(lastStatus: ChatMessageStatus) =
        ChatUiState(
            load = ChatLoad.Ready,
            messages =
                listOf(
                    msg("m1", ChatRole.User, text = "Per lavoro"),
                    msg("m2", ChatRole.Assistant, lastStatus, text = "Bene."),
                ),
        )

    @Test
    fun `the pointer is drawn after the last message when no turn is running`() {
        show(conversation(ChatMessageStatus.Complete))
        rule.onNodeWithText("PATH-STEP").assertExists()
        rule.waitForIdle()
        assertEquals(true, inView.lastOrNull())
    }

    @Test
    fun `it is absent while the Tutor is streaming and returns when the turn ends`() {
        show(conversation(ChatMessageStatus.Streaming))
        rule.onNodeWithText("PATH-STEP").assertDoesNotExist()
        rule.runOnIdle { state = conversation(ChatMessageStatus.Complete) }
        rule.waitForIdle()
        rule.onNodeWithText("PATH-STEP").assertExists()
    }

    @Test
    fun `with no slot nothing is drawn, and a change of state redraws it in place`() {
        show(conversation(ChatMessageStatus.Complete), pathStep = null)
        rule.onNodeWithText("PATH-STEP").assertDoesNotExist()
        rule.runOnIdle { slot = PathStepSlot("proposed") { TeachText("PATH-STEP proposed") } }
        rule.waitForIdle()
        rule.onNodeWithText("PATH-STEP proposed").assertExists()
    }

    private fun longConversation() =
        ChatUiState(
            load = ChatLoad.Ready,
            messages =
                (1..40).map { i ->
                    msg(
                        "m$i",
                        if (i % 2 == 0) ChatRole.Assistant else ChatRole.User,
                        text = "Messaggio numero $i con un po' di testo per occupare spazio nella lista.",
                    )
                },
        )

    @Test
    fun `when it appears the learner at the bottom with an empty composer finds it in view`() {
        show(longConversation(), pathStep = null)
        rule.waitForIdle()
        rule.runOnIdle { slot = PathStepSlot("generating") { TeachText("PATH-STEP") } }
        rule.waitForIdle()
        rule.onNodeWithText("PATH-STEP").assertIsDisplayed()
    }

    @Test
    fun `when the composer holds a draft the list does not move and the pointer waits below`() {
        show(longConversation(), pathStep = null, draftText = "sto scrivendo")
        rule.waitForIdle()
        rule.runOnIdle { slot = PathStepSlot("generating") { TeachText("PATH-STEP") } }
        rule.waitForIdle()
        rule.onNodeWithText("PATH-STEP").assertIsNotDisplayed()
    }

    @Test
    fun `it is absent while a send is pending, before the first token`() {
        show(conversation(ChatMessageStatus.Complete).copy(sending = true))
        rule.onNodeWithText("PATH-STEP").assertDoesNotExist()
        rule.runOnIdle { state = conversation(ChatMessageStatus.Complete) }
        rule.waitForIdle()
        rule.onNodeWithText("PATH-STEP").assertExists()
    }

    @Test
    fun `at the end of a turn with a draft the list stays at the bottom, which now ends with the pointer`() {
        show(
            longConversation().let {
                it.copy(
                    messages =
                        it.messages.dropLast(1) + msg("m40", text = "x", status = ChatMessageStatus.Streaming),
                )
            },
            draftText = "sto scrivendo",
        )
        rule.waitForIdle()
        rule.onNodeWithText("PATH-STEP").assertDoesNotExist()
        rule.runOnIdle { state = longConversation() }
        rule.waitForIdle()
        rule.onNodeWithText("PATH-STEP").assertIsDisplayed()
    }
}
