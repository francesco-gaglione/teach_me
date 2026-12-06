package com.teachme.feature.folder

import com.teachme.core.model.SessionOpenedFrom
import org.junit.Assert.assertEquals
import org.junit.Test

class ChatEntryTest {
    @Test
    fun `the Chat tab opened by itself is a topic entry`() {
        assertEquals(SessionOpenedFrom.Topic, chatOpenedFrom(askedFromLesson = false, talkToTutor = false))
    }

    @Test
    fun `the ask_agent block of a lesson opens the chat as ask_agent`() {
        assertEquals(SessionOpenedFrom.AskAgent, chatOpenedFrom(askedFromLesson = true, talkToTutor = false))
    }

    @Test
    fun `Parla con il Tutor opens the chat as talk_to_tutor, whatever else is true`() {
        assertEquals(SessionOpenedFrom.TalkToTutor, chatOpenedFrom(askedFromLesson = false, talkToTutor = true))
        assertEquals(SessionOpenedFrom.TalkToTutor, chatOpenedFrom(askedFromLesson = true, talkToTutor = true))
    }

    @Test
    fun `next_step is never produced because only next-step start opens those sessions`() {
        for (ask in listOf(true, false)) {
            for (talk in listOf(true, false)) {
                assertEquals(false, chatOpenedFrom(ask, talk) == SessionOpenedFrom.NextStep)
            }
        }
    }
}
