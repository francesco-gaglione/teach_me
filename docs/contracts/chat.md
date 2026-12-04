# Contratto: Chat con il Tutor ed eventi SSE

> Contratto condiviso tra backend e app. Proprietario: tech lead. Versione: **v1.5** (2026-11-29), v1.4 (2026-11-29), v1.3 (2026-11-18).
> **v1.5:** the slot of kind `integrated` carries `rubric_points` (2–6 strings, 1–200 characters, backend-only, passed to the Grader) instead of `rubric` (§6.2; `sdui.md` §11.4, `lessons.md` §6.4). Other kinds unchanged.
> **v1.4:** Tutor sessions, modes and tools (new §6); `session_id` on `ChatMessage` (§1); `session_updated` event (§3).
> **v1.3:** nuova parte `lesson_request` (lezione richiesta in chat, `lessons.md` §12).
> **v1.2:** un messaggio fallito può avere `error.code` `llm_credit_exhausted` (`users.md` §3); lo snapshot `mission_proposal` può avere `starting_point` (`mission.md` §8).
> **v1.1:** l'invio e il retry di un messaggio senza chiave LLM rispondono `409 llm_key_missing` senza creare nulla; un messaggio fallito può avere `error.code` `llm_key_rejected` o `llm_key_missing` (`users.md` §3). Messaggi ed eventi sono visibili solo al proprietario dell'argomento.
> Valgono `api-conventions.md` (prefisso `/api/v1`, errori, paginazione, date, id, §10 eventi SSE) e `folders-topics.md`. I path sotto omettono il prefisso.

## 1. Risorsa `ChatMessage`

```json
{
  "id": "01933b4e-...",
  "topic_id": "01933b4e-...",
  "session_id": "01933b4e-...",
  "role": "assistant",
  "status": "complete",
  "parts": [
    { "type": "text", "text": "Ciao! Perché vuoi imparare Rust?" }
  ],
  "error": null,
  "created_at": "2026-11-08T14:36:01.129Z",
  "last_event_id": 1762612561129042,
  "updated_at": "2026-11-08T14:36:04.877Z"
}
```

| Campo | Tipo | Note |
|---|---|---|
| `session_id` | string \| `null` | (v1.4) The `TutorSession` (§6) the message belongs to. `null` only for messages created before v1.4; every new message belongs to a session. |
| `role` | enum | `user` · `assistant`. (I messaggi di sistema e i tool call interni non sono esposti.) |
| `status` | enum | `streaming` (risposta in generazione) · `complete` · `failed`. I messaggi `user` sono sempre `complete` |
| `parts` | array | Contenuto ordinato. In v1 c'è solo `{"type": "text", "text": ...}`; si aggiungono parti native (es. `mission_proposal`; dalla v1.3 `lesson_request`, `lessons.md` §12; dalla v1.2 il suo snapshot della mission può avere `starting_point`, assente nei messaggi più vecchi: `mission.md` §8). L'app **ignora le parti di tipo sconosciuto** (le salta, non crasha). Un messaggio `streaming` contiene il testo accumulato fino a quel momento |
| `error` | object \| null | Solo con `status: failed`: `{ "code", "message" }` come in `api-conventions.md` §7 (senza `request_id`, `details`). Codici tipici: `upstream_failed`, `rate_limited`, `internal`, `llm_key_rejected`, `llm_key_missing`, `llm_credit_exhausted` (dalla v1.2) |
| `error.message` | string | Il testo di `message` è nella lingua dell'argomento della chat (ADR 0019). |
| `last_event_id` | int \| null | Id dell'ultimo evento SSE il cui contenuto è già riflesso in questo messaggio (per uno `streaming`: l'ultimo `message_delta` incluso in `parts`, oppure il `message_created` se `parts` è vuoto). `null` solo per messaggi creati prima di questo campo. Serve al client per non applicare due volte lo stesso delta (§4) |

## 2. Endpoint

| Metodo | Path | Successo | Errori specifici |
|---|---|---|---|
| GET | `/topics/{id}/messages` | `200` lista paginata di `ChatMessage` | `400`, `404` (Topic) |
| POST | `/topics/{id}/messages` | `202` `SendMessageResponse` | `400 invalid_id`, `404`, `409 conflict`, `422` |
| POST | `/topics/{id}/messages/{message_id}/retry` | `202` `ChatMessage` (l'assistant rimesso in `streaming`) | `400 invalid_id`, `404`, `409 conflict` |
| GET | `/topics/{id}/events` | `200` `text/event-stream` (§4) | `400 invalid_id`, `404` |

### Lista dei messaggi

- Ordine: **dal più recente al più vecchio** (`created_at` decrescente, poi `id` decrescente). La prima pagina contiene gli ultimi messaggi; `next_cursor` porta ai più vecchi (scroll verso l'alto). L'app li mostra invertiti (più vecchio in alto).
- Paginazione a cursore standard (default 50, max 200).
- Header di risposta **`X-Last-Event-Id`**: l'ultimo id di evento emesso per il Topic, letto **prima** di interrogare i messaggi (quindi tutto ciò che è successo fino a quell'id è riflesso nella risposta, salvo i delta dei messaggi `streaming`, coperti da `last_event_id`). Se il Topic non ha ancora eventi in questo run vale la **base del run** (vedi §4): non è mai `0`.

### Invio di un messaggio

```json
POST /topics/{id}/messages
{ "text": "Voglio imparare Rust per lavoro" }
```

- `text`: trim; 1-8000 caratteri (code point). Errori `422` con `details` come in `folders-topics.md` §3: `{field: "text", issue: "empty" | "too_long"}`.
- `lesson_id` (facoltativo): la chat è stata aperta da una lezione (`lessons.md` §7).
- Il backend salva subito il messaggio `user`, crea il messaggio `assistant` in stato `streaming` (con `parts: []`) e avvia la generazione **in background**: la generazione continua anche se l'app si disconnette.
- Risposta `202`:

```json
{
  "user_message": { "...": "ChatMessage, role user, status complete" },
  "assistant_message": { "...": "ChatMessage, role assistant, status streaming, parts []" }
}
```

- **Un solo turno alla volta per Topic**: se c'è già un messaggio `assistant` in `streaming` → `409 conflict`.
- I due casi di `409 conflict` della chat (turno già in corso; messaggio non riprovabile) hanno lo stesso `code`; l'app li distingue dall'endpoint chiamato.
- Primo messaggio in un Topic `new` → il Topic passa a `interviewing` (evento `topic_updated`, `docs/mvp.md` §5). Nessun'altra transizione di stato.

### Riprova

- Si può ritentare solo un messaggio `assistant` in stato `failed` **ed è l'ultimo del Topic**; altrimenti `409 conflict`. Il backend azzera `parts` ed `error`, lo rimette in `streaming` e rigenera la risposta allo stesso contesto (il messaggio mantiene lo stesso `id`) ed emette `message_created` con quel messaggio: **il client applica `message_created` come upsert per `id`** (sostituisce un messaggio esistente con lo stesso id).
- Se il backend si riavvia durante uno streaming, all'avvio i messaggi rimasti `streaming` diventano `failed` con `code: "internal"` (si possono ritentare).

## 3. Eventi della chat

Tutti gli eventi seguono `api-conventions.md` §10 (`id` crescente per Topic, `event` = `data.type`, `data` = `{type, topic_id, at, payload}`).

| `type` | `payload` | Quando |
|---|---|---|
| `message_created` | `{ "message": ChatMessage }` | Creato un messaggio (sia `user` sia `assistant` in `streaming`). Utile se lo stesso Topic è aperto altrove |
| `message_delta` | `{ "message_id": "...", "part_index": 0, "text": "Perché " }` | Frammento di testo da **appendere** alla parte `part_index` (di tipo `text`) del messaggio. Se la parte non esiste ancora la si crea |
| `message_completed` | `{ "message": ChatMessage }` | Generazione finita: il messaggio completo e definitivo (`status: complete`). L'app **sostituisce** il contenuto accumulato con questo |
| `message_failed` | `{ "message": ChatMessage }` | Generazione fallita (`status: failed`, `error` valorizzato). Il testo parziale resta in `parts` |
| `topic_updated` | `{ "topic": Topic }` | Il Topic è cambiato (es. stato `new` → `interviewing`). Stessa forma di `folders-topics.md` |
| `session_updated` | `{ "session": TutorSession }` | (v1.4) The `TutorSession` (§6) changed. Same envelope as `job_updated` (`jobs.md` §4) |
| `resync_required` | `{}` | `Last-Event-ID` fuori dalla finestra di buffer: l'app ricarica messaggi e Topic via REST. L'evento ha come `id` l'ultimo id emesso per il Topic: il client lo adotta come posizione corrente |
| `topic_updated` (da `PATCH /topics/{id}`) | `{ "topic": Topic }` | Emesso anche quando il Topic viene rinominato o spostato (solo se qualcosa cambia) |

Regole:
- Ordine garantito per Topic: `message_created` → zero o più `message_delta` → `message_completed` o `message_failed`.
- I `message_delta` di un messaggio arrivano nell'ordine di generazione; il client li applica in ordine di `id` dell'evento.
- Dopo `message_completed`/`message_failed` non arrivano altri delta per quel messaggio.
- L'app ignora eventi di tipo sconosciuto.

## 4. Stream SSE

`GET /topics/{id}/events` con `Accept: text/event-stream`, header `Authorization` come ogni API.

- **Apertura** (procedura del client): (1) `GET /topics/{id}/messages` → messaggi + `X-Last-Event-Id` = P; (2) posizione di partenza = il minimo tra P e i `last_event_id` dei messaggi `streaming` presenti; (3) apre lo stream con `Last-Event-ID` = quella posizione, così il backend rimanda dal buffer tutto ciò che il REST potrebbe non riflettere. Gli eventi rimandati sono idempotenti: `message_created` è un upsert, `message_completed`/`message_failed` sostituiscono, e **un `message_delta` si applica solo se il suo id è maggiore dell'ultimo evento già riflesso in quel messaggio** (`last_event_id` dal REST, poi aggiornato dal client a ogni delta applicato). Se la posizione è fuori finestra arriva `resync_required` e si ripete da (1).
- Alla connessione **senza** `Last-Event-ID` il backend invia solo eventi futuri (uso non previsto dall'app, utile per strumenti e test).
- Alla riconnessione **con** `Last-Event-ID: <n>`: il backend rimanda gli eventi con id > n ancora in buffer (finestra minima: ultimi 500 eventi **o** 10 minuti, per Topic), poi prosegue con quelli nuovi. Se n è fuori finestra (o il backend è stato riavviato e il buffer è vuoto), invia per primo `resync_required`.
- Gli `id` degli eventi sono interi (64 bit, < 2^53) crescenti **per Topic e monotoni anche tra riavvii del backend**: a ogni avvio la numerazione riparte da una base derivata dall'istante di avvio (millisecondi Unix × 1000), sempre maggiore di qualunque id del run precedente. Un `Last-Event-ID` minore del primo id ancora in buffer, maggiore dell'ultimo emesso, non numerico o comunque non riconosciuto → `resync_required`. Un header vuoto equivale ad assente. Un `Last-Event-ID` **uguale** all'ultimo id emesso (o alla base del run, se il Topic non ha ancora eventi) è valido: nessun replay e nessun `resync_required`.
- Heartbeat: commento `: ping` ogni 15 s.
- Nessun timeout lato backend sullo stream (escluso dal timeout REST di 30 s). Il client si riconnette con backoff (1 s, 2 s, 5 s, poi ogni 10 s) finché la schermata del Topic è visibile; chiude lo stream quando non lo è.
- Più client possono essere connessi allo stesso Topic.

## 5. Contesto inviato al modello (informativo)

Non fa parte del contratto HTTP, ma fissa l'intento: il Tutor riceve dal Context Assembler il prompt di sistema del ruolo, i dati del Topic (titolo, stato) e la cronologia della chat (troncata ai messaggi più recenti entro un budget di token). I messaggi `failed` e l'assistant in `streaming` non entrano nella cronologia inviata al modello (dettagli in `backend/prompts/llm-port.md` §10, decisioni in `docs/adr/0004-llm-provider-port.md`).

Il testo del Tutor usa il sottoinsieme di markdown definito in `docs/design/screens/chat.md` (paragrafi, grassetto, corsivo, codice inline e a blocchi, elenchi fino a 2 livelli, link `https`); il backend lo inoltra così com'è, l'app lo rende. Il testo dell'utente è letterale.

## 6. Tutor sessions, modes and tools (v1.4)

> Normative home of the Tutor modes and of the tools `tutor-tools-v5`. The source for `backend` and `prompts/tutor/tools.json`. Socratic mode: ADR 0022. Paths omit the `/api/v1` prefix.

### 6.1 `TutorSession`

| Field | Values |
|---|---|
| `id`, `topic_id`, `created_at`, `finished_at` | |
| `mode` | `interview` \| `free` \| `diagnostic` \| `assessment` \| `surprise` |
| `assessment_kind` | `branch` \| `final` \| `null` |
| `branch_key` | key \| `null` |
| `opened_from` | `topic` \| `ask_agent` \| `talk_to_tutor` \| `next_step` |
| `status` | `preparing` \| `active` \| `finished` \| `abandoned` |
| `result` | `null` \| `{passed: bool\|null, level_changes: [{skill_key, from, to}], pending_count: int}` |

- One chat per Topic is kept, with one turn at a time. `ChatMessage` gets `session_id` (§1). At most one session with `status` `active` or `preparing` per Topic. A `preparing` session is waiting for its `assessment_preparation` job (`jobs.md` §1): it becomes `active` when the job succeeds; if the job fails it is retried like any job (`jobs.md` §3) and the session stays `preparing`. A `preparing` session can be abandoned with `abandon`, like an active one.

Endpoints:
- `POST /topics/{id}/tutor-sessions`, body `{"opened_from"}`. If an open exam session exists (`diagnostic`, `assessment`, or a surprise session started for a `recheck` next step (`skills.md` §9)), it answers `200` with that session, to resume it. Otherwise it creates the session and answers `201`, with the mode chosen by the backend:
  - `interview` if the Topic has no mission;
  - `surprise` if `opened_from = topic`, the Topic is socratic, `Topic.last_chat_surprise_at` (internal) is empty or older than 48 hours, and a candidate exists. After its single question the session continues in `free`;
  - `free` in the other cases, always with `ask_agent` and `talk_to_tutor`.
- `GET /topics/{id}/tutor-sessions/current` → `200 TutorSession` \| `404`.
- `POST /topics/{id}/tutor-sessions/{session_id}/abandon` → `200 TutorSession`.
- Sessions `diagnostic` and `assessment`, and surprise sessions for a `recheck` next step, are created only by `POST /topics/{id}/next-step/start` (`skills.md` §10), which answers `409 session_active` if one already exists (`skills.md` §11).

End of a session:
- `finished` when `next_question` answers `done: true`. `abandoned` after 24 hours without messages, or with `abandon`.
- Abandoning does not cancel the evidence already recorded.
- An abandoned diagnosis does not apply the placement: the next step stays the same.
- An abandoned assessment is not passed, but does not start the cooldown if it had no wrong answers.

### 6.2 Slots (internal, not exposed)

`slot_id`, `session_id`, `kind` (`diagnostic` \| `branch` \| `final_skill` \| `integrated` \| `surprise`), `skill_key` (`null` for `integrated`), `difficulty`, `probe`, `prepared_text`, `rubric` (kinds other than `integrated`), `rubric_points` (kind `integrated` only: 2–6 strings, each 1–200 characters, backend-only, passed to the Grader; `sdui.md` §11.4, `lessons.md` §6.4), `question_text`, `status` (`open` \| `pending` \| `graded` \| `void`), `verdict`.

### 6.3 Tools `tutor-tools-v5`

- `next_question {}` → `{slot_id, kind, skill: {key, name, description} | null, difficulty, probe, prepared_text, remaining, done, summary}`.
  - `difficulty` is non-null only for `diagnostic`; `prepared_text` only for `integrated`; `summary` only with `done: true`.
  - Idempotent while the slot is `open`.
- `grade_answer {slot_id, question_text}` (`question_text` 1–1200) → `{verdict: correct|partial|incorrect|pending, reveal, follow_up_allowed, feedback}`.
  - The answer is the person's last message; the attempt is a side effect.
  - `reveal = false` in `diagnostic`; `true` in `assessment` and `surprise`. `follow_up_allowed` is always `false`. `feedback` is `null` if `reveal = false`.
- `request_lesson`: schema unchanged (`mission.md` §6).

Refusal codes (normative here; their text is in `prompts/tutor/tool_results.json`): `not_allowed_in_mode`, `not_next_step`, `skills_not_confirmed`, `slot_not_open`, `one_per_turn`.

- At most one `next_question` and one `grade_answer` per turn. The existing rule stays: `request_lesson` and the mission tools are never in the same turn (`mission.md` §6, `lessons.md` §12).

### 6.4 Modes and allowed tools

- `interview` → the tools of `mission.md` §6 (`save_mission_draft`, `propose_mission_change`, `request_lesson`, `save_preference`), subject to the rules there.
- `free` → `request_lesson`, `save_preference`, `propose_mission_change`.
- `diagnostic` / `assessment` / `surprise` → `next_question`, `grade_answer`, `save_preference`.

### 6.5 Pending answers

- A `grade_answer` taking more than 20 seconds leaves the slot `pending`, and the Tutor continues.
- The backend retries at each following `next_question` and `grade_answer`; at the end of the session it queues `tutor_grading` (`jobs.md` §1).
- Diagnosis: if the medium-difficulty question (difficulty = medium) is `pending`, `next_question` moves to another skill and returns to it once graded. If it is still `pending` at the end of the branch, the skill is placed on the medium-difficulty question alone, once it is graded (correct → 2, wrong → 0), and `summary` reports it as under evaluation.
- Assessment: `result.passed` stays `null` while `pending_count > 0`.
- If `tutor_grading` fails after its retries, the slot becomes `void` (no evidence). An assessment with a `void` slot is not passed and does not start the cooldown.

### 6.6 Tutor errors

- A failed turn uses `message_failed` and `retry` as today (§3, §2 "Riprova"). The session stays `active` and is resumed by reopening the chat.
