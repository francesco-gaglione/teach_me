package com.teachme.feature.lesson.call

/** What the call needs to know about a block of the open lesson. */
data class CallBlockInfo(
    /** The block `type` of `sdui.md`. */
    val type: String,
    /** The final result already on the block ([finalOutcome]); null when there is none. */
    val lastOutcome: ExerciseResultOutcome?,
    /** The learner can still make a new attempt ([canTakeNewAttempt]): a pause on the block can end. */
    val canTakeNewAttempt: Boolean,
)

/**
 * The lesson view, as the call session sees it. Implemented by the lesson screen; every call comes from the session
 * and must be cheap (the tools return at once).
 */
interface CallLessonHost {
    /** `lessons.md` section 3: the lesson is `completed` (attempts are refused). */
    val lessonCompleted: Boolean

    /** The block with this id, or null when the lesson has none. */
    fun block(blockId: String): CallBlockInfo?

    /** Brings the block into view, switching step or page when it lives in one that is not shown. Does not wait. */
    fun bringIntoView(blockId: String)

    /**
     * The call is about to pause on [blockId] (`calls.md` section 6.1): snapshot the exercise now, so an attempt that
     * lands right after the pause is never absorbed into the baseline. Called before the paused state is published.
     */
    fun onPauseStarted(blockId: String) {}
}
