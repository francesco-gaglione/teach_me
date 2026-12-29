# Tasks

## 1. Backend: ports, configuration and latency

- [x] 1.1 Reshape the speech-to-text and text-to-speech ports as streams (audio in, text out; text in, audio out) with the existing adapters satisfying them in one chunk; verify with `cargo test -p domain -p application -p infrastructure` and unchanged dictation and read-aloud tests.
- [x] 1.2 Change call configuration to: STT provider configured, a remote TTS provider, `TEACH_ME_CALL_MONTHLY_MINUTES`; remove `TEACH_ME_ELEVENLABS_AGENT_ID`; verify with config tests, including "local TTS means call not configured", and availability tests including `available: false` when the TTS character cap is reached.
- [x] 1.3 Measure one turn on the existing adapters (a recorded utterance in, first sentence of teacher audio out: STT, first LLM sentence, TTS) with a small backend harness; verify by reporting the times to the owner and agreeing a target before group 2 starts.

## 2. Backend: call session

- [x] 2.1 Start use case: check the user's LLM key (`409 llm_key_missing`), build the per-session prompt kept in the backend, record the call, answer without token or `session_config`; verify with application and API tests for success, missing key and no row on failure.
- [x] 2.2 Call session state machine (listening, transcribing, replying, speaking, paused on exercise, ended): first teacher turn on connect, STT, LLM stream with the user's key, sentence-by-sentence TTS in Ogg Opus with the user's read-aloud voice, characters counted against the monthly TTS budget but never refused during a call; verify with application tests on fake ports for the opening turn, a learner turn, the first sentence sent before the reply ends, and speech continuing past the cap.
- [x] 2.3 Tool calls forwarded to the app and their results given to the LLM; app messages added as user messages; no LLM reply after a paused `start_exercise` until an app message or learner speech; `end_call` ends the call after the app reports playback finished; verify with application tests for each case.
- [x] 2.4 WebSocket endpoint in `api`: Bearer authentication, binding to an open `call_id` of the user, refusal otherwise, the protocol events of `design.md`; verify with API tests for accept, foreign call and closed call.
- [x] 2.5 Duration measured by the backend from connection to end (0 if never connected, capped at 1800), end request with empty body, idempotent repeat; verify with application and API tests for normal end, never connected and repeat.
- [x] 2.6 Stale-call sweep without ElevenLabs; remove the ElevenLabs Agents adapters (`call_tokens`, `call_conversations`) and the stored conversation id, with a migration if the column goes; verify with `cargo test` on the backend workspace and `cargo clippy`.
- [x] 2.7 Refuse a silent `start_exercise` (no spoken text in the reply since the last learner utterance or app message) with the tool result `error: speak_first`, without sending it to the app or pausing, and ask the LLM again; verify with application tests for the refused case, the retry that speaks and then starts the exercise, a normal start after speech, and the round limit.

## 3. Teacher prompt

- [x] 3.1 Adapt `backend/prompts/teacher/` to the new runtime (opening turn, tool results and pauses as the backend returns them, goodbye on `[time_limit]`) through `llm-engineer`, with the eval harness refusing a silent `start_exercise` as the session does (2.7); verify with the teacher suite in `backend/evals/teacher`, with a cost estimate shown to the owner before a paid run.

## 4. Android

- [x] 4.1 Call connection client: WebSocket with the Bearer token, PCM 16 kHz mono capture reusing the dictation recorder, Ogg Opus playback per sentence, the protocol events of `design.md`; verify with unit tests on a fake socket.
- [x] 4.2 End-of-utterance detection by silence behind one interface, microphone mute respected, no utterance while teacher audio plays, "playback finished" sent; verify with unit tests on synthetic audio levels.
- [x] 4.3 New `VoiceConversation` implementation on the connection, supplying every signal the call session uses today: `status` (Connecting, Connected, Disconnected), `mode` (Speaking while teacher audio plays), `teacherLevel`, `learnerLevel` (from the local detector), tool calls through `ClientToolHandler`, `sendUserMessage`, `end(afterSpeech)`; `connect` takes the `call_id` instead of token and `session_config`, and `conversationId` goes; verify with `CallSession` tests for `show_block`, `start_exercise`, silence guard and connection drop leading to Error.
- [x] 4.4 Remove `ElevenLabsVoiceConversation` and the `io.elevenlabs:elevenlabs-android` dependency (version catalog entry and `feature/lesson` build file), verifying with `./gradlew :app:dependencies` that no `io.elevenlabs` or `io.livekit` artifact remains, update the start response model and the end request; verify with `./gradlew :feature:lesson:testDebugUnitTest`, the project lint and a debug build.
- [x] 4.5 Call behaviours around the connection: `[time_limit]` at 30 minutes with the app ending the call 20 seconds later if the teacher has not, read-aloud stopped and dictation disabled during a call, the first-call dialog naming the configured STT, LLM and TTS providers, the notification action «Termina chiamata», no Reconnecting state; verify with `CallSession` and call start flow unit tests for each case.

## 5. End-to-end check on a device

- [ ] 5.1 On a lesson with a closed exercise and an open answer: verify the teacher opens the call on the first block, `show_block` scrolls the lesson, every paused exercise waits for `[exercise_result]` and gets a comment without the solution, and record the wait after the learner stops speaking for each turn against the target of 1.3.
- [ ] 5.2 Verify a call without an LLM key is refused before opening, and a call with the local TTS engine configured is not offered.

## Workflow follow-up

- Project convention (not OpenSpec): review each group with `code-reviewer` before considering it done.
- Archive the change with `openspec archive build-turn-based-voice-call` once the tasks are done.
