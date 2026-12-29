# voice-call

## Purpose

Describes how the voice call with a teacher inside a generated lesson behaves: configuration and availability, starting and ending a call, pausing on exercises, guards and limits, minute accounting and privacy.

## Requirements

### Requirement: Call offered only when configured
The call SHALL exist only when the server has `TEACH_ME_ELEVENLABS_AGENT_ID`, `TEACH_ME_ELEVENLABS_API_KEY` and `TEACH_ME_CALL_MONTHLY_MINUTES` all set. There is no local fallback. When the feature is not configured, the start and end endpoints SHALL answer `503 call_unavailable`.

#### Scenario: Feature not configured
- **WHEN** the server lacks one of the three variables
- **THEN** `POST /lessons/{id}/call` and `POST /calls/{id}/end` answer `503 call_unavailable`
- **AND** no local fallback is offered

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

### Requirement: Start returns token, prompt and bookkeeping
When the app calls `POST /lessons/{id}/call`, the system SHALL build the per-session prompt, obtain a conversation token from ElevenLabs for the configured agent, record the call as open, and answer `200` with `call_id`, `conversation_token`, `session_config`, `started_at`, `max_duration_seconds` and the month figures.

#### Scenario: Successful start
- **WHEN** the feature is configured
- **AND** the lesson is the user's
- **THEN** the response contains the fields above
- **AND** the call is stored with no end time

### Requirement: Failed start records nothing
If ElevenLabs refuses or fails to issue the token, the system SHALL answer `502 upstream_failed` and SHALL NOT record a call.

#### Scenario: Token failure
- **WHEN** ElevenLabs fails to issue a token
- **THEN** the answer is `502 upstream_failed`
- **AND** no call row exists

### Requirement: Per-session prompt carries the lesson without solutions
The per-session prompt SHALL consist of the teacher prompt followed by the whole lesson as compact text, every block in order with its id. Exercises SHALL carry their type and text and SHALL NOT carry solutions, correct answers or rubrics. The backend SHALL deliver it in `session_config` as a `conversation_config_override` with the prompt and the topic language.

#### Scenario: Prompt content
- **WHEN** a call is started on a lesson with an exercise
- **THEN** the prompt lists blocks in order with ids
- **AND** the exercise has no correct answer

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
When the learner starts a call, the app SHALL show a first-call dialog (once per device, separate from the dictation flag), then request `RECORD_AUDIO`. If permission is denied, no bar SHALL appear and the lesson SHALL stay usable.

#### Scenario: First call
- **WHEN** the learner starts a call for the first time on the device
- **THEN** the explanatory dialog appears before the system permission dialog

#### Scenario: Denied
- **WHEN** the microphone permission is denied
- **THEN** no call bar appears

### Requirement: Connecting state and teacher-led lesson
While the conversation opens, the app SHALL show the bar in Connecting state with End call always available. Once connected, the teacher SHALL lead through the lesson blocks in order, and the app SHALL scroll the lesson to each block the teacher names with `show_block`.

#### Scenario: Teacher shows a block
- **WHEN** the teacher calls `show_block` with a known block id
- **THEN** the lesson scrolls to that block
- **AND** the tool returns `ok`

#### Scenario: Unknown block
- **WHEN** the block id is not in the lesson
- **THEN** the tool returns `error: unknown_block`

### Requirement: Connect failure
If the conversation does not open or the start request fails, the app SHALL show the Error state with a retry action. Retry SHALL start a new call.

#### Scenario: Start fails
- **WHEN** the start request or connection fails
- **THEN** the bar shows the Error state with "Riprova" and "Chiudi"

### Requirement: Exercise pauses the call
When the teacher calls `start_exercise` with an exercise block id, the app SHALL scroll to and highlight the block, enter the Paused state, mute the microphone (the learner can unmute) and return the string "paused, waiting: end your turn now without speaking or calling tools; the outcome will arrive as [exercise_result]".

#### Scenario: Pause
- **WHEN** the teacher calls `start_exercise` on a quiz block
- **THEN** the call state is Paused
- **AND** the microphone is muted
- **AND** the tool returns the paused string

### Requirement: start_exercise refusals
The `start_exercise` tool SHALL NOT pause the call and SHALL return `error: unknown_block` for an unknown id, `error: not_an_exercise` for a block that is not one of the six exercise types, `error: lesson_completed` for a completed lesson, and `already_answered outcome=correct` when the last attempt on the block is correct.

#### Scenario: Not an exercise
- **WHEN** the block is a text block
- **THEN** the tool returns `error: not_an_exercise`
- **AND** the call is not paused

#### Scenario: Already correct
- **WHEN** the last attempt on the block is correct
- **THEN** the tool returns `already_answered outcome=correct`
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
The call SHALL last at most 30 minutes (`max_duration_seconds` = 1800), counted from the moment the conversation connects, paused time included. At the limit the call SHALL end and the app SHALL show the Ended state with the limit reason line.

#### Scenario: Limit reached
- **WHEN** 30 minutes have passed since the connection
- **THEN** the call ends with reason `time_limit`
- **AND** the strip says the 30-minute limit was reached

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
When the teacher calls `end_call` with a reason (`lesson_finished`, `learner_request`, `time_limit`, `silence`, `paused_timeout`), the app SHALL let the current speech finish, end the conversation, report the end to the backend and show the Ended state. An unknown reason SHALL be treated as `learner_request`.

#### Scenario: Lesson finished
- **WHEN** the teacher calls `end_call(lesson_finished)`
- **THEN** the Ended strip shows "Il professore ha finito la lezione."

### Requirement: End call always available
The «End call» button SHALL be visible in the Connecting, Active, Paused and Reconnecting states, with no confirmation dialog, and tapping it SHALL stop the audio at once and show the Ended state. An ongoing Android notification with an «End call» action SHALL be shown while a call runs.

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
When the conversation ends for any reason, the app SHALL send `POST /calls/{id}/end` with the ElevenLabs `conversation_id` (or `null` if it never opened), retrying on network and 5xx errors and not retrying on `call_unavailable`.

#### Scenario: Network error
- **WHEN** the end request fails with a network error
- **THEN** the app retries after increasing delays

#### Scenario: Feature off
- **WHEN** the end request returns `503 call_unavailable`
- **THEN** the app stops retrying

### Requirement: Closing a call and its duration
When the backend receives an end request, it SHALL close the call with the duration read from ElevenLabs. If the conversation id is null or ElevenLabs cannot give the duration, it SHALL use the wall-clock time since start, capped at 1800 seconds, and answer `200` regardless. The answer includes the updated month figures.

#### Scenario: ElevenLabs unavailable
- **WHEN** ElevenLabs errors when asked for the duration
- **THEN** the call closes with elapsed seconds capped at 1800
- **AND** the answer is `200`

### Requirement: End is idempotent
A repeated end request on a closed call SHALL answer `200` with the stored values, change nothing, ignore a different `conversation_id` and never count the minutes twice. A malformed `conversation_id` SHALL answer `422 validation_failed` and an unknown or foreign call `404 not_found`.

#### Scenario: Repeat
- **WHEN** the call is already closed
- **THEN** the stored duration is returned
- **AND** the month count is unchanged

#### Scenario: Bad body
- **WHEN** `conversation_id` is missing or outside 1–128 characters
- **THEN** the answer is `422 validation_failed`

### Requirement: Stale calls are closed by the backend
The backend SHALL periodically (every 5 minutes) close every call still open 35 minutes after its start. With a stored conversation id it SHALL read the duration from ElevenLabs (404 counts 0 seconds); otherwise, or on any other failure, it SHALL close the call with 1800 seconds.

#### Scenario: No conversation id
- **WHEN** a call is open 35 minutes after start and has no stored conversation id
- **THEN** it is closed with 1800 seconds

#### Scenario: Unknown conversation
- **WHEN** ElevenLabs answers 404 for the stored id
- **THEN** the call is closed with 0 seconds

### Requirement: No conversation content is stored
The backend and the app SHALL store and log no call audio and no transcript. The backend SHALL keep only bookkeeping per call: user, lesson, start, end, ElevenLabs conversation id and duration in seconds. The conversation token and prompt SHALL NOT be logged.

#### Scenario: After a call
- **WHEN** a call has ended
- **THEN** only the bookkeeping fields exist for it

### Requirement: Android opens the conversation with the token only
The Android app SHALL open the conversation with the conversation token only; it does not yet map `session_config` to the SDK overrides.

#### Scenario: Open conversation
- **WHEN** the app opens a conversation
- **THEN** only the token is passed to the SDK
