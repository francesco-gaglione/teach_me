package com.teachme.sdui.logic

import org.junit.Assert.assertEquals
import org.junit.Test

/** The scroll targets of open_answer.md S2.6 and assessment-lessons.md 2, 7b. Positions in px, lines of 30 px. */
class LoopScrollTest {
    private val line = 30f

    @Test fun `on a wide screen the top of the turn is the target when the turn fits the free height`() {
        val target =
            LoopScroll.followUpTarget(
                turnTop = 900f,
                turnHeight = 330f,
                fieldTop = 1100f,
                lineHeight = line,
                visibleHeight = 400f,
                compact = false,
            )
        assertEquals(900f, target, 0f)
    }

    @Test fun `on a wide screen a turn taller than the free height shows the field and one line above`() {
        val target = LoopScroll.followUpTarget(900f, 450f, 1100f, line, 400f, compact = false)
        assertEquals(1070f, target, 0f)
    }

    @Test fun `on a phone it is always the field with the last two lines above, never the top of the turn`() {
        assertEquals(1040f, LoopScroll.followUpTarget(900f, 100f, 1100f, line, 400f, compact = true), 0f)
    }

    @Test fun `a phone with the keyboard closed follows the wide rule and the turn that fits is not cut`() {
        assertEquals(
            900f,
            LoopScroll.followUpTarget(900f, 330f, 1100f, line, 700f, compact = true, imeOpen = false),
            0f,
        )
    }

    @Test fun `the target never goes above the top of the turn`() {
        assertEquals(900f, LoopScroll.followUpTarget(900f, 450f, 910f, line, 400f, compact = true), 0f)
    }

    @Test fun `a question step keeps lines of the question above the field, the integrated problem none`() {
        assertEquals(1040f, LoopScroll.fieldTarget(1100f, line, 2), 0f)
        assertEquals(1100f, LoopScroll.fieldTarget(1100f, line, 0), 0f)
    }

    @Test fun `the panel goes 24 dp under the top bar`() {
        // Anchor 1000 px down, the list starts at 100, the gap is 24 dp = 72 px: scroll forward 828.
        assertEquals(828f, LoopScroll.scrollDelta(1000f, 100f, 72f), 0f)
        assertEquals(-50f, LoopScroll.scrollDelta(122f, 100f, 72f), 0f)
    }

    @Test fun `the keyboard takes its part of the list`() {
        assertEquals(400f, LoopScroll.visibleHeight(56f, 800f, 800f, 344f), 0f)
        assertEquals(744f, LoopScroll.visibleHeight(56f, 800f, 800f, 0f), 0f)
        assertEquals(0f, LoopScroll.visibleHeight(56f, 800f, 800f, 900f), 0f)
    }
}
