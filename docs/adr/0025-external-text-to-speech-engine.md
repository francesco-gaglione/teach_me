# ADR 0025 — External text-to-speech engine (ElevenLabs)

- Status: accepted
- Date: 2026-12-08
- Context: GitHub issue #64. Amends ADR 0013. Contracts: `docs/contracts/audio.md` (v1.2), `docs/contracts/api-conventions.md` (v1.14).

## Problem

ADR 0013 requires read-aloud audio to be generated at home, by one local engine (Qwen3-TTS), and not by a paid external service. The owner wants a second, external engine as an option: ElevenLabs. This amends the Problem of ADR 0013 ("generated at home, not by a paid external service") for the optional ElevenLabs engine. With that engine, the spoken text of the lesson blocks leaves the home server.

## Decision

1. **Two engines behind one port.** ElevenLabs is a second adapter behind the port `SpeechSynthesizer`, next to the local Qwen3-TTS adapter, as ADR 0024 does for speech-to-text. The local engine is unchanged.
2. **Engine chosen per account.** Unlike dictation (per device, ADR 0024), the engine is a user choice in the app settings («Ascolto»), stored per account, because the server pre-generates the audio: the voice implies the engine. Every voice belongs to exactly one engine. ElevenLabs voice ids are namespaced as `elevenlabs.<elevenlabs voice id>` and stay opaque to the app. `PUT /me/tts-voice` is unchanged: choosing an ElevenLabs voice chooses ElevenLabs.
3. **Configuration (backend environment).** ElevenLabs TTS is on only when all three are set:
   - `TEACH_ME_TTS_URL` (local engine, unchanged);
   - `TEACH_ME_ELEVENLABS_API_KEY`, shared with the speech-to-text engine of ADR 0024;
   - `TEACH_ME_ELEVENLABS_TTS_VOICES`, a list `"id:Label, id:Label"`.
   Otherwise ElevenLabs TTS is off and read-aloud behaves exactly as today. Existing deployments that have only the STT key do not change.
   Other variables: `TEACH_ME_ELEVENLABS_TTS_MODEL`; `TEACH_ME_ELEVENLABS_TTS_DEFAULT_VOICE` (default: the first listed voice); `TEACH_ME_ELEVENLABS_TTS_MONTHLY_CHARS` (default 100000); `TEACH_ME_TTS_PROVIDER` = `local` (default) | `elevenlabs`, the engine whose default voice is the server `default_voice` for users who never chose one.
   With `TEACH_ME_TTS_PROVIDER=elevenlabs` the lesson text of those users leaves the server without them opening Settings. This is accepted: the instance is single-owner (ADR 0020) and the owner sets the variable. The Settings notice still shows the engine.
4. **Fallback, one way only.** The fallback goes from `elevenlabs` to `local`, never the reverse. Per block: when an ElevenLabs entry cannot be made (engine down, monthly cap reached, or out of attempts), it becomes `failed` at once, without spinning until the month ends, and the same block is queued in the local engine's default voice, ahead of the line. The local clip is stored under its own key (local engine and local voice), never under the ElevenLabs voice. The manifest then serves it through the existing other-voice fallback (`audio.md` §3). A lesson may therefore mix ElevenLabs and local voices, as accepted by the owner. Opening the lesson again re-queues the failed blocks (existing rule), so ElevenLabs is retried, for example after the cap resets.
5. **Monthly character cap.** A persistent counter in SQLite per calendar month (UTC). It is checked before every ElevenLabs call: a call that would pass the cap is not made. The counter is increased by the characters of the spoken text after a successful call; voice samples count too. When the cap is reached, the engine is treated as unavailable for TTS until the next month.
6. **Cache identity.** The clip key keeps its fields (spoken text hash, engine, model, voice, parameters). The ElevenLabs engine identity includes the model id, the output format and the voice settings. A change of engine or voice never reuses another engine's clip under the wrong key.
7. **Privacy and logging.** Lesson block text is sent to ElevenLabs. ElevenLabs' default retention is accepted, as in ADR 0024; zero-retention is not used. The API key is a Secret, sent only in the `xi-api-key` header, never logged, never in responses or traces (ADR 0017). No lesson text and no ElevenLabs error bodies in logs or traces.
8. **Readiness.** `checks.tts` stays and refers to the local engine. A new `checks.tts_engines` object has one entry per configured engine: `"ok"`, `"down"` or `"cap_reached"` (ElevenLabs only). None of them makes the service `not_ready` (`api-conventions.md` §3).
9. **Audio format.** Unchanged for the app: Ogg Opus mono with `duration_ms`. The adapter asks ElevenLabs for PCM and encodes it with the existing encoder, or with a native Opus format if the developer verifies that it fits the port.

## Alternatives rejected

- Server-only engine choice: the server picks the engine and the user does not choose.
- Local engine as primary, ElevenLabs as fallback.
- Any voice id typed by the user.
- No monthly cap.

## Consequences

- The spoken text of the lesson blocks is billed to the owner's ElevenLabs account. The monthly cap bounds the spending (default 100000 characters per calendar month, UTC).
- A lesson can mix ElevenLabs and local voices after a fallback; the manifest tells the app which voice each clip has (`audio.md` §3).
- New backend configuration (Decision §3), and new fields in `audio.md` v1.2 (§1, §3, §4.1, §4.2) and in `api-conventions.md` v1.14 (§3).
- The app needs the «Ascolto» engine choice and the external-service notice. No new permission.

## Open points

- The default value of `TEACH_ME_ELEVENLABS_TTS_MODEL` is not fixed by this ADR.
- Whether the adapter uses PCM with the existing encoder or a native Opus format: to be verified by the developer (Decision §9).
