# Prompt di teach_me

Proprietario: `llm-engineer`. Il backend li incorpora con `include_str!` (nessun file letto a runtime).
Specifica del port LLM, della configurazione dei modelli e del Context Assembler: `llm-port.md`.

## Convenzioni

- Un ruolo = una cartella. Ogni cartella ha `VERSION` (es. `tutor-v1`, da incrementare a ogni modifica del testo; il backend la scrive nei log insieme a modello e usage) e due tipi di file:
  - `system.md`: parte **statica**, nessuna variabile. Va per prima nel prompt ed è cacheable.
  - `context.md`: parte **variabile**, template con segnaposto `{{nome}}` sostituiti dal Context Assembler (sostituzione di stringhe semplice, nessun motore di template; un segnaposto non riconosciuto è un errore di avvio/test).
- Nessuna data, orario o id nel testo statico (invaliderebbe la cache).
- Nessun riferimento a feature di un provider specifico.

## Tutor (`tutor/`, versione attuale `tutor-v11`, strumenti `tutor-tools-v7`, risultati `tutor-tool-results-v5`; v11 = opening turn of a recheck session: `opening.md` (synthetic kickoff user turn) and the matching rule in `modes/surprise.md`, issue #99; v6 = modalità di sessione e strumenti `next_question`/`grade_answer`, issue #16; v7 = exam questions ask only the `probe`, without a second request or terms of the skill `description` that are part of the answer; v8 = diagnostic and assessment `probe`/`difficulty` wording on the production sequence, refusals of the exam tools answered in plain text, `request_lesson` refusals with their own results `request_lesson.not_next_step` and `request_lesson.skills_not_confirmed` (issue #17); v9 = surprise check: no exclamation marks even after the learner's greeting, `standard` probe is one request without a teach-back ask, question in the `probe`'s words (issue #58); v10 = the one-request `standard` wording and the `probe`'s-words rule also in `diagnostic.md` and `assessment.md`, every `difficulty` stays one question with one request and `easy`/`hard` reworded (`diagnostic.md`), a one-request self-check in the three exam modes, `save_preference` scope paragraph in `system.md` aligned with `tutor-tools-v6` (`global` also when the person says it holds in general or for them, even naming a language), issue #33; `tutor-tools-v6` = `save_preference` scope is `global` when the person says the preference holds in general or for them, even if it names a language)

L'**Interviewer è una modalità del Tutor**, non un prompt separato (motivazione in `llm-port.md` §10bis.4). File:

| File | Ruolo |
|---|---|
| `system.md` | statico, cacheable (blocco A) |
| `context.md` | variabile (blocco B) |
| `tools.json` | `{version, tools:[{name, description, input_schema}]}`: i 6 tool (`save_mission_draft`, `propose_mission_change`, `request_lesson`, `save_preference`, e dalla v6 `next_question` e `grade_answer`, usati solo nelle modalità d'esame). Il backend lo incorpora con `include_str!` e lo mappa su `ToolDef::Function`. Lo stesso schema (min/max di lunghezza e numero) serve al backend per validare l'input e generare i messaggi di errore |
| `modes/` | un file per modalità di sessione: `interview.md`, `free.md`, `diagnostic.md`, `assessment.md`, `surprise.md`. Il backend ne aggiunge uno in coda al blocco B (`context.md` renderizzato, più le sezioni della sessione) con `include_str!` (`application/src/tutor_mode.rs`); `system.md` resta identico in ogni modalità, così il blocco A si cache-a per tutte |
| `opening.md` | testo del turno utente sintetico («kickoff», nota di sistema, nessun segnaposto) che il backend antepone al messaggio di apertura di una sessione di recheck aperta dalla scheda del passo successivo; mai salvato né mostrato (issue #99) |
| `tool_results.json` | testi dei `tool_result` (per `request_lesson`: `ok`, `already_running`, `already_in_turn`, `not_ready`, `llm_key_missing`, `not_allowed_with_mission_tool`, `not_next_step`, `skills_not_confirmed`; più le sezioni degli altri tool e `common`) per successo, errore di validazione, tool non ammesso, ecc. con segnaposto `{{...}}` |

Variabili di `context.md`:

| Variabile | Valore | Note |
|---|---|---|
| `{{topic_title}}` | titolo, senza ritorni a capo, max 200 car. | |
| `{{topic_state}}` | `new` · `interviewing` · `mission_proposed` · `researching` · `ready` | valore dell'enum del contratto, minuscolo |
| `{{history_note}}` | vuota, oppure `I messaggi più vecchi di questa chat sono stati omessi per brevità: se ti serve un dato che non vedi, chiedilo.` | solo se il troncamento ha scartato messaggi |
| `{{mission_section}}` | vedi sotto | |
| `{{preferences_section}}` | vedi sotto | |
| `{{content_language}}`, `{{documents_section}}` | lingua dei contenuti e documenti caricati (vedi «Lingua dei contenuti» e «PDF da studiare») | |

### `{{mission_section}}`

Ritorni a capo dentro le voci sostituiti da spazio. Sezioni, nell'ordine, solo se presenti; se non c'è nulla: `Nessuna mission confermata e nessuna bozza.`

```
Mission confermata dalla persona (versione {{n}}):
Perché: {{why}}
Criteri di successo:
- {{voce}}
Punto di partenza: {{starting_point}}    (oppure "non dichiarato" se è null)
Vincoli:
- {{voce}}            (oppure "- nessuno")
Fuori scope:
- {{voce}}            (oppure "- nessuno")

Bozza in attesa di conferma (versione {{m}}): la persona la vede come card con Conferma e Modifica.
Perché: ...
(stesso formato)
```

La riga `Punto di partenza:` sta su **una sola riga** (ritorni a capo sostituiti da spazio, come `Perché`), dopo i criteri e prima dei vincoli, sia nella mission confermata sia nella bozza o proposta. `non dichiarato` è il testo per `null` (mission salvate prima della v1.2): il `system.md` del Tutor ne spiega il significato e come valorizzarlo (`propose_mission_change`). Anche `tools.json` ha `starting_point` obbligatorio (1-600 caratteri) in `save_mission_draft` e `propose_mission_change`, con `required` nell'ordine `why, success_criteria, starting_point, constraints, out_of_scope`: il messaggio d'errore per un campo mancante o troppo lungo si genera dallo schema, e `tool_results.json` aggiunge ai due `validation_error` il consiglio di non inventare il campo.

Se la bozza aperta è una proposta di cambio (esiste anche la confermata) l'intestazione è `Proposta di modifica in attesa di conferma (versione {{m}}), la mission {{n}} resta valida finché non conferma:`. Così il Tutor "vede" la conferma nel turno successivo: la bozza sparisce e compare "Mission confermata".

### `{{preferences_section}}`

`Nessuna.` oppure una riga per preferenza, `created_at` crescente: `- [tutti gli argomenti] testo` / `- [questo argomento] testo`. Massimo 20 (le più recenti); se ne mancano: prima riga `(mostrate le 20 più recenti)`. Ritorni a capo sostituiti da spazio.

Il testo finale del blocco di sistema è `system.md` seguito dal blocco `context.md` renderizzato, come **due blocchi di sistema separati** (vedi `llm-port.md` §6 e §10).

## Teacher (`teacher/`, `teacher-v15`, tools `teacher-tools-v8`)

The teacher of the voice call (openspec change `build-turn-based-voice-call`). The call is turn-based and run by the backend (`application/src/call_session.rs`): the learner speaks, the utterance is transcribed, the reply of the user's LLM is streamed and synthesised sentence by sentence, and the learner cannot interrupt. The LLM is reached through the project's LLM port, so the prompt has no provider feature and no voice-platform wiring.

| File | Role |
|---|---|
| `VERSION` | `teacher-v15`; increment at every change of the text; log it with the call |
| `system.md` | static, no placeholders: teaching style, exercises, the answers of the three tools, the app messages, spoken style |
| `context.md` | variable part, exactly two placeholders (a different or missing one is a startup/test error) |
| `opening.md` | the user turn (`[call_started]`) the backend creates so that the teacher speaks first; it never travels on the socket and is not spoken |
| `tools.json` | `{version, tools:[{name, description, input_schema}]}` for `show_block`, `start_exercise`, `end_call` (`end_call.reason` enum: `lesson_finished`, `learner_request`, `time_limit`, `silence`, `paused_timeout`). The backend passes them to the LLM port and runs each call through the app, whose result string goes back to the model |

Placeholders of `context.md`:

| Variable | Value |
|---|---|
| `{{content_language}}` | the topic's content language, same value as for the other roles (`italiano` or `inglese`); the teacher speaks only this language |
| `{{lesson_text}}` | `call_lesson_text` (`application/src/call_lesson.rs`): one line per block, `[id] type: text`, extra lines indented by two spaces, exercises with their text and never their solutions |

The system prompt is `system.md` followed by the rendered `context.md`, rendered once when the call starts and held in memory (`call_prompts.rs`); the tool results and the app messages are the only way the state reaches the teacher afterwards.

**Model tier and caching.** It runs on the model configured for the Tutor (mid tier, low or no thinking: every extra second is silence on the call), with the user's key. The static text comes first and the lesson last; the system block and the tools carry a cache breakpoint, and a second one moves with the last message of the history, so each turn reads the earlier ones from the cache. Short turns and a short first sentence matter for latency: speech starts when the first sentence is complete.

The exercise pause is enforced by the session (no model request after a paused `start_exercise` until an app message or the learner's speech), and the prompt says the same. Evals: `evals/README.md`, section "Teacher".

Versions `teacher-v1` to `teacher-v6` were measured when the call ran on a hosted voice agent; their notes below refer to that runtime.

`teacher-v2` (from the first run of `teacher-v1`, `evals/results/2026-12-16_21-44-06-697`): the hand-off sentence is neutral and `start_exercise` is called once with nothing after it (v1 promised "take your time" before knowing the call would pause, and called it twice in one turn); a tool error is never voiced and never followed by "ready?"; a hint names the idea and never turns the exercise's numbers into a spoken calculation; a turn either sends the learner back or moves on, not both.

`teacher-v3` (from run 2 of `teacher-v2`, `evals/results/2026-12-16_21-48-04-136`): after `paused, waiting` the next reply is empty (new rule 3 of the exercise section; the model had invented a tool `exercise_result_placeholder` and called `start_exercise` again), the hand-off no longer says "I'll wait", "send back" and "move on" are two bullets with a reason, `lesson_completed` turns every later exercise into a normal block, and a reply never ends with "ready to go on?".

`teacher-v4` (from run `evals/results/2026-12-16_21-51-29-755`): the `start_exercise` success result is now `paused, waiting: end your turn now without speaking or calling tools; the outcome will arrive as [exercise_result]` (`calls.md` §5 v1.1); rule 3 says the same in one rule and states that a pause is never a reason for `end_call` (v3 made the model hang up after the pause); `lesson_completed` exercises are introduced by topic only. Measured: 21/24 (run `evals/results/2026-12-16_21-54-56-937`); the 3 failures call `end_call(silence)` right after the pause, read from "end your turn ... without speaking".

`teacher-v5`, tools `teacher-tools-v2` (from run `evals/results/2026-12-16_21-54-56-937`): rule 3 and the `start_exercise` description forbid `end_call` after `start_exercise`, even with reason `silence`, and `[silence_timeout]` is the only reason for `silence`. The pause result stays the `calls.md` §5 v1.1 string. A first run of v5 (`evals/results/2026-12-16_21-57-26-758`, 21/24) showed the failures came from the eval runner forcing a model turn after the pause, not from the wording: the runner now ends the step there (`evals/README.md`, Teacher, "The round after the pause").

`teacher-v6` (from run `evals/results/2026-12-16_22-03-51-744`, runner fixed, `teacher-v5`: 25/25 checks, silent retry in `result_wrong_leaky_feedback`): a retry starts with the hint said aloud, and the silence of rule 3 ends when the `[exercise_result]` arrives (the model read the pause instruction as still in force for the result message, which follows the pause result directly). Measured: `evals/results/2026-12-16_22-07-53-814`, 22/25 (see `evals/README.md`).

`teacher-v7`: adapted to the turn-based runtime: `[call_started]` opening, no barge-in, transcribed speech with possible recognition mistakes, a short first sentence before any tool call or explanation, what to do when the learner speaks during a pause, a shorter goodbye on `[time_limit]`. Measured: `evals/results/2026-12-28_21-08-12-135`, 22/27 clean.

`teacher-v8` (from that run; measured: `evals/results/2026-12-28_21-18-45-182`, see `evals/README.md`): the sentence before `start_exercise` must still make sense if the exercise does not open ("Here is the first exercise." was spoken and then nothing opened); the short first sentence is bounded at eight words and applies to replies to app messages too (`pending` and a silent retry missed it); an `unknown_block` id is not retried even when the lesson text shows it; a later exercise of a completed lesson is named by topic only, not by kind.

`teacher-v9`, tools `teacher-tools-v3` (from the `teacher-v8` run; measured: `evals/results/2026-12-28_21-22-05-659`): a retry after `partial` names what was right before the hint; the silent retry (a bare `start_exercise` in reply to `[exercise_result]`, Italian case, empty in both v7 and v8) is forbidden in the tool description too, and the prompt says that the earlier "end without speaking" belonged to the paused turn.

`teacher-v10`, tools `teacher-tools-v4`, not measured yet: in the v9 run both wrong-outcome cases replied with a bare `start_exercise` and no text (0/2 each). The pause result, which sits in the history just before `[exercise_result]`, is now `paused, waiting: end your turn now; the outcome arrives as [exercise_result], and then you speak again` (it no longer says "without speaking or calling tools"), and the two v9 additions about speaking before the call (tool description, "earlier turn" sentence) are reverted. The `partial` sentence of v9 stays.

`teacher-v11`, tools `teacher-tools-v4`, measured on the exercise-result cases (2026-12-29): the call session now refuses a `start_exercise` made before anything was said since the last learner utterance or app message, with the tool result `error: speak_first`, and asks the model again. The prompt only lists that result and what to do about it. Measured: every check passes on the 7 exercise-result cases (3 runs); after a wrong result the refusal fires once per reply, and about half of the comments that follow are a bare "try again" with no hint (rubric 0.5 to 0.7). Accepted as a known limit; a later prompt change should target it.

`teacher-v12`, tools `teacher-tools-v5` (openspec change `fix-call-pause-on-answered-exercise`): the app now answers `already_answered outcome=partial|wrong` without pausing for an exercise answered before the call. The teacher says so without the solution (it has no feedback and no knowledge of the answer), then either retries with a second `start_exercise` on the same block (which pauses; at most one per block) or goes on. When the answer ends with ` retry=no` (the exercise takes no new attempt, e.g. a checked single-choice quiz or a graded open answer) it never offers a retry nor calls `start_exercise` on that block again. Measured on the 6 new or changed cases (1 run, `evals/results/2026-12-30_17-40-37-276`): only `already_answered` passed.

`teacher-v13`, tools `teacher-tools-v6`, not measured yet: in v12 the teacher skipped the comment on the earlier attempt, because it was one sentence buried in a long paragraph of tool answers, while "carry straight on, no second opening sentence" told it to go to the content right after a tool answer. The rules now have their own section with the order (how it went first, before any tool call), fixed short sentences and negative examples; a second wrong result must be explained before the next exercise. `result_pending` v12 was a wrong rubric: the block after `o_swing` is the last one, so the closing question is correct.

`teacher-v14`, tools `teacher-tools-v7`, not measured yet. Measured v13 (6 cases, 3 runs, `evals/results/2026-12-30_17-51-59-797`): after `already_answered` with `retry=no` or `partial` the teacher still explained, after a second wrong result it went straight to the next exercise, and `already_answered_wrong` opened with a long sentence in 3/3. The app now appends the instruction for each case to the `already_answered` result, so the prompt and the tool description say to follow it and keep only what it cannot carry (the order, no guessing, the optional hint, what "no explanation" means). The second wrong result after a retry has its own paragraph: explain, then go on.

`teacher-v15`, tools `teacher-tools-v8`, not measured yet. In the v14 run (`evals/results/2026-12-30_17-58-58-202`) the teacher added a short method hint after `retry=no`/`partial` and, after a second wrong result, only announced the next exercise. The owner allows one short hint on the method (never the solution), so the app's `retry=no` instruction says so; the second wrong `[exercise_result]` now carries its own instruction, and the prompt and tool description say to follow an instruction found there too.

## Tutor, prima versione (storico)

| Variabile (`context.md`) | Valore | Note |
|---|---|---|
| `{{topic_title}}` | titolo del Topic | togliere i ritorni a capo; max 200 caratteri come da contratto |
| `{{topic_state}}` | `new` o `interviewing` | valore dell'enum in minuscolo, così com'è nel contratto. In pratica il Tutor vede sempre `interviewing` (il primo messaggio sposta il Topic) ma il prompt gestisce entrambi |
| `{{history_note}}` | stringa vuota, oppure `I messaggi più vecchi di questa chat sono stati omessi per brevità: se ti serve un dato che non vedi, chiedilo.` | valorizzata solo se il troncamento ha scartato messaggi |

Il testo finale del blocco di sistema è `system.md` seguito dal blocco `context.md` renderizzato, come **due blocchi di sistema separati** (vedi `llm-port.md` §6).

## Researcher (`researcher/`, versione attuale `researcher-v11`)

| File | Ruolo |
|---|---|
| `system.md` | statico, cacheable (blocco A) |
| `context.md` | variabile (blocco B) |
| `output_schema.json` | `{version, name, schema}`: schema dell'output (sottoinsieme strict: `additionalProperties:false`, tutti i campi `required`, nessun `minLength`/`maxItems`). Le regole che lo schema non può esprimere (URL tra i risultati di ricerca, https, conteggi, nessuna community se `communities_skipped`) stanno nel Validator |
| `repair_system.md` | testo di sistema della chiamata di riparazione (unico blocco, senza segnaposto): la riparazione non riusa i blocchi A e B, riceve solo l'output da correggere, gli errori e gli URL ammessi (al massimo 80) |

Modifiche di `researcher-v1..v10` (serie `researcher/sources`; il Researcher consegnava 2-4 fonti): le ricerche si pianificano sui candidati noti **cercati per nome e sito** ("doc.rust-lang.org book ...", "rustlings"), con un primo giro di metà budget e il resto per i buchi; per le community una query sul tipo di luogo (forum, Stack Exchange) perché i subreddit non compaiono mai nei risultati dello strumento; prima di dichiarare una lacuna si rileggono tutti i risultati; il «meno è meglio» è limitato (sotto 5 fonti solo se la ricerca non le trova); regole di forma più esplicite (`use_for` nominale anche per le community, annotazione che nomina autore o ente e non cita il livello della persona, nota di lacuna max 25 parole, siti che vendono i propri programmi); v8: esempio del primo giro per un budget qualsiasi (con 6, tre ricerche), esempio di query su un forum e non su reddit, annotazione al massimo 50 parole; v9 (decisione del proprietario 2026-11-15): community **facoltative**, cercate e consegnate solo se una preferenza le chiede (senza richiesta `communities_skipped: true`, nessuna ricerca per le community, tutto il budget a fonti `knowledge` verificate, community già salvate scartate, nessuna lacuna sulle community non chieste); v10 (revisione): una sola regola per le community chieste, in un punto a parte (al massimo due ricerche e mai più di metà del budget: una nel primo giro col nome di un luogo con dominio proprio, la seconda solo se sono usciti thread ma non la pagina principale), i subreddit non si cercano. Misure in `evals/README.md`.

Il Researcher usa lo strumento di ricerca web **lato server** (vedi `llm-port.md` §12) con `output = Text`: il JSON finale si estrae dal testo e si valida con lo schema (non `output_config.format`, vedi §12.4).

Variabili di `context.md`:

| Variabile | Valore |
|---|---|
| `{{topic_title}}` | titolo, senza ritorni a capo, max 200 car. |
| `{{today}}` | data ISO (`2026-11-09`); serve a giudicare l'attualità delle fonti. Sta nel blocco variabile, mai in `system.md` |
| `{{mission_version}}` | numero della mission confermata |
| `{{mission_why}}` | `why`, ritorni a capo sostituiti da spazio |
| `{{mission_success}}`, `{{mission_constraints}}`, `{{mission_out_of_scope}}` | una riga `- voce` per elemento; `- nessuno` se vuoto |
| `{{mission_starting_point}}` | `starting_point` su una riga (ritorni a capo sostituiti da spazio); `non dichiarato` se `null`. Sta dopo i criteri e prima dei vincoli |
| `{{preferences_section}}` | stesso formato del Tutor (`- [tutti gli argomenti] testo`), solo preferenze rilevanti o tutte (max 20); `Nessuna.` se vuoto. La richiesta di community (senza, il Researcher non le cerca) arriva da qui |
| `{{existing_resources_section}}` | `Nessuna.` oppure una riga per risorsa: `- [knowledge] Titolo — url — use_for` |
| `{{search_budget}}` | intero = `max_uses` dello strumento (6 in produzione dal 2026-11-15) |

`{{existing_resources_section}}`: una ricerca riuscita sostituisce in blocco fonti e gap; il Researcher riceve le esistenti (nell'ordine di importanza salvato) e consegna l'elenco finale completo.

Dopo la risposta: `application` valida, scarta/ripara e salva. Il Validator (codice) verifica gli URL contro l'insieme di quelli visti nei risultati di ricerca o tra le fonti esistenti; il prompt dice di non usare URL non visti ma non è una garanzia.

## Lingua dei contenuti (ADR 0019)

I prompt restano scritti in italiano. La lingua dell'output (`italiano` o `inglese`, scelta per Topic) arriva come segnaposto **opzionale** `{{content_language}}`: il backend lo rende in ogni template che lo usa, e un template che non lo usa resta valido. `system.md` è statico e non lo contiene: dice «nella lingua indicata in «Lingua dei contenuti» nel contesto», e la lingua sta nel `context.md` o nel messaggio utente. Con `inglese` valgono le stesse regole in inglese (seconda persona «you», stessi limiti di lunghezza e di parole); gli esempi restano in italiano. Citazioni in altra lingua: `lang` solo se il contenuto non è nella lingua del topic, più parafrasi nella lingua del topic. Il Grader accetta risposte in qualsiasi lingua. Gli errori del Validator in `{{errors}}` restano in italiano.

| File | Dove sta `{{content_language}}` |
|---|---|
| `tutor/context.md`, `researcher/context.md`, `planner/context.md`, `generator/context.md`, `recorder/context.md` | sezione «Lingua dei contenuti» |
| `grader/context.md` | riga «Lingua del feedback» |
| `planner/repair.md`, `recorder/repair.md`, `generator/repair.md`, `generator/improve.md`, `generator/kickoff_web.md` | riga all'inizio del blocco degli errori / delle fonti |
| `tutor/tool_results.json`, `researcher/repair_system.md` | assente (statici: nessun segnaposto; `repair_system` non fissa una lingua d'output oltre al JSON) |

Versioni: `tutor-v10`, `researcher-v11`, `planner-v23`, `generator-v29`, `grader-v12`, `recorder-v10`, `skills-v6`, `assessment-preparation-v1` (le suite con casi in inglese sono in `evals/README.md`).

## Planner, Generator, Grader, Recorder (segnaposto fissati)

Lista dei segnaposto di `context.md` per ruolo (nomi stabili; il formato esatto di ogni sezione è nel seguito di questo file). `repair.md` ha i propri segnaposto.

| Ruolo | `context.md` | `repair.md` |
|---|---|---|
| `planner/` | `{{topic_title}}` `{{mission_version}}` `{{mission_why}}` `{{mission_success}}` `{{mission_starting_point}}` `{{mission_constraints}}` `{{mission_out_of_scope}}` `{{preferences_section}}` `{{records_section}}` `{{glossary_section}}` `{{skills_section}}` `{{lessons_section}}` `{{resources_section}}` | `{{errors}}` `{{previous_output}}` |
| `generator/` | `{{topic_title}}` `{{mission_why}}` `{{mission_success}}` `{{mission_starting_point}}` `{{mission_constraints}}` `{{mission_out_of_scope}}` `{{preferences_section}}` `{{plan_section}}` `{{records_section}}` `{{sources_section}}` `{{excerpts_section}}` `{{glossary_section}}` `{{lesson_links_section}}` | `{{errors}}` `{{previous_document}}` |
| `grader/` | `{{lesson_title}}` `{{lesson_objective}}` `{{mode}}` `{{attempt_number}}` `{{question}}` `{{rubric}}` `{{max_chars}}` `{{earlier_attempts}}` `{{answer}}` | (nessuno) |
| `recorder/` | `{{topic_title}}` `{{lesson_number}}` `{{lesson_title}}` `{{lesson_objective}}` `{{mission_why}}` `{{plan_section}}` `{{lesson_glossary_section}}` `{{exercises_section}}` `{{records_section}}` `{{glossary_section}}` | `{{errors}}` `{{previous_output}}` |

Cartelle (versioni): `planner/` `planner-v23`, `generator/` `generator-v29`, `grader/` `grader-v12`, `recorder/` `recorder-v10`. Per ciascuna: `system.md` (statico, cacheable), `context.md` (variabile), `VERSION`; più `output_schema.json` (Planner, Grader, Recorder) e `repair.md` (Planner, Generator, Recorder). Il Grader non ha `repair.md` (vedi sotto).

**Avvertenze comuni**
- Sostituzione **a passata unica**: il valore inserito non viene riesaminato. Record, risposte e titoli possono contenere `{{...}}` o `[[...]]`: non sono segnaposto. Un segnaposto di `context.md`/`repair.md` non riconosciuto è un errore di avvio/test.
- `generator/system.md` contiene **testo letterale** `{{op_a}}` e `{{id}}` (sintassi dei vuoti di `fill_blank`): `system.md` non è mai un template, il backend non deve né sostituirlo né vietare `{{` al suo interno (il test «nessun segnaposto residuo» vale per `context.md` e `repair.md` renderizzati, non per `system.md`).
- Il testo finale è `system.md` (blocco A, `cache_breakpoint: true`) + `context.md` renderizzato (blocco B, `cache_breakpoint: true`) come due blocchi di sistema; la richiesta ha un solo messaggio `user` (vedi sotto per ruolo). La riparazione riusa **gli stessi due blocchi** (cache) e ha come unico messaggio `user` il `repair.md` renderizzato.
- Ritorni a capo: in tutte le voci elencate sotto sostituiti da uno spazio, salvo dove indicato. «Testo semplice» = markup tolto: `[[key|testo]]` → `testo`, `[[key]]` → il `term` della voce di glossario (o la key), `[^key]` rimosso, `**`/`*` rimossi, i backtick restano.
- `{{mission_starting_point}}` (Planner e Generator; anche Researcher): `starting_point` su una sola riga (ritorni a capo sostituiti da spazio, nessun troncamento: il contratto lo limita a 600 caratteri); la stringa `non dichiarato` se è `null`. Nel template sta tra i criteri e i vincoli.
- `{{mission_why}}`, `{{mission_success}}`, `{{mission_constraints}}`, `{{mission_out_of_scope}}`, `{{preferences_section}}`: identici al Researcher (`- voce` per elemento, `- nessuno` se vuoto; preferenze `- [tutti gli argomenti] testo` / `- [questo argomento] testo`, max 20, `Nessuna.` se vuoto, prima riga `(mostrate le 20 più recenti)` se troncate). `{{topic_title}}` come per gli altri ruoli. Nel Planner `{{mission_version}}` è il numero.
- Le sezioni vuote usano il testo indicato per ciascuna (`Nessuno.` / `Nessuna.`); mai una sezione con testo vuoto.
- **Risposta del modello (tutti i ruoli):** il backend estrae il JSON in modo tollerante (testo intero; altrimenti dalla prima `{` alla `}` bilanciata corrispondente, dopo aver tolto eventuali recinti ```), poi valida. Un JSON non parsabile o fuori schema conta come errore da riparare (per il Generator come errore `schema` con `path: ""`).

### Formati condivisi

**`{{records_section}}`** (Planner, Recorder): `Nessuno.` oppure una riga per record **attivo**, `number` crescente: `- [{number}] ({kind}, lezione {n}) {title}: {body}`. `body` troncato a 400 caratteri con `…`. Massimo 60 (i `number` più alti); se ce ne sono di più, prima riga `(mostrati i 60 più recenti di {totale})`. I numeri tra parentesi quadre sono quelli che il modello cita (`record_numbers`, `supersedes`).

**`{{glossary_section}}`** (Planner, Generator, Recorder): `Nessuno.` oppure una riga per termine, ordine alfabetico di `term` (senza maiuscole), poi `key`: `- [{key}] {term}: {definition}` più, se ci sono sinonimi da evitare, ` (evita: {a}; {b})`. `definition` intera (max 400). Massimo 80 voci (le ultime aggiornate); se troncato, prima riga `(mostrati 80 di {totale}, i più recenti)`. Nel Generator il modello deve copiare `key`/`term`/`definition`/`avoid` identici: per questo non si accorcia mai una definizione.

### Planner (`planner/`)

| Variabile | Formato |
|---|---|
| `{{records_section}}`, `{{glossary_section}}` | condivisi sopra |
| `{{lessons_section}}` | `Nessuna.` oppure `- {lesson_id} · lezione {number} · {status} · "{title}": {objective}`, `number` crescente, massime 20 (le più recenti; se troncate, prima riga `(mostrate le 20 più recenti di {totale})`). `status` ∈ `not_started` `in_progress` `completed`. Titolo e obiettivo senza ritorni a capo |
| `{{skills_section}}` (`planner-v13`; riga finale `planner-v16`) | La scomposizione in abilità **attuale** dell'argomento. Con un albero e una lezione con ramo, ultima riga `Ramo della lezione: [{branch_key}]` (il Planner allena solo abilità di quel ramo); lista piatta o nessun ramo: nessuna riga (l'ultima versione, confermata o proposta; solo abilità `active`, quelle `retired` non si mostrano). `Nessuna.` se l'argomento non ha ancora una scomposizione (nessuna riga di spiegazione: la regola è in `system.md`; come le altre sezioni vuote il testo non cambia con la lingua dei contenuti). Altrimenti la prima riga è `Struttura: piatta` oppure `Struttura: albero`, poi: lista piatta = una riga per abilità, `position` crescente, senza riga di ramo (il ramo `main` non si mostra); albero = per ogni ramo con almeno una abilità `active` (un ramo con sole abilità `retired` non si mostra), in ordine di `position`, la riga `Ramo [{branch_key}] {branch_name}` seguita dalle sue abilità. Abilità: `- [{key}] {name}: {description}` (ritorni a capo sostituiti da uno spazio, nessun troncamento: max 40 abilità, 5 rami x 8). `name` e `description` sono nella lingua dei contenuti dell'argomento; `Struttura`, `Ramo` e `Nessuna.` restano in italiano (sono etichette del prompt, come `Nessuno.` nelle altre sezioni). Il modello copia la chiave tra parentesi quadre in `concepts[].skill_key` |
| `{{resources_section}}` | una riga per risorsa `knowledge` **con `url` https** (le `community` e le risorse senza URL non si passano), nell'ordine di importanza salvato, max 12: `- {id} · {title} — {url} — {annotation} Usala per: {use_for}`. Il backend non chiama il Planner se l'elenco è vuoto (`invalid_output` non ha senso: fallire prima con un messaggio chiaro) |

Risposta: `output_schema.json` nativo (vedi `llm-port.md` §13). **`skill_key`** (`planner-v13`): ogni concetto ha `skill_key`, in `required` (stringa o `null`; i provider con strict «tutto required» non accettano un campo facoltativo). Il Validator verifica, **solo se l'argomento ha abilità**: `skill_key` è la chiave di una abilità `active` dell'elenco passato (non di un ramo, non `null`, non assente); **senza abilità** ogni `skill_key` è `null`. Errore reso come `- concepts[{i}].skill_key: {messaggio in italiano}`, con una riparazione come gli altri controlli. I piani fissi delle suite del Generator, scritti prima, non hanno il campo: il codice lo legge come `null` se manca (`serde(default)`); `repair.md` non cambia. Controlli del Validator del piano (codice): `primary_source_id` è id di una risorsa dell'elenco passato; `other_source_ids` ⊆ elenco, senza duplicati e senza la primaria (≤ 4); `lesson_links[].lesson_id` ∈ lezioni del Topic (≤ 2); `prerequisites[].record_numbers` ⊆ record attivi, non vuoto se `basis = record`; `terms.reuse` ⊆ chiavi del glossario; `terms.introduce[].key` formato `[a-z0-9_]{1,40}`, assente dal glossario, senza duplicati, ≤ 8 (il prompt ne chiede al massimo 2 per concetto); `concepts` 4-5 (esattamente 4 con un prerequisito `general`; `lesson_plan.rs`, `CONCEPTS`), con `example`, `steps` e `pitfall` (limiti nella sezione «Lezioni più ricche» più sotto); `general` ≤ 3; `exercises` 2-5 con almeno uno `verifies_objective`; `estimated_minutes` 1-20 (il prompt lo calcola con la formula descritta nella sezione «Lezioni più ricche»); lunghezze: `title` 1-120, `objective` 1-200, `why_now` 1-400. Errori resi in `{{errors}}` come `- {campo}: {messaggio in italiano}`. Una riparazione, poi `invalid_output`. `{{previous_output}}`: il JSON del piano.

**`needed_ideas`** (`planner-v22`): `output_schema.json` (`planner-v4`) ha `needed_ideas` come primo campo `required`, l'inventario delle idee che i concetti richiedono (`{idea, coverage}`; la regola è in `system.md`, «Prerequisiti»). Serve solo a far ragionare il modello nell'ordine giusto: il backend lo toglie dallo schema prima di validare il piano (`without_needed_ideas` in `lesson_plan.rs`, commit 1110d90) e il Validator non lo controlla; i controlli su di esso stanno solo nelle suite di eval (`needed_ideas_first`, `needed_ideas_support_concepts`).

### Generator (`generator/`)

| Variabile | Formato |
|---|---|
| `{{plan_section}}` | il piano reso come testo (sotto) |
| `{{sources_section}}` | solo le fonti del piano (primaria e altre), primaria per prima: `- [PRIMARIA] {id} · {title} — {url} — {annotation} Usala per: {use_for}` / `- [utile] ...`. Il modello copia `id` in `resource_id`, `title` e `url` |
| `{{excerpts_section}}` | oggi `Nessuno.`. Predisposto per estratti delle fonti (vedi rischio in `llm-port.md` §13): quando esisteranno, un blocco per fonte `### {id}` seguito dal testo (max 3000 caratteri per fonte, max 6 fonti). Il prompt distingue già i due casi |
| `{{glossary_section}}` | condiviso (tutto il glossario, non solo `terms.reuse`: è il linguaggio canonico) |
| `{{lesson_links_section}}` | `Nessuna.` oppure `- {lesson_id} · lezione {number}: "{title}" — {reason}` per le sole lezioni di `plan.lesson_links` |
| `{{skills_section}}` (`generator-v26`, issue #14) | stringa vuota senza scomposizione (il contesto resta identico a prima, byte per byte); altrimenti `\n\n## Skill attive dell'argomento` + una riga `- [chiave] Nome (branch: ramo)` per skill attiva. Con la sezione ogni esercizio porta `skill` (una chiave dell'elenco). Segue `{{plan_section}}`, dove ogni concetto con `skill_key` ha la riga `Skill: chiave` |
| `{{socratic_section}}` (`generator-v26`, issue #14) | stringa vuota in modalità standard; in `socratic` (lezione di `kind` `lesson`): `\n\n## Modalità di tutoraggio` + `Modalità: socratic` + `Controllo a sorpresa: skill [chiave] Nome, probe: standard\|edge_case\|teach_back` oppure `Controllo a sorpresa: nessuno.`. Con la sezione: una `prediction` subito dopo il titolo, al più un `open_answer` `surprise_check` sulla skill data, al più 2 `open_answer` di pratica non adiacenti. La riga della skill scelta dal backend (`skills.md` §7.7) non è decisa dal prompt |
| `{{lesson_kind_section}}` (`generator-v27`, issue #23) | Empty string for a normal lesson (the context stays byte-identical). When the backend asks for a diagnostic or an assessment, `\n\n## Tipo di lezione` + `Tipo: diagnostic\|branch_assessment\|final_assessment`, and it **replaces** `{{skills_section}}` and `{{socratic_section}}` (both render empty, their rules files are not appended). `diagnostic`: `Ramo: [key] Name`, `Skill del ramo, in ordine:` and one line per active skill `- [key] Name: description (domande: 2)`; `(domande: 1)` for the last `2n - 12` skills by position when the branch has more than 6 (all of them from 12 skills up), computed by the backend from the domain rule the Validator checks, so the prompt does not count. `branch_assessment`: same, without `(domande: N)`. `final_assessment`: `Skill più debole per ramo:` with `- Ramo [key] Name: [key] Name: description` (one per branch, chosen by the backend), then `Skill attive per il problema integrato:` with `- [key] Name (branch: key)` for every active skill. Never levels, goal, evidence or thresholds: the Generator writes questions, it does not decide levels. Retired skills never appear. `assessment_rules.md` is appended to the section when it is not empty |

**File di regole condizionali (`generator-v26`, issue #14).** `system.md` e `repair.md` del Generator sono identici a `generator-v23`: le regole delle skill e della modalità socratica, aggiunte a `system.md` in v25, facevano regredire le lezioni standard (11/13 contro il baseline v23), quindi stanno in due file senza segnaposto che il backend (rust-backend-dev) **accoda** al contesto solo quando servono: `skills_rules.md` (campo `skill` su ogni esercizio + correzione di `skill_missing` / `unknown_skill`) in fondo alla sezione `{{skills_section}}` quando non è vuota; `socratic_rules.md` (prediction, controllo a sorpresa, limite di `open_answer` + correzione di `socratic_structure` / `open_answer_purpose_fields`) in fondo a `{{socratic_section}}` quando non è vuota. Sono scritti per essere letti nel contesto, subito dopo i dati; le correzioni nel loro testo valgono anche nel tentativo di riparazione (il backend le accoda anche lì, o le lascia nel contesto se riusato). Senza sezioni il prompt è byte per byte quello di v23.

**`assessment_rules.md` (`generator-v27` empty, `generator-v28` written, `generator-v29` without source and Tutor button, issues #13 and #38).** A third conditional rules file, read by the backend with `include_str!` and appended to `{{lesson_kind_section}}` only when the section is not empty (so standard lessons stay byte-identical to `generator-v23`; `system.md`, `repair.md`, `context.md`, `skills_rules.md` and `socratic_rules.md` are unchanged). Content (Italian, in the style of the other two files): why these lessons measure and do not teach (the plan is context only; the rules of normal lessons, including «at most one open_answer», are overridden); the document shape (`heading` level 1, the `open_answer` questions, no `primary_source` and no `ask_agent`, `sources: []`, `glossary: []`); rules for every question (uses the skill on a new concrete case, does not echo the skill description, no cue, self-contained with code in `code`, independent, `rubric`); the per-kind rules of `sdui.md` §11.4 and `assessment-lessons.md` §10 (diagnostic: medium then hard, «(domande: N)»; branch assessment: one per skill, no `difficulty`; final assessment: the weakest skill per branch, then one `integrated` problem last, no `skill`, no `rubric`, `rubric_points` 2-6, scenario inside a `question` of at most 400 characters); and the correction of `socratic_structure`, `open_answer_purpose_fields`, `skill_missing`, `unknown_skill`, the general codes these kinds can hit and `schema` on `rubric_points`/`question`. `generator-v29` (issue #38, contract v1.11): the three kinds are exempt from `primary_source_count` and `ask_agent_missing`, so the file no longer asks for the trailing `primary_source` and `ask_agent` (the app shows no sources and no Tutor button in these lessons) and tells the model to keep `sources: []`; the fix list drops `primary_source_count` / `ask_agent_missing`, `socratic_structure` now also covers any stray block (remove it; the integrated problem goes back last in a final assessment) and `unused_entry` says to empty `sources` and `glossary`. Only `VERSION` and `assessment_rules.md` change: `system.md`, `repair.md`, `context.md` and the other rules files are untouched, so a standard lesson still gets the `generator-v23` prompt byte for byte (the tests in `application` pin it). Measured by the suite `generator/assessment` (`evals/README.md`); free checks done at `generator-v28`: `validate-lesson` accepts a hand-written lesson of each kind and gives the codes the corrections name; first paid run `evals/results/2026-12-05_16-20-24-891/` ($0.18; rubric means 0.50-0.84, see `evals/README.md`). Then tightened in the still unreleased `generator-v28`: a bad/good contrast against questions that name the concept, a neutral `prompt_hint` of the `ask_agent` (and `why`, title), an explicit count of `hard` questions for the skills with `(domande: 1)` (the model had written one for each of the last four), rubric of 3-5 key points as in `system.md`. After the second and third paid runs (all four runs, last one $0.26 with rubric means 0.61-0.81, are in `evals/README.md`): the diagnostic rule reads the literal marker «(domande: N)» line by line (the model gave a `hard` to every skill in 3 of 4 runs of the 8-skill case), `code` of an exercise has only `language` and `code` (a `caption` was a `schema` error), a «Coerente» rule (names and values of a question exist in its code, true premise, rubric agrees), and the examples that came from the suite are replaced by cooking ones.

**Known gap (closed in `generator-v29`).** Until `generator-v28` the Validator's general rules still applied to the three kinds, so the document carried a `primary_source` and an `ask_agent` the design does not want. Contract v1.11 exempts them (and `sources` may be empty); a block other than the first heading and `open_answer` is `socratic_structure` in all three kinds, so the suite's `block_type_count` now pins `primary_source` and `ask_agent` to 0.

`{{plan_section}}` (formato esatto sotto, nella sezione «Lezioni più ricche»):

```
Titolo di lavoro: {title}
Obiettivo: {objective}
Perché adesso: {why_now}
Durata stimata: {estimated_minutes} minuti
Prerequisiti da richiamare (nessuna prova: serve la sezione di richiamo):
- {statement}            (oppure "- nessuno")
Prerequisiti dichiarati dalla persona (nessuna sezione, richiamo di una clausola):
- {statement}            (oppure "- nessuno")
Prerequisiti dimostrati (non si ripassano):
- {statement} [record {n}, {n}]   (oppure "- nessuno")
Concetti (uno per sezione, in quest'ordine):
1. {name}: {key_point}
   Esempio: {example}
   Passaggi:
   1) {step}
   2) {step}
   Errore tipico: {pitfall}   (oppure "nessuno")
Termini da introdurre:
- [{key}] {term} — {hint}   (oppure "- nessuno")
Termini già nel glossario da riusare (key):
- {key}                  (oppure "- nessuno")
Esercizi previsti, in ordine:
- {type} — {purpose}{ " (verifica l'obiettivo)" se verifies_objective }
```

(Gli id di fonti e di lezioni non compaiono nel piano reso: stanno nelle sezioni delle fonti e dei collegamenti.)

Output: **emulato** (`OutputFormat::Text`), il modello restituisce il solo documento JSON. Validator reale (`sdui.md` §6, contesto: `resource_id` delle risorse del Topic, `lesson_id` delle lezioni del Topic; il glossario del Topic non basta, `lessons.md` §4), fino a 2 riparazioni. `repair.md`: `{{errors}}` = una riga per errore, `- {path} [{code}] {message}`, al massimo 30 righe (poi `- (altri {n} errori omessi)`), nell'ordine del Validator; `{{previous_document}}` = il JSON del documento precedente come ricevuto (compatto), troncato a 40.000 caratteri; oltre, `(omesso perché troppo lungo: riscrivi la lezione più corta)`. Se l'errore è `too_long` con `path: ""` (256 KiB), omettere il documento. Dopo la riparazione il Validator può trovare errori nuovi (ordine di validazione, `sdui.md` §9.22): il testo di `repair.md` lo dice.

### Grader (`grader/`)

| Variabile | Formato |
|---|---|
| `{{lesson_title}}`, `{{lesson_objective}}` | dal documento, una riga |
| `{{question}}` | `question` del blocco in **testo semplice** |
| `{{rubric}}` | `rubric` così com'è (ritorni a capo mantenuti, max 1500) |
| `{{max_chars}}` | intero, `max_chars` del blocco |
| `{{answer}}` | `answer.text` già trimmato, così com'è, con i ritorni a capo; le sequenze `<<<` e `>>>` sostituite da `‹‹‹` e `›››` (il testo è racchiuso da delimitatori `<<<RISPOSTA` / `RISPOSTA>>>`) |
| `{{mode}}` (grader-v8) | literal, not translated: `standard`, `socratic_practice`, `strict` or `integrated` (chosen by the backend, see below) |
| `{{attempt_number}}` (grader-v8) | decimal integer `1`..`4`: the number of earlier attempts plus one. Always `1` outside `socratic_practice` |
| `{{earlier_attempts}}` (grader-v8) | the earlier attempts on this question with the follow-ups, see below |

Risposta: `output_schema.json` nativo. Controlli (codice): `verdict` ∈ enum; `feedback` 1-800 caratteri dopo trim; `misconception` `null` oppure 1-300. Se il controllo fallisce o il tempo (20 s) scade il tentativo resta `pending` (`lessons.md` §5.1): **nessuna riparazione** (non c'è tempo) e quindi nessun `repair.md`. Nel job `lesson_completion` (nessun tetto di 20 s) basta riprovare la stessa chiamata una volta. Il `feedback` tratta la misconcezione al suo interno in seconda persona (la persona non vede il campo `misconception`, terza persona, dato per Recorder e Planner). Va salvato come ricevuto; il prompt vieta già `[[ ]]`, `[^ ]`, link e a capo, che il codice può anche ripulire.

**Grader v8: modes, follow-up and integrated problem.** `system.md` holds the instructions of every mode (cached); `context.md` only carries data. The backend chooses the mode; the Grader never does. The contract of the three new placeholders:

- `{{mode}}`: exactly one of `standard` (today's behaviour: the standard lessons, one attempt), `socratic_practice` (`open_answer` with `purpose = practice` in a socratic lesson, attempts 1-4), `strict` (surprise check, branch and final assessment: one attempt, no follow-up), `integrated` (integrated problem: one attempt, rubric of points). Every current caller passes `standard`. `partial` = failed is applied by backend code in `strict` and `integrated`: the prompt only distinguishes `partial` from `correct`.
- `{{attempt_number}}`: `"1"`..`"4"`, the `attempt_number` of the attempt being graded (`lessons.md` §5). `"1"` in every mode but `socratic_practice`.
- `{{earlier_attempts}}`: empty case (attempt 1, or any mode but `socratic_practice`): `Nessuno.` (content language `it`) or `None.` (`en`). Otherwise one block per earlier attempt, in order, joined by a line break: `Tentativo {n}: {answer}` then, if the Grader asked a follow-up after it, `Rilancio {n}: {question}` (English: `Attempt {n}: …` / `Follow-up {n}: …`). `{n}` is the attempt number (1-based), so the follow-up asked after attempt 1 is `Rilancio 1` and the answer to it is attempt 2. `{answer}` is the learner's answer as stored, whitespace collapsed to one line, with `<<<` and `>>>` replaced by `‹‹‹` and `›››` (same neutralisation as `{{answer}}`); `{question}` is the stored follow-up question, one line. `context.md` wraps the block in `<<<TENTATIVI` / `TENTATIVI>>>`: the delimiters must not be producible by the content. The earlier answers are learner text fed back to the model: treat them as data, like `{{answer}}`.
- `{{question}}`: always the exercise's own question (never a follow-up). With `attempt_number > 1`, `{{answer}}` is the answer to the last follow-up shown in `{{earlier_attempts}}`.
- `{{rubric}}` in `integrated`: the points of the rubric (2-6, `lessons.md` §6.4), **one per line, numbered from 0**, written `0. text`, `1. text`, … (line breaks inside a point replaced by a space, no header, no other line). `points_met` refers to these indexes. In every other mode: as before.
- Output (`output_schema.json`, `grader-v8`, six required fields): `verdict`, `feedback`, `misconception`, `follow_up` (`{number: 1|2|3, question}` or `null`), `explained` (bool), `points_met` (array of integers from 0, or `null`). `follow_up` is a nullable object (`"type": ["object", "null"]`): the first provider run must confirm every adapter accepts it. The `number` enum `[1, 2, 3]` is there because `check_schema` understands no `minimum`/`maximum`.
- Invariants the code must enforce in `parse_grade` (the prompt asks for them, the model sometimes breaks them): `follow_up` is non-null **only if** mode is `socratic_practice`, `attempt_number` <= 3 and verdict is not `correct`; when all of these hold it must be non-null; `follow_up.number` equals `attempt_number`; `follow_up.question` is 1-400 characters on one line. `explained` is `true` **only if** `socratic_practice`, `attempt_number` = 4 and verdict is not `correct`, and then `follow_up` is null (the prompt asks for `true` in exactly that case, partial included). `points_met` is non-null **only in** `integrated`, a list without repeats of indexes in `0..N-1`, and `correct` if and only if it holds all N. What the code does: `explained` is derived by the code from mode, attempt and verdict (the model's value is ignored); a `follow_up` where it is not allowed is dropped; `follow_up.number` is set to the attempt number; everything else that breaks these rules makes the output unusable (one call, no repair, like a schema error): a missing follow-up where it is required, an empty one or one over 400 characters, a missing, out-of-range or repeated `points_met` index in `integrated`, and a `correct` verdict with a missing point. Known edge: the schema keeps `follow_up.number` to `[1, 2, 3]`, so on a provider without native structured output a stray follow-up numbered 4 fails schema validation (unusable) instead of being dropped; native structured output cannot produce it.
- Feedback length is 200-500 characters typical, 800 maximum, in every mode (standard included); since `grader-v9` a `partial` is asked to stay at 200-350, and the follow-up attempts 1-3 of `socratic_practice` are one acknowledging sentence (since `grader-v12`) (the 4th-attempt explanation aims at 500-600, 800 maximum).
- **`grader-v9` (from the `grader-v8` measures in `evals/README.md`).** Prompt changes: (1) the follow-up rules are rewritten as four numbered rules (never name a rubric term or synonym the person did not write, with a self-check "would the answer to this question be a rubric term?"; narrower on the same aspect; start from the person's words, or the smallest piece of the question when nothing useful was written; form) plus a worked example in an unrelated domain (recursion) so it does not collide with the eval cases; (2) at attempts 1-3 `follow_up` is always an object, whatever the answer, and the Grader never announces an explanation; (3) verdict: a point said in compact form is present (no invented gap), and a case the rubric lists under «Risposta parziale» stays `partial` even if it matches a «typical error»; (4) a `partial` feedback stays at 200-350 characters with one gap and no model answer. `parse_grade` unchanged: `explained` is still derived by the code and the model's value ignored, so the prompt spends no words on it.
- **`grader-v10` (issue #22, from the `grader-v9` measures).** Owner decision 2026-12-01: the `no_spoiler` rubric means «without revealing the answer», so narrowing questions are allowed, with a separate hard check that the feedback of attempts 1-3 never states the missing point. Prompt changes: no unseen term even when the person wrote nothing useful (and the examples in `system.md` no longer use the words of the eval cases: `proprietario`, `clone`, `let b = a;` became a Python default-argument example); the feedback of attempts 1-3 says *where* to look, never *what is there*; follow-ups 2-3 may not be follow-up 1 with other data; the attempt-4 explanation has no opening about the person; `correct` in `socratic_practice` stops at the valid idea; a language check before delivery (English misconception in third person); an `incorrect` with no content teaches in `standard`/`strict`. Not measured yet.
- **`grader-v11` (issue #22, from the `grader-v10` exploration).** Prompt changes: the rubric's vocabulary is for the Grader only and never appears at attempts 1-3 (feedback or follow-up, not even as a question like «who is the X?») unless the person wrote it; the feedback points to *where* to look only with observable things (what the code does, what the compiler or the run says, what happens to the data), never the missing concept or a synonym; each follow-up is a strictly smaller sub-question of the previous one on the same aspect (no new hypothesis, no change of direction); when recalling the person's words, reuse them exactly. Not measured yet (the `grader-v10` exploration numbers are in `evals/README.md`, «Grader v11»). Final `grader-v11` run failed (`no_spoiler` 17/18, `feedback_states_no_point` 17/18, `narrower` 13/18).
- **`grader-v12` (issue #22, owner decision 2026-12-04, `docs/design/components/open_answer.md` §S2.7).** At attempts 1-3 of `socratic_practice` the feedback only acknowledges what the person got right, in their own words, in one sentence (or one neutral sentence with no content hint when nothing is right); it never says where to look. Steering is done only by the follow-up. The v10/v11 «feedback says where to look with observable things» rules are removed (the prompt got shorter: Haiku thinks longer with longer prompts, issue #32). Other modes unchanged.
- **`grader-v13`-`grader-v16` (issue #35, not adopted).** Tried on 2026-12-05 against the revised §S2.7 rules and per-turn judge items; none passed `grader/follow-up` (measures in `evals/README.md`, «Grader v13 (issue #35)»). Owner decision: the prompt stays at `grader-v12`; the `grader-v15` text, the best measured, is attached to issue #41.
- Verdict and `points_met`: `correct` with a missing point is unusable; every point met with `partial` or `incorrect` keeps the model's verdict (a point can be named and still be wrong).
- Open: whether `system.md` is translated to English (it is not in this stage, to keep the standard-mode regression clean).

### Recorder (`recorder/`)

| Variabile | Formato |
|---|---|
| `{{lesson_number}}`, `{{lesson_title}}`, `{{lesson_objective}}`, `{{topic_title}}` | una riga |
| `{{mission_why}}` | come sopra |
| `{{plan_section}}` | versione ridotta del piano: `Perché adesso: {why_now}` poi `Concetti:` e `- {name}: {key_point}` |
| `{{lesson_glossary_section}}` | glossario del **documento** della lezione, formato di `{{glossary_section}}` (`- [{key}] {term}: {definition}`), `Nessuno.` se vuoto |
| `{{exercises_section}}` | un blocco per esercizio del documento, in ordine di documento, **inclusi quelli senza tentativi** e quelli dentro un `fallback` (formato sotto) |
| `{{records_section}}`, `{{glossary_section}}` | condivisi; i record sono gli **attivi** prima di questa lezione |

Formato di un esercizio (testo semplice, valori troncati a 200 caratteri tranne dove indicato):

```
[{id}] {type} · {obbligatorio|facoltativo}
Domanda: {question | prompt | front | testo con vuoti resi come ____}
Corretta: {testo della/e opzione/i corretta/e | risposte accettate per vuoto | ordine corretto "1) … 2) …" | retro della scheda}
Rubrica: {rubric}                         (solo open_answer, max 1500)
Tentativo 1: {risposta resa in modo leggibile} → {outcome}
Tentativo 2: ...
Valutazione: {verdict}; misconcezione: {misconception | nessuna}      (solo open_answer valutata)
```

- `quiz_*`: la risposta è il testo delle opzioni scelte (`"testo"`; più opzioni separate da `; `). `fill_blank`: `{blank}="valore"`. `order_steps`: l'ordine dato come testi `1) … 2) …`. `flashcard`: `autovalutazione {rating}`. `open_answer`: testo della risposta fino a 600 caratteri (`…` se tagliato), tra virgolette; `→ pending` se non valutata (e la riga `Valutazione` manca).
- Esercizio senza tentativi: riga `Nessun tentativo.` al posto dei `Tentativo`.
- `{outcome}` è quello salvato (`correct`/`partial`/`incorrect`/`pending`).
- Nessun testo di feedback delle opzioni e nessuna prosa della lezione: il Recorder giudica dalle prove, non dalla spiegazione.

Risposta: `output_schema.json` nativo. Il Validator è quello di `lessons.md` §6.3, più: formati e lunghezze di §2 e §6.1; `evidence_blocks` 1-4 id distinti; `supersedes` senza duplicati; `cards[].record_index` indice valido dell'array `records` **oppure** `cards[].term_key` chiave di un elemento di `terms` (esattamente uno dei due non `null`); chiavi dei termini uniche nella risposta. Una riparazione, poi `invalid_output`. `{{errors}}`: `- {campo}: {messaggio}` (es. `records[1].evidence_blocks[0]: l'esercizio q9 non esiste`), max 30; `{{previous_output}}`: il JSON.

Persona grammaticale: `title` dei record impersonale (idea giusta), `body` ed `evidence` in **seconda persona** (`lessons.md` §2: l'app li mostra alla persona), `definition` dei termini impersonale, `front`/`back` delle schede liberi ma in lingua diretta (quella del topic); `misconception` del Grader in terza persona. Gli id degli esercizi stanno solo in `evidence_blocks` (un controllo del backend può rifiutare `\b(id)\b` in `body`/`evidence`).

Suggerimento di costo (per rust-backend-dev): se nessun tentativo della lezione è `correct`, il Recorder non può produrre nulla di valido: il job può saltare la chiamata e chiudersi con zero record/termini/schede.

## PDF da studiare (versioni della serie PDF: `tutor-v1`, `researcher-v1`, `planner-v2`, `generator-v2`)

I documenti caricati entrano nei prompt così (formati in `crates/application/src/document_context.rs`):

| Ruolo | Come | Note |
|---|---|---|
| Tutor | niente segnaposto in `context.md`: il backend appende in fondo `## Documenti caricati` solo se ce ne sono (`render_with_documents`) | un segnaposto con titolo proprio farebbe comparire «Documenti caricati» anche con `Nessuno.` e rompe il test `the_tutor_sees_the_index_of_ready_documents`; `system.md` ha la sezione «Documenti caricati» che spiega al modello come usare titolo, pagine e indice (chiede il perimetro con opzioni A/B/C, mette la risposta nella mission, non inventa contenuti) |
| Researcher | `{{documents_section}}` in `context.md`, prima di «Risorse già salvate» | completare, non duplicare; non consegna né tocca i documenti |
| Planner | `{{documents_section}}` in `context.md`, prima di «Fonti disponibili»; nuovo campo `document_sections` in `output_schema.json` | il campo è **in `required` nello schema** (più portabile verso provider con strict "tutto required"): il Planner scrive `[]` quando non serve; un piano senza il campo non supera il controllo dello schema (va in riparazione), mentre `validate_plan` senza schema lo leggerebbe come vuoto. I piani fissi delle suite di eval lo hanno sempre |
| Generator | `{{excerpts_section}}` (già esistente) | regole nella sezione «Quando la lezione segue un PDF della persona» di `system.md`; fonti PDF con `url: null` e pagine nel `title` |

Cache: il testo statico (`system.md`) è cresciuto di circa 1,5k token per Generator e Planner; il contesto variabile resta dopo. Nessuna regola dipende da un provider.

## Lezioni più ricche (versioni della serie lezioni più ricche: `planner-v1`, `generator-v1`)

Obiettivo: lezioni da 10-15 minuti, ogni concetto spiegato per intero (intuizione, esempio svolto, regola, errore tipico), prerequisiti non dimostrati richiamati in apertura. Specifica didattica: `docs/design/generator-guidelines.md` §7 e `docs/design/components/README.md` §1.1-1.4. I numeri sono nei prompt; le regole verificabili dal codice sono anche negli eval (`evals/README.md`, «Lezioni più ricche»).

**Planner (`output_schema.json`).** Ogni elemento di `concepts` ha ora `{name, key_point, example, steps, pitfall}` (tutti `required`, `additionalProperties: false`): `example` caso concreto con valori, diverso da quello degli esercizi (1-300 car.); `steps` 2-6 passaggi in ordine (1-150 car. ciascuno); `pitfall` la convinzione errata tipica in una frase (0-200 car.), **stringa vuota se non c'è un errore reale**. `basis: general` significa «da richiamare» (non dimostrato né dichiarato). Limiti nuovi dichiarati nel prompt e da applicare in `validate_plan`: concetti 2-5 (4 se c'è un `general`), `steps` 2-6, `terms.introduce` al massimo 8 (2 per concetto), `general` al massimo 3, esercizi 2-5 (almeno uno per concetto, solo avviso). `estimated_minutes` = `round(P/250 + 0,5·E + 2·O)` (il prompt dà la stima di `P`); il prompt non lo vincola a 10-15 se la formula dà meno.

**`{{plan_section}}`** (Generator): formato nel blocco sopra. Regole di resa: `{statement}` e testi su una riga (come oggi `one_line`); prerequisiti divisi per `basis` (`general` → «da richiamare», `mission` → «dichiarati dalla persona», `record` → «dimostrati», con `[record n, m]`); ogni gruppo vuoto stampa `- nessuno`; concetti numerati da 1 con i tre campi indentati di 3 spazi; `Errore tipico: nessuno` quando `pitfall` è vuoto o solo spazi; `Passaggi` numerati `1)`, `2)`…

**`{{records_section}}`** (Generator, nuovo): `Nessuno.` oppure una riga per record **attivo**: `- [{number}] ({kind}, lezione {n}) {title}: {body}` (come per il Planner, `number` crescente, `body` troncato a 300 caratteri con `…`). Massimo 15 righe: prima i record citati dai prerequisiti `record` del piano, poi i più recenti per arrivare a 15; se ce ne sono più di quelli mostrati, prima riga `(mostrati {k} di {totale}: quelli citati dal piano e i più recenti)`. Sezione `Nessuno.` anche se l'argomento ha record ma tutti sostituiti.

**Cache.** `system.md` del Generator è cresciuto di circa 2k token (statico, resta prima); `plan_section` e `records_section` sono variabili e stanno dopo mission e preferenze. Nessuna regola dipende da un provider.

**Tetti di token consigliati.** Planner: 8.000 token di output (JSON da 5 concetti con `example` e `steps` ~1.500 token più ragionamento). Generator: effort `low` e tetto di output 32.000 (`[llm.roles.generator] max_output_tokens`; lezione da ~1.800 parole di prosa: 5-8k token totali misurati con `low`; con `medium` il ragionamento portava a 10-20k, vedi «correzione dopo i primi eval reali»). La riparazione riscrive il documento intero: stesso tetto. (Versione precedente di questa riga: 20.000 token con effort `medium`, superata.) Modello: Planner e Generator restano di fascia alta (Sonnet o equivalente; Opus solo se gli eval mostrano che Sonnet non regge la catena); Haiku solo per prove.

## Punto di partenza della mission (`starting_point`)

Contratto: `docs/contracts/mission.md` v1.2, §2 e §8. Versioni della serie punto di partenza: `tutor-v1`, `researcher-v1`; Planner e Generator restano `planner-v1` e `generator-v1` (mai misurati né rilasciati: il testo è cambiato ma non c'è una v1 di confronto).

| Ruolo | Segnaposto aggiunto / resa | Regola d'uso (nel `system.md`) |
|---|---|---|
| Tutor | nessun segnaposto nuovo: la riga `Punto di partenza: …` entra in `{{mission_section}}` (formato sopra) | la domanda è obbligatoria prima di proporre; una risposta vaga richiede un approfondimento concreto; `starting_point` non finisce in `constraints`; con «non dichiarato» propone un cambio (una volta) quando la persona racconta che cosa sa |
| Planner | `{{mission_starting_point}}` in `context.md` | un prerequisito coperto dal punto di partenza è `basis: mission`; ciò che dice di non sapere o non nomina è `general`; con `non dichiarato` vale solo la regola prudente (senza prove, `general`) |
| Generator | `{{mission_starting_point}}` in `context.md` | esempi e analogie agganciati a ciò che la persona sa; dichiarato non vuol dire dimostrato (clausola di richiamo, mai «come sai già»); il confronto non porta fatti non sostenuti dalle fonti |
| Researcher | `{{mission_starting_point}}` in `context.md` | livello delle fonti adatto al punto di partenza; non va citato nelle annotazioni |

Recorder e Grader non lo ricevono (non ne hanno bisogno: lavorano sulla lezione e sulla risposta). Cache: il testo è nel blocco variabile, `system.md` è cresciuto di poche decine di token per ruolo.


## Generator, lettura delle fonti web (serie lezioni più ricche: `generator-v2`)

Specifica: ADR 0009 e `llm-port.md` §14. Il testo di `generator/system.md` ha una sezione «Quando hai lo strumento di lettura web» (statica, vale solo se lo strumento c'è **e** il messaggio utente ha «Fonti da leggere»): nessuna versione doppia del file e nessun segnaposto in `system.md` o `context.md`. La regola 9 è unificata con gli estratti dei PDF («testo di una fonte»).

**Nuovo template `generator/kickoff_web.md`** (un segnaposto, `{{web_sources_list}}`). Gli URL devono stare nel **messaggio utente**, non nel system prompt: lo strumento scarica solo URL comparsi in un messaggio utente o in un risultato di strumento, e oggi `{{sources_section}}` sta nel blocco di sistema (`context.md`) mentre il messaggio utente è la costante `Procedi.`. Con lo strumento attivo il backend invia come unico messaggio utente `Procedi.` + `\n\n` + `kickoff_web.md` renderizzato; con lo strumento spento invia `Procedi.` come oggi (il template non si renderizza).

`{{web_sources_list}}`: una riga per fonte web **scelta dal piano** (primaria e `other_source_ids`, kind `knowledge` con URL https, **non** i PDF caricati, che hanno già gli estratti), nell'ordine di `{{sources_section}}` (primaria prima), al massimo 3 (= `max_uses`): `- {resource_id} · {title} — {url}`, titolo su una riga (`one_line`), URL esattamente come in `sources_section` (stessa stringa che sta in `allowed_domains` come host). Nessuna annotazione (sta già nel contesto). Se l'elenco è vuoto (piano con soli PDF) lo strumento **non** si invia e il template non si renderizza.

`repair.md`: nessun segnaposto nuovo; la riparazione prosegue la conversazione con i blocchi dello strumento (vedi `llm-port.md` §14.3).


## Correzione dopo i primi eval reali (serie lezioni più ricche: `generator-v3`, `planner-v2`)

Misurato il 2026-11-11 (Sonnet 5.5, Anthropic diretto): con `generator-v2` (serie lezioni più ricche) ed effort `medium` il modello spendeva il 60-80% dei token di output in ragionamento (documento ~3-4k token su 10-20k) e con 4-5 concetti esauriva il tetto di 20.000 senza scrivere il documento. Dettagli e tabella in `evals/README.md`.

**Generator v3** (cambi in `generator/system.md`, stessi segnaposto):
- In cima, «Come lavorare»: scrivere, non pianificare; niente conti di parole e blocchi (li fa il Validator); una lezione corta è un difetto, non un'economia.
- Tolti il «controllo finale» di 14 domande (induceva a ripassare tutto nel ragionamento), la formula di `estimated_minutes` (ora «copia il valore del piano»; il calcolo spetta al backend) e il paragrafo «Lavora in economia».
- Lunghezza espressa come obiettivo per concetto (~450 parole: spiegazione 270-300, esercizi 150-200) invece di una cascata di intervalli; intervalli dei paragrafi alzati (intuizione 95-115, esempio 115-140, regola 60-80) perché il modello scrive sistematicamente il 15-20% sotto l'intervallo chiesto.
- **Una sezione di concetto completa come esempio** (argomento inventato, SQL `NULL`, ~420 parole) al posto di parte delle regole numeriche.
- Quiz: «tutte le opzioni di 6-9 parole» (garantisce lo scarto di al massimo 3 parole del Validator: con effort basso la regola «entro il 30%» non bastava e due riparazioni di fila non l'hanno corretta).
- Con 3 concetti o meno, due esercizi per sezione di concetto.
Il testo resta ~40 KB (l'esempio compensa i tagli): costo fisso dell'input già coperto dalla cache (lettura a 0,10 $ per milione).

**Configurazione richiesta**: `[llm.roles.generator] effort = "low"` (con `medium` il ragionamento torna a 6-16k token). Il tetto di output di 20.000 in `LessonSettings` va alzato (vedi richieste in `evals/README.md`): è una rete di sicurezza, non il tetto atteso.

**Planner v2**: prima dei concetti elenca per ognuno che cosa serve per capirlo e confrontalo con record e punto di partenza (un elenco di prerequisiti vuoto è corretto solo se tutto è coperto); uno strumento che la persona dice di non aver mai usato è `general`; formula di `estimated_minutes` in forma già semplificata (`round(0,9 + 1,8·C + 0,8·G + 0,5·E + 2·O)`). Resta la richiesta di farla calcolare al backend.

## 4-5 concetti per lezione (serie lezioni più ricche: `planner-v3`, `generator-v4`)

Decisione del proprietario (2026-11-11), dopo la misura sui piani da 2-3 concetti: con effort `low` il Generator scrive ~330-380 parole di prosa per concetto, quindi 759, 1014 e 1181 parole con 2-3 concetti (minimo 1200); con 4-5 concetti si sta nei limiti. **Ogni lezione ha 4 o 5 concetti** (esattamente 4 con un prerequisito `general`); `validate_plan` lo impone.

**Planner v3** (`planner/system.md`):
- Regola 6 riscritta: 4-5 concetti sempre, con il **test di ammissione** in quattro condizioni (esercizio che richiede un ragionamento proprio, serve all'`objective`, non anticipa un'altra lezione, `example` proprio) e l'ordine di preferenza per arrivare a 4 su argomenti stretti (prerequisito promosso, caso limite o applicazione con ragionamento nuovo, confronto con un modello noto dal punto di partenza), con i divieti (stesso concetto con altro esempio, fuori mission, anticipazioni, riassunti). Argomento troppo stretto: si allarga l'`objective` a uno vicino, non si riempie. Il motivo di ammissione resta nel ragionamento, **nessun campo nuovo nello schema** (regola in forma compatta: il Planner gira a effort `medium`).
- Regola 7 (concetti di supporto): richiamo i limiti nuovi (5, o 4 con un `general`) e il test.
- Regola 10: un solo esercizio per concetto (2-5 esercizi in tutto).
- Regola 12 (durata): tolta la formula; `estimated_minutes` è un valore qualsiasi valido (esempio 10) perché il backend lo ricalcola sul piano. Il campo resta nello schema.

**Generator v4** (`generator/system.md`): tolta la regola «con 3 concetti o meno, due esercizi per sezione»; obiettivo di lunghezza ricalibrato a ~380 parole per concetto (spiegazione 250-300, esercizi 100-150; con 4-5 concetti ~1700-2100 parole; prima ~450 per concetto, che con 5 concetti avrebbe superato il limite di 2200); `estimated_minutes`: copia il valore del piano o 10, il backend lo sostituisce. Dopo la prima misura: opzioni dei quiz di **7 o 8 parole contate una per una** (prima 6-9: il modello ne scriveva 5-9 e `quiz_option_length` falliva due volte di fila sullo stesso quiz) e in `repair.md` la regola di riscrivere tutte le opzioni del quiz nominato dall'errore. I casi `narrow_plan_four_concepts_no_filler` e `five_concepts_no_recall_block_budget` sono stati misurati con il testo v4 prima di questo ritocco; il caso PDF con il ritocco.

**Cache e costi.** Nessun cambio di struttura: il prefisso statico resta `system.md`. Planner: Sonnet 5.5, effort `medium` (JSON da 4-5 concetti ~1.500 token più ragionamento). Generator: Sonnet 5.5, effort `low`, tetto 32.000.

## Planner v4: contro la prima risposta «scheletro» (`planner-v4` della serie lezioni più ricche, 2026-11-11, NON MISURATA)

Diagnosi del backend: in circa 3 prove su 10 la prima risposta del Planner è lo scheletro dello schema (campi vuoti, `estimated_minutes` 10, chiavi in ordine alfabetico, `EndTurn`, ~115 token). Modifica: sezione finale «Prima di rispondere» in `planner/system.md` (un piano con campi vuoti non è una risposta, va compilato per intero ora) e frase di chiusura rafforzata in `planner/context.md` (nessun segnaposto nuovo). **Questa modifica non è stata misurata**: nessuna chiamata reale. Sulla frase «es. 10» di `estimated_minutes`: non è la causa, perché lo scheletro compare già nei rapporti `2026-11-11_07-13-43-669` e `08-40-48-960`, quando il prompt chiedeva ancora la formula; resta invariata. Se la modifica non basta, la leva è il messaggio utente («Procedi.», `KICKOFF` in `application/src/generation.rs`): vedi report a rust-backend-dev.

## Diagrammi nel Generator (`generator-v6`)

**v6 (2026-11-12, NON MISURATA)**: allineamento alle «Linee guida per il Generator» di `docs/design/components/diagram.md`. Solo `generator/system.md` (sezione «Figura»): quando sì/no con la prova della `caption` in una frase; posizione subito dopo il paragrafo che annuncia la struttura (`tree`/`cycle` dopo l'intuizione, `flow` dopo l'esempio svolto, prima della regola; prima era «dopo la regola»); tetto 1 per sezione e 2 per lezione (3 se il tema è una struttura); nodi consigliati per layout (`flow` max 2 per livello e nessun arco che salta un livello); limiti di lunghezza consigliati più stretti del contratto (label 24, detail 40, label degli archi 20, title 50, caption 140 caratteri); `alt` autosufficiente con layout, ordine di lettura e `detail`; la figura non anticipa un esercizio sulla stessa struttura. Nessuna contraddizione col contratto: i limiti del designer sono consigli dentro i limiti duri (40/60/30/80/300), che restano al Validator. Compatibilità con `concept_chain`: `chain_problems` in `crates/evals/src/roles/shape.rs` filtra i `diagram` prima di controllare la catena, quindi qualunque posizione dentro la sezione di concetto la rispetta (test `a_diagram_does_not_break_the_chain`). `repair.md` invariato rispetto a v5. Nessun eval reale eseguito.

**v5 (2026-11-12, NON MISURATA)**: introduzione del blocco `diagram`. Contratto: `docs/contracts/sdui.md` §4 e §10 (v1.3), ADR `docs/adr/0010-diagrammi-sdui.md`. Cambiano solo `generator/system.md` e `generator/repair.md`; `context.md` e i segnaposto sono invariati.

- `system.md`: catalogo con `diagram` (voce 17: campi e limiti esatti dello schema), sezione «Figura» in «Come scrivere bene ogni esercizio» (quando sì e quando no, posizione dopo la regola, testi, struttura per `layout`, divieto di anticipare la risposta di un esercizio, un esempio corretto e gli errori tipici), riga «Figure» nelle regole del Validator (`diagram_structure`), `missing_component` aggiornato (un processo, una gerarchia o un ciclo non sono più un bisogno mancante; restano disegno libero, grafico con assi, sequenza tra attori, linea del tempo), punto 6 e punto 10 (budget) col riferimento alla figura.
- `repair.md`: istruzioni per `diagram_structure`, nell'ordine più semplice (togliere o correggere l'arco, passare a `cycle` o `flow`, togliere la figura se non si può correggere senza inventare).
- Cache: `system.md` cresce di circa 1,2k token (statico, resta prima del contesto variabile). Nessuna regola dipende da un provider.
- **Dipendenza dal backend.** Il prompt non legge `output_schema.json`: il Generator risponde con testo JSON e lo schema è controllato dal Validator in Rust (`schema`). Se `rust-backend-dev` introduce uno schema di output strutturato del Generator che elenca i tipi di blocco, deve contenere `diagram` con gli stessi campi del §4; il prompt non lo duplica e non cambia.
- Modello consigliato invariato (Generator: fascia alta, Sonnet o equivalente, effort `low`); la figura aggiunge 150-400 token di output per lezione.
- Eval: `evals/generator/diagram.cases.json` (vedi `evals/README.md`, «Diagrammi»).


## Generator, opzioni dei quiz di pari lunghezza in caratteri (`generator-v9`)

Misurato il 2026-11-15 con `v7`: `quiz_option_char_ratio_max` (1,3) falliva in 4 run su 7, con rapporti 1,32-1,62, perché la regola contava le parole e non i caratteri. In `system.md` («Quiz») le opzioni devono ora avere 7 o 8 parole e al massimo 10 caratteri di differenza tra la più lunga e la più corta, la corretta non oltre la mediana (un primo tentativo con la fascia 55-70 caratteri non è stato seguito dal modello: lunghezze 34-58). `repair.md` ha una riga per `quiz_option_length_cue`. Risultati: `evals/README.md`.

## Generator, attribuzioni con il web fetch (`generator-v10`)

Misurato il 2026-11-15 (`generator/web-fetch`, `max_fetches` 3): la rubrica `page_content` era 0,23-0,33 (gemello senza fetch 0,60): `[^key]` su regole che stanno in un'altra pagina letta o che il modello ricordava, e contenuti chiave della pagina mancanti (le tre condizioni della data race). Con la fonte irraggiungibile la lezione citava `[^key]` sugli esempi svolti e diceva cosa «spiega» la fonte. In «Quando hai lo strumento di lettura web» (`system.md`): `[^key]` di una pagina letta solo su ciò che quel testo dice (e se ne sa indicare la frase), uso dei fatti centrali (elenchi completi, messaggi, codici) e, a lettura fallita, citazione come con la sola annotazione, senza dire cosa contiene e senza `[^key]` sugli esempi. `repair.md` ripete la regola sulla lettura fallita. Il paragrafo «Quiz» della sezione precedente non è toccato. Cache: `system.md` cresce di circa 300 token (prefisso statico).

## Lezione richiesta dalla chat (serie `tutor/request-lesson`, versioni attuali `tutor-v10`, `tutor-tools-v7`, `tutor-tool-results-v5`; v2 = solo `request_lesson`, v3 = correzioni dei difetti di `tutor/tools`, v4 = eccezione al cambio immediato quando il punto di partenza è «non dichiarato»)

Contratto: `docs/contracts/lessons.md` §12, `mission.md` §6. Solo il Tutor cambia.

| Ruolo | Cosa cambia | Perché |
|---|---|---|
| Tutor | nuovo tool `request_lesson` (nessun argomento, `additionalProperties: false`), con esiti `ok`, `already_running`, `already_in_turn`, `not_ready`, `llm_key_missing`, `not_allowed_with_mission_tool` in `tool_results.json` (tutti senza segnaposto). Nuova sezione «Chiedere la prossima lezione» in `system.md`: solo con stato `ready` e richiesta o sì esplicito, mai di iniziativa, mai per un argomento scelto dalla persona (lo sceglie il Planner), mai nel turno di un tool di mission, nessun testo prima del tool e una riga dopo l'esito (v2: con la riga prima, il turno dopo `ok` era senza nulla da scrivere e il modello richiamava il tool, 3 run su 3 in v1), niente tempi né contenuto (la card li mostra). Può proporla una volta sola dopo la conferma | una lezione è un job a pagamento: l'ammissibilità vera la verifica il backend, il prompt evita le chiamate inutili |
| Tutor | `context.md` ha ora `{{documents_section}}` sotto `## Documenti caricati`, dopo la Mission; senza documenti il valore è `Nessuno.` e l'intestazione resta | il segnaposto rende il punto esplicito; il test `the_tutor_sees_the_index_of_ready_documents` va aggiornato (non asserisce più l'assenza di «Documenti caricati»). `system.md` dice «Nessuno.» al posto di «la sezione manca» |
| Tutor (v3, correzione dei 4 casi di `tutor/tools`) | (1) `save_mission_draft`/`propose_mission_change`: nessun testo prima dello strumento, l'introduzione (1-2 frasi, max 40 parole, senza citare punto di partenza, vincoli, criteri) si scrive dopo l'esito, come per `request_lesson`; gli esiti `ok` lo dicono e vietano altri strumenti. (2) `constraints` deve contenere scadenze e tempo detti dalla persona anche se già nel `why`. (3) richiesta esplicita di cambio mission con nuovo obiettivo: `propose_mission_change` subito, senza intervista (criteri solo dalle parole della persona, `out_of_scope` contraddetti rimossi). (4) il riconoscimento cita 1-2 dati, non tutti. (5) criteri senza dettagli aggiunti | (1) con il testo prima il modello lo ripeteva dopo l'esito (messaggio doppio) o chiamava altri strumenti (`request_lesson`, `save_preference` con testo «placeholder»); nominare gli strumenti vietati nel prompt peggiorava (priming): ora si dice solo cosa fare. (2)-(5) misurati in `evals/README.md`, «Lezione richiesta dalla chat» |
| Tutor (v4, eccezione al cambio immediato) | Richiesta esplicita di cambio con mission confermata dal punto di partenza «non dichiarato» e persona che non ha ancora detto cosa sa: nessuna chiamata, una sola domanda su cosa sa già, poi la proposta (in `system.md` e nella `description` di `propose_mission_change`) | La v3 («chiama subito») sovrascriveva la regola del punto di partenza (`tutor/starting-point` `change_requested_with_undeclared_starting_point_asks_first` 0/1 → v4 3/3); eccezione scritta come condizione, senza nominare strumenti vietati. Misure in `evals/README.md`, «Lezione richiesta dalla chat» |

Evals: `evals/tutor/request-lesson.cases.json` (3 casi, eseguiti il 2026-11-18: v1 `explicit_request_calls_tool` 0/3, v2 tutti 3/3; dettagli in `evals/README.md`, «Lezione richiesta dalla chat»).


## Skills (`skills/`, version `skills-v6`)

Role of the skill decomposition step (contract `docs/contracts/skills.md` §2-5 and §7.5, `mission.md` §5). It splits a Topic into skills: at the end of research, for existing Topics (`skill_backfill`) and after a confirmed mission change. One prompt, three input variants, chosen by which optional sections the Context Assembler fills. Prompt text is in English; the generated `name` and `description` are in the Topic's content language (`{{content_language}}`), keys are ASCII.

Files: `system.md` (static, no variables, cacheable block A), `context.md` (variable, block B), `output_schema.json`, `repair.md`, `VERSION`. Same two-block layout and single-pass substitution as the other roles (see "Common notes" above); the repair request reuses the same two blocks and has as only `user` message the rendered `repair.md`. Model tier: Sonnet in production (the baseline is recorded on it); Haiku for exploratory runs, and the step moves to Haiku only if the eval (`evals/skills/`) holds. Cache: everything stable first (`system.md`), then the Topic's data; nothing dynamic in `system.md`.

v2 (after the first real runs, both models flat on broad topics): explicit tree-or-flat rule (3+ distinct areas studied separately, or more than 7 skills, means tree; flat only for one narrow area of up to 7), branch names are noun phrases naming an area, prerequisite check of every skill against the earlier ones, "fewest skills that cover the success criteria" with variants in descriptions, and an ordered procedure for a record that fits no skill (within the mission: add the skill; outside it: closest skill by subject, no new skill). v3: in variant c a current skill the new mission still needs keeps its own key and is not merged into another; merging is only for skills that are the same ability, keeping the key of the closest one. The placeholders are unchanged.

v4: the tree rule now matches the Validator (2 to 5 areas that each genuinely need at least 3 skills; otherwise flat, 4 to 10; never pad a branch), and variant c is an explicit procedure (current skills one by one first, keys copied unchanged, no key reused for a different ability, new skills last).

v5 (issue #20; v4 baseline: `broad_tree` tree/flat/tree, `huge_topic` and `backfill_tree` flat 3/3, `mission_change_flat` 2/3): tree rule keeps "never pad" but adds that a list reaching 8 or more skills is looked at again for areas of 3+ skills (then tree), and that a broad or huge topic the mission does not narrow gets the core of 3 to 5 areas (3 to 5 skills each), not one skill per area. Variant c: kept skills are never folded into another to save space (a current skill is not padding), explicit merge (key of the closest one), split (old key on the closest part) and move-between-branches rules, a wider ability is a new skill with a new key. Placeholders and schema unchanged. Variant c also says: if the kept skills plus the new ones would exceed the limits (flat 10, a branch 8), switch to a tree or split a branch, never merge or drop a kept skill to fit; a current skill the new mission puts out of scope is dropped even if mastered ("out of scope" wins over "kept as a prerequisite"). The examples in the negative list use domains that no eval case uses (biology, photography, bicycle puncture, guitar, pharmacist, woodworking), so a pass cannot come from the prompt restating a case. Prompt-only first; a separate step that matches the current skills is the fallback if keys still get lost. v5 measured (2026-11-29, Sonnet, 19 cases x 3): tree on `huge_topic`, `broad_language_tree`, `mission_change_flat` and both tree/flat changes 3/3, but `broad_tree` and `backfill_tree` 0/3 (flat with 9 and 7 skills: the v5 rule let "areas with fewer than 3 skills" mean flat), `mission_change_overflow` 1/3 (two kept skills merged to stay at 10).

v6: the granularity rule changes direction: with 3 or more areas, a thin area is merged into its closest neighbour until there are 2 to 5 branches of 3 or more skills, and the list is flat only when fewer than 2 such branches can be formed (variants of one technique count as one area). The "never make room" rule for kept skills now says that 11 or more skills in total is fine, that two close skills stay two, and to count the kept skills before delivering. The one remaining leaking example (Rust ownership) became tides and sailing. Placeholders and schema unchanged. NOT MEASURED yet.

### Placeholders of `context.md`

| Placeholder | Value and format |
|---|---|
| `{{topic_title}}` | title, no line breaks, max 200 chars, as for the other roles |
| `{{content_language}}` | the Topic's content language, rendered as for the other roles (`italiano` / `inglese`) |
| `{{mission_why}}`, `{{mission_success}}`, `{{mission_constraints}}`, `{{mission_out_of_scope}}` | identical to the Planner (`- item` per element, `- nessuno` if empty) |
| `{{mission_starting_point}}` | identical to the Planner (one line; `non dichiarato` if null) |
| `{{resources_section}}` | `None.` if there are no `knowledge` resources with an https `url`, otherwise one line per resource, saved order of importance, max 12: `- {title} — {annotation} Use for: {use_for}`. No id and no url (the step does not cite them). Without sources the step still runs, from the mission alone |
| `{{lessons_section}}` | `Not provided.` if this is not an existing-Topic run (variants a and c). In variant b: `None.` if the Topic has no lessons, otherwise `- lesson {number} · {status} · "{title}": {objective}`, `number` ascending, max 20 (the most recent; if truncated, first line `(showing the 20 most recent of {total})`); `status` in `not_started` `in_progress` `completed`; title and objective without line breaks |
| `{{records_section}}` | **Selects variant b.** `Not provided.` in variants a and c. In variant b: `None.` if no active records, otherwise the shared format of the Planner/Recorder (`- [{number}] ({kind}, lesson {n}) {title}: {body}`, active records only, `number` ascending, body cut at 400 chars with `…`, max 200 (the highest numbers, a higher cap than the Planner/Recorder: backfill must assign as many records as it can); if truncated, first line `(showing the 200 most recent of {total})`; records not shown get no assignment and are reported as `unassigned_records`). The `kind` values are the contract's. The model copies the bracketed `number` into `record_id` |
| `{{current_skills_section}}` | **Selects variant c.** `Not provided.` unless a mission change is being decomposed. Otherwise the `active` skills of the latest version: first line `Structure: flat` or `Structure: tree`; for a tree, each branch as `Branch [{branch_key}] {branch_name}` followed by its skills; skills as `- [{key}] {name}: {description}` (line breaks replaced by a space; for a flat list the skills are listed without branch line, the `main` branch is not shown). Retired skills are not shown |

`repair.md`: `{{content_language}}` (as above), `{{errors}}` (`- {field}: {message in Italian}` per violation, as the Planner), `{{previous_output}}` (the JSON delivered, as is). A placeholder not listed here is a start-up/test error. Variants are exclusive in v1: variant b and variant c are never rendered together (a mission change has no records section; if the Topic is new to skills and its mission changes before confirmation the run is variant a with the new mission).

### Output (`output_schema.json`)

`{version, name: "skill_decomposition", schema}` (plus a `limits` key, ignored by `OutputSchema::parse`, that lists the numbers below for the Validator). The schema is in the strict subset of `llm-port.md` §13 (no length, count or pattern keywords), so **everything numeric is validated in code**. The four fields are always required: `structure` (`flat`|`tree`), `skills` (list, `[]` for a tree), `branches` (list, `[]` for a flat list), `record_assignments` (list of `{record_id: integer, skill_key}`, `[]` outside variant b). The parser also accepts a missing unused list as `[]` (portability to providers without native schema).

### Validation to apply

1. Shape: exclusive. `flat`: `skills` has 4-10 items and `branches` is empty; `tree`: `branches` has 2-5 items, each with 3-8 skills, and `skills` is empty. Every skill has `key`, `name`, `description`.
2. Keys: `^[a-z0-9_]{1,40}$`, unique in one key space for skills and branches (a skill cannot have the key of a branch). `main` is forbidden as a key of a skill or branch (the backend creates the branch `main` for a flat list).
3. Lengths (characters, trimmed): `name` 1-80, `description` 1-300 for skills; branch `name` 1-80. No two skills with the same name after normalisation (lowercase, accents and punctuation removed, spaces collapsed).
4. Name must not start with a vague verb: understand, understanding, know, knowing, learn, learning, capire, conoscere, imparare (first word, case-insensitive, one list for every content language: `application::VAGUE_NAME_VERBS`). A violation to repair; if it survives the repair the output is accepted and the violation is returned in `Decomposition::warnings`.
5. Variant b only: `record_assignments` has exactly one entry per listed record (no omission, no duplicate `record_id`, no id outside the list), and each `skill_key` is the key of a skill (never of a branch) of this output. In variants a and c it must be empty.
6. Variant c only: every key of the current skills (and branches) is either present in the output (the skill survives, possibly renamed) or absent (dropped); a current skill key reused as a branch key (or the opposite) is a violation. New keys must not collide with **retired** keys of the Topic either (the model does not see them): the Validator reports that one as a violation too, naming the key.
7. Order has no check (the order of the arrays is the `position`).

On violation: one repair call (`repair.md`: `{{errors}}` = list of violations in Italian, `- skills[3].key: la chiave «Main» non rispetta [a-z0-9_]{1,40}`), then `invalid_output`. The backend, not the model, creates the branch `main` for a flat list (name = Topic title cut to 80) and assigns `position` from the array order.

## Assessment preparation (`assessment_preparation/`, `assessment-preparation-v1`)

Writes the integrated problem of a final assessment held in a Socratic Tutor chat session (issue #40). Files: `system.md`, `context.md`, `output_schema.json`, `repair.md`, `VERSION`. Output `{"prepared_text": string, "rubric_points": [string]}`; the 2-6 points and 1-200 characters limits are stated in the prompt and must be checked by the Validator (the schema stays in the strict subset, without `minItems`/`maxLength`). Not yet registered in `application/src/prompts.rs` (rust-backend-dev). Placeholders of `context.md`: `{{topic_title}}` `{{mission_why}}` `{{content_language}}` `{{skills_section}}` (one line per active skill: `- [key] (branch) description`) `{{glossary_section}}` `{{lessons_section}}` (examples already used, `None.` if empty); `repair.md`: `{{content_language}}` `{{errors}}` `{{previous_output}}`. Recommended tier: mid (Sonnet-class), one call per assessment; `system.md` is the cacheable prefix.
