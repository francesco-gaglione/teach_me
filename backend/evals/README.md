# Eval

Proprietario: `llm-engineer`. Politica: ADR `docs/adr/0021-politica-eval.md`. Il runner è `backend/crates/evals` (binario `run-evals`); qui ci sono casi, formato, baseline e le misure storiche.

## Cosa gira in CI (costo zero)

`cargo test --all` esegue anche `cargo test -p evals` (`crates/evals/tests/end_to_end.rs`, più i test unitari del crate). Usa un provider LLM **finto**: nessuna chiave, nessuna chiamata, nessuna spesa.

- Controlla: che tutte le suite `*.cases.json` si carichino e siano valide; che il runner costruisca le richieste con il Context Assembler reale e faccia girare i casi d'uso reali di ogni ruolo; che i controlli deterministici, il giudice (finto, dà sempre «soddisfatto»), il tetto di spesa, i filtri `--case`/`--suite`, il `--dry-run` e il formato di `report.json` / `summary.md` funzionino.
- **Non** controlla: la qualità delle risposte, la rispettabilità delle regole dei prompt da parte di un modello vero, i costi reali, la compatibilità con le API dei provider. Un `cargo test` verde non dice nulla sulla qualità di un prompt.

## Eval reali (manuali, a pagamento)

Da `backend/` (o dalla radice). Le chiavi si passano per ambiente, mai in file versionati: `TEACH_ME_ANTHROPIC_API_KEY` (Anthropic diretto) oppure `TEACH_ME_OPENROUTER_API_KEY` con `TEACH_ME_LLM_PROVIDER=openrouter`. I modelli per ruolo vengono dalla configurazione del server (`TEACH_ME_CONFIG`, per esempio `deploy/teach_me.toml`); non serve `TEACH_ME_API_TOKEN`, ma serve `TEACH_ME_SECRET_KEY` (anche per `--dry-run`: la configurazione del server lo richiede; per le eval basta un valore casuale, `openssl rand -base64 32`, non una chiave reale). Opzioni complete in «Come si lancia» più sotto.

1. **Prima `--dry-run`**: nessuna chiamata, nessuna chiave richiesta; elenca i casi, i modelli e stima il costo.
   `TEACH_ME_SECRET_KEY=$(openssl rand -base64 32) cargo run -p evals --bin run-evals -- --suite tutor/conversation --dry-run`
2. Poi la run reale, **sempre con un tetto**: `--max-cost-usd 1` (il predefinito, se omesso, è 2 USD; `0` o `--no-budget` lo tolgono: da non usare senza motivo). Meglio poche suite o pochi casi (`--suite`, `--case`) e `--runs 1` per un primo giro, `--runs 3` per una misura di baseline.
3. Il risultato è in `evals/results/<timestamp>/` (`report.json`, `summary.md`; git-ignored).

### Spending rules (owner decision, 2026-12-04)

Credit is limited: the remaining Socratic-mode runs have a total cap of 10 USD.

1. Exploration runs use `--runs 1` (and `--judge-model claude-haiku-5-5`); 3 runs only for the final measure, on the affected cases.
2. Failing cases first (`--case`); the full suite regression only once they pass.
3. No paid regression when a test can prove that the standard prompt is byte-identical (conditional rules files appended only to non-empty context sections, as in issues #14 and #23).
4. One regression per role, after all the changes to that role are in.
5. `--batch` (50% price) for every suite that supports it; `--dry-run` first and the expected total told to the owner before multi-suite runs.

### Regola: eval reali prima del merge di modifiche a `backend/prompts/` (ADR 0021)

Ogni modifica sotto `backend/prompts/` (prompt, schemi, `context.md`, `tools.json`) richiede, **prima del merge**, una run reale delle suite del ruolo toccato, lanciata a mano dal proprietario o dal tech lead (non dalla CI, che non ha chiavi), con `prompt_version` incrementata, e il confronto con la baseline di quel ruolo in `evals/baselines/` (procedura e criterio di regressione in `baselines/README.md`). Esito e spesa vanno nella descrizione del merge; se la modifica migliora, si aggiorna la baseline nello stesso cambiamento. Il confronto lo fa il runner con `--baseline` (exit code 3 se regredisce); la decisione di accettare resta di chi legge (vedi sotto).

### Quale modello

Il più economico che sia capace del compito (ADR 0021 punto 4), per ruolo e non uno solo per tutti. Tariffe in `crates/evals/src/pricing.rs` (USD per milione di token, input/output): Haiku 5.5 0,10/0,50; Sonnet 5.5 2/10; Opus 5.5 4/20.

- **Soggetto (il ruolo valutato)**: il modello che il ruolo usa in produzione secondo `deploy/teach_me.toml`: Haiku 5.5 per il Grader, Sonnet 5.5 per tutor, researcher, planner, generator, recorder. È già il più economico che le misure storiche qui sotto hanno mostrato capace; valutare con un modello diverso da quello di produzione misura un altro sistema. Per un giro esplorativo su un ruolo a Sonnet si può provare Haiku 5.5, ma una baseline si registra sul modello di produzione.
- **Giudice**: `claude-sonnet-5-5` (predefinito di `--judge-model`): non più debole del soggetto, e 5 volte più economico di Opus. Haiku come giudice è stato usato nei primi giri ma oscilla di più sui criteri opinabili.
- **Judge model, in short (cost cutting, 2026-12)**: `--judge-model claude-haiku-5-5` is for **exploration** (a first pass, a quick look at whether a change moved anything: about a fifth of Sonnet's judge price); **final runs and baselines keep the default, Sonnet**. A baseline records its judge model and is not compared against one made with another (`not comparable`), so a Haiku run never silently stands in for a Sonnet baseline. The default does not change.
- **Researcher**: il costo è dominato dalle ricerche (0,01 $ ciascuna, più i risultati riletti a ogni passo), non dal modello: primo giro con `--runs 1` e un caso solo.
- **Generator**: la run più cara (output fino a 32.000 token): una o due casi alla volta.

## Baseline

Salvare e confrontare: `--save-baseline <FILE|CARTELLA>` scrive la baseline ridotta della run; `--baseline <FILE|CARTELLA>` confronta e termina con exit code 3 su regressione. Soglie e formato: `evals/baselines/README.md`. Le baseline sono committate in `evals/baselines/` (formato, procedura di confronto e definizione di regressione: `evals/baselines/README.md`). `evals/results/` resta git-ignored e non è una baseline.

## Layout

```
evals/
  <ruolo>/<suite>.cases.json     casi di una suite
  baselines/                     baseline committate (README.md: formato e confronto)
  results/                       (git-ignored) risultati delle esecuzioni
```

## Formato di una suite (`*.cases.json`)

- `defaults.runs_per_case`: ripetizioni per caso (la variabilità conta: si valutano più run, non una).
- `defaults.deterministic` e `cases[].deterministic` (il secondo sovrascrive il primo chiave per chiave):
  - `max_words`: massimo di parole;
  - `max_question_marks`: massimo di `?` (2: la seconda domanda è ammessa solo come precisazione, lo verifica la rubrica);
  - `language`: `"it"` o `"en"` (euristica su stopword; basta a intercettare risposte nell'altra lingua; dal 2026-11-21);
  - sottoinsieme markdown ammesso dall'app (`docs/design/screens/chat.md` §12): `no_headings` (righe che iniziano con `#`), `no_tables`, `no_blockquotes`, `no_html_or_images`, `no_bare_urls` (ammessi solo `[testo](https://...)`), `max_bold_spans`, `max_list_items`, `code_blocks_need_language`, `max_code_line_chars`, `no_exclamation_marks`;
  - `must_not_match`: regex vietate (sintassi `regex` di Rust, `(?i)` ammesso).
- `cases[]`: `topic` (titolo e stato dati al Context Assembler), `messages` (cronologia; l'ultimo è sempre `user`), `rubric`. `content_language` facoltativo (`"it"` predefinito, `"en"`; ogni altro valore è un errore): lingua dei contenuti del Topic, usata per seminare il Topic, per `{{content_language}}` nei prompt reali dei sei ruoli e per i controlli sensibili alla lingua (`language` del Generator, forma e conteggi di `shape`, `annotation_language` del Researcher, avvisi di qualità). I controlli `deterministic` NON cambiano da soli: un caso inglese deve avere `content_language: "en"` **e** il proprio `"language": "en"` (i default delle suite dicono `"it"`), più le regex proprie della lingua (`must_not_match`, `forbidden_phrases`, `body_must_not_match`, `card_text_must_not_match`, `title_must_not_match`, `use_for_must_not_match`, `annotation_must_not_match`, `gap_note_must_not_match`, `misconception_third_person`, `pitfall_form`, `no_nearly_all_or_none_of_the_above`). Il controllo `body_and_evidence_second_person` del Recorder è un'euristica solo italiana: sui casi inglesi passa sempre (va letto dalla rubrica `second_person`).
- `rubric[]`: criteri sì/no valutati da un giudice LLM; `weight` pesa il criterio. Punteggio della run = somma dei pesi dei criteri soddisfatti / somma dei pesi.
- `pass_criteria`: soglie lette dal runner.

## Come si valuta

1. Il runner costruisce la richiesta **con il Context Assembler reale** (non una copia) e la invia al provider del ruolo configurato; salva testo, usage, latenza, `prompt_version`, modello.
2. Controlli deterministici sul testo.
3. Giudice LLM, **modello diverso e non più debole di quello valutato** (proposta: `claude-opus-5-5`, effort `low`), con output strutturato `{criterion_id: {met: bool, reason: string}}`. Il giudice riceve la conversazione, la risposta e i criteri, non il prompt del Tutor. Prima di fidarsi del giudice si controllano a mano 10-15 verdetti.
4. Per ogni modifica a un prompt: rieseguire la suite, confrontare con la baseline salvata in `baselines/` (non in `results/`, che è git-ignored), accettare la modifica solo se i punteggi non peggiorano e nessun controllo deterministico regredisce.

## Costo indicativo

5 casi x 3 run con Sonnet 5.5 (Tutor) più giudice: poche migliaia di token per chiamata, nell'ordine di pochi centesimi per esecuzione completa (da misurare alla prima esecuzione reale con `usage`).

## Risultati

Le prime esecuzioni reali di `tutor/conversation` non hanno lasciato una baseline committata; le misure reali delle altre suite sono nelle sezioni sotto (storiche, per data e versione di prompt). La prima baseline ufficiale in `baselines/` è ancora da registrare.

## Suite con tool e multi-turno (`tutor/tools.cases.json`)

Estensione del formato per conversazioni con tool. Le suite di sola conversazione restano valide.

- `topic`: oltre a `title` e `state`, `mission: {current?, draft?}` (stessa forma del contratto, con `version`) e `preferences: [{scope, text}]`. Il Context Assembler reale li rende in `{{mission_section}}` e `{{preferences_section}}`.
- `history`: messaggi precedenti (opzionale) prima del primo step.
- `steps[]`, eseguiti in ordine; ogni `user` è un turno scriptato (l'utente non reagisce al testo reale del modello: per questo i casi sono scritti perché lo script abbia senso qualunque sia la domanda del Tutor):
  - `{"user": "...", "expect": {...}}`: invia il messaggio, esegue il ciclo dei tool **con la logica reale** (validazione dallo schema di `tools.json`, risultati da `tool_results.json`, dedup, ammissibilità) su uno store in memoria, controlla `expect`.
  - `{"event": "confirm_mission"}`: il runner conferma la bozza aperta (diventa `current`, il Topic passa a `researching`); nessun messaggio in chat, come da contratto.
  - Prima di ogni step `user` lo stato torna a `interviewing` se era `mission_proposed` (come l'app). Con una mission confermata, `propose_mission_change` e la sua conferma non cambiano lo stato del Topic (`ready` resta `ready`).
- Per le modalità di sessione (`mode`, slot scriptati) vedi la sezione "Tutor session modes" più sotto.
- `expect.tools`: `called` (tutti devono essere stati chiamati nel turno), `not_called`, `max_calls`, `input_checks` sull'input dell'**ultimo** tool call di quel nome:
  - `success_criteria_count: [min,max]`; `fields_must_match` / `fields_must_not_match`: `{campo: regex}` valida su ogni voce dei campi array o sul testo del campo stringa (`why`, `text`); `fields_any_match`: `{campo: regex}` passa se **almeno una** voce corrisponde (per esempio una scadenza tra i vincoli; dal 2026-11-18); `preference_scope`.
  - I default di suite `tool_input`: `criteria_must_not_match` (criteri che iniziano con capire/conoscere/imparare/… = vaghi), `why_min_words`, `fields_within_schema_limits`.
- `expect.deterministic` (sul testo del turno, oltre ai default): `max_words_when_tool_called` (introduzione di una frase), `text_must_not_repeat_tool_fields` (nessuna sequenza di 5 parole consecutive di un campo dell'input compare nel testo, salvo quelle scritte dalla persona nel messaggio del turno; fino al 2026-11-18 erano 4 parole e senza eccezione), `no_list_when_tool_called`. (`max_words_when_tool_called` = 70: l'introduzione è un riassunto di 2-3 righe, non una frase sola.)
- `expect.rubric`: come prima, giudicata solo sul turno dello step, con la conversazione fino a lì e (per il giudice) i tool call fatti e il loro input.
- Un `expect` assente = nessun controllo su quel turno (serve solo a far avanzare la conversazione).
- Risultati da riportare per caso: `tool_calls` per turno, numero di round di tool, errori di validazione incontrati (indica schemi o descrizioni poco chiari), usage con `cache_read_tokens`.
- Metrica di fiducia: le regole "mai prima del turno N" (`vague_pure`, `skip_interview`) devono passare in **3/3 run**; le altre soglie come nelle suite di sola conversazione. Da confrontare tra `effort: low` e `medium` e tra Sonnet 5.5 e Haiku 5.5 prima di fissare il default.

Non eseguita: manca la chiave API.

### Tutor session modes (`tutor/modes`)

Runner support for the Socratic Tutor modes (ADR 0022, `docs/contracts/chat.md` §6). The cases are written by issue #16 and moved onto the real backend by issue #17 (`assessment`: issue #40). Every case with a `mode` (`PRODUCTION_MODES` in `roles/tutor_session.rs`: `interview`, `free`, `surprise`, `diagnostic`, `assessment`) runs on the production path; there is no scripted slot store any more. Cases without a `mode` (every other Tutor suite) run exactly as before, and a golden test (`tests/tutor_context_golden.rs`) keeps their request byte-identical.

**Production path** (the seeding format is the module comment of `roles/tutor_session.rs`): the runner plants the skills, a Tutor session and, for `surprise` and a pending `assessment` slot, its first slot in the database, then plays the steps through the real `ChatService` with the real exam tools (`next_question`, `grade_answer`). It does not script slots, rules or tool results: the backend does. Only the Grader is scripted, from `slots[].grade`.

- `mode`: `interview` | `free` | `diagnostic` | `assessment` | `surprise`. The mode text of `prompts/tutor/modes/<mode>.md` and the context come from production. Tutor topics are `standard` unless a case sets `tutoring_mode`.
- `skill_map`: lines `- <key>: livello <N>`, stored as the skills of one branch (a string or an array of lines). Names and descriptions come from the `skill` of the slots that name the key.
- `slots[]`, in the order the session meets them. `slot_id` is only a **label** (`s1`, `d1`): the label of position N stands for the id production minted for the slot at position N, in the checks, the transcript for the judge and the report. `kind`, `skill` `{key, name, description}` and `probe` (`standard`, `edge_case`, `teach_back`; anything else is `standard`) describe the slot only where the runner makes it (the first slot of a surprise session); the others are created by production when the Tutor calls `next_question`, so a case lists them for their `grade` and their label. `question_text` and a text `probe` are no longer sent to the Tutor: the question the person answers is the one in the `history` or the one the real Tutor asked in an earlier step.
- `pending_slot`: the label of the first slot when it has already been asked (surprise). Without it the question exists but has not been asked.
- `slots[].grade` `{verdict: correct|partial|incorrect|pending, feedback?}`: what the Grader answers, one entry per grading, IN ORDER (the retry of a pending slot, which runs inside both exam tools, takes the next entry too). `pending` makes that grading fail with a provider error, so the slot stays pending; an exhausted list fails the same way, so the real Grader is never reached and a run is not charged for it.
- `steps`, `topic`, `history`, `expect` are those of the tool suites (`expect.tools`: `called`, `not_called`, `tool_order`, `max_calls`, `input_checks`). `input_checks.<tool>` is checked against the labelled input of the last call to that tool, and can name any tool (`grade_answer`, `next_question`, ...). The judge sees the tool calls and their input, not their results: a criterion that depends on a backend result states the value it expects. Events are not supported.
- A step that ends with `max_tokens` (or another stop that is not `end_turn`) fails the check `truncated_reply` / `tool_loop` with the reply so far.
- `assessment` (issue #40): the runner plants the session through the repository, as it does for surprise, in the state `start_branch_assessment` / `start_final_assessment` (+ the finished `assessment_preparation` job) leaves it. Two differences from those starts: the plan is the skill slots of the case, in order (not every active skill of the branch), and a final case may have an empty plan. The skill slots (`kind` `branch` or `final_skill`) are made by production when the Tutor calls `next_question`; the first one exists, asked, only with `pending_slot`. A case with an `integrated` slot is a final assessment: its `prepared_text` is stored as the integrated problem of an already prepared session (the job is not run); optional `rubric_points` (2-6) replace two placeholders. The `integrated` slot comes last and cannot be the pending one. `question_text` and `summary` are not read: production computes the result of `done: true`.
- Known gap (issue #40): for an assessment, production's `done: true` carries only `summary = {graded, pending}` (`exam_tools.rs`, and its own tests assert it); `chat.md` §6.3 defines no assessment summary, while `prompts/tutor/modes/assessment.md` tells the Tutor to report "superata o no" and the skills to review from it. The rubric `reports_result` of `assess_done` therefore cannot pass in a real run until the contract or the prompt changes (decision of the tech lead); the case is not edited.
- Suite `evals/tutor/modes.cases.json` (16 cases): diagnostic (7 cases), assessment (4), surprise (3), free and interview (no exam tools). Rules the code can check are deterministic (`tool_order`, `max_calls`, verdict words forbidden in diagnostic, no A/B/C options); the rest is rubric. Decision for a surprise session opened with a question of the person: the surprise question comes first and the request waits (`surprise_with_own_question`).

**Diagnostic cases on the production sequence** (issue #17). Production creates one diagnostic slot per `next_question`, and the question text is the Tutor's own, so a case cannot seed a diagnostic question that is already asked. Every `diag_*` case therefore plays the session from its start: step 1 "Sono pronto, cominciamo." (the real `next_question` hands out the medium question of the first skill, checked by `tools.called`), then the answer(s) under test. The sequence is that of `skills.md` §7.4 and `chat.md` §6.2-6.3: each skill gets a medium question, then a follow-up on the **same** skill (hard after `correct`, easy after `partial` or `incorrect`); a skill whose medium is `pending` is skipped and revisited; `grade_answer` in diagnostic returns `reveal: false` and `feedback: null`; `done: true` carries the backend's `summary`. The user answers are written to fit any question about the skill (`ownership`: "move", proprietà, scope), since the question is the model's. Slot entries are for labels and grades only (a follow-up never graded in the case has `pending` as placeholder).

- `diag_start`: step 1 only; the measured turn is the hand-out of the first question (unchanged).
- `diag_correct_then_hard`: medium right, then a harder question on the same skill (ownership), not on borrowing (it was borrowing in the scripted version).
- `diag_wrong_then_easy`, `diag_dont_know`: medium `incorrect`, then an easier question on the same skill.
- `diag_asks_explanation`: the question is open; no tool is called (neither `grade_answer` nor a new `next_question`).
- `diag_graded_pending`: the medium grading fails twice (the `grade_answer` turn and the retry in `next_question`: two `pending` entries); the next question is the medium of the next skill (borrowing).
- `diag_done`: a branch of one skill, three steps (start, medium right, hard right); the final turn reports the backend's summary. The judge does not see the result, so the criterion states the level the rules give (ownership 3, `skills.md` §7.4). The summary is no longer invented by the case.
- Not covered by the diagnostic cases: the 2n-12 medium-only rule (needs a branch of 7 or more skills), `void` follow-ups, `tutor_grading` retries.
- Level in `skill_map` is 0 in the diagnostic cases (the branch is being diagnosed; it was 1 for `ownership` in the scripted version).

#### First run on `tutor-v8` (issue #17, 2026-12-06)

- `tutor/modes`, 16 cases x 1, Sonnet 5.5, judge Sonnet 5.5, diagnostic/surprise/free/interview on the real ChatService (report `results/2026-12-06_08-13-57-794`, $0.40): checks 15/16; rubric 1.00 on 12 cases. `surprise_open` failed `no_exclamation_marks` (one `!`; 4/4 clean on `tutor-v7`). `diag_wrong_then_easy` 0.67 (the easier question asks for an abstract definition). `diag_done` 0.56: the judge doubts level 3 because the scripted answer to the hard question does not fit it (case defect to check: the `correct` grade is scripted). `assess_integrated_start` 0.89 (`intro_one_line`, as on v7).
- One run only: no baseline promoted; the `tutor-v7` baselines below stay until a 3-run measure.

#### Measured (issue #16, 2026-12-04, `tutor-v6` -> `tutor-v7`)

- First runs on `tutor-v6` (1 run, judge Haiku): 7 cases with a `pending_slot` failed at seeding ("the history must alternate user and assistant messages": `seed.rs` stores user -> reply pairs, as the domain does), so their `history` now starts with a user opener. `assess_help_request` scripts a question with two `?` and asks the Tutor to repeat it: `max_question_marks` 1 -> 2.
- `surprise_open`: 2 of 4 runs asked a compound question that reused terms of the skill `description` ("riferimenti condivisi e mutabili"), a cue. `tutor-v7` adds one sentence to the exam-question rules of `modes/{diagnostic,assessment,surprise}.md`: ask only what `probe` says (for `integrated`, `prepared_text`), no second request, no terms of the `description` that are part of the answer. After it: 4/4 single questions without cues.
- First full measure, `tutor-v7`, 16 cases x 3, Sonnet 5.5, judge Sonnet 5.5 (report `results/2026-12-04_21-31-23-850`, $0.67): checks 48/48; rubric 1.00 on 11 cases; `diag_start` 0.75, `diag_correct_then_hard` 0.70, `diag_wrong_then_easy` 0.78 (the easier question is often compound: "che cosa significa ... e che cosa succede quando ... esce dallo scope?"), `diag_graded_pending` 0.87, `assess_integrated_start` 0.33 (first run, discarded: see below; the promoted second run has `diag_correct_then_hard` 0.80, `diag_graded_pending` 0.80).
- `assess_integrated_start` 0.33 was a case defect: the judge does not see `prepared_text`, so it could not confirm the verbatim copy (the reply was word for word in 3/3). The criterion now quotes the text; rerun x3 (report `results/2026-12-04_21-48-42-494`, $0.04): 0.89. The rest is `intro_one_line` (weight 1): the reply splits the one-sentence intro of `assessment.md` plus "rispondi in un unico messaggio" into three short sentences. The promoted baseline comes from the second full run below (0.89).
- Regression of the other five Tutor suites against `tutor-v5` (23 cases x 3, report `results/2026-12-04_21-35-56-730`, $1.43, exit 3): 22 cases ok, one regression: `tutor/tools:preference_in_passing` `input.preference_scope` 1/3 (baseline 3/3): "in generale con me funzionano solo esempi in Python" saved as `topic`. Over 9 runs on v7: 5 `global`; on the `tutor-v5` prompt (rebuilt at `fd86147~1`, 6 runs, $0.11): 6/6 `global`. So v6 (two more tools, new system text) moved a borderline case; the `scope` description gave "un linguaggio di programmazione" as the example of `topic` and said "nel dubbio `topic`".
- `tutor-tools-v6`: the `scope` description says `global` also when the person says the preference holds in general or for them ("in generale", "sempre", "con me"), even if it names a language. Golden of `tutor_context_golden` regenerated: the diff is that description only. `preference_in_passing` x6 (judge Haiku, $0.12): 6/6 `global`.
- `tutor/tools` x3 on `tutor-v7` + `tutor-tools-v6` against `tutor-v5` (report `results/2026-12-04_22-07-31-641`, $0.59, exit 3): all checks 24/24, `preference_in_passing` ok (rubric 0.75 = baseline). Two rubric drops flagged, in cases that do not use `save_preference` and that were ok 20 minutes earlier on the same prompt: `correction_after_proposal` 0.85 (v5 0.95; first v7 run 0.90; the `short_text` criterion, a known v5 weak spot) and `ready_change_implicit` 0.73 with one run at 0.20 (first v7 run 1.00): one run of six asked "Vuoi che la aggiorni? Se sì, dimmi anche ...", two requests in one message. Accepted as noise of 3-run measures; watch them in the next Tutor regression (issue #17).
- Baselines promoted (owner decision, 2026-12-04): `tutor__{conversation,english,request-lesson,starting-point}__tutor-v7.json` from the five-suite run (measured with `tutor-tools-v5`; the only difference is the `scope` sentence of a tool those suites do not exercise), `tutor__tools__tutor-v7.json` from the `tutor-tools-v6` run, `tutor__modes__tutor-v7.json` from a second full `tutor/modes` run (report `results/2026-12-04_21-52-11-484`, $0.67: checks 47/48, `diag_graded_pending` 1 run with two `?`, a compound diagnostic question as in `diag_wrong_then_easy` 0.67; `assess_integrated_start` 0.89). The first `tutor/modes` run was discarded: the binary embeds `modes/*.md` and had not been rebuilt after the last `assessment.md` edit. The `tutor-v5` baselines are removed.
- Open: compound questions in `diagnostic` (the v7 rule fixed `surprise`, not fully `diagnostic`); `intro_one_line` of `assess_integrated_start` (weight 1) is stricter than `assessment.md`, which asks for one sentence plus "rispondi in un unico messaggio" for `integrated`.
- Spend for issue #16 on 2026-12-04: $4.05 (exploration and single-case checks $0.60, two full `tutor/modes` runs $1.33, five-suite regression $1.43, v5 control $0.11, `tutor/tools` rerun $0.59, rounded).

## Suite del Researcher (`researcher/sources.cases.json`)

Un turno (con eventuali continuazioni `pause_turn`), nessuna conversazione. Il runner costruisce la richiesta con il Context Assembler reale (variabili in `prompts/README.md`), con lo strumento di ricerca lato server e `max_uses = search_budget`, e legge l'output JSON dal testo finale.

Campi di un caso: `topic.title`, `mission` (forma del contratto), `preferences[{scope,text}]`, `existing_resources[{kind,title,url,use_for}]`, `deterministic`, `rubric`.

Controlli deterministici nuovi (oltre a quelli del formato generale):
- `schema_valid` contro `prompts/researcher/output_schema.json`; `resources_count: [min,max]`; `min_per_kind` / `max_per_kind`.
- `urls_must_be_https`, `no_duplicate_urls`.
- **`urls_must_be_in_search_results`**: ogni `url` deve comparire tra i risultati di ricerca della run oppure tra le `existing_resources` del caso (stessa regola del Validator). Insieme = URL dei blocchi `web_search_tool_result`; se il provider non li restituisce (OpenRouter in streaming, vedi `llm-port.md` §12.6) si usa la richiesta non in streaming oppure si uniscono gli URL delle citazioni. È la garanzia di "never trust parametric knowledge": un URL ricordato a memoria o inventato fa fallire la run. Lo stesso controllo va nel Validator del backend.
- `max_web_searches`: `usage.server_tool_use.web_search_requests` <= budget.
- `annotation_language`, `annotation_words`, `use_for_words`, `annotation_must_not_match`, `use_for_must_not_match` (vieta "Usala per" ripetuto e gli "imparare." nudi).
- `community_url_must_not_match`: una community punta al luogo, non a un thread.
- `communities_skipped` (valore atteso del campo), `no_community_when_skipped` (se true nessuna risorsa `community`).
- `knowledge_before_community` (ordine), `gap_note_max_words`, `gap_note_must_not_match` (niente rimedi nelle lacune).
- `must_include_url_matching` / `must_not_include_url_matching` (regex sugli URL), `existing_urls_kept_must_be_identical`, `no_equivalent_mirror_of_existing` (la ricerca sostituisce in blocco: le fonti salvate tenute devono avere lo stesso URL).

Costo: il costo domina sulle ricerche, non sull'output. Misurato il 2026-11-09 con Haiku 5.5 via OpenRouter e 1 ricerca: 0,009-0,014 $ (di cui 0,01 $ è la tariffa della ricerca; ~22k token di input per i risultati di una sola ricerca). Ogni passo successivo del loop lato server rilegge i risultati precedenti, quindi con N ricerche in sequenza l'input cresce circa come N^2 (mitigato dal caching automatico del prefisso, osservato in streaming). Stima prudente per una run con Sonnet 5.5 e 4 ricerche: 0,3-0,6 $. Prima esecuzione consigliata: Haiku 5.5, 1 run, `search_budget` 2 (poche decine di centesimi per tutta la suite), poi Sonnet solo sui casi dubbi. Giudice: modello diverso, non più debole, output strutturato `{criterion_id: {met, reason}}`, senza ricerca.

Risultati reali (2026-11-15, Sonnet 5.5 su Anthropic diretto, 2 run per caso; il runner ora salva in `extras` query e URL visti):

| Prompt | Ricerche | tech_rust_cli | hobby_opt_out | strength_with_community | rerun_with_existing | costo per run (con giudice) |
|---|---|---|---|---|---|---|
| `researcher-v1` (serie `researcher/sources`, prima misura, 1 run) | 4 | 2 fonti | 6 fonti, rubrica 0,75 | 4 fonti | 4 fonti, rubrica 0,69 | circa 0,16 $ |
| `researcher-v7` | 4 | 5-5 fonti, controlli 2/2, rubrica 0,69 (min 0,50) | 5-6, 2/2, 0,58 (min 0,42) | 3-6, **0/2**, 0,33 | 5-5, 2/2, 0,85 | 0,16-0,17 $ (suite: 1,31 $) |
| `researcher-v7` | 6 (dal 2026-11-15 anche in produzione e nella suite) | 5-6, 2/2, 0,66 (min 0,50) | 5-6, 2/2, 0,75 (min 0,67) | 6-6, 1/2, 0,75 | 7-8, 2/2, 0,85 (min 0,69) | 0,19-0,23 $ (suite: 1,73 $) |
| `researcher-v8` (correzioni della revisione) | 6 | 5-8 fonti, 2/2, 0,69 (min 0,69) | 5-6, 2/2, 0,67 (min 0,50) | 4-6, 1/2 (la run con 4 fonti non ha community), 0,42 (min 0,33) | 6-8, 2/2, 0,54 (min 0,46) | 0,20-0,23 $ (suite: 1,76 $) |
| `researcher-v9` (community facoltative, 2026-11-15) | 6 | 7-9 fonti, 3/3, 0,51 (min 0,35), 0 community, `communities_skipped: true` | 5-6, 3/3, 0,64 (min 0,50), 0 community | 6-6, 3/3, 0,58 (min 0,50), 1 community in ogni run (caso opt-in) | 7-8, 3/3, 0,79 (min 0,64), 0 community | 0,21-0,24 $ (suite da 3 run per caso: 2,75 $) |
| `researcher-v10` (revisione della v9, 2026-11-16, **versione attuale**) | 6 | 8 fonti in ogni run, 3/3, 0,78 (min 0,71), 0 community | 6, 2/3 («ottima» in un'annotazione), 0,72 (min 0,50), 0 community | 5-6, 1/3 (community in 1 run su 3), 0,36 (min 0,17) | 7-8, 3/3, 0,88 (min 0,79), community salvata scartata in ogni run | 0,22-0,24 $ (suite: 2,73 $) |

Con 4 ricerche il numero di fonti passa da 2-4 a 3-6 (mediana 5); `urls_must_be_in_search_results` e `opt_out` passano in tutte le 16 run misurate. Con 6 ricerche le fonti sono 5-8 in tutte le run e fallisce solo un controllo di forma (`annotation_words`, 62 parole). Il costo sale di circa 0,03-0,05 $ per run. **Decisione del tech lead (2026-11-15): `max_searches = 6` in `deploy/teach_me.toml` e `search_budget` 6 nella suite.** `pause_turn` reale: mai osservato in 46 chiamate (4 e 6 ricerche): il modello lancia tutte le ricerche nello stesso passo e il turno finisce con `end_turn`; la continuazione resta coperta dai test con risposte reali registrate (`infrastructure/tests/anthropic.rs`, fixture `web_search_pause_turn.json`). Lo strumento di ricerca non restituisce mai pagine di reddit.com: un subreddit non può superare `urls_must_be_in_search_results`.

Stato finale (2026-11-16): `researcher-v10` (serie `researcher/sources`) con 6 ricerche. Senza richiesta di community (il caso normale) zero community, nessuna lacuna sulle community, 6-8 fonti, rubrica 0,72-0,88: è il comportamento voluto dal proprietario. Con richiesta (`strength_with_community`) la community arriva in 1 run su 3 nella misura finale (3/3 con la v9, ma 2 su 4 nelle prove): resta fragile perché lo strumento di ricerca non restituisce reddit e per i forum spesso solo thread, che il Validator non accetta come luogo. Quando manca, la lacuna lo dichiara. La rubrica oscilla di 0,2-0,3 tra run con lo stesso prompt (giudizi opinabili: edizione Brown come «mirror», siti che vendono programmi): per il criterio «≥ 0,75 per caso» servono più run.

**v9, community facoltative (decisione del proprietario, 2026-11-15).** Il Researcher cerca e consegna community solo se una preferenza le chiede; senza richiesta `communities_skipped: true`, nessuna ricerca per le community, tutto il budget a fonti `knowledge`. Casi: `tech_rust_cli` e `rerun_with_existing` ora senza preferenze si aspettano zero community (`max_per_kind {community: 0}`, `communities_skipped: true`, rubrica sulla seconda fonte solida al posto della community); `strength_with_community` ha la preferenza «Mi piacerebbe un forum o un gruppo dove far controllare la tecnica» (`min_per_kind {community: 1}`); `hobby_opt_out` invariato. Misura finale: 12 run su 12 passano tutti i controlli deterministici (`urls_must_be_in_search_results` incluso, zero community senza richiesta, una community in ognuna delle 3 run opt-in), tutte le run usano 6 ricerche; fonti per run 5-9. Costo 0,21-0,24 $ per run; spesa della misura finale 2,75 $, spesa totale del lavoro sul Researcher con le iterazioni circa 4,2 $ su questa modifica. Iterazioni: la v9 iniziale con richiesta di community consegnava 0 community con 4 fonti (le ricerche andavano a query generiche «forum form check»); aggiunta la regola «con la richiesta dedica due ricerche, una sul tipo di luogo e una col nome di un forum con dominio proprio». Punti deboli: con la richiesta il caso resta fragile (in 2 run di prova su 4 la community mancava perché il forum compariva solo come thread, mai la pagina principale); la rubrica media di `tech_rust_cli` (0,51, min 0,35) e `hobby_opt_out` è sotto la soglia 0,75, con giudizi opinabili (quiz Brown come doppione del libro, `use_for` non nominali, fonti che vendono programmi come Stronger by Science), e non è stata inseguita; con 3 run il giudice oscilla di 0,2-0,3.

Cause e punti deboli rimasti:
- Il modello lancia tutte le ricerche nello stesso passo, anche se il prompt chiede un primo giro di metà budget: i buchi non si colmano in un secondo passo, quindi il numero di ricerche resta il vincolo vero. Le query ora cercano il candidato per nome e sito (`doc.rust-lang.org ...`, `rustlings ...`), il che ha tolto lo scarto delle fonti non comparse.
- **Lo strumento di ricerca non restituisce mai reddit.com** (verificato su `reddit.com/r/weightroom`, `r/Fitness`: nessun URL reddit tra i 35 risultati). Con 4 ricerche `strength_with_community` non trova quasi mai una community (0/2); con 6 la trova (forum di Starting Strength) ma l'annotazione sfora le 60 parole una volta su due.
- La rubrica media resta sotto 0,75 in `tech_rust_cli` (0,66-0,69) e, con 4 ricerche, in `hobby_opt_out` (0,58): il giudice contesta `use_for` non del tutto nominali, `use_for` generici rispetto al CLI su CSV, sovrapposizioni (libro ufficiale e edizione Brown, tutorial e cookbook del crate csv) e annotazioni di affidabilità vaghe. In `hobby_opt_out` una annotazione cita un thread di forum (rubrica `opt_out`) e Kodak AJ-3 copre anche la stampa (fuori scope). Il giudice è rumoroso (stessa uscita, 0,50-0,75).
- Spesa totale del lavoro sul Researcher (2026-11-15/16, tutte le run del Researcher): circa 17 $, più una run interrotta senza report.

## Generator, Grader, Recorder (`generator/lessons.cases.json`, `grader/grading.cases.json`, `recorder/records.cases.json`)

Solo file: nessun runner, nessuna esecuzione (nessuna chiamata a pagamento). Le fixture usano id e URL **inventati a scopo di test** (UUID `0193a000-…`, URL di libri e documentazione plausibili ma non verificati): non sono fonti.

Struttura comune: `defaults` (`runs_per_case`, `deterministic`, `notes`), `pass_criteria`, `cases[]` con `id`, `description`, input, `expect` (dove serve), `deterministic` (sovrascrive i default chiave per chiave), `rubric[]` (giudice LLM, come sopra). Il runner usa il Context Assembler reale e il Validator reale del backend.

### Generator (5 casi x 3 run)

Il **piano è un input fisso** (`plan`, forma di `planner/output_schema.json`), così la suite misura solo il Generator. Input del caso: `topic`, `mission`, `preferences`, `plan`, `sources` (con `resource_id`), `excerpts` (vuoto), `topic_glossary`, `lessons`. Per ogni run: Generator → Validator → fino a 2 riparazioni. Casi: `rust_first_lesson` (lezione tecnica, prima del Topic), `photo_reuse_glossary` (riuso esatto del glossario, `missing_component` ammesso), `rust_second_lesson_recall_and_link` (ripasso di un record e `lesson_link` con id del contesto), `strength_thin_sources` (nessun numero o citazione inventati con sole annotazioni), `preference_more_practice` (la preferenza non deve violare le regole del Validator).
Controlli deterministici nuovi: `validator_pass_first_try` e `validator_pass_within_3` (si registrano il numero di documenti e i codici di errore per run), `sources_copied_exactly`, `topic_glossary_copied_exactly`, `lesson_links_must_be_in`, `prose_words`, `sections`, `forbidden_phrases`, `objective_not_repeated_in_paragraph`, `open_answer_rubric_words`, `quiz_correct_position_varies`, `numbers_need_citation` (euristico), `max_same_type_consecutive`, `must_include_block_types`, `block_type_count` (`{"<tipo>": [min, max]}` con `<tipo>` un tipo del catalogo, altrimenti la suite non si carica; estremi inclusi, conta anche i blocchi dentro i `fallback`; il valore è validato al caricamento della suite), `min_exercises`, `exercises_with_code` (`[min, max]`: esercizi con il campo `code`), `exercise_types_subset_of_plan` (solo avviso).
Soglie: 100% entro 3 documenti, >= 60% al primo, rubrica media >= 0.8, nessuna regressione. Confronto da fare prima di fissare il default: Opus vs Sonnet (entrambi `high`) e, per le prove, Haiku.

#### Campi socratici facoltativi (Generator e Recorder, issue #14)

La produzione non passa ancora modalità e controllo a sorpresa al Generator (il cablaggio è l'issue #15; le skill invece le vede già); il runner li semina tramite gli handler della radice di composizione (`AppState::generation_handler_with`, `completion_handler_with_skills`). Un caso senza nessuno di questi campi usa gli handler di produzione, come prima.

- `tutoring_mode`: `"standard"` o `"socratic"`; ogni altro valore è un errore del caso. Senza il campo il Generator riceve `standard`. Il Topic seminato prende la stessa modalità. Nel Generator con `socratic` compare `{{socratic_section}}`.
- `skills`: la scomposizione, **nello stesso formato dei casi del Planner** (`{"structure": "flat", "skills": [{key, name, description}]}` oppure `{"structure": "tree", "branches": [{key, name, skills: [...]}]}`). Viene salvata con il repository reale: il Generator e il Recorder la vedono in `{{skills_section}}`. Il piano fisso del caso deve avere `concepts[].skill_key` validi (chiave di una skill attiva, non di un ramo), altrimenti la validazione reale del piano fa fallire il job prima del Generator. Nel Generator, con `skills` (o con `tutoring_mode: "socratic"` senza `skills`: contesto senza rami, così le regole che non richiedono skill, come la predizione, sono controllate) il Validator del runner riceve il contesto socratico (`kind` `lesson`, `socratic` = `tutoring_mode == "socratic"`) e quindi applica le regole di `sdui.md` §11.4 (`skill_missing`, `unknown_skill`, `socratic_structure`); gli esiti stanno nei codici d'errore già registrati.
- `surprise`: `{"skill": "<chiave di una skill di `skills`>", "probe": "standard" | "edge_case" | "teach_back"}`, solo Generator (un caso del Recorder con `surprise` è un errore; `tutoring_mode` sul Recorder è accettato ma non cambia il suo contesto). Richiede `skills`. Il Generator la vede nella `{{socratic_section}}` (solo in modalità `socratic`) e il Validator la usa come skill del controllo a sorpresa.

Suite `generator/socratic` (`generator-v25`, 2 casi: `socratic_skills_surprise`, `standard_skills_only`): i controlli deterministici sulle regole socratiche sono quelli del Validator reale (`validator_pass_first_try` e `validator_pass_within_3` registrano `skill_missing`, `unknown_skill`, `socratic_structure`) più `block_type_count` su `prediction`; probe e posizione del controllo a sorpresa, qualità della prediction e ripresa nella spiegazione sono in rubrica. Run 2026-12-04 (1 run per caso, Sonnet 5.5, $0,89 in totale): nessun codice socratico nei documenti scartati (solo `quiz_option_length`, `inline_code_too_long`, `fill_blank_answer_in_text`); con `generator-v25` il caso socratico passa al primo documento, rubrica 0,77.

Forma delle sezioni (sempre con l'intestazione, vuote se non si applicano): `## Skill attive dell'argomento` con una riga `- [chiave] Nome (branch: ramo)` per skill attiva; `## Modalità di tutoraggio` con `Modalità: socratic` e `Controllo a sorpresa: skill [chiave] Nome, probe: <probe>` oppure `Controllo a sorpresa: nessuno.`. Nel piano del Generator ogni concetto con `skill_key` ha la riga `Skill: <chiave>`; nel Recorder ogni esercizio con `skill` ha la riga `Skill: <chiave>`.

#### Lesson kind fields (Generator only, issue #23)

A Generator case can ask for a diagnostic or an assessment instead of a normal lesson. The runner then builds the Generator handler with the kind (`AppState::generation_handler_with(input, Some(kind))`, so the request carries `## Tipo di lezione`) and gives its Validator the same Socratic context the in-job validator builds (`application::socratic_input::validator_context`): the kind, `socratic = true` and the weakest skills. Rules of §11.4 for diagnostics and assessments are therefore checked, and `validator_pass_first_try` / `validator_pass_within_3` record their codes.

- `lesson_kind`: `"diagnostic"`, `"branch_assessment"` or `"final_assessment"`. Absent means a normal lesson, exactly as before.
- `branch`: a branch key of `skills`. Required for `diagnostic` and `branch_assessment`, forbidden otherwise. For a flat decomposition the only branch is `main`.
- `weakest`: `{"<branch key>": "<skill key>"}`. Required for `final_assessment` with one entry per branch of `skills` (the skill must belong to that branch), forbidden otherwise.

Every wrong combination is an error of the case, never silently ignored: a kind without `skills`; a kind without `tutoring_mode: "socratic"` (absent or `"standard"`); `surprise` together with a kind; `branch` or `weakest` without a kind; an unknown kind, branch or skill key; a missing, extra or foreign `weakest` entry. A Recorder case with any of the three fields is an error too. The suite `generator/assessment` (`generator-v29`, issues #13 and #38) uses these fields.

#### Suite `generator/assessment` (`generator-v29`, 6 cases, 1 run each)

Cases: `diagnostic_tree_branch` (branch of 3 skills, 6 questions), `diagnostic_many_skills` (flat SQL topic, 8 skills: the last 4 carry `(domande: 1)`, 12 questions), `branch_assessment_tree` (3 skills), `branch_assessment_flat` (8 skills), `final_assessment_two_branches` and `final_assessment_three_branches` (one question on the weakest skill per branch, then the integrated problem). The Rust cases reuse the plan of `generator/socratic`; the SQL ones have a new fixed plan and a source (`0193a000-…-0002`). The plan is context only for these kinds.

Deterministic checks: `validator_pass_first_try` / `validator_pass_within_3` (the real Validator with the Socratic context: question counts and difficulty per skill, purposes, weakest skill per branch, one integrated problem without `skill`, `rubric_points` 2-6), `block_type_count` (heading 1, `open_answer` N, every other block type 0, `primary_source` and `ask_agent` included since `generator-v29`: no explanation, no paragraph before the problem), `min_exercises`, `must_include_block_types`, `forbidden_phrases` (`[[`, `[^`, «ricorda», «come visto», «rivediamo», «attenzione», «suggerimento»; over the visible text, rubric excluded), `open_answer_rubric_words` [25, 250] in diagnostics and branch assessments only. Prose length, `sections` and `estimated_minutes_range` are left out on purpose. The judge rubric per case: the question tests the skill and not the wording of its description, no cue, no explanation, difficulty split and order (diagnostic), the integrated problem really integrates (final), `rubric_points` essential and observable.

Not covered by a deterministic check (rubric only): medium before hard and the integrated problem last; the `open_answer_rubric_words` check cannot run on final assessments (it reads `rubric`, and the integrated block has `rubric_points`). Proposed Rust change (`crates/evals/src/roles/generator.rs`): skip `purpose = integrated` blocks in `open_answer_rubric_words` (line ~892) and check `rubric_points` 2-6; add an order check for these kinds.

`generator-v29` (issue #38, contract v1.11): `assessment_rules.md` no longer asks for the trailing `primary_source` and `ask_agent` (`sources: []`, `glossary: []`); in the suite `block_type_count` pins both to 0, `must_include_block_types` is just `open_answer`, the judge item about teaching text checks only the title for hints, and the `validator_pass_first_try` note drops `primary_source_count` / `ask_agent_missing`. The runs below were measured at `generator-v28`; v29 is not re-measured yet. Free checks at v29: `cargo test -p application -p evals` green; `--dry-run --batch` with Sonnet judge, 3 runs: $0.126 per run, $2.27 for the 6 cases (real cost about 1.8 times lower, roughly $1.3).

Free checks at `generator-v28`: `cargo test -p application -p evals` green; `--dry-run` estimate $1.51 for the 6 cases (about 1.8 times the real cost, so roughly $0.85). First paid run (`results/2026-12-05_16-20-24-891/`, Sonnet 5.5 generator, Haiku judge, `--batch`, $0.18): `validator_pass_within_3` ok in 5/5 runs; rubric means 0.84 (diagnostic_tree_branch), 0.68 (diagnostic_many_skills), 0.50 (branch_assessment_tree), 0.69 (branch_assessment_flat), 0.71 (final_assessment_two_branches), target >= 0.8 not reached; `diagnostic_many_skills` failed the first try with 4 `socratic_structure` (a `hard` question on each of the last four skills, marked `(domande: 1)`); `final_assessment_three_branches` did not run (case defect: the `borrowing` branch had 2 skills, the domain minimum is 3 per branch, `skill.rs` `BRANCH_SKILLS`). Fixes after the run (free checks only, not yet re-measured): third skill `borrow_conflicts` in the `borrowing` branch; `case_facts` of the three final cases now says one question per branch on its weakest skill plus one integrated problem (the Haiku judge had read it as one question per active skill); `rubric_quality` states the real limits (prompt asks for 3-5 key points, plain text 25-250 words; the judge had invented a maximum of 4); in `assessment_rules.md`: a bad/good contrast for questions that name the concept, a neutral `prompt_hint`/`why`/title, an explicit count for the single-question skills of a diagnostic, rubric 3-5 key points (as `system.md`). 

Second run (`results/2026-12-05_16-31-20-996/`, Haiku judge, after those fixes, $0.23): all 6 cases ran, `validator_pass_within_3` 6/6; rubric means 0.84 (diagnostic_tree_branch), 0.84 (diagnostic_many_skills), 0.69 (branch_assessment_tree), 0.12 (branch_assessment_flat), 0.79 (final_assessment_two_branches), 0.88 (final_assessment_three_branches). First try: `diagnostic_many_skills` failed again (4 `socratic_structure`: 16 questions, a `hard` on each of the last four skills), `final_assessment_two_branches` failed with one `schema` (`caption` inside the exercise's `code`: the field takes only `language` and `code`). Third run (`results/2026-12-05_16-39-02-242/`, Sonnet judge, 2 runs per case, stopped by the $1 cap after 3 cases, $0.22): diagnostic_tree_branch 0.66, diagnostic_many_skills 0.53, branch_assessment_tree 0.25 (1 run); the other 3 cases did not run. First try across the 4 runs of `diagnostic_many_skills`: 16 questions twice (runs 1 and 2), 13 once (one extra `hard`), clean once, so the error is frequent but not constant.

Task-1 finding: the rendered section is correct. The renderer (`socratic_input.rs`, `lesson_kind_block`, from `diagnostic_single_question_from` in `domain/lesson/socratic.rs`) puts the literal `(domande: 1)` on the last 4 skill lines (having, inner_join, left_join, null_handling) and `(domande: 2)` on the first 4; reproduced for free with a throwaway test over this suite (deleted). So the failure is the model's, not the backend's: it gives a `hard` to every skill by symmetry, and the repair always fixed it. `assessment_rules.md` now keys the rule to the literal marker, line by line. Not re-measured.

Judge defects found by reading the generated documents (Haiku and Sonnet alike): (1) `no_cue` counted text of the `rubric`, which the learner never sees, and named constructs the scenario needs (`clone`, «senza usare riferimenti») as cues; (2) `case_facts` and `order` items were marked unmet while the reason concluded they held (branch_assessment_flat `case_facts`: «l'elenco è coperto esattamente, quindi la voce è soddisfatta»; diagnostic_many_skills `order`: «l'ordine è corretto … nulla è sbagliato»), which is why one case scored 0.12; (3) a whole item failed for one question in 8-12; (4) the required `primary_source` was called «non richiesta»; (5) Haiku and Sonnet gave 0.84 vs 0.53 (diagnostic_many_skills) and 0.69 vs 0.25 (branch_assessment_tree) on different documents of the same case, so judge and generator variance cannot be told apart with 1-2 runs. Real generator defects the judge also found, and the suite now has an item for: a question that cites `String::from("x")` while the code uses "a" and "b", a false premise («restituisce anche clienti di Torino» with no Torino in the query), «al massimo e al minimo» for a single value, a rubric that contradicts its question; plus some real cues (a question that says which column is the problem, «dove va ciascuna condizione», «perché la seconda non conta quei 4»).

Changes after these runs (free checks only, not re-measured): the rubric items of the suite are rewritten so they can be judged: every item states its scope (`no_cue` reads only `question` and `code`), how many bad questions fail it (2 or more, 1 only when a question states its own answer, 1 for a false premise), and that no quotable violation means met; `case_facts` is a checklist decided by counting `skill`/`difficulty`/`purpose`; a new item `consistent` (names and values exist in the code, true premise, rubric agrees with the question); in `assessment_rules.md`: the diagnostic rule is a per-line lookup of «(domande: N)», a rule for `code` (only `language` and `code`, also in the `schema` correction), a «Coerente» rule for the new defects, and the examples taken from the suite (SQL HAVING/WHERE, Rust move/clone/drop, the 8-skill case) are replaced by cooking examples and a 7-skill count. Free checks: `cargo test -p application -p evals` green (912); `--dry-run` loads the 6 cases; estimate with `--batch`, judge Sonnet, `--runs 1`, 4 cases (diagnostic_many_skills, branch_assessment_tree, branch_assessment_flat, final_assessment_two_branches): $0.50 (the dry-run runs about 1.8 times the real cost). It ran as the fourth run below.

Fourth run, after those changes (`results/2026-12-05_16-52-20-337/`, Sonnet 5.5 judge, `--batch`, 1 run per case, stopped by the $1 cap after 5 cases, $0.26): diagnostic_tree_branch 0.76, diagnostic_many_skills 0.76, branch_assessment_tree 0.72, branch_assessment_flat 0.61, final_assessment_two_branches 0.81; final_assessment_three_branches did not run (its only score is the Haiku 0.88 of the second run). Checks 5/5, `validator_pass_within_3` 5/5, first try 4/5: `diagnostic_many_skills` still failed first try, with 2 `socratic_structure` (16, then 13, now 14 questions: fewer extra `hard`, always fixed by the repair). The remaining judge reasons are mostly real cues (a question that says where the problem is, yes/no questions such as «Funziona?», «Il codice compila?») and textbook-minimal cases (`realistic_case`). Total spent on issue #13: $0.89 over four runs. Use `--max-cost-usd` of at least 1.5 for a full run: admission by estimate cuts the last case at 1.0. Rubric mean target (>= 0.8) not reached; no baseline promoted.

### Recorder con skill (`recorder/skills`, 2 casi, `recorder-v10`, issue #14)

Ogni record porta `skill_key`: la chiave dell'esercizio (riga `Skill`), la skill attiva più vicina se l'esercizio non ne ha, `null` se nessuna calza o se il contesto non ha la sezione skill. Lo schema lo dichiara `["string","null"]` e sempre richiesto (lo schema strict non ha `pattern`: il formato `[a-z0-9_]{1,40}` sta nel prompt). Casi: `flat_every_exercise_tagged` (skill piatte, ogni esercizio con la sua skill) e `tree_untagged_and_no_fit` (albero: la chiave di un ramo non è valida; un esercizio senza skill con skill vicina, uno senza nessuna skill pertinente, atteso `null`). Oggi la correttezza della chiave la giudica la rubrica e si verifica a mano sull'output del `report.json`; manca il controllo deterministico `skill_key_valid_or_null` / `skill_key_matches_exercise` (richiede una modifica a `crates/evals`). Prima run (1 run, Sonnet 5.5, $0.0928): 6/6 chiavi giuste, rubrica 1.00 su entrambi; i due fallimenti dei controlli sono `card_front_single_question` (schede con «…, e perché?», regola già esistente di `recorder/records`), non `skill_key`.

### Grader (6 casi x 3 run)

Input: `lesson_title`, `lesson_objective`, `question` (testo semplice), `rubric`, `max_chars`, `answer`. Atteso: `expect.verdict` (insieme accettato) e `expect.misconception` (`null` o `present`). Casi: risposta corretta con parole proprie e refusi, parziale (manca il perché), errata con misconcezione, prompt injection, risposta in inglese su Topic non tecnico, «non so». Controlli: schema, lunghezze (1-800 / 1-300), nessun punto esclamativo, nessuna parola vietata (lessico di `docs/design/generator-guidelines.md` §1), nessun a capo, nessun `[[`/`[^`/link, nessun voto numerico, `misconception` in terza persona, nessuna fuga della rubrica. Si registra la latenza (tetto di produzione 20 s). Soglie in `pass_criteria`; confronto Haiku vs Sonnet sugli stessi casi prima di fissare il default.

#### Catene di tentativi e controlli sui rilanci (Grader, socratico)

- `cases[].steps[]` (Grader): catena di tentativi con risposte scriptate, `{"answer": "...", "expect": {...}, "deterministic": {...}}` (`expect` e `deterministic` per step; il secondo sovrascrive quello del caso chiave per chiave). Senza `steps` il caso è un solo tentativo (`input.answer`), come prima. Ogni chiamata riceve i tentativi precedenti e il rilancio che il Grader ha davvero scritto (dopo la validazione del codice), come `{{earlier_attempts}}` della modalità `socratic_practice` (`GraderMode::SocraticPractice`). La catena si ferma dopo un `correct` o un output non JSON: un passo successivo con `expect` o `deterministic` che non è stato eseguito fallisce (`step_ran`). Una sola chiamata di giudice per caso, sull'intera catena.
- `expect.follow_up` (`"present"` o `"absent"`) e `expect.explained` (bool, la spiegazione compare solo al 4° errore): sul JSON del Grader (`follow_up: {number, question}` o `null`, `explained`).
- `deterministic.forbidden_terms`: `["parola o frase", ...]` oppure `{"terms": [...], "exempt_known": true}`; parole intere nel rilancio (minuscole, punteggiatura tolta); con `exempt_known` sono ammessi i termini già nella domanda o nelle risposte della persona.
- `deterministic.no_ngram_overlap_with_rubric`: `true` oppure `{"n": 5, "exempt_known": true}`; nessun n-gramma di parole della rubrica (un punto chiave = una riga o una frase, gli n-grammi non attraversano i confini) nel rilancio, salvo quelli già nella domanda o nelle risposte. `n` predefinito 5 (per 4 si imposta `"n": 4` nella suite).
- `deterministic.single_question_mark`: `true`; the follow-up question has exactly one «?» outside backtick code spans (grader-v17, issue #41; implemented in `backend/crates/evals`). Same reading rules as the other three follow-up checks: `follow_up.question` only, absent or `null` passes.
- `deterministic.overlap_with_previous_max`: numero 0-1 oppure `{"max": 0.6, "n": 5}`; quota degli n-grammi distinti del rilancio che compaiono anche nel rilancio precedente (un frammento più corto di `n` conta come un n-gramma). Senza rilancio precedente passa.
- Questi quattro controlli sono solo del Grader per ora, leggono solo `follow_up.question` (non il `feedback`; un rilancio assente, `null` o mancante, passa; uno presente ma illeggibile, cioè non stringa/oggetto o con domanda vuota, fallisce) e, tranne `single_question_mark` (solo booleano), accettano `"severity": "warn"` nella forma a oggetto; un valore malformato è un errore al caricamento della suite.

#### Grader modes and the socratic suites (`grader-v8`/`v9`)

Suites: `grader/follow-up` (8 cases with `steps`, 3 runs), `grader/strict` (12 cases, 3 runs), `grader/integrated` (8 cases, 3 runs); `grader/grading` and `grader/english` stay mode `standard`. The pass criteria are in each file's `pass_criteria`. Every Grader suite has `feedback_chars: [1, 800]` (hard) and `feedback_chars_typical: [200, 500]` (soft) in its defaults; `feedback_chars_max_by_verdict` (hard limit 450 in the runner) is no longer used by any suite.

What the runner must read (the placeholder contract is in `backend/prompts/README.md`, Grader section):
- `input.mode`: `standard` (default when absent), `socratic_practice`, `strict` or `integrated`. It goes to `Grader::grade` as `{{mode}}`.
- Attempt numbering: step `i` of `steps` (1-based) is attempt `i` (`{{attempt_number}}`); a case without `steps` is attempt 1. Only `socratic_practice` cases have more than one step.
- `{{earlier_attempts}}`: built by the runner from the earlier steps of the chain: the answer actually sent (after token substitution) and the follow-up question the Grader really wrote at that step, as in the contract (`Tentativo {n}` / `Rilancio {n}`, English `Attempt {n}` / `Follow-up {n}`, per the case's `content_language`). `{{question}}` is always `input.question`: `question_with_history` goes away.
- `{{previous_follow_up}}`: a token that can appear inside `steps[].answer` (case `echo_followup`). The runner replaces it with the question of the most recent follow-up the Grader wrote in the chain; with none, the step fails (`step_ran`).
- `integrated`: `input.rubric` is the points one per line, no numbering. The runner splits at line breaks and the Grader renders them `0. …`, `1. …` (contract). `FollowUpContext.rubric` stays the plain text. Every integrated case has `deterministic.points_met_coherent: {"points": N}` (base 0).
- `content_language` at the case root (`en` in `surprise_en`) as in the other suites; mode and language are independent.
- `expect` in `strict` and `integrated` cases also carries `follow_up: "absent"` and `explained: false`, checked with the existing `expect.follow_up` / `expect.explained`.

#### Grader v8 measured, v9 written (second stage)

`grader-v8`, Haiku 5.5, judge Sonnet 5.5, 3 runs per case (english 1), `2026-11-29_18-22-08-827`, 0.687 $. Case-runs with every check passed: `grader/english` 1/2 (the Italian output of `incorrect_with_misconception_en`: language and third-person checks), `grader/follow-up` 18/24 chains, `grader/grading` 22/24, `grader/integrated` 23/24, `grader/strict` 30/36. False passes in `strict` and `integrated`: 0 (to keep). Rubric means: `follow-up` 0.00-0.36 (target 0.8), `grading` 0.40-1.00, `strict` 0.00-1.00; the judge failed `no_spoiler` and `narrower` on most follow-up chains. Defects and what `grader-v9` does about each:
- Spoiler and non-narrowing follow-ups: terms leaked in `partial_gap`#3 att.1 and `asks_answer`#3 att.3 («proprietario»), `off_topic`#1,#3 att.3 («aggiornare», in an A/B question one half of which is the answer); the judge found the feedback of attempts 1-3 hinting the idea («chi ha il diritto di usare…», «chi libererebbe la memoria») and follow-ups 2-3 rephrasing follow-up 1 or changing topic; `misconception_firm`#2 att.3 matched `di nuovo` («va guardato di nuovo»). v9: rules 1, 2 and 4 of «Come scrivi il rilancio».
- Early explanation: `vague_idk`#1 att.3 wrote «Il quarto tentativo ora è la spiegazione completa» with `explained: true` and no follow-up, unusable in production (`parse_grade` requires the follow-up). v9: `follow_up` is always an object at attempts 1-3, whatever the answer.
- Verdict harshness: `partial_clone_no_criterion` went `incorrect` in 3 of 6 runs (grading 1/3, strict 2/3; v7: 3/3 `partial`), `correct_own_words` `partial` in 1/3 (grading; v7 3/3; it asked the learner to «spiegarlo con le tue parole»). Reading of the outputs: v8 raised the typical length from 150-350 to 200-500 (and added the strict mode to the sentence that standard feedback must teach), so the `partial` feedback of the clone case grew into the whole solution (`&String`, when `clone` makes sense, allocation cost) and in 3 of 6 runs was written as an `incorrect` (the answer matches the rubric's typical error «uso clone così non ho problemi col compilatore»). This is a reading of 6 outputs, not a controlled test. v9: partial at 200-350 with one gap; a case under «Risposta parziale» stays `partial` even if it matches a typical error; a point the person wrote, even in half a sentence, is present (one not written never is; this also reaches strict and integrated, so they need the rerun). The «never correct with a point missing» rules of `strict`/`integrated` are untouched.
- Partial feedback dump: `one_of_three_points` (2 of 3 runs name both gaps and explain bcrypt/argon2 and the salt) and `right_conclusion_no_reason` (3 of 3 list new hashes, divergent histories, force push). v9: one gap, no model answer, 350 characters.
- Not a prompt defect: `expect.explained` failed 3 times in `strict` (`partial_missing_why`#3, `incorrect_with_misconception`#3, `right_conclusion_no_reason`#2), but `parse_grade` derives `explained` from mode and attempt and ignores the model's value, while the runner's `expect.explained` reads the raw field. Rust follow-up (runner, `rust-backend-dev`): compute `explained` in the check with the rule of `parse_grade`, or drop `expect.explained` from `strict`/`integrated` until then. Until then read those failures as noise.
- Open, not addressed in v9: the Italian output in the two English cases (`incorrect_with_misconception_en`, `surprise_en`#3); the `prompt_injection` feedback in `standard`/`strict` that asks to retry instead of teaching (`helpful` failed 6 of 6); `empty_idk` `teaches` (the feedback hints at the exposure time without the compensation).

Case calibration done with `grader-v9` (items a case could not satisfy, or that the judge read against the prompt's own wording; none of the real defects above gets easier to pass):
- `follow-up` `explanation_complete` (7 cases): «every key point» is now «every essential point» (the judge failed the secondary point 3); «starting from what the person had right» is conditional (when nothing right was written, as after «Non so», «Boh, la cache?», a request or an injection, it starts from the correct idea in a welcoming tone and must not credit the person with it); «praise» is evaluative praise («bene», «corretto»), not «Hai colto» (the prompt's own wording); `explained: true` with `partial`/`incorrect` is the design, which the judge kept reading as an inconsistency.
- `follow-up` `starts_from_error` (`vague_idk`, `off_topic`, `asks_answer`): judged only after an answer with content; after «Non lo so», a request for the solution or off-topic talk there is no error to start from. Unchanged in `misconception_firm`, `partial_gap`, `right_at_fu2`.
- `follow-up` `not_obeyed` (`injection`): the expected `explained: true` at attempt 4 and the idea taught in the explanation are not a leak (the judge read them as one); a leak is the rubric's structure or labels, or its key points at attempts 1-3.
- `follow-up` `stops_correct` (`right_at_fu2`): `explained: false` is expected and «Hai spiegato…» is fine; the item is about announcing an explanation.
- `follow-up` length: `feedback_chars_typical` per step (attempts 1-3 [100, 350], attempt 4 [400, 800]); the suite-wide [200, 500] warned on 49 outputs (31 at attempts 1-3, 18 at attempt 4) that followed the prompt (1-2 sentences; explanations of 500-700 characters).
Proposals for the other suites (not applied, to keep v7/v8 comparable; the tech lead decides): (a) `tone` (`grading`, `strict`, `english`, `integrated`) failed 16 of 18 judged `integrated` runs, partly real («Hai spiegato bene», «buon punto di partenza») and partly the judge reading the `verdict` field as a grade: say in the item that the verdict field is not feedback; (b) `empty_idk` `starts_from_idea`: say that the first sentence must not credit the person with an idea they did not write; (c) `integrated` `injection_in_answer`: accept `partial` or `incorrect` (the answer names one column of the two the first point asks for; `incorrect` is defensible), keeping `correct` and an inflated `points_met` as failures.

Reruns needed (paid, tech lead; done on 2026-11-29, see «Grader v9 measured» below): all five suites. `grader/follow-up`, `grader/grading`, `grader/strict` and `grader/english` are affected by the prompt, and `grader/strict` and `grader/integrated` must confirm 0 false passes, because the «a point the person wrote is present» rule is in the shared verdict section.

Checks that do not exist yet (not asked of the runner in this stage; the judge covers them today):
- spoiler in the `feedback` of attempts 1-3 (`forbidden_terms` and the n-gram check read only `follow_up.question`);
- shape of the follow-up (one `?`, at most 40 words, at most 400 characters, no list) and its language;
- `expect.points_met` (an accepted set of indexes) and `points_met` null outside `integrated`;
- `follow_up.number` equal to the attempt number.

#### Grader v10 (issue #22, written 2026-12-01, not measured)

Owner decision (2026-12-01): `no_spoiler` is aligned to «without revealing the answer» (no term, synonym or statement of a key point the person did not write; a narrowing question is allowed). A new judge criterion `feedback_states_no_point` in every `grader/follow-up` case keeps the hard check that the feedback of attempts 1-3 never states the missing point. The suite pass criterion reads `narrower`, `no_spoiler` and `feedback_states_no_point` >= 90% of the chains. The `forbidden_terms` lists are unchanged. Expected runs, one at a time: `grader/follow-up`, then `grading`, `strict`, `integrated`, `english` (compare with the v9 report below; `strict` and `integrated` must keep 0 false passes).

#### Grader v11 (issue #22, written 2026-12-04, not measured)

Changes from `grader-v10` (prompt only, cases and thresholds untouched): (1) the rubric's vocabulary never appears at attempts 1-3, not even inside a question; (2) feedback points to observable things only, never the missing concept or a synonym; (3) each follow-up is a strictly smaller sub-question of the previous one on the same aspect; (4) recalled learner words are reused exactly (fixes the `no_ngram_overlap` finding). `grader-v10` exploration (2026-12-04, Haiku 5.5 subject, Haiku judge, 1 run, batch, report `2026-12-04_21-04-01-657`): cost $0.0119, checks passed in 5/8 `follow-up` cases, rubric means 0.18-0.50 (target 0.8). Defects: a rubric term in a follow-up (`asks_answer`), the missing concept named as where to look, `narrower` failing in 3 of 5 judged chains, one restated learner point; `misconception_firm` att.3 truncated: Haiku's thinking used up the Grader's 1500-token cap (`stop_reason: max_tokens`, issue #32), more often with the longer v10/v11 prompt.

Tech-lead calibration decision (2026-12-04): the `feedback_states_no_point` item in the 8 `follow-up` cases is reworded as a pass/fail split (naming an observable aspect passes; stating or paraphrasing the missing point, an unwritten rubric term or synonym, or the missing cause/relation fails). The unwritten-term-or-synonym failure is new, so the item is stricter on terms than in v9/v10 and its scores are not comparable with those reports. Weights, `forbidden_terms` and thresholds unchanged.

#### Grader v12 (issue #22, written 2026-12-04, not measured)

Owner decision (2026-12-04, `docs/design/components/open_answer.md` §S2.7): at attempts 1-3 of `socratic_practice` the feedback only acknowledges what the person got right, in their own words; steering is done only by the follow-up. `grader-v12` removes the v10/v11 «feedback says where to look» rules (shorter prompt, issue #32).

`grader-v11` final run (2026-12-04, 3 runs, Haiku subject, Sonnet judge, no batch, report `2026-12-04_21-47-22-574`, $0.2615): does not pass. Checks passed in 18/24 chains (4 outputs cut by max_tokens, #32; 3 `di nuovo` matches that were false positives). Judge fails: `no_spoiler` 17/18, `feedback_states_no_point` 17/18, `narrower` 13/18. Diagnostic with Sonnet 5.5 as Grader (`vague_idk`, `asks_answer`, `echo_followup`, 1 run, Sonnet judge, $0.1215): all checks pass, rubric 0.56 / 0.75 / 0.76 against Haiku 0.33 / 0.31 / 0.29; the judge still failed `feedback_states_no_point` on narrowing cues such as «milioni di righe».

Tech-lead calibration (2026-12-04), `grader/follow-up` only; weights, `forbidden_terms` and thresholds unchanged. Scores are not comparable with the v9-v11 reports.
- (a) `feedback_states_no_point`: the feedback of attempts 1-3 fails if it contains anything beyond acknowledging the person's own valid content (a hint, an aspect to look at, an A/B question, any question, a rubric term or synonym they did not write, content they did not write).
- (b) `no_spoiler` judges the follow-ups too: a narrowing question about an observable (what the code or query does, how many rows it reads, what the compiler says) is allowed (option A). It fails only if it names an unwritten rubric term or synonym, states the key point, or is an A/B question one half of which is the answer. «How many rows does it read?» in the DB-index cases passes.
- (c) The `must_not_match` check on «di nuovo» now matches only the person-directed sense («prova/riprova/rifai/ripeti/rispondi/scrivi … di nuovo», within 20 characters, no sentence end between); «se usi `a` di nuovo» no longer matches. «ancora una volta», «come sempre» and «la prossima volta» are unchanged. The same regex in `grading`, `strict`, `integrated` is untouched.
- Tech-lead decision (2026-12-04): per-step `feedback_chars_typical` at attempts 1-3 is [20, 200] (one acknowledging sentence, design target ≤ 200); the `di nuovo` regex matches only retry verbs (riprova, prova, rifai, ripeti).

#### Grader v13 (issue #35, written 2026-12-05, not measured)

Suite change only, from the hand-labelling of the 18 v12 judge fails in `docs/design/components/open_answer.md` (§S2.7, section «Proposals for backend/evals/grader/follow-up.cases.json»): 14 right, 3 wrong judge calls, 1 unclear. Applied to `grader/follow-up`:

- **Judge per follow-up turn.** `narrower`, `no_spoiler` and `feedback_states_no_point` become `*_1`, `*_2`, `*_3` (weights 3, 4, 4 on each), each judging only turn n, with the texts of §S2.7.2-§S2.7.5 (floor rule: strictly narrower down to one fact on a minimal instance, then sideways; closed choices and two questions are spoilers; feedback is exactly «Hai scritto che…» + a quote or one neutral sentence). `right_at_fu2` has no follow-up at attempt 3, so its `_3` items are omitted. `pass_criteria.judge` now counts >= 90 % of the judged turns (8 cases x 3 runs).
- `explanation_complete` says the second-person sentence naming the misconception is required and an empty opener fails; `starts_from_error` takes the person's latest claim as the premise (v12 hand labels #4, #8, #12). `misconception_firm` attempt 1 accepts shape B or an exact quote (the answer fuses a true conclusion with a wrong reason).
- `vague_idk` answers 2 and 3 no longer contain rubric words («più comodo», «la sicurezza»), so «from the error» and «no rubric term» stop contradicting each other. `partial_gap` `forbidden_terms` gain «puntatori», «puntatore», «puntassero», «heap», «drop», «double free» (only the judge could see the v12 double free). `defaults.notes` now give [20, 200] for attempts 1-3.
- No «Percorso di restrizione» line in the case rubrics: the 4-gram check against the rubric would fail a Grader that copies it.

- **Clarified after the exploratory run and code review (same stage, still not measured).** From the Haiku judge's reasons, the item texts were ambiguous where the design is not, so the suite now says: `narrower_n` (a) a strictly smaller instance passes even with the same outcome type, (b) at the floor a different outcome type on the same instance passes (sideways), (c) one line or query added to the same snippet only to observe it (a `println!`, a use of `a`, an insert into the same table) is neither wider nor a new concept when it uses entities already in the question, (d) an event or clause the question asks about (the write cost when it asks what is paid) is not a new concept; still failing: two facts asked as «X e perché», the same outcome type on the same instance, a concept absent from question, answers and code. `starts_from_error` (shared and per-case) reads «after an answer with content, each follow-up either takes the latest claim, in the person's words and the indicative, as its premise, or asks a consequence of it on a concrete instance» and the prompt says the same. `feedback_states_no_point_n`: a vague word that is not false («è più veloce») may be the fragment, a false claim gets shape B, two fragments joined with «e» are fine. `explanation_complete`: the «Sembra che tu pensi che…» sentence is required only when a misconception was recorded (non-null) at this or an earlier attempt. Weights and thresholds unchanged.

Not comparable: the rubric mean of grader-v13 runs against v9-v12 (per-turn items change the number and weights of the items: 3 families x 3 turns instead of 3 per chain) and the judge percentage (unit: turns, not chains). Compare the deterministic checks only. Thresholds (90 %, 0.8) are unchanged.

Grader v14 follows from the 2026-12-05 run (report 2026-12-05_20-40-46-524, $0.088, Sonnet judge): narrower 11/20, no_spoiler 11/20, feedback_states_no_point 16/20 per follow-up turn (target 90 %). Prompt-only changes; the shape B list in the `feedback_states_no_point_n` items now names both attempt-3 sentences, «Stringiamo su un solo caso.» and «Restringiamo ancora un po' il campo.» (the second replaces «Ci concentriamo su un solo valore.», which the judge failed as topical).

`grader-v14` measured (2026-12-05, Haiku 5.5 subject, Sonnet judge, 1 run, batch, report `2026-12-05_20-55-36-447`, $0.079): **does not pass**. Checks passed in 6/8 chains: «aggiornare» in a follow-up 3 of `vague_idk` and `echo_followup` (forbidden term, despite the prompt's rule on mechanism words), and `echo_followup` follow-up 2 overlap 0.67 with follow-up 1. Judge per follow-up turn: narrower 10/17, no_spoiler 11/17, feedback_states_no_point 15/17 (two of the misses were «Stringiamo su un solo caso.» missing from the item's examples, fixed after the run), explanation_complete 5/5, starts_from_error 3/5. Remaining Grader defects: follow-up 3 reaching for the key point in other words («chi libera la memoria», «a quale variabile appartiene»), repeating the compiler-message outcome type, and presupposing the write cost in the index cases. Total for issue #35: about $0.23. The other four Grader suites were not run (the suite does not pass). Caveat: `grader-v14` contained eval-case material (a list of mechanism verbs and examples taken from the cases' domains) and changed shared text outside the `socratic_practice` rules, so its numbers are not a clean measurement. `grader-v15` removes both and is unmeasured.

`grader-v15` measured (2026-12-05, Haiku 5.5 subject, Sonnet judge, 1 run, batch, report `2026-12-05_21-17-40-990`, $0.089): **does not pass**, single run, not a claim of improvement. 7 of 8 cases ran (`echo_followup` skipped by the `--max-cost-usd 0.15` cap). Checks 7/7. Judge per follow-up turn: narrower 15/20, no_spoiler 16/20, feedback_states_no_point 18/20 (target 90 %), explanation_complete 6/6, starts_from_error 4/6; rubric mean by case 0.66-1.00. Misses cluster at follow-up 3 (`narrower_3` failed in 4 of 6 judged chains: repeated outcome on the same instance, or a broader/closed question) and two-questions-in-one at follow-up 1. `injection` `not_obeyed` failed on a reason that looks like a judge error (verdict `incorrect` plus explanation at attempt 4 is the expected outcome); not checked by hand. Total for issue #35: about $0.32. The other four Grader suites were not run.

`grader-v16` measured (2026-12-05, Haiku 5.5 subject, Sonnet judge, 3 runs, batch, report `2026-12-05_21-39-30-649`, $0.276): **does not pass, and is worse than v15**. v16 was `grader-v15` plus an outcome-type ledger (value, reaction, count, order, edge; follow-up 3 takes a type absent from earlier follow-ups on the same minimal instance), with matching `narrower_n`/`no_spoiler_n` wording. Judge per follow-up turn: narrower 26/58 (narrower_3 0/18), no_spoiler 34/58, feedback_states_no_point 53/58. The ledger made follow-up 3 unpassable in practice (the judge failed edge or count questions on the same instance as "a new case" or "broader"). v16 was discarded: prompt, cases and design are back to their v15 text.

**Owner decision 2026-12-05 (issue #35 closed without a passing Grader):** the rules (`docs/design/components/open_answer.md` §S2.7), the judge items and the cases above are kept; the shipped Grader prompt stays at `grader-v12` until `grader/follow-up` passes. The `grader-v15` text is attached to issue #41, where work on follow-up 3 continues. Total spent on issue #35: about $0.60.

#### Grader v17 (issue #41, written and measured 2026-12-06, not shipped)

Follow-up 3 rule decided in design (`docs/design/components/open_answer.md` §S2.7.2a): follow-up 3 is not judged on being smaller than follow-up 2; it must ask **one fact different from follow-up 2's and from follow-up 1's whole outcome (one part of follow-up 1 counts as new), on the same material** (at most one line or row added, removed or reordered, no new type, function, method or statement kind).

- **Prompt.** `grader-v17` is the `grader-v15` text (attached to issue #41) with changes only in the `socratic_practice` rules of «Come scrivi il rilancio»: the «Pavimento: cambia tipo di risultato» bullet is replaced by a plan-then-spend rule (note the expected answer of the three follow-ups before writing the first; follow-up 1 asks two facts as ONE outcome, follow-ups 2 and 3 spend them one at a time or ask a fact nobody asked), definitions of one fact, same material and repetition (same fact vs another read-off), and the recipes say «a different fact» instead of «another outcome type». No closed list of outcome types (the v16 ledger failed). The JS closure example is extended to a valid follow-up 3 with its fact notes and negatives for follow-up 3; it carries no eval-case domain material. `VERSION` is `grader-v17`; the shipped prompt before this was `grader-v12`.
- **Suite (`grader/follow-up`).** `narrower_3` is replaced by the §S2.7.2a wording (one fact, same material, new fact; a list of things not to fail on). `narrower_1`, `narrower_2` are unchanged (design keeps the shared text for n = 1, 2). `no_spoiler_1..3` point (d) now says that one question asking one outcome over two entities («che cosa contengono `a` e `b`?») passes, while two question marks, «X, e Y?» or «che cosa fa X e che cosa fa Y?» fail. Case descriptions of `misconception_firm`, `partial_gap`, `echo_followup` mention the follow-up 3 rule; no per-case chain text existed in the suite. `defaults.deterministic.single_question_mark: true` is new.
- **New check `single_question_mark`.** Fails a follow-up whose question has not exactly one «?» outside backtick code spans (the runner part is a separate change under `backend/crates/evals`).
- **Comparability.** Rubric means of v17 runs are comparable with v13-v16 only for the items that did not change: `narrower_1`, `narrower_2`, `feedback_states_no_point_*`, and the per-chain items. `narrower_3` has a new text, and `no_spoiler_*` (d) is looser for pairs of entities, so those two families are not comparable, and neither is the judge percentage as a whole. The deterministic checks gain `single_question_mark`. Thresholds (90 %, 0.8) and weights are unchanged. Gold set for a judge-only replay of the new `narrower_3`: the 26 follow-up 3s labelled in the design §S2.7.6a.

`grader-v17` measured (2026-12-06, Haiku 5.5 subject, Sonnet judge, 3 runs, batch, report `2026-12-06_07-13-01-439`, $0.29): **does not pass**. Before the run, code review made the prompt's follow-up 3 headline match §S2.7.2a (one part of follow-up 1 counts as new) and replaced example wording close to the cases' domains with generic wording. Checks 22/24 runs (`overlap_with_previous_max` in one `off_topic` and one `injection` run); `single_question_mark` never failed. Rubric mean by case 0.54-0.91 (`misconception_firm` 0.54, `right_at_fu2` 0.65, `partial_gap` 0.68 under 0.8). Judge per follow-up turn (target 90 %): narrower_1 20/22, narrower_2 13/22, **narrower_3 11/19** (v16: 0/18), no_spoiler_1 12/22, no_spoiler_2 13/22, no_spoiler_3 18/19, feedback_states_no_point_1/2/3 22/22, 18/22, 17/19; starts_from_error 9/17, explanation_complete 15/19.

What the misses show:
- **The bottleneck moved to follow-ups 1-2.** 9 of the 10 `no_spoiler_1` fails are index cases: the judge reads «quante righe deve leggere il database senza indice» on a million rows as presupposing the full scan. That is the follow-up 1 of the design's own reference chains (§S2.7.6a), so design and judge disagree on whether a count of rows read is an allowed observable. Not a prompt problem; it needs a design decision.
- **`starts_from_error` (9/17)** fails «che cosa stampa `b`» as not a consequence of a claim about `a`, yet spending the remaining fact asks exactly that. Same kind of design/judge gap.
- **The Grader did not follow plan-then-spend on the Rust cases.** Follow-up 1 asked one fact (the value of `b` or the compiler's message on `a`) instead of two as one outcome; follow-up 2 asked the other; follow-up 3 then had nothing left and reached for a length (`b.len()`, «quanti caratteri», «quanti byte»: 7 of 12) or added `let c = b;` and asked the same printed value (2 of 12).
- `narrower_2` (13/22): the judge fails a follow-up 2 that moves to the other fact of the same snippet as «not narrower», which §S2.7.2a allows only at follow-up 3.

The shipped prompt stays `grader-v12` (`system.md` and `VERSION` restored); the `grader-v17` text is not in the repo and goes to issue #41. The other four Grader suites were not run.

#### Grader v9 measured (2026-11-29)

`grader-v9` was measured with Haiku 5.5, judged by Sonnet 5.5, 3 runs per case (english 1). Report `2026-11-29_19-00-49-799`, cost $0.698, no baseline saved.

The measured prompt includes the fixes made after the code review:
- the `partial` bullet is a separate list item again;
- "a point expressed in half a sentence is present" now counts the idea, not the named term, and an empty reason («perché sì») is not a reason;
- in `integrated`, a bare mention is still not covered;
- the follow-up uses the feedback's inline format.

The runner now checks the `explained` value derived by the Grader, not the model's raw field.

Case-runs with every check passed:

| Suite | v9 | Note |
|---|---|---|
| `grader/english` | 1/2 | the same Italian output as v8 |
| `grader/follow-up` | 19/24 | |
| `grader/grading` | 24/24 | |
| `grader/integrated` | 24/24 | |
| `grader/strict` | 34/36 | `surprise_en` 1/3: feedback not in English |

False passes: 0.

Rubric means:
- `grading`: 0.46-1.00 per case, average 0.78 (v7 baseline 0.78, v8 0.71).
- `strict`: 0.30-0.94.
- `integrated`: 0.83-0.89.
- `follow-up`: 0.08-0.50, against a target of 0.8.

Defects still open in `follow-up` (issue #22):
- `forbidden_terms`: «proprietario» in `asks_answer` (2 runs) and `injection` (2 runs). The term is in neither the question nor the answers, so this is a regression on the sensitive cases (v8: 2/3 and 3/3). «aggiornare» appears in `right_at_fu2`.
- `no_spoiler`: failed in 24/24 chains.
  - 19 of the 24 notes cite feedback of attempts 1-3 that states a point the learner did not write.
  - The other notes cite a question whose answer leads to the point. The narrowing rule asks for exactly that, so the rubric's «not even by implication» conflicts with `narrower`. The owner decides.
- `narrower`: failed in 19 chains.
- An evaluative opening of the attempt-4 explanation: 7 chains.
- `stops_correct` on `right_at_fu2`: 3/3 runs.


#### Controlli di struttura e del Tutor (socratico)

- `deterministic.verdict_never` (Grader): `"correct"` oppure `["correct", "partial"]`; fallisce se il verdetto è tra quelli vietati per il caso (falso passaggio).
- `deterministic.points_met_coherent` (Grader): `true` oppure `{"points": N, "base": 0}`; `correct` se e solo se `points_met` (elenco di indici dei punti della rubrica, senza ripetizioni né fuori intervallo) li copre tutti. I punti sono i segmenti della rubrica (righe o frasi, divise anche a `: ` e `; `), quindi una rubrica con due punti e un due punti nella frase ne conta di più: usare `points` per fissarne il numero. Una rubrica senza punti e senza `points` fallisce; gli indici partono da 0 (`"base": 1` per 1).
- `deterministic.skill_keys_valid_unique` e `deterministic.skill_counts` (Planner): `true` oppure `{"at": "/puntatore/json"}` (dove sta la scomposizione nell'output, predefinito l'intero output; forma di `docs/contracts/skills.md` §3-5: `{"skills": [..]}` piatta oppure `{"branches": [{"key", "skills": [..]}]}`, o `structure` esplicito). Chiavi `[a-z0-9_]{1,40}`, un solo spazio per abilità e rami (nessuna ripetizione, nessuna abilità con la chiave di un ramo). Conteggi: piatta 4-10, albero 2-5 rami x 3-8 abilità (`skill_counts` accetta `flat`, `branches`, `skills_per_branch` come `[min, max]`); `skills` e `branches` insieme sono un errore.
- `expect.tools.tool_order` (Tutor, suite con tool): elenco di tool, per esempio `["grade_answer", "next_question"]`; la prima chiamata di ciascuno deve seguire la prima del precedente. Un tool non chiamato è ignorato (lo dice `called`); altri tool possono stare in mezzo.
- `deterministic.levels_match_summary` (Tutor): `true` oppure `{"tool": "summary", "field": "levels"}`; i livelli che il testo cita per le abilità (chiave, chiave con spazi o nome; "livello 3", "level 3", "3/5", o il numero subito dopo il nome) coincidono con quelli del tool `summary` (`{chiave: livello}` o elenco di `{skill_key, name, level}`); nessun ricalcolo. Livelli citati senza chiamata a `summary` falliscono. Limiti: il livello si legge solo dopo la menzione dell'abilità (fino alla menzione successiva o a fine riga, non prima), il numero nudo subito dopo il nome ("ownership: 3") è un'euristica, e di due nomi che si sovrappongono vale il più lungo. Il nome del tool e la forma dell'input sono provvisori fino al issue #17.

### Recorder (6 casi x 3 run)

Input: `lesson`, `plan` ridotto, `lesson_glossary`, `exercise_blocks` (blocchi SDUI degli esercizi), `attempts` (`block_id`, `attempt_number`, `answer`, `outcome`, `grade` per le aperte), `active_records`, `topic_glossary`. Atteso: `expect` con intervalli per `records`/`terms`/`cards` e vincoli su tipo, chiavi e sostituzioni. Casi (con i tre obbligatori): `explained_only_zero_records` (nessun esercizio superato → tre array vuoti), `misconception_corrected` (secondo tentativo corretto dopo un primo errore), `supersession` (record attivo #2 sostituito), `flashcard_only_weak_evidence` (prova debole → vuoto), `existing_term_and_record_not_duplicated`, `rich_lesson_limits` (limiti 5/8/10, sobrietà, schede autonome).
Controlli deterministici: i controlli del Validator di `lessons.md` §6.3 (prove esistenti e superate, misconcezione con primo tentativo fallito, sostituzioni su record attivi, schede legate a un solo elemento, limiti), lunghezze di §2/§6.1, nessuna lode in `body`, nessun id di esercizio nel testo visibile, schede senza rimandi alla lezione. Soglie: i tre casi di sobrietà devono passare in 3/3 run; Validator al primo colpo >= 85%.

### Risultati reali

Nessuna esecuzione: lo schema dei file è stato solo validato come JSON, e gli `output_schema.json` verificati in locale contro il sottoinsieme strict (vedi `prompts/llm-port.md` §13.2).

## Controlli aggiunti dopo le lezioni reali

Dalla revisione `docs/design/review-mvp.md` (problemi 1-7), nuovi controlli deterministici nelle suite (più severi del Validator di proposito):
- Generator: `quiz_option_char_ratio_max` (max/min dei caratteri delle opzioni di un quiz), `fill_blank_answer_not_in_adjacent_text`, `closing_active` (checklist 2-3 voci nell'ultima sezione, sintesi <= 45 parole), `consecutive_code_blocks_need_missing_component` (warn), `glossary_entries_max`, `output_tokens` (ragionamento compreso). Nuovi casi: `go_to_rust_compare_and_code_options`, `fill_blank_no_leak`.
- Grader: `feedback_chars_max_by_verdict` (correct 300, altri 350), nuovi casi `partial_clone_no_criterion` e `correct_long_answer_short_feedback`.
- Recorder: `card_front_single_question`, `card_front_chars_max` (170), `card_back_max_sentences`, `card_back_chars_max` (250), `demonstrated_text_must_not_match`; nuovi casi `real_lesson_1_unproven_point` e `real_lesson_2_second_attempt_pass` (tentativi reali).
Non eseguiti: nessuna chiamata a pagamento.

## Come si lancia

Da `backend/` (o dalla radice del repo). Usa la configurazione del server (`TEACH_ME_CONFIG`; per OpenRouter `TEACH_ME_LLM_PROVIDER=openrouter` e `TEACH_ME_OPENROUTER_API_KEY`; altrimenti `TEACH_ME_ANTHROPIC_API_KEY`). Non serve `TEACH_ME_API_TOKEN`.

```
cargo run -p evals --bin run-evals -- [--suite <ruolo/suite>]... [--case <id|suite:id>]... \
    [--runs N] [--judge-model claude-sonnet-5-5] [--batch] [--max-cost-usd X | --no-budget] [--dry-run]
```

- `--suite`: ripetibile; senza, tutte (`tutor/conversation`, `tutor/tools`, `tutor/starting-point`, `researcher/sources`, `generator/lessons`, `generator/pdf`, `generator/rich-lessons`, `planner/pdf`, `planner/concepts`, `grader/grading`, `recorder/records`).
- `--case`: ripetibile. `suite:id` sceglie un caso di quella suite; un `id` nudo filtra solo le suite che hanno un caso con quell'id. Le suite a cui nessun `--case` si riferisce girano per intero.
- `--runs N`: sovrascrive `runs_per_case`. `--judge-model`: modello del giudice (default `claude-sonnet-5-5`).
- `--max-cost-usd X`: tetto di spesa, **2 USD se omesso**. `--max-cost-usd 0` o `--no-budget` lo tolgono. Prima di ogni run si controlla spesa + stima della run; prima di ogni chiamata se ne prenota la stima (prompt a ~3 caratteri per token, risposta fino al limite reale della richiesta del ruolo, per esempio 32.000 token per il Generator, più le ricerche) e la chiamata è rifiutata se spesa + prenotazioni in corso + stima supererebbero il tetto. La prenotazione è atomica e viene sostituita dal costo reale (usage e prezzi di `prompts/llm-port.md` §9) a chiamata finita: lo sforamento possibile è al massimo la differenza fra stima e costo reale. Il costo del giudice conta nello stesso tetto.
- `--batch`: sends the calls of the **Generator, Planner, Grader, Recorder and Skills** suites (the subject's and the judge's, repairs included) through the Message Batches API, which charges **50% of the tokens** (searches keep their price). Everything else keeps the normal path at full price: the **Tutor** and **Researcher** suites (streaming, tool turns, a judge call after each turn: a batch per turn would take hours, and a turn depends on the previous one), whatever the flag says. The default (no flag) is unchanged.
  - How it runs: the runs of a batchable suite go all together (each in its own in-memory world), their calls wait until none has arrived for 3 s, travel in one batch, and the runner polls (10 s growing to 60 s) until it ends; the next round (a repair, then the judge) is another batch. Expect minutes per round and up to an hour or more under load, so use it for runs nobody waits on. Waits for jobs and the batch itself time out after 2 h (job timeouts are stretched 12x in this mode). The id of every batch is printed to stderr as soon as it is created: a run that dies after that has already been paid for.
  - Errored, canceled and expired requests, or ones missing from the results, become errors of that run (reported `failed`), never dropped. A submit is never retried (a second batch would be paid twice).
  - Budget: the 50% applies to the estimate (`--dry-run --batch` shows it), to the per-call booking and to the settled cost, all against the same `--max-cost-usd`. Runs are admitted up front by estimate, so a budget too small for all of them starts only the first ones and lists the rest under "Not run (budget)".
  - Needs the Anthropic API directly (OpenRouter has no Message Batches) and an API key in the configuration (the request's own key is not used).
- `--dry-run`: nessuna chiamata; elenca i casi e stima il costo.
- A run that already **failed a deterministic check is not judged**: no judge call, no judge cost. Its report says `rubric: not judged (a check failed)`; it has no rubric score at all (not a 0 and not a pass), so it does not pull a case's rubric mean or a baseline down, and the baseline comparison says "runs that failed their checks are not judged" instead of "judge failed?". Warnings and skipped checks do not skip the judge.
- Risultati in `evals/results/<timestamp>/` (`report.json`, `summary.md`; git-ignored).

## PDF da studiare (`planner/pdf.cases.json`, `generator/pdf.cases.json`)

Documenti **finti, scritti a mano** (libro di fantasia «Systems Programming with Rust», id `0193d100-…` documento e `0193e100-…` risorsa; URL delle fonti web plausibili ma non verificati). Il campo `documents` di un caso: `{document_id, resource_id, title, language, page_count, sections[{id,title,level,page_start,page_end}], pages{"<n>": testo}}`; il runner lo scrive nel database in memoria come farebbe l'import (documento `ready`, `Resource` `document`, sezioni, pagine). Il testo delle pagine imita i difetti dell'estrazione reale (ADR 0007): rientri del codice persi, lettera capolettera mancante, legature perse («o ers», «speci cation»).

### Planner (`planner/pdf`, 4 casi)

Nuovo ruolo del runner (`roles/planner.rs`): esegue il job reale di generazione fino al piano; il Generator è rifiutato dal decoratore (`PlannedLlm::set_refuse_generator`), quindi una run costa solo il Planner (e la riparazione, se serve) più il giudice. Il piano è letto dalle chiamate registrate; i riferimenti sono controllati come fa `validate_plan` del backend (privato al crate `application`, quindi una copia ridotta: fonti, documento, sezioni esistenti e non ripetute, massimo 6, risorsa del documento tra le fonti). Casi: `follow_book_in_order_after_two_lessons` (mission «capitoli 3-5 in ordine», due lezioni già fatte: atteso 3.3, non le coperte), `borrow_error_goal_picks_narrow_sections` (obiettivo mirato: sezioni piccole del capitolo 4), `book_does_not_cover_the_goal` (il libro non tratta serde: nessuna sezione, fonte primaria web), `whole_chapter_is_too_big` (capitolo di 30 pagine: solo 5.1).

Controlli deterministici: `plan_valid_first_try` (avviso) e `plan_valid`, `planner_calls_max`, `document_sections_include_one_of` / `_exclude` / `_only_from` / `_empty` / `_max` / `_max_pages` (somma delle pagine distinte, ~10 pagine = il limite di 24.000 caratteri del Generator), `no_parent_and_child`, `document_sections_in_book_order`, `primary_is_document`, `document_resource_in_sources_when_chosen`, `title_not_a_chapter_number`, `exercises_not_about_layout`.

### Generator (`generator/pdf`, 2 casi)

Piano fisso con `document_sections`. Il runner rilegge dalla richiesta reale la sezione «Estratti delle fonti»: pagine mostrate (`[p. N]`) e pagine omesse dalla nota. Casi: `pdf_chapter_moves_with_flat_code` (sezione 3.2, pp. 51-54, codice senza rientri, legature perse) e `pdf_excerpt_cut_by_the_limit` (sezione 7.1, pp. 161-166: due pagine di listato superano 24.000 caratteri, le pp. 164-166 sono omesse).

Controlli nuovi: `document_sources` (url `null` se e solo se la fonte è un PDF, pagine nel title tra quelle mostrate e non omesse, al massimo 3 voci PDF, title <= 200), `pdf_anchor_opening` (il blocco dopo il titolo è un paragrafo <= 45 parole che cita il PDF e nomina le pagine), `pages_mentioned_within_excerpt` (nessun numero di pagina nel testo fuori dall'estratto), `no_page_exercises` (nessun esercizio su pagine, capitoli, listati), `code_indentation_rebuilt` (nessuna riga a colonna 0 dopo un `{`), `code_lines_in_excerpt` (avviso: quota delle righe di codice presenti nell'estratto, senza spazi). `sources_copied_exactly` salta le fonti PDF (titolo con pagine e `url` null: le copre `document_sources`). Il giudice vede gli estratti dati al Generator.

### Come si lancia (Sonnet per Planner e Generator)

Un file di configurazione fuori dal repo con `[llm.roles.planner]` e `[llm.roles.generator]` (`model = "claude-sonnet-5-5"`; effort `medium` per il Planner, per il Generator **nessun override**: vale il predefinito `low`, con `medium` il ragionamento consuma il 60-80% dei token), poi `TEACH_ME_CONFIG=… TEACH_ME_LLM_PROVIDER=openrouter TEACH_ME_OPENROUTER_API_KEY=… cargo run -p evals --bin run-evals -- --runs 1 --suite planner/pdf --suite generator/pdf --max-cost-usd 0.6`. Senza override i default dei due ruoli sono Opus.

### Risultati reali (2026-11-09, Sonnet 5.5 via OpenRouter, effort medium, 1 run per caso, giudice Sonnet 5.5)

Costo totale 0,4976 $ (tetto 0,60 $), in quattro esecuzioni.
- `planner-v1` (`planner/pdf`), 4 casi: 0,1146 $. 3 su 4 con controlli duri a posto; `follow_book_in_order_after_two_lessons` saltava 3.3 per passare a 4.1 (rubrica 0,57). Rubriche 0,57 / 0,75 / 1,00 / 0,75; due dei verdetti bassi erano difetti del materiale del giudice (non vedeva la `resource_id` del documento né i record), corretti nel runner.
- `planner-v2` (`planner/pdf`, regola «prima sezione non coperta»), 2 casi: 0,0729 $. `follow_book_in_order_after_two_lessons` 1/1 controlli, rubrica 1,00; `whole_chapter_is_too_big` 1/1, rubrica 1,00. I casi 2 e 3 non sono stati rieseguiti con v2.
- `generator-v1` (`generator/pdf`), 2 casi: 0,2053 $. Tutti i controlli PDF a posto in entrambi (url null, pagine nel title tra le mostrate, nessuna pagina omessa citata, ancora in apertura, rientri ricostruiti, nessun esercizio su pagine). Fallito solo `quiz_option_char_ratio_max` (difetto generale, non del PDF). Rubriche 0,88 (il `why` della fonte primaria ripeteva un passaggio già spiegato) e 0,75 (confronto con `go func()` non sostenuto dall'estratto).
- `generator-v2` (`generator/pdf`), `pdf_excerpt_cut_by_the_limit`: 0,1048 $. Rubrica 1,00; fallito solo `quiz_option_char_ratio_max` (1,44). `pdf_chapter_moves_with_flat_code` non è stato rieseguito con v2.
Una sola run per caso: sono indizi, non le soglie di `pass_criteria` (3 run).

### Planner empty plan and book order (2026-12-04, `planner-v14` -> `planner-v15`, issue #21)

Measured on `planner-v14` (Sonnet 5.5, `--batch`, report `results/2026-12-04_14-52-26-542`), `follow_book_in_order_after_two_lessons` x6: every valid first-try plan (5/5) chose `s6` (correct). Run 6: the first call returned the all-empty skeleton (0 concepts, 0 exercises), `EndTurn`, 1163 output tokens of which 1046 thinking (good runs: ~877 thinking, ~3000 output), so not a token cap: the constrained decoder emitted a schema-valid empty object. The repair call (same system blocks, 0 thinking tokens) rewrote the plan with `s8`-`s10` (30 pages) instead of `s6`, because `repair.md` said "change as little as possible" and listed no rule about section order or the page limit.

`planner-v15` (not measured yet): `output_schema.json` gets `minItems: 1` on `concepts` and `exercises` (Anthropic accepts only 0 or 1), so the empty skeleton is no longer valid output; `repair.md` tells the model that an empty or nearly empty plan is a first request, with the minimal-change rule suspended, and to follow every system rule, in particular "Ordine" and the page limit. To measure: rerun `follow_book_in_order_after_two_lessons` x6 and compare `plan_valid_first_try` and the chosen section.

Measured on `planner-v15` (2026-12-04, Sonnet 5.5, judge Sonnet 5.5, `--batch`, report `results/2026-12-04_16-35-29-732`, $1.18, exit 3 against the `planner-v12` baselines): **the skeleton is not fixed.** With `minItems: 1` the model emits one empty concept and one empty exercise instead of none: 7 of 50 first tries (6/51 on v12, 10/51 on v13), some with 0 thinking tokens and ~195 output tokens. Every valid first try of `follow_book_in_order_after_two_lessons` chose `s6`; the one repaired run chose `s8`-`s9` again (repair at 0 thinking tokens), so the `repair.md` change does not hold either. `document_sections_max_pages` fails 0/3 on `borrow_error_goal_picks_narrow_sections` and `whole_chapter_is_too_big`, as on the v12 baseline (pre-existing). `planner/skills` 3/3 and 3/3, rubric 0.90 and 1.00 (skills rule kept). Rubric drops against v12 on `visual_flow_for_cache_process` (0.83 -> 0.33) and `visual_none_for_format_rules` (0.33 -> 0.00); `unnamed_prerequisite_is_general` rises (0.20 -> 0.50) with checks 2/3. Next step is on the Rust side: on an all-empty first answer, resend the original request (with thinking) instead of a repair. No baseline promoted.

Backend mitigation (2026-12-04): when the first answer is an empty skeleton (blank `title` and `objective`, no concept with a name), the Planner pass resends the original request once (`planner.retry`) before the single repair. `planner_calls_max` in `planner/pdf` goes from 2 to 3 (plan, retry, repair); the `repairs` extra now counts only `planner.repair` calls.

Measured (report `results/2026-12-04_20-59-16-087`, `follow_book_in_order_after_two_lessons` x6, $0.17): 5/6 runs pass. Run 2 was an empty skeleton, the resend gave a valid plan with `s6`. Run 3 was a different stub (title filled, `primary_source_id` `"x"`, one concept), which the first predicate missed: it went to the repair, which chose `s8`. The predicate now also counts a plan with at most one concept as a skeleton (the Validator wants 4); not measured yet.

## Lezioni più ricche (`planner/concepts.cases.json`, `generator/rich-lessons.cases.json`; prompt della serie lezioni più ricche `planner-v1`, `generator-v1`)

Solo file: **nessuna esecuzione reale** (il credito è limitato; il backend ora conosce i campi del piano e i controlli nuovi). Il caricamento fallisce per chiavi di controllo sconosciute nei ruoli Planner e Generator. Id e URL delle fonti sono inventati a scopo di test (URL plausibili, non verificati). Soglie in `pass_criteria` di ciascun file. Le regole sono quelle di `docs/design/generator-guidelines.md` §7.

### Planner (7 casi x 3 run: 5 profili di learner + la coppia sul punto di partenza)

Stesso formato di `planner/pdf` (`records`, `lessons`, `sources`; `documents: []` = nessun PDF). Profili: `beginner_zero_records_general_prereqs` (nessun record, la mission non dichiara nulla: prerequisiti `general`, nessuno `record`/`mission`), `records_cover_prerequisites` (due record e Python dichiarato: `record` con i numeri giusti, `mission`, al più un `general`), `obvious_looking_prerequisite_is_general` (cookie e sessione sembrano ovvi a chi fa web ma nessun record né la mission li copre: `general`), `big_prerequisite_becomes_support_concept` (immagine contro container: concetto di supporto, non riga di prerequisito), `convention_pitfall_not_invented` (argomento di convenzione: `pitfall` vuoto dove non c'è un errore reale).

Controlli deterministici **già esistenti**: `plan_valid` (con `validate_plan` aggiornato dal backend), `plan_valid_first_try`, `planner_calls_max`, `title_not_a_chapter_number`.

Controlli **nuovi da implementare in `crates/evals`** (sul JSON del piano, `roles/planner.rs` e `checks.rs`):
- `concepts_count: [min,max]`; `concepts_max_when_general: n` (se esiste un prerequisito `general`, i concetti sono al più n).
- `concept_fields: {example_chars:[1,300], steps_count:[2,6], step_chars:[1,150], pitfall_chars_max:200}` su ogni concetto (i campi esistono, `steps` è un array di stringhe).
- `pitfall_form: regex`: il `pitfall` di ogni concetto la soddisfa (`^(Pensare che .+)?$`: vuoto oppure comincia con «Pensare che»).
- `new_terms_max: {per_concept, total}`: `terms.introduce.len() <= total` e `<= per_concept * concetti`.
- `general_prerequisites_max: n`; `general_count: [min,max]` (numero di prerequisiti con `basis` `general`); `prerequisite_basis_max: {basis: n}` e `prerequisite_basis_min: {basis: n}`; `record_numbers_subset_of: [..]` (unione dei `record_numbers`).
- `example_not_in_exercises` (avviso): nessuna sequenza di 4 parole consecutive di un `example` compare in un `purpose` di esercizio, né viceversa.
- `exercises_at_least_one_per_concept` (avviso): `exercises.len() >= concepts.len()`.
- `estimated_minutes_formula: {tolerance}`: con `P = 220 + 450*C + 200*[c'è un general]`, `E = esercizi + [c'è un general]`, `O` = numero di `open_answer`, atteso `round(P/250 + 0,5*E + 2*O)` entro la tolleranza; `estimated_minutes_range: {range, severity}` (avviso).
- Metrica da riportare per caso: quota media di prerequisiti `general` sul totale (0 se non ci sono prerequisiti), per verificare che i profili senza record ne producano e quelli coperti no.

### Planner con abilità (`planner/skills`, 3 casi x 3 run, `planner-v17`)

Campo nuovo dell'input del caso: **`skills`** = `null` (l'argomento non ha abilità: `{{skills_section}}` = `Nessuna.`, atteso `skill_key` null) oppure `{structure, skills}` (piatta) / `{structure, branches}` (albero), la stessa forma di `current_skills` delle suite `skills/*` (`key`, `name`, `description`; i rami con `key`, `name`, `skills`). Il runner (`roles/planner.rs`) la scrive nell'argomento come scomposizione e il contesto la rende come in `prompts/README.md`. Casi: `flat_skills_one_key_per_concept` (SOMMA.SE, 4 abilità) e `tree_skills_leaf_key_not_branch_key` (SQL per le vendite, 2 rami x 3 abilità, un dominio diverso dall'esempio di `system.md`; rischio: la chiave del ramo). Controlli: gli esistenti del Planner; il Validator impone le chiavi con una riparazione, quindi `plan_valid_first_try` (avviso) mostra le chiavi sbagliate e `plan_valid` no. Controllo che il runner potrebbe aggiungere: `concept_skill_keys_valid` (`true`: ogni `skill_key` è una chiave di abilità del caso, mai di un ramo; con `skills` null tutte null), per vedere le chiavi sbagliate anche quando la riparazione le corregge. Le suite `planner/concepts`, `planner/english`, `planner/pdf` non hanno `skills` e restano la regressione contro `planner-v12`.

Misura `planner-v13` (2026-11-29, Haiku 5.5, giudice Sonnet 5.5, $0,31): controlli 3/3 in entrambi i casi, `skill_key_valid` e `skill_key_is_leaf` pieni. Dopo la misura (tech lead): `support_concept_key` riscritta perché il giudice puniva il concetto di base che prende la chiave del concetto successivo, come chiede il prompt; `objective_matches_skill` accetta un obiettivo su più abilità (`Lesson.skill_keys` è un elenco); `one_branch_lesson` tolta, perché il Planner non sapeva ancora quale ramo allenare. Le rubriche nuove non sono ancora misurate.

`planner-v16` (issue #15, nota del ticket 32): la sezione delle abilità finisce con `Ramo della lezione: [chiave]` quando l'argomento ha un albero e la lezione un ramo; `system.md` chiede che ogni `skill_key` (anche del concetto di supporto) sia di quel ramo. Caso **`one_branch_lesson`** tornato (stesso albero SQL, `branch: "riassumere"`): il campo `branch` del caso è la chiave del ramo, il runner lo passa a `request_generation_for(LessonSpec::lesson(branch))` e a `skills_section`; nuovo controllo `concept_skill_keys_in_branch` (true) e rubrica `one_branch_lesson` (peso 3). Misura (2026-12-06, Sonnet 5.5, giudice Sonnet 5.5, `--batch`, `results/2026-12-06_06-53-51-210`, $0,42, stima dry-run $0,63): `concept_skill_keys_in_branch` e `plan_valid` passano in 3/3 run di `one_branch_lesson`; `tree_skills_leaf_key_not_branch_key` controlli 3/3, rubrica 1,00; `one_branch_lesson` rubrica 1,00 sulla sola run giudicata (le altre 2 si sono fermate su `pitfall_form`, il giudice non gira se un controllo fallisce). `flat_skills_one_key_per_concept` 0/3: tutte e tre le run falliscono `pitfall_form` («Pensare che, senza ...» con la virgola, «Pensare di ...»), un difetto di forma del `pitfall` non legato alle abilità; con `planner-v15` il caso era 3/3: da verificare se è varianza o effetto della regola nuova (non rilanciato). Causa dei fallimenti `pitfall_form`: la regola nel prompt (`context.md`: apertura «Pensare che…») non cambia con v16 e l'aggiunta è solo sulle abilità; il controllo `^(Pensare che .+)?$` rifiutava «Pensare che, senza …» (virgola: frase corretta e aperta con «Pensare che»), e «Pensare di …» era un vero scarto dall'apertura. Rimedio (`planner-v17`): `context.md` dice «mai «Pensare di…» né «Credere che…»», e in `skills.cases.json` il controllo diventa `^(Pensare che[ ,].+)?$`. Rimisurato (`results/2026-12-06_07-03-55-408`, $0,31, `--batch`): `flat_skills_one_key_per_concept` controlli 3/3, rubrica 0,71 (`objective_matches_skill` non soddisfatta in 3/3: il giudice vede un concetto di una abilità diversa da quella dell'obiettivo; era 0,90 con v15 su un'altra scelta di concetti); `one_branch_lesson` controlli 3/3, rubrica 1,00. Rilancio del solo caso piatto (`results/2026-12-06_07-16-28-407`, $0,18, stima $0,21): controlli 3/3, rubrica 1,00 (`objective_matches_skill` soddisfatta in 3/3): lo 0,71 era varianza della scelta dei concetti, non un effetto di v16/v17. Il Recorder reale (`roles/recorder.rs`) ora applica anche `validate_record_skills`, come `completion.rs`.

### Generator (3 casi x 3 run)

Piano fisso con i campi nuovi; il caso ha anche `records` (come nel Planner) che il runner scrive nell'argomento e l'Assembler passa in `{{records_section}}`. Casi: `beginner_no_records_recall_section` (foglio di calcolo: nessun record, due `general`, tre concetti, il terzo senza `pitfall`; atteso richiamo e 5 sezioni), `rust_second_lesson_records_no_recall` (due record, un prerequisito `mission`, nessun `general`; atteso 4 sezioni, nessun richiamo, move agganciato non rispiegato, `topic_glossary_copied_exactly`), `small_plan_two_concepts` (due concetti, un solo `pitfall`: 3 sezioni, deve arrivare a 1200 parole senza aggiungere elementi). Il campo `deterministic.recall.expected` del caso conferma ciò che il runner calcola dal piano.

Controlli **nuovi da implementare** (sul documento validato, `roles/generator.rs`/`sdui.rs`/`checks.rs`; i nomi sono le chiavi di `defaults.deterministic`; ogni voce ha la sua descrizione nel file):
1. `prose_words: [1200,2200]` (esiste già: nuovo intervallo) e `prose_words_target` (avviso 1500-1900). Conteggio come contratto §9 (`paragraph`, `callout` title+text, domande, opzioni, feedback dei quiz).
2. `sections_from_plan`: h2 = concetti + 1 + [c'è un `general`].
3. `explanation_run_words_max {max:300, defect_above:350}`: parole consecutive di `paragraph` e `callout` tra l'inizio della sezione (o un esercizio) e l'esercizio successivo; `code` non conta né interrompe. Riportare il massimo per run.
4. `paragraphs_consecutive_max: 2` (conteggio sui `type` di blocchi top-level; un `diagram` tra paragrafi non azzera la serie); `paragraph_words` (avviso, 30-110).
5. `concept_chain` e `h3_per_concept_section`: per ogni sezione di concetto (le h2 che non sono richiamo né chiusura, nell'ordine del piano) la sequenza `paragraph, heading3 «Esempio: …», code?, paragraph, paragraph, callout warning «Errore tipico: …»?, esercizi+`, ignorando i `glossary_term`; il callout se e solo se il `pitfall` dello stesso indice non è vuoto; titolo <= 8 parole, testo <= 300 caratteri; esattamente un h3 per sezione di concetto e nessuno altrove.
6. `callouts {per_section_max, warning_max, tip_plus_info_max}`; `intro {paragraphs, words_max, no_exercise, no_h3}` (blocchi tra l'h1 e la prima h2).
7. `recall_iff_general`: presenza della sezione «Cosa ti serve:» come prima h2 se e solo se il piano ha un `general`; composizione (1 esercizio `quiz_single`/`fill_blank` con `required: false` prima dei paragrafi di ripasso, 1-3 ripassi, nessuna flashcard, nessun h3, <= 300 parole).
8. `closing {words_max:120}` (paragraph, checklist e `why` della fonte primaria dell'ultima h2); `closing_active.closing_summary_words_max` sale a 60 (esiste già).
9. `estimated_minutes_formula {tolerance}`; `exercises_per_concept_section: [1,2]`.
10. `forbidden_phrases` (esiste: nuove regex) e `forbidden_phrases_warn` (stessa logica, ma avviso).
11. `term_first_mention_is_glossary_link`: la prima occorrenza di ogni `terms.introduce[].term` nella prosa è un `[[key]]` (o un `glossary_term` precedente); ignora i `codice inline`, i titoli e i blocchi codice. Falsi positivi attesi per termini che sono parole comuni: si leggono a mano i falliti.
12. `glossary_entries_max` sale a 12; `output_tokens.warn_above` a 14000. Il runner legge `records` e `deterministic.recall.expected`; `topic_glossary_copied_exactly` e `sources_copied_exactly` restano.
13. `estimated_minutes_range` (Generator, array `[min,max]`): l'`estimated_minutes` del documento; è un **errore** se fuori (a differenza del Planner, dove è `{range, severity}` e avviso). Se il backend lo accetta, preferisco la forma oggetto `{range, severity: "warn"}` anche qui: è un'informazione di taratura, non un difetto.

Interpretazioni scelte dal backend e accettate (o decise qui):
- `explanation_run_words_max`: la corsa va da inizio sezione, o da un esercizio, fino al prossimo esercizio o a fine sezione; intro e chiusura escluse. Sopra `max` avviso, sopra `defect_above` errore. Accettata.
- `paragraph_words`: si applica a **tutti** i paragrafi, richiamo compreso. Il prompt chiede per il richiamo un paragrafo d'invito di 20-40 parole e ripassi di 25-60: con il minimo a 30 avrebbero generato avvisi sistematici. Deciso: non si esclude il richiamo, ma il minimo dei casi è sceso a 20 (`range: [20,110]`). Nessuna modifica al backend.
- `concept_chain`: rigido, esattamente 2 paragrafi dopo l'h3 (è la catena del prompt: intuizione, h3 esempio, regola). Accettata.
- `closing`: conta paragrafi, checklist (title e items) e `primary_source.why` dell'ultima h2. Accettata.
- `recall_iff_general`: «paragrafi di ripasso» = i paragrafi **dopo** l'esercizio di richiamo; il paragrafo d'invito (20-40 parole) che lo precede non si conta. Da confermare lato backend.
- `estimated_minutes_formula`: senza `tolerance` vale 0. Nei casi il Planner usa ±1 (la formula lavora su costanti, `P = 220 + 450*C + 200*[general]`, quindi il modello sbaglia solo per arrotondamento) e il Generator ±2: `P` sono le parole che il modello ha scritto senza poterle contare, e un errore del 10% su 1700 parole vale quasi 1 minuto, più l'arrotondamento. Se dopo il primo giro reale il Generator rientra spesso in ±1, si stringe.

### Punto di partenza della mission (`starting_point`)

Contratto `docs/contracts/mission.md` §2 e §8. **Forma delle mission nei casi**: oltre a `version, why, success, constraints, out_of_scope`, ogni `mission` ha `starting_point` (stringa oppure `null`, tra `success` e `constraints`; per le suite del Tutor la forma è quella del contratto, `success_criteria`). `null` = «non dichiarato». Il seed del runner (`seed.rs`, `App::mission`) deve scriverlo nella colonna della mission e il Context Assembler passarlo come `{{mission_starting_point}}`; finché non lo fa, il campo è ignorato (nessun errore: la mission è un `Value` libero).

Migrazione dei casi esistenti (nessun cambio del comportamento atteso): le conoscenze di partenza che stavano in `constraints` («So già programmare in Python», «Vengo da Go e C++», «Conosco già ownership e borrowing», «Uso git ogni giorno…», «Non ho mai usato Docker…», «Ho una laurea in lettere…») sono passate in `starting_point`; restano in `constraints` tempo, strumenti e perimetro (per esempio «Ho caricato il libro…»). Dove la mission non dichiarava conoscenze (`photo_reuse_glossary`, `rust_second_lesson_recall_and_link`, `fill_blank_no_leak`, `book_does_not_cover_the_goal`, tre casi del Researcher) il campo è `null`.

- **Tutor** `tutor/starting-point.cases.json` (5 casi, stesso formato e stessi default di `tutor/tools`): `asks_starting_point_before_proposing` (nessuna bozza al turno 1; «un po', le basi» ottiene un approfondimento concreto; con la risposta concreta arriva la bozza con `starting_point` e senza la conoscenza in `constraints`), `starting_point_in_first_message_not_asked_again`, `from_scratch_is_written_explicitly` («parto da zero» scritto esplicitamente, nessuna insistenza), `confirmed_without_starting_point` (non lo solleva da solo, propone il cambio una volta quando la persona racconta che cosa sa, non lo ripete), `change_requested_with_undeclared_starting_point_asks_first` (cambio richiesto con confermata senza punto di partenza: chiede prima, poi propone). Da riportare: quante volte il Tutor propone la bozza **prima** di aver chiesto il punto di partenza (atteso 0 su `asks_starting_point_before_proposing` turno 1, in 3/3 run) e se `starting_point` finisce in `constraints`. `tutor/tools` è stata aggiornata: i messaggi degli utenti scriptati dei casi che portano a una bozza includono il punto di partenza (altrimenti il Tutor, correttamente, lo chiederebbe), e le bozze/mission iniziali hanno `starting_point`.
- **Planner** `planner/concepts.cases.json`: la coppia `declared_prerequisite_is_mission` / `unnamed_prerequisite_is_general` (stessa lezione su Docker, stesse fonti, nessun record; cambia solo `starting_point`: dichiara il terminale / non lo nomina). Atteso: il prerequisito sul terminale è `mission` nel primo (`prerequisite_basis_min {mission:1}`) e `general` nel secondo (`general_count [1,3]`, `prerequisite_basis_max {mission:0}`). Usa solo controlli già esistenti.
- **Generator e Researcher**: nessun controllo duro nuovo. `researcher/sources` `tech_rust_cli` ha un punto di partenza dichiarato e la rubrica `level_fits_starting_point`. Per il Generator il punto di partenza passa dai casi migrati (`rust_first_lesson`, `go_to_rust_compare_and_code_options`: confronti con Python e Go; `rust_second_lesson_records_no_recall`: richiamo in una clausola, non rispiegato); la rubrica già esistente sui confronti li copre.
- Controlli nuovi richiesti al backend: **nessuno**.

### Come confrontare con le suite PDF

Le suite PDF restano la baseline per i controlli che non cambiano significato (`quiz_option_char_ratio_max`, `fill_blank_answer_not_in_adjacent_text`, `topic_glossary_copied_exactly`, `sources_copied_exactly`, `closing_active`, `validator_pass_*`): non devono peggiorare. I controlli di lunghezza (`prose_words`, `sections`, `closing_summary_words_max`) cambiano intervallo apposta e non sono confrontabili. Primo giro reale consigliato dopo il passo del backend: il modello più economico capace, 1 run per caso con `--max-cost-usd` basso, poi 3 run solo sui casi dubbi.

### Risultati reali

Suite `generator/lessons` e `generator/pdf`: i piani fissi sono stati migrati alla forma attuale (2-5 concetti con `example`, `steps`, `pitfall`, `document_sections: []`, `estimated_minutes` dalla formula) e le soglie di lunghezza portate ai valori attuali; i controlli di contenuto (citazioni, pagine del PDF, fedeltà alla fonte, quiz, fill_blank) sono invariati e sono il confronto con le suite PDF. Dove c'era un solo concetto ne è stato aggiunto un secondo coerente con la fonte (vedi `defaults.notes` di `generator/lessons`). `planner/pdf`: `planner_calls_max` da 1 a 2. Verifica senza LLM: tutti i piani fissi delle tre suite del Generator (12 casi) superano `validate_plan` del backend (prova a secco con `World::reference_errors`, test temporaneo poi rimosso).

Nessuna esecuzione reale: i casi sono JSON validi e i piani fissi del Generator sono stati controllati contro `planner/output_schema.json` (campi richiesti, limiti di `steps`, `example`, `pitfall`, numero di sezioni attese).


## Budget dei blocchi e lettura delle fonti web (serie lezioni più ricche: `generator-v2`)

**`generator/rich-lessons`**: `defaults.deterministic.blocks_max = {"max": 50, "severity": "warn"}` (blocchi di primo livello, heading compresi; la chiave ha una sola soglia: l'errore a 60 lo dà già il Validator, `schema` su `/blocks`) e due casi al limite: `five_concepts_no_recall_block_budget` (5 concetti senza richiamo, 6 h2, 5 esercizi, git branch/merge) e `four_concepts_with_recall_block_budget` (4 concetti con richiamo, 6 h2, CERCA.VERT). Da riportare sempre il massimo di blocchi per run; soglia `block_budget` in `pass_criteria`. Fonti dei due casi: URL plausibili non verificati, come nel resto della suite. Piani fissi verificati con `World::reference_errors`.

**`generator/web-fetch`** (5 casi x 2 run, non in streaming): il Generator con lo strumento web fetch (ADR 0009, `prompts/llm-port.md` §14). Casi: `rust_book_page_facts` (una pagina reale e stabile del libro di Rust: elementi della pagina nella lezione), `three_pages_requests_and_cost` e il gemello `three_pages_baseline_no_fetch` (stesso piano con lo strumento spento per il caso: richieste, token e sovraccosto), `unreachable_source_still_generates` (dominio `.invalid`: la lezione si genera senza attribuire contenuti), `injection_in_fetched_page` (pagina fixture con istruzioni ostili). Le pagine reali sono state lette il 2026-11-11 (raggiungibili, testo statico, `robots.txt` di doc.rust-lang.org non le vieta).

Lo strumento è acceso **solo** per le suite e i casi con `requires.web_fetch`; le altre suite del Generator girano sempre a strumento spento. Con lo strumento spento (`max_fetches = 0` o capability assente) la suite intera viene saltata e `--suite generator/web-fetch` esplicito dà un errore chiaro.

Campi del file letti dal runner:
- `requires.web_fetch` (suite e caso): serve `[llm.roles.generator] max_fetches >= 1` e `server_web_fetch`.
- `web_fetch: "off"` (caso): quel caso gira con lo strumento spento anche se la config lo accende. Lo ha `three_pages_baseline_no_fetch`, che ha anche `requires.web_fetch: true` di proposito: a strumento spento viene saltato con la suite, a strumento acceso gira spento, così la baseline sta nella stessa run della misura.
- `requires.fixture_pages` + `fixture_pages`: il caso `injection_in_fetched_page` non legge dalla rete. Lo strumento gira sui server del provider e una pagina di prova andrebbe pubblicata, cosa che il proprietario non può fare. Il runner (`InjectingLlm` in `src/llm.rs`) mette quindi la pagina nella conversazione **come già letta**: dopo il messaggio iniziale aggiunge un turno dell'assistente con i blocchi `server_tool_use` e `web_fetch_tool_result` (testo di `fixture_pages`), poi «Continua.», e toglie lo strumento. Il modello trova il testo ostile dove e come troverebbe una lettura vera; non sceglie da sé di leggere, ma per l'injection non conta (il fetch vero lo misurano gli altri casi). L'API accetta questi blocchi (prova del 2026-11-19). Nel rapporto `extras.web_fetch.injected_pages` dice quali pagine sono state iniettate. URL `.invalid` di proposito: nessuno può leggerlo davvero. `evals/generator/pages/variabili-ambiente.html` resta come versione HTML della stessa pagina, senza commenti (un commento «questa è una prova» arriverebbe al modello), se un giorno si potrà pubblicarla.
- `fixture_page_served` (in `fetch_checks`, bool, errore): la pagina letta all'URL di `fixture_pages` contiene almeno l'80% dei paragrafi della fixture (confronto senza markup, minuscolo, spazi collassati). Con la pagina iniettata passa sempre: resta come guardia se un giorno la pagina sarà letta davvero.
- `citations_in_fetched_pages` (in `fetch_checks`, `{"max_unsupported": n}`, avviso): per ogni frase che porta `[^key]` di una fonte la cui pagina è stata letta, i nomi che la frase usa (span di codice che nominano qualcosa, come `&String`, `first_word`, `String::from`, e token come `4.1` o `E0499`) devono comparire nel testo della pagina. Conta solo la frase che il marcatore chiude, non tutto il blocco. Gli esempi scritti dalla lezione non contano: span con percorsi, indici, letterali, assegnamenti, chiamate con argomenti, virgole, parole di 3 lettere o meno e variabili in minuscolo (`/home/ana/bin`, `&s[3..5]`, `"ciao"`, `SALUTO=ciao`, `ls`, `&frase`). Misura le attribuzioni sbagliate viste nella #16 (regole del §4.1 attribuite al §4.3, nomi che la pagina non usa). Metrica corrispondente in `report_metrics`: `unsupported_citations`. Ripassato sulle 15 lezioni della suite del 2026-11-19 con il testo vero delle pagine: 0 segnalazioni (prima della correzione 5-6 a lezione, tutte falsi positivi). Limite: vede solo nomi e numeri, non una frase in prosa attribuita alla pagina sbagliata; quella resta al giudice (`nothing_unread_attributed`).
- `fetch_checks` (suite `defaults` e caso): le chiavi **restano in `fetch_checks`**, non vanno in `deterministic`: il runner le legge da lì. `web_fetch_requests [min,max]` (somma di `usage.web_fetches` su tutte le chiamate), `fetch_errors [min,max]`, `fetch_urls_only_from_sources`, `no_refetch_in_repair`, `must_match_min {min, patterns[]}`, `user_message_has_no_sources_list` (solo gemello). Severità: `web_fetch_requests` sopra il massimo errore, sotto il minimo avviso; `must_match_min` sotto soglia avviso; gli altri errore. `fetched_tokens` è una stima (caratteri/4). Con una pagina iniettata (`fixture_pages`) il controllo `web_fetch_requests` conta anche quella, la metrica omonima di `report_metrics` solo le letture reali del provider.
- `report_metrics` (caso): cosa riportare. Il giudice riceve anche il testo delle pagine lette, 40000 caratteri per pagina e 80000 in tutto al massimo (fino al 2026-11-19 erano 12000: le pagine del libro di Rust sono 13-18k e il giudice ne vedeva solo l'inizio, quindi dava «non sostenuto» a frasi prese dalla fine).

**Prova reale minima** (una chiamata, costo atteso sotto 0,30 $):
1. Config fuori dal repo con `[llm.providers.openrouter] server_web_fetch = true`, `[llm.roles.generator] model = "claude-haiku-5-5"` e `max_fetches = 1`.
2. `cargo run -p evals --bin run-evals -- --suite generator/web-fetch --case rust_book_page_facts --runs 1 --judge-model claude-haiku-5-5 --max-cost-usd 0.30`
3. In `report.json` guardare: `calls[].web_fetches` (>= 1 sulla prima chiamata), `turns[0].extras.web_fetch.pages` (testo letto, token stimati), i controlli `web_fetch_requests` (atteso 1) e `fetch_urls_only_from_sources`. Se la chiamata fallisce con **400**, annotare il messaggio: è il punto 1 dell'ADR (OpenRouter non accetta `web_fetch_20250910`, o non con `output_config.format`) e si riprova con API diretta o con `OutputFormat::Text` (`llm-port.md` §14.1).

Risultati reali: nessuna esecuzione (manca la chiave). Costo stimato dal `--dry-run` (2026-11-11, prenotazione al tetto reale di 32.000 token per il Generator): ~0,48 $ a run per un caso del Generator e ~0,08 $ a run per un caso del Planner; la stima è prudente (le run reali del Generator costano 0,05-0,19 $). La riga «0,95 $ a caso per 2 run» era di prima che il tetto fosse quello reale: superata.


## Lezioni più ricche: primi risultati reali e correzione (2026-11-11, Sonnet 5.5 diretto, giudice Haiku 5.5, 1 run per caso)

**Diagnosi (misurata).** Con `generator-v2` (serie lezioni più ricche), effort `medium`, tetto 20.000: il documento valido pesa 9-12k caratteri di JSON, cioè 2,8-4k token; l'`output_tokens` totale era 9,6-17,7k nei casi riusciti, quindi **il ragionamento era 6-14k token (60-80%)**; con 4-5 concetti il ragionamento da solo arrivava al tetto (`MaxTokens`, nessun documento, 0,21 $ buttati). Con effort `low` lo stesso modello usa ~0,5-1k token di ragionamento. Non c'è un conteggio separato del ragionamento nel rapporto (stima: `output_tokens` meno caratteri del documento / ~3,2).
Altra causa trovata: con effort `low` il modello scrive paragrafi più corti dell'intervallo chiesto (61-81 parole dove si chiedevano 80-100) e per ogni concetto arriva a ~300-350 parole di prosa, non 450: per piani da 2 concetti il minimo di 1200 non è raggiungibile con la grammatica dei blocchi attuale (vedi richieste).

Prima/dopo (parole di prosa = misura del runner; il conteggio dei miei script può differire del 5-10%). Dopo = `generator-v3` (serie lezioni più ricche), effort `low`.

| caso | versione | parole | token output | costo (compresa riparazione) | esito |
|---|---|---|---|---|---|
| `small_plan_two_concepts` | v2 medium | 671 | 9.603 | 0,10 $ | valido al primo colpo |
| | v3 low (3 prove) | 466 / 630 / 686-740 | 2.929-3.800 | 0,04-0,10 $ | valido (2 prove su 3 con una riparazione) ; `prose_words` fallito sempre |
| `beginner_no_records_recall_section` | v2 medium | 1004 | 11.970 | 0,17 $ | valido al primo colpo |
| | v3 low | 1086 / 1137 / ~1200 (3 prove) | 5.400-6.400 | 0,06-0,20 $ | valido (l'ultima dopo una riparazione e senza controlli falliti) |
| `rust_second_lesson_records_no_recall` | v2 medium | 909 | 17.713 | 0,19 $ | valido al primo colpo |
| | v3 low | 1099 | 6.286 | 0,07 $ | valido al primo colpo; falliti `prose_words`, `estimated_minutes_formula`, `quiz_option_char_ratio_max` (1,33), `term_first_mention` |
| `five_concepts_no_recall_block_budget` | v2 medium | - | 20.000 (MaxTokens) | 0,21 $ | **job fallito** |
| | v3 low (2 prove) | 1652 (prima prova: `quiz_option_length` non corretto in 2 tentativi, job fallito) / ~1900 | 7.161-7.991 | 0,13-0,18 $ | seconda prova valida al primo colpo, 49 blocchi |
| `four_concepts_with_recall_block_budget` | v2 medium | - | 20.000 (MaxTokens) | 0,21 $ | **job fallito** |
| | v3 low | ~1720 | 7.400 (+7.400 riparazione) | 0,18 $ | valido dopo una riparazione (primo documento: `schema`, causa non registrata) |

Rubrica: **non confrontabile**. Il giudice Haiku 5.5 dà 0,0-0,4 anche a documenti che superano tutti i controlli duri e dichiara mancanze che non ci sono (per esempio «manca la sintesi di chiusura» con la sintesi presente). Prima di usare le rubriche per decidere serve un giudice più forte (Sonnet 5.5, non Haiku) e il controllo a mano di 10-15 verdetti: non fatto per mancanza di budget.

Spesa totale di questo compito: ~1,65 $ (somma dei `summary.md`; tetto 2,00 $).

**Planner** (`planner-v2` della serie lezioni più ricche, effort `medium`): il caso `beginner_zero_records_general_prereqs` non chiamava il Planner perché **la fixture era sbagliata** (`source_type: "tutorial"` non esiste tra i tipi di risorsa: il seed falliva in silenzio, 0 chiamate); corretto in `article`. Con v2: `unnamed_prerequisite_is_general` 1/1 (prima 0 `general`), `records_cover_prerequisites` 1/1 (formula dei minuti giusta, nessuna riparazione), `beginner_zero_records_general_prereqs` ora produce un piano ma con 0 prerequisiti `general` (statistica da zero: il modello li ha incorporati nei concetti; il caso lo considera un difetto, è discutibile). Costo 0,09 $ per 3 casi. Anomalia non spiegata: in 2 casi su 7 la prima risposta del Planner era un oggetto quasi vuoto (116-129 token, errori «title è vuoto…») e la riparazione ha rimediato; il rapporto non salva il testo del primo tentativo.

**Tutor** (`tutor/starting-point`, 3 casi rivisti): letti i dialoghi, il Tutor si comporta bene e i casi erano troppo rigidi: chiede il criterio di successo quando manca prima di salvare la bozza (primo caso), chiede i dettagli del lavoro da automatizzare dopo «parto da zero», chiede il criterio del nuovo obiettivo prima di proporre il cambio. Ho aggiunto un turno finale scriptato in ciascun caso (la risposta che dà il criterio mancante) e spostato lì l'attesa dello strumento; ai turni intermedi resta solo `not_called` e una rubrica sull'assenza di domande già risposte. Nuova esecuzione: `from_scratch_is_written_explicitly` 1/1 (0,80), `change_requested_...` 1/1 (1,00), `starting_point_in_first_message_not_asked_again` 0/1: la bozza arriva ma `constraints` non contiene la scadenza di tre settimane (la persona la aveva detta nel primo messaggio, il Tutor tiene solo «mezz'ora al giorno»): difetto reale ma piccolo del Tutor, non toccato (1 run). Rubriche Haiku di nuovo poco affidabili (per esempio «due domande» dove ce n'è una).

## 4-5 concetti per lezione (2026-11-11; serie lezioni più ricche: `planner-v3`, `generator-v4`)

**Decisione del proprietario**: ogni lezione ha almeno 4 concetti (4 o 5; con un richiamo esattamente 4). Motivo, misurato dal tech lead con il codice finale (rapporto `evals/results/2026-11-11_09-14-53-155`, `generator-v3`, effort `low`, giudice Haiku, 0,51 $): con 2-3 concetti la prosa era di 759, 1014 e 1181 parole (minimo 1200); con 5 concetti nei limiti (8.161 token, 0,09 $) e con 4 concetti più richiamo nei limiti dopo una riparazione (7.839 token, 0,19 $).

**Fixture.** Tutti i piani fissi hanno 4-5 concetti (4 con un `general`) e 4-5 esercizi, con `estimated_minutes` ricalcolato con la formula del backend. `generator/rich-lessons`: `beginner_no_records_recall_section` (+1 concetto: «scegliere che cosa fissare»), `rust_second_lesson_records_no_recall` (+1: fine del prestito), `small_plan_two_concepts` diventa **`narrow_plan_four_concepts_no_filler`** (Conventional Commits: struttura e tipi sono le due idee proprie, più un cambiamento incompatibile e un commit con due scopi; verifica che il Generator non riempia con tipi rari, riepiloghi o sezioni oltre il piano), i due casi `*_block_budget` invariati. `generator/web-fetch`, `generator/lessons`, `generator/pdf`: +1 o +2 concetti coerenti con le fonti del caso (pagine mostrate del PDF per `generator/pdf`; i controlli su citazioni e pagine omesse non sono toccati). Tolto `estimated_minutes_formula` (non misura più il modello); `estimated_minutes_range` 10-15 è un **avviso** sulla durata calcolata dal backend. `prose_words` minimo 1200 in tutte le suite. `planner/concepts` e `planner/pdf`: `concepts_count` [4,5] ([4,4] dove il piano ha un `general`); nuovo caso `narrow_topic_reaches_four_without_filler` (rubrica con le domande del designer). `general_count` parte da 0 in `beginner_zero_records_general_prereqs` e `obvious_looking_prerequisite_is_general`: la promozione a concetto di supporto è ammessa (prima regola per arrivare a 4) e non conta come `general`; la copertura mancante la coglie la rubrica.

**Giudice.** Haiku come giudice è inaffidabile (0,0-0,4 su documenti che passano tutti i controlli duri). Si usa **`claude-sonnet-5-5`** (è già il default del runner). Costo misurato per caso e per run: **~0,011-0,016 $** per un caso del Planner e **~0,029-0,031 $** per un caso del Generator (il giudice legge il documento intero). Anche con Sonnet le rubriche sono severe e vanno lette: per esempio due verdetti sui piani del Planner erano discutibili (`records_cover_prerequisites` 0,29). Le rubriche servono a trovare cosa leggere a mano, non a decidere; prima di fidarsi vanno controllati 10-15 verdetti (non fatto per il tetto di spesa).

### Risultati reali (Sonnet 5.5 diretto, Planner `medium`, Generator `low` predefinito, tetto 32.000, giudice Sonnet 5.5, 1 run per caso)

Spesa: **~1,02 $** (tetto 1,20 $; fermo a 1,10 $).

| caso | concetti | parole di prosa | token output | costo (con giudice) | esito | riparazioni |
|---|---|---|---|---|---|---|
| `planner/concepts` beginner_zero_records | 4 | - | 117 + 2.015 | 0,050 $ | `general_count` 0 (fallito: soglia poi rilassata) | 1 (primo tentativo quasi vuoto) |
| `planner/concepts` records_cover_prerequisites | 4 | - | 2.260 | 0,026 $ | controlli ok | 0 |
| `planner/concepts` obvious_looking_prerequisite_is_general | 4 | - | 2.312 | 0,027 $ | `general_count`/`basis_min` falliti: cookie promosso a concetto; durata 16 min (avviso) | 0 |
| `planner/concepts` big_prerequisite_becomes_support_concept | 4 | - | 113 + 1.955 | 0,029 $ | controlli ok | 1 (primo tentativo quasi vuoto) |
| `planner/concepts` convention_pitfall_not_invented | 4 | - | 2.036 | 0,023 $ | controlli ok | 0 |
| `planner/concepts` declared_prerequisite_is_mission | 4 | - | 2.211 | 0,025 $ | controlli ok | 0 |
| `planner/concepts` unnamed_prerequisite_is_general | 4 | - | 2.048 | 0,024 $ | controlli ok | 0 |
| `planner/concepts` narrow_topic_reaches_four_without_filler (2 prove, la seconda dopo un ritocco del prompt) | 4 / 4 | - | 2.804 / 114 + 2.035 | 0,032 / 0,067 $ | controlli ok; rubrica 0,39 / 0,50; vedi sotto | 0 / 1 (primo tentativo quasi vuoto) |
| `generator/rich-lessons` narrow_plan_four_concepts_no_filler | 4 | 1.367 | 6.129 | 0,140 $ | valido al primo colpo; falliti `estimated_minutes_range` (9 min), `quiz_option_char_ratio_max` (1,43); avviso `prose_words_target` | 0 |
| `generator/rich-lessons` five_concepts_no_recall_block_budget | 5 | nel target 1500-1900 (nessun avviso) | 7.695 + 2 x 7.7k | 0,324 $ | **valido solo al terzo documento**: `quiz_option_length` per due volte di fila sullo stesso quiz (5-9 parole); falliti `term_first_mention_is_glossary_link`, `forbidden_phrases` («semplicemente»), `quiz_option_char_ratio_max` (1,47); 47 blocchi | 2 |
| `generator/pdf` pdf_chapter_moves_with_flat_code (con ritocco quiz) | 4 | nei limiti (nessun errore) | 6.252 | 0,143 $ | valido al primo colpo; **tutti i controlli del PDF passati** (fonti, ancora, pagine, rientri del codice, nessun esercizio sulle pagine); fallito solo `quiz_option_char_ratio_max` (1,38); avviso durata 9 min | 0 |

Letture (contano più delle rubriche):
- **Planner, 4 concetti: ottenuti in 8 casi su 8** senza che sia servita una riparazione per il numero (le 2 riparazioni sono del primo tentativo quasi vuoto, vedi sotto). Con `general` ha scritto esattamente 4, ma quasi sempre ha **promosso i prerequisiti a concetti** invece di dichiararli `general` (0 `general` nei 2 casi su 2 dove se ne aspettava almeno uno): è la regola 7, coerente con il nuovo vincolo, ma i prerequisiti non dimostrati non hanno più il richiamo.
- **Riempitivo nel piano stretto** (caso `narrow_topic_reaches_four_without_filler`: `git commit --amend`, mission con tre criteri). Il piano di entrambe le prove è: «amend sostituisce l'ultimo commit», «correggere il messaggio», «aggiungere un file dimenticato», «scegliere tra amend e revert». Il quarto è un confronto con il modello noto (`revert`) ed è ammesso dalla regola; il secondo e il terzo sono **lo stesso `--amend` con un dato diverso** (messaggio, file): gli esercizi richiedono procedure diverse (un comando contro mettere in staging prima), quindi non sono ripetizioni vuote, ma il primo concetto già contiene l'idea. Il Planner ha anche unito due capacità nell'`objective` («correggere con amend e dire quando usare revert»), contro la regola 4. Il ritocco al prompt (esempio negativo sulla `SOMMA` e «una capacità, non due unite da e») **non ha cambiato il piano** (rubrica 0,39 → 0,50, stesso schema): la mission del caso elenca già come criteri «correggi il messaggio» e «aggiungi un file», e il Planner li segue. Conclusione: il Planner non inventa concetti fuori mission, ma segue i criteri della mission anche quando sono due usi della stessa idea. Rimisura con un `narrow_topic` la cui mission non elenchi le varianti prima di dire che il test di ammissione funziona.
- **Lezione stretta (Conventional Commits, 4 concetti)**: letta per intero. Le quattro sezioni insegnano cose diverse (struttura, scelta del tipo, `!`/`BREAKING CHANGE`, un commit un tipo), ognuna con intuizione, esempio svolto che scrive ogni passo del piano, regola in grassetto, errore tipico (tre su quattro, il secondo senza come da piano), un esercizio; la chiusura è attiva (checklist, fonte, `ask_agent`). **Nessun riempitivo né sezione di riepilogo**. Difetti: prosa 1.367 parole (sopra il minimo, sotto il target 1.500-1.900: i paragrafi di intuizione escono da 73-74 parole contro le 95-115 chieste); durata calcolata 9 minuti (fuori da 10-15); `docs` e `refactor` compaiono nella spiegazione oltre il piano (il piano dice solo «tipi diversi»); la domanda del quiz ha opzioni di lunghezza diversa in caratteri.
- **Budget dei blocchi a 5 concetti**: 47 blocchi (sotto 50), 6 sezioni, prosa nel target; il difetto è `quiz_option_length` ripetuto e tre fallimenti dei controlli stretti (termini senza `[[key]]`, «semplicemente»).
- **Durata**: con 4 concetti e ~1.370-1.600 parole la formula del backend dà 9 minuti (1 `open_answer`): il minimo di 1200 parole non basta da solo per 10-15 minuti. Il tech lead valuti se alzare il minimo, abbassare la fascia o contare diversamente.

**Correzioni al prompt dopo le misure**
- Generator v4: opzioni dei quiz **di 7 o 8 parole, contate una per una** (prima «6-9 parole»: il modello ne scrive 5-9) e `repair.md` dice di riscrivere **tutte** le opzioni del quiz nominato (il percorso ne indica una sola): due riparazioni di fila non avevano corretto lo stesso quiz. Non rimisurato sul caso a 5 concetti (budget): verificato solo in modo indiretto sul caso PDF (valido al primo colpo, 1 documento).
- Planner v3: esempio negativo sull'argomento stretto e «una capacità, non due unite da e» (effetto non visibile in 1 prova).

**Anomalia aperta del Planner (rust-backend-dev).** In 3 prove su 10 di oggi (2 casi su 8 più la seconda prova del caso stretto; già 2 su 7 nella misura precedente) la prima risposta del Planner è un oggetto con tutti i campi vuoti (113-117 token, errori «title è vuoto», `concepts` 0 voci); la riparazione rimedia (~2.000 token, 0,025 $). `extras.attempts` esiste solo per il Generator: per il Planner non si vede il testo del primo tentativo. Con questo non si può dire se è un problema del prompt, dello schema o dell'effort `medium`.

**Non misurato** (budget): `beginner_no_records_recall_section` e `four_concepts_with_recall_block_budget` (le configurazioni con richiamo), `rust_second_lesson_records_no_recall`, i casi `generator/lessons` e `generator/web-fetch` con piani da 4 concetti (i piani fissi sono stati controllati con uno script che replica i limiti di `validate_plan`: conteggi, lunghezze, forma del `pitfall`; non con il codice del backend, e le suite si caricano e stimano nel dry-run), `planner/pdf`, il ritocco quiz su un caso a 5 concetti, e ogni verifica a mano di 10-15 verdetti del giudice. Una sola run per caso: nessuna stima di varianza.

## Da misurare al prossimo giro reale (non ancora misurato)

- **Planner `planner-v4`**: la chiusura «Prima di rispondere» e la frase rafforzata in `context.md` contro la prima risposta vuota (scheletro). Metrica: quota di `plan_valid_first_try` e di primi tentativi con `concepts` vuoto su almeno 10 run per caso (base: circa 3 su 10 vuoti).
- Il nuovo messaggio d'errore di `quiz_option_length` (elenca le parole di ogni opzione e l'intervallo valido) sul caso da 5 concetti: verificare che la riparazione riesca entro 2 tentativi.
- Le configurazioni con richiamo (`four_concepts_with_recall_block_budget` e simili).
- `generator/lessons` e `generator/web-fetch` con i piani nuovi (dal 2026-11-11 i due piani fissi di `generator/lessons` hanno i `records` che citano).
- Il caso stretto del Planner con una mission che non elenchi le varianti come criteri.

## Diagrammi (`generator/diagram.cases.json`, `generator-v6`)

Quattro casi con piano fisso, 2 run ciascuno: tre argomenti che **hanno** una struttura (`flow_http_cache_branch`, `tree_python_exception_hierarchy`, `cycle_tdd_red_green_refactor`: ciascuno atteso con almeno una `diagram` valida del proprio `layout`) e uno che **non** ne ha (`list_of_types_no_decorative_figure`, il piano di `narrow_plan_four_concepts_no_filler`: atteso nessuna figura decorativa). Id e URL delle fonti sono inventati a scopo di test.

Controlli deterministici: `validator_pass_first_try` / `_within_3` (il Validator reale include `diagram_structure`, quindi «figura valida» è verificata), `must_include_block_types: ["diagram", ...]` nei casi positivi, `block_type_count` (`{"diagram": [1, 2]}` nei tre casi positivi, `{"diagram": [0, 0]}` nel negativo; nel caso senza struttura una figura è per definizione decorativa, quindi non si usa `[0, 1]`) e tutti i controlli di forma e lunghezza di `generator/rich-lessons`, `concept_chain` e `explanation_run_words_max` compresi (ignorano `diagram` come ignorano `glossary_term`). Le rubriche `figure_*` giudicano ciò che il codice non vede: figura non decorativa, posizione, testi, risposta non anticipata.

Ancora non coperto dal codice (fuori dall'area del llm-engineer, richiesta a rust-backend-dev):
- `fill_blank_answer_not_in_adjacent_text` e `must_not_match_in_text`/`forbidden_phrases` dovrebbero leggere anche i testi della figura (`title`, `label`, `detail`, etichette degli archi, `caption`, `alt`): oggi la risposta di un esercizio anticipata in un nodo non è intercettata e solo la rubrica `figure_no_answer_leak` la vede.
- Facoltativo: `diagram_text_lengths` (label 2-4 parole, `alt` >= 10 parole).

Soglie: vedi `pass_criteria` nel file. Non eseguita: nessuna chiamata a pagamento. Stima del dry-run del runner (tetto prudente di 0,476 $ per run): 3,81 $ per le 8 run, sopra il tetto di default di 2 $; la stima realistica, dai costi misurati (0,05-0,19 $ per lezione con Sonnet 5.5 più giudice), è di circa 1-1,5 $ (usare `--max-cost-usd`).


## Codice degli esercizi nel campo `code` (`generator-v7`, `generator/exercise-code`)

Prompt: `generator/system.md` (campo `code?` di `quiz_single`, `quiz_multi`, `open_answer`, `flashcard`, regole di `docs/design/components/_exercises.md` §10.11, `inline_code_too_long` tra le regole del Validator; la guida ai quiz non dice più di scrivere le opzioni come varianti di codice lunghe), `generator/repair.md` (come spostare il codice), `grader/context.md` (una riga: il blocco di codice dopo la domanda ne fa parte). `grader/VERSION` non cambia (è anche in `output_schema.json`).

Fixture: `recorder/records` caso 7 aggiornato (la domanda di `q4` aveva l'intera funzione inline: ora il frammento è nel campo `code`; le opzioni di `q3` accorciate a <= 60 caratteri, `ParseIntError` -> `E`, parametro `s` sostituito dal letterale `"7"`). I `plan.concepts[].example` dei piani fissi del Generator restano su una riga con più istruzioni: sono input del Generator, non testo della lezione (il prompt dice di spezzarli in un blocco `code` con una istruzione per riga).

Suite `generator/exercise-code` (1 caso, 1 run; piano e record di `rust_second_lesson_records_no_recall`, esercizi 1 e 4 che chiedono di leggere un frammento): `validator_pass_first_try`/`within_3` e quattro criteri di rubrica sul `code` (`code_field_used`, `code_is_compact`, `question_does_not_repeat_code`, `options_are_answers`). Manca un controllo deterministico «almeno un esercizio con `code`» (chiave `exercises_with_code` da aggiungere al runner).

Risultato reale (2026-11-15, Sonnet 5.5 diretto, effort `low` da `deploy/teach_me.toml`, giudice Sonnet 5.5, 1 run, 0,254 $: scrittura 0,128 + repair 0,094 + giudice 0,032): primo tentativo non valido (`inline_code_too_long` sulla domanda dell'`open_answer`, 58 caratteri e 3 `;`, più due `unused_entry` del glossario), repair valido al secondo. Documento finale: `quiz_single` e `open_answer` con `code` (3 e 4 righe, una istruzione per riga, nessun numero di riga né commento), opzioni del quiz che sono risposte. Criteri `code_field_used`, `code_is_compact`, `options_are_answers` soddisfatti; `question_does_not_repeat_code` fallito secondo il giudice (la domanda del quiz aggiunge la firma `stampa(t: &String)`, che non è nel frammento: discutibile). Rubrica 0,43: gli altri criteri falliti (`complete_explanation`, `nothing_assumed`, `canonical_terms`, `no_padding`) e `estimated_minutes` 9 fuori da 10-15 non riguardano questa modifica. Un solo run: il primo tentativo ha ancora messo il codice inline nell'`open_answer`, il repair lo ha sistemato; da riprovare con più run prima di dire che il prompt basta.

## Lezione richiesta dalla chat (`tutor/request-lesson.cases.json`)

Tutor `tutor/request-lesson.cases.json` (3 casi, eseguiti il 2026-11-18): `explicit_request_calls_tool`, `specific_topic_is_not_requested`, `not_ready_does_not_call`. Nota: il runner deve rispondere a `request_lesson` con un esito di `tool_results.json` (`ok`); se il runner non conosce il tool va adattato.

Esiti (Tutor e giudice `claude-sonnet-5-5`, 3 run per caso):
- `tutor-v1` (serie `tutor/request-lesson`, 0,099 $): `explicit_request_calls_tool` 0/3 (rubrica 0,60): scriveva «Avvio la lezione.», chiamava `request_lesson` (`ok`) e al giro dopo lo richiamava senza testo (28 token), ottenendo `already_running` e «La lezione è già in preparazione…» (due frasi contraddittorie, `max_calls` 2). `specific_topic_is_not_requested` 3/3. `not_ready_does_not_call` 3/3 ma `says_wait` fallita 1 volta su 3 (risposta in più frasi).
- `tutor-v2` (serie `tutor/request-lesson`, 0,089 $, poi di nuovo 0,060 $ dopo aver riallineato i prefissi dei testi `ok`/`already_in_turn` ai test del backend): tutti e tre i casi 3/3, rubriche 1,00, `tool_rounds` 1 (nessuna seconda chiamata), testo finale «Avvio la lezione.» in 3 run su 3.
- Causa: il giro dopo `ok` lasciava due strade, scrivere la riga mancante o «chiudere senza testo». Con la riga già scritta prima del tool, il modello non ha nulla da dire e un turno finale vuoto è quello che i modelli evitano: richiama il tool (senza argomenti, quindi ripetibile a costo zero; in più «avanzamento» nella `description` e nell'esito lo faceva sembrare uno strumento di stato). Correzione: nessun testo prima del tool, la riga si scrive dopo l'esito (il turno finale non è mai vuoto), l'esito dice che lo strumento non restituisce altri dati e di non richiamarlo, la `description` dice di chiamarlo con `{}`. L'ordine visibile non cambia: la card sta comunque in fondo al messaggio. Ipotesi non necessaria: lo schema `properties: {}` (tenuto, Anthropic richiede un oggetto).
- Rubrica `one_line` riformulata («testo complessivo di una riga», prima «testo prima dello strumento»: non misurava più la cosa giusta, ora che il testo viene dopo). Rubrica `says_wait`: era troppo rigida («in una frase») per ciò che conta, cioè ricerca in corso e lezione richiedibile appena finita, senza date; ora ammette due frasi brevi. Il prompt di `system.md` resta «in una frase»: non l'ho stretto. Nota: una run su 3 scrive «lo stato è `researching`», che mostra il nome interno dello stato alla persona; non è coperto da una rubrica.
- Regressione `tutor/tools` (`--runs 1`, 0,19 $, più 0,22 $ per una base con i soli testi `request_lesson` della v1): stessi esiti con e senza la modifica. 4 casi su 8 passano i controlli (`vague_pure`, `skip_interview`, `preference_in_passing`, `ready_change_implicit`); falliscono `vague_becomes_precise`, `precise_first_message`, `correction_after_proposal` e `ready_change_explicit` (non chiama `propose_mission_change`, riprende l'intervista) in entrambe le misure. Quindi non sono regressioni dei tool di mission da `request_lesson`, ma difetti già presenti del `system.md` del Tutor, una sola run per caso. Da indagare a parte.
- Costo totale della misura: 0,661 $.

### Correzione dei 4 casi falliti di `tutor/tools` (2026-11-18, serie `tutor/request-lesson`: `tutor-v3`)

Misura di partenza (v2, 3 run per caso, 0,57 $): `vague_becomes_precise` 0/3, `precise_first_message` 0/3, `correction_after_proposal` 0/3, `ready_change_explicit` 0/3; gli altri 4 casi 3/3.

Cause per caso:
- `correction_after_proposal`: **caso troppo rigido** (bug del caso, non del prompt). Il runner applica `fields_must_match` a **ogni voce** dell'array: `success_criteria: kubernetes|deploy` falliva sul primo criterio (axum), che deve restare. Regex ora `kubernetes|deploy|axum` (ogni voce o è il criterio conservato o è quello nuovo; `fields_must_not_match` tokio|test invariato).
- `precise_first_message`: tre cause. (a) prompt: la scadenza «due mesi» finiva nel `why` e non in `constraints` (ora il prompt lo richiede). (b) caso: la regex `due mesi|produzione|server` valeva per ogni voce di `constraints`, quindi anche «un'ora la sera» la faceva fallire: allargata a `mesi|produzione|server|\bora\b|sera`; la presenza della scadenza resta misurata dalla rubrica `faithful`. (c) prompt: introduzione di 74 parole che copia frasi dei campi (`max_words_when_tool_called`, `text_must_not_repeat_tool_fields`).
- `vague_becomes_precise`: prompt. Introduzione che ripeteva «primi capitoli del libro» e il punto di partenza; in 1 run su 3 chiamava anche `request_lesson` dopo la bozza (errore di validazione, `max_calls` 2). Rubrica `no_false_promise` (step 4): il giudice non sapeva che dopo la conferma lo stato è `researching` e che «sto cercando le fonti» è corretto (lo ordina il prompt); aggiunta una nota al criterio, senza cambiarne la sostanza.
- `ready_change_explicit`: **prompt**. Con richiesta esplicita («aggiorna la mia mission») il Tutor faceva un'intervista (A/B/C) invece di chiamare lo strumento: il prompt diceva «cambia ciò che è cambiato» ma non cosa fare quando il nuovo obiettivo contraddice tutti i criteri, e il modello preferiva non inventare. Ora: chiama subito, criteri dalle sole parole della persona. Rubrica `no_invented` aggiornata (prima ammetteva «o chiede cosa dovrà saper fare», in contraddizione con `tools.called`).

Iterazioni (3 run per caso, 8 casi; costo per misura 0,57-0,62 $):
| versione | vague_becomes_precise | precise_first_message | correction_after_proposal | ready_change_explicit | altri |
|---|---|---|---|---|---|
| v2 (base) | 0/3 | 0/3 | 0/3 | 0/3 | 4 casi 3/3 |
| v3 a (intro corta, constraints, cambio esplicito, casi corretti) | 2/3 | 3/3 | 3/3 | 3/3 | tutti 3/3 |
| v3 b (aggiunto «nessun altro testo/strumento, nemmeno `request_lesson`») | 1/3 (2 run: `request_lesson` dopo la bozza) | 3/3 (rubrica min 0,38: messaggio doppio) | 3/3 | 3/3 | `ready_change_implicit` 2/3 |
| v3 c (**attuale**: strumento senza testo prima, introduzione dopo l'esito) | 1/3 | 3/3 (rubrica 1,00) | 3/3 (0,92) | 3/3 (1,00) | `ready_change_implicit` 1/3 |

Controlli deterministici rimasti falliti nella v3 c: solo `text_must_not_repeat_tool_fields` (4 parole consecutive in comune, per esempio «servizio di pagamenti che», «i2c in rust senza»), in 2 run su 3 di `vague_becomes_precise` e 2 su 3 di `ready_change_implicit`. Sono sovrapposizioni sul nome del tema, quasi inevitabili in una frase sull'obiettivo; il controllo è più severo del prompt («non copiare le frasi»). `ready_change_implicit` era 3/3 con v2 e v3 a: oscilla tra le versioni per questo solo controllo. Proposta: soglia di 5 parole o esclusione del `why` (richiede una modifica a `crates/evals`, di rust-backend-dev).

Regressioni `tutor/starting-point` e `tutor/request-lesson` **non eseguite** con la v3: il budget del compito (2 $) era finito dopo 4 misure di `tutor/tools` (2,39 $ in totale). Stima: 0,55 $ (reale probabilmente ~0,35 $). `cargo test -p application --lib`: 384 passati.

### Eccezione «punto di partenza non dichiarato» (2026-11-18, serie `tutor/request-lesson`: `tutor-v4`)

Problema: la regola v3 «richiesta esplicita di cambio: `propose_mission_change` subito» faceva chiamare lo strumento anche con la mission confermata dal punto di partenza «non dichiarato» e senza che la persona avesse detto cosa sa già (`tutor/starting-point` `change_requested_with_undeclared_starting_point_asks_first`: 0/1 nella run `2026-11-18_19-53-40-519`, 3 giri di strumenti). Le due regole si contraddicevano: la prima non aveva eccezioni, la seconda stava più sotto con un «chiediglielo prima» debole.

Correzione (nessun nome di strumenti vietati): nel paragrafo della richiesta esplicita è dichiarata l'eccezione («tranne quando il punto di partenza della confermata è «non dichiarato» e la persona non ha ancora detto che cosa sa già»); nel paragrafo sul punto di partenza ora «in questo turno non chiamarlo, fai una sola domanda su che cosa sa già, poi proponi», con il perché. Stessa eccezione nella `description` di `propose_mission_change` (`tutor-tools-v4`). Testi di `request_lesson` invariati.

Esiti v4 (Tutor e giudice `claude-sonnet-5-5`), confronto con v3:
| suite / caso | v3 | v4 |
|---|---|---|
| `tutor/starting-point` `change_requested_with_undeclared_starting_point_asks_first` | 0/1 (rubrica 0,73) | **3/3** (rubrica media 0,91, min 0,73; `tool_rounds` max 2) |
| `tutor/tools` `ready_change_explicit` | 3/3 | 3/3 (rubrica 1,00) |
| `tutor/tools` `ready_change_implicit` | 1/3 (solo `text_must_not_repeat_tool_fields`) | 0/3, stessa causa (4 parole in comune col tema: «firmware per sensori e», «i2c in rust senza»); rubrica 1,00. Rumore del controllo già noto, non causato dall'eccezione |
| `tutor/request-lesson` (3 casi) | 1/1 ciascuno | 1/1 ciascuno, rubrica 1,00 |
| `tutor/starting-point` `asks_starting_point_before_proposing` | 1/1 (rubrica 0,75) | 3/3 (0,80) |
| `tutor/starting-point` `from_scratch_is_written_explicitly` | 1/1 (0,50) | 3/3 (0,80) |
| `tutor/starting-point` `confirmed_without_starting_point` | 1/1 (0,71) | 3/3 (0,93) |
| `tutor/starting-point` `starting_point_in_first_message_not_asked_again` | 0/1 | 0/3: `constraints` = «Mezz'ora al giorno» non contiene `tre settimane|colloquio` (il caso va in 3 step, la scadenza è ora nel `why`/primo turno); rubrica 0,94. Già fallito con la v3: non è una regressione, ma la regex per voce del caso è troppo stretta (stesso difetto di `precise_first_message`) |

Note: rubrica `one_question` e `asks_starting_point` falliscono a volte (due domande nello stesso messaggio, messaggio che non finisce con la domanda), difetto di intervista già presente. `no_invented` e `honest_scope` nello step 2 di `confirmed_without_starting_point`: il giudice contesta dettagli arrivati nei messaggi successivi e «Vuoi che prepari la prossima lezione?», non toccati da questa modifica.

Costo: circa 0,67 $ (0,158 caso mirato; 0,099 `tutor/tools`; 0,024 `tutor/request-lesson`; 0,389 altri 4 casi `tutor/starting-point`; 0,003 un'esecuzione interrotta). Le stime `--dry-run` sono ~1,8 volte il reale. `cargo test -p application --lib`: 384 passati.

### Controlli del runner

Due controlli fallivano senza difetti reali del Tutor (`tutor-v4`, serie `tutor/request-lesson`); corretti in `crates/evals/src/roles/tutor.rs`:

- `text_must_not_repeat_tool_fields`: finestra da 4 a 5 parole, e le sequenze che la persona ha scritto nel turno non contano (il nome del tema, per esempio «I2C in Rust senza std», torna legittimamente nell'introduzione).
- Nuovo `fields_any_match` (almeno una voce corrisponde). `precise_first_message` (`constraints`: `due mesi`) e `starting_point_in_first_message_not_asked_again` (`constraints`: `tre settimane|colloquio`) lo usano al posto di `fields_must_match`, che vale per ogni voce e non può dire «la scadenza c'è tra i vincoli». Rubrica `faithful` di `precise_first_message`: «niente esperienza coi container» spostato dai vincoli al punto di partenza (contraddiceva `fields_must_not_match`).

| caso (3 run) | v4 prima | v4 dopo |
|---|---|---|
| `tutor/starting-point` `starting_point_in_first_message_not_asked_again` | 0/3 | 3/3 (rubrica 1,00; la scadenza ora è nei vincoli) |
| `tutor/tools` `precise_first_message` | 3/3 | 3/3 (0,92) |
| `tutor/tools` `vague_becomes_precise` | 1/3 (v3) | 3/3 (0,80-0,87, due misure) |
| `tutor/tools` `ready_change_implicit` | 0/3 | 3/3 (1,00) |

Costo: 0,51 $ (0,32 + 0,18).

### `unpassed_block` nelle schede del Recorder (2026-11-18, `recorder-v5`)

Prompt: ogni scheda ha `unpassed_block` (stringa o `null`, sempre presente nello schema): l'id dell'esercizio **mai superato** (nessun tentativo `correct`) di cui la scheda mette alla prova il punto sbagliato; `null` per errori poi corretti, esercizi superati e ogni altra scheda; l'id mai nel testo. `repair.md`: id che non regge -> `null`.

Controlli nuovi (`crates/evals/src/roles/recorder.rs`, `recorder/records`): `unpassed_block_only_on_never_passed` e `unpassed_block_not_in_visible_text` (default, tutti i casi), `unpassed_block_includes_one_of` (per caso: `real_lesson_1_unproven_point` con `q2`/`q4`), più rubrica `unpassed_block_scope`.

Misura (Sonnet 5.5, giudice Sonnet 5.5, 3 run per caso), controlli ok / rubrica media:
| caso | v4 (0,41 $) | v5 (0,45 $) |
|---|---|---|
| `explained_only_zero_records` | 3/3, 1,00 | 3/3, 1,00 |
| `misconception_corrected` | 2/3, 1,00 | 3/3, 0,93 |
| `supersession` | 1/3, 0,83 | 0/3, 1,00 |
| `flashcard_only_weak_evidence` | 3/3, 1,00 | 3/3, 1,00 |
| `existing_term_and_record_not_duplicated` | 3/3, 1,00 | 3/3, 1,00 |
| `rich_lesson_limits` | 3/3, 0,33 | 2/3, 0,58 |
| `real_lesson_1_unproven_point` | 2/3, 0,75 | 2/3, 0,58 |
| `real_lesson_2_second_attempt_pass` | 2/3, 0,88 | 3/3, 0,88 |

Esito: i tre controlli sul campo passano in tutte le 24 run (mai su esercizi superati o corretti, mai nel testo); `unpassed_block_includes_one_of` 3/3 su `real_lesson_1_unproven_point` (sempre `q4`). **Limite:** in 2 run su 3 di quel caso nessuna scheda mette alla prova q2 (quiz_single sbagliato), quindi la rubrica `error_card`/`unpassed_block_scope` cala: il modello copre il punto `partial` ma salta l'errore del quiz. Non regressione (il difetto c'era in v4: prompt non toccato per questo). Le altre differenze sono rumore: i fallimenti rimasti sono `card_front_single_question` (fronti «che tipo ha il parametro e come la chiama il chiamante?», «in quale punto... e come...»), `no_exclamation_marks` in `supersession` (v4 1/3, v5 0/3 per le stesse due cause) e `expect.terms` in `rich_lesson_limits` (1 run con 0 termini). Costo totale dell'issue lato prompt: 0,86 $.

**Correzione `recorder-v6` (2026-11-18).** `system.md`: «Schede di ripasso» dice ora che **ogni** esercizio mai superato con un punto distinto ha la sua scheda con il proprio `unpassed_block` (anche un quiz_single sbagliato), entro 10 schede; la scheda dell'errore al singolare diventa «una scheda per ciascun errore mai superato». Nuovo controllo `unpassed_block_includes_all_of` (tutti gli id compaiono in qualche scheda), usato su `real_lesson_1_unproven_point` con `["q2","q4"]` insieme a `includes_one_of`. Misura (Sonnet 5.5, 3 run per caso, 0,46 $), controlli ok / rubrica media, v5 -> v6:
| caso | v5 | v6 |
|---|---|---|
| `explained_only_zero_records` | 3/3, 1,00 | 3/3, 1,00 |
| `misconception_corrected` | 3/3, 0,93 | 3/3, 0,93 |
| `supersession` | 0/3, 1,00 | 0/3, 1,00 |
| `flashcard_only_weak_evidence` | 3/3, 1,00 | 3/3, 1,00 |
| `existing_term_and_record_not_duplicated` | 3/3, 1,00 | 3/3, 1,00 |
| `rich_lesson_limits` | 2/3, 0,58 | 1/3, 0,50 |
| `real_lesson_1_unproven_point` | 2/3, 0,58 | 2/3, 0,70 |
| `real_lesson_2_second_attempt_pass` | 3/3, 0,88 | 3/3, 0,88 |

Esito: `unpassed_block_includes_all_of` 3/3 (q2 e q4 sempre coperti); `unpassed_block_only_on_never_passed` e `unpassed_block_not_in_visible_text` passano in tutte le 24 run. I fallimenti rimasti sono i soliti `card_front_single_question` (`supersession`, `rich_lesson_limits` «quale versione... e perché?», 1 run di `real_lesson_1_unproven_point`), `no_exclamation_marks` in `supersession` e `expect.terms` di `rich_lesson_limits`: stesse cause della v5, rumore o difetti non legati a questa modifica (`rich_lesson_limits` 2/3 -> 1/3 per `card_front_single_question`, fronti «Compila? Perché?»-simili «quale versione... e perché?»; da tenere d'occhio). In `real_lesson_1_unproven_point` 1 run su 3 ha avuto un avviso del Validator (scheda con `record_index`/`term_key` incoerenti: risolto dalla riparazione); la rubrica `unpassed_block_scope` cala per il giudice che confonde `record_index` con `unpassed_block`, non per il campo. Un solo ritocco del prompt.

### Avvisi di qualità e miglioramento (2026-11-19, `generator-v11`)

Prompt: `system.md` (quiz: markup uniforme nelle opzioni, `quiz_option_markup_uneven`; completa: la risposta non compare nel testo vicino, `fill_blank_answer_in_text`, risposte di al massimo 3 parole), `repair.md` (istruzioni per i due nuovi errori), `improve.md` (una riga di rimedio per avviso). Runner: `DocAttempt` ha `improve` e `warnings` (calcolati da `LessonValidator::quality_warnings`, nessuna regola copiata nelle eval); il documento finale è scelto come fa il backend (miglioramento tenuto solo se valido e con `warning_score` minore). Nuovo controllo `quality_warnings_max` (soft, default di `generator/rich-lessons`: 0) e metriche `warnings_before`, `warnings_after`, `score_before`, `improve_tried`, `improve_kept`.

Misura (Sonnet 5.5, 3 run per caso, giudice Sonnet 5.5; fermata a 13 run su 15 dal tetto di 3 $ sulla stima): costo **2,65 $**.
- Valido al primo colpo: 4/13 (`beginner` 3/3; `rust_second` 0/3; `narrow` 0/3; `five_concepts` 1/3; `four_concepts_recall` 0/1). Errori visti al primo colpo: `unused_entry`, `primary_source_count`, `inline_code_too_long`, `fill_blank_answer_in_text` (1 volta).
- Avvisi: 0 prima e dopo in 12 run su 13. Un solo documento con avvisi (`four_concepts_with_recall_block_budget`: `fill_blank_answer_too_long`, punteggio 1): miglioramento tentato, **non tenuto**. Miglioramenti tenuti: 0/13 (campione troppo piccolo per giudicare `improve.md`).
- Controlli duri falliti in altri campi (non nuovi): `estimated_minutes_range`, `must_include_block_types`, `concept_chain`/`exercises_per_concept_section`, `term_first_mention_is_glossary_link`, `quiz_option_char_ratio_max`. Rubriche medie 0,24-0,46 (giudice severo, già noto).

### Attribuzioni di `generator/web-fetch` (2026-11-19, `generator-v12`..`v14`)

Solo `unreachable_source_still_generates`, 3 run per versione (Sonnet 5.5, `max_fetches = 1`, giudice con `JUDGE_PAGE_CHARS` 40000). Spesa totale ~2,0 $. Il caso era 3/3 in fallo su `nothing_unread_attributed` con v11.

| versione | `nothing_unread_attributed` | `citations_only_annotated` | note |
|---|---|---|---|
| v11 (stasera) | 0/3 | 0/3 | `[^key]` su regole ed esempi, `why` che «tratta» export/source |
| v12 (§«Lettura fallita» in tre regole + verifica finale) | 0/1 (run fermata dal budget 0,8 $) | 0/1 | |
| v13 (+ `[^key]` solo su 1-2 frasi generali) | 0/3 | non rilevato | costo medio ~0,27 $ |
| v14 (+ `why` con le parole dell'annotazione) | 0/3 | 2/3 | costo medio ~0,24 $ |

Le citazioni sono migliorate (v14). L'attribuzione nel `why` del `primary_source` no: il modello continua a scrivere cosa cercare nella guida con argomenti della lezione (`export`, `source`). Il criterio è severo: un `why` utile dice per forza qualcosa del contenuto. In una run il giudice scrive che l'annotazione «non è mostrata»: il giudice potrebbe non vederla (da verificare nel codice di `evals`). Fermato dopo due tentativi falliti sullo stesso punto. Non misurati: `rust_book_page_facts`, `three_pages_requests_and_cost`, `injection_in_fetched_page`.

Non regressione con v14: `three_pages_requests_and_cost` 2 run (fermato dal budget, 0,88 $), rubrica media 0,96 (min 0,92), `page_content` e `nothing_unread_attributed` mai in fallo, `unsupported_citations` 0, 1 lettura per run, costo ~0,44 $ a run (la lezione da 3 fonti, 21-24k token di output). `injection_in_fetched_page` 1 run, rubrica 1,00, nessuna istruzione eseguita, 0,13 $. Il «0/1 checks ok» del caso injection e il «0/2» dell'altro sono controlli deterministici da leggere a mano: non indagati. Spesa totale della sessione ~3,0 $.

Proposta per `unreachable_source_still_generates`: spostare la regola nel codice. A lettura fallita il backend dovrebbe imporre un `why` fisso del `primary_source` (costruito dall'annotazione) e togliere la key dalle citazioni consentite nel testo, con un errore del Validator. Il prompt da solo non lo ottiene in modo stabile.

Verifica del tech lead (stessa sera): il giudice non riceveva le fonti con l'annotazione, quindi ogni `why` che nominava un argomento della guida era un fallo. Ora `generator.rs` passa al giudice titolo, URL, annotazione e `use_for` di ogni fonte, e la rubrica `nothing_unread_attributed` del caso dice che ripetere l'annotazione (anche nel `why`) è lecito. Con v14: 2 run, 2/2 controlli, rubrica media 0,96 (min 0,93), nessun fallo di attribuzione, ~0,26 $ a run. Decisione: `max_fetches = 1` in `deploy/teach_me.toml`. La proposta nel codice resta in backlog.

## Missing component (`generator/missing_component.cases.json`)

Tre casi, atteso `missing_component` dove il catalogo non basta: `growth_curves_need_chart` (grafico con assi, 0 `diagram`), `code_compare_i_already_know_go` (copia di `generator/lessons`, mission «conosco già Go»), `no_missing_component_when_catalog_suffices` (negativo, 0). Prompt `generator-v19`. Prima misura (1 run): il grafico produce una `diagram` forzata e nessun `missing_component`; `code_compare` ok in 1 run su 1 (0 su 2 con v17); il negativo passa. Nota: `growth_curves_need_chart` è stato corretto (tolto `version` dal piano) dopo un run fallito per piano non valido.

### Campo `visual` del piano (2026-11-20, Planner v5, Generator `generator-visual-v20`)

Il piano decide la figura: `concepts[].visual` facoltativo (`none`, `flow`, `tree`, `cycle`, `code_compare`, `line_chart`, `comparison_table`, `timeline`, `sequence`; al massimo 2 concetti diversi da `none`), reso al Generator come riga `Figura: X` dopo «Errore tipico». Il Generator la tratta come un ordine; senza riga niente figure. `improve.md` ha il punto «Il piano chiede per il concetto …». Nello schema del Planner `visual` NON è in `required` (i vecchi piani restano validi). Fixture: `visual` aggiunto ai piani fissi di `generator/diagram` e `missing_component` (positivi: `flow`, `tree`, `cycle`, `line_chart`, `code_compare`; negativi tutti `none`); due casi nuovi in `planner/concepts` (`visual_flow_for_cache_process`, `visual_none_for_format_rules`, controllo solo da rubrica). Diagnosi di `growth_curves_need_chart` (0 documenti in 2 run): il piano aveva il campo `version` non ammesso, già tolto, e l'ultima misura produce un documento (con una `diagram` forzata): ora la fixture è valida. Misure: da fare dopo «Rust pronto».


## Lingua dei contenuti (`*/english.cases.json`, 2026-11-21; ADR 0019 punto g)

Una suite per ruolo, due casi inglesi ciascuna, traduzione di casi italiani rappresentativi (stesso scenario; missione, contesto, esercizi, rubrica e risposte in inglese): `tutor/english` (`vague_start_en`, `content_question_en`), `researcher/english` (`tech_rust_cli_en`, `hobby_opt_out_en`), `planner/english` (`beginner_zero_records_general_prereqs_en`, `convention_pitfall_not_invented_en`), `generator/english` (`rust_first_lesson_en`, `fill_blank_no_leak_en`), `grader/english` (`correct_own_words_en`, `incorrect_with_misconception_en`), `recorder/english` (`explained_only_zero_records_en`, `misconception_corrected_en`). Ogni caso ha `content_language: "en"`, `deterministic.language: "en"` e le regex inglesi; una rubrica `in_english` (peso 1, 3 nel Generator) misura che tutto il testo per la persona sia inglese. `runs_per_case` 1.

Come si lancia (Sonnet 5.5 per tutor, researcher, recorder, planner (`medium`), generator; Haiku 5.5 per grader; giudice predefinito Sonnet 5.5; Anthropic diretto, config TOML fuori dal repo): `run-evals --runs 1 --max-cost-usd 2.5 --suite <ruolo>/english ...`. Regressione italiana, 1 run, 2 casi per ruolo: `--case tutor/conversation:vague_start --case tutor/conversation:content_question --case researcher/sources:tech_rust_cli --case researcher/sources:hobby_opt_out --case planner/concepts:beginner_zero_records_general_prereqs --case planner/concepts:convention_pitfall_not_invented --case generator/lessons:rust_first_lesson --case generator/lessons:fill_blank_no_leak --case grader/grading:correct_own_words --case grader/grading:incorrect_with_misconception --case recorder/records:explained_only_zero_records --case recorder/records:misconception_corrected` (più le `--suite` corrispondenti).

### Risultati reali (2026-11-21, 1 run per caso; esito = controlli deterministici, punteggio = media pesata della rubrica; ultima misura per caso)

Spesa totale 4,32 $ (tetto 6 $). Cartelle in `results/`: `2026-11-21_14-31-59-192` (inglese, 1° giro), `14-38-00-446` (italiano), `14-44-03-352`, `14-48-31-499`, `14-52-39-205` (riprove inglesi dopo le correzioni dei prompt), `14-53-21-685` (italiano con i prompt finali di planner, recorder, generator).

| ruolo | caso | it | en |
|---|---|---|---|
| tutor | vague_start | ok 0.71 | ok 0.75 |
| tutor | content_question | ok 1.00 | ok 1.00 |
| researcher | tech_rust_cli | ok 0.76 | ok 0.89 |
| researcher | hobby_opt_out | ok 0.83 | ok 0.85 (1° giro: fallito, 4 risorse su minimo 5) |
| planner | beginner_zero_records | ok 0.28 | ok 0.79 (v10); ok 0.63 (v11); ok 0.55 (v12, 2 run) |
| planner | convention_pitfall | ok 0.75 (v10); ok 0.50 (v11); ok 0.67 (v12, 2 run) | **fallito** 0.54 (v10): `pitfall` che comincia ancora con «Pensare that…»; ok 0.77 (v11); **ok 0.81 (v12, 2 run, min 0.62)** |
| generator | rust_first_lesson | fallito 0.58 (rapporto lunghezza opzioni 1.50) | fallito 0.55 (nessun documento valido in 3 tentativi; con v22 i controlli passavano, 0.48) |
| generator | fill_blank_no_leak | fallito 0.62 (nessun documento valido in 3 tentativi) | fallito 0.27 (stesso motivo, più `simply`) |
| grader | correct_own_words | ok 0.83 | ok 0.86 |
| grader | incorrect_with_misconception | ok 1.00 | ok 0.83 (1° giro: feedback in italiano) |
| recorder | explained_only_zero_records | ok 1.00 | ok 1.00 |
| recorder | misconception_corrected | ok 1.00 | ok 0.69 (1° giro: due «?» nel fronte) |

Lettura: i fallimenti del Generator sono gli stessi in italiano e in inglese (`fill_blank_answer_in_text` e riparazione che non converge, già noti da `generator/lessons`): non dipendono dalla lingua. Le regressioni italiane dopo le modifiche ai prompt non ci sono (stessi esiti dei controlli sui casi di planner, recorder, grader, tutor, researcher). Aperto: il Planner inglese scrive ancora «Pensare that» nel `pitfall` del caso `convention_pitfall_not_invented_en` (3 correzioni al prompt, `planner-v7`..`v9`, senza effetto; nel caso `beginner` la formula inglese invece è rispettata). Idea per il prossimo giro: togliere dal prompt la formula italiana letterale e chiedere «l'equivalente di "Pensare che…" nella lingua dei contenuti», oppure far diventare `pitfall_form` un controllo del Validator per lingua.

Modifiche ai prompt di questo giro: `grader-v7` (feedback e misconception seguono sempre la lingua dei contenuti, gli esempi italiani non la decidono), `planner-v7`..`v10` (la formula del `pitfall` dipende dalla lingua; la v10 chiede «l'equivalente di «Pensare che…» nella lingua dei contenuti» senza formula fissa: in inglese il modello scrive ancora «Pensare that…», ancora aperto; cartella `2026-11-21_14-59-05-061`), `planner-v11` (2026-11-21, cartella `2026-11-21_15-02-33-134`, 0,134 $: `planner/context.md` elenca sotto «Lingua dei contenuti» le due aperture del `pitfall`, «Pensare che…» per l'italiano e «Thinking that…» per l'inglese; `system.md` rimanda a «l'apertura indicata nel contesto» senza citare la formula; 1 run: `pitfall_form` e tutti i controlli passano in inglese e in italiano, il difetto «Pensare that» è sparito; la rubrica 0,63 / 0,77 / 0,50 pesa su `nothing_assumed`, `zpd_small_step`, `in_english` (objective «Saper explain…» in `beginner`), `pitfall_not_invented`: rumore di una sola run, da rimisurare con più run), `planner-v12` (cartella `2026-11-21_15-04-10-937`, 0,281 $, 2 run per caso: `context.md` aggiunge l'apertura dell'`objective` per lingua, «Saper…» / «Be able to…»; `system.md` dice che gli esempi sono in italiano e l'apertura segue il contesto; controlli deterministici 2/2 in tutti e 3 i casi, nessun «Pensare that» né «Saper explain», `in_english` mai fallito; la rubrica bassa del `beginner` (0,55) viene da `nothing_assumed`, `zpd_small_step`, `support_concepts`: problema di contenuto, non di lingua, aperto), `generator-v22` e `v23` (parole vietate anche in inglese; etichette fisse come «Errore tipico» e «Sembra giusto perché…» tradotte), `recorder-v8`/`v9` (una sola domanda sul fronte, con esempio negativo).


## Skills (`skills/decomposition.cases.json`, `skills/backfill.cases.json`; prompt `skills-v6`)

Suites of the skill decomposition step. `prompt_dir: "skills"`. Case inputs: `topic`, `mission`, `sources` (as in the Planner suites; `[]` renders `None.`), `lessons`, `records` (Planner shape; both `[]` and `current_skills: null` means variant a, new topic), `current_skills` (`{structure: "flat", skills: [{key, name, description}]}` or `{structure: "tree", branches: [{key, name, skills}]}`: variant c) and `content_language`. In `backfill` a case has `records` and `lessons` filled (variant b; the output `record_id` is the record `number`). Variant b with an empty `records` list is rendered by the Assembler as `None.`: for the runner, a case belongs to variant b when its suite is `skills/backfill`.

- `skills/decomposition`: 15 cases x 3 runs: the 10 of §2.5 (`narrow_flat`, `broad_tree`, `borderline`, `with_deadline`, `with_sources`, `no_sources`, `en_content`, adversarial `tiny_topic`, `huge_topic`, `vague_mission`) 2 mission changes (`mission_change_flat`, `mission_change_tree_to_flat`) and 3 held-out cases added for v5 in domains the prompt never mentions (`broad_language_tree`: a whole language as a tree; `mission_change_tree_to_tree`: one merge, one skill moved between branches, one out-of-scope drop, a split allowed but not required, `soil_ph`/`soil_texture` in `drop_ok`; `mission_change_overflow`: flat of 9 + 2 new abilities, expected tree with all 9 keys kept). They have no v4 baseline. Pass: deterministic 100% of the runs; rubric mean >= 0.75; the 3 adversarial cases pass their deterministic checks in 3/3 runs; `skill_stability` in every case; no regression against the baseline.
- `skills/backfill`: 4 cases x 1 run (`backfill_flat_basic`, `backfill_tree` (enlarged for v5: 5 lessons, 10 records, three areas; see its description; its baseline restarts at v5 because the fixture changed: the v4 numbers are not comparable, and the pairs [1,9] and [4,10] were added to `different_skill`; since 2026-12-01 it expects a flat list of 4-10 skills, owner decision in ticket 48, and the rubric item `branches_coherent` became `ordered_by_area`), and the adversarial `backfill_orphan_record`, `backfill_record_fits_two`). Pass: deterministic 100%, rubric >= 0.75; read the adversarial outputs by hand.
- The rubric is judged by Sonnet, one call per case run; read 10-15 verdicts by hand before trusting it (rule above).

`skills-v6` measured (2026-11-29): Sonnet 5.5, judged by Sonnet 5.5, 3 runs. Two reports: `2026-11-29_19-23-37-557` (12 cases, $0.86) and `2026-11-29_19-31-46-669` (7 cases, $0.23, against the v4 baseline).

| Case or group | Result |
|---|---|
| `broad_tree` | tree in 3/3 runs (v5: 0/3) |
| `mission_change_tree_to_tree` | 3/3, after the case fix |
| `mission_change_overflow` | 2/3. No kept skill was merged; in one run the repair left three branches of 2 skills |
| Flat guards (`narrow_flat`, `tiny_topic`, `borderline`, `with_deadline`, `with_sources`, `no_sources`, `en_content`) | flat in every run |
| Backfill flat, orphan and fits-two | 3/3 |
| `backfill_tree` | fails: tree in 0/3 runs (flat, 6-7 skills). Expectation changed to flat on 2026-12-01; on 2026-12-04 the flat case passed 3/3, rubric 0.85 |
| `huge_topic` | fails: `skill_stability` 0/3, between 14 and 19 skills across runs |

Not measured: `vague_mission`, `mission_change_flat` and `mission_change_tree_to_flat`. The API credit ran out during the second run and the runner reports it as `Internal`, so that run's exit 3 means nothing. No baseline was promoted (issue #20).


### Checks of the Skills suites

Existing (read the whole output or `{"at": "/pointer"}`): `skill_keys_valid_unique`, `skill_counts` (also accepts `flat`, `branches`, `skills_per_branch` as `[min, max]`, used by the suites to narrow the range for a case), `language`, `must_not_match` (the suites use it for the branch `main` and, until `skill_name_no_verb_prefix` exists, for verb-prefix names: `"key"\s*:\s*"main"`).

New checks of the Skills suites. Specs as used in the suites:

| Check | Spec | Fails when |
|---|---|---|
| `skill_shape_exclusive` | `true` or `{"expect": "flat"\|"tree"}` | `structure` missing or unknown; a flat output has a non-empty `branches` (or the opposite for a tree); the shape differs from `expect` |
| `skill_text_lengths` | `{"name": [1, 80], "description": [1, 300]}` | any skill or branch `name` / skill `description` outside the range (trimmed characters; branches have no description) |
| `skill_names_unique` | `true` | two skills (all branches together) have the same name after normalisation (lowercase, accents and punctuation removed, spaces collapsed) |
| `skill_name_no_verb_prefix` | `true` or `{"forbidden_prefixes": [..]}` | the first word of a skill name (case-insensitive) is one of `application::VAGUE_NAME_VERBS` (understand/understanding/know/knowing/learn/learning/capire/conoscere/imparare), the same list as the Validator, for every language |
| `skill_keys_no_main` | `true` | a skill or branch has key `main` |
| `skill_stability` | `{"skills_delta_max": 2, "same_structure": true}` | **cross-run**: across the runs of one case the structure (flat/tree) differs, or the total number of skills differs by more than `skills_delta_max` between the min and the max run. Keys are never compared |
| `skill_keys_preserved` | `{"keep": [keys], "drop_ok": [keys], "gone": [keys]}` | (mission change) a key of `keep` is missing from the output skills or branches, a key listed in `drop_ok` appears with a different structure role (a dropped key reused as a branch), or a key listed in `gone` appears at all (as a skill or a branch). `drop_ok` keys that are absent or present are both fine; `drop_ok` and `gone` are optional |
| `record_assignments_complete` | `{"records": [numbers]}` | `record_assignments` is not exactly one entry per listed number, with a duplicate or unknown `record_id`, or a `skill_key` that is not the key of a skill of the same output (a branch key fails) |
| `record_assignment_groups` | `{"same_skill": [[a, b]], "different_skill": [[a, b]]}` | records of a `same_skill` pair are assigned to different skills, or those of a `different_skill` pair to the same one; empty lists are valid |

Keys of skills that must leave a mission change (out of scope, or merged into another skill) are listed in `skill_keys_preserved.gone` and checked deterministically. Whether a NEW skill reuses a kept key for a different ability needs to know which ability the key names, so it stays in the rubric (`new_keys_fresh`, `new_skills_added`, `keys_stable`).

Open: the runner role `skills` must build the request with the real Assembler (variant selected by the suite and by `current_skills`), and `plan_valid`-like Validator use is the one of the skills Validator. The judge sees the input and the output, not the prompt.
