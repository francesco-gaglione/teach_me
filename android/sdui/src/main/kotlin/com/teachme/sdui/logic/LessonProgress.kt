package com.teachme.sdui.logic

import com.teachme.sdui.model.Exercise

/** Lookup of what the learner did, by block id. */
typealias ExerciseLookup = (String) -> ExerciseState

/** Unlocking and progress rules of docs/design/screens/lesson.md section 5. Pure. */
object LessonProgress {
    /**
     * The exercise counts as done for "Continua". In a socratic lesson a practice `open_answer` is not done while its
     * follow-up loop is open: a grade is awaited or a follow-up is waiting for an answer (open_answer.md sections S2.3
     * and S2.6). A registered (pending or queued) answer is done: a failure is not the learner's fault.
     */
    fun isDone(
        exercise: Exercise,
        state: ExerciseState,
        socratic: Boolean = false,
    ): Boolean = state.done && !(OpenLoop.applies(exercise, socratic) && (state.evaluating || state.awaitingFollowUp))

    /** Required exercises of [section] that still wait for an answer, in reading order. */
    fun missing(
        section: Section,
        states: ExerciseLookup,
    ): List<Exercise> = missing(section, false, states)

    /** [missing] for a lesson with the given `tutoring_mode` (see [isDone]). */
    fun missing(
        section: Section,
        socratic: Boolean,
        states: ExerciseLookup,
    ): List<Exercise> = section.requiredExercises.filter { !isDone(it, states(it.id), socratic) }

    /** "Continua" is unlocked when no required exercise is missing. A wrong answer counts. */
    fun isUnlocked(
        section: Section,
        states: ExerciseLookup,
    ): Boolean = isUnlocked(section, false, states)

    /** [isUnlocked] for a lesson with the given `tutoring_mode` (see [isDone]). */
    fun isUnlocked(
        section: Section,
        socratic: Boolean,
        states: ExerciseLookup,
    ): Boolean = missing(section, socratic, states).isEmpty()

    /**
     * Progress bar value 0..1: `(k - 1 + e/E) / N` with `k` the number of the current section, `E` its
     * required exercises, `e` those answered (0 when E = 0). 1 once the lesson is completed.
     */
    fun value(
        sections: LessonSections,
        current: Section,
        states: ExerciseLookup,
        completed: Boolean,
        socratic: Boolean = false,
    ): Float {
        if (completed) return 1f
        val n = sections.numberedCount
        if (n == 0) return 0f
        val k = current.number ?: 0
        val required = current.requiredExercises
        val fraction =
            if (required.isEmpty()) {
                0f
            } else {
                required.count { isDone(it, states(it.id), socratic) }.toFloat() /
                    required.size
            }
        return ((k - 1 + fraction) / n).coerceIn(0f, 1f)
    }

    /** True for the sections the learner already passed with "Continua": their exercises are read-only. */
    fun isLocked(
        sectionIndex: Int,
        revealedCount: Int,
    ): Boolean = sectionIndex < revealedCount - 1
}
