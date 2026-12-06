package com.teachme.feature.chat

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.Density
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.model.AssessmentKind
import com.teachme.core.model.ChatMessage
import com.teachme.core.model.ChatRole
import com.teachme.core.model.JobStatus
import com.teachme.core.model.TutorSession
import com.teachme.core.model.TutorSessionMode
import com.teachme.core.model.TutorSessionStatus

/**
 * Shows [ChatContent] alone with a hand-built [ChatUiState] and the dialog state a ChatPane would hold, and counts what
 * the chat asks of its owner. The state can be replaced while the content is on screen.
 */
internal class ExamChatHarness(
    private val rule: androidx.compose.ui.test.junit4.AndroidComposeTestRule<*, ComponentActivity>,
) {
    var state by mutableStateOf(ChatUiState(load = ChatLoad.Ready))
    var ui by mutableStateOf(ExamChatUi())
    var confirmed = 0
    var retried = 0

    private val actions =
        ExamChatActions(
            onAbandon = { ui = ui.copy(dialogOpen = true, dialogError = false) },
            onConfirmAbandon = { confirmed++ },
            onDismissDialog = { ui = ui.copy(dialogOpen = false, dialogError = false) },
            onRetry = { retried++ },
        )

    fun show(
        initial: ChatUiState,
        darkTheme: Boolean = false,
        fontScale: Float? = null,
    ) {
        state = initial
        rule.setContent {
            TeachTheme(darkTheme = darkTheme) {
                val density = LocalDensity.current
                CompositionLocalProvider(
                    LocalDensity provides if (fontScale != null) Density(density.density, fontScale) else density,
                ) {
                    ChatContent(
                        state = state,
                        topicTitle = "Rust",
                        draft = TextFieldValue(""),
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
                        examUi = ui,
                        examActions = actions,
                        modifier = Modifier.fillMaxSize(),
                    )
                }
            }
        }
    }

    fun update(next: ChatUiState) {
        rule.runOnIdle { state = next }
        rule.waitForIdle()
    }

    fun string(res: Int): String = rule.activity.getString(res)
}

internal fun readyState(
    session: TutorSession? = null,
    job: com.teachme.core.model.TopicJob? = null,
    messages: List<ChatMessage> = emptyList(),
    abandoning: Boolean = false,
    retrying: Boolean = false,
) = ChatUiState(
    load = ChatLoad.Ready,
    session = session,
    preparationJob = job,
    messages = messages,
    abandoning = abandoning,
    examRetrying = retrying,
)

internal fun diagnostic(status: TutorSessionStatus = TutorSessionStatus.Active) = session(status = status)

internal fun finalCheck(status: TutorSessionStatus = TutorSessionStatus.Active) =
    session("s2", TutorSessionMode.Assessment, status, AssessmentKind.Final)

internal fun failedPreparation(code: String? = null) = prepJob(JobStatus.Failed, errorCode = code)

internal fun ownMessage(sessionId: String) = msg("m1", ChatRole.User).copy(sessionId = sessionId)
