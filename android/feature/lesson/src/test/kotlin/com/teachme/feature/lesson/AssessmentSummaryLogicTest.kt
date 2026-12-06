package com.teachme.feature.lesson

import com.teachme.core.model.AssessmentResult
import com.teachme.core.model.AssessmentStatus
import com.teachme.core.model.LessonKind
import com.teachme.sdui.logic.ExerciseReducers
import com.teachme.sdui.logic.ExerciseState
import com.teachme.sdui.logic.LessonSections
import com.teachme.sdui.logic.Outcome
import com.teachme.sdui.logic.Section
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant

class AssessmentSummaryLogicTest {
    private val sections =
        LessonSections(
            listOf(
                Section(
                    0,
                    null,
                    null,
                    listOf(
                        OpenAnswer("q1", question = "Uno?", purpose = OpenAnswerPurpose.Assessment, skill = "own"),
                        OpenAnswer("q2", question = "Due?", purpose = OpenAnswerPurpose.Assessment, skill = "ref"),
                        OpenAnswer("q3", question = "Tre?", purpose = OpenAnswerPurpose.Assessment),
                        OpenAnswer("p", question = "Problema?", purpose = OpenAnswerPurpose.Integrated),
                    ),
                ),
            ),
        )

    private fun answered(
        outcome: Outcome?,
        first: Outcome? = outcome,
        feedback: String? = "f",
    ) = ExerciseState(
        submitted = true,
        outcome = outcome,
        firstOutcome = first,
        feedback = feedback,
        texts = mapOf(ExerciseReducers.ANSWER_KEY to "risposta"),
    )

    @Test fun `one row per question in document order, unanswered ones fail`() {
        val states =
            mapOf("q1" to answered(Outcome.Correct), "q2" to answered(Outcome.Partial))
        val rows = assessmentRows(sections, { states[it] ?: ExerciseState() }, integratedPassed = null)
        assertEquals(listOf("q1", "q2", "q3"), rows.map { it.blockId })
        assertEquals(
            listOf(AssessmentVerdict.Correct, AssessmentVerdict.Review, AssessmentVerdict.Review),
            rows.map { it.verdict },
        )
        assertEquals(listOf(1, 2, 3), rows.map { it.number })
        assertEquals("own", rows[0].skillKey)
        assertNull(rows[2].skillKey)
    }

    @Test fun `only the first attempt counts`() {
        val states = mapOf("q1" to answered(Outcome.Correct, first = Outcome.Incorrect))
        val rows = assessmentRows(sections, { states[it] ?: ExerciseState() }, null)
        assertEquals(AssessmentVerdict.Review, rows.first().verdict)
    }

    @Test fun `the integrated problem is a row only when the backend says so, never read from the attempt`() {
        val states = mapOf("p" to answered(Outcome.Correct))
        assertTrue(assessmentRows(sections, { states[it] ?: ExerciseState() }, null).none { it.integrated })
        val failed = assessmentRows(sections, { states[it] ?: ExerciseState() }, integratedPassed = false).last()
        assertTrue(failed.integrated)
        assertEquals(4, failed.number)
        assertEquals(AssessmentVerdict.Review, failed.verdict)
        val passed = assessmentRows(sections, { ExerciseState() }, integratedPassed = true).last()
        assertEquals(AssessmentVerdict.Correct, passed.verdict)
    }

    @Test fun `a pending answer is neither right nor wrong`() {
        val states = mapOf("q1" to answered(null, feedback = null).copy(serverPending = true))
        assertEquals(
            AssessmentVerdict.Pending,
            assessmentRows(sections, {
                states[it] ?: ExerciseState()
            }, null).first().verdict,
        )
    }

    @Test fun `the review list keeps the question, the answer, the verdict and the feedback of answered questions`() {
        val states =
            mapOf(
                "q1" to answered(Outcome.Correct, feedback = "Bene."),
                "q2" to answered(Outcome.Incorrect, feedback = "No."),
            )
        val list = reviewedAnswers(sections, { states[it] ?: ExerciseState() })
        assertEquals(listOf("q1", "q2"), list.map { it.blockId })
        assertEquals("Uno?", list[0].question)
        assertEquals("risposta", list[0].answer)
        assertEquals(AssessmentVerdict.Review, list[1].verdict)
        assertEquals("No.", list[1].feedback)
    }

    @Test fun `the placement lists the skills of the lesson or else the skills of its branch`() {
        val map = sampleTreeMap()
        assertEquals(listOf("ref", "life"), placedSkills(map, listOf("ref", "life"), "types").map { it.key })
        assertEquals(listOf("traits", "generics"), placedSkills(map, emptyList(), "types").map { it.key })
        assertTrue(placedSkills(map, emptyList(), null).isEmpty())
        assertEquals("Ownership e borrowing", map.skillName("own"))
        assertNull(map.skillName("missing"))
        assertEquals("Tipi e tratti", map.branchName("types"))
    }

    @Test fun `the final assessment time is read only while it is ahead`() {
        val map = sampleTreeMap()
        val now = Instant.parse("2026-12-06T10:00:00Z")
        assertNull(map.finalAvailableAt(now))
        val later =
            map.copy(
                finalAssessment =
                    com.teachme.core.model.FinalAssessment(
                        com.teachme.core.model.FinalAssessmentStatus.Cooldown,
                        now.plusSeconds(3600),
                    ),
            )
        assertEquals(now.plusSeconds(3600), later.finalAvailableAt(now))
        assertNull(later.finalAvailableAt(now.plusSeconds(7200)))
    }

    @Test fun `the hero waits for the job, the skills and the result, and never shows half of them`() {
        val loaded = SummarySkills.Loaded(sampleTreeMap())
        val passed = AssessmentResult(AssessmentStatus.Passed)
        val failed = AssessmentResult(AssessmentStatus.Failed, listOf("own"), false)
        val diag = LessonKind.Diagnostic
        val branch = LessonKind.BranchAssessment
        assertEquals(AssessmentHero.Progress, assessmentHero(diag, false, null, loaded))
        assertEquals(AssessmentHero.Progress, assessmentHero(diag, true, null, SummarySkills.Idle))
        assertEquals(AssessmentHero.Progress, assessmentHero(diag, true, null, SummarySkills.Loading))
        assertEquals(AssessmentHero.Placement, assessmentHero(diag, true, null, loaded))
        assertEquals(AssessmentHero.Placement, assessmentHero(diag, true, null, SummarySkills.Failed))
        // A result that is already there is not shown while the job runs.
        assertEquals(AssessmentHero.Progress, assessmentHero(branch, false, passed, loaded))
        // assessment_result is null until the assessing step succeeds: no "pending" status exists.
        assertEquals(AssessmentHero.Progress, assessmentHero(branch, true, null, loaded))
        assertEquals(AssessmentHero.Progress, assessmentHero(branch, true, passed, SummarySkills.Loading))
        assertEquals(AssessmentHero.Passed, assessmentHero(branch, true, passed, loaded))
        assertEquals(
            AssessmentHero.Failed,
            assessmentHero(LessonKind.FinalAssessment, true, failed, SummarySkills.Failed),
        )
    }
}
