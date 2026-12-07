package com.teachme.core.designsystem

import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import com.teachme.core.designsystem.components.formatDictationClock
import com.teachme.core.designsystem.components.insertDictation
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DictationInsertionTest {
    private fun insert(
        text: String,
        start: Int = text.length,
        end: Int = start,
        said: String,
        singleLine: Boolean = false,
        max: Int? = null,
    ) = insertDictation(TextFieldValue(text, TextRange(start, end)), TextRange(start, end), said, singleLine, max)

    @Test
    fun `into an empty field there is no space and the caret goes to the end`() {
        val r = insert("", said = "Ciao mondo")
        assertEquals("Ciao mondo", r.value.text)
        assertEquals(TextRange(10), r.value.selection)
        assertEquals(TextRange(0, 10), r.insertedRange)
    }

    @Test
    fun `after a word one space is added and none at the end`() {
        val r = insert("Ripassiamo", said = "le schede")
        assertEquals("Ripassiamo le schede", r.value.text)
        assertEquals(TextRange(20), r.value.selection)
    }

    @Test
    fun `no space after whitespace or an opening mark`() {
        assertEquals("Ciao ok", insert("Ciao ", said = "ok").value.text)
        assertEquals("(ok", insert("(", said = "ok").value.text)
        assertEquals("\u00ABok", insert("\u00AB", said = "ok").value.text)
        assertEquals("a\nok", insert("a\n", said = "ok").value.text)
    }

    @Test
    fun `no space before closing punctuation`() {
        assertEquals("Ciao, mondo", insert("Ciao", said = ", mondo").value.text)
        assertEquals("Davvero?", insert("Davvero", said = "?").value.text)
    }

    @Test
    fun `in the middle a space goes before and after when a letter follows`() {
        val r = insert("Ciaomondo", start = 4, said = "bella gente")
        assertEquals("Ciao bella gente mondo", r.value.text)
        // 4 + space + 11 + space
        assertEquals(TextRange(17), r.value.selection)
        assertEquals(TextRange(5, 16), r.insertedRange)
    }

    @Test
    fun `no space after when punctuation or a space follows`() {
        assertEquals("Ciao bella, mondo", insert("Ciao, mondo", start = 4, said = "bella").value.text)
        assertEquals("a b c", insert("a c", start = 2, said = "b").value.text)
    }

    @Test
    fun `a selection is replaced`() {
        val r = insert("Il gatto dorme", start = 3, end = 8, said = "cane")
        assertEquals("Il cane dorme", r.value.text)
        assertEquals(TextRange(7), r.value.selection)
    }

    @Test
    fun `a fully selected field is replaced with no spaces`() {
        val r = insert("vecchio testo", start = 0, end = 13, said = "nuovo")
        assertEquals("nuovo", r.value.text)
        assertEquals(TextRange(5), r.value.selection)
    }

    @Test
    fun `the transcript is trimmed and runs of spaces collapse`() {
        assertEquals("a b", insert("", said = "  a    b \t ").value.text)
    }

    @Test
    fun `line breaks are kept in multi line fields and flattened in single line ones`() {
        assertEquals("uno\ndue", insert("", said = "uno\ndue").value.text)
        assertEquals("uno due", insert("", said = "uno\n  due", singleLine = true).value.text)
    }

    @Test
    fun `case and punctuation are left to the engine`() {
        assertEquals("ok. Poi", insert("", said = "ok. Poi").value.text)
    }

    @Test
    fun `an empty transcript changes nothing`() {
        val r = insert("abc", said = "   ")
        assertEquals("abc", r.value.text)
        assertTrue(r.insertedRange.collapsed)
        assertFalse(r.truncated)
    }

    @Test
    fun `a stale selection is clamped to the text`() {
        val r = insertDictation(TextFieldValue("abc"), TextRange(40, 50), "def")
        assertEquals("abc def", r.value.text)
    }

    @Test
    fun `a reversed selection works`() {
        val r = insertDictation(TextFieldValue("Il gatto dorme"), TextRange(8, 3), "cane")
        assertEquals("Il cane dorme", r.value.text)
    }

    @Test
    fun `over the limit the text is cut at the last word that fits`() {
        val r = insert("", said = "uno due tre quattro", max = 10)
        assertEquals("uno due", r.value.text)
        assertTrue(r.truncated)
        assertEquals(TextRange(7), r.value.selection)
    }

    @Test
    fun `a cut that lands exactly between words keeps the whole word`() {
        val r = insert("", said = "uno due tre", max = 7)
        assertEquals("uno due", r.value.text)
        assertTrue(r.truncated)
    }

    @Test
    fun `the limit counts the text already there and the added space`() {
        val r = insert("abc", said = "de fghij", max = 8)
        assertEquals("abc de", r.value.text)
        assertTrue(r.truncated)
    }

    @Test
    fun `nothing is inserted when no word fits`() {
        val r = insert("abcdefgh", said = "parola", max = 8)
        assertEquals("abcdefgh", r.value.text)
        assertTrue(r.truncated)
        val single = insert("", said = "lunghissima", max = 5)
        assertEquals("", single.value.text)
        assertTrue(single.truncated)
    }

    @Test
    fun `a transcript that fits is not flagged`() {
        assertFalse(insert("", said = "ok", max = 2).truncated)
    }

    @Test
    fun `the timer reads m ss`() {
        assertEquals("0:00", formatDictationClock(0))
        assertEquals("0:23", formatDictationClock(23))
        assertEquals("2:00", formatDictationClock(120))
        assertEquals("1:05", formatDictationClock(65))
    }
}
