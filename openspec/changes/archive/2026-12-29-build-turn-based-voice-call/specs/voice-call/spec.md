# Spec Delta

## ADDED Requirements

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
At every exercise block the teacher SHALL send the learner to it with `start_exercise` instead of asking it aloud. When the tool answers that the call is paused, the teacher SHALL end its turn and continue the lesson only after the `[exercise_result]` for that block, commenting on the outcome without the solution; app messages such as `[pause_check]` may make it speak during the pause. Grading is unchanged.

#### Scenario: Paused exercise
- **WHEN** `start_exercise` answers that the call is paused
- **THEN** the teacher ends its turn without speaking
- **AND** it does not go on to the next block before the `[exercise_result]` for that block arrives

#### Scenario: Exercise not paused
- **WHEN** `start_exercise` answers `already_answered outcome=correct`, `error: not_an_exercise` or `error: lesson_completed`
- **THEN** the teacher goes on with the lesson without waiting for an `[exercise_result]`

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

## MODIFIED Requirements

### Requirement: Exercise pauses the call
When the teacher calls `start_exercise` with an exercise block id, the app SHALL scroll to and highlight the block, enter the Paused state, mute the microphone (the learner can unmute) and return the string "paused, waiting: end your turn now; the outcome arrives as [exercise_result], and then you speak again".

#### Scenario: Pause
- **WHEN** the teacher calls `start_exercise` on a quiz block
- **THEN** the call state is Paused
- **AND** the microphone is muted
- **AND** the tool returns the paused string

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

### Requirement: start_exercise refusals
The `start_exercise` tool SHALL NOT pause the call and SHALL return `error: unknown_block` for an unknown id or while the call is ending, `error: not_an_exercise` for a block that is not one of the six exercise types, `error: lesson_completed` for a completed lesson, and `already_answered outcome=correct` when the last attempt on the block is correct.

#### Scenario: Not an exercise
- **WHEN** the block is a text block
- **THEN** the tool returns `error: not_an_exercise`
- **AND** the call is not paused

#### Scenario: Already correct
- **WHEN** the last attempt on the block is correct
- **THEN** the tool returns `already_answered outcome=correct`
- **AND** the call is not paused

#### Scenario: Call ending
- **WHEN** `start_exercise` arrives after the call has started ending
- **THEN** the tool returns `error: unknown_block`
- **AND** the call is not paused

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

### Requirement: Call offered only when configured
The call SHALL exist only when the server has a speech-to-text provider configured, a text-to-speech provider fast enough for a conversation (a remote provider, not the local engine) and `TEACH_ME_CALL_MONTHLY_MINUTES` set. The call SHALL use the same providers as dictation and read-aloud, with no configuration of its own. When the feature is not configured, the start and end endpoints SHALL answer `503 call_unavailable`.

#### Scenario: Feature not configured
- **WHEN** the server lacks one of these settings
- **THEN** `POST /lessons/{id}/call` and `POST /calls/{id}/end` answer `503 call_unavailable`
- **AND** no local fallback is offered

#### Scenario: Local speech synthesis
- **WHEN** the configured text-to-speech provider is the local engine
- **THEN** the feature is not configured

### Requirement: Per-session prompt carries the lesson without solutions
The per-session prompt SHALL consist of the teacher prompt followed by the whole lesson as compact text, every block in order with its id. Exercises SHALL carry their type and text and SHALL NOT carry solutions, correct answers or rubrics. The prompt SHALL stay in the backend, as the system prompt of the call's LLM conversation, in the topic language, and SHALL NOT be sent to the app.

#### Scenario: Prompt content
- **WHEN** a call is started on a lesson with an exercise
- **THEN** the prompt lists blocks in order with ids
- **AND** the exercise has no correct answer

#### Scenario: Prompt not sent to the app
- **WHEN** a call is started
- **THEN** neither the start response nor the connection carries the prompt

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

### Requirement: Teacher ends the call
When the teacher calls `end_call` with a reason (`lesson_finished`, `learner_request`, `time_limit`, `silence`, `paused_timeout`), the backend SHALL send the end event after the last sentence; the app SHALL end the call when that speech has finished playing, report the end to the backend and show the Ended state. An unknown reason SHALL be treated as `learner_request`.

#### Scenario: Lesson finished
- **WHEN** the teacher calls `end_call(lesson_finished)`
- **THEN** the Ended strip shows "Il professore ha finito la lezione."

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

## REMOVED Requirements

### Requirement: Failed start records nothing
**Reason**: Its token-failure case no longer exists.
**Migration**: Replaced by "Failed start leaves no call".

### Requirement: Closing a call and its duration
**Reason**: The duration no longer comes from ElevenLabs.
**Migration**: Replaced by "Call duration measured by the backend".

### Requirement: End is idempotent
**Reason**: The end request no longer has a `conversation_id` body to validate.
**Migration**: Replaced by "Repeated end changes nothing".

### Requirement: Stale calls are closed by the backend
**Reason**: Stale calls no longer have an ElevenLabs conversation to query.
**Migration**: Replaced by "Backend closes stale calls".

### Requirement: Start returns token, prompt and bookkeeping
**Reason**: The call no longer uses ElevenLabs Agents; there is no conversation token or provider configuration to return.
**Migration**: Replaced by "Start opens a call session" and "One connection per call".

### Requirement: Android opens the conversation with the token only
**Reason**: The ElevenLabs Android SDK is removed; the app talks to the backend on its own connection.
**Migration**: Replaced by "One connection per call".
