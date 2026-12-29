# Proposal

## Why

The voice call with the teacher runs on ElevenLabs Agents and depends on its Android SDK, its hosted agent and its token format, and today it does not follow the open lesson. The project must not depend on one vendor's voice platform: the call has to be built on the project's own ports (speech-to-text, LLM, text-to-speech), so that each provider stays behind an adapter and can be replaced.

## What Changes

- **Every ElevenLabs Agents dependency is removed.** Android drops `io.elevenlabs:elevenlabs-android` (and the WebRTC/LiveKit stack it brings) from `android/gradle/libs.versions.toml` and `android/feature/lesson/build.gradle.kts`; the backend drops the Agents adapters and configuration. ElevenLabs stays only as a speech-to-text and text-to-speech provider, called over HTTP by the existing adapters behind the project's ports.
- **BREAKING** The call no longer uses ElevenLabs Agents: no hosted agent, no conversation token, no ElevenLabs Android SDK. The start response no longer carries `conversation_token` and `session_config`.
- New turn-based call pipeline run by the backend: the learner speaks, the end of the utterance is detected, the backend transcribes it through the STT port, asks the app's LLM (through the LLM port, streamed) with the teacher prompt and the lesson, and speaks the reply through the TTS port sentence by sentence.
- One continuous connection between app and backend for the whole call, carrying learner audio one way and teacher audio plus tool events (`show_block`, `start_exercise`, `end_call`) the other way.
- The structure is ready for a later realtime version (streaming transcription, barge-in) without redesign: streaming-shaped ports, an event-based protocol, a call session state machine, one place that decides the end of an utterance. This change does not deliver realtime behaviour.
- Kept as they are: exercise pauses and grading (app, self-rating, Grader), `[exercise_result]`, the call bar, the 30-minute limit, the monthly minutes warning, call bookkeeping.
- The teacher prompt is adapted where it assumes ElevenLabs behaviour (tool answers, pauses).
- The call uses the user's LLM key, like every other feature: without it the start answers `409 llm_key_missing`.
- The call uses the server's STT and TTS providers, the same as dictation and read-aloud: it is offered only when the TTS provider is a remote one, and its speech counts against the same monthly TTS character budget.
- **BREAKING** The end request no longer carries `conversation_id`; the backend measures the call duration itself.

## Capabilities

### New Capabilities

### Modified Capabilities
- `voice-call`: the transport, start response and teacher runtime change from ElevenLabs Agents to the project's own turn-based pipeline; requirements tied to the token, `session_config` and the ElevenLabs agent are replaced.

## Impact

- Backend: removal of the ElevenLabs Agents adapters (`infrastructure/src/call_tokens.rs`, `call_conversations.rs`) and of `TEACH_ME_ELEVENLABS_AGENT_ID`; new call session use case and a streaming endpoint in `api`; streaming-shaped STT and TTS ports (`domain/src/ports/stt.rs`, `audio.rs`) with the existing adapters behind them; reuse of the LLM port (`domain/src/ports/llm.rs`, `stream`).
- Android: removal of `ElevenLabsVoiceConversation` and of the `io.elevenlabs:elevenlabs-android` dependency; a new `VoiceConversation` implementation on the project's connection (microphone capture, end-of-utterance detection, playback).
- Prompts: `backend/prompts/teacher/` adapted to the new runtime.
- External: no ElevenLabs agent to configure; STT and TTS providers are called over HTTP through the existing adapters.
