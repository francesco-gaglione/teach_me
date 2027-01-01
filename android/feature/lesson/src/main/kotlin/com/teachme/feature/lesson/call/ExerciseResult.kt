package com.teachme.feature.lesson.call

import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.logic.Rating
import com.teachme.sdui.model.Block
import com.teachme.sdui.model.Exercise
import com.teachme.sdui.model.Flashcard

/** The `outcome` word of an [ExerciseResult] message (`calls.md` section 6.1). */
enum class ExerciseResultOutcome(
    val wire: String,
) {
    Correct("correct"),
    Partial("partial"),
    Wrong("wrong"),
    Pending("pending"),
}

/** The final outcome of the learner on the exercise the call is paused on (`calls.md` section 6.1). */
data class ExerciseResult(
    val outcome: ExerciseResultOutcome,
    /** `grade.feedback` of the attempt; empty when there is none (local correction, pending). */
    val feedback: String = "",
)

private fun Outcome.toResultOutcome() =
    when (this) {
        Outcome.Correct -> ExerciseResultOutcome.Correct
        Outcome.Partial -> ExerciseResultOutcome.Partial
        Outcome.Incorrect -> ExerciseResultOutcome.Wrong
    }

/** `lessons.md` section 5: again is incorrect, hard is partial, good and easy are correct. */
private fun Rating.toResultOutcome() =
    when (this) {
        Rating.Again -> ExerciseResultOutcome.Wrong
        Rating.Hard -> ExerciseResultOutcome.Partial
        Rating.Good, Rating.Easy -> ExerciseResultOutcome.Correct
    }

/**
 * The final result a block of [blockType] already holds, or null when there is none: a flashcard's rating, the verdict
 * of a submitted open answer, otherwise the latest check. An open answer takes no new attempt, so a submitted one
 * without a verdict (grade pending, refused or missing) is [ExerciseResultOutcome.Pending]; only one still evaluating or
 * awaiting a follow-up has no result, since a pause on it can end.
 */
fun finalOutcome(
    blockType: String,
    state: ExerciseState,
): ExerciseResultOutcome? =
    when (blockType) {
        "flashcard" -> state.rating?.toResultOutcome()
        "open_answer" ->
            if (!state.submitted || state.evaluating || state.awaitingFollowUp) {
                null
            } else {
                state.outcome?.toResultOutcome() ?: ExerciseResultOutcome.Pending
            }
        else -> state.outcome?.toResultOutcome()
    }

/**
 * Whether a block that has a final result takes a new attempt: the app's retry rule
 * ([ExerciseReducers.canRetry]), except that a flashcard can be rated again ("Cambia") until its section is [locked].
 */
fun canTakeNewAttempt(
    block: Block,
    state: ExerciseState,
    locked: Boolean,
): Boolean =
    when (block) {
        is Flashcard -> !locked
        is Exercise -> ExerciseReducers.canRetry(block, state, locked)
        else -> false
    }

/**
 * The final outcome of the learner on a block of [blockType] during a pause, or null while it is not final yet
 * (`calls.md` section 6.1). [baseline] is the exercise state when the pause began: what was answered before is never
 * reported. Final means: a new attempt that is correct, pending, or incorrect/partial without a Socratic follow-up. An
 * attempt that is still being graded, or whose grade asks for a follow-up, is not final. [ratingReopened] says that a
 * flashcard's rating was open again ("Cambia") at some point of the pause: closing it then answers, also unchanged.
 */
fun pausedResult(
    blockType: String,
    baseline: ExerciseState,
    current: ExerciseState,
    ratingReopened: Boolean = false,
): ExerciseResult? =
    when (blockType) {
        // The rating is the attempt; a rating given again is not sent to the server but still answers the teacher.
        "flashcard" ->
            current.rating
                ?.takeIf { it != baseline.rating || (ratingReopened && !current.ratingOpen) }
                ?.let { ExerciseResult(it.toResultOutcome()) }
        "open_answer" -> openResult(baseline, current)
        else ->
            if (current.attempts > baseline.attempts && current.checked) {
                current.outcome?.let { ExerciseResult(it.toResultOutcome()) }
            } else {
                null
            }
    }

private fun openResult(
    baseline: ExerciseState,
    current: ExerciseState,
): ExerciseResult? {
    // An attempt still being graded when the pause began is the one the pause waits for.
    val isNewAttempt =
        baseline.evaluating ||
            current.openAttempt > baseline.openAttempt ||
            (current.submitted && !baseline.submitted)
    return when {
        !isNewAttempt || !current.submitted || current.evaluating -> null
        current.graded ->
            if (current.awaitingFollowUp) {
                null
            } else {
                ExerciseResult(current.outcome!!.toResultOutcome(), current.feedback.orEmpty())
            }
        // Saved but not graded (pending on the server, only queued, or refused): the app does not wait for a late grade.
        else -> ExerciseResult(ExerciseResultOutcome.Pending)
    }
}

/** Most characters of the feedback that go into the message (`calls.md` section 6.1). */
internal const val EXERCISE_RESULT_FEEDBACK_MAX = 500

/**
 * `[exercise_result] block=<id> outcome=<word> feedback="<text>"` (`calls.md` section 6.1). Line breaks become a space,
 * `\` and `"` are escaped, then the escaped text is cut at a word to at most [EXERCISE_RESULT_FEEDBACK_MAX]
 * characters (never in the middle of an escape).
 */
fun formatExerciseResult(
    blockId: String,
    result: ExerciseResult,
): String {
    val plain = result.feedback.replace(LineBreaks, " ").trim()
    val escaped = cutAtWord(plain.replace("\\", "\\\\").replace("\"", "\\\""), EXERCISE_RESULT_FEEDBACK_MAX)
    return "[exercise_result] block=$blockId outcome=${result.outcome.wire} feedback=\"$escaped\""
}

private val LineBreaks = Regex("\\r\\n|[\\r\\n]")

private fun cutAtWord(
    text: String,
    max: Int,
): String {
    if (text.length <= max) return text
    if (text[max].isWhitespace()) return text.substring(0, max).trimEnd()
    val head = text.substring(0, max)
    val space = head.indexOfLast { it.isWhitespace() }
    if (space > 0) return head.substring(0, space).trimEnd()
    // One word longer than the limit: a hard cut, not in the middle of a surrogate pair.
    val hard = if (head.last().isHighSurrogate()) head.dropLast(1) else head
    // Do not leave half an escape: an odd run of backslashes at the end would escape the closing quote.
    val run = hard.takeLastWhile { it == '\\' }.length
    return if (run % 2 == 1) hard.dropLast(1) else hard
}
