package com.teachme.sdui.logic

import com.teachme.sdui.model.Block
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose

/** "Quasi" counts as failed in strict purposes: the fixed line says how (open_answer.md section S4). */
enum class StrictPartial { Review, Retry }

/** Where the socratic follow-up loop of an `open_answer` applies (open_answer.md section S2). */
object OpenLoop {
    /**
     * Only a `practice` open answer of a lesson with `tutoring_mode = socratic` has follow-ups. The purpose defaults to
     * practice, so the lesson's mode is what keeps every standard lesson exactly as it was.
     */
    fun applies(
        block: Block,
        socratic: Boolean,
    ): Boolean = socratic && block is OpenAnswer && block.purpose == OpenAnswerPurpose.Practice

    /**
     * A surprise check of a socratic lesson: one attempt, never a follow-up, and one neutral line after the answer
     * (open_answer.md section S3). Standard lessons keep drawing every purpose as they always did.
     */
    fun isSurpriseCheck(
        block: Block,
        socratic: Boolean,
    ): Boolean = socratic && block is OpenAnswer && block.purpose == OpenAnswerPurpose.SurpriseCheck

    /** Which fixed line a strict `partial` gets under the panel (open_answer.md section S4), or none. Purpose decides, not the mode. */
    fun strictPartial(block: Block): StrictPartial? =
        if (block !is OpenAnswer) {
            null
        } else {
            when (block.purpose) {
                OpenAnswerPurpose.SurpriseCheck, OpenAnswerPurpose.Assessment -> StrictPartial.Review
                OpenAnswerPurpose.Integrated -> StrictPartial.Retry
                else -> null
            }
        }

    /**
     * The block is drawn as a conversation: turns, then the follow-up, the explanation or the closing state. False for the
     * first attempt without a follow-up, which is drawn as any open answer.
     */
    fun isThread(
        block: Block,
        socratic: Boolean,
        state: ExerciseState,
    ): Boolean = applies(block, socratic) && (state.turns.isNotEmpty() || state.followUp != null || state.explained)

    /**
     * A wrong verdict with no follow-up and no explanation on an attempt that must have one (state L7): it cannot happen
     * by contract, and is drawn as a registered answer instead of a verdict without the way forward.
     */
    fun isMissingFollowUp(
        block: Block,
        socratic: Boolean,
        state: ExerciseState,
    ): Boolean =
        applies(block, socratic) &&
            state.graded &&
            state.outcome != Outcome.Correct &&
            state.followUp == null &&
            !state.explained &&
            state.openAttempt < ExerciseReducers.MAX_OPEN_ATTEMPTS
}
