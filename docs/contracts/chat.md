# Contratto: Chat con il Tutor ed eventi SSE

> Contratto condiviso tra backend e app. Proprietario: tech lead. Versione: **v1.15** (2026-12-12), v1.14 (2026-12-11), v1.13 (2026-12-08), v1.12 (2026-12-06), v1.11 (2026-12-06), v1.10 (2026-12-06), v1.9 (2026-12-06), v1.8.1 (2026-12-06), v1.8 (2026-12-06), v1.7 (2026-12-06), v1.6 (2026-12-05), v1.5 (2026-11-29), v1.4 (2026-11-29), v1.3 (2026-11-18).
> **v1.15:** the opening turn of a recheck session: an `assistant` message with the new session's `session_id` and no `user` message before it, created with the session by `POST /topics/{id}/next-step/start` (`skills.md` §10, `201` only, never on `200`), generated and announced as a reply (§3); a failed opening message is retried like any failed last message, with the same id (§2); if the person writes instead, the Tutor still asks the recheck question first; retrying it when its session is no longer open (e.g. abandoned) answers `409 conflict` and writes nothing. Decided for #99.
> **v1.14:** `POST /topics/{id}/next-step/start` resumes the same-step exam session (`skills.md` §10, check 7) and answers `200`, instead of refusing it with `409 session_active`; any other open exam session still refuses. Decided for #97: a second press on the recheck card was refused with `session_active` by the session the first press had opened (§6.1).
> **v1.13:** a `preparing` final-assessment session abandoned while its `assessment_preparation` job is still active hands that job to the next final assessment start, which adopts it (no new job, the job activates the new session); `last_message_at` is set at activation, so the idle abandon counts from activation (decided for #55, §6.1).
> **v1.12:** `TutorSession` gets `preparation_job_id`, the id of the session's `assessment_preparation` job, kept for the life of the session (§6.1); sending a chat message, or retrying a failed assistant message, while the Topic's open Tutor session is `preparing` answers `409 session_preparing` with no turn run and nothing changed (§2, `api-conventions.md` §7).
> **v1.11:** `result.passed` of a chat assessment is `false` as soon as any slot is failed, even while other slots are `pending`; it stays `null` only while no slot is failed and `pending_count > 0` (decided for #40 (v1.11), §6.1, §6.3, §6.5).
> **v1.10:** summary of `next_question` with `done: true` for assessment sessions (branch and final): `graded`, `pending`, `passed`, `skills_to_review` (decided for #40, §6.3).
> **v1.9:** chat assessments: lazy slot creation along the plan, `open`/`pending` slot statuses, `remaining` and the finish rule, unanswered slot failed without evidence, `pending` `integrated` regraded from `rubric_points`; the v1.8.1 pending/passed wording is reverted (decided for #40, §6.1, §6.2, §6.3, §6.5).
> **v1.8.1:** finish of a chat assessment: a slot still `pending` (unanswered) is recorded as failed, `result.passed` is `false` if any slot is failed, and `pending_count` counts only answered slots waiting for the Grader (§6.1, §6.2, §6.5).
> **v1.8:** chat assessments (`branch`, `final_skill`, `integrated` slots, `assessment_preparation`) wired as decided for #40: slot shapes and `prepared_text`/`rubric_points` (§6.2), Grader modes (§6.3), preparation and the 24-hour abandon of a `preparing` session (§6.1), result and cooldown (§6.1), `pending_count` (§6.5); the "known gap (issue #40)" notes are removed.
> **v1.7:** end of a `recheck` surprise session when its slot is settled, with `pending_count` and the later `session_updated` (§6.1); repeated `grade_answer` returns the stored verdict and feedback, with no new evidence (§6.3); `summary` of `next_question` with `done: true` for surprise sessions (§6.3); internal slot fields and the claim rule (§6.2); `probe` wire names in `next_question` (§6.3); explicit empty result (§6.1); diagnostic `summary` of `next_question` with `done: true` (§6.3); `remaining` as an upper bound and one diagnostic slot per `next_question` call (§6.3); `reveal` false and `feedback` null on `grade_answer`, also on a replay (§6.3); result updated after the session is finished when a pending slot is graded (§6.1); retries of pending slots: `grade_answer` grades the turn's own answer first, then the older pending slots with the time left of the same 20-second budget, and `next_question` retries pending slots first, and `tutor_grading` is queued at session close with the attempt, void, budget and evidence rules, and the void of an answer longer than the chat message limit (§6.5); chat slot evidence (surprise and diagnostic) dated by the `created_at` of the learner's answer message, also when graded late (§6.2, `skills.md` §6); `request_lesson` refusals in socratic mode use the request_lesson-specific texts of `tool_results.json`, while the exam tools keep the common ones (§6.3). Known gap (issue #40): the slots of a finished session that is neither a `recheck` surprise nor `diagnostic` (assessment) do not get their `pending_count` updated yet. Known gap: if the turn in which `next_question` answered `done: true` for a diagnostic session fails and the person retries it, the session is already finished, so the retried turn runs without a session and the Tutor does not see the summary again; the stored placement and result are correct (§6.5).
> **v1.6:** surprise mode in chat by the 48-hour rule of `skills.md` §7.7, with no stored field (§6.1); `diagnostic` and `surprise` slots in chat graded in `strict` mode with a rubric composed by the backend (§6.2); Tutor tool rules and `request_lesson` in socratic mode (§6.3); branch and final assessments in chat moved to issue #40 (§6); `session_id` null rule (§1); `interview` on a confirmed mission, `branch_key` of sessions, `opened_from = next_step` refused, finishing of the other open session, abandon rules and lazy idle abandon (§6.1).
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
| `session_id` | string \| `null` | (v1.4) The `TutorSession` (§6) the message belongs to. `null` when the message was sent while the Topic had no open Tutor session (messages before v1.4, or an app that does not open sessions); otherwise the id of the Topic's open session at that turn. (v1.15) The opening message of a recheck session (§2, `skills.md` §10) carries the new session's id and has no `user` message before it. |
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
| POST | `/topics/{id}/messages` | `202` `SendMessageResponse` | `400 invalid_id`, `404`, `409 conflict`, `409 session_preparing`, `422` |
| POST | `/topics/{id}/messages/{message_id}/retry` | `202` `ChatMessage` (l'assistant rimesso in `streaming`) | `400 invalid_id`, `404`, `409 conflict`, `409 session_preparing` |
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
- (v1.12) Sending a message, or retrying a failed assistant message through the retry endpoint, while the Topic's open Tutor session is `preparing` (§6.1) → `409 session_preparing`. No turn runs and nothing changes: neither the user message nor any reply is stored, and the failed message stays as it is.
- I due casi di `409 conflict` della chat (turno già in corso; messaggio non riprovabile) hanno lo stesso `code`; l'app li distingue dall'endpoint chiamato.
- Primo messaggio in un Topic `new` → il Topic passa a `interviewing` (evento `topic_updated`, `docs/mvp.md` §5). Nessun'altra transizione di stato.

### Riprova

- Si può ritentare solo un messaggio `assistant` in stato `failed` **ed è l'ultimo del Topic**; altrimenti `409 conflict`. Il backend azzera `parts` ed `error`, lo rimette in `streaming` e rigenera la risposta allo stesso contesto (il messaggio mantiene lo stesso `id`) ed emette `message_created` con quel messaggio: **il client applica `message_created` come upsert per `id`** (sostituisce un messaggio esistente con lo stesso id).
- (v1.15) Il messaggio di apertura di una sessione di recheck è un `assistant` senza `user` prima: si riprova come ogni messaggio `failed` ultimo del Topic, con lo stesso `id`. Se la persona scrive invece di riprovarlo, il Tutor chiede comunque per prima la domanda di ripasso. Il retry di questo messaggio quando la sessione Tutor non è più aperta (per esempio abbandonata) risponde `409 conflict` (il caso «messaggio non riprovabile») e non scrive nulla.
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
- (v1.15) Il messaggio di apertura di un recheck (`skills.md` §10) segue lo stesso ordine di eventi, senza un `message_created` di messaggio `user` prima.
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

Il testo del Tutor usa il sottoinsieme di markdown definito in `docs/design/screens/chat.md` (paragrafi, grassetto, corsivo, codice inline e a blocchi, elenchi fino a 2 livelli, link `https`); il backend lo inoltra così com'è, l'app lo rende. Il testo dell'utente è letterale. (v1.15) Per il messaggio di apertura di un recheck il modello riceve prima un turno utente sintetico («kickoff»), mai salvato né mostrato, il cui testo sta in `backend/prompts/tutor/opening.md`.

## 6. Tutor sessions, modes and tools (v1.4)

> Normative home of the Tutor modes and of the tools `tutor-tools-v7`. The source for `backend` and `prompts/tutor/tools.json`. Socratic mode: ADR 0022. Paths omit the `/api/v1` prefix.

Branch and final assessments in chat (`assessment_preparation`, slots `branch`/`final_skill`/`integrated`) are wired (decided for #40): slots in §6.2, grading in §6.3, preparation and result in §6.1, pending slots in §6.5.

### 6.1 `TutorSession`

| Field | Values |
|---|---|
| `id`, `topic_id`, `created_at`, `finished_at` | |
| `preparation_job_id` | string \| `null` (v1.12) id of the `assessment_preparation` job (`jobs.md` §1–3) of the session. Set when the session is created in `preparing` (final assessment) and kept for the life of the session, including after it becomes `active` or closes; it may be the id of a job adopted from an abandoned `preparing` session (decided for #55, below); `null` for sessions that never had a preparation job, and also when the session was abandoned at creation because its preparation job could not be queued. |
| `mode` | `interview` \| `free` \| `diagnostic` \| `assessment` \| `surprise` |
| `assessment_kind` | `branch` \| `final` \| `null` |
| `branch_key` | key \| `null` |
| `opened_from` | `topic` \| `ask_agent` \| `talk_to_tutor` \| `next_step` |
| `status` | `preparing` \| `active` \| `finished` \| `abandoned` |
| `result` | `null` \| `{passed: bool\|null, level_changes: [{skill_key, from, to}], pending_count: int}` |

- One chat per Topic is kept, with one turn at a time. `ChatMessage` gets `session_id` (§1). At most one session with `status` `active` or `preparing` per Topic. A `preparing` session is waiting for its `assessment_preparation` job (`jobs.md` §1): it becomes `active` when the job succeeds; if the job fails the session stays `preparing` and the job is retried through the retry endpoint (`jobs.md` §3), with no automatic retry (decided for #40). A `preparing` session can be abandoned with `abandon`, like an active one. (decided for #55) Abandoning a `preparing` session does not cancel its `assessment_preparation` job. A new final assessment start while that job is still active (queued or running) adopts it: the new session's `preparation_job_id` is that job's id, no new job is queued, and the job activates the new session when it succeeds. If the Topic has no active preparation job, a new one is queued as before. Rare race: a job that had already found no waiting session may still end succeeded after the adoption; the session then stays `preparing` until it is abandoned or the 24-hour idle abandon closes it. A `preparing` session with no activity is abandoned after 24 hours counted from its creation, with the lazy rule of the idle abandon below (decided for #40).
- (v1.12) `preparation_job_id` never changes: a retry of that job keeps the same id (the POST retry reuses the job). It is returned wherever a `TutorSession` is returned: the tutor-sessions endpoints, `next-step/start`, and the `session_updated` event (§3). The app uses it to retry the job without scanning `GET /jobs`.
- `branch_key`: a `diagnostic` session carries the `branch_key` of the branch being diagnosed; a surprise session for a `recheck` carries no `branch_key`.
- (decided for #55) When a `preparing` session becomes `active`, its `last_message_at` is set to the activation time, so the 24-hour idle abandon counts from activation: a session activated late is not idle at once.

Endpoints:
- `POST /topics/{id}/tutor-sessions`, body `{"opened_from"}`. If an open exam session exists (`diagnostic`, `assessment`, or a surprise session started for a `recheck` next step (`skills.md` §9)), it answers `200` with that session, to resume it. `POST /topics/{id}/next-step/start` resumes the same-step exam session the same way (`skills.md` §10). Otherwise it creates the session and answers `201`, with the mode chosen by the backend:
  - `interview` if the Topic has no **confirmed** mission;
  - `surprise` if `opened_from = topic`, the Topic is socratic, no `surprise_check` evidence with `session_kind = chat` in the last 48 hours (`skills.md` §7.7), derived from the evidence with no stored field, and a candidate exists. After its slot is settled (End of a session, below) the session continues in `free` and stays `active`;
  - `free` in the other cases, always with `ask_agent` and `talk_to_tutor`.
- `GET /topics/{id}/tutor-sessions/current` → `200 TutorSession` \| `404`.
- `POST /topics/{id}/tutor-sessions/{session_id}/abandon` → `200 TutorSession`. A session already `finished` or `abandoned` → `409 conflict`; a session id of another Topic or user → `404`. `finished_at` is also set when a session is abandoned (the abandon time).
- `POST /topics/{id}/tutor-sessions` with `opened_from = next_step` → `422 validation_failed` (only `next-step/start` opens those sessions).
- Creating a new session finishes the Topic's other open non-exam session (`interview`, `free`, and `surprise` not for a `recheck`) with the empty result `{passed: null, level_changes: [], pending_count: 0}`; its unanswered open slot becomes `void`; its `pending` slots stay `pending` and are graded by `tutor_grading` as at the end of any session.
- Sessions `diagnostic` and `assessment`, and surprise sessions for a `recheck` next step, are created only by `POST /topics/{id}/next-step/start` (`skills.md` §10), which answers `409 session_active` if another open exam session exists (`skills.md` §11). If the same step's exam session is already open, the start resumes it with `200` instead (`skills.md` §10, check 7).

End of a session:
- `finished` when `next_question` answers `done: true`. A surprise session started for a `recheck` next step finishes when `grade_answer` settles its slot (graded or pending): the Tutor does not call `next_question` after a surprise answer. If the slot is `pending`, `result.pending_count` is `1` and the result is updated (`level_changes`, `pending_count`) when the slot is graded later, with `session_updated`. A diagnostic session finished with a `pending` slot has its result's `level_changes` and `pending_count` updated the same way when that slot is graded later. A plain surprise session continues in `free` after its slot is settled and stays `active`. `abandoned` after 24 hours without messages, or with `abandon`. (decided for #40, v1.9) An assessment session (`mode` `assessment`) finishes when its plan has no slot left and no slot is `open`: `next_question` answers `done: true` (§6.2, §6.3), and then its result is computed (§6.1, below). The 24-hour idle abandon is applied lazily, when the Topic's session is read, opened, or a message is sent: there is no background sweep.
- Abandoning does not cancel the evidence already recorded.
- An abandoned diagnosis does not apply the placement: the next step stays the same.
- An abandoned assessment is not passed, but does not start the cooldown if it had no wrong answers.
- (v1.15) A recheck session whose opening message cannot be stored is abandoned with no recheck outcome, as `skills.md` §10 says.
- (decided for #40, v1.9) Result of a chat assessment (`mode` `assessment`, `assessment_kind` `branch` or `final`): as the assessment lessons (`skills.md` §7.8, `lessons.md` v1.14). When the session finishes, every slot still `open` (asked, left unanswered by the learner) is recorded as failed: it is not graded, it is not counted in `pending_count`, its skill goes into `failed_skill_keys` (`skills.md` §7.8), and it creates no `fail` evidence row. Only the first graded attempt of each slot counts. `result.passed = false` if any slot is failed (unanswered at the end, or graded other than `correct`; for `integrated`, also with a rubric point missing). (decided for #40 (v1.11)) `passed` stays `null` only while no slot is failed and `pending_count > 0`; a failed slot makes it `false` even while other slots are `pending`. Otherwise `passed` is `true` once every slot is graded `correct` (for `integrated`, also with all rubric points met). `pending_count` counts the slots in `pending` (answered, waiting for the Grader); a `pending` slot is not failed by the finish, so a Grader outage or a slow grade does not fail the learner. The result shape stays `{passed, level_changes, pending_count}`. A failed assessment starts the cooldown of `skills.md` §7.8 from `finished_at`.

### 6.2 Slots (internal, not exposed)

`slot_id`, `session_id`, `kind` (`diagnostic` \| `branch` \| `final_skill` \| `integrated` \| `surprise`), `skill_key` (`null` for `integrated`), `difficulty`, `probe`, `prepared_text`, `rubric` (kinds other than `integrated`), `rubric_points` (kind `integrated` only: 2–6 strings, each 1–200 characters, backend-only, passed to the Grader; `sdui.md` §11.4, `lessons.md` §6.4), `question_text`, `status`, `verdict`.

`status` values (decided for #40, v1.9): `open` = asked, not yet answered; `pending` = answered, waiting for the Grader (a Grader outage or a slow grade does not fail the learner); `graded`; `void`.

For kinds `diagnostic` and `surprise` in chat, the `rubric` is composed by the backend from the skill's `description` and from what the slot's `probe` checks (no LLM call to prepare it); the Grader grades them in its `strict` mode with the `question_text` sent by the Tutor. (decided for #40) Kinds `branch` and `final_skill` in chat are served with the same question/answer shape as the assessment lesson of the same kind (`lessons.md` §2.1, §5.1, §6.4); their `prepared_text` is `null`, they carry a `rubric` as the kinds other than `integrated` (strict grading needs it), and `skill_key` is set. Kind `integrated` takes `prepared_text` from the job `assessment_preparation` (`jobs.md` §2) and `rubric_points` (2–6 strings, 1–200 characters, backend-only, `lessons.md` §6.4); its `skill_key` is `null`. (decided for #40, v1.9) On success of the job the integrated problem text and its `rubric_points` are stored by the job until the `integrated` slot's turn; the slot is created on its turn with them, and the session goes `preparing` → `active` (§6.1).

Slot plan of an assessment session (decided for #40, v1.9). The plan is computed from the Topic's skills at session start; slots are created lazily, one per `next_question` call, in plan order (no slot exists before its call):
- `branch_assessment`: one `branch` slot per `active` skill of the branch, in skill `position` order.
- `final_assessment`: one `final_skill` slot per branch with `active` skills, on that branch's weakest skill (`skills.md` §4, `weakest_skill_key`), in branch order; then the `integrated` slot last (`sdui.md` §11.4).
- `branch_assessment` needs no preparation job; `final_assessment` opens its session in `preparing` until the `assessment_preparation` job succeeds (§6.1).

Internal slot fields also: `position`; `asked_at` (first hand-out by `next_question`; an answer counts only if written after it); `answer_message_id`; `feedback` (stored with the verdict); `retry_count`; `graded_at`. A slot is claimed by the first grading that stores its verdict; only that grading writes the evidence (`skills.md` §6). For chat slots of kinds `surprise` and `diagnostic`, the evidence is dated by the `created_at` of the learner's answer message (`answer_message_id`, written by the server), not by the grading time, also when the slot is graded late. At the finish of an assessment session, a slot still `open` (unanswered) is recorded as failed in the result (§6.1); it is not graded.

### 6.3 Tools `tutor-tools-v7`

- `next_question {}` → `{slot_id, kind, skill: {key, name, description} | null, difficulty, probe, prepared_text, remaining, done, summary}`.
  - `difficulty` is non-null only for `diagnostic`; `prepared_text` only for `integrated`; `summary` only with `done: true`.
  - `probe` takes the wire names `standard` | `edge_case` | `teach_back`.
  - With `done: true`, `slot_id` is `null`. `summary` for a surprise session is `{"graded": int, "pending": int}`; the `summary` of a diagnostic session is `{"levels": {skill_key: int}, "under_evaluation": [skill_key]}`: `levels` are the stored levels after placement; `under_evaluation` lists the skills whose slots are still `pending`.
  - (decided for #40, v1.10) The `summary` of an `assessment` session (branch or final) is `{"graded": int, "pending": int, "passed": bool | null, "skills_to_review": [skill_key]}`. `graded` and `pending` as above. `passed` is the session result of §6.1 (decided for #40 (v1.11)): `false` as soon as any slot is failed, even while others are `pending`; `null` only while no slot is failed and `pending_count > 0`; otherwise `true`. `skills_to_review` lists the skill keys whose slot failed (wrong answer or unanswered), in plan order (§6.2); it is empty when `passed` is `true`.
  - Idempotent while the slot is `open`.
- `remaining` is the number of questions after the open one: an upper bound (a skill's follow-up question always counts). (decided for #40, v1.9) For `assessment` sessions it is the number of planned slots after the open one (§6.2 plan).
- Diagnostic slots are created one per `next_question` call; (decided for #40, v1.9) assessment slots too, along the plan of §6.2.
- `grade_answer {slot_id, question_text}` (`question_text` 1–1200) → `{verdict: correct|partial|incorrect|pending, reveal, follow_up_allowed, feedback}`.
  - The answer is the person's last message; the attempt is a side effect.
  - `reveal = false` in `diagnostic`; `true` in `assessment` and `surprise`. `follow_up_allowed` is always `false`. `feedback` is `null` if `reveal = false`.
  - (decided for #40) Grader mode by slot kind: `strict` for `branch` and `final_skill`, `integrated` for `integrated`, the mapping of `lessons.md` §5.1. For these slots `reveal` is `true` and `follow_up_allowed` is `false`, as for `assessment`.
  - A repeated call for the same answer (retry of a failed turn) returns the stored `verdict` and `feedback`, without grading again and without recording new evidence. In `diagnostic`, `reveal` is `false` and `feedback` is `null` on a replay too. The Grader feedback is stored on the slot.
- `request_lesson`: schema unchanged (`mission.md` §6).

Refusal codes (normative here; their text is in `prompts/tutor/tool_results.json`): `not_allowed_in_mode`, `not_next_step`, `skills_not_confirmed`, `slot_not_open`, `one_per_turn`.

- At most one `next_question` and one `grade_answer` per turn. The existing rule stays: `request_lesson` and the mission tools are never in the same turn (`mission.md` §6, `lessons.md` §12).

**Tool rules (v1.6):**
- Every tool of `tools.json` is offered in every mode (the tool list is part of the cached prompt prefix and stays stable); the backend enforces §6.4 by answering `not_allowed_in_mode`.
- `one_per_turn` is spent only by a call that passes the mode check and the input validation; a call refused with `invalid_input_shape`/validation problems or `not_allowed_in_mode` does not spend it.
- Successful results of `next_question` and `grade_answer` are the contract JSON above; refusals and errors use the texts of `prompts/tutor/tool_results.json` (`is_error: true`).
- The pending question shown in the Tutor context is rendered once at the start of each turn; it is not refreshed between tool rounds of the same turn (the tool results already carry the new slot).
- `request_lesson` in socratic mode applies the same checks as `POST /topics/{id}/lessons` (`lessons.md` §3): `skills_not_confirmed` when the decomposition is not confirmed, `not_next_step` when the next step is not `lesson`; nothing is queued. Its refusals use the request_lesson-specific texts of `prompts/tutor/tool_results.json` (keys `request_lesson.skills_not_confirmed` and `request_lesson.not_next_step`); the internal case "no active skill" (all confirmed skills retired) also maps to `not_next_step`. The exam tools (`next_question`, `grade_answer`) keep the common texts. Standard mode unchanged.

### 6.4 Modes and allowed tools

- `interview` → the tools of `mission.md` §6 (`save_mission_draft`, `propose_mission_change`, `request_lesson`, `save_preference`), subject to the rules there.
- `free` → `request_lesson`, `save_preference`, `propose_mission_change`.
- `diagnostic` / `assessment` / `surprise` → `next_question`, `grade_answer`, `save_preference`.

### 6.5 Pending answers

- A `grade_answer` taking more than 20 seconds leaves the slot `pending`, and the Tutor continues.
- The backend retries pending slots: `grade_answer` grades the turn's own answer first, then retries the older pending slots of the session with the time left of the same 20-second budget; `next_question` retries the pending slots first. When the session closes with `pending` slots, it queues `tutor_grading` (`jobs.md` §1). (decided for #40, v1.9) A `pending` `integrated` slot is regraded in `integrated` mode from its stored `rubric_points`, like the other pending slots, and counts in `pending_count` until graded.
- Diagnosis: if the medium-difficulty question (difficulty = medium) is `pending`, `next_question` moves to another skill and returns to it once graded. If it is still `pending` at the end of the branch, the skill is placed on the medium-difficulty question alone, once it is graded (correct → 2, wrong → 0), and `summary` reports it as under evaluation.
- Assessment: the result is written when the session finishes (§6.1). `result.passed` is `false` as soon as any slot is failed, even while others are `pending` (decided for #40 (v1.11)); it stays `null` only while no slot is failed and `pending_count > 0`. `pending_count` counts the slots in `pending` (answered, waiting for the Grader); when such a slot is graded later, the result is updated and `session_updated` is emitted (§6.1).
- (decided for #40) The `pending` slots of a finished assessment session count in its `pending_count`, like those of any session (§6.1).
- Known gap: if the turn in which `next_question` answered `done: true` for a diagnostic session fails and the person retries it, the session is already finished, so the retried turn runs without a session and the Tutor does not see the summary again; the stored placement and result are correct.
- `tutor_grading` (one active job per Topic, visiting every closed session of the Topic that has work): each pending slot gets up to 3 real grading attempts per job run, 30 s apart, each with its own 90 s Grader deadline. After the third failure the slot becomes `void`, `pending_count` is recomputed and `session_updated` is emitted. A `void` diagnostic follow-up places the skill on the medium-difficulty question alone; a `void` medium-difficulty question leaves the skill unplaced (estimated).
- A slot whose answer message no longer exists is `void` at once.
- A pending slot whose answer is longer than the chat message limit (§2, `Invio di un messaggio`) becomes `void` at once.
- A missing or rejected LLM key or spent provider credit is not an attempt and does not increment `retry_count`: the slots stay `pending` and the job fails with the matching code (`jobs.md` §2), to be retried by the owner. An exhausted daily budget is checked only when the runner starts the `tutor_grading` job (`llm_budget_exceeded`, `jobs.md` §2); a job already `running` is not stopped by it.
- `tutor_grading` also restores the evidence missing for graded slots.
- An assessment with a `void` slot is not passed and does not start the cooldown.

### 6.6 Tutor errors

- A failed turn uses `message_failed` and `retry` as today (§3, §2 "Riprova"). The session stays `active` and is resumed by reopening the chat.
