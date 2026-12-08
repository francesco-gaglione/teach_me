# ADR 0025 — External text-to-speech engine (ElevenLabs)

- Status: accepted
- Date: 2026-12-08
- Context: GitHub issue #64. Amends ADR 0013. Contracts: `docs/contracts/audio.md` (v1.3), `docs/contracts/api-conventions.md` (v1.14).
- Amended: 2026-12-08, GitHub issue #75 (audio on demand for external voices): see the update at the end.
- Amended: 2026-12-08, GitHub issue #72. The ElevenLabs voices come from the ElevenLabs API, not from `TEACH_ME_ELEVENLABS_TTS_VOICES` (removed): Decision §3, §5, §8 and Consequences.

## Problem

ADR 0013 requires read-aloud audio to be generated at home, by one local engine (Qwen3-TTS), and not by a paid external service. The owner wants a second, external engine as an option: ElevenLabs. This amends the Problem of ADR 0013 ("generated at home, not by a paid external service") for the optional ElevenLabs engine. With that engine, the spoken text of the lesson blocks leaves the home server.

## Decision

1. **Two engines behind one port.** ElevenLabs is a second adapter behind the port `SpeechSynthesizer`, next to the local Qwen3-TTS adapter, as ADR 0024 does for speech-to-text. The local engine is unchanged.
2. **Engine chosen per account.** Unlike dictation (per device, ADR 0024), the engine is a user choice in the app settings («Ascolto»), stored per account, because the server pre-generates the audio: the voice implies the engine. Every voice belongs to exactly one engine. ElevenLabs voice ids are namespaced as `elevenlabs.<elevenlabs voice id>` and stay opaque to the app. `PUT /me/tts-voice` is unchanged: choosing an ElevenLabs voice chooses ElevenLabs.
3. **Configuration (backend environment).** ElevenLabs TTS is on only when both are set:
   - `TEACH_ME_TTS_URL` (local engine, unchanged);
   - `TEACH_ME_ELEVENLABS_API_KEY`, shared with the speech-to-text engine of ADR 0024.
   Otherwise ElevenLabs TTS is off and read-aloud behaves exactly as today. Setting the key for speech-to-text only also turns ElevenLabs read-aloud on: its voices are offered in Settings, but nothing is spoken by them unless a user picks one of them or `TEACH_ME_TTS_PROVIDER=elevenlabs`, apart from the voice samples (Decision §5).
   The voices are not configured by hand. The server lists them from ElevenLabs `GET {base}/v2/voices` (header `xi-api-key`, `page_size=100`, `include_total_count=false`, following `next_page_token` while `has_more`, at most 10 pages), keeps the Italian ones (a voice is Italian when any `verified_languages` entry has language `"it"`, or `labels.language` is `"it"` or `"italian"`, case-insensitive), sorted by label then id, at most 20. The label is the voice name trimmed and cut to 40 characters; a voice with an empty name, or whose id would not give a valid `elevenlabs.<voice_id>` (at most 40 characters, same charset check as before), is skipped.
   The list is kept in memory: fetched in the background at startup and retried every minute until the first success, then refreshed every 24 hours. A failed refresh keeps the last good list and is retried every minute until it succeeds, then the 24-hour refresh resumes; a successful answer with no Italian voice empties it. `GET /tts/voices` never waits for ElevenLabs. A restart fetches the list again. A voice whose speech request answers HTTP 402 (for example a Voice Library voice on a free plan) is removed from the list until the next refresh, so the app never shows a voice that cannot speak; a lesson block in that voice falls back to the local default voice as before (Decision §4).
   The engine appears in `GET /tts/voices` (`engines` and `voices`) only while its list is non-empty. `TEACH_ME_ELEVENLABS_TTS_VOICES` is removed: if it is still set, it is ignored with a startup warning.
   Other variables: `TEACH_ME_ELEVENLABS_TTS_MODEL`; `TEACH_ME_ELEVENLABS_TTS_DEFAULT_VOICE` (the engine default voice if it is in the list, otherwise the first listed voice); `TEACH_ME_ELEVENLABS_TTS_MONTHLY_CHARS` (default 100000); `TEACH_ME_TTS_PROVIDER` = `local` (default) | `elevenlabs`, the engine whose default voice is the server `default_voice` for users who never chose one.
   With `TEACH_ME_TTS_PROVIDER=elevenlabs` and an empty list, the server default voice is the local default.
   With `TEACH_ME_TTS_PROVIDER=elevenlabs` the lesson text of those users leaves the server without them opening Settings. This is accepted: the instance is single-owner (ADR 0020) and the owner sets the variable. The Settings notice still shows the engine.
4. **Fallback, one way only.** The fallback goes from `elevenlabs` to `local`, never the reverse. Per block: when an ElevenLabs entry cannot be made (engine down, monthly cap reached, out of attempts, or its voice dropped from the list by a refresh (§3)), it becomes `failed` at once, without spinning until the month ends, and the same block is queued in the local engine's default voice, ahead of the line. The local clip is stored under its own key (local engine and local voice), never under the ElevenLabs voice. The manifest then serves it through the existing other-voice fallback (`audio.md` §3). A lesson may therefore mix ElevenLabs and local voices, as accepted by the owner. Opening the lesson again re-queues the failed blocks (existing rule), so ElevenLabs is retried, for example after the cap resets. After a start, until the ElevenLabs voice list has loaded once, a queued block for an ElevenLabs voice waits in the queue (no attempt used) for at most 2 minutes, so a lesson in progress is not split between two voices by a restart; past that, it falls back to the local default voice. A persisted queued block for an ElevenLabs voice found after a restart with the ElevenLabs engine not configured (key removed) goes to the local default voice at once, without the wait.
5. **Monthly character cap.** A persistent counter in SQLite per calendar month (UTC). It is checked before every ElevenLabs call: a call that would pass the cap is not made. The counter is increased by the characters of the spoken text after a successful call; voice samples count too. After every refresh of the list, the samples of the listed voices that have none are queued, one per voice: the fixed sentence, about 46 characters, so about 1,000 characters for 20 voices. A voice dropped from the list loses the sample exemption from the 90-day expiry (`audio.md` §5). When the cap is reached, the engine is treated as unavailable for TTS until the next month.
6. **Cache identity.** The clip key keeps its fields (spoken text hash, engine, model, voice, parameters). The ElevenLabs engine identity includes the model id, the output format and the voice settings. A change of engine or voice never reuses another engine's clip under the wrong key.
7. **Privacy and logging.** Lesson block text is sent to ElevenLabs. ElevenLabs' default retention is accepted, as in ADR 0024; zero-retention is not used. The API key is a Secret, sent only in the `xi-api-key` header, never logged, never in responses or traces (ADR 0017). No lesson text and no ElevenLabs error bodies in logs or traces.
8. **Readiness.** `checks.tts` stays and refers to the local engine. A new `checks.tts_engines` object has one entry per configured engine: `"ok"`, `"down"` or `"cap_reached"` (ElevenLabs only). None of them makes the service `not_ready` (`api-conventions.md` §3). The ElevenLabs entry is `down` while its voice list is empty (Decision §3).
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
- A setup that set `TEACH_ME_ELEVENLABS_API_KEY` only for speech-to-text now also offers ElevenLabs read-aloud (Decision §3): its voices show in Settings, and nothing is spoken by them unless a user picks one of them or `TEACH_ME_TTS_PROVIDER=elevenlabs` is set (apart from the samples, Decision §5).
- The app needs the «Ascolto» engine choice and the external-service notice. No new permission.
- During the 2-minute wait after a start (§4), a waiting ElevenLabs block at the head of the queue also holds back the blocks behind it, local ones included, as an unavailable engine already does; accepted because it is bounded and only happens right after a restart.

## Open points

- The default value of `TEACH_ME_ELEVENLABS_TTS_MODEL` is not fixed by this ADR.
- Whether the adapter uses PCM with the existing encoder or a native Opus format: to be verified by the developer (Decision §9).

## Update 2026-12-08 — audio on demand (issue #75)

**Problem.** The ElevenLabs Starter plan gives about 30,000 characters per month. Eager preparation (queueing every readable block at lesson generation and at every lesson opening, for the ElevenLabs voice too) spends that quota on blocks the user may never listen to.

**Decision.**
1. **External voices are not prepared eagerly.** For an ElevenLabs voice nothing is queued at lesson generation nor at lesson opening; opening still grants the clips it finds but queues or re-queues nothing for that voice. Local voices are unchanged (eager at generation and at opening), with no configuration flag.
2. **Request endpoint.** `POST /lessons/{id}/audio/requests` with body `{"block_ids": [string]}`, 1 to 3 distinct readable blocks of the lesson; duplicates are collapsed before the count. Every listed block with no clip in the user's voice is queued ahead of all other entries; a `failed` block starts over without using attempts. The response is the lesson manifest (200). Errors, in order: 400 `invalid_id`, 404, 409 `conflict` (feature off), 422 `validation_failed` (`audio.md` §3.1). It works for local voices too.
3. **Status `on_request`.** The user's voice is external, the block has no clip in that voice and no queue entry. It may carry the clip of another voice. It does not keep the app polling.
4. **App rules** (`audio.md` §6). A single «Ascolta» on an `on_request` block requests only that block. «Ascolta la lezione» requests the current block and the next 2 readable blocks (within revealed sections, never past an unanswered required exercise) whose status is `on_request` or `pending`, and keeps requesting the following ones as reading advances (at most 3 per call). It waits for every block it requested; a requested block that ends `failed` plays another voice's clip if any, else is skipped. It does not request `failed` blocks. A requested block is waited for until `ready` or `failed`; another voice's clip is played only when the requested block ends `failed`. The app gives up after 60 s. Polling is every 2 s while a requested block is `pending`. A requested block that goes back to `on_request` is requested again.
5. **Fallback unchanged** (Decision §4): an external engine failure fails the entry at once and queues the block in the local default voice.
6. **One-off migration** at deploy: the SQL deletes the queue entries of external voices (voice ids starting with `elevenlabs.`), so the worker does not spend characters nobody asked for.

Voice samples, the clip cache and the 90-day expiry are unchanged.

**Alternatives rejected.**
- A configuration flag to keep eager preparation for external voices.
- Prefetching decided by the server: only the app knows the revealed sections and the required-exercise gates.

**Consequences.**
- Characters are spent only on blocks the user asks to hear, directly or through continuous reading.
- A lesson made with the local voice, opened with an ElevenLabs voice, gets the ElevenLabs clip when the app requests the block; until then the local clip is played.
- The first play of a block can wait for the engine (up to 60 s before the app gives up).
- Contracts: `audio.md` v1.3 (§1, §3, §3.1, §6); `lessons.md` v1.18 (§3 endpoint table).
