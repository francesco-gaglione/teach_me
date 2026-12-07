package com.teachme.core.designsystem

import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import com.teachme.core.designsystem.components.dictationAllowed
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** The hard rules of dictation.md section 1: no microphone in masked, URL, number or e-mail fields. */
class DictationRulesTest {
    @Test fun `a plain text field may have the microphone`() {
        assertTrue(dictationAllowed(KeyboardOptions.Default, VisualTransformation.None))
        assertTrue(dictationAllowed(KeyboardOptions(keyboardType = KeyboardType.Text), VisualTransformation.None))
    }

    @Test fun `masked fields never do`() {
        assertFalse(dictationAllowed(KeyboardOptions.Default, PasswordVisualTransformation()))
        assertFalse(dictationAllowed(KeyboardOptions(keyboardType = KeyboardType.Password), VisualTransformation.None))
        assertFalse(
            dictationAllowed(KeyboardOptions(keyboardType = KeyboardType.NumberPassword), VisualTransformation.None),
        )
    }

    @Test fun `URL, number and e-mail fields never do`() {
        listOf(KeyboardType.Uri, KeyboardType.Number, KeyboardType.Email).forEach {
            assertFalse(dictationAllowed(KeyboardOptions(keyboardType = it), VisualTransformation.None))
        }
    }
}
