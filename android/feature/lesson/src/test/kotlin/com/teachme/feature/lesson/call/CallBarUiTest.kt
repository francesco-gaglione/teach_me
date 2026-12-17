package com.teachme.feature.lesson.call

import androidx.activity.ComponentActivity
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsDisplayed
import androidx.compose.ui.test.hasStateDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.test.performClick
import com.teachme.core.designsystem.TeachTheme
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

private const val COMPACT = "it-w360dp-h800dp-xxhdpi"
private const val EXPANDED = "it-w1280dp-h800dp-xxhdpi"

/** The call bar as the lesson shows it (lesson-call.md sections 2, 4, 5, 8, 9), on compact and expanded windows. */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = EXPANDED)
class CallBarUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private val level = MutableStateFlow(0f)
    private val ended = mutableListOf<Unit>()
    private val toggles = mutableListOf<Boolean>()

    /** The bar over a state the test controls; the mute switch behaves like the session (app mute released by the learner). */
    private fun show(initial: CallSessionState) {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                var state by remember(initial) { mutableStateOf(initial) }
                val ui = callBarUi(state, nowMillis = 5_000L)
                if (ui != null) {
                    CallBar(
                        ui = ui,
                        onToggleMute = {
                            toggles += it
                            state = state.copy(micMuted = it, micMutedByApp = false)
                        },
                        onEnd = {
                            ended += Unit
                            state = state.copy(phase = CallPhase.Ended, endReason = CallEndReason.LearnerRequest)
                        },
                        onRetry = {},
                        onRecall = {},
                        onClose = {},
                        teacherLevel = level,
                        learnerLevel = level,
                    )
                }
            }
        }
    }

    private fun live(
        phase: CallPhase,
        connected: Boolean = true,
    ) = CallSessionState(phase = phase, connectedAtMillis = if (connected) 0L else null)

    private fun assertLiveBar(status: String) {
        rule.onNodeWithTag(CallBarTags.BAR).assertIsDisplayed()
        rule.onNodeWithTag(CallBarTags.STATUS).assert(hasText(status, substring = true))
        rule.onNodeWithTag(CallBarTags.MUTE).assertIsDisplayed()
        rule.onNodeWithTag(CallBarTags.END).assertIsDisplayed()
    }

    @Test fun `no bar at Idle`() {
        show(CallSessionState())
        rule.onNodeWithTag(CallBarTags.BAR).assertDoesNotExist()
    }

    @Test fun `connecting shows status, mute and end on an expanded window`() {
        show(live(CallPhase.Connecting, connected = false))
        assertLiveBar("Mi collego")
    }

    @Test fun `active shows status, mute and end on an expanded window`() {
        show(live(CallPhase.Active))
        assertLiveBar("Ti ascolto")
    }

    @Test
    @Config(qualifiers = COMPACT)
    fun `connecting shows status, mute and end on a compact window`() {
        show(live(CallPhase.Connecting, connected = false))
        assertLiveBar("Mi collego")
    }

    @Test
    @Config(qualifiers = COMPACT)
    fun `active shows status, mute and end on a compact window`() {
        show(live(CallPhase.Active))
        assertLiveBar("Ti ascolto")
    }

    @Test fun `paused says why and the mute is off until the learner turns it on`() {
        show(live(CallPhase.Paused).copy(micMuted = true, micMutedByApp = true))
        rule.onNodeWithTag(CallBarTags.STATUS).assert(hasText("In pausa: completa l'esercizio"))
        rule.onNodeWithTag(CallBarTags.END).assertIsDisplayed()
        rule
            .onNodeWithTag(CallBarTags.MUTE)
            .assert(hasStateDescription("Microfono spento per la pausa"))
        rule.onNodeWithTag(CallBarTags.MUTE).performClick()
        assertEquals(listOf(false), toggles)
        rule.onNodeWithTag(CallBarTags.MUTE).assert(hasStateDescription("Microfono acceso"))
    }

    @Test fun `paused and pause check keep the end button on an expanded window`() {
        show(live(CallPhase.Paused))
        assertLiveBar("In pausa")
    }

    @Test fun `pause check keeps the end button on an expanded window`() {
        show(live(CallPhase.Paused).copy(pauseCheckAsked = true))
        assertLiveBar("ti chiede se vuoi continuare")
    }

    @Test
    @Config(qualifiers = COMPACT)
    fun `paused keeps the end button on a compact window`() {
        show(live(CallPhase.Paused))
        assertLiveBar("In pausa")
    }

    @Test
    @Config(qualifiers = COMPACT)
    fun `pause check keeps the end button on a compact window`() {
        show(live(CallPhase.Paused).copy(pauseCheckAsked = true))
        assertLiveBar("ti chiede se vuoi continuare")
    }

    @Test fun `end call reports it and the ended strip shows`() {
        show(live(CallPhase.Active, connected = false))
        rule.onNodeWithTag(CallBarTags.END).performClick()
        assertEquals(1, ended.size)
        rule.onNodeWithTag(CallBarTags.ENDED_TITLE).assert(hasText("Chiamata terminata", substring = true))
        rule.onNodeWithTag(CallBarTags.RECALL).assertIsDisplayed()
        rule.onNodeWithTag(CallBarTags.CLOSE).assertIsDisplayed()
    }
}
