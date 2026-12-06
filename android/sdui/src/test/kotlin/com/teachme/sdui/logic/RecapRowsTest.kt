package com.teachme.sdui.logic

import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/** Recap rows of socratic practice (open_answer.md S2.9): no count of attempts anywhere. */
class RecapRowsTest {
    private fun summary(
        state: ExerciseState,
        socratic: Boolean,
        purpose: OpenAnswerPurpose = OpenAnswerPurpose.Practice,
    ): LessonSummary {
        val section = Section(0, null, null, listOf(OpenAnswer("oa", question = "Perché?", purpose = purpose)))
        return SummaryBuilder.build(LessonSections(listOf(section)), { state }, socratic)
    }

    private val graded = ExerciseState(submitted = true, outcome = Outcome.Correct, feedback = "ok")

    @Test fun `right at the first attempt stays Corretto`() {
        assertEquals(OpenStatus.Correct, summary(graded, true).openAnswers.single().status)
    }

    @Test fun `right after a follow-up is a row of its own`() {
        val s = summary(graded.copy(openAttempt = 2), socratic = true)
        assertEquals(OpenStatus.CorrectAfterFollowUp, s.openAnswers.single().status)
        assertTrue(s.toReview.isEmpty())
        val third = summary(graded.copy(openAttempt = 3), socratic = true)
        assertEquals(OpenStatus.CorrectAfterFollowUp, third.openAnswers.single().status)
    }

    @Test fun `an explained answer is Spiegato and is also listed to review`() {
        val state = graded.copy(outcome = Outcome.Incorrect, openAttempt = 4, explained = true)
        val s = summary(state, true)
        assertEquals(OpenStatus.Explained, s.openAnswers.single().status)
        assertEquals("oa", s.toReview.single().blockId)
    }

    @Test fun `a standard lesson never gets the socratic rows`() {
        assertEquals(OpenStatus.Correct, summary(graded.copy(openAttempt = 2), false).openAnswers.single().status)
        val state = graded.copy(outcome = Outcome.Incorrect, explained = true)
        assertEquals(OpenStatus.Review, summary(state, false).openAnswers.single().status)
    }

    @Test fun `only practice has a loop, so a surprise check is never after a follow-up`() {
        val s = summary(graded.copy(openAttempt = 2), true, OpenAnswerPurpose.SurpriseCheck)
        assertEquals(OpenStatus.Correct, s.openAnswers.single().status)
    }

    @Test fun `a wrong answer still waiting for its follow-up is a plain Review`() {
        val state = graded.copy(outcome = Outcome.Incorrect, followUp = "Rilancio?")
        assertEquals(OpenStatus.Review, summary(state, true).openAnswers.single().status)
    }
}
