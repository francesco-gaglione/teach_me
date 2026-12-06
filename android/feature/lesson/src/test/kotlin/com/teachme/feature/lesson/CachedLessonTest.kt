package com.teachme.feature.lesson

import com.teachme.core.model.AssessmentResult
import com.teachme.core.model.AssessmentStatus
import com.teachme.core.model.Lesson
import com.teachme.core.model.LessonKind
import com.teachme.core.model.LessonStatus
import com.teachme.core.model.LessonView
import com.teachme.core.model.TutoringMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Test

class CachedLessonTest {
    private fun view(lesson: Lesson) =
        LessonView(lesson = lesson, documentJson = "{}", attempts = emptyList(), completion = null)

    private fun lesson(
        kind: LessonKind = LessonKind.Lesson,
        mode: TutoringMode = TutoringMode.Standard,
        result: AssessmentResult? = null,
    ) = Lesson(
        id = "l1",
        topicId = "t1",
        number = 1,
        title = "T",
        objective = "O",
        estimatedMinutes = 5,
        status = LessonStatus.InProgress,
        catalogVersion = 1,
        missionVersion = null,
        createdAt = null,
        completedAt = null,
        kind = kind,
        tutoringMode = mode,
        branchKey = if (kind == LessonKind.Lesson) null else "basics",
        skillKeys = listOf("a", "b"),
        assessmentResult = result,
    )

    @Test
    fun `the socratic fields survive a round trip through the cache`() {
        val result = AssessmentResult(AssessmentStatus.Failed, listOf("b"), false)
        val back =
            CachedLesson
                .decode(
                    CachedLesson.of(view(lesson(LessonKind.FinalAssessment, TutoringMode.Socratic, result))).encode(),
                )!!
                .toView()
                .lesson
        assertEquals(LessonKind.FinalAssessment, back.kind)
        assertEquals(TutoringMode.Socratic, back.tutoringMode)
        assertEquals("basics", back.branchKey)
        assertEquals(listOf("a", "b"), back.skillKeys)
        assertEquals(result, back.assessmentResult)
    }

    @Test
    fun `a standard lesson reads back exactly as before`() {
        val back = CachedLesson.decode(CachedLesson.of(view(lesson())).encode())!!.toView().lesson
        assertEquals(LessonKind.Lesson, back.kind)
        assertEquals(TutoringMode.Standard, back.tutoringMode)
        assertNull(back.branchKey)
        assertNull(back.assessmentResult)
    }

    @Test
    fun `a cache entry written before the socratic fields still loads as a standard lesson`() {
        val old =
            """{"id":"l1","topicId":"t1","number":3,"title":"Vecchia","objective":"O","estimatedMinutes":6,
            |"status":"in_progress","catalogVersion":1,"document":"{}","qualityWarnings":[],"language":"it"}
            """.trimMargin().replace("\n", "")
        val cached = CachedLesson.decode(old)
        assertNotNull(cached)
        val lesson = cached!!.toView().lesson
        assertEquals("Vecchia", lesson.title)
        assertEquals(LessonKind.Lesson, lesson.kind)
        assertEquals(TutoringMode.Standard, lesson.tutoringMode)
        assertEquals(emptyList<String>(), lesson.skillKeys)
        assertNull(lesson.assessmentResult)
    }
}
