package com.teachme.core.designsystem

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import com.teachme.core.designsystem.components.DictationUndo
import com.teachme.core.designsystem.components.dictationFitsInline
import com.teachme.core.designsystem.components.dictationHighlight
import com.teachme.core.designsystem.components.insertDictation
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class DictationRefinementTest {
    private val green = Color(0xFF00FF00)

    @Test fun `one undo restores the whole field before the insertion`() {
        val before = TextFieldValue("Ciao mondo", TextRange(4))
        val result = insertDictation(before, TextRange(4), "bella gente")
        val undo = DictationUndo(before, result.value)
        assertEquals(before, undo.undo(result.value))
        // Only the caret moved: still the same step.
        assertEquals(before, undo.undo(result.value.copy(selection = TextRange(0))))
    }

    @Test fun `an edit after the insertion ends the undo step`() {
        val before = TextFieldValue("Ciao")
        val result = insertDictation(before, TextRange(4), "mondo")
        val undo = DictationUndo(before, result.value)
        assertNull(undo.undo(TextFieldValue(result.value.text + "!")))
    }

    @Test fun `the highlight paints exactly the dictated range and keeps the offsets`() {
        val out = dictationHighlight(TextRange(5, 10), green).filter(AnnotatedString("Ciao mondo!"))
        assertEquals("Ciao mondo!", out.text.text)
        val span = out.text.spanStyles.single()
        assertEquals(5, span.start)
        assertEquals(10, span.end)
        assertEquals(green, span.item.background)
        assertEquals(7, out.offsetMapping.originalToTransformed(7))
    }

    @Test fun `no range, an empty one or one past the text paints nothing`() {
        assertSame(VisualTransformation.None, dictationHighlight(null, green))
        assertSame(VisualTransformation.None, dictationHighlight(TextRange(3), green))
        val clamped = dictationHighlight(TextRange(2, 50), green).filter(AnnotatedString("abcd"))
        assertEquals(
            2,
            clamped.text.spanStyles
                .single()
                .start,
        )
        assertEquals(
            4,
            clamped.text.spanStyles
                .single()
                .end,
        )
        assertTrue(
            dictationHighlight(TextRange(8, 9), green)
                .filter(AnnotatedString("abcd"))
                .text.spanStyles
                .isEmpty(),
        )
    }

    @Test fun `the microphone stays inline while 120 dp of text remain`() {
        // 12 start padding + 48 mic + 120 text = 180.
        assertTrue(dictationFitsInline(180.dp, hasTrailing = false, startPadding = 12.dp, target = 48.dp))
        assertFalse(dictationFitsInline(179.dp, hasTrailing = false, startPadding = 12.dp, target = 48.dp))
        assertFalse(dictationFitsInline(200.dp, hasTrailing = true, startPadding = 12.dp, target = 48.dp))
        assertNotNull(DictationUndo(TextFieldValue(""), TextFieldValue("")))
    }
}
