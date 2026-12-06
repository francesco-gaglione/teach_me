package com.teachme.sdui.logic

import com.teachme.core.model.Attempt
import com.teachme.core.model.AttemptGrade
import com.teachme.core.model.AttemptOutcome
import com.teachme.core.model.FollowUp
import com.teachme.sdui.model.Heading
import com.teachme.sdui.model.LessonDocument
import com.teachme.sdui.model.OpenAnswer
import com.teachme.sdui.model.OpenAnswerPurpose
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant

/** The state machine of the socratic follow-up loop (open_answer.md section S2.3), without any UI. */
class OpenLoopLogicTest {
    private val block = OpenAnswer("oa", question = "Perche?")
    private val diagnostic = block.copy(id = "d", purpose = OpenAnswerPurpose.Diagnostic)

    private fun sections(vararg blocks: OpenAnswer) =
        SectionBuilder.build(
            LessonDocument(
                1,
                "t",
                "o",
                1,
                emptyList(),
                emptyList(),
                listOf(Heading("h", level = 2, text = "Uno")) + blocks,
            ),
        )

    private fun answered(text: String = "Prima.") =
        ExerciseReducers.submit(ExerciseReducers.setAnswer(ExerciseState(), text, 600))

    private fun wrong(followUp: String? = "Rilancio?") =
        ExerciseReducers.graded(answered(), Outcome.Partial, "Quasi.", followUp = followUp)

    private fun attempt(
        number: Int,
        verdict: AttemptOutcome?,
        followUp: String? = null,
        explained: Boolean = false,
        text: String = "risposta $number",
    ) = Attempt(
        "a$number",
        "oa",
        "open_answer",
        number,
        buildJsonObject { put("text", text) },
        verdict ?: AttemptOutcome.Pending,
        if (verdict ==
            null
        ) {
            null
        } else {
            AttemptGrade(verdict, "feedback $number", null, followUp?.let { FollowUp(number, it) }, explained)
        },
        Instant.EPOCH,
    )

    @Test
    fun `a graded wrong answer with a follow-up is open and moves into the history on the next send`() {
        val s = wrong()
        assertTrue(s.awaitingFollowUp)
        assertFalse("no draft yet", ExerciseReducers.canSubmitFollowUp(s))
        val typed = ExerciseReducers.setFollowUpDraft(s, "Seconda.", 600)
        assertTrue(ExerciseReducers.canSubmitFollowUp(typed))
        val sent = ExerciseReducers.submitFollowUp(typed)
        assertEquals(2, sent.openAttempt)
        assertEquals("Seconda.", sent.texts[ExerciseReducers.ANSWER_KEY])
        assertNull("the draft is not carried over", sent.texts[ExerciseReducers.FOLLOW_UP_KEY])
        assertEquals(listOf("Prima."), sent.turns.map { it.answer })
        assertEquals(Outcome.Partial, sent.turns.single().outcome)
        assertTrue(sent.evaluating)
        assertNull(sent.followUp)
        assertFalse("attempt n is not graded: no attempt n+1 meanwhile", ExerciseReducers.canSubmitFollowUp(sent))
    }

    @Test
    fun `the loop never goes past four attempts and the first verdict is the one that counts`() {
        var s = wrong()
        for (n in 2..3) {
            s = ExerciseReducers.submitFollowUp(ExerciseReducers.setFollowUpDraft(s, "r$n", 600))
            s = ExerciseReducers.graded(s, Outcome.Incorrect, "no", followUp = "Rilancio $n?")
        }
        s = ExerciseReducers.submitFollowUp(ExerciseReducers.setFollowUpDraft(s, "r4", 600))
        assertEquals(4, s.openAttempt)
        val ended =
            ExerciseReducers.graded(
                s,
                Outcome.Incorrect,
                "Ecco l'idea.",
                followUp = "ignored",
                explained = true,
            )
        assertTrue(ended.explained)
        assertNull("an explanation has no follow-up", ended.followUp)
        assertFalse(ended.awaitingFollowUp)
        assertEquals(Outcome.Partial, ended.firstOutcome)
        // Even if a follow-up arrived on the fourth attempt, no fifth attempt can be sent.
        val defensive = ExerciseReducers.graded(s, Outcome.Incorrect, "no", followUp = "x")
        assertFalse(ExerciseReducers.canSubmitFollowUp(ExerciseReducers.setFollowUpDraft(defensive, "r5", 600)))
        // State L8: no field and "Continua" is free, never a dead end.
        assertFalse(defensive.awaitingFollowUp)
        assertTrue(LessonProgress.isUnlocked(sections(block).sections.last(), true) { defensive })
    }

    @Test
    fun `Continua is locked while the loop is open or being graded and free once it ends or is registered`() {
        val sec = sections(block)

        fun unlocked(s: ExerciseState) = LessonProgress.isUnlocked(sec.sections.last(), true) { s }
        assertFalse("not answered", unlocked(ExerciseState()))
        assertFalse("grading attempt 1", unlocked(answered()))
        assertFalse("follow-up open", unlocked(wrong()))
        val pending = ExerciseReducers.submitFollowUp(ExerciseReducers.setFollowUpDraft(wrong(), "r", 600))
        assertFalse("grading attempt 2", unlocked(pending))
        assertTrue("registered (queued or pending)", unlocked(ExerciseReducers.registered(pending, onServer = true)))
        assertTrue("correct", unlocked(ExerciseReducers.graded(pending, Outcome.Correct, "ok")))
        assertTrue("explained", unlocked(ExerciseReducers.graded(pending, Outcome.Incorrect, "idea", explained = true)))
        assertTrue("defensive: wrong with no follow-up", unlocked(wrong(followUp = null)))
    }

    @Test
    fun `outside a socratic practice answer nothing changes`() {
        val sec = sections(block, diagnostic)
        val mid = answered()
        // A standard lesson: an answer counts as soon as it is sent, whatever the state says.
        assertTrue(LessonProgress.isUnlocked(sec.sections.last(), false) { wrong() })
        assertTrue(LessonProgress.isUnlocked(sec.sections.last(), false) { mid })
        // A socratic lesson: the diagnostic purpose has no loop.
        assertTrue(LessonProgress.isDone(diagnostic, wrong(), socratic = true))
        assertFalse(OpenLoop.applies(diagnostic, socratic = true))
        assertFalse(OpenLoop.applies(block, socratic = false))
        assertFalse(OpenLoop.isThread(block, socratic = false, state = wrong()))
    }

    @Test
    fun `the attempt number follows the loop in the queue and in a resend`() {
        val s0 = ExerciseState()
        val first = AttemptFactory.fromTransition("L", block, s0, answered(), 1L)
        assertEquals(1, first?.attemptNumber)
        val before = wrong()
        val after = ExerciseReducers.submitFollowUp(ExerciseReducers.setFollowUpDraft(before, "Seconda.", 600))
        val second = AttemptFactory.fromTransition("L", block, before, after, 2L)
        assertEquals(2, second?.attemptNumber)
        assertEquals(
            "Seconda.",
            second
                ?.answer
                ?.get("text")
                .toString()
                .trim('"'),
        )
        assertNull(
            "typing the draft sends nothing",
            AttemptFactory.fromTransition("L", block, before, ExerciseReducers.setFollowUpDraft(before, "x", 600), 3L),
        )
        assertEquals(2, AttemptFactory.openAnswerAgain("L", block, after, 4L).attemptNumber)
    }

    @Test
    fun `the history is rebuilt from the attempts of the backend, not from memory`() {
        val attempts =
            listOf(
                attempt(1, AttemptOutcome.Partial, "Rilancio 1?"),
                attempt(2, AttemptOutcome.Incorrect, "Rilancio 2?"),
            )
        val saved = AttemptRestore.apply(LessonSavedState(), listOf(block), attempts, socratic = true)
        val s = saved.exercise("oa")
        assertEquals(2, s.openAttempt)
        assertEquals(listOf("risposta 1"), s.turns.map { it.answer })
        assertEquals(listOf(Outcome.Partial), s.turns.map { it.outcome })
        assertEquals("Rilancio 2?", s.followUp)
        assertTrue(s.awaitingFollowUp)
        assertEquals(
            "a restart restores the same thing",
            saved,
            AttemptRestore.apply(saved, listOf(block), attempts, socratic = true),
        )
    }

    @Test
    fun `a pending turn restores as registered with the earlier turns kept`() {
        val attempts = listOf(attempt(1, AttemptOutcome.Partial, "Rilancio 1?"), attempt(2, null))
        val local = LessonSavedState().withExercise("oa", wrong())
        val s = AttemptRestore.apply(local, listOf(block), attempts, socratic = true).exercise("oa")
        assertEquals(2, s.openAttempt)
        assertEquals(1, s.turns.size)
        assertTrue(s.serverPending)
        assertNull(s.followUp)
        assertNull(s.outcome)
        assertEquals("risposta 2", s.texts[ExerciseReducers.ANSWER_KEY])
    }

    @Test
    fun `an explanation restores as ended and a device ahead of the backend is kept unless rebuilt`() {
        val attempts =
            (1..3).map { attempt(it, AttemptOutcome.Partial, "R$it?") } +
                attempt(4, AttemptOutcome.Incorrect, null, explained = true)
        val s = AttemptRestore.apply(LessonSavedState(), listOf(block), attempts, socratic = true).exercise("oa")
        assertTrue(s.explained)
        assertEquals(3, s.turns.size)
        assertNull(s.followUp)
        // The device has sent attempt 2 (evaluating) while the backend only knows attempt 1.
        val ahead = ExerciseReducers.submitFollowUp(ExerciseReducers.setFollowUpDraft(wrong(), "r", 600))
        val serverOne = listOf(attempt(1, AttemptOutcome.Partial, "R1?"))
        val kept =
            AttemptRestore.apply(
                LessonSavedState().withExercise("oa", ahead),
                listOf(block),
                serverOne,
                socratic = true,
            )
        assertEquals(ahead, kept.exercise("oa"))
        val rebuilt =
            AttemptRestore.apply(
                LessonSavedState().withExercise("oa", ahead),
                listOf(block),
                serverOne,
                socratic = true,
                rebuild = setOf("oa"),
            )
        assertEquals(1, rebuilt.exercise("oa").openAttempt)
        assertTrue(rebuilt.exercise("oa").awaitingFollowUp)
        assertFalse(rebuilt.exercise("oa").evaluating)
    }

    @Test
    fun `a standard lesson restores exactly as before even if the grade carries a follow-up`() {
        val attempts = listOf(attempt(1, AttemptOutcome.Partial, "Rilancio?", explained = true))
        val s = AttemptRestore.apply(LessonSavedState(), listOf(block), attempts, socratic = false).exercise("oa")
        assertTrue(s.graded)
        assertEquals(Outcome.Partial, s.outcome)
        assertNull(s.followUp)
        assertFalse(s.explained)
        assertTrue(s.turns.isEmpty())
        assertEquals(1, s.openAttempt)
        assertNotNull(s.feedback)
    }

    @Test
    fun `a wrong verdict without a follow-up on an early attempt is the defensive state`() {
        assertTrue(OpenLoop.isMissingFollowUp(block, true, wrong(followUp = null)))
        assertFalse(OpenLoop.isMissingFollowUp(block, true, wrong()))
        assertFalse(OpenLoop.isMissingFollowUp(block, false, wrong(followUp = null)))
        val fourth = wrong(followUp = null).copy(openAttempt = 4)
        assertFalse("n = 4 is state L8: the verdict panel only", OpenLoop.isMissingFollowUp(block, true, fourth))
    }
}
