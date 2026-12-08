package com.teachme.feature.lesson

import com.teachme.core.model.NextStepKind
import com.teachme.core.model.NextStepReason
import com.teachme.core.model.StepVia
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NextStepLogicTest {
    @Test
    fun `every pair of the table maps to its own row`() {
        val rows =
            mapOf(
                (NextStepKind.Wait to NextStepReason.SkillsGenerating) to StepRow.SkillsGenerating,
                (NextStepKind.ConfirmSkills to NextStepReason.SkillsToConfirm) to StepRow.ConfirmSkills,
                (NextStepKind.Reviews to NextStepReason.ReviewsDue) to StepRow.Reviews,
                (NextStepKind.Recheck to NextStepReason.RecheckDue) to StepRow.Recheck,
                (NextStepKind.Wait to NextStepReason.LessonGenerating) to StepRow.LessonGenerating,
                (NextStepKind.Completed to NextStepReason.AllDone) to StepRow.Completed,
                (NextStepKind.Diagnostic to NextStepReason.BranchStart) to StepRow.Diagnostic,
                (NextStepKind.Lesson to NextStepReason.SkillsBelowTarget) to StepRow.Lesson,
                (NextStepKind.BranchAssessment to NextStepReason.BranchReady) to StepRow.BranchAssessment,
                (NextStepKind.Wait to NextStepReason.AssessmentCooldown) to StepRow.Cooldown,
                (NextStepKind.FinalAssessment to NextStepReason.TopicReady) to StepRow.FinalAssessment,
                (NextStepKind.FinalAssessment to NextStepReason.NeedsRecheck) to StepRow.FinalAssessmentRecheck,
            )
        for ((pair, row) in rows) {
            val s = step(pair.first, pair.second)
            assertEquals("${pair.first}/${pair.second}", row, rowOf(s))
            assertTrue("${pair.first}/${pair.second} knows its reason", row.knowsReason(s))
        }
    }

    @Test
    fun `the estimate to confirm is the diagnostic row with the same sentence`() {
        val s = step(NextStepKind.Diagnostic, NextStepReason.EstimatesToConfirm, BOTH_WAYS)
        assertEquals(StepRow.Diagnostic, rowOf(s))
        assertTrue(rowOf(s).knowsReason(s))
    }

    @Test
    fun `a pair not in the table keeps the row of the kind and gets the generic sentence`() {
        val s = step(NextStepKind.Lesson, NextStepReason.NeedsRecheck, listOf(StepVia.Lesson))
        assertEquals(StepRow.Lesson, rowOf(s))
        assertFalse(rowOf(s).knowsReason(s))
    }

    @Test
    fun `an unknown kind or an unguided step is the unknown row, which has no action`() {
        for (kind in listOf(NextStepKind.Unknown, NextStepKind.Unguided)) {
            val s = step(kind, NextStepReason.Unknown)
            assertEquals(StepRow.Unknown, rowOf(s))
            assertFalse(rowOf(s).knowsReason(s))
        }
        // A wait with a reason the app does not know is not guessed at either.
        assertEquals(StepRow.Unknown, rowOf(step(NextStepKind.Wait, NextStepReason.Unknown)))
    }

    @Test
    fun `buttons come from via, never from the kind`() {
        assertEquals(StepActions.Choice(null, false), actionsOf(diagnostic()))
        assertEquals(StepActions.Choice(StepVia.Chat, false), actionsOf(diagnostic(defaultVia = StepVia.Chat)))
        assertEquals(StepActions.Choice(StepVia.Lesson, true), actionsOf(diagnostic(StepVia.Lesson, lessonId = "L1")))
        assertEquals(
            StepActions.Single(StepVia.Chat, false),
            actionsOf(step(NextStepKind.Recheck, NextStepReason.RecheckDue, listOf(StepVia.Chat))),
        )
        assertEquals(StepActions.Single(StepVia.Lesson, false), actionsOf(lessonStep()))
        assertEquals(StepActions.Single(StepVia.Lesson, true), actionsOf(lessonStep("L2")))
        // A kind that is startable by name but offered no way gets no button.
        assertEquals(StepActions.None, actionsOf(step(NextStepKind.Diagnostic, NextStepReason.BranchStart)))
        assertEquals(StepActions.None, actionsOf(step(NextStepKind.Reviews, NextStepReason.ReviewsDue)))
    }

    @Test
    fun `only the blocking cards carry the escape line`() {
        assertTrue(StepRow.Reviews.hasEscapeLine())
        assertTrue(StepRow.Recheck.hasEscapeLine())
        for (
        row in StepRow.entries -
            setOf(
                StepRow.Reviews,
                StepRow.Recheck,
            )
        ) {
            assertFalse(row.name, row.hasEscapeLine())
        }
    }

    @Test
    fun `the method sheet fallback ignores the waiting card, the confirm card and what the app cannot read`() {
        assertFalse(StepRow.SkillsGenerating.opensMethodSheet())
        assertFalse(StepRow.ConfirmSkills.opensMethodSheet())
        assertFalse(StepRow.Unknown.opensMethodSheet())
        for (row in StepRow.entries - setOf(StepRow.SkillsGenerating, StepRow.ConfirmSkills, StepRow.Unknown)) {
            assertTrue("$row opens the sheet", row.opensMethodSheet())
        }
        assertFalse(step(NextStepKind.Wait, NextStepReason.SkillsGenerating).opensMethodSheet())
        assertFalse(step(NextStepKind.ConfirmSkills, NextStepReason.SkillsToConfirm).opensMethodSheet())
        assertFalse(step(NextStepKind.Unguided, NextStepReason.StandardMode).opensMethodSheet())
        assertTrue(step(NextStepKind.Diagnostic, NextStepReason.BranchStart, BOTH_WAYS).opensMethodSheet())
        assertTrue(step(NextStepKind.Wait, NextStepReason.LessonGenerating).opensMethodSheet())
    }

    @Test
    fun `the new step is announced for every readable row except a recheck`() {
        assertFalse(StepRow.Recheck.announcesNewStep())
        assertFalse(StepRow.Unknown.announcesNewStep())
        assertTrue(StepRow.Diagnostic.announcesNewStep())
        assertTrue(StepRow.Lesson.announcesNewStep())
    }
}
