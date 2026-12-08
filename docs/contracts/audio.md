# Contratto: lettura ad alta voce

> Contratto condiviso tra backend e app. Proprietario: tech lead. Versione: **v1.3** (2026-12-08, issue #75: audio on demand for external voices, §1, §3, new §3.1, §6); v1.2.2 (2026-12-08: voci ElevenLabs lette dall'API di ElevenLabs e motore elencato solo mentre ha voci, §1, §4.1, §4.2; voce ElevenLabs che risponde 402 tolta dall'elenco fino al prossimo aggiornamento, §4.1); v1.2.1 (2026-12-08: ripiego ElevenLabs su 401 e 402 subito, stato `pending` durante il ripiego locale, §1, §3); v1.2 (2026-12-08: motore ElevenLabs opzionale, ADR 0025, §1, §3, §4.1, §4.2); v1 (2026-11-13); v1.1 (2026-11-15: pulizia delle clip, §1 e §5, nessun cambio di forma); v1.1, nota del 2026-11-16: tempi del modello 1.7B in §1, nessun cambio di forma. Design: ADR 0013.
> Valgono `api-conventions.md`, `sdui.md`, `lessons.md`, `users.md`. I path omettono il prefisso `/api/v1`.

## 1. Concepts

- The backend generates the audio of a lesson's **readable blocks** with a speech synthesis engine on the server (today Qwen3-TTS, replaceable). A block's audio is a **clip**: an Ogg Opus mono file.
- A clip depends on spoken text (§2), engine, model, voice and parameters. If one of these changes, a new clip is needed; old clips stay in the cache until they have not been used for 90 days, then the backend deletes them.
- **ElevenLabs engine** (optional, ADR 0025): a second, external engine next to the local one. The spoken text of the blocks is sent to ElevenLabs. It is on only with the local engine configured and the ElevenLabs key (ADR 0025 §3); otherwise it is off. Its voices come from the ElevenLabs API (§4.1) and appear only while that list is not empty. An ElevenLabs clip also depends on model, output format and voice settings.
- **Fallback**: if a block of an ElevenLabs voice cannot be generated (engine unreachable, monthly cap reached, or attempts used up), the block becomes `failed` at once and the same block is queued in the default voice of the local engine, ahead of the line. An HTTP 401 (key) or 402 (quota) answer from ElevenLabs counts as engine unavailable and triggers the fallback at once. The fallback goes only from ElevenLabs to local. The local clip is recorded with the local engine and voice, never with the ElevenLabs voice (ADR 0025 §4).
- **Monthly cap** of ElevenLabs (ADR 0025 §5): the backend counts in SQLite, per UTC calendar month, the characters of the spoken text of the successful calls (voice samples included) and checks the cap before every call: a call that would exceed it is not made. At the cap the engine is treated as unavailable for TTS until the next month (`checks.tts_engines` is `"cap_reached"`, `api-conventions.md` §3).
- Each user has **one voice** (§4), valid on all their devices. Voices are **opaque ids** declared by the backend: the app does not know any of them in advance.
- Generation happens in an **internal queue** of the backend, not as a `Job` (`jobs.md`): it does not appear in the job list and does not use the LLM key. One block at a time, at about 4 seconds of work per second of audio (ADR 0013, update 2026-11-16).
- **When the audio of a lesson is prepared** (that is, the blocks with no clip for the user's current voice are queued) depends on the kind of that voice:
  - **Local voice** (the local engine):
    - right after a new lesson is saved (`lesson_generation` job `succeeded`);
    - at every `GET /lessons/{id}` (`lessons.md` §3): opening the lesson. This covers lessons created before the feature and lessons to regenerate after a voice change, and it re-queues the `failed` blocks. The lesson opened last moves to the front of the queue.
  - **ElevenLabs voice**: nothing is queued, neither when a lesson is saved nor when it is opened, and opening does not re-queue `failed` blocks. Opening still grants the clips that the manifest names (§3). ElevenLabs blocks are queued only by `POST /lessons/{id}/audio/requests` (§3.1), which the app sends when the user asks for audio.
- If the server has no engine configured, the feature is **off**: `GET /tts/voices` answers `available: false` and the app hides every listen command.

## 2. Blocchi leggibili e testo parlato

| `type` | Testo parlato |
|---|---|
| `heading` | `text` |
| `paragraph` | `text` ripulito |
| `callout` | `title` (testo semplice, `sdui.md` §9.23) + separatore + `text` ripulito; solo `text` se manca `title`. Separatore: `" "` se `title` finisce con `.`, `!`, `?` o `:`, altrimenti `". "` |
| `diagram` | `alt` |

Gli altri tipi non sono leggibili e non compaiono nel manifest (§3). Anche `missing_component` non è leggibile, e i blocchi del suo `fallback` non hanno un manifest proprio in questa versione.

**Pulizia del markdown inline** (`sdui.md` §3), applicata dal backend:
- `**x**`, `*x*`, `` `x` `` → `x`;
- `[testo](url)` → `testo`;
- citazione `[^key]` → tolta, insieme allo spazio che la precede;
- `[[key|testo]]` → `testo`; `[[key]]` → il `term` della voce `key` del `glossary` del documento;
- le parentesi quadre rimaste diventano tonde (`[x]` → `(x)`): il motore attuale legge `[…]` come comando di stile;
- in ogni testo parlato, anche di `heading` e `alt`: spazi multipli ridotti a uno, spazi agli estremi tolti.

Un testo parlato vuoto dopo la pulizia rende il blocco non leggibile.

## 3. Manifest of a lesson's audio

`GET /lessons/{id}/audio` → `200`

```json
{
  "voice": "vivian",
  "blocks": [
    { "block_id": "p1", "status": "ready", "clip": { "url": "/audio/clips/7f3a…", "voice": "vivian", "duration_ms": 41230 } },
    { "block_id": "c1", "status": "pending", "clip": { "url": "/audio/clips/91bc…", "voice": "serena", "duration_ms": 12040 } },
    { "block_id": "p2", "status": "pending", "clip": null },
    { "block_id": "d1", "status": "failed", "clip": null }
  ]
}
```

| Field | Rules |
|---|---|
| `voice` | the user's current voice (§4); `null` with the feature off |
| `blocks` | one element for **every** readable block (§2), in document order, even if it is not queued yet (then `pending`, or `on_request` for an ElevenLabs voice). The manifest depends only on the document, the existing clips and the queue: the answer does not change whether it arrives before or after `GET /lessons/{id}` |
| `status` | `ready`: the clip with the current voice exists. `pending`: queued or being generated. `failed`: 3 attempts failed; for a local voice it goes back to `pending` at the next opening of the lesson (`GET /lessons/{id}`); for an ElevenLabs voice only `POST /lessons/{id}/audio/requests` starts it over (§3.1). An engine that is off or unreachable uses no attempt: the block stays `pending`. Exception for an ElevenLabs voice (ADR 0025 §4): engine unreachable, monthly cap reached or attempts used up make the block `failed` at once, without waiting for the end of the month. While the local fallback clip of the block is being generated (the ElevenLabs voice has already failed), the block is `pending`, not `failed`; once the local clip exists, the block carries it. `on_request`: the current voice is an ElevenLabs voice, the block has no clip in that voice and no queue entry; nothing is generated until the app requests it (§3.1). It may carry the clip of another voice (`clip` not `null`). It does **not** keep the app polling. The app treats unknown values as `pending` |
| `clip` | the clip to play, or `null`. With `ready` it is always present and its `voice` equals the current one. With `pending`, `failed` or `on_request` it can be a clip **of another voice** of the same text, to use until the new one is ready. A block of an ElevenLabs voice that is `pending`, `failed` or `on_request` may have a clip of a local voice: `clip.voice` says which (ADR 0025 §4) |
| `clip.url` | path relative to `/api/v1`, to be requested with the same `Authorization` |
| `clip.duration_ms` | duration, integer > 0 |

Errors: `400 invalid_id`, `404` (lesson missing or of another user, also with the feature off). With the feature off: `200` with `voice: null` and `blocks: []`.

The manifest **queues nothing**: opening the lesson does it, for local voices (§1). The app polls the manifest while the lesson is open and some block is `pending`, at the intervals in §6 (every 2 seconds while a block the app requested is `pending`, otherwise every 15 seconds).

### 3.1 Audio requests

`POST /lessons/{id}/audio/requests`, body:

```json
{ "block_ids": ["p2", "c1"] }
```

`block_ids`: 1 to 3 distinct ids, each a readable block of the lesson (§2). Duplicate ids are collapsed before the count.

Effect: every listed block with no clip in the user's voice is queued **ahead of all other entries** of the queue. A block in `failed` starts over, with no attempts used. A block already `ready` is left as it is. It works for local voices too, where it only moves the listed blocks to the front.

Response `200`: the manifest of the lesson, in the shape of §3. The clips it names are granted as in `GET /lessons/{id}/audio`.

Errors (`api-conventions.md` §7), checked in this order:
- `400 invalid_id`: the lesson id is not valid;
- `404`: lesson missing or of another user;
- `409 conflict`: the feature is off (as in §4.2);
- `422 validation_failed`, with `details`: `[{ "field": "block_ids", "issue": "too_short" }]` for an empty list, `[{ "field": "block_ids", "issue": "too_long" }]` for more than 3 distinct ids, `[{ "field": "block_ids", "issue": "invalid" }]` for an id that is not a readable block of the lesson.
A body that is not valid JSON, or whose `block_ids` is missing or not a list of strings, is rejected with `422 validation_failed` before the `400`/`404`/`409` checks; the order above applies to well-formed bodies.

## 4. Voci

### 4.1 `GET /tts/voices` → `200`

```json
{
  "available": true,
  "default_voice": "vivian",
  "engines": [
    { "id": "local", "external": false, "default_voice": "vivian" },
    { "id": "elevenlabs", "external": true, "default_voice": "elevenlabs.<voice_id>" }
  ],
  "voices": [
    { "id": "vivian", "label": "Vivian", "engine": "local", "sample_url": "/audio/clips/a81e…" },
    { "id": "serena", "label": "Serena", "engine": "local", "sample_url": null },
    { "id": "elevenlabs.<voice_id>", "label": "Nome della voce", "engine": "elevenlabs", "sample_url": null }
  ]
}
```

- `voices`: l'elenco curato dal server, nell'ordine in cui mostrarlo. Le voci locali vengono dalla configurazione del backend; le voci ElevenLabs vengono dall'API di ElevenLabs, filtrate per l'italiano, al massimo 20, ordinate per `label` e poi per id (ADR 0025 §3). `label` 1-40 caratteri.
- `engines`: i motori attivi, il locale per primo; solo quelli attivi: il locale se configurato, ElevenLabs solo mentre la sua lista di voci non è vuota (ADR 0025 §3). Ogni elemento ha `id` (`"local"` o `"elevenlabs"`), `external` (`false` per il locale, `true` per ElevenLabs) e `default_voice` (la voce predefinita di quel motore).
- `engine` (su ogni voce): uno dei valori di `engines[].id`. Ogni voce appartiene a un solo motore. Gli id delle voci ElevenLabs sono nella forma `elevenlabs.<id>`, opachi per l'app.
- `default_voice` (in alto): la voce predefinita del server, quella del motore indicato da `TEACH_ME_TTS_PROVIDER` (ADR 0025 §3), per chi non ne ha scelta una. Il significato non cambia.
- `sample_url`: clip di una frase di prova fissa letta da quella voce, o `null` se non è ancora pronta (il backend mette in coda i campioni mancanti all'avvio e dopo ogni aggiornamento dell'elenco ElevenLabs, dopo il lavoro delle lezioni). Il campione di una voce ElevenLabs conta nel tetto mensile (ADR 0025 §5).
- `GET /tts/voices` non aspetta mai ElevenLabs: risponde con l'elenco in memoria. Finché l'elenco ElevenLabs non è stato letto, le sue voci non compaiono in `voices` né in `engines`.
- Una voce ElevenLabs la cui richiesta di lettura risponde `402` (per esempio una voce della Voice Library con piano gratuito) viene tolta dall'elenco fino al prossimo aggiornamento, così l'app non mostra mai una voce che non può parlare. Una lezione con un blocco in quella voce ricade sulla voce locale predefinita, come prima (ADR 0025 §3, §4).
- Con la funzione spenta: `available: false`, `default_voice: null`, `voices: []`, `engines: []`.

### 4.2 Voce dell'utente

- `User` (`users.md` §1) ha il campo `tts_voice`: la voce **effettiva** dell'utente. Se la voce salvata non è più nell'elenco (motore o elenco cambiati, oppure elenco ElevenLabs non ancora letto o vuoto), vale `default_voice`. Con la funzione spenta: `null`.
- `PUT /me/tts-voice` con `{ "voice": "serena" }` → `200` con `User`. Errori: `422 validation_failed` (`details: [{field: "voice", issue: "unknown_voice"}]`) se l'id non è nell'elenco; `409 conflict` con la funzione spenta (controllato prima della voce).
- Cambiare voce **non** mette in coda niente: le lezioni si rigenerano quando vengono aperte (§1).
- La voce implica il motore: scegliere una voce ElevenLabs sceglie il motore ElevenLabs, e viceversa (ADR 0025 §2). Nient'altro cambia: `PUT /me/tts-voice` ha lo stesso corpo, la stessa risposta e gli stessi errori.

## 5. Clip

`GET /audio/clips/{clip_id}` → `200`, `Content-Type: audio/ogg`, corpo Ogg Opus mono.

- Serve l'`Authorization`, come ogni richiesta. Un utente può leggere una clip se è un campione di voce (§4.1) oppure se gli è già stata indicata in un suo manifest (§3): il backend registra il permesso quando la mette nel manifest. Per gli altri risponde `404`.
- Il permesso ricorda anche l'ultima volta che un manifest (o l'apertura della lezione) ha nominato la clip, con precisione di un giorno. Una clip non nominata da 90 giorni viene cancellata: chi la chiede dopo riceve `404` e, riaprendo la lezione, il blocco torna `pending` e si rigenera. I campioni delle voci in elenco non scadono; una voce uscita dall'elenco perde questa esenzione.
- Una clip non cambia mai: `Cache-Control: private, max-age=31536000, immutable`. Supporta le richieste `Range` (`206`).
- Errori: `400 invalid_id`, `404` (anche se il file non è più sul disco), `416 range_not_satisfiable` con `Content-Range: bytes */<dimensione>` per un `Range` oltre la fine. Un `Range` multiplo o malformato si ignora e si risponde `200`.

## 6. Rules for the app

- **«Ascolta» button** on every block in the manifest:
  - `ready`: plays or stops the clip;
  - `on_request`: labelled «Ascolta», like `ready`; a tap requests that block only (`POST /lessons/{id}/audio/requests` with that single id) and waits for it, as below;
  - `pending` or `failed` with a `clip` of another voice: plays that clip, unless the app has requested the block and it is still `pending`: then it waits, as below;
  - `pending` without `clip`: disabled, with the label «In preparazione»;
  - `failed` without `clip`: disabled, with the label «Audio non disponibile».
- **Waiting for a requested block.** A block the app requested is waited for until it is `ready` or `failed`. The clip of another voice is played only when the requested block ends `failed`. The app polls every 2 seconds while a requested block is `pending`. After 60 seconds without an answer the app gives up on that block, which is treated as unavailable for that play. If a requested block goes back to `on_request` (for example, after a server restart lost its queue entry), the app requests it again.
- **«Ascolta la lezione»** starts from the first readable block visible at the top of the screen and proceeds in document order. It scrolls the page on the block being read and stops before the first unanswered required exercise (`sdui.md` §3, `required`). Requests:
  - it requests the current block and the next 2 readable blocks, within the revealed sections and never past an unanswered required exercise, whose status is `on_request` or `pending`;
  - as reading advances, it keeps requesting the following ones the same way, at most 3 per call (for a local voice this only moves already-queued blocks ahead);
  - it waits for every block it requested until it is `ready` or `failed` (or the 60 s give-up). A requested block that ends `failed` plays the other voice's clip if there is one, otherwise it is skipped.
  - it does not request `failed` blocks: a `failed` block plays another voice's clip if present, otherwise it is skipped.
- **Polling** of the manifest while the lesson is open: every 2 seconds while a block the app requested is `pending`; otherwise every 15 seconds while some block is `pending`, as before. `on_request` does not keep the polling going.
- The highlighted block is marked as being read.
- **Reading stops** when the user leaves the lesson, when another block is started or the reading continues, and when the app goes to the background.
- **Speed** 0.75× / 1× / 1.25× / 1.5×, pitch unchanged, saved on the device.
