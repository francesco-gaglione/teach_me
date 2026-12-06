package com.teachme.core.network

import com.teachme.core.model.AssessmentResult
import com.teachme.core.model.AssessmentStatus
import com.teachme.core.model.AttemptOutcome
import com.teachme.core.model.FollowUp
import com.teachme.core.model.LessonKind
import com.teachme.core.model.TutoringMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class LessonSocraticDtoTest {
    private val base =
        """"id":"l1","topic_id":"t1","number":2,"title":"T","objective":"O","estimated_minutes":5,"status":"not_started""""

    private fun lesson(extra: String = "") = ApiJson.decodeFromString(LessonDto.serializer(), "{$base$extra}").toModel()

    @Test
    fun `a lesson without the v1_10 fields is a plain standard lesson`() {
        val lesson = lesson()
        assertEquals(LessonKind.Lesson, lesson.kind)
        assertEquals(TutoringMode.Standard, lesson.tutoringMode)
        assertNull(lesson.branchKey)
        assertEquals(emptyList<String>(), lesson.skillKeys)
        assertNull(lesson.assessmentResult)
    }

    @Test
    fun `a socratic assessment lesson carries every new field`() {
        val lesson =
            lesson(
                ""","kind":"branch_assessment","tutoring_mode":"socratic","branch_key":"basics","skill_keys":["a","b"],
                |"assessment_result":{"status":"failed","failed_skill_keys":["b"],"integrated_passed":null}
                """.trimMargin().replace("\n", ""),
            )
        assertEquals(LessonKind.BranchAssessment, lesson.kind)
        assertEquals(TutoringMode.Socratic, lesson.tutoringMode)
        assertEquals("basics", lesson.branchKey)
        assertEquals(listOf("a", "b"), lesson.skillKeys)
        assertEquals(AssessmentResult(AssessmentStatus.Failed, listOf("b"), null), lesson.assessmentResult)
    }

    @Test
    fun `unknown values fall back to safe defaults`() {
        val lesson = lesson(""","kind":"boss_fight","tutoring_mode":"turbo","assessment_result":{"status":"pending"}""")
        assertEquals(LessonKind.Lesson, lesson.kind)
        assertEquals(TutoringMode.Standard, lesson.tutoringMode)
        // The contract never sends "pending"; if it ever did, it is no result.
        assertNull(lesson.assessmentResult)
        assertEquals(LessonKind.FinalAssessment, lesson(""","kind":"final_assessment","assessment_result":null""").kind)
        assertEquals(
            AssessmentResult(AssessmentStatus.Passed, emptyList(), true),
            lesson(""","assessment_result":{"status":"passed","integrated_passed":true}""").assessmentResult,
        )
    }

    @Test
    fun `the in-progress lesson carries the new fields too`() {
        val dto =
            ApiJson.decodeFromString(
                LessonInProgressDto.serializer(),
                "{$base,\"tutoring_mode\":\"socratic\",\"kind\":\"diagnostic\",\"topic_title\":\"Git\"}",
            )
        val lesson = dto.toModel().lesson
        assertEquals(LessonKind.Diagnostic, lesson.kind)
        assertEquals(TutoringMode.Socratic, lesson.tutoringMode)
    }

    private fun attempt(grade: String) =
        ApiJson
            .decodeFromString(
                AttemptDto.serializer(),
                """{"id":"a1","block_id":"q1","block_type":"open_answer","attempt_number":1,"answer":{"text":"x"},
                |"outcome":"partial","grade":$grade}
                """.trimMargin().replace("\n", ""),
            ).toModel()

    @Test
    fun `a grade carries the follow-up and the explained flag`() {
        val grade =
            attempt(
                """{"verdict":"partial","feedback":"Quasi.","misconception":null,"follow_up":{"number":2,"question":"E se `b` cambia?"},"explained":false}""",
            ).grade!!
        assertEquals(AttemptOutcome.Partial, grade.verdict)
        assertEquals(FollowUp(2, "E se `b` cambia?"), grade.followUp)
        assertFalse(grade.explained)

        val explained =
            attempt(
                """{"verdict":"incorrect","feedback":"Ecco perché.","follow_up":null,"explained":true}""",
            ).grade!!
        assertNull(explained.followUp)
        assertTrue(explained.explained)
    }

    @Test
    fun `a grade without the new fields is as before`() {
        val grade = attempt("""{"verdict":"correct","feedback":"Bene.","misconception":null}""").grade!!
        assertNull(grade.followUp)
        assertFalse(grade.explained)
        // A follow-up with no question cannot be shown.
        assertNull(
            attempt("""{"verdict":"partial","feedback":"f","follow_up":{"number":1,"question":""}}""").grade!!.followUp,
        )
    }

    @Test
    fun `a follow-up whose number is outside 1 to 3 or whose question is too long is no follow-up`() {
        for (number in listOf(0, 4, -1)) {
            val grade =
                attempt(
                    """{"verdict":"partial","feedback":"f","follow_up":{"number":$number,"question":"Q?"}}""",
                ).grade!!
            assertNull("number $number", grade.followUp)
        }
        val tooLong = "x".repeat(401)
        val long = attempt("""{"verdict":"partial","feedback":"f","follow_up":{"number":1,"question":"$tooLong"}}""")
        assertNull(long.grade!!.followUp)
        val ok = attempt("""{"verdict":"partial","feedback":"f","follow_up":{"number":3,"question":"Q?"}}""")
        assertEquals(FollowUp(3, "Q?"), ok.grade!!.followUp)
    }
}
