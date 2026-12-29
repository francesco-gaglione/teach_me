package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasStateDescription
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import com.teachme.core.designsystem.TeachTheme
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

private const val STATE = "Non disponibile durante la chiamata"

/** The listening controls while a voice call holds the audio (lesson-call.md section 11). */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class CallListenDisabledUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private var reads = 0
    private var refusals = 0

    @Test fun `the block control is disabled and a tap says why`() {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                CompositionLocalProvider(LocalListenRefusal provides { refusals++ }) {
                    ListenButton(BlockListenState.Playable("/clip", playing = false), ListenKind.Paragraph) { reads++ }
                }
            }
        }
        val control = rule.onNodeWithContentDescription("Ascolta il paragrafo")
        control.assertIsNotEnabled()
        control.assert(hasStateDescription(STATE))
        control.performClick()
        assertEquals(1, refusals)
        assertEquals(0, reads)
    }

    @Test fun `the top bar action keeps its name, reads as unavailable and a tap says why`() {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                LessonTopBar(
                    title = "Lezione",
                    subtitle = null,
                    progress = 0f,
                    showIndexButton = false,
                    onClose = {},
                    onIndex = {},
                    listen = LessonListenAction(enabled = false, inCall = true) { refusals++ },
                )
            }
        }
        val action = rule.onNodeWithContentDescription("Ascolta la lezione")
        action.assertIsNotEnabled()
        action.assert(hasStateDescription(STATE))
        action.performClick()
        assertEquals(1, refusals)
    }
}
