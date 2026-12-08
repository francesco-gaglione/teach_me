# ADR 0024 — External speech-to-text engine (ElevenLabs Scribe)

- Status: accepted
- Date: 2026-12-08
- Context: GitHub issue #62. Amends ADR 0023. Contract: `docs/contracts/stt.md` (v2).

## Problem

ADR 0023 requires recognition to run on the home server, with no paid cloud API, through one local engine. The owner wants a second, more accurate engine as an option: ElevenLabs Scribe. This amends the Problem of ADR 0023 ("must run locally / no paid cloud API") and its Decision §1 (home server only) and §2 (OpenAI-compatible API only), for the optional ElevenLabs engine. With that engine, the audio leaves the home server.

## Decision

1. **Two engines, chosen by the user.** The engine is a user choice in the app settings («Dettatura»), stored per device. The local engine of ADR 0023 is unchanged. ElevenLabs Scribe is a second engine behind the same port `SpeechTranscriber`, with its own adapter (it is not OpenAI-compatible).
2. **Fallback is one-directional.** Engine `elevenlabs` may fall back to the local engine when ElevenLabs fails (network, timeout, any non-2xx) and the local engine is configured. Engine `local` never reaches ElevenLabs.
3. **Configuration (backend environment).**
   - `TEACH_ME_STT_URL`, `TEACH_ME_STT_MODEL`: unchanged, local engine.
   - `TEACH_ME_ELEVENLABS_API_KEY`: unset or empty means ElevenLabs is not configured. The key is held in the Secret type, sent only in the `xi-api-key` header, never logged, never in API responses, never as a query parameter.
   - `TEACH_ME_ELEVENLABS_STT_MODEL`: default `scribe_v3`.
   - `TEACH_ME_ELEVENLABS_URL`: base URL, default `https://api.elevenlabs.io` (regional hosts are possible; tests use a fake server).
   - `TEACH_ME_STT_PROVIDER`: `local` or `elevenlabs`, default `local`. It is the default engine for requests with no `engine` parameter (old app builds, devices that never chose). Any other value is a configuration error at boot. If it names an engine that is not configured, the server still starts, logs a warning, and the default becomes the other configured engine.
   - ElevenLabs adapter timeouts: connect 5 s, total 45 s. Local adapter timeouts unchanged.
4. **Privacy.** Audio may leave the home server towards ElevenLabs under ElevenLabs' **default** retention policy, which the owner accepted. Zero-retention mode is available only on Enterprise plans and is not used: no `enable_logging` parameter is sent. On our side ADR 0023 §6 holds: audio is never stored by us and transcripts are never logged; the warning logs of a fallback carry the failure kind or status only.
5. **App notice.** Whenever the effective engine (the user's choice, or the server default when there is no choice) is external, the app shows that the audio leaves the home server towards an external service (ElevenLabs), which may retain it under its own policy.
6. **Contract.** `stt.md` v2: `GET /stt` lists the configured engines and the default engine; `POST /stt/transcriptions` accepts `engine` and returns the engine that produced the text; `/ready` reports `checks.stt_engines`.

## Alternatives rejected

- **Server-only choice** (the server picks the engine, the user does not choose): the user would not know that the audio leaves the home server.
- **Local engine as primary, ElevenLabs as fallback**: the audio would go out without the user having chosen it, whenever the local engine fails.
- **Zero-retention mode** of ElevenLabs: available only on Enterprise plans, not used.

## Consequences

- Cost per hour of audio is billed to the owner's ElevenLabs account: about $0.20 per hour according to public pricing, not verified per plan.
- A fallback from ElevenLabs to the local engine may add latency: up to 45 s (ElevenLabs total timeout) before the local engine starts. The total time of an `engine=elevenlabs` request with fallback is capped at 140 s so it fits the client's 150 s; if the cap runs out the response is `503 stt_unavailable` (`stt.md` §3.1).
- New backend configuration (§3 above) and new fields in the contract `stt.md` v2 (§2.1, §3.1, §3.2, §4, §5).
- The app needs no new permission; it adds the engine setting and the external-service notice.

## Open points

- Default model id: `scribe_v3` or `scribe_v2`, to be confirmed with a real call.
