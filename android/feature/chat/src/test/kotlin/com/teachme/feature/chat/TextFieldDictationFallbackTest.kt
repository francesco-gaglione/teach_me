package com.teachme.feature.chat

import androidx.activity.ComponentActivity
import androidx.compose.foundation.layout.width
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Modifier
import androidx.compose.ui.test.getUnclippedBoundsInRoot
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.TeachTheme
import com.teachme.core.designsystem.components.TeachTextField
import com.teachme.core.ui.LocalDictation
import com.teachme.core.ui.rememberDictationField
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

/** The narrow-field fallback of dictation.md section 1.1: under 120 dp of text the mic moves below the field. */
@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34], qualifiers = "it-w1280dp-h800dp-xxhdpi")
class TextFieldDictationFallbackTest {
    @get:Rule val rule = createAndroidComposeRule<ComponentActivity>()

    private fun show(width: Dp) {
        rule.setContent {
            TeachTheme(darkTheme = false) {
                CompositionLocalProvider(LocalDictation provides FakeDictationHost()) {
                    val dictation = rememberDictationField(TextFieldValue(""), {}, fieldId = "t")
                    TeachTextField(
                        TextFieldValue(""),
                        {},
                        "Nota",
                        Modifier.width(width),
                        singleLine = false,
                        dictation = dictation.config(),
                    )
                }
            }
        }
        rule.waitForIdle()
    }

    private fun bounds() =
        rule.onNodeWithContentDescription("Detta con la voce").getUnclippedBoundsInRoot() to
            rule.onNode(hasSetTextAction()).getUnclippedBoundsInRoot()

    @Test fun `a wide field keeps the microphone beside the text`() {
        show(400.dp)
        val (mic, field) = bounds()
        assertTrue("mic (${mic.top}) should sit beside the text (bottom ${field.bottom})", mic.top < field.bottom)
        assertTrue(mic.left >= field.right)
    }

    @Test fun `a narrow field moves the microphone below it, still 48 dp`() {
        show(170.dp)
        val (mic, field) = bounds()
        assertTrue("mic (${mic.top}) should be under the text (bottom ${field.bottom})", mic.top >= field.bottom)
        // A pixel of rounding at xxhdpi.
        assertTrue(mic.right - mic.left >= 47.9.dp && mic.bottom - mic.top >= 47.9.dp)
    }
}
