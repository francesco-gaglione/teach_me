package com.teachme.sdui.logic

import com.teachme.core.model.LessonKind
import com.teachme.sdui.model.Heading
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** The paged presentation and the held rule of assessment lessons (assessment-lessons.md sections 2 and 4). */
class PagedSectionsTest {
    private fun doc(purpose: OpenAnswerPurpose = OpenAnswerPurpose.Assessment) =
        LessonDocument(
            1,
            "Verifica",
            "",
            10,
            emptyList(),
            emptyList(),
            listOf<com.teachme.sdui.model.Block>(Heading("h1", level = 1, text = "Verifica")) +
                (1..3).map { OpenAnswer("q$it", question = "D$it?", purpose = purpose) },
        )

    @Test fun `the title is the introduction and every question is a numbered step`() {
        val sections = PagedSections.build(doc())
        assertEquals(4, sections.sections.size)
        assertNull(sections.sections[0].number)
        assertEquals(listOf(1, 2, 3), sections.sections.drop(1).map { it.number })
        assertEquals(3, sections.numberedCount)
        assertTrue(sections.sections.drop(1).all { it.exercises.size == 1 && it.requiredExercises.size == 1 })
    }

    @Test fun `an ordinary lesson keeps the section builder output`() {
        assertFalse(PagedSections.applies(LessonKind.Lesson))
        val document = doc()
        // One long introduction, no numbered section: what the document gave before this change.
        val sections = SectionBuilder.build(document)
        assertEquals(1, sections.sections.size)
        assertEquals(0, sections.numberedCount)
        assertTrue(
            listOf(
                LessonKind.Diagnostic,
                LessonKind.BranchAssessment,
                LessonKind.FinalAssessment,
            ).all(PagedSections::applies),
        )
    }

    @Test fun `held while some question has no attempt and released with the last one`() {
        val sections = PagedSections.build(doc())
        val answered = mutableSetOf<String>()

        fun held() = AssessmentHold.held(sections) { ExerciseState(submitted = it in answered) }
        assertTrue(held())
        answered += "q1"
        answered += "q2"
        assertTrue(held())
        // Whatever the order, the last attempt (even only queued) releases the verdicts.
        answered += "q3"
        assertFalse(held())
    }

    @Test fun `only assessments hold`() {
        assertTrue(AssessmentHold.holds(LessonKind.BranchAssessment))
        assertTrue(AssessmentHold.holds(LessonKind.FinalAssessment))
        assertFalse(AssessmentHold.holds(LessonKind.Diagnostic))
        assertFalse(AssessmentHold.holds(LessonKind.Lesson))
    }
}
