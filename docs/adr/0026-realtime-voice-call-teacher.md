# ADR 0026 — Realtime voice call with a teacher inside a lesson

- Status: accepted
- Date: 2026-12-16
- Context: issue #108, Map #104 (Decisions #105, #106, #107). Relates to ADR 0013, 0023, 0024 and 0025 without amending them.

## Problem

A generated lesson can today be read, listened to (ADR 0013, 0025) and discussed with the Tutor in the topic chat. The owner wants an experience close to a lesson in person: inside an already generated lesson, the learner starts a voice call with a teacher who explains the lesson out loud, asks questions, listens to spoken answers and sends the learner to the exercises in the lesson. Lesson generation does not change: the call is an extra way to go through a lesson.

The existing speech pieces cannot carry a conversation: local text-to-speech is far slower than real time (ADR 0013) and speech-to-text works on a recorded clip (ADR 0023 §7). The Tutor does not see the lesson blocks, and nothing lets an agent move the lesson view or hear the outcome of an exercise.

## Decision

1. **Realtime call on ElevenLabs Agents, with Claude as the LLM.** The call is realtime speech-to-speech on ElevenLabs Agents, whose LLM is a Claude model. Reason: a turn-based loop on the existing engines (record, transcribe, reply, synthesise) is too slow for a conversation, for the reasons in the Problem; a hosted realtime agent gives low latency and interruption handling out of the box, and keeping Claude as the LLM keeps the teacher's quality in line with the other roles.
2. **Teacher-led lesson, blocks in order.** The teacher leads: it goes through the lesson blocks in their order, explaining each one, and the app scrolls the lesson to the block being explained. Reason: the lesson was planned as a sequence; following it keeps the call faithful to the generated content and lets the learner see what is being explained.
3. **Barge-in at any time.** The learner can interrupt the teacher at any moment by speaking; the teacher stops and answers. Reason: in a lesson in person the learner can always interrupt, and a call that cannot be interrupted feels like a recording.
4. **Spoken questions are never graded.** Questions the teacher asks out loud, and the learner's spoken answers, produce no attempt, no grade and no evidence for skills or reviews. Reason: a spoken exchange has no stable answer to grade and no record (see §8); grading stays where it is reliable and reviewable.
5. **Only exercises answered in the lesson count.** An exercise the teacher points to is answered by the learner in the lesson view, as a normal attempt (`POST /lessons/{id}/attempts`) with normal grading, Socratic follow-ups included. The backend adds nothing new for attempts. Reason: one grading path for every attempt, whether or not a call is running; the call reuses it instead of creating a second one.
6. **The call pauses on an exercise.** When the teacher sends the learner to an exercise, the lesson scrolls to it, the exercise is highlighted, the call pauses and the microphone is muted (the learner can unmute with a tap). The call stays paused until the exercise has its final outcome, follow-ups and `open_answer` grading included; then the app gives the outcome to the teacher, who comments on it and resumes the lesson. Reason: the learner needs quiet time to think and write; the teacher must comment on the real outcome, not on a guess.
7. **Standard and Socratic topics, one teaching style.** The call is available in both topic modes (ADR 0022) with the same teacher style. Reason: the call is a way to go through a lesson, not a new teaching mode; the Socratic behaviour still applies where it lives, in the exercises and their follow-ups (§5).
8. **Nothing of the conversation is stored by teach_me.** The backend and the app store no call audio and no transcript, and log neither. The backend keeps only call bookkeeping for the minute counts in §11, in a `calls` table: user, lesson, start, end, ElevenLabs conversation id (stored at end, when the app sends it) and duration in seconds. Reason: consistent with ADR 0023 §6; the spoken exchange is not graded (§4), so keeping it would add privacy risk with no use.
9. **Off when not configured.** The call is available only when the server has the ElevenLabs Agents configuration; otherwise the app does not offer it. The configuration variables are defined in the backend step of Map #104 (issue #112): `TEACH_ME_ELEVENLABS_AGENT_ID`, `TEACH_ME_ELEVENLABS_API_KEY` (the same key used for ElevenLabs STT/TTS) and `TEACH_ME_CALL_MONTHLY_MINUTES`. The feature is configured only when all three are set. There is no local fallback. Reason: the local engines cannot carry a realtime call (Problem), so a degraded fallback would not be a call.
10. **30-minute limit per call.** A call ends after 30 minutes: the teacher says goodbye and hangs up. Reason: bounds the cost of a single call and the time a forgotten call can run.
11. **Monthly per-user minute threshold, warning only.** Each user has a monthly threshold of call minutes. Above it, the app shows a warning before starting a call; it never blocks the call. Reason: the owner chose a warning and explicitly refused a hard block; the per-call limit (§10) and the abandonment guards (§12–13) already bound the cost of a single call. The threshold has no default: it is set per user by the operator with `TEACH_ME_CALL_MONTHLY_MINUTES` (whole minutes, > 0). Minutes used in a month are the sum of the durations (seconds, read from ElevenLabs) of the user's closed calls started in the current UTC calendar month, rounded up to whole minutes; calls still open count 0 until closed.
12. **Silence guard.** After 2 minutes of silence from the learner, the teacher asks whether they are still there; after 1 more minute of silence, it says goodbye and hangs up. Reason: a call left open by mistake must not run, and cost, until the 30-minute limit.
13. **Paused guard.** After 10 minutes paused on an exercise, the teacher asks whether the learner wants to go on; without an answer it hangs up. Reason: same as §12, with more time because an exercise legitimately takes longer than a pause in speech.
14. **Ongoing Android notification with «End call».** While a call runs, Android shows an ongoing notification with an «End call» action. Reason: the microphone is live; the learner must always see that a call is running and be able to end it from outside the app.
15. **«End call» always visible.** Inside the lesson the «End call» button is always visible during a call, paused state included. Reason: the learner must never have to look for the way to hang up.

### Decided by the Map's Decisions

As of 2026-12-16 Map #104 has no open Decision. The three Decisions are settled; their detail belongs to the contract (issue #110) and the design spec (issue #111):

- #105 — Where the teacher's prompt and agent configuration live: versioned in `backend/prompts/` with its own evals, sent to ElevenLabs as a per-session override when the backend issues the conversation token.
- #106 — Call contract between agent, app and backend: the whole lesson as compact text in the per-session prompt (no solutions); client tools `show_block`, `start_exercise` and `end_call`; the exercise outcome returned as a structured user message; `POST /lessons/{id}/call` and `POST /calls/{id}/end`, duration read from ElevenLabs, no post-call webhook. Decided before the prototype report (#109) it said it would wait for: see Open points.
- #107 — Call UI on tablet and phone: compact call bar docked at the bottom of the full-screen lesson, paused state on the bar, monthly warning before starting.

## Relation to ADR 0023, 0024 and 0025

- **ADR 0023 §6** («Audio is never stored and transcripts are never logged. The feature does not use the user's LLM key.»): holds on teach_me's side (§8). Whether ElevenLabs keeps conversation audio or transcripts on its side, and whose account pays for the Claude model inside ElevenLabs Agents (and so whether the user's LLM key is involved), are not established: see Open points.
- **ADR 0023 §8** (dictation only in free-text fields): unchanged. The call is a separate microphone surface, not dictation: it is the only place where the microphone is used outside a text field, and only during a call the learner started.
- **ADR 0024 §4–5** (learner audio sent to ElevenLabs Scribe under default retention, with a notice in the app): the call also sends the learner's voice to ElevenLabs. Whether the 0024 §5 notice ("the audio leaves the home server") is shown for the call is an open point.
- **ADR 0025 §7** (lesson text sent to ElevenLabs): the call sends the whole lesson text, every block in order without exercise solutions, to ElevenLabs in the per-session prompt.
- **ADR 0025 §4** (fallback from elevenlabs to local): does not apply. The call has no local fallback; it is off when not configured (§9).
- **ADR 0025 §5** (monthly character cap, checked before every call): the call does not use the `SpeechSynthesizer` port and does not count against the character cap. Its monthly minute threshold only warns (§11), unlike the hard character cap.

## Alternatives rejected

- **Turn-based call on the existing STT and TTS engines.** Too slow for a conversation (ADR 0013, ADR 0023 §7), and no barge-in.
- **Hard monthly cap on call minutes.** Refused by the owner: the threshold warns, it never blocks.
- **Teacher prompt configured on the ElevenLabs dashboard.** It would leave the prompt out of the repository, without review or evals (Decision #105).
- **Post-call webhook from ElevenLabs.** It needs a server reachable from the public internet; the backend is reachable only over Tailscale and the home LAN (ADR 0001). The app reports the end of the call and the backend closes calls never ended (Decision #106).
- **Storing the transcript for later review.** Not graded (§4), so no use that justifies the privacy cost (§8).

## Consequences

- A new external dependency for a feature: ElevenLabs Agents, with its own pricing per minute; the cost is bounded per call by §10 and §12–13, not per month.
- The learner's voice and the lesson text leave the home server during a call (Relation section).
- The teacher prompt is a new role in `backend/prompts/`, subject to the eval policy (ADR 0021).
- The app gains a realtime audio session, client tools and an ongoing notification; the backend gains call bookkeeping and two endpoints, but no change to attempts or grading.
- Without the ElevenLabs Agents configuration nothing changes for the user.

## Open points

- **Prototype not run yet (#109).** Reply latency, Italian voice quality, barge-in behaviour, and whether the `[exercise_result]` user message after an immediate tool return makes the teacher comment and resume, are unverified. Decision #106 was settled before this report; if the prototype contradicts it, the contract is revised.
- **Retention on ElevenLabs' side.** Whether ElevenLabs Agents keeps conversation audio or transcripts, for how long, and whether the agent can be configured not to.
- **Who pays for the Claude model.** Whether the Claude model inside ElevenLabs Agents is billed through the ElevenLabs account or uses an Anthropic key, and so whether the user's LLM key (ADR 0008) is involved.
- **Notice that audio leaves the home server.** Whether the app shows the 0024 §5 notice before or during a call.
- **Default monthly minute threshold. Resolved (#112).** There is no default: the threshold is per user and set by the operator with `TEACH_ME_CALL_MONTHLY_MINUTES` (whole minutes, > 0), see §9 and §11.
