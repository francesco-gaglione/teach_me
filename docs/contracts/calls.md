# Contract: voice call with a teacher

> Shared contract between backend and app. Owner: tech lead. Version: **v1.2.1** (2026-12-17). Design: ADR 0026 (Decisions #105, #106, #107); UI: `docs/design/screens/lesson-call.md`.
> The conventions of `api-conventions.md` apply (envelope of errors §7, ids §4, dates §5). Paths omit the `/api/v1` prefix.

## 1. Concepts

- **Call**: a realtime voice conversation between the learner and a teacher agent on ElevenLabs Agents, inside one lesson (ADR 0026 §1). The app talks to ElevenLabs directly; the backend only issues the conversation token with the per-session prompt and keeps the bookkeeping of the call.
- **Per-session prompt**: built by the backend at start: the teacher prompt (`backend/prompts/`, Decision #105) followed by the whole lesson as compact text, every block in order with its `id` (`sdui.md` §3). Exercises carry their type and text, never solutions, correct answers or rubrics.
- **Bookkeeping**: the backend stores, per call, user, lesson, start, end, ElevenLabs conversation id and duration in seconds. It stores and logs no audio and no transcript (ADR 0026 §8).
- **Feature configured**: the call exists only when the server has `TEACH_ME_ELEVENLABS_AGENT_ID`, `TEACH_ME_ELEVENLABS_API_KEY` and `TEACH_ME_CALL_MONTHLY_MINUTES` all set (ADR 0026 §9). Otherwise every endpoint of §3–§4 answers `503 call_unavailable` and §2 says `available: false`. There is no local fallback.
- **Monthly minutes**: the sum of `duration_seconds` of the user's closed calls that started in the current UTC calendar month, rounded up to whole minutes; calls still open count 0 until closed (ADR 0026 §11).
- **Threshold**: `TEACH_ME_CALL_MONTHLY_MINUTES`, whole minutes > 0, no default. `over_threshold` is `true` when the monthly minutes **reach** the threshold (`minutes_used_this_month >= monthly_threshold_minutes`). It only drives a warning: no endpoint ever refuses a call because of it.
- **Length**: a call lasts at most 30 minutes (`max_duration_seconds = 1800`), counted from the moment the conversation connects. Time paused on an exercise counts (one running clock, `lesson-call.md` §6).
- **Grading**: nothing said in the call is graded. Exercises are answered in the lesson view with the normal `POST /lessons/{id}/attempts` (`lessons.md` §5); the call adds no endpoint and no field to attempts.

## 2. Availability

### 2.1 `GET /calls/availability` → `200`

Tells the app whether to offer the call and whether to show the monthly warning before starting (`lesson-call.md` §1, §7). It never fails because the feature is off.

```json
{
  "available": true,
  "minutes_used_this_month": 42,
  "monthly_threshold_minutes": 120,
  "over_threshold": false,
  "max_duration_seconds": 1800
}
```

| Field | Type | Notes |
|---|---|---|
| `available` | bool | `false` when the feature is not configured (§1) |
| `minutes_used_this_month` | integer ≥ 0 \| null | §1; `null` when `available` is `false` |
| `monthly_threshold_minutes` | integer > 0 \| null | §1; `null` when `available` is `false` |
| `over_threshold` | bool | `false` when `available` is `false` |
| `max_duration_seconds` | integer | always `1800` |

## 3. Start a call

### 3.1 `POST /lessons/{id}/call` → `200`

No request body (an empty body or `{}` is accepted). Any lesson of the user can be called, `completed` included (`lesson-call.md` §1).

The backend, in order: checks the feature is configured; checks the lesson is the user's; builds the per-session prompt (§1); asks ElevenLabs for a conversation token for the configured agent; records the start of the call (`ended_at = null`); answers. No call is recorded when any step fails.

```json
{
  "call_id": "01933b4e-8f2a-7c3d-9e1f-2a3b4c5d6e7f",
  "conversation_token": "<opaque>",
  "session_config": {},
  "started_at": "2026-12-16T18:02:11.204Z",
  "max_duration_seconds": 1800,
  "minutes_used_this_month": 42,
  "monthly_threshold_minutes": 120,
  "over_threshold": false
}
```

| Field | Type | Notes |
|---|---|---|
| `call_id` | UUID | id of the call, used by §4 |
| `conversation_token` | string | opaque, short-lived; the app hands it to the ElevenLabs SDK to open the conversation and never parses or stores it |
| `session_config` | object | opaque; the app passes it unchanged to the ElevenLabs SDK when it opens the conversation. It exists so the backend can deliver per-session settings (prompt with the lesson, call id) if ElevenLabs needs them from the client; may be `{}`. Its content is owned by the backend and may change without a contract version. From v1.2 the backend sends `{"conversation_config_override": {"agent": {"prompt": {"prompt": "<per-session prompt>"}, "language": "<content language code>"}}}`, the ElevenLabs `conversation_initiation_client_data` override shape used by prototype #109 (`prototypes/109-elevenlabs-agent/harness.mjs`). The ElevenLabs token endpoint (`GET /v1/convai/conversation/token?agent_id=`) takes only the agent id, so the per-session prompt can reach ElevenLabs only through the client. The agent must allow the `prompt` and `language` overrides (`platform_settings.overrides`). |
| `started_at` | date | when the call was recorded |
| `max_duration_seconds` | integer | `1800` (§1) |
| `minutes_used_this_month` | integer ≥ 0 | §1, before this call |
| `monthly_threshold_minutes` | integer > 0 | §1 |
| `over_threshold` | bool | §1 |

The app shows the monthly warning from §2 **before** this request (`lesson-call.md` §7); the figures returned here are for display and checks only.

### 3.2 Errors

| HTTP | `code` | When |
|---|---|---|
| 400 | `invalid_id` | `{id}` is not a UUID |
| 404 | `not_found` | the lesson does not exist or is another user's |
| 502 | `upstream_failed` | ElevenLabs refused or failed to issue the token; no call recorded |
| 503 | `call_unavailable` | the feature is not configured (§1); checked first |

## 4. End a call

### 4.1 `POST /calls/{id}/end` → `200`

Sent by the app when the conversation ends for any reason (`end_call`, «End call», the 30-minute limit, a lost connection that did not come back, a connection that never opened).

```json
{ "conversation_id": "conv_abc123" }
```

| Field | Type | Notes |
|---|---|---|
| `conversation_id` | string 1–128 \| null | the ElevenLabs conversation id given by the SDK; required, `null` when the conversation never opened |

The backend reads the real duration of the conversation from ElevenLabs (stored as read, no cap) and closes the call (`ended_at`, `conversation_id`, `duration_seconds`). When `conversation_id` is `null`, or ElevenLabs cannot give the duration (error, timeout, conversation unknown), the call is still closed, with the wall-clock time since `started_at`, capped at 1800 seconds, as duration: the answer is `200` either way, never `502`.

The backend reads the duration from ElevenLabs `GET /v1/convai/conversations/{conversation_id}` and uses `metadata.call_duration_secs` only when the conversation `status` is `done` or `processing` (the call is over; post-call analysis may still run). `initiated`, `in-progress` or `failed`, a 404, an error or a timeout count as "ElevenLabs cannot give the duration" (wall-clock fallback, capped 1800).

```json
{
  "call_id": "01933b4e-8f2a-7c3d-9e1f-2a3b4c5d6e7f",
  "duration_seconds": 734,
  "minutes_used_this_month": 55,
  "monthly_threshold_minutes": 120,
  "over_threshold": false
}
```

`minutes_used_this_month` and `over_threshold` include this call.

**Idempotent.** A call is closed once. A repeated end on a closed call (by the app or after the backend closed it, §4.3) answers `200` with the stored values, changes nothing and never counts the minutes twice; a different `conversation_id` in the repeated request is ignored.

### 4.2 Errors

| HTTP | `code` | When |
|---|---|---|
| 400 | `invalid_id` | `{id}` is not a UUID |
| 404 | `not_found` | the call does not exist or is another user's |
| 422 | `validation_failed` | `conversation_id` missing, not a string or null, or outside 1–128 characters (`details`: `[{ "field": "conversation_id", "issue": "invalid" }]`) |
| 503 | `call_unavailable` | the feature is not configured (§1); checked first, also for a call already closed. An open call stays open and is closed by §4.3 if the feature comes back. The app stops retrying on this code |

### 4.3 Calls never ended

The app may never send §4.1 (crash, killed process, no network). The backend periodically, at least every 5 minutes, closes every call still open **35 minutes** after `started_at` (30-minute limit plus a 5-minute margin). It identifies the conversation by the conversation id stored on the call:

- **The call has a stored conversation id:** the backend reads it as in §4.1. A usable duration is stored as read. A 404 counts as "ElevenLabs confirms there is no conversation" and the duration is 0 (the conversation never opened). Any other outcome closes the call with 1800 seconds (the most it could have lasted): a deliberate overestimate, since the count only warns.
- **The call has no stored conversation id:** the call is closed with 1800 seconds.

The ElevenLabs WebRTC token endpoint returns the `conversation_id` together with the token; the start of a call (§3.1, issue #115) stores it on the call. A call without a stored id counts 1800 when it goes stale. The backend reads `conversation_id` from the token response when present and stores it at start (#115); whether ElevenLabs actually returns it is not verified, and when absent the call has no stored id.

There is no post-call webhook (ADR 0026, Alternatives rejected).

## 5. Client tools (run by the app)

The agent has exactly three client tools; the app runs them and returns at once. No other tool in v1.

| Tool | Parameters | What the app does | Returns |
|---|---|---|---|
| `show_block` | `block_id`: string | scrolls the lesson to the block (`lesson-call.md` §5.1) | `ok`; `error: unknown_block` when no block of the lesson has that id |
| `start_exercise` | `block_id`: string | scrolls to the exercise, highlights it, shows the paused state, pauses the call and mutes the microphone (the learner can unmute with a tap) (`lesson-call.md` §5) | `paused, waiting: end your turn now without speaking or calling tools; the outcome will arrive as [exercise_result]`; `error: unknown_block`; `error: not_an_exercise` when the block is not one of `quiz_single`, `quiz_multi`, `fill_blank`, `order_steps`, `flashcard`, `open_answer` (`sdui.md` §3–4); `already_answered outcome=correct` when the learner's last attempt on the block is `correct`: no pause; `error: lesson_completed` when the lesson is `completed` (attempts are refused, `lessons.md` §3): no pause. An exercise whose last attempt is `incorrect` or `partial` and can be retried pauses normally |
| `end_call` | `reason`: one of `lesson_finished`, `learner_request`, `time_limit`, `silence`, `paused_timeout` | lets the current teacher speech finish, ends the conversation, sends §4.1 and shows the Ended state with the reason line of `lesson-call.md` §4.1 (`learner_request` shows none) | `ok` |

The return values are the exact strings above, given to the agent as the tool result text; the teacher prompt (#113) reads them.

## 6. Messages from the app to the agent

The app sends these as user text messages in the conversation. Each starts with a tag in square brackets, on one line, so the teacher prompt can tell them from the learner's speech. They are the only messages the app writes on its own; the teacher prompt (#113) defines how the teacher reacts.

### 6.1 `[exercise_result]`

Sent once per `start_exercise`, when the exercise has its **final outcome**. The app sends the message first; then it clears the paused state, gives the microphone back (it returns to the learner's choice before the pause, `lesson-call.md` §8) and the teacher comments and resumes.

```
[exercise_result] block=<block_id> outcome=correct|partial|wrong|pending feedback="<text>"
```

- **Final outcome**: the outcome of the learner's last attempt on the block (`lessons.md` §5) once no further attempt is expected: `correct`; `pending`; or `incorrect` / `partial` with `grade.follow_up = null`. An attempt with a Socratic follow-up (`grade.follow_up` not null, `lessons.md` §5.1) is not final: the app waits for the next attempt. In any lesson, the first attempt during the pause that meets this rule ends the wait, even when the exercise would allow a retry (a wrong quiz in a standard lesson): the teacher comments and may send the learner back with a new `start_exercise`. Attempts made outside a pause are not reported.
- **outcome**: `Attempt.outcome` mapped as `correct` → `correct`, `partial` → `partial`, `incorrect` → `wrong`, `pending` → `pending`. `pending` covers grading that did not finish (`lessons.md` §5.1); the app does not wait for a late grade.
- **feedback**: `grade.feedback` of that attempt, empty (`feedback=""`) when there is none (`grade` null, local correction). Inside the quotes `\` becomes `\\`, `"` becomes `\"` and line breaks become a space; at most 500 characters, cut at a word.

Example: `[exercise_result] block=q_derivative outcome=wrong feedback="You applied the power rule to the constant."`

### 6.2 Guards and limit

The timers run in the app (ADR 0026 §10, §12–13; issue #120). The app sends the message; the teacher speaks; when the teacher must hang up it calls `end_call`. If the conversation is still open 20 seconds after a `*_timeout` or `[time_limit]` message, the app ends it itself with the same reason.

| Message | When | Teacher | App |
|---|---|---|---|
| `[silence_check]` | 2 minutes without learner speech, not while paused | asks whether the learner is still there | reset when the learner speaks |
| `[silence_timeout]` | 1 more minute without learner speech after `[silence_check]` | says goodbye, `end_call(silence)` | |
| `[pause_check] block=<block_id>` | 10 minutes paused on the exercise | asks whether the learner wants to go on | **unmutes the microphone** before sending (`lesson-call.md` §15.8); the call stays paused |
| `[pause_timeout] block=<block_id>` | 1 more minute without learner speech after `[pause_check]` | says goodbye, `end_call(paused_timeout)` | |
| `[time_limit]` | 30 minutes from the connection (§1) | says goodbye, `end_call(time_limit)` | |

If the learner answers after `[pause_check]` the call stays paused until the final outcome (§6.1); the 10-minute timer starts again.

## 7. Rules for the app

1. Call `GET /calls/availability` when opening a lesson; show the call control only with `available: true` (`lesson-call.md` §1).
2. On tap, with `over_threshold: true`, show the warning of `lesson-call.md` §7 before §3.1. Never block the call.
3. Open the ElevenLabs conversation with `conversation_token` and `session_config` exactly as received.
4. Send §4.1 exactly once per started call whatever the ending, `conversation_id: null` when the conversation never opened; retry on network errors (the endpoint is idempotent).
5. Send attempts as in any lesson (`lessons.md` §5); the call changes nothing in them.
6. Store and log no call audio and no transcript.
7. Android client library (decided for #117): the official ElevenLabs Agents Android SDK, `io.elevenlabs:elevenlabs-android` 0.14.0 (MIT), with WebRTC transport via LiveKit. This refines rule 3 for Android: the app opens the conversation with `conversation_token` only. `session_config` (shape in §3.1) is not mapped to SDK overrides yet (§8). The three client tools of §5 are registered in the SDK as `show_block`, `start_exercise` and `end_call`, and return the §5 strings as the tool result.

## 8. Open points

- **Prototype (#109): partly settled.** Whether `[exercise_result]` after an immediate tool return makes the teacher comment and resume, is unverified. How ElevenLabs takes per-session settings is resolved for the backend in v1.2 (client overrides via `session_config`, shape in §3.1); still open on Android: the app does not map `session_config` to the SDK Overrides yet (§7 rule 7), so until it does the teacher runs without the lesson prompt. If the prototype contradicts §3 or §5–6, this contract is revised.
- **Start position.** `lesson-call.md` §1 and §15.5 propose that §3.1 takes the block in view so the teacher starts there. Not in v1.0: the teacher starts from the first block.
- **Who pays for the Claude model** inside ElevenLabs Agents, and so whether §3.1 needs the user's LLM key (`409 llm_key_missing`): not established (ADR 0026, Open points). v1.0 does not check the key.
- **Calls never ended without a conversation id** (§4.3, v1.0.1): resolved. The conversation id is stored on the call at start (§3.1, #115); a call without it counts 1800 seconds.
- **Conversation id of an unused token** (§4.3): what ElevenLabs answers for a conversation id from a token that was never used to connect (404, or `initiated`) is not verified. With `initiated` the stale call counts 1800 seconds.
- **Reconnecting** (`lesson-call.md` §4): whether the ElevenLabs SDK resumes a dropped conversation with the same short-lived token, or the app must start a new call (§3.1), depends on the prototype (#109).
