package com.teachme.feature.lesson.call

import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.logic.Rating
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ExerciseResultTest {
    private val none = ExerciseState()

    private fun checked(
        outcome: Outcome,
        attempts: Int = 1,
    ) = ExerciseState(attempts = attempts, checked = true, outcome = outcome)

    private fun result(
        outcome: ExerciseResultOutcome,
        feedback: String = "",
    ) = ExerciseResult(outcome, feedback)

    @Test
    fun closedExerciseReportsTheFirstCheckDuringThePause() {
        assertEquals(
            result(ExerciseResultOutcome.Wrong),
            pausedResult("quiz_single", none, checked(Outcome.Incorrect)),
        )
        assertEquals(
            result(ExerciseResultOutcome.Partial),
            pausedResult("fill_blank", none, checked(Outcome.Partial)),
        )
        assertEquals(
            result(ExerciseResultOutcome.Correct),
            pausedResult("order_steps", none, checked(Outcome.Correct)),
        )
    }

    @Test
    fun nothingBeforeAnAttemptAndNothingForAttemptsMadeBeforeThePause() {
        assertNull(pausedResult("quiz_single", none, none.copy(selection = listOf("a"))))
        val before = checked(Outcome.Incorrect)
        assertNull(pausedResult("quiz_multi", before, before))
        // Retry opened but not checked yet.
        assertNull(pausedResult("quiz_multi", before, before.copy(checked = false, outcome = null)))
        assertEquals(
            result(ExerciseResultOutcome.Correct),
            pausedResult("quiz_multi", before, checked(Outcome.Correct, attempts = 2)),
        )
    }

    @Test
    fun flashcardRatingMapsToAnOutcome() {
        assertNull(pausedResult("flashcard", none, none.copy(revealed = true)))
        assertEquals(
            result(ExerciseResultOutcome.Wrong),
            pausedResult("flashcard", none, none.copy(rating = Rating.Again)),
        )
        assertEquals(
            result(ExerciseResultOutcome.Partial),
            pausedResult("flashcard", none, none.copy(rating = Rating.Hard)),
        )
        assertEquals(
            result(ExerciseResultOutcome.Correct),
            pausedResult("flashcard", none, none.copy(rating = Rating.Easy)),
        )
    }

    private val sent = none.copy(submitted = true, evaluating = true)

    private fun graded(
        outcome: Outcome,
        followUp: String? = null,
        attempt: Int = 1,
    ) = none.copy(
        submitted = true,
        outcome = outcome,
        feedback = "Note.",
        followUp = followUp,
        openAttempt = attempt,
    )

    @Test
    fun openAnswerWaitsForTheGrade() {
        assertNull(pausedResult("open_answer", none, sent))
        assertEquals(
            result(ExerciseResultOutcome.Wrong, "Note."),
            pausedResult("open_answer", none, graded(Outcome.Incorrect)),
        )
        assertEquals(
            result(ExerciseResultOutcome.Correct, "Note."),
            pausedResult("open_answer", none, graded(Outcome.Correct)),
        )
    }

    @Test
    fun aFollowUpIsNotFinalButItsAnswerIs() {
        val withFollowUp = graded(Outcome.Partial, followUp = "Why?")
        assertNull(pausedResult("open_answer", none, withFollowUp))
        // The pause began on an answer that already had a follow-up: the learner answers it.
        assertNull(pausedResult("open_answer", withFollowUp, withFollowUp))
        assertNull(pausedResult("open_answer", withFollowUp, withFollowUp.copy(openAttempt = 2, evaluating = true)))
        assertEquals(
            result(ExerciseResultOutcome.Correct, "Note."),
            pausedResult("open_answer", withFollowUp, graded(Outcome.Correct, attempt = 2)),
        )
    }

    @Test
    fun openAnswerNotGradedIsPending() {
        assertEquals(
            result(ExerciseResultOutcome.Pending),
            pausedResult("open_answer", none, sent.copy(evaluating = false, serverPending = true)),
        )
        assertEquals(
            result(ExerciseResultOutcome.Pending),
            pausedResult("open_answer", none, sent.copy(evaluating = false)),
        )
        assertEquals(
            result(ExerciseResultOutcome.Pending),
            pausedResult("open_answer", none, sent.copy(evaluating = false, notEvaluable = true)),
        )
    }

    @Test
    fun theMessageHasTheTagBlockOutcomeAndFeedback() {
        assertEquals(
            "[exercise_result] block=q_derivative outcome=wrong feedback=\"You applied the power rule to the constant.\"",
            formatExerciseResult(
                "q_derivative",
                result(ExerciseResultOutcome.Wrong, "You applied the power rule to the constant."),
            ),
        )
        assertEquals(
            "[exercise_result] block=q1 outcome=pending feedback=\"\"",
            formatExerciseResult("q1", result(ExerciseResultOutcome.Pending)),
        )
    }

    @Test
    fun theFourOutcomesBecomeTheExactMessages() {
        fun message(state: ExerciseState) = formatExerciseResult("q1", pausedResult("open_answer", none, state)!!)
        assertEquals(
            "[exercise_result] block=q1 outcome=correct feedback=\"Note.\"",
            message(graded(Outcome.Correct)),
        )
        assertEquals(
            "[exercise_result] block=q1 outcome=partial feedback=\"Note.\"",
            message(graded(Outcome.Partial)),
        )
        assertEquals(
            "[exercise_result] block=q1 outcome=wrong feedback=\"Note.\"",
            message(graded(Outcome.Incorrect)),
        )
        assertEquals(
            "[exercise_result] block=q1 outcome=pending feedback=\"\"",
            message(sent.copy(evaluating = false, serverPending = true)),
        )
    }

    @Test
    fun feedbackIsEscapedAndOnOneLine() {
        val text = "Say \"x\" not a\\b.\nNext\r\nline\rend"
        assertEquals(
            "[exercise_result] block=b outcome=partial feedback=\"Say \\\"x\\\" not a\\\\b. Next line end\"",
            formatExerciseResult("b", result(ExerciseResultOutcome.Partial, text)),
        )
    }

    private fun feedbackOf(message: String) = message.substringAfter("feedback=\"").dropLast(1)

    @Test
    fun escapedFeedbackIsCutWithinTheLimitWithoutADanglingEscape() {
        for (text in listOf("a \"b\\ ".repeat(200), "\"".repeat(600), "\\".repeat(600), "x" + "\"".repeat(600))) {
            val cut = feedbackOf(formatExerciseResult("b", result(ExerciseResultOutcome.Wrong, text)))
            assertEquals(true, cut.length <= EXERCISE_RESULT_FEEDBACK_MAX)
            val trailing = cut.takeLastWhile { it == '\\' }.length
            assertEquals(0, trailing % 2)
            // Every quote inside is escaped.
            assertEquals(false, Regex("(?<!\\\\)(\\\\\\\\)*\"").containsMatchIn(cut))
        }
    }

    @Test
    fun longFeedbackIsCutAtAWordWithinTheLimit() {
        val text = "word ".repeat(200)
        val cut = feedbackOf(formatExerciseResult("b", result(ExerciseResultOutcome.Wrong, text)))
        assertEquals(true, cut.length <= EXERCISE_RESULT_FEEDBACK_MAX)
        assertEquals("word ".repeat(99) + "word", cut)
        // A boundary inside a word drops the whole word.
        val mid = "a".repeat(496) + " abcdefgh"
        assertEquals(
            "a".repeat(496),
            feedbackOf(formatExerciseResult("b", result(ExerciseResultOutcome.Wrong, mid))),
        )
        // Exactly at the limit: kept whole.
        val exact = "a".repeat(499) + " "
        assertEquals(
            "a".repeat(499),
            feedbackOf(formatExerciseResult("b", result(ExerciseResultOutcome.Wrong, exact + "tail"))),
        )
        // One word longer than the limit: hard cut.
        assertEquals(
            EXERCISE_RESULT_FEEDBACK_MAX,
            feedbackOf(formatExerciseResult("b", result(ExerciseResultOutcome.Wrong, "z".repeat(900)))).length,
        )
    }
}
