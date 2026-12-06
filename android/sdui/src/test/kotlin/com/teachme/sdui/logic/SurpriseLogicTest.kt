package com.teachme.sdui.logic

import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SurpriseLogicTest {
    private fun block(purpose: OpenAnswerPurpose) = OpenAnswer("oa", question = "?", purpose = purpose)

    @Test fun `only a socratic surprise check has the neutral line`() {
        assertTrue(OpenLoop.isSurpriseCheck(block(OpenAnswerPurpose.SurpriseCheck), true))
        assertFalse(OpenLoop.isSurpriseCheck(block(OpenAnswerPurpose.SurpriseCheck), false))
        assertFalse(OpenLoop.isSurpriseCheck(block(OpenAnswerPurpose.Practice), true))
    }

    @Test fun `a surprise check never has a loop`() {
        val surprise = block(OpenAnswerPurpose.SurpriseCheck)
        assertFalse(OpenLoop.applies(surprise, true))
        val withFollowUp =
            ExerciseState(submitted = true, outcome = Outcome.Incorrect, feedback = "f", followUp = "Rilancio?")
        assertFalse(OpenLoop.isThread(surprise, true, withFollowUp))
        // A wrong verdict with no follow-up is not an anomaly here: the check is over.
        assertFalse(OpenLoop.isMissingFollowUp(surprise, true, withFollowUp.copy(followUp = null)))
        // The check counts as done as soon as it is answered, whatever the verdict.
        assertTrue(LessonProgress.isDone(surprise, withFollowUp.copy(attempts = 0), true))
    }

    @Test fun `strict lines by purpose`() {
        assertEquals(StrictPartial.Review, OpenLoop.strictPartial(block(OpenAnswerPurpose.SurpriseCheck)))
        assertEquals(StrictPartial.Review, OpenLoop.strictPartial(block(OpenAnswerPurpose.Assessment)))
        assertEquals(StrictPartial.Retry, OpenLoop.strictPartial(block(OpenAnswerPurpose.Integrated)))
        assertNull(OpenLoop.strictPartial(block(OpenAnswerPurpose.Practice)))
        assertNull(OpenLoop.strictPartial(block(OpenAnswerPurpose.Diagnostic)))
    }

    @Test fun `the strict line does not depend on the tutoring mode`() {
        // Assessment lessons of a standard Topic behave the same: the purpose decides (assessment-lessons.md section 7).
        assertEquals(StrictPartial.Review, OpenLoop.strictPartial(block(OpenAnswerPurpose.Assessment)))
        assertEquals(StrictPartial.Retry, OpenLoop.strictPartial(block(OpenAnswerPurpose.Integrated)))
        assertFalse(OpenLoop.isSurpriseCheck(block(OpenAnswerPurpose.SurpriseCheck), false))
    }

    @Test fun `a strict partial is a row to review in the recap`() {
        val section = Section(0, null, null, listOf(block(OpenAnswerPurpose.SurpriseCheck)))
        val state =
            ExerciseState(
                submitted = true,
                outcome = Outcome.Partial,
                feedback = "f",
                texts = mapOf(ExerciseReducers.ANSWER_KEY to "a"),
            )
        val summary = SummaryBuilder.build(LessonSections(listOf(section)), states = { state })
        assertEquals(OpenStatus.Review, summary.openAnswers.single().status)
        assertEquals(1, summary.toReview.size)
    }
}
