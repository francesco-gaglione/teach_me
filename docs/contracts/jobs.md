# Contratto: Job (operazioni lunghe)

> Contratto condiviso tra backend e app. Proprietario: tech lead. Versione: **v1.9** (2026-12-06), v1.8 (2026-12-06), v1.7 (2026-11-30), v1.6 (2026-11-29, socratic mode), v1.5 (2026-11-22, audit C8).
> **v1.9:** `assessment_preparation` on success stores the integrated problem and its rubric on the `integrated` slot of the chat session and the session goes `preparing` → `active`, with the job's `result` `null`; on failure there is no automatic retry and the session stays `preparing` (§2; `chat.md` §6.1; decided for #40).
> **v1.8:** `tutor_grading` is per Topic and needs the owner's LLM key; it is queued when a chat session closes with `pending` slots, with up to 3 grading attempts per slot and the error codes of §2 (`chat.md` §6.5). Stranded pending slots are queued at startup and while the runner is idle (§1); an exhausted budget applies only when the runner starts the job (§2). A topic whose latest `tutor_grading` job failed with `timeout` is queued again by the periodic check: the owner cannot fix a timeout, and the slots already voided make the next run shorter; other failures wait for the owner's retry (§1).
> **v1.7:** `skill_decomposition` also starts from the `GET` of `skills` or `next-step` when the map is older than the confirmed mission (§1; `skills.md` §10).
> **v1.6:** four new job kinds for the socratic mode: `skill_decomposition`, `skill_backfill`, `assessment_preparation`, `tutor_grading` (§1, §2: kinds, progress steps). Start conditions in §1 (`skills.md` §3, §10; `chat.md` §6).
> **v1.5:** nuovo codice di errore `llm_budget_exceeded` (budget giornaliero di token LLM esaurito, `api-conventions.md` §12): un job in coda che parte a budget esaurito fallisce, non si ritenta da solo, e l'utente lo riprova dopo le 00:00 UTC (aggiornamento 2026-11-22, audit C8).
> **v1.4:** nuovo codice di errore `llm_credit_exhausted` (credito del provider LLM esaurito, `users.md` §3): il retry è ammesso senza cambiare la chiave.
> **v1.3:** ogni job appartiene al proprietario dell'argomento e usa la sua chiave LLM; nuovi codici di errore `llm_key_missing` e `llm_key_rejected` (`users.md` §3). Il job di ricerca nato dalla conferma di una mission senza chiave fallisce con `llm_key_missing` e riparte con il retry. Il retry di un job LLM senza chiave risponde `409 llm_key_missing`.
> Valgono `api-conventions.md` (che per i job rimanda qui: questo documento sostituisce l'esempio del suo §9) e `chat.md` §4 per lo stream SSE. I path omettono il prefisso `/api/v1`.

## 1. Concetti

- Un **job** è un'operazione lunga eseguita in background dal backend per un Topic: `research` (ricerca delle fonti, `resources.md`), `lesson_generation` e `lesson_completion` (`lessons.md`), `document_import` (`documents.md`).
- (v1.6) Socratic mode: `skill_decomposition` (decomposition of the skills, `skills.md` §3), `skill_backfill` (`skill_key` and estimated levels of existing records and sheets, `skills.md` §7.5, §10), `assessment_preparation` (integrated problem and rubric for the final check in chat, `chat.md` §6), `tutor_grading` (re-grading of the chat answers left `pending`, `chat.md` §6).
- (v1.6) When they start: `skill_decomposition` at the end of the `research` job and after a confirmed mission change, each time producing a new `version` (`skills.md` §3), and (v1.7) also from the `GET` of `skills` or `next-step` when the map is older than the confirmed mission (`skills.md` §10); `skill_backfill` once, at the first `GET` of `skills` or `next-step` on a Topic without decomposition (`skills.md` §10); `tutor_grading` (v1.8) when a chat session closes with `pending` slots that have a skill, one active job per Topic, visiting every closed session of the Topic that has work (`chat.md` §6.5); `assessment_preparation` starts from `POST /topics/{id}/next-step/start` when the step is the final assessment and with `via = chat` (`skills.md` §10). If a `assessment_preparation` job fails, it is retried like any job (§3), and its chat session stays `preparing` (`chat.md` §6.1).
- (v1.8) `tutor_grading` is per Topic and needs the owner's LLM key. Missing or rejected key and spent credit are not attempts on a slot: the slots stay `pending`, the job fails with `llm_key_missing`, `llm_key_rejected` or `llm_credit_exhausted`, and the owner retries it (§3). An exhausted budget is checked only when the runner starts the job: it fails with `llm_budget_exceeded` (§2); a job already `running` is not stopped by it. Steps: `grading` · `saving`.
- (v1.8) Stranded pending slots: at startup and periodically while the runner is idle, the backend looks for closed chat sessions with `pending` slots that have a skill, and queues `tutor_grading` for their Topic, unless the Topic's latest `tutor_grading` job is `failed`: that one waits for the owner's retry (§3), except a job that failed with `timeout`: the periodic check queues it again, since the owner cannot fix a timeout and the slots already voided make the next run shorter.
- Per ogni coppia (Topic, `kind`) può esserci **un solo job attivo** (`queued` o `running`). Eccezione: per `lesson_completion` la regola vale per (lezione, `kind`): esiste un solo job per lezione e lezioni diverse possono chiudersi in parallelo. Per `document_import` esiste un solo job per documento (il retry riusa quello), e resta un solo import attivo per Topic.
- Il backend esegue i job anche se l'app è chiusa. Dopo un riavvio del backend un job rimasto `running` torna `queued` e riparte; dopo 3 partenze interrotte fallisce con `interrupted`.
- Un job fallito **non** viene ritentato da solo: lo ritenta l'utente (§3). Il retry riusa lo stesso job (stesso `id`).

## 2. Risorsa `Job`

```json
{
  "id": "01933b4e-...",
  "topic_id": "01933b4e-...",
  "lesson_id": null,
  "document_id": null,
  "kind": "research",
  "status": "running",
  "progress": { "step": "searching", "message": "Ho cercato: documentazione ufficiale di axum", "done": null, "total": null },
  "error": null,
  "result": null,
  "attempt": 1,
  "created_at": "2026-11-09T14:36:01.129Z",
  "started_at": "2026-11-09T14:36:01.402Z",
  "finished_at": null
}
```

| Campo | Regole |
|---|---|
| `kind` | `research`, `lesson_generation`, `lesson_completion`, `document_import`, (v1.6) `skill_decomposition`, `skill_backfill`, `assessment_preparation`, `tutor_grading`. L'app mostra un testo generico per valori sconosciuti |
| `lesson_id` | `null`, tranne `lesson_completion`: la lezione che si chiude (`lessons.md` §6) |
| `document_id` | `null`, tranne `document_import`: il `Document` che si importa (`documents.md`), presente da quando il job è creato (v1.2) |
| `status` | `queued` \| `running` \| `succeeded` \| `failed` |
| `progress` | `null` oppure `{step, message, done, total}`. `step`: etichetta stabile scelta dal job (valori per `research` in `resources.md` §4; (v1.6) for the new kinds, in the paragraph below the table); `message`: frase facoltativa nella lingua dell'argomento del job (ADR 0019) (`null` o ≤ 80 caratteri) che descrive un fatto già avvenuto, mai una stima di tempo; `done`/`total`: interi o `null`. **Nessuna percentuale** |
| `error` | `null` oppure `{code, message}`; `message` è un testo fisso per codice, nella lingua dell'argomento del job (ADR 0019). Codici: `timeout`, `interrupted`, `upstream_failed`, `rate_limited`, `invalid_output`, `internal`, `llm_key_missing`, `llm_key_rejected`, `llm_credit_exhausted` (dalla v1.4), `llm_budget_exceeded` (dalla v1.5); per `document_import` anche quelli di `documents.md` §4. L'app mostra il `message` per codici sconosciuti |
| `result` | `null` finché non è `succeeded`; poi un oggetto che dipende dal `kind` (per `research`: `resources.md` §4; per `document_import`: `documents.md` §4) |
| `attempt` | numero di partenze del run corrente; 0 finché non parte; torna 0 con un retry |
| `started_at`, `finished_at` | `null` finché l'evento non accade; tornano `null` quando il job viene rimesso in coda |

**Progress steps of the socratic kinds (v1.6).** The `progress.step` values of the new kinds are listed here, as those of `research` are in `resources.md` §4: `skill_decomposition`: `decomposing` · `saving`; `skill_backfill`: `decomposing` · `assigning` · `estimating` · `saving`; `assessment_preparation`: `writing` · `saving`; `tutor_grading`: `grading` · `saving`. The `result` of the four kinds is `null`; their `error` uses the codes of this section (the LLM key, credit and budget codes included, as for the other LLM jobs). (v1.8) `tutor_grading` is per Topic and its `error` codes are `llm_key_missing`, `llm_key_rejected`, `llm_credit_exhausted`, `llm_budget_exceeded`.

**`assessment_preparation` (v1.9, decided for #40).** On success the integrated problem text and its `rubric_points` are stored on the `integrated` slot of the chat session that started the job (`chat.md` §6.2); the session goes `preparing` → `active`, and the job's `result` stays `null`. On failure the session stays `preparing`. The job is retried only through `POST /topics/{id}/jobs/{job_id}/retry` (§3); there is no automatic retry.

**Budget LLM giornaliero esaurito (aggiornamento 2026-11-22, audit C8).** Un job in `queued` il cui proprietario ha esaurito il budget giornaliero di token LLM (`api-conventions.md` §12, `TEACH_ME_USER_DAILY_LLM_TOKENS`) quando il job inizia a essere eseguito termina `failed` con `error.code` `llm_budget_exceeded`. Non viene ritentato da solo; l'utente può ritentarlo dopo le 00:00 UTC (§3). Un job già `running` quando il budget si esaurisce termina normalmente.

Da non confondere con il `429 llm_budget_exceeded` alla creazione (`api-conventions.md` §7 e §12): lì una richiesta o un job nuovo viene rifiutato quando il budget è già esaurito, con header `Retry-After`; qui il job era già stato accettato e fallisce al momento dell'avvio, senza header HTTP.

## 3. Endpoint

| Metodo | Path | Successo | Errori |
|---|---|---|---|
| GET | `/topics/{id}/jobs` | `200` lista paginata (`api-conventions.md` §8), dal più recente; header `X-Last-Event-Id` come in `chat.md` | `400`, `404` (Topic) |
| POST | `/topics/{id}/jobs/{job_id}/retry` | `202` il `Job` rimesso in `queued` (`attempt` 0, `error` e `result` `null`) | `400 invalid_id`, `404` (Topic o job), `409 conflict` (job non `failed`, c'è già un job attivo dello stesso `kind` per il Topic, oppure esiste un job più recente dello stesso `kind`: si ritenta solo l'ultimo; per `lesson_completion` tutto si intende per lezione, per `document_import` per documento) |

Non esiste `GET /jobs/{id}`: lista ed eventi bastano (il job corrente di un `kind` è il primo della lista con quel `kind`).

## 4. Eventi SSE

| `type` | `payload` | Quando |
|---|---|---|
| `job_updated` | `{ "job": Job }` | Job creato, partito, avanzamento, terminato, rimesso in coda (riavvio o retry) |

- Il client fa **upsert per `job.id`**: l'evento è idempotente e sicuro nei replay.
- Alla prima conferma della mission l'ordine è `mission_confirmed` → `topic_updated` (`researching`) → `job_updated` (`queued`).
- I cambi di stato del Topic arrivano come `topic_updated` (`chat.md` §3), non dentro il job.
