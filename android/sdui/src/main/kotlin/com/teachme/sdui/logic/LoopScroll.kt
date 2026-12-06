package com.teachme.sdui.logic

import kotlin.math.max

/** Where the lesson list scrolls around a follow-up or a question field (open_answer.md S2.6, assessment-lessons.md 2). Pure. */
object LoopScroll {
    /**
     * The y (same space as the inputs) to bring to the top of the visible area when the follow-up field is reached. On a
     * wide screen the top of the turn when eyebrow, question, field and "Invia" fit; otherwise the field with one line of the
     * question above it. On a compact screen with the keyboard open ([imeOpen]) always the field with the last two lines of
     * the question above it (S2.6b: never the top of the turn); with the keyboard closed the wide rule holds.
     */
    fun followUpTarget(
        turnTop: Float,
        turnHeight: Float,
        fieldTop: Float,
        lineHeight: Float,
        visibleHeight: Float,
        compact: Boolean,
        imeOpen: Boolean = true,
    ): Float {
        val phoneWithKeyboard = compact && imeOpen
        if (!phoneWithKeyboard && turnHeight <= visibleHeight) return turnTop
        val lines = if (phoneWithKeyboard) QUESTION_LINES_COMPACT else QUESTION_LINES_WIDE
        return max(turnTop, fieldTop - lines * lineHeight)
    }

    /** The field of a question step, with the last [lines] lines of the question above it (0: the field and what follows). */
    fun fieldTarget(
        fieldTop: Float,
        lineHeight: Float,
        lines: Int,
    ): Float = fieldTop - lines * lineHeight

    /** How far the list must scroll (positive: forward) to bring [anchorTop] [gap] below the top of the viewport. */
    fun scrollDelta(
        anchorTop: Float,
        viewportTop: Float,
        gap: Float,
    ): Float = anchorTop - (viewportTop + gap)

    /** The part of a viewport of [height] that the keyboard does not cover: [viewportBottom] against the top of the IME. */
    fun visibleHeight(
        viewportTop: Float,
        viewportBottom: Float,
        windowHeight: Float,
        imeHeight: Float,
    ): Float = (minOf(viewportBottom, windowHeight - imeHeight) - viewportTop).coerceAtLeast(0f)

    const val QUESTION_LINES_WIDE = 1
    const val QUESTION_LINES_COMPACT = 2
}
