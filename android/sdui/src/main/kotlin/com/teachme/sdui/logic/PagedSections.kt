package com.teachme.sdui.logic

import com.teachme.core.model.LessonKind
import com.teachme.sdui.model.Exercise
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.model.OpenAnswer

/**
 * The paged presentation of a diagnostic or assessment lesson (assessment-lessons.md section 2): the document is
 * only a title and open answers, so the section model would give one long section. Here step 0 is the introduction
 * (the blocks that are not exercises, the app draws its own panel) and every exercise is a step of its own, numbered
 * from 1 (`Section.number` is the "k" of "Domanda k di N"). A local rule: nothing changes in the contract.
 */
object PagedSections {
    /** True for the kinds that use the paged presentation. */
    fun applies(kind: LessonKind): Boolean = kind != LessonKind.Lesson

    fun build(document: LessonDocument): LessonSections {
        val blocks = SectionBuilder.display(document.blocks)
        val sections = mutableListOf<Section>()
        sections += Section(0, null, null, blocks.filter { it !is Exercise })
        blocks.filterIsInstance<Exercise>().forEachIndexed { i, exercise ->
            sections += Section(index = i + 1, number = i + 1, title = null, items = listOf(exercise))
        }
        return LessonSections(sections)
    }
}

/** What the app holds back in a branch or final assessment (assessment-lessons.md section 4, decision 8). */
object AssessmentHold {
    /** The kinds whose verdicts and feedback are held until the last question is sent. */
    fun holds(kind: LessonKind): Boolean = kind == LessonKind.BranchAssessment || kind == LessonKind.FinalAssessment

    /**
     * Held while some question has no attempt, sent or only in the local queue (both are `submitted`). Derived, never
     * stored: reopening the lesson before the last question gives the same answer, whatever the backend graded meanwhile.
     */
    fun held(
        sections: LessonSections,
        states: ExerciseLookup,
    ): Boolean =
        sections.sections
            .flatMap { it.exercises }
            .filterIsInstance<OpenAnswer>()
            .any { !states(it.id).submitted }
}
