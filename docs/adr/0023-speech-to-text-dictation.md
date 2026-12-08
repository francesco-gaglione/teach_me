# ADR 0023 — Speech-to-text dictation

> Amended by [ADR 0024](0024-external-speech-to-text-engine.md) (2026-12-08): the optional ElevenLabs engine changes the Problem, Decision §1, §2 and §6.

- Status: accepted, amended by ADR 0024
- Date: 2026-12-07
- Context: GitHub issue #10. Contract: `docs/contracts/stt.md`.

## Problem

Text input is typed by hand. The owner wants to dictate in the free-text fields. The recognition must run locally (privacy, no paid cloud API), must cover several languages with automatic language detection, and must not be tied to one engine.

## Decision

1. **Recognition runs on the home server**, as an optional compose service (like the TTS engine of ADR 0013). It does not run on the device and does not use Android's system `SpeechRecognizer`.
2. **Port and adapter.** The backend talks to the engine through the domain port `SpeechTranscriber`. One adapter speaks the OpenAI-compatible `POST /v1/audio/transcriptions` API, so any engine that exposes that API (speaches/faster-whisper, whisper.cpp server, LocalAI, ...) can be swapped by configuration.
3. **Configuration.** `TEACH_ME_STT_URL` is the engine address; unset means the feature is off, `GET /stt` answers `available: false` and the app hides the microphone. `TEACH_ME_STT_MODEL` is the model name.
4. **Default deployment.** A speaches (faster-whisper) CPU container with a multilingual Whisper model. The exact image and model are chosen at implementation time.
5. **Language.** Detected automatically by the engine, unless the app sends a language (`language` query parameter, ISO 639-1).
6. **Privacy.** Audio is never stored and transcripts are never logged. The feature does not use the user's LLM key.
7. **App recording.** 16 kHz mono 16-bit PCM WAV, tap to start and tap to stop, at most 120 s. The transcript is inserted at the cursor.
8. **Where dictation is offered.** Only in free-text fields: chat composer, open answers in lessons (including `prediction` and the follow-up turns, which reuse that field), multi-line or free-text `TeachTextField`. Not in the input dialogs (`TeachInputDialog`: folder and topic names are short fields, no microphone). Never in password, token or backend-URL fields, nor in the short fill-in-the-blank gaps.
9. **App settings** (local, per device): dictation on or off, and language (Automatic by default, or a fixed language).

## Alternatives rejected

- **On-device Whisper** via sherpa-onnx or whisper.cpp: the model is 150–500 MB on the tablet; `base` is weaker in Italian, `small` is slow. It could come later behind the same app-side interface.
- **Android system `SpeechRecognizer`**: not guaranteed to run on-device, often streams the audio to Google servers, and missing on some devices.
- **Managing several engines in the settings** in the first slice: deferred.

## Consequences

- A new compose service and a new entry in the ready check (`checks.stt`, `api-conventions.md` §3).
- Dictation requires network access to the own backend, which the app already requires.
- The app needs the `RECORD_AUDIO` permission.
- Contracts: new `stt.md`; additive changes to `api-conventions.md` (§3 ready check, §7 error codes).
- Default deployment: speaches `0.9.0-rc.3-cpu` (release candidate, needed for model preload and `/health`) with `Systran/faster-whisper-small`.
- Alternative, more accurate: `deepdml/faster-whisper-large-v3-turbo-ct2`. Quality and speed on the home server are still to be measured.
- No per-user concurrency cap on transcriptions for the MVP.

## Open points

- Engine image and Whisper model: chosen at implementation time, after measuring Italian quality and speed on the home server.
