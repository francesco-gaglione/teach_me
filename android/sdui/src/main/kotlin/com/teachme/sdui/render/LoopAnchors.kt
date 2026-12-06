package com.teachme.sdui.render

import androidx.compose.ui.layout.LayoutCoordinates
import androidx.compose.ui.layout.boundsInRoot

/**
 * Where the parts of an open answer are on screen, reported by the blocks and read by the lesson list to scroll to them. The
 * list owns the scrolling; the blocks only hand over their layout coordinates, read at the moment of the scroll (a position
 * stored earlier would be stale after a drag). Not state: reading it never recomposes.
 */
class LoopAnchors {
    class Entry {
        var panel: LayoutCoordinates? = null
        var turn: LayoutCoordinates? = null
        var fieldBox: LayoutCoordinates? = null
        var lineHeight: Float = Float.NaN

        val panelTop: Float get() = panel.topOrNaN()
        val turnTop: Float get() = turn.topOrNaN()
        val fieldTop: Float get() = fieldBox.topOrNaN()
        val turnHeight: Float get() =
            turn
                ?.takeIf { it.isAttached }
                ?.size
                ?.height
                ?.toFloat() ?: Float.NaN
    }

    private val entries = HashMap<String, Entry>()

    fun entry(blockId: String): Entry = entries.getOrPut(blockId) { Entry() }

    /** Forgets every entry (the lesson screen left): no coordinates of detached nodes are kept. */
    fun clear() = entries.clear()

    /** The answer of [blockId] was just graded and the loop goes on (a follow-up or the explanation): the list scrolls to the panel. */
    var onGraded: (blockId: String) -> Unit = {}

    /** The field of [blockId] got focus: [lines] lines of its question stay above it (kind of step: see the host). */
    var onFieldFocused: (blockId: String, lines: Int, followUp: Boolean) -> Unit = { _, _, _ -> }
}

private fun LayoutCoordinates?.topOrNaN(): Float = if (this != null && isAttached) boundsInRoot().top else Float.NaN
