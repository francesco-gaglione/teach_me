# teach_me backend

Rust workspace (clean architecture): `domain` <- `application` <- `api`, with `infrastructure` implementing the domain ports. See `docs/adr/0002-backend-crate-structure.md`.

## Run in development

```bash
cd backend
export TEACH_ME_SECRET_KEY="$(openssl rand -base64 32)"   # required: encrypts the users' LLM keys
export TEACH_ME_BIND_ADDR=127.0.0.1:8080              # default
export TEACH_ME_DATABASE_URL=sqlite://teach_me.db     # default, created if missing
export RUST_LOG=info,tower_http=debug
cargo run -p api --bin teach-me
```

Reaching the backend from the phone over Tailscale: the default `127.0.0.1` only accepts local connections. Set `TEACH_ME_BIND_ADDR` to the machine's Tailscale IP (e.g. `100.x.y.z:8080`) or to `0.0.0.0:8080`. Only use `0.0.0.0` if the host is not otherwise reachable from untrusted networks.

Full example for the phone:

```bash
TEACH_ME_SECRET_KEY="$(cat ~/.teach_me_secret_key)" \
TEACH_ME_BIND_ADDR="$(tailscale ip -4):8080" \
TEACH_ME_DATABASE_URL=sqlite://$HOME/teach_me/teach_me.db \
TEACH_ME_LOG_FORMAT=text \
cargo run --release -p api --bin teach-me
```

Configuration comes from an optional TOML file (`TEACH_ME_CONFIG`, or `config/teach_me.toml` if present; see `config/teach_me.example.toml`). `TEACH_ME_*` variables win over the file. Other variables: `TEACH_ME_DATA_DIR`, `TEACH_ME_PDFIUM_DIR` (see PDF documents below), `TEACH_ME_LOG_FORMAT` (`text`|`json`), `TEACH_ME_BODY_LIMIT_BYTES`, `TEACH_ME_REQUEST_TIMEOUT_SECS`. Resource limits (environment only): `TEACH_ME_USER_STORAGE_QUOTA_BYTES` (default 1 GiB of uploaded documents per user, `0` = unlimited, over it `409 storage_quota_exceeded`), `TEACH_ME_USER_DAILY_LLM_TOKENS` (input + output tokens per user per UTC day, default `0` = off, over it `429 llm_budget_exceeded` with `Retry-After` until 00:00 UTC; new requests and new jobs are refused, work already running finishes), `TEACH_ME_MAX_SSE_PER_USER` (default 8 concurrent streams, then `429 rate_limited`), `TEACH_ME_JOB_MAX_CONCURRENT` (default 2, all users together) and `TEACH_ME_JOB_TIMEOUT_SECS` (default 900); the last three must be greater than zero. The server refuses to start without a valid `TEACH_ME_SECRET_KEY` (32 bytes in base64) and says why; see Users below. `TEACH_ME_API_TOKEN` is no longer used (ignored, with a warning).

```bash
curl -s localhost:8080/health
# Sign in (the user is created first, see Users) and keep the session token:
TOKEN=$(curl -s -H 'Content-Type: application/json' \
  -d '{"username":"owner","password":"..."}' localhost:8080/api/v1/auth/login | jq -r .token)
curl -s -H "Authorization: Bearer $TOKEN" localhost:8080/api/v1/health
```

Migrations in `migrations/` run at startup (never edit an applied one; add a new file).

Migration `0014` is a `-- no-transaction` file (it must switch the foreign keys off to rebuild the parent tables). Its own `BEGIN`/`COMMIT` makes the changes atomic, but sqlx records the migration in `_sqlx_migrations` only afterwards: if the process dies exactly between the `COMMIT` and that record (a window of milliseconds), the next start tries to apply `0014` again and stops with an error such as `table users already exists`. Remedy, with the service stopped: restore the pre-deploy backup (`./backup.sh restore ...`; `deploy.sh` takes one before every deploy) and deploy again. Do not insert the `_sqlx_migrations` row by hand: its checksum must match the file.

### Chat with the Tutor
The Tutor, the Researcher, the Planner, the Generator, the Grader and the skill decomposition use the LLM key **of the user who owns the topic**: each user saves theirs from the app (`PUT /me/llm-key`) or the operator does with `teach-me user set-llm-key`. Never put a key in a versioned file. Without one, what needs the model answers `409 llm_key_missing` and creates nothing; a key the provider refuses (401/403) gives `llm_key_rejected`, and an account out of credit (402, or a billing error on an open stream) gives `llm_credit_exhausted`, not retried automatically (contract `docs/contracts/users.md` §3). If `TEACH_ME_ANTHROPIC_API_KEY` (fallback `ANTHROPIC_API_KEY`) or, with OpenRouter, `TEACH_ME_OPENROUTER_API_KEY` is set, at first start it becomes the key of the user `owner` if `owner` has none; afterwards the server does not use it. Models, effort and timeouts per role are configured in the `[llm]` section (see `config/teach_me.example.toml`); the defaults are compiled in. The Generator can read the web sources of a lesson with the provider's web fetch tool: `[llm.roles.generator] max_fetches` (0 = off, the default, until the real test of `docs/adr/0009-web-fetch-generator.md` passes; through OpenRouter it also needs `server_web_fetch = true` under the provider). `ANTHROPIC_BASE_URL` is ignored on purpose: use `TEACH_ME_ANTHROPIC_BASE_URL` for a different endpoint. To use OpenRouter instead (same adapter, its Anthropic-compatible endpoint): `TEACH_ME_LLM_PROVIDER=openrouter` and `TEACH_ME_OPENROUTER_API_KEY`; model ids are mapped to OpenRouter slugs (`claude-haiku-5-5` → `anthropic/claude-haiku-5.5`). The prompts in `prompts/` are embedded at build time, so edit then rebuild. Contract: `docs/contracts/chat.md`.

```bash
T=<topic id>
curl -s -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"text":"Voglio imparare Rust"}' localhost:8080/api/v1/topics/$T/messages
curl -N -H "Authorization: Bearer $TOKEN" localhost:8080/api/v1/topics/$T/events
```

Mission and preferences (contract `docs/contracts/mission.md`): `GET /topics/{id}/mission`, `GET /topics/{id}/mission/versions`, `POST /topics/{id}/mission/confirm` (`{"version": N}`), `GET /preferences[?topic_id=]`, `DELETE /preferences/{id}`. Drafts and preferences are created by the Tutor's tools (loop capped at 4 tool rounds).

API (all under `/api/v1`, contract in `docs/contracts/folders-topics.md`): `GET|POST /folders`, `GET|PATCH|DELETE /folders/{id}`, `GET|POST /folders/{id}/topics`, `GET|PATCH|DELETE /topics/{id}` (`PATCH` also sets `tutoring_mode` and `target_level`, see Socratic mode). Deleting a folder deletes its topics (SQLite `ON DELETE CASCADE`; `PRAGMA foreign_keys` is enabled on every pooled connection). List endpoints use opaque cursors (`?limit=&cursor=`).

```bash
curl -s -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' \
  -d '{"name":"Lavoro"}' localhost:8080/api/v1/folders
```

### Socratic mode
ADR 0022 (tracking issue #24). Contracts: `docs/contracts/skills.md`, `docs/contracts/chat.md` §6, `docs/contracts/jobs.md` §1. In this mode the Topic's mission is split into skills with a level from 0 to 5 and the next step (diagnostic, lesson, branch or final assessment, recheck) is worked out from the skill map and its evidence.

- **Topic settings.** `tutoring_mode` (`socratic`, the default for new and existing Topics, or `standard`) and `target_level` (4, the default, or 5) are changed with `PATCH /topics/{id}`; creation ignores them (`docs/contracts/folders-topics.md` §1–3). A change applies from the next lesson. Raising `target_level` on a completed Topic can reopen it (`skills.md` §8).
- **Endpoints** (`api::skills`, `api::tutor_sessions`): `GET /topics/{id}/skills` (the skill map) and `POST /topics/{id}/skills/confirm` (`{"version": N}`), `GET /topics/{id}/next-step` and `POST /topics/{id}/next-step/start` (`skills.md` §9–11), `POST /topics/{id}/tutor-sessions`, `GET /topics/{id}/tutor-sessions/current` and `POST /topics/{id}/tutor-sessions/{session_id}/abandon` (`chat.md` §6.1). Placement, assessment and surprise lessons go through the normal lesson routes (`docs/contracts/lessons.md`); the Grader's Socratic follow-ups and the prediction and surprise checks are part of the lesson flow.
- **Jobs** (`domain::JobKind`; contract `jobs.md` §1): `skill_decomposition` (when `research` ends, after a confirmed mission change, and from `GET` of `skills` or `next-step` when the map is older than the confirmed mission); `skill_backfill` (once, at the first such `GET` on a Topic that has no decomposition: assigns records and cards to skills and estimates the levels); `assessment_preparation` (`next-step/start` for the final assessment with `via = chat`: the integrated problem and its rubric; the session stays `preparing` until it succeeds, exposed as `preparation_job_id`); `tutor_grading` (when a chat session closes with `pending` slots; it also runs at startup and periodically for stranded ones). The first two start only if the user has an LLM key. A failed job is retried by the user (`POST /topics/{id}/jobs/{job_id}/retry`).
- **Tutor session modes** (`chat.md` §6.1, §6.4): `interview` (no confirmed mission), `free`, `surprise` (opened from the Topic at most once per 48 hours when a candidate skill exists, `skills.md` §7.7, or by `next-step/start` for a recheck step), `diagnostic` and `assessment` (branch or final; opened by `next-step/start`). The exam modes use the tools `next_question` and `grade_answer` (`tutor-tools-v7`); an answer the Grader does not settle within its time budget stays `pending` and is graded later (`chat.md` §6.5).
- **Limits in code.** An open session with no activity is abandoned after 24 hours, applied lazily when it is read, opened or written to; a failed assessment blocks the same scope for 24 hours (`next-step`: `wait` / `assessment_cooldown`); the Tutor's tool loop is capped at 4 rounds per turn. There are no Socratic settings in `config/teach_me.example.toml` or in the environment.

### PDF documents
The user can upload up to 5 PDFs per topic (`POST /api/v1/topics/{id}/documents`, multipart, one `file` field). Lessons then follow the chosen sections and cite their pages, next to the web sources. Contract: `docs/contracts/documents.md`.

- **Limits.** 50 MB per file, on this route only (every other route keeps `TEACH_ME_BODY_LIMIT_BYTES`, and the upload has no request timeout). More than 1,500 pages, password-protected files and scans without selectable text (fewer than 200 characters per page on average, or more than half of the pages empty) are refused by the import job with `too_many_pages`, `encrypted_pdf` and `no_text`. There is no OCR.
- **The original file is not kept.** The upload is streamed to `<data dir>/uploads/<id>.pdf` (never held in memory), read once by the `document_import` job, and deleted as soon as the import succeeds, or when the document is deleted. A failed import keeps the file so that a retry can run; a partial upload left by a crash is removed at startup. What is stored (and backed up with the database) is the text of each page and the sections built from the PDF's bookmarks (or blocks of 10 pages).
- **PDF engine.** Text is extracted with PDFium (`pdfium-render`), a shared library loaded at run time: the Docker image contains it (`/usr/local/lib/pdfium`, pinned and checked by hash). In development download `pdfium-linux-x64.tgz` from <https://github.com/bblanchon/pdfium-binaries/releases>, unpack it and set `TEACH_ME_PDFIUM_DIR` to its `lib/` directory (or install `libpdfium.so` in the library path). Without it the backend still starts, with a warning, and imports fail with `internal`; the PDF tests of `infrastructure` are skipped (see Testing PDFs below). Why PDFium: `docs/adr/0007-pdf-extraction.md`.
- **Settings.** `TEACH_ME_DATA_DIR` (default: the directory of the database file) and `TEACH_ME_PDFIUM_DIR`.

```bash
curl -s -H "Authorization: Bearer $TOKEN" -F file=@book.pdf localhost:8080/api/v1/topics/$T/documents
```

**Testing PDFs locally.** `scripts/fetch-pdfium.sh /tmp/pdfium` downloads the same pinned, hash-checked build that the Docker image and CI use; then `TEACH_ME_PDFIUM_DIR=/tmp/pdfium/lib TEACH_ME_REQUIRE_PDFIUM=1 cargo test -p infrastructure --test pdf`. Without `TEACH_ME_REQUIRE_PDFIUM` the tests skip (and look green) when PDFium is missing; with it they fail. CI sets it. The committed fixture `crates/infrastructure/tests/fixtures/sample.pdf` is regenerated with `scripts/gen-fixture-pdf.py`.

Before a release, try the extractor on a real book: `TEACH_ME_REQUIRE_PDFIUM=1 TEACH_ME_PDFIUM_DIR=… TEACH_ME_TEST_PDF=book.pdf cargo test -p infrastructure --test pdf -- --ignored --nocapture`.

### Read aloud
ADR 0013 / `docs/contracts/audio.md`.

- `domain::readable_blocks` gives the readable blocks of a lesson document with the text the voice speaks (heading, paragraph, callout, diagram `alt`; markdown cleaned, `[[key]]` read as the glossary term).
- `domain::SpeechSynthesizer` is the engine port (opaque voice ids, engine/model/params identity for the cache key). The adapter `infrastructure::Qwen3TtsSynthesizer` calls `POST {TEACH_ME_TTS_URL}/v1/tts` with a fixed seed and encodes the 24 kHz WAV to Ogg Opus mono 32 kbit/s (`opus` crate with libopus built from source and linked statically: the build needs `cmake`, the runtime image nothing).
- `application::ClipCache` makes clips on demand and stores them: metadata in `audio_clips` (migration 0017), files in `TEACH_ME_AUDIO_DIR` (`<clip id>.ogg`, written through a temporary file in the same directory), keyed by a hash of spoken text, engine, model, voice and parameters.
- Settings, all optional: `TEACH_ME_TTS_URL` (unset = feature off), `TEACH_ME_TTS_VOICES` (`id:Label,...`, default `vivian:Vivian,serena:Serena,ryan:Ryan,aiden:Aiden,eric:Eric,dylan:Dylan`), `TEACH_ME_TTS_DEFAULT_VOICE` (default `vivian`, must be in the list), `TEACH_ME_TTS_MODEL` (default `1.7b-customvoice`, part of the cache key), `TEACH_ME_AUDIO_DIR` (default `/audio`). A wrong value stops the start. See `deploy/.env.example`.
- Second engine, ElevenLabs (ADR 0025, `docs/contracts/audio.md` v1.2). On with `TEACH_ME_TTS_URL` + `TEACH_ME_ELEVENLABS_API_KEY`: the key alone enables it (a setup that set the key only for dictation now also offers it; nothing is spoken by ElevenLabs unless a user picks one of its voices or `TEACH_ME_TTS_PROVIDER=elevenlabs`). There is no voice list to write: the server fetches the account's Italian voices itself (`GET /v2/voices`, at most 20, ids get the `elevenlabs.` prefix) in the background at startup, retries every minute until the first success and refreshes every 24 hours; a failed refresh keeps the last list. Until the first list arrives the engine is not in `GET /tts/voices` and `GET /ready` reports it `down`. `TEACH_ME_ELEVENLABS_TTS_VOICES` is no longer read: if set, a startup warning says it is ignored. Key without `TEACH_ME_TTS_URL`: a startup warning (no key in it) and read-aloud stays off. Optional: `TEACH_ME_ELEVENLABS_TTS_MODEL` (default `eleven_multilingual_v2`), `TEACH_ME_ELEVENLABS_TTS_DEFAULT_VOICE` (bare id; used while it is in the fetched list, else the first voice), `TEACH_ME_ELEVENLABS_TTS_MONTHLY_CHARS` (positive integer, default 100000), `TEACH_ME_TTS_PROVIDER` (`local` default or `elevenlabs`: whose default voice is the server default; any other value stops the start; `elevenlabs` without the engine configured logs a warning and uses local), `TEACH_ME_ELEVENLABS_URL` (shared with dictation). `GET /tts/voices` adds `engines` and `engine` per voice; `GET /ready` adds `checks.tts_engines` (`local`: `ok`/`down`; `elevenlabs`: `ok`/`down`/`cap_reached`; absent when read-aloud is off; never makes the service `not_ready`). The lesson text leaves the server with this engine.
- The audio queue is internal (not a `Job`): table `audio_queue` (migration 0018), port `domain::AudioQueue`, adapter `SqliteAudioQueue`. One worker (`application::AudioWorker`, spawned in `main` only when `TEACH_ME_TTS_URL` is set) makes one clip at a time: highest `bump` first (the lesson opened last), then oldest request. An entry exists only while its clip is missing, so a restart just resumes (`running` entries are queued again). A block that fails 3 times is `failed` until the lesson is opened again; an engine that is down (`SpeechError::Unavailable`) uses no attempt, the worker backs off 60 s.
- Triggers (`application::AudioPreparer`, voice = the user's effective voice, see `AudioPreparer::voice_of`), for local voices only: after a `lesson_generation` saves its lesson, and on every `GET /lessons/{id}`, which also queues `failed` blocks again and moves the lesson to the front. For an ElevenLabs voice neither queues anything: the blocks are queued by `POST /lessons/{id}/audio/requests` (`docs/contracts/audio.md` §3.1). Migration 0042 deletes the queued entries of external voices left by earlier versions. Queue errors are logged, never returned. `AudioPreparer::states` tells queued/running/failed per block, for the manifest.
- User voice: `users.tts_voice` (migration 0019) keeps the saved choice; the effective voice is worked out in `application` (`AudioPreparer::effective_voice`: the saved one while the server lists it, else the default) and is what `User.tts_voice` shows (`null` with the feature off). `PUT /me/tts-voice`: `422 unknown_voice`, `409` when off. When a lesson is prepared for voice V, `SqliteAudioQueue::enqueue` deletes that lesson's still-`queued` entries of other voices (a running one finishes).
- Endpoints (`api::audio`, use cases in `application::AudioService`): `GET /lessons/{id}/audio` (manifest: derived from the document, the clip cache and the queue; never queues; lesson checked first, so another user's lesson is `404` even with the feature off), `POST /lessons/{id}/audio/requests` (body `block_ids`, 1 to 3 distinct readable blocks; queues the ones without a clip in the user's voice ahead of the queue and restarts `failed` ones; checks `400 invalid_id`, `404`, `409 conflict` with the feature off, `422 validation_failed`, in that order; answers the manifest), `GET /tts/voices`, `GET /audio/clips/{id}`. A clip is readable if it is a voice sample (recognised by its cache key) or `audio_clip_grants` has (user, clip), written when the manifest names it (also as the other-voice fallback). The file is streamed in 64 KiB chunks through `ClipStore::size`/`read_range`; one `Range` is served as `206`, past the end is `416` with `Content-Range: bytes */size`, several ranges or a malformed header are ignored.
- Voice samples are not in the persistent queue: `AudioPreparer::prepare_samples` (called in `main` at startup) puts the missing ones in memory and the worker makes one only when the queue is empty, so lessons always go first; a sample that fails 3 times is dropped until the next start.
- The engine can take minutes per paragraph: the adapter allows 15 minutes per request. The engine itself refuses texts over its own character limit (HTTP 400, reported as a failed synthesis).
- Orphan clip files: after a database restore (`backup.sh restore`) the volume may hold `<clip id>.ogg` files that no `audio_clips` row mentions. They are harmless (never served, the clips are made again on demand), only disk space. To clear them, stop the service and empty the volume: `docker compose -p teach_me stop teach-me && docker run --rm -v teach_me_audio:/audio alpine sh -c 'rm -f /audio/*.ogg'`, then start it again (clips regenerate as lessons are opened).

### Voice call with a teacher (ADR 0026)

Configuration, storage, `POST /api/v1/lessons/{id}/call` (the start of the turn-based call of the OpenSpec change `build-turn-based-voice-call`: it checks the user's LLM key (`409 llm_key_missing`, `429 llm_budget_exceeded`), builds the teacher prompt with the lesson, records the call and answers `call_id`, `started_at`, `max_duration_seconds` and the month figures; no provider token or configuration, and a failed start records nothing. The prompt stays in memory, by `call_id`, for the call session, so it does not survive a restart; no ElevenLabs agent is needed) and `POST /api/v1/calls/{id}/end` (no body; `503 call_unavailable` when the feature is off; always `200` for a call of the user, and a repeated end answers the stored values). The backend measures the duration itself, from the moment the call's connection opens to its end, capped at 1800 s, 0 if it never opened; the connection is recorded through `CallService::mark_connected`, which accepts one per call, within 5 minutes of its start (later it is a `409`). Calls never ended by the app are closed by a background task (first pass 10 s after the start, then every 5 minutes): an open call older than 35 minutes gets the same measured duration. `GET /api/v1/calls/availability` (`available`, the user's minutes this month, the threshold, `over_threshold` and `max_duration_seconds` 1800; always `200`, with `available: false` and null counts when the feature is off). The call is on only when a speech-to-text engine is configured, the read-aloud engine is a remote one (`TEACH_ME_TTS_PROVIDER=elevenlabs` with its key and `TEACH_ME_TTS_URL`, never the local engine) and `TEACH_ME_CALL_MONTHLY_MINUTES` is set (per user, positive integer; above it the app warns, never blocks); anything missing means the feature is off. With the monthly TTS character cap reached no new call is offered (availability `available: false`, start `503`); ending a call still works. A threshold that is set but not a positive integer stops the start. Migration 0043 adds the `calls` table and 0044 replaces the old conversation id with the connection instant: start, connection, end and duration, never audio or text. The month count sums the seconds of the user's closed calls started in the UTC calendar month and rounds the total up to whole minutes. See `deploy/.env.example`.

**The call connection.** `GET /api/v1/calls/{call_id}/ws` with the same Bearer token carries the whole call. Before the upgrade: `404` for an unknown or foreign call; `409 conflict` for a closed or already connected call, one past the 5-minute window, or one whose prompt is no longer held (server restart, or a newer call of the same user); `409 llm_key_missing`; `503 call_unavailable` with the feature off. Text frames are JSON events with a `type`, audio is binary. From the app: a binary frame with one whole utterance (PCM s16le 16 kHz mono, at most 120 s; a longer one is ignored, a far longer one closes the connection), `playback_finished{turn}`, `tool_result{id,result}`, `app_message{text}`, `end`; unknown types are ignored. From the backend: `teacher_audio{turn,seq,duration_ms}` followed by one binary Ogg Opus clip, `turn_failed{turn}` before the `turn_end{turn}` of a turn a failure left silent, `tool_call{id,name,arguments}`, and last `end{reason}` (`teacher`, `time_limit`, `app`, `error`). The call is closed, and its duration stored, when the connection is over for any reason; the end request (`end{reason: app}`) and the stale pass (`error`) stop a running session. A text frame over 16 KiB is ignored, and at most 8 app messages wait for a turn to end (the oldest go). The backend pings every 20 s; a client that sends nothing, not even a pong, for 60 s or takes no frame for 15 s is dropped, and no connection outlives 31 minutes.

#### Measuring one call turn

`turn-latency` times speech-to-text, the first sentence of the LLM reply and its speech on the real adapters. **Every run calls paid services.** It needs `TEACH_ME_ELEVENLABS_API_KEY`, `TEACH_ME_ANTHROPIC_API_KEY` and, to make an utterance, `ffmpeg`. The model is the tutor role's (`--model` overrides it); `--help` lists the rest.

```sh
cargo run --release -p api --bin turn-latency -- --make-utterance "Non ho capito la differenza tra stack e heap, me la rispieghi?" --input utterance.pcm
cargo run --release -p api --bin turn-latency -- --input utterance.pcm --turns 5
```

The total is the sum of the three stages. It leaves out the silence that closes the utterance and the network to the tablet, and the prompt is a short stand-in for the teacher's.

### Dictation (speech-to-text)

ADR 0023 / `docs/contracts/stt.md`.

- `domain::SpeechTranscriber` is the engine port (WAV bytes and an optional language in, text and the detected language out; `is_up` for readiness). The adapter `infrastructure::OpenAiSttTranscriber` speaks the OpenAI-compatible `POST {TEACH_ME_STT_URL}/v1/audio/transcriptions` (multipart `file`, `model`, `response_format=verbose_json`, `language` when asked) and probes `GET {TEACH_ME_STT_URL}/health`; any engine with that API fits (speaches/faster-whisper, whisper.cpp server, LocalAI). A language reported as a name (`italian`) instead of an ISO 639-1 code is passed on as `null`.
- `application::DictationService` checks the input (a WAV header, a two-letter lowercase language) and answers `available`. `GET /api/v1/stt` and `POST /api/v1/stt/transcriptions` are in `api/src/stt.rs`; the second has its own 5 MiB body limit and a 200 s timeout (`Limits::stt_bytes`, `stt_timeout`), the adapter gives up after 180 s. The audio is held in memory for the request and never stored; neither the audio nor the transcript is logged.
- Settings, all optional: `TEACH_ME_STT_URL` (local engine; unset = no local engine), `TEACH_ME_STT_MODEL` (default `Systran/faster-whisper-small`), `TEACH_ME_ELEVENLABS_API_KEY` (ElevenLabs Scribe, ADR 0024; unset or empty = not configured; a secret: put it only in the server's `.env`, never commit it), `TEACH_ME_ELEVENLABS_STT_MODEL` (default `scribe_v3`), `TEACH_ME_ELEVENLABS_URL` (default `https://api.elevenlabs.io`), `TEACH_ME_STT_PROVIDER` (`local` or `elevenlabs`, default `local`: the engine used when a request has no `engine`; any other value stops the start; if it names an engine that is not configured the server starts, logs a warning and uses the other one). With no engine configured the feature is off. A wrong value stops the start. With the ElevenLabs engine the audio leaves the home server.
- `application::DictationService` also picks the engine: `engine` query (unknown or not configured: `400 invalid_engine`), else the default. Fallback is one-directional: a failing ElevenLabs request is retried on the local engine (warning with the failure kind only; the response says `engine: local`); a local request never reaches ElevenLabs. Checks run in the order: feature off, `language`, `engine`, body. `GET /ready` reports `checks.stt` (`ok` if any configured engine is up, `down`, or `disabled`) and `checks.stt_engines` (one `ok`/`down` per configured engine, absent when none), each probe cached for 5 s; `down` does not make the service `not_ready`. See `deploy/.env.example`.

## Tracing (OpenTelemetry, Jaeger)

Off by default. Setting `OTEL_EXPORTER_OTLP_ENDPOINT` (or `[telemetry] otlp_endpoint` in the toml; the variable wins) turns on span export over OTLP/HTTP protobuf (`<endpoint>/v1/traces`), with `service.name=teach-me`. Spans: HTTP requests (method, matched route, status), jobs (kind, id, outcome), LLM calls (role, model, token counts) and TTS calls (voice, text length). No bodies, headers, keys or lesson/chat text are recorded. Spans are flushed at shutdown.

- **Activate (compose):** `docker compose up -d` already starts `jaeger` (pinned `jaegertracing/jaeger`, in-memory, last 5000 traces, 512 MB) and points `OTEL_EXPORTER_OTLP_ENDPOINT` at `http://jaeger:4318`.
- **Open the UI:** http://127.0.0.1:16686 on the host (service `teach-me`). Set `JAEGER_UI_BIND_IP` in `.env` to publish it on another address (it has no login: use the Tailscale IP, never a public one).
- **Deactivate:** `OTEL_EXPORTER_OTLP_ENDPOINT=` (empty) in `.env`, and `docker compose stop jaeger` if you do not want the container.

## Logging e privacy

I log e le span di tracing non contengono mai dati sensibili: password, token di sessione, chiavi API, header `Authorization`/`Cookie`/`Set-Cookie`, testo dei messaggi, risposte dei modelli, contenuto di lezioni e documenti, URL con query string.
- Si loggano id, conteggi, lunghezze e codici di errore, mai il contenuto. Niente `?valore` (Debug) su stringhe che possono contenere testo dell'utente o del modello.
- Le credenziali vivono in `domain::Secret` (Debug/Display stampano `[redacted]`); `#[instrument]` va usato con `skip_all` e campi espliciti.
- Gli errori del provider LLM si loggano con `LlmError::log_summary()`: il testo del provider puo' ripetere il prompt, quindi viene omesso, tranne i primi 200 caratteri di `InvalidRequest` (servono a diagnosticare la configurazione). Rischio residuo: quei 200 caratteri potrebbero citare un frammento della richiesta. Gli errori del motore TTS si loggano solo per categoria (`AudioError::log_kind()`) e gli URL letti dal modello senza query e fragment.
- Il layer HTTP segna come sensibili gli header di credenziali (`SetSensitiveHeadersLayer`) e la span `http` ha solo metodo, path e rotta, mai query string, header o body.
- Il test `crates/api/tests/log_privacy.rs` cattura i log a livello TRACE e fallisce se un marcatore segreto compare.

## Verify

```bash
./scripts/check.sh   # fmt --check, clippy -D warnings, tests
cargo tree -p domain # must not list tokio/axum/sqlx/reqwest
```

## Users

Several people can use the same backend, each with a user name and password, their own LLM key and their own folders, lessons and reviews: nobody sees anything of the others (a resource of another user is `404`, as if it did not exist). Design: `docs/adr/0008-multiutenza.md`; contract: `docs/contracts/users.md`.

There is no registration and no admin API: the operator manages users **on the server**, with subcommands of the same binary. In the container: `docker compose exec teach-me teach-me user ...` (add `-T` when piping input in). Passwords and keys are read from standard input, one line, never from arguments (so they stay out of the shell history and the process list); a terminal counts as "no input".

| Command | Effect |
|---|---|
| `user add <username> [--display-name <name>]` | creates the user; password from stdin, or a temporary one printed **once** |
| `user list` | user name, name, state, whether an LLM key is set, last sign-in |
| `user passwd <username>` | new password (stdin, or generated and printed once); every session of the user is revoked |
| `user rename <username> <new>` | changes the user name |
| `user set-llm-key <username>` | reads the key from stdin; never prints it |
| `user disable <username>` / `user enable <username>` | blocks / allows the sign-in; disabling revokes the sessions |
| `user delete <username> [--yes]` | deletes the user, all their data and their uploaded files; asks to type the name |

```bash
printf '%s' 'a long password' | docker compose exec -T teach-me teach-me user passwd owner
docker compose exec teach-me teach-me user add valentina --display-name Valentina   # prints a temporary password
printf '%s' "$KEY" | docker compose exec -T teach-me teach-me user set-llm-key valentina
```

User names are 3-32 characters of `a-z 0-9 . _ -` (compared in lowercase); passwords 10-128 characters. Passwords are stored with Argon2id (19 MiB, 2 iterations, 1 lane: the OWASP minimum, written in `crates/infrastructure/src/crypto.rs`). A sign-in gives an opaque token (256 random bits, stored only as its SHA-256), valid 90 days from the last request. After 5 failed sign-ins for the same name in 15 minutes the answer is `429` with `Retry-After` (counted in memory: a restart resets it). The LLM keys are in the database encrypted with XChaCha20-Poly1305 under `TEACH_ME_SECRET_KEY`.

Known limits, accepted: (a) five wrong passwords for a user name block that name for 15 minutes **even if a stranger sent them**, and the real user waits (`429` with `Retry-After`); (b) the count is in memory: a restart resets it, and it is shared by all names longer than 32 characters (which cannot exist); (c) there is no attempt limit on `PUT /me/password` and `PUT /me/llm-key` (they need a valid session); (d) secrets are not zeroed in memory; (e) at most 3 password verifications run at once (19 MiB each); (f) an open event stream checks its session at every ping (15 s), so it ends within that time after a logout, a password change, or a user disabled or deleted (also from the command line, another process).

### Upgrading from the single-user version (once)

1. **Generate the secret key and keep it safe**, outside the database backups: `openssl rand -base64 32`. Add it to `.env` as `TEACH_ME_SECRET_KEY=...` (`/srv/teach_me/.env` with the pipeline). Without it the backend does not start (and `deploy.sh` stops before building). Do not change it later: the stored LLM keys could not be read any more.
2. Deploy as usual (`git push`, or `deploy.sh`). Migration `0014` creates the user `owner`, **without a password**, and gives it every folder, topic and preference that exist; at first start the OpenRouter/Anthropic key still in `.env` becomes the key of `owner`. Until the next step nobody can sign in. The old `TEACH_ME_API_TOKEN` is ignored (a warning in the log): remove it from `.env`.
3. **Set the password of `owner`:** `printf '%s' '<password>' | docker compose exec -T teach-me teach-me user passwd owner` (or without input to get a generated one).
4. Update the app (the old one gets `401` everywhere) and sign in as `owner`: all the data is there and lessons are generated with the key already saved, with nothing to enter again.
5. Other people: `docker compose exec teach-me teach-me user add <name>`; they sign in, enter their own key in Settings, and see an empty app.
6. **Remove the LLM key from `.env`** (`TEACH_ME_OPENROUTER_API_KEY` / `TEACH_ME_ANTHROPIC_API_KEY`) after the first start. As long as it stays in the configuration, `owner` adopts it again at every start whenever `owner` has no key (for example after `owner` removed it from Settings), which is rarely what you want.
7. The secret key is now part of what you must not lose: copy it somewhere safe. A lost key does not lose the database, only the saved LLM keys.

## Deploy on a home server

Docker Compose on a Linux x86_64 host. The backend is published on the host's Tailscale IP (ADR 0001: no TLS, the tunnel is encrypted) and, only if `.env` sets `LAN_BIND_IP` (together with `ALLOW_PLAIN_LAN=1`, which `deploy.sh` requires), also on the home LAN IP, where traffic is plain HTTP (ADR 0001, update of 11 November 2026). Files are in `backend/deploy/`; the image is built from the `Dockerfile` (prompts and migrations are embedded in the binary).

1. The host needs Docker with the Compose plugin and Tailscale running. Copy the `backend/` folder (or clone the repo) into a stable directory, e.g. `~/teach_me/backend`.
2. Prepare the configuration:
   ```bash
   cd ~/teach_me/backend/deploy
   cp .env.example .env && chmod 600 .env
   openssl rand -base64 32       # paste into TEACH_ME_SECRET_KEY and keep a copy outside the backups
   tailscale ip -4               # paste into BIND_IP
   $EDITOR .env                  # LLM key for the first start only: it becomes the key of `owner`
   ```
   Models are set in `deploy/teach_me.toml` (embedded in the image: rebuild with `--build` after a change). The default is Anthropic directly: Sonnet 5.5 for every role, Haiku 5.5 for the Grader, at most 4 searches for the Researcher. The provider applies to the whole server: every user needs an Anthropic key saved (app Settings, or `teach-me user set-llm-key`); a leftover OpenRouter key is rejected (`llm_key_rejected`). To switch back to OpenRouter: `default_provider = "openrouter"` and OpenRouter keys again.
3. Build and start: `docker compose up -d --build` (the first build compiles Rust and takes a few minutes).
4. Check from the Tailscale IP (the container becomes `healthy` within ~20 s: `docker compose ps`; `/ready` also checks the database and the job runner):
   ```bash
   curl -s http://<tailscale-ip>:8080/health
   ```
5. Users: set the password of `owner` and create the others (*Users* section above), then enter `http://<tailscale-ip>:8080` in the app and sign in with user name and password. From the LAN, with `LAN_BIND_IP` set (and `ALLOW_PLAIN_LAN=1`, exactly 1), the URL is `http://<lan-ip>:8080`: the app keeps a single address, so the LAN one only works at home.

Optional `.env` variables for the exposure and resources:
- `LAN_BIND_IP`: see above (plain HTTP); a value exported in the shell wins over `.env`, as in compose. If it is not a loopback address, `deploy.sh` refuses to run unless `ALLOW_PLAIN_LAN=1` is in the same `.env`.
- `ALLOW_PLAIN_LAN=1`: explicit opt-in to plain-HTTP exposure on the LAN (traffic, passwords and session tokens in clear).
- `TEACH_ME_MEM_LIMIT`: memory limit of the `teach-me` container (default `2g`, also applied as `memswap_limit`: no swap).

The SQLite database lives in the Docker volume `teach_me_data` (`/data/teach_me.db`) and survives rebuilds and restarts.

### Read aloud (`tts` service, ADR 0013)

`docker compose up` also starts `tts` (container `teach-me-tts`): the Qwen3-TTS 1.7B engine written in C (`deploy/tts/Dockerfile`, engine commit pinned by `ENGINE_COMMIT`), CPU only, with 8 threads, low priority (`nice 19`) and a 5 GB memory limit (measured peak about 2.8 GB). The model lives in `/models/<revision>` of the volume (one directory per pinned revision). A legacy `qwen3-tts-1.7b` folder is moved there if it records the same revision; otherwise it is stale, never loaded, and the entrypoint warns with its size and the `docker run ... rm -rf` command to delete it. It publishes no ports: only the backend reaches it, as `http://tts:8080` (`TEACH_ME_TTS_URL`, already set by compose; leave it commented in `.env`, or set `TEACH_ME_TTS_URL=` empty to switch the feature off).

- **First start:** `entrypoint.sh` downloads the model (about 4.5 GB) into the volume `teach_me_tts_models`. The download resumes after an interruption and the model folder appears only when it is complete. `deploy.sh` does not wait for it: the backend starts anyway, and listening works once `docker ps` shows `teach-me-tts` as `healthy` (`docker logs -f teach-me-tts` shows the progress).
- **Long requests:** the engine runs with `--max-request-seconds 300` (the default, 60 s, would silently cut long paragraphs). Container variables, if needed: `TTS_THREADS`, `TTS_MAX_REQUEST_SECONDS`, `TTS_NICE`.
- **Image tied to the CPU:** the engine is compiled with the SIMD instructions of the machine that builds the image; build and run it on the same host (as compose does).
- **ElevenLabs voices (optional, ADR 0025):** with `TEACH_ME_ELEVENLABS_API_KEY` in `.env` the backend also offers the Italian voices of the account (the lesson text then leaves the server); it needs `TEACH_ME_TTS_URL`, which compose sets. Compose passes the optional `TEACH_ME_ELEVENLABS_TTS_MODEL`, `TEACH_ME_ELEVENLABS_TTS_DEFAULT_VOICE`, `TEACH_ME_ELEVENLABS_TTS_MONTHLY_CHARS` and `TEACH_ME_TTS_PROVIDER` through; `TEACH_ME_ELEVENLABS_TTS_VOICES` is ignored. Details in *Read aloud* above.
- **Audio:** clips are kept in the volume `teach_me_audio` (`/audio` in the backend). It is a rebuildable cache: `backup.sh` leaves it out and losing it only costs regenerating the clips.
- **Changing the engine commit:** edit `ENGINE_COMMIT`, check the flags again with `qwen_tts -h` and rebuild with `docker compose build tts`. If the model changes, change `TEACH_ME_TTS_MODEL` too (it is part of the cache key).
- **Previous model in the volume:** since the switch to 1.7B (2026-11-16) the folder `qwen3-tts-0.6b` (2.4 GB) is no longer used. Remove it, with the service running and `healthy`, with `docker run --rm -v teach_me_tts_models:/m alpine rm -rf /m/qwen3-tts-0.6b`.

### Dictation (`stt` service, ADR 0023)

`docker compose up` also starts `stt` (container `teach-me-stt`): speaches (faster-whisper) on CPU, image `ghcr.io/speaches-ai/speaches:0.9.0-rc.3-cpu` (pinned; the 0.9 line is a release candidate because it is the first with `PRELOAD_MODELS` and a public `/health`), model `Systran/faster-whisper-small` (multilingual, int8), a 2 GB memory limit and no published ports: only the backend reaches it, as `http://stt:8000` (`TEACH_ME_STT_URL`, already set by compose; leave it commented in `.env`, or set `TEACH_ME_STT_URL=` empty to switch the feature off). The model lives in the volume `teach_me_stt_models`.

- **First start:** `stt` downloads the model (about 0.5 GB) and is `healthy` afterwards. `deploy.sh` starts it after the backend and does not wait for it.
- **Another model:** set `TEACH_ME_STT_MODEL` and `STT_PRELOAD_MODEL` in `.env` to the same id (for example `deepdml/faster-whisper-large-v3-turbo-ct2`: better Italian, about 1.6 GB and slower on CPU; raise `mem_limit`). Quality and speed on the home server have not been measured yet.
- **Not verified by running:** the image name, tag, port, health path and `PRELOAD_MODELS` come from the speaches repository and the registry tag list, not from a run of the container.

### Operations

- **Logs:** `docker compose logs -f teach-me` (JSON format).
- **New version:** update the code (`git pull`), then `docker compose up -d --build` from the `deploy/` folder, or `./deploy.sh` (below). Migrations run at startup. Before an update with new migrations take a backup (`./backup.sh`). To remove old images: `docker image prune`.
- **Change to `.env` or `teach_me.toml`:** `docker compose up -d` (recreates the container if needed), or `docker compose restart teach-me` for the toml only.
- **Stop:** `docker compose down` (the volume stays; `-v` would delete it, do not use it).

### Backup and restore

`deploy/backup.sh` takes a consistent hot copy (SQLite online backup API, safe while the server writes), checks its integrity, compresses it into `deploy/backups/teach_me-YYYYMMDD-HHMMSS.db.gz` and keeps the latest 14 (`KEEP=30 ./backup.sh` to change it). The container must be running. Copy the `backups/` folder off the host from time to time.

Scheduling, either:

```cron
# crontab -e   (the user must be able to run docker)
30 3 * * * /home/<user>/teach_me/backend/deploy/backup.sh >> /home/<user>/teach_me/backup.log 2>&1
```

or systemd: copy `deploy/systemd/teach-me-backup.{service,timer}` to `/etc/systemd/system/`, fix `User` and the paths, then `sudo systemctl daemon-reload && sudo systemctl enable --now teach-me-backup.timer`.

Restore (stops the service, replaces the DB, starts it again; the current DB stays in the volume as `teach_me.db.before-restore-*`):

```bash
cd ~/teach_me/backend/deploy
./backup.sh restore backups/teach_me-20260101-033000.db.gz
```

### If migrations fail

The backend exits at startup with the error in the logs and the container keeps restarting (`docker compose logs teach-me`). Do not edit the DB or an applied migration by hand (if the message says an applied migration has changed, that version of the code is not compatible with the DB).
1. `docker compose stop teach-me`
2. Go back to the previous version of the code, or restore the latest backup (`./backup.sh restore ...`) if the DB was left half-migrated.
3. `docker compose up -d --build` and check `/health`.
Then report the problem: the migration must be fixed with a new file, never by rewriting the applied one.

### Updating with `deploy.sh`

`deploy/deploy.sh` updates the service on the host in one command: preflight, DB backup, tag `teach-me:prev` on the current image, `docker compose -p teach_me up -d --build`, wait for `teach-me` to answer `GET /ready` (90 s, `HEALTH_TIMEOUT_SECS`; the `tts` and `stt` services, which download their model at first start, are not waited for). If the new version does not become ready it restores the backup and restarts with `teach-me:prev` (variable `TEACH_ME_IMAGE`), still exiting with an error. Every deploy appends a line (UTC time, commit, outcome `ok` / `rolled-back` / `rollback-failed` / `restore-failed` / `failed-first-deploy`) to `$TEACH_ME_DEPLOY_DIR/deploys.log`. Any other failure (preflight refusal, backup or build failure) is logged as `failed`. If the backup restore itself fails during the rollback, the `teach-me` service is left stopped and `deploy.sh` stops with exit status 2 without waiting for health, prints the backup path and the manual restore command: the database state is uncertain. On the first deploy (no previous image) it only prints the logs. The compose project is always `teach_me` and the volume `teach_me_data` has a fixed name: `deploy.sh` and manual commands use the same container and the same DB.

On the host, after updating the code (`git pull`):

```bash
cd ~/teach_me/backend/deploy
./deploy.sh                                       # .env and backups/ in this folder
TEACH_ME_DEPLOY_DIR=/srv/teach_me ./deploy.sh     # or .env and backups/ in another folder
```

From a development machine, `deploy/push-deploy.sh [--allow-dirty] <ssh-host> [remote-dir]` does both steps: it refuses if `backend/` has uncommitted changes (`--allow-dirty` deploys them with a warning and a `-dirty` commit suffix), passes the commit to `deploy.sh` as `TEACH_ME_SOURCE_COMMIT`, and copies `backend/` (working tree, git-ignored files left out) to `<remote-dir>/src/backend` with `rsync --delete`, then runs `deploy.sh` there with `TEACH_ME_DEPLOY_DIR=<remote-dir>` (default `/srv/teach_me`).

Changes that belong to one host only (an extra network, a different Jaeger) go in `deploy/docker-compose.override.yml`: git-ignored, loaded automatically by `docker compose` and `deploy.sh`, and left in place by `push-deploy.sh`.

With `TEACH_ME_DEPLOY_DIR` different from the code folder, pass the same file to manual compose commands too: `docker compose --env-file "$TEACH_ME_DEPLOY_DIR/.env" ...`. Backups are in `backups/` with mode 700, rotated by name. To go back after a deploy that succeeded but is wrong: check out the previous code, run `./deploy.sh` again and, if you need the previous DB, `./backup.sh restore backups/<file>.db.gz`.
