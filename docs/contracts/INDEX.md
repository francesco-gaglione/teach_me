# Indice di `docs/contracts/`

Apri il file alla sezione che serve (`grep -n '^#' <file>` per i numeri di riga); non leggere i file interi.

## Radice di `contracts/`

- [`api-conventions.md`](api-conventions.md) · 16.8 KB — (v1.10: `501 not_implemented` allineato a `skills.md` §10 v1.15, §7) Convenzioni API comuni: trasporto e compatibilità, auth, identificatori, date, errori, paginazione, job, SSE, limiti.
  - Titoli: §1 Trasporto, versionamento e compatibilità · §2 Autenticazione · §3 Endpoint di servizio · §4 Identificatori · §5 Date e ore · §6 Metodi e codici di stato · §7 Errori · §8 Paginazione · §9 Job (operazioni lunghe) · §10 Eventi SSE · §11 Header · §12 Limiti e timeout
- [`audio.md`](audio.md) · 8.2 KB — Contratto audio: blocchi leggibili, manifest per lezione, voci, clip, regole per l'app.
  - Titoli: §1 Concetti · §2 Blocchi leggibili e testo parlato · §3 Manifest dell'audio di una lezione · §4 Voci · §5 Clip · §6 Regole per l'app
- [`chat.md`](chat.md) · 25.4 KB — Contratto chat: risorsa messaggio, endpoint, eventi ed SSE del Tutor (v1.7: retry e `void` di `tutor_grading`, §6.5; fine di una sessione a sorpresa di recheck, `grade_answer` ripetuta, `summary` della sorpresa, campi dello slot, §6.1–§6.3; v1.6: tool rules and surprise rule in chat, grading of diagnostic and surprise slots, §6; v1.5: slot `rubric_points` for `integrated`, §6.2; v1.4: Tutor sessions, modes and tools, §6; `session_id` on `ChatMessage`, `session_updated` event).
  - Titoli: §1 Risorsa ChatMessage · §2 Endpoint · §3 Eventi della chat · §4 Stream SSE · §5 Contesto inviato al modello (informa…
- [`component-requests.md`](component-requests.md) · 2.2 KB — Concetti ed endpoint per le richieste di componenti mancanti.
- [`documents.md`](documents.md) · 8.1 KB — Documenti caricati dall'utente (PDF): risorsa, endpoint, job di import, eventi.
  - Titoli: §1 Concetti · §2 Risorsa Document · §3 Endpoint · §4 Il job document_import · §5 Eventi · §6 Documenti nelle lezioni · §7 Fuori da questa versione
- [`folders-topics.md`](folders-topics.md) · 11.0 KB — Cartelle e argomenti: risorse (con la lingua dell'argomento), endpoint, errori di validazione, testi lato app.
  - Titoli: §1 Risorse · §2 Endpoint · §3 Errori di validazione · §4 Testi lato app
- [`jobs.md`](jobs.md) · 8.4 KB — Job asincroni: risorsa Job, endpoint, eventi SSE (v1.8: `tutor_grading` per Topic con chiave LLM, codici di errore, §1, §2; v1.7: `skill_decomposition` also from `GET` of skills/next-step; v1.6: four new job kinds for socratic mode: `skill_decomposition`, `skill_backfill`, `assessment_preparation`, `tutor_grading`).
  - Titoli: §1 Concetti · §2 Risorsa Job · §3 Endpoint · §4 Eventi SSE
- [`lessons.md`](lessons.md) · 47.7 KB — Lezioni (v1.17: request_lesson refusals in socratic mode, §3; v1.16: una lezione `kind = lesson` generata per un passo di ramo porta il `branch_key` del passo e la generazione allena solo le skill di quel ramo, §4; v1.15: `skill_key` of learning records checked by the Recorder Validator, §2, §6.3; v1.14: `assessment_result` `null` fino al passo `assessing`, senza `pending`, §2, §6; v1.13: grading mode of the job by request purpose, §6; v1.12: follow-up format and guarantees, late grading, diagnostic re-send, §5.1, §6; v1.11: rubric of the integrated problem is `rubric_points`, §6.4; v1.10: Socratic mode, ADR 0022: kind, tutoring mode, skills, multiple attempts with follow-ups, `assessing` step, integrated-problem rubric; v1.9: `language` in `LessonView`; v1.8: `document_sources`, `GET /lessons?status=in_progress`, fase `reading`): risorse, generazione, tentativi, completamento, evidenziazioni, note a mano, lezioni dalla chat.
  - Titoli: §1 Concetti · §2 Risorse · §3 Endpoint · §4 Job lesson_generation · §5 Tentativi · §6 Chiusura e job lesson_completion · §7 Chat dal bottone ask_agent · §8 Eventi · §9 Fuori da questa versione · §10 Evidenziazioni (v1.2) · §11 Note a mano (v1.4) · §12 Lezione richiesta dalla chat (v1.5,…
- [`mission.md`](mission.md) · 16.6 KB — Mission dell'argomento: risorse, proposta, endpoint, stati del Topic, tool del Tutor (v1.7: request_lesson in socratic mode, §6; v1.5: skill decomposition after research and after a mission change; events `skills_proposed` / `skills_updated`).
  - Titoli: §1 Concetti · §2 Risorse · §3 Parte di messaggio mission_proposal · §4 Endpoint · §5 Stati del Topic e nuovi eventi · §6 Tool del Tutor (informativo) · §7 Precisazioni (dopo l'implementazione… · §8 Punto di partenza (v1.2)
- [`resources.md`](resources.md) · 7.0 KB — Fonti web: risorse, endpoint, job research ed eventi.
  - Titoli: §1 Concetti · §2 Risorse · §3 Endpoint · §4 Il job research · §5 Eventi
- [`reviews.md`](reviews.md) · 15.7 KB — (v1.7: l'annulla ripristina `level_changed_at`, §5) Ripasso FSRS: concetti, ReviewCard, endpoint, voto, annulla, eventi.
  - Titoli: §1 Concetti · §2 Risorsa ReviewCard · §3 Endpoint · §4 Voto · §5 Annulla · §6 Eventi · §7 Fuori da questa versione
- [`sdui-schema-v1.json`](sdui-schema-v1.json) · 33.2 KB — JSON Schema del documento SDUI v1 (v1.11: `sources` minItems 0 and `blocks` minItems 2 for `diagnostic`, `branch_assessment`, `final_assessment`, stricter per-kind limits in the Validator, `sdui.md` §11.4; v1.8: `open_answer.rubric_points`, `rubric` not required with `purpose = integrated`; v1.7: optional `skill`, `open_answer` `purpose` / `difficulty` / `probe`, `prediction` block).
- [`sdui.md`](sdui.md) · 31.5 KB — Contratto SDUI: documento, blocchi, catalogo v1, validator, fixture, diagrammi (v1.11: 0-8 `sources` and 2-60 `blocks` for `diagnostic`, `branch_assessment`, `final_assessment`, §2 and §11.4; v1.10: `diagnostic`, `branch_assessment`, `final_assessment` exempt from `primary_source` / `ask_agent` rules, only `open_answer` blocks, §11.4; v1.9: clarification, the integrated problem is the only exercise without skill, §11.4; v1.8: `open_answer.rubric_points` for the integrated problem, §11.4; v1.7: §11 Socratic mode, 4 Validator codes; catalogue v1 unchanged).
  - Titoli: §1 Principi · §2 Documento · §3 Blocchi · §4 Catalogo v1 · §5 Correzione locale (app) · §6 Validator (backend) · §7 Cosa riceve l'app · §8 Fixture · §9 Precisazioni (v1.1, dopo la stesura… · §10 Diagrammi (v1.3) · §11 Socratic mode (v1.7)
- [`skills.md`](skills.md) · 33.4 KB — (v1.16: l'id della prova di sorpresa in chat è l'id del messaggio di risposta, §6; diagnosi in chat, §7.4; v1.15: start via chat per diagnosi e recheck, regole 501 temporanee, §10; v1.14: una lezione socratica `kind = lesson` aperta senza `branch_key` appartiene a un ramo solo se tutte le sue skill sono di quel ramo, §9; v1.13: primo piazzamento di una skill senza evidenze diagnostiche precedenti, §7.4; v1.12: `estimated` cleared by promotion or placement, §5/§7; branch and final assessment `passed` / `cooldown`, §3–4; `start` 501 only for `via = chat`, §10; v1.11: mappa senza chiave modello servita come `generating` con `job_id = null`, §10; v1.10: `job_id` durante `generating` e `skill_backfill` solo con chiave modello, §3 e §10; v1.9: skill decomposition queued by `GET` of skills/next-step, §10; v1.8: frequenza dei controlli a sorpresa, §7.7) Skill della modalità socratica: mappa (SkillMap), rami, abilità, prove interne, regole dei livelli, completamento, prossimo passo, endpoint, errori.
  - Titoli: §1 Purpose and scope · §2 Identity (keys) · §3 SkillMap · §4 SkillBranch · §5 Skill · §6 Evidence (internal model) · §7 Level rules · §8 Topic completion · §9 NextStep · §10 Endpoints · §11 Errors
- [`users.md`](users.md) · 8.6 KB — Utenti: risorsa User, endpoint, operazioni che usano l'LLM, isolamento, gestione dal server.
  - Titoli: §1 Risorsa User · §2 Endpoint · §3 Operazioni che usano l'LLM · §4 Isolamento · §5 Gestione dal server · §6 Passaggio dalla versione a utente si…

## Fixture (`fixtures/`)

- [`fixtures/README.md`](fixtures/README.md) · 3.4 KB — Elenco delle fixture di lezioni valide e non valide, con i codici attesi.

## Fixture JSON (una riga per cartella)

- **`fixtures/`** (radice): 4 lezioni valide (`lesson-*.json`) e `unknown-type.json`, 5 file JSON. Da non leggere: servono ai test.
- **`fixtures/invalid/`**: 20 casi non validi, ciascuno con `<code>.json` e `<code>.expected.json` (40 file JSON). Da non leggere: servono ai test.
