package com.teachme.core.designsystem.components

import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation

/**
 * Result of [insertDictation]. [value] is the whole field (caret right after the inserted text); [insertedRange] is the
 * dictated text alone, for the 2 s background (empty when nothing was inserted); [truncated] is true when the text was
 * cut to fit the character limit ("Ho inserito solo la parte che entra nel limite").
 */
data class DictationInsertion(
    val value: TextFieldValue,
    val insertedRange: TextRange,
    val truncated: Boolean,
)

private const val OPENING_MARKS = "([\u00AB\u201C\"'`"
private const val CLOSING_PUNCTUATION = ".,;:!?)\u00BB\u201D"
private val SPACE_RUNS = Regex("[ \\t]+")
private val LINE_BREAKS = Regex("\\s*[\\r\\n]+\\s*")

/**
 * Puts a dictated [transcript] into [current] (dictation.md section 5). Pure: it does no I/O and reads no state.
 *
 * - [selection] is the one captured when the recording stopped; a non-empty selection is replaced. It is clamped to
 *   the text, so a field that changed meanwhile inserts at the end at worst.
 * - The transcript is trimmed and runs of spaces collapse; with [singleLine] line breaks become spaces. Case and
 *   punctuation are left alone.
 * - One space is added before when the previous character is not whitespace or an opening mark and the transcript does
 *   not start with closing punctuation; one after when the next character is a letter or digit (never at the end).
 * - With [maxChars] the text is cut at the last word that fits ([DictationInsertion.truncated]); nothing is inserted
 *   when not even one word fits.
 * - The caret is collapsed right after the inserted text (after the added space, if any).
 */
fun insertDictation(
    current: TextFieldValue,
    selection: TextRange,
    transcript: String,
    singleLine: Boolean = false,
    maxChars: Int? = null,
): DictationInsertion {
    val text = current.text
    val start = minOf(selection.min, selection.max).coerceIn(0, text.length)
    val end = maxOf(selection.min, selection.max).coerceIn(start, text.length)
    var clean = transcript
    if (singleLine) clean = clean.replace(LINE_BREAKS, " ")
    clean = clean.replace(SPACE_RUNS, " ").trim()
    if (clean.isEmpty()) return DictationInsertion(current, TextRange(start), truncated = false)

    val before = text.getOrNull(start - 1)
    val after = text.getOrNull(end)
    val spaceBefore =
        before != null && !before.isWhitespace() && before !in OPENING_MARKS && clean[0] !in CLOSING_PUNCTUATION
    val spaceAfter = after != null && after.isLetterOrDigit()
    val extra = (if (spaceBefore) 1 else 0) + (if (spaceAfter) 1 else 0)

    var truncated = false
    if (maxChars != null) {
        val room = maxChars - (text.length - (end - start)) - extra
        if (room < clean.length) {
            truncated = true
            var cut = clean.take(maxOf(room, 0))
            if (room >= 0 && room < clean.length && !clean[room].isWhitespace()) {
                // The cut falls inside a word: go back to the previous one.
                cut = cut.substring(0, cut.indexOfLast { it.isWhitespace() }.coerceAtLeast(0))
            }
            clean = cut.trimEnd()
            if (clean.isEmpty()) return DictationInsertion(current, TextRange(start), truncated = true)
        }
    }

    val from = start + if (spaceBefore) 1 else 0
    val to = from + clean.length
    val caret = to + if (spaceAfter) 1 else 0
    val result =
        buildString {
            append(text, 0, start)
            if (spaceBefore) append(' ')
            append(clean)
            if (spaceAfter) append(' ')
            append(text, end, text.length)
        }
    return DictationInsertion(TextFieldValue(result, TextRange(caret)), TextRange(from, to), truncated)
}

/**
 * The one undo step of a dictation (dictation.md section 5): [before] is the field as it was, [after] what the insertion
 * made of it. Compose's text field keeps no undo for values set from outside, so the field remembers this one step.
 */
data class DictationUndo(
    val before: TextFieldValue,
    val after: TextFieldValue,
) {
    /**
     * The whole insertion undone at once: [before] again, when [current] still has the text the insertion produced (only
     * the caret may have moved). Null once the learner edited: the step is over and the keyboard's own undo is not ours.
     */
    fun undo(current: TextFieldValue): TextFieldValue? = before.takeIf { current.text == after.text }
}

/**
 * Paints [range] (the dictated text) with [color] as a background, without changing the text or its offsets. A null,
 * empty or out-of-range [range] is no transformation. A static change: nothing animates, so reduced motion is the same.
 */
fun dictationHighlight(
    range: TextRange?,
    color: Color,
): VisualTransformation {
    if (range == null || range.collapsed) return VisualTransformation.None
    return VisualTransformation { text ->
        val start = range.min.coerceIn(0, text.length)
        val end = range.max.coerceIn(start, text.length)
        if (start == end) {
            TransformedText(text, OffsetMapping.Identity)
        } else {
            val painted =
                buildAnnotatedString {
                    append(text)
                    addStyle(SpanStyle(background = color), start, end)
                }
            TransformedText(painted, OffsetMapping.Identity)
        }
    }
}
