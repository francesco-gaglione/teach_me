package com.teachme.feature.lesson

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.graphics.toPixelMap
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.SemanticsProperties
import androidx.compose.ui.test.assert
import androidx.compose.ui.test.captureToImage
import androidx.compose.ui.test.hasStateDescription
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithTag
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachTheme
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode

/** The ring on the exercise the teacher sent the learner to (lesson-call.md section 5). */
@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class LessonCallFocusUiTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    @Composable
    private fun Frame(
        focused: Boolean,
        dark: Boolean,
    ) = TeachTheme(darkTheme = dark) {
        Box(Modifier.size(80.dp).testTag("frame").padding(16.dp)) {
            Box(Modifier.size(48.dp).testTag("exercise").callFocus(focused))
        }
    }

    @Test fun `the focused exercise says it in words for TalkBack`() {
        rule.setContent { Frame(focused = true, dark = false) }
        rule.onNodeWithTag("exercise").assert(hasStateDescription("Esercizio della chiamata: tocca a te"))
    }

    @Test fun `an exercise that is not focused has no state and no ring`() {
        rule.setContent { Frame(focused = false, dark = false) }
        rule.onNodeWithTag("exercise").assert(
            androidx.compose.ui.test.SemanticsMatcher
                .keyNotDefined(SemanticsProperties.StateDescription),
        )
    }

    private fun ringPixel(
        focused: Boolean,
        dark: Boolean,
    ): Pair<Int, Int> {
        var accent = 0
        rule.setContent {
            TeachTheme(darkTheme = dark) {
                accent = TeachTheme.colors.accent.toArgb()
                Frame(focused, dark)
            }
        }
        rule.mainClock.advanceTimeBy(500)
        rule.waitForIdle()
        val image = rule.onNodeWithTag("frame").captureToImage()
        // 3 px per dp: the ring runs 5 dp left of the block (4 dp gap + half the 2 dp stroke), at mid height.
        return accent to image.toPixelMap()[11 * 3, 40 * 3].toArgb()
    }

    @Test fun `the ring is drawn in the margin around the focused exercise, in light and dark`() {
        val (lightAccent, lightPixel) = ringPixel(focused = true, dark = false)
        assertEquals(lightAccent, lightPixel)
    }

    @Test fun `the ring is drawn in dark theme too`() {
        val (accent, pixel) = ringPixel(focused = true, dark = true)
        assertEquals(accent, pixel)
    }

    @Test fun `no ring without focus`() {
        val (accent, pixel) = ringPixel(focused = false, dark = false)
        assertNotEquals(accent, pixel)
    }
}
