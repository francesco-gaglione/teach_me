package com.teachme.feature.folder

import com.teachme.core.model.SessionOpenedFrom

/**
 * `opened_from` of the Tutor session the chat opens on entry (chat.md section 6.1).
 *
 * - The Chat tab shown by itself (first tab, or picked by the person): `topic`.
 * - The Topic was opened from a lesson to ask the Tutor (`ask_agent` block): `ask_agent`.
 * - "Parla con il Tutor" on the completed next-step card (next-step.md row 6): `talk_to_tutor`.
 *
 * The chat enters once per Topic screen visit: the ChatViewModel lives in the nav entry of the Topic route, so leaving
 * the Topic and coming back builds a new one (and enters again), while tab switches inside the visit never do
 * (ChatViewModel.enter is idempotent), so going back and forth between tabs never
 * opens a session again; the entry point of the first visit decides. A "Parla con il Tutor" tap after the chat was
 * entered only switches the tab: the open session (free or not) is the conversation to continue, and the contract
 * opens no second one.
 */
internal fun chatOpenedFrom(
    askedFromLesson: Boolean,
    talkToTutor: Boolean,
): SessionOpenedFrom =
    when {
        talkToTutor -> SessionOpenedFrom.TalkToTutor
        askedFromLesson -> SessionOpenedFrom.AskAgent
        else -> SessionOpenedFrom.Topic
    }
