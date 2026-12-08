# Contract: speech-to-text dictation

> Shared contract between backend and app. Owner: tech lead. Version: **v2** (2026-12-08). Design: ADR 0023, amended by ADR 0024.
> The conventions of `api-conventions.md` apply (envelope of errors §7, limits §12). Paths omit the `/api/v1` prefix.

## 1. Concepts

- The backend transcribes a recording made by the app with a speech-to-text engine. There are two engines, each optional:
  - `local`: a speech-to-text engine on the home server, configured by `TEACH_ME_STT_URL` (model: `TEACH_ME_STT_MODEL`);
  - `elevenlabs`: the ElevenLabs API, configured by `TEACH_ME_ELEVENLABS_API_KEY`.
  The backend reaches them through the port `SpeechTranscriber`; this contract does not name the engine implementation.
- Engine choice: the user chooses the engine in the app settings; the request names it with `engine` (§3.1). Without `engine`, the server uses `default_engine` (§2.1).
- Fallback: an `elevenlabs` request may fall back to `local` (§3.1). A `local` request never reaches ElevenLabs.
- Language: detected by the engine, unless the app sends `language`.
- Audio is never stored by the backend and transcripts are never logged. With the `elevenlabs` engine the audio is sent to ElevenLabs, which may retain it under its default policy (ADR 0024). The feature does not use the user's LLM key (`users.md` §3).
- With no engine configured (`TEACH_ME_STT_URL` and `TEACH_ME_ELEVENLABS_API_KEY` both unset or empty) the feature is **off**: `GET /stt` answers `available: false` and the app hides the microphone.

## 2. Availability

### 2.1 `GET /stt` → `200`

```json
{
  "available": true,
  "max_seconds": 120,
  "engines": [
    { "id": "local", "external": false },
    { "id": "elevenlabs", "external": true }
  ],
  "default_engine": "elevenlabs"
}
```

- `available`: `true` when `engines` is not empty, `false` otherwise. An engine that is down at request time is not reported here: the transcription call reports it (§3, `503 stt_unavailable`).
- `engines`: the configured engines only, in fixed order: `local`, then `elevenlabs`. `id` is the value to send in `engine` (§3.1). `external`: `true` when the audio leaves the home server. Empty (`[]`) when `available` is `false`.
- `default_engine`: the engine used when the request has no `engine`. It is the value of `TEACH_ME_STT_PROVIDER` (default `local`); if that engine is not configured, the other configured engine. `null` when `available` is `false`.
- `max_seconds`: maximum length of one recording, in seconds. Value `120`.
- Errors: `401 unauthorized` as usual.

## 3. Transcription

### 3.1 `POST /stt/transcriptions?language=<code>&engine=<id>` → `200`

- Query `language` (optional): ISO 639-1 code, two lowercase letters (for example `it`, `en`). Omitted: automatic detection.
- Query `engine` (optional): one of the `id` values in `engines` (§2.1). Omitted: `default_engine`. An `id` that is unknown or not configured: `400 invalid_engine` (§3.2).
- Body: the raw audio, with `Content-Type: audio/wav`. The app sends 16 kHz mono PCM16 WAV, at most 120 s. The backend accepts any WAV that the engine accepts. The same limits apply to both engines.
- Body limit: 5 MiB (5 242 880 bytes). Above it, `413 payload_too_large`.
- Fallback: when the requested engine is `elevenlabs` and it fails for any reason (network, timeout, any non-2xx, including 401, 402, 403, 429 and 5xx) and `local` is configured, the `local` engine transcribes the recording. The backend logs a warning with the failure kind or status only (no key, no transcript). If `local` is not configured, or it fails too, the response is `503 stt_unavailable`.
- Response:

```json
{ "text": "Ripassiamo le schede in scadenza", "language": "it", "engine": "elevenlabs" }
```

- `text`: the transcript, as the engine returns it.
- `language`: the language given in the query, or else the one the engine detected; `null` if the engine reports none. It is always an ISO 639-1 code (two letters) or `null`: ElevenLabs may return ISO 639-3 codes, which the backend maps to ISO 639-1 or returns as `null`.
- `engine`: the `id` of the engine that actually produced `text`: `local` after a fallback.
- Speech not found: `200` with `text: ""`.
- The backend trims leading and trailing whitespace of `text`.
- Timeouts: clients allow up to 150 s for this request (CPU engine). The backend adapter of the local engine gives up at 180 s, the route at 200 s. The ElevenLabs adapter gives up at 5 s to connect and at 45 s in total. Total cap: an `engine=elevenlabs` request that falls back to `local` is capped at 140 s in total (ElevenLabs attempt plus local fallback), so it fits the client's 150 s; if the cap runs out the response is `503 stt_unavailable`. `engine=local` requests are unchanged.

### 3.2 Errors

| HTTP | `code` | When |
|---|---|---|
| 400 | `invalid_audio` | body empty, or not a WAV file |
| 400 | `invalid_language` | `language` is not two lowercase letters (ISO 639-1) |
| 400 | `invalid_engine` | `engine` is not one of the `id` values in `engines` (§2.1): unknown, or not configured |
| 401 | `unauthorized` | as usual |
| 413 | `payload_too_large` | body above 5 MiB (§3.1) |
| 503 | `stt_unavailable` | no engine configured, or the requested engine (and its fallback, §3.1) unreachable or failed |

When several errors apply, the checks run in this order: feature off (`503 stt_unavailable` when no engine is configured), language (`invalid_language`), engine (`invalid_engine`), body (`invalid_audio` / `payload_too_large`); engine ids are case-sensitive, and an empty `engine=` is `invalid_engine`.

## 4. Readiness

- `GET /ready` (`api-conventions.md` §3) reports `checks.stt`: `"disabled"` when no engine is configured, `"ok"` when at least one configured engine is up, `"down"` when none is up. `"down"` does not make the service `not_ready`.
- `checks.stt_engines`: an object with one entry per configured engine, each `"ok"` or `"down"`, for example `{"local":"ok","elevenlabs":"down"}`. Absent when no engine is configured.
- Probes: the local engine as before; the ElevenLabs probe is `GET <base>/v1/models` with the `xi-api-key` header, cached like the local probe. The key is never returned.

## 5. Rules for the app

- The microphone is shown only when `available` is `true`, and only in the free-text fields listed in ADR 0023: never in password, token or backend-URL fields, nor in the short fill-in-the-blank gaps.
- Recording: 16 kHz mono 16-bit PCM WAV, tap to start and tap to stop, at most `max_seconds`. The transcript is inserted at the cursor. Permission `RECORD_AUDIO`.
- Settings («Dettatura»), local per device:
  - dictation on or off;
  - language: `Automatic` (default, no `language` in the query) or a fixed language;
  - engine: shown only when `engines` has two or more entries. The device stores the chosen `id`. With no stored choice, the effective engine is `default_engine`. A stored `id` that is no longer in `engines` is treated as no choice. The app sends `engine=` with each upload only when the user has chosen.
- Notice: whenever the effective engine (the choice, or `default_engine` when there is no choice) has `external: true`, the app shows that the audio leaves the home server for an external service (ElevenLabs), which may retain it under its own policy.
