package com.teachme.sdui.model

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SocraticParsingTest {
    private fun fixture(): String =
        checkNotNull(javaClass.classLoader?.getResource("socratic/lesson-socratic.json")).readText()

    private fun parseBlocks(vararg blocks: String): ParseResult.Usable =
        LessonParser.parse(
            """{"catalog_version":1,"title":"t","objective":"o","estimated_minutes":5,"glossary":[],"sources":[],
            |"blocks":[{"id":"h","type":"heading","level":1,"text":"T"},${blocks.joinToString(",")}]}
            """.trimMargin(),
        ) as ParseResult.Usable

    private fun ParseResult.Usable.block(id: String) = document.blocks.first { it.id == id }

    @Test
    fun `the socratic fixture parses with no unavailable block and no event`() {
        val result = LessonParser.parse(fixture()) as ParseResult.Usable
        assertEquals(emptyList<Block>(), result.document.blocks.filterIsInstance<Unavailable>())
        assertEquals(emptyList<SduiEvent>(), result.events)
    }

    @Test
    fun `the fixture prediction block and surprise check are carried with their fields`() {
        val blocks = (LessonParser.parse(fixture()) as ParseResult.Usable).document.blocks
        val prediction = blocks.filterIsInstance<Prediction>().single()
        assertEquals("pred1", prediction.id)
        assertTrue(prediction.prompt.startsWith("Prima di leggere"))
        // The prediction is the first block after the title heading, and it is not an exercise.
        assertEquals(prediction, blocks[1])
        assertTrue(blocks.filterIsInstance<Exercise>().none { it.id == prediction.id })

        val surprise = blocks.filterIsInstance<OpenAnswer>().single()
        assertEquals(OpenAnswerPurpose.SurpriseCheck, surprise.purpose)
        assertEquals(OpenAnswerProbe.Standard, surprise.probe)
        assertEquals("commit", surprise.skill)
        assertNull(surprise.difficulty)

        val quiz = blocks.filterIsInstance<QuizMulti>().single()
        assertEquals("staging_area", quiz.skill)
    }

    @Test
    fun `an exercise without socratic fields keeps today's defaults`() {
        val result =
            parseBlocks(
                """{"id":"q1","type":"open_answer","question":"Perché?","rubric":"x"}""",
                """{"id":"q2","type":"flashcard","front":"a","back":"b"}""",
            )
        val open = result.block("q1") as OpenAnswer
        assertEquals(OpenAnswerPurpose.Practice, open.purpose)
        assertEquals(OpenAnswerProbe.Standard, open.probe)
        assertNull(open.difficulty)
        assertNull(open.skill)
        assertNull((result.block("q2") as Flashcard).skill)
    }

    @Test
    fun `a diagnostic and an integrated open answer parse without a rubric`() {
        val result =
            parseBlocks(
                """{"id":"d1","type":"open_answer","question":"Come?","purpose":"diagnostic","difficulty":"hard","skill":"s1"}""",
                """{"id":"i1","type":"open_answer","question":"Metti insieme.","purpose":"integrated","probe":"teach_back"}""",
                """{"id":"e1","type":"open_answer","question":"Caso limite?","probe":"edge_case"}""",
            )
        val diagnostic = result.block("d1") as OpenAnswer
        assertEquals(OpenAnswerPurpose.Diagnostic, diagnostic.purpose)
        assertEquals(OpenAnswerDifficulty.Hard, diagnostic.difficulty)
        assertEquals("s1", diagnostic.skill)
        val integrated = result.block("i1") as OpenAnswer
        assertEquals(OpenAnswerPurpose.Integrated, integrated.purpose)
        assertEquals(OpenAnswerProbe.TeachBack, integrated.probe)
        assertNull(integrated.skill)
        assertEquals(OpenAnswerProbe.EdgeCase, (result.block("e1") as OpenAnswer).probe)
        assertEquals(emptyList<SduiEvent>(), result.events)
    }

    @Test
    fun `unknown enum values never make an open answer unavailable`() {
        val result =
            parseBlocks(
                """{"id":"q1","type":"open_answer","question":"Perché?","purpose":"mastery_boss","difficulty":"nightmare","probe":"zen"}""",
                """{"id":"q2","type":"open_answer","question":"Perché?","purpose":null,"difficulty":null,"probe":7}""",
            )
        for (id in listOf("q1", "q2")) {
            val open = result.block(id) as OpenAnswer
            assertEquals(OpenAnswerPurpose.Practice, open.purpose)
            assertEquals(OpenAnswerProbe.Standard, open.probe)
            assertNull(open.difficulty)
        }
    }

    @Test
    fun `a prediction without a usable prompt is unavailable, never a crash`() {
        val result =
            parseBlocks(
                """{"id":"p1","type":"prediction","prompt":"  "}""",
                """{"id":"p2","type":"prediction"}""",
                """{"id":"p3","type":"paragraph","text":"ok"}""",
            )
        assertEquals(UnavailableReason.Invalid, (result.block("p1") as Unavailable).reason)
        assertEquals(UnavailableReason.Malformed, (result.block("p2") as Unavailable).reason)
        assertTrue(result.block("p3") is Paragraph)
    }

    @Test
    fun `a skill of the wrong type reads as null and never makes the exercise unavailable`() {
        val result =
            parseBlocks(
                """{"id":"q1","type":"open_answer","question":"Perché?","skill":7}""",
                """{"id":"q2","type":"flashcard","front":"a","back":"b","skill":null}""",
                """{"id":"q3","type":"quiz_single","question":"?","options":[{"id":"a","text":"x"},{"id":"b","text":"y"}],
                |"correct":"a","skill":{"k":"v"}}
                """.trimMargin()
                    .replace("\n", ""),
                """{"id":"q4","type":"flashcard","front":"a","back":"b","skill":"commit"}""",
            )
        assertNull((result.block("q1") as OpenAnswer).skill)
        assertNull((result.block("q2") as Flashcard).skill)
        assertNull((result.block("q3") as QuizSingle).skill)
        assertEquals("commit", (result.block("q4") as Flashcard).skill)
    }

    @Test
    fun `prediction is part of the known catalog`() {
        assertTrue("prediction" in CATALOG_V1_TYPES)
    }
}
