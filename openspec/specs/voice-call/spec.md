# voice-call

## Purpose

Describes how the voice call with a teacher inside a generated lesson behaves: configuration and availability, starting and ending a call, pausing on exercises, guards and limits, minute accounting and privacy.

## Requirements

### Requirement: Call offered only when configured
The call SHALL exist only when the server has a speech-to-text provider configured, a text-to-speech provider fast enough for a conversation (a remote provider, not the local engine) and `TEACH_ME_CALL_MONTHLY_MINUTES` set. The call SHALL use the same providers as dictation and read-aloud, with no configuration of its own. When the feature is not configured, the start and end endpoints SHALL answer `503 call_unavailable`.

#### Scenario: Feature not configured
- **WHEN** the server lacks one of these settings
- **THEN** `POST /lessons/{id}/call` and `POST /calls/{id}/end` answer `503 call_unavailable`
- **AND** no local fallback is offered

#### Scenario: Local speech synthesis
- **WHEN** the configured text-to-speech provider is the local engine
- **THEN** the feature is not configured

### Requirement: Availability endpoint
When the app calls `GET /calls/availability`, the system SHALL answer `200` with `available`, `minutes_used_this_month`, `monthly_threshold_minutes`, `over_threshold` and `max_duration_seconds` (always 1800). It SHALL NOT fail because the feature is off: it then returns `available: false`, the two numeric fields `null` and `over_threshold: false`.

#### Scenario: Feature configured
- **WHEN** the feature is configured
- **THEN** the answer has `available: true` and the user's month figures

#### Scenario: Feature not configured
- **WHEN** the feature is not configured
- **THEN** the answer is `200` with `available: false`, null figures and `over_threshold: false`

### Requirement: Call control shown only when available
When a lesson opens, the app SHALL ask for availability and SHALL show the call control only if `available` is true. When the call is not offered the control is absent, not disabled. While a call runs the control is hidden.

#### Scenario: Not offered
- **WHEN** `available` is false
- **THEN** no call control appears in the lesson top bar

#### Scenario: Call running
- **WHEN** a call is running
- **THEN** the call control is hidden

### Requirement: Any lesson can be called
The system SHALL allow a call on any lesson of the user, including a `completed` lesson, and SHALL refuse a lesson that does not exist or belongs to another user with `404 not_found`.

#### Scenario: Completed lesson
- **WHEN** the learner reopens a completed lesson
- **THEN** the call can be started

#### Scenario: Foreign lesson
- **WHEN** the lesson belongs to another user
- **THEN** `POST /lessons/{id}/call` answers `404 not_found`

### Requirement: Offline start is refused in the app
When the learner taps the call control while offline, the app SHALL show a toast saying the connection is needed and SHALL NOT start the call.

#### Scenario: Offline tap
- **WHEN** the device is offline
- **AND** the learner taps the call control
- **THEN** a toast appears
- **AND** no start request is sent
- **AND** no bar appears

### Requirement: Per-session prompt carries the lesson without solutions
The per-session prompt SHALL consist of the teacher prompt followed by the whole lesson as compact text, every block in order with its id. Exercises SHALL carry their type and text and SHALL NOT carry solutions, correct answers or rubrics. The prompt SHALL stay in the backend, as the system prompt of the call's LLM conversation, in the topic language, and SHALL NOT be sent to the app.

#### Scenario: Prompt content
- **WHEN** a call is started on a lesson with an exercise
- **THEN** the prompt lists blocks in order with ids
- **AND** the exercise has no correct answer

#### Scenario: Prompt not sent to the app
- **WHEN** a call is started
- **THEN** neither the start response nor the connection carries the prompt

### Requirement: Monthly minutes calculation
The system SHALL compute a user's monthly minutes as the sum of `duration_seconds` of their closed calls started in the current UTC calendar month, rounded up to whole minutes. Calls still open SHALL count 0 until closed.

#### Scenario: Open call
- **WHEN** a call is open
- **THEN** it adds 0 minutes to the month figure

#### Scenario: Rounding
- **WHEN** closed calls total 61 seconds
- **THEN** the month figure is 2 minutes

### Requirement: Threshold only warns
`over_threshold` SHALL be true when `minutes_used_this_month` is greater than or equal to the threshold (`TEACH_ME_CALL_MONTHLY_MINUTES`, whole minutes > 0, no default). No endpoint SHALL refuse a call because of it.

#### Scenario: At the threshold
- **WHEN** minutes used equal the threshold
- **THEN** `over_threshold` is true
- **AND** `POST /lessons/{id}/call` still succeeds

### Requirement: Monthly warning before starting
When the learner taps the call control and `over_threshold` is true, the app SHALL show a confirmation dialog with the minutes used before connecting, with actions "Non ora" and "Chiama lo stesso". It SHALL NOT block the call, and SHALL NOT warn again in the same lesson session once accepted.

#### Scenario: Over threshold
- **WHEN** `over_threshold` is true
- **THEN** the dialog appears before the microphone goes live

#### Scenario: Accepted
- **WHEN** the learner chooses "Chiama lo stesso"
- **THEN** the call connects
- **AND** no further warning appears in that lesson session

#### Scenario: Under threshold
- **WHEN** `over_threshold` is false
- **THEN** no warning or usage counter is shown

### Requirement: Microphone permission flow before the bar appears
When the learner starts a call, the app SHALL show a first-call dialog (once per device, separate from the dictation flag), then request `RECORD_AUDIO`. The dialog SHALL say that the learner's voice, the lesson text, the exercise results and the teacher's replies leave the home server, going to the configured speech-to-text, LLM and text-to-speech providers. A local speech-to-text engine is named as the home server. If permission is denied, no bar SHALL appear and the lesson SHALL stay usable.

#### Scenario: First call
- **WHEN** the learner starts a call for the first time on the device
- **THEN** the explanatory dialog appears before the system permission dialog
- **AND** it names the providers the voice and the lesson text are sent to

#### Scenario: Local transcription
- **WHEN** the speech-to-text engine runs on the home server
- **THEN** the dialog says the voice is transcribed on the server
- **AND** it names only the LLM and text-to-speech providers

#### Scenario: Earlier dialog accepted
- **WHEN** the device accepted the earlier ElevenLabs-only dialog
- **THEN** the new dialog appears once at the next call

#### Scenario: Denied
- **WHEN** the microphone permission is denied
- **THEN** no call bar appears

### Requirement: Connecting state and teacher-led lesson
While the connection opens, the app SHALL show the bar in Connecting state with End call always available. Once connected, the teacher SHALL lead through the lesson blocks in order, starting with the first block, and the app SHALL scroll the lesson to each block the teacher names with `show_block`.

#### Scenario: Teacher shows a block
- **WHEN** the teacher calls `show_block` with a known block id
- **THEN** the lesson scrolls to that block
- **AND** the tool returns `ok`

#### Scenario: Unknown block
- **WHEN** the block id is not in the lesson
- **THEN** the tool returns `error: unknown_block`

#### Scenario: Teacher starts from the lesson
- **WHEN** the connection is open
- **THEN** the teacher's first explanation is about the first block of the open lesson

### Requirement: Connect failure
If the connection does not open within 20 seconds, drops during the call, or the start request fails, the app SHALL show the Error state with a retry action. In this version a dropped connection SHALL NOT be resumed: retry SHALL start a new call.

#### Scenario: Start fails
- **WHEN** the start request or connection fails
- **THEN** the bar shows the Error state with "Riprova" and "Chiudi"

#### Scenario: Connection drops
- **WHEN** the connection closes during the call without an end event
- **THEN** the bar shows the Error state
- **AND** the call is reported as ended

### Requirement: Exercise pauses the call
When the teacher calls `start_exercise` with an exercise block id, the app SHALL scroll to and highlight the block, enter the Paused state, mute the microphone (the learner can unmute) and return the string "paused, waiting: end your turn now; the outcome arrives as [exercise_result], and then you speak again".

#### Scenario: Pause
- **WHEN** the teacher calls `start_exercise` on a quiz block
- **THEN** the call state is Paused
- **AND** the microphone is muted
- **AND** the tool returns the paused string

### Requirement: start_exercise refusals
The `start_exercise` tool SHALL NOT pause the call, and SHALL return:

- `error: unknown_block` for an unknown id, or while the call is ending;
- `error: not_an_exercise` for a block that is not one of the six exercise types;
- `error: lesson_completed` for a completed lesson;
- `already_answered outcome=<correct|partial|wrong>` on the first `start_exercise` for a block in this call, when that block already has a final result from before the call.

#### Scenario: Not an exercise
- **WHEN** the block is a text block
- **THEN** the tool returns `error: not_an_exercise`
- **AND** the call is not paused

#### Scenario: Already correct
- **WHEN** the last attempt on the block, made before the call, is correct
- **AND** this is the first `start_exercise` for the block in the call
- **THEN** the tool returns `already_answered outcome=correct`, followed by ` retry=no` when the block cannot take a new attempt
- **AND** the call is not paused

#### Scenario: Already answered wrong or partial
- **WHEN** the last attempt on the block, made before the call, is wrong or partial
- **AND** this is the first `start_exercise` for the block in the call
- **THEN** the tool returns `already_answered outcome=wrong` or `already_answered outcome=partial`
- **AND** the call is not paused

#### Scenario: Flashcard already rated
- **WHEN** the flashcard was rated before the call
- **AND** this is the first `start_exercise` for it in the call
- **THEN** the tool returns `already_answered` with the outcome mapped from the rating
- **AND** the call is not paused

#### Scenario: Flashcard re-rated with the same rating
- **WHEN** the call is paused on a flashcard retry
- **AND** the learner reopens the rating and picks the same rating again
- **THEN** that rating counts as the result and the call resumes

#### Scenario: Call ending
- **WHEN** `start_exercise` arrives after the call has started ending
- **THEN** the tool returns `error: unknown_block`
- **AND** the call is not paused

### Requirement: Exercise answered through normal attempts
The learner SHALL answer an exercise in the lesson view with the normal attempt endpoint and normal grading, Socratic follow-ups included. The call SHALL add no endpoint or field to attempts, and spoken questions and answers SHALL produce no attempt, grade or evidence.

#### Scenario: Spoken answer
- **WHEN** the learner answers a teacher question aloud
- **THEN** no attempt, grade or evidence is created

#### Scenario: Written answer
- **WHEN** the learner answers the exercise in the lesson view
- **THEN** a normal attempt is created and graded

### Requirement: Exercise result sent to the teacher
When the exercise reaches its final outcome during a pause, the app SHALL send `[exercise_result] block=<id> outcome=correct|partial|wrong|pending feedback="<text>"` before clearing the paused state and returning the microphone. An attempt with a Socratic follow-up is not final. Feedback is escaped, single-line and at most 500 characters cut at a word.

#### Scenario: Wrong answer
- **WHEN** the learner's attempt is graded incorrect with no follow-up
- **THEN** the message has `outcome=wrong`
- **AND** is sent before the pause clears

#### Scenario: Follow-up pending
- **WHEN** the attempt has a Socratic follow-up
- **THEN** no message is sent yet

#### Scenario: Ungraded
- **WHEN** the attempt is saved but grading did not finish
- **THEN** the message has `outcome=pending`

### Requirement: Resume after the result
When the result message has been sent, the app SHALL clear the paused state, remove the highlight, show "Il professore commenta il tuo risultato…", and restore the microphone to the state the learner had chosen before the pause (a choice made during the pause stays).

#### Scenario: Mic restored
- **WHEN** the learner had the microphone on before the pause
- **AND** did not touch it during it
- **THEN** the microphone is on again after the result is sent

#### Scenario: Learner unmuted
- **WHEN** the learner unmuted during the pause
- **THEN** the microphone stays unmuted

### Requirement: Call limit of 30 minutes
The call SHALL last at most 30 minutes (`max_duration_seconds` = 1800), counted from the moment the connection opens, paused time included. At the limit the app SHALL send `[time_limit]`, the teacher SHALL say goodbye and call `end_call(time_limit)`; if the call has not ended 20 seconds after `[time_limit]`, the app SHALL end it. The app SHALL then show the Ended state with the limit reason line.

#### Scenario: Limit reached
- **WHEN** 30 minutes have passed since the connection
- **THEN** the call ends with reason `time_limit`
- **AND** the strip says the 30-minute limit was reached

#### Scenario: Teacher says goodbye
- **WHEN** the app sends `[time_limit]`
- **THEN** the teacher says goodbye and calls `end_call(time_limit)`

#### Scenario: No goodbye in time
- **WHEN** the call has not ended 20 seconds after `[time_limit]`
- **THEN** the app ends the call with reason `time_limit`

### Requirement: Time display and near-limit notice
While a call runs, the bar SHALL show the elapsed time as `mm:ss / 30:00`. From 25:00 the limit part SHALL become "Restano 5 min" and from 29:00 "Ultimo minuto".

#### Scenario: Near limit
- **WHEN** 25 minutes have elapsed
- **THEN** the pill "Restano 5 min" replaces "/ 30:00"

#### Scenario: Last minute
- **WHEN** 29 minutes have elapsed
- **THEN** the pill reads "Ultimo minuto"

### Requirement: Silence guard
While the call is not paused, after 2 minutes without learner speech the app SHALL send `[silence_check]`; after 1 more minute without learner speech it SHALL send `[silence_timeout]`. Learner speech SHALL reset the guard. If the call is still open 20 seconds after a `*_timeout` message, the app SHALL end it itself with the same reason.

#### Scenario: Silence check
- **WHEN** the learner is silent for 2 minutes
- **THEN** `[silence_check]` is sent

#### Scenario: Silence timeout
- **WHEN** the learner stays silent 1 more minute
- **THEN** `[silence_timeout]` is sent
- **AND** the call ends with reason `silence`

### Requirement: Paused guard
While paused on an exercise, after 10 minutes the app SHALL unmute the microphone and send `[pause_check] block=<id>` (the call stays paused); after 1 more minute without learner speech it SHALL send `[pause_timeout] block=<id>` and the call ends with reason `paused_timeout`. If the learner answers, the 10-minute timer SHALL start again.

#### Scenario: Pause check
- **WHEN** the call has been paused 10 minutes
- **THEN** the microphone is unmuted
- **AND** `[pause_check]` is sent
- **AND** the call stays paused

#### Scenario: Pause timeout
- **WHEN** no learner speech for 1 more minute
- **THEN** `[pause_timeout]` is sent
- **AND** the call ends

### Requirement: Teacher ends the call
When the teacher calls `end_call` with a reason (`lesson_finished`, `learner_request`, `time_limit`, `silence`, `paused_timeout`), the backend SHALL send the end event after the last sentence; the app SHALL end the call when that speech has finished playing, report the end to the backend and show the Ended state. An unknown reason SHALL be treated as `learner_request`.

#### Scenario: Lesson finished
- **WHEN** the teacher calls `end_call(lesson_finished)`
- **THEN** the Ended strip shows "Il professore ha finito la lezione."

### Requirement: End call always available
The «End call» button SHALL be visible in the Connecting, Active and Paused states, with no confirmation dialog, and tapping it SHALL stop the audio at once and show the Ended state. An ongoing Android notification with a «Termina chiamata» action SHALL be shown while a call runs.

#### Scenario: Paused
- **WHEN** the call is paused on an exercise
- **THEN** the End call button is visible
- **AND** ends the call with one tap

#### Scenario: Notification
- **WHEN** a call is running
- **THEN** an ongoing notification with an end action is shown
- **AND** using it ends the call

### Requirement: Ended summary strip
After any end, the bar SHALL become a summary strip showing the duration, a reason line when the end was not the learner's choice (limit, silence, paused guard, teacher finished), a note that spoken questions are not graded, and actions «Richiama» and «Chiudi». It SHALL NOT auto-dismiss.

#### Scenario: Silence end
- **WHEN** the call ended by the silence guard
- **THEN** the strip shows "La chiamata è finita perché non rispondevi."

### Requirement: End reported to the backend exactly once with retry
When the call ends for any reason, the app SHALL send `POST /calls/{id}/end` with an empty body, retrying on network and 5xx errors and not retrying on `call_unavailable`.

#### Scenario: Network error
- **WHEN** the end request fails with a network error
- **THEN** the app retries after increasing delays

#### Scenario: Feature off
- **WHEN** the end request returns `503 call_unavailable`
- **THEN** the app stops retrying

### Requirement: No conversation content is stored
The backend and the app SHALL store and log no call audio and no transcript. The conversation with the LLM SHALL live only in memory for the duration of the call. The backend SHALL keep only bookkeeping per call: user, lesson, start, end and duration in seconds. The prompt SHALL NOT be logged.

#### Scenario: After a call
- **WHEN** a call has ended
- **THEN** only the bookkeeping fields exist for it
- **AND** no transcript or audio is kept

### Requirement: Start opens a call session
When the app calls `POST /lessons/{id}/call`, the system SHALL check the user's LLM key, build the per-session prompt, record the call as open and answer `200` with `call_id`, `started_at`, `max_duration_seconds` and the month figures. The response SHALL NOT carry any provider token or provider configuration.

#### Scenario: Successful start
- **WHEN** the feature is configured
- **AND** the lesson is the user's
- **AND** the user has an LLM key
- **THEN** the response contains `call_id`, `started_at`, `max_duration_seconds` and the month figures
- **AND** the call is stored with no end time

#### Scenario: No LLM key
- **WHEN** the user has no LLM key
- **THEN** the answer is `409 llm_key_missing`
- **AND** no call is recorded

### Requirement: One connection per call
After a successful start the app SHALL open one WebSocket to the backend for the whole call, authenticated with the same Bearer token as every other request and bound to the `call_id`. Learner audio SHALL travel as PCM 16 kHz mono; teacher audio and call events SHALL travel back on the same connection. A connection for an unknown, foreign or closed call SHALL be refused.

#### Scenario: Connection opened
- **WHEN** the app opens the connection with a valid token and its own open `call_id`
- **THEN** the backend accepts it and the call bar leaves the Connecting state

#### Scenario: Foreign call
- **WHEN** the `call_id` belongs to another user or is closed
- **THEN** the connection is refused

### Requirement: Turn-based exchange
When the connection opens, the backend SHALL start the first teacher turn without learner input. The app SHALL close the learner's utterance when it detects silence after speech. The backend SHALL transcribe it with the server's STT provider, ask the user's LLM with the per-session prompt and the conversation so far, and send the streamed reply as speech, sentence by sentence (Ogg Opus mono), through the server's TTS provider.

#### Scenario: Learner asks a question
- **WHEN** the learner speaks and then stays silent
- **THEN** the utterance is sent and transcribed
- **AND** the teacher's reply starts playing after its first sentence is synthesised, before the whole reply is generated

#### Scenario: Teacher opens the call
- **WHEN** the connection opens
- **THEN** the teacher speaks first, without waiting for the learner

#### Scenario: Microphone muted
- **WHEN** the learner has muted the microphone
- **THEN** no utterance is sent

### Requirement: No interruption while the teacher speaks
In this version the learner SHALL NOT interrupt the teacher: while teacher speech is playing, the app SHALL NOT send a new utterance, and it SHALL tell the backend when playback of the teacher's speech has finished. The protocol SHALL already carry the events a later realtime version needs (speech started, speech ended, partial text, stop speaking, interrupt), even if the turn-based version does not use all of them.

#### Scenario: Learner talks over the teacher
- **WHEN** the learner speaks while the teacher's speech is playing
- **THEN** no utterance is sent for that speech
- **AND** the teacher's speech continues

### Requirement: Teacher tools run through the app
When the LLM calls `show_block`, `start_exercise` or `end_call`, the backend SHALL send the call to the app on the connection, wait for the app's tool result and give that result to the LLM. Messages the app writes for the teacher (`[exercise_result]`, `[silence_check]`, `[pause_check]` and the others) SHALL reach the LLM as user messages on the same conversation.

#### Scenario: Show block
- **WHEN** the LLM calls `show_block` with a block id
- **THEN** the app scrolls the lesson and answers the tool result
- **AND** the LLM receives that result before continuing

#### Scenario: App message
- **WHEN** the app sends `[exercise_result]` on the connection
- **THEN** the LLM receives it as a user message and the teacher replies

#### Scenario: Pause enforced by the session
- **WHEN** `start_exercise` answers that the call is paused
- **THEN** the backend requests no further LLM reply until the app sends a message (`[exercise_result]`, `[pause_check]`, `[pause_timeout]`) or the learner speaks

#### Scenario: Silent exercise start refused
- **WHEN** the LLM calls `start_exercise` in a reply that has no spoken text since the last learner utterance or app message
- **THEN** the backend does not send the call to the app and does not pause
- **AND** the LLM receives the tool result `error: speak_first`, followed by an instruction to speak first (after a wrong or partial result: the idea that went wrong, without the solution), and is asked to reply again

### Requirement: Teacher waits for the exercise outcome before continuing
At every exercise block the teacher SHALL send the learner to it with `start_exercise` instead of asking it aloud. When the call is paused, the teacher SHALL end its turn and go on only after the `[exercise_result]` for that block, commenting without the solution. When the tool answers `already_answered`, the teacher SHALL follow the instruction in the result. Grading is unchanged.

#### Scenario: Paused exercise
- **WHEN** `start_exercise` answers that the call is paused
- **THEN** the teacher ends its turn without speaking
- **AND** it does not go on to the next block before the `[exercise_result]` for that block arrives

#### Scenario: Exercise not paused
- **WHEN** `start_exercise` answers `already_answered outcome=correct` (with or without ` retry=no`), `error: not_an_exercise` or `error: lesson_completed`
- **THEN** the teacher goes on with the lesson without waiting for an `[exercise_result]`

#### Scenario: Earlier wrong answer
- **WHEN** `start_exercise` answers `already_answered outcome=wrong` or `already_answered outcome=partial`
- **THEN** the teacher comments on the earlier outcome without giving the solution
- **AND** it either calls `start_exercise` on the same block again or goes on with the lesson, never both

#### Scenario: Earlier answer that cannot be retried
- **WHEN** `start_exercise` answers `already_answered outcome=wrong retry=no`
- **THEN** the teacher comments without the solution and goes on, without offering a retry

### Requirement: Failed start leaves no call
If the start cannot complete (no LLM key, LLM budget exhausted, lesson not found, a provider unavailable), the system SHALL answer with the matching error and SHALL NOT record a call.

#### Scenario: No LLM key
- **WHEN** the user has no LLM key
- **THEN** the answer is `409 llm_key_missing`
- **AND** no call row exists

#### Scenario: LLM budget exhausted
- **WHEN** the user's daily LLM token budget is exhausted
- **THEN** the answer is `429 llm_budget_exceeded`, as for the other LLM features
- **AND** no call row exists

### Requirement: Call duration measured by the backend
When the backend receives an end request, or the call's connection closes, it SHALL close the call with the duration it measured from the connection being opened to its end, capped at 1800 seconds, or 0 seconds if the connection never opened, and answer `200`. The answer includes the updated month figures.

#### Scenario: Normal end
- **WHEN** a call connected for 10 minutes is ended
- **THEN** it is closed with 600 seconds

#### Scenario: Never connected
- **WHEN** a call is ended before its connection opened
- **THEN** it is closed with 0 seconds

### Requirement: Repeated end changes nothing
A repeated end request on a closed call SHALL answer `200` with the stored values, change nothing and never count the minutes twice. An unknown or foreign call SHALL answer `404 not_found`.

#### Scenario: Repeat
- **WHEN** the call is already closed
- **THEN** the stored duration is returned
- **AND** the month count is unchanged

#### Scenario: Foreign call
- **WHEN** the call belongs to another user
- **THEN** the answer is `404 not_found`

### Requirement: Backend closes stale calls
The backend SHALL periodically (every 5 minutes) close every call still open 35 minutes after its start, with the duration it measured if the connection opened, capped at 1800 seconds, and 0 seconds otherwise.

#### Scenario: Never connected
- **WHEN** a call is open 35 minutes after start and its connection never opened
- **THEN** it is closed with 0 seconds

#### Scenario: Connection lost without end
- **WHEN** a call is open 35 minutes after start and its connection had opened
- **THEN** it is closed with the measured duration, at most 1800 seconds

### Requirement: TTS budget during a call
When the server's monthly TTS character cap is already reached, the call SHALL NOT be offered (`available: false`) and the start SHALL answer `503 call_unavailable`. A call already running SHALL NOT be stopped by the cap: its speech characters SHALL be counted against the same monthly budget as read-aloud but not refused.

#### Scenario: Cap reached before the call
- **WHEN** the monthly TTS character cap is reached
- **THEN** the availability endpoint answers `available: false`

#### Scenario: Cap reached during the call
- **WHEN** the cap is reached while a call is running
- **THEN** the teacher keeps speaking until the call ends
- **AND** the characters are counted

### Requirement: Read-aloud and dictation stop during a call
When a call starts, the app SHALL stop any read-aloud playback and disable dictation until the call ends.

#### Scenario: Read-aloud playing at start
- **WHEN** the learner starts a call while a block is being read aloud
- **THEN** the read-aloud stops before the call connects

#### Scenario: Dictation during a call
- **WHEN** a call is running
- **THEN** the dictation control is disabled
- **AND** it is enabled again when the call ends

### Requirement: Retry after already_answered
When the block cannot take a new attempt (for example a checked single-choice quiz, a graded open answer, or an exercise whose attempts are used up), the result SHALL end with ` retry=no`, and every `start_exercise` on that block SHALL return it without pausing. Otherwise a later `start_exercise` on the same block in the same call, or one sent after an `[exercise_result]` for that block in this call, SHALL pause the call as usual, so that the learner can try again.

#### Scenario: Retry after already answered
- **WHEN** `start_exercise` already answered `already_answered` for a block in this call
- **AND** the teacher calls `start_exercise` on the same block again
- **THEN** the call is paused
- **AND** the tool returns the paused string

#### Scenario: No retry possible
- **WHEN** the block was answered before the call and cannot take a new attempt
- **THEN** every `start_exercise` on it in the call returns `already_answered outcome=<outcome> retry=no`
- **AND** the call is never paused on it

### Requirement: Instruction in the already_answered result
Every `already_answered` result SHALL end with `: ` followed by a short English instruction for the teacher, fixed by the app for each case. The instruction never asks for the solution; after a result that cannot be retried it allows one short hint on the method.

#### Scenario: Instruction for an earlier correct answer
- **WHEN** the tool returns `already_answered outcome=correct`
- **THEN** the instruction says to tell them in one short sentence they got it right last time, then go on to the next block

#### Scenario: Instruction when a retry is possible
- **WHEN** the tool returns `already_answered outcome=partial` or `outcome=wrong` without ` retry=no`
- **THEN** the instruction says to tell them in one short sentence how it went, with no solution, then either call `start_exercise` on this block once more or go on to the next block

#### Scenario: Instruction in the result
- **WHEN** the tool returns `already_answered outcome=wrong retry=no`
- **THEN** the result continues with `: ` and the instruction to say how it went in one short sentence, with no solution, and go on

### Requirement: Instruction after a failed retry
When the `[exercise_result]` of a retry that followed an `already_answered` in this call is `partial` or `wrong`, the app SHALL append to it `: ` and the instruction to say kindly it is still not right, explain the key idea in one or two sentences without the solution, then go on to the next block.

#### Scenario: Second wrong after a retry
- **WHEN** the learner retries a block after `already_answered` and the result is wrong
- **THEN** the `[exercise_result]` carries the instruction to explain the key idea briefly and go on

### Requirement: Open answer sent before the call
`start_exercise` on an open answer that was sent before the call, and that is neither being graded nor waiting for a follow-up answer, SHALL NOT pause the call. It SHALL return `already_answered outcome=<correct|partial|wrong> retry=no` with the usual instruction when the app knows the outcome, even without the grader's feedback, and otherwise `already_answered outcome=pending retry=no: say in one short sentence that their answer is still waiting to be graded, then go on to the next block`.

#### Scenario: Open answer graded before the call
- **WHEN** the open answer was sent and graded before the call
- **THEN** the tool returns `already_answered` with its outcome and ` retry=no`
- **AND** the call is not paused

#### Scenario: Open answer not graded yet
- **WHEN** the open answer was sent before the call and has no outcome yet
- **AND** it is not being graded now
- **THEN** the tool returns `already_answered outcome=pending retry=no` with the instruction above
- **AND** the call is not paused

#### Scenario: Open answer being graded
- **WHEN** the open answer is being graded, or waits for a follow-up answer
- **THEN** the call pauses until the grade or the follow-up answer arrives
