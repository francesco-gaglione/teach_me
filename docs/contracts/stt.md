# Contract: speech-to-text dictation

> Shared contract between backend and app. Owner: tech lead. Version: **v1** (2026-12-07). Design: ADR 0023.
> The conventions of `api-conventions.md` apply (envelope of errors §7, limits §12). Paths omit the `/api/v1` prefix.

## 1. Concepts

- The backend transcribes a recording made by the app with a speech-to-text engine on the home server. The engine is optional and is configured by `TEACH_ME_STT_URL` (model: `TEACH_ME_STT_MODEL`). The backend reaches it through the port `SpeechTranscriber`; this contract does not name the engine.
- Language: detected by the engine, unless the app sends `language`.
- Audio is never stored and transcripts are never logged. The feature does not use the user's LLM key (`users.md` §3).
- With `TEACH_ME_STT_URL` unset the feature is **off**: `GET /stt` answers `available: false` and the app hides the microphone.

## 2. Availability

### 2.1 `GET /stt` → `200`

```json
{ "available": true, "max_seconds": 120 }
```

- `available`: `false` when `TEACH_ME_STT_URL` is unset. An engine that is down at request time is not reported here: the transcription call reports it (§3, `503 stt_unavailable`).
- `max_seconds`: maximum length of one recording, in seconds. Value `120`.
- Errors: `401 unauthorized` as usual.

## 3. Transcription

### 3.1 `POST /stt/transcriptions?language=<code>` → `200`

- Query `language` (optional): ISO 639-1 code, two lowercase letters (for example `it`, `en`). Omitted: automatic detection.
- Body: the raw audio, with `Content-Type: audio/wav`. The app sends 16 kHz mono PCM16 WAV, at most 120 s. The backend accepts any WAV that the engine accepts.
- Body limit: 5 MiB (5 242 880 bytes). Above it, `413 payload_too_large`.
- Response:

```json
{ "text": "Ripassiamo le schede in scadenza", "language": "it" }
```

- `text`: the transcript, as the engine returns it.
- `language`: the language given in the query, or else the one the engine detected; `null` if the engine reports none.
- Speech not found: `200` with `text: ""`.
- The backend trims leading and trailing whitespace of `text`.
- `language`: if the engine reports a language name instead of an ISO 639-1 code, the field is `null`.
- Timeouts: clients allow up to 150 s for this request (CPU engine). The backend adapter gives up at 180 s, the route at 200 s.

### 3.2 Errors

| HTTP | `code` | When |
|---|---|---|
| 400 | `invalid_audio` | body empty, or not a WAV file |
| 400 | `invalid_language` | `language` is not two lowercase letters (ISO 639-1) |
| 401 | `unauthorized` | as usual |
| 413 | `payload_too_large` | body above 5 MiB (§3.1) |
| 503 | `stt_unavailable` | feature off (`TEACH_ME_STT_URL` unset), or engine unreachable or failed |

## 4. Readiness

- `GET /ready` (`api-conventions.md` §3) reports `checks.stt`, with the same meaning as `checks.tts`: `"ok"`, `"down"` or `"disabled"`. `"down"` does not make the service `not_ready`.

## 5. Rules for the app

- The microphone is shown only when `available` is `true`, and only in the free-text fields listed in ADR 0023: never in password, token or backend-URL fields, nor in the short fill-in-the-blank gaps.
- Recording: 16 kHz mono 16-bit PCM WAV, tap to start and tap to stop, at most `max_seconds`. The transcript is inserted at the cursor. Permission `RECORD_AUDIO`.
- Settings, local per device: dictation on or off; language, `Automatic` (default, no `language` in the query) or a fixed language.
