package com.teachme.feature.lesson.call

import com.teachme.core.model.AttemptOutcome

/** What the call needs to know about a block of the open lesson. */
data class CallBlockInfo(
    /** The block `type` of `sdui.md`. */
    val type: String,
    /** The outcome of the learner's last attempt on the block; null when there is none. */
    val lastOutcome: AttemptOutcome?,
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
}
