# Assessment lessons: diagnostic, branch assessment, final assessment

> Screens of the lesson kinds `diagnostic`, `branch_assessment` and `final_assessment` (`lessons.md` §2 `Lesson.kind`; §5.1; §6; `skills.md` §7.4, §7.8; `sdui.md` §11.2 and v1.11 §11.4). They are `Lesson`s drawn by the lesson screen (`lesson.md`) with the differences below. The follow-up loop and the surprise check are in `../components/open_answer.md` (§S2-§S4); the prediction block is in `../components/prediction.md`. The path that leads here (the next-step card, chat or lesson `via`) is `next-step.md`. Spec text in English, UI strings in Italian. Points for the owner: the label "Open" with the number "decision N", collected in §11.

## 1. Didactic purpose and principles

1. **Measure, do not teach, and do not leak.** These lessons produce evidence of what the person can do *unprompted*. Anything on the screen that helps the answer (glossary, index, a hint, the difficulty label, the Tutor) contaminates the measure. Hence: no context pane, no glossary markers in the questions, no Tutor button, no `difficulty` shown (no unintended cues, P7).
2. **One question at a time** (segmenting, Mayer; P1, P3). A document of 12 open answers is not a scroll of 12 cards.
3. **Retrieval, not recognition** (P5): open answers only; the field is empty each time.
4. **The mistake is information, the tone is calm** (P6, P9): no red alarm, no score, no streak, no «hai fallito». A result says what was shown and what happens next.
5. **Honesty about consequences, without cues.** Before starting, the person is told what the lesson is, how many answers each question gets and that answers count immediately (`skills.md` §7.8: a wrong answer creates its evidence at once, even if the lesson is abandoned). Nothing says which question will be hard.
6. **Delayed feedback is deliberate in the diagnostic** (no feedback and no explanation until the end), **immediate in the assessments** (contract), but **in both assessments the app holds the verdicts and feedback until the last question of the lesson is sent** ("the outcome comes at the end", §4).

## 2. Shared presentation: one question per step

The three kinds contain a level-1 title as first block, then only `open_answer` blocks (`sdui.md` v1.11 §11.4; no other heading), so the section model of `lesson.md` §2 would give **one long section**. The app therefore applies a **paged presentation** to `Lesson.kind ≠ lesson` (local rule, no contract change):

- **Step 0, «Introduzione»**: an app-drawn intro panel (copy per kind, §3-§5) + primary button «Inizia» (56 dp). Not part of the document. Shown whenever the lesson is opened with no answer yet; skipped when resuming.
- **Steps 1..N**: each `open_answer` block is its own *virtual section*, in document order, revealed with «Avanti» exactly like a section (`sectionReveal`, `lesson.md` §2); the previous step stays above and can be re-read by scrolling, but its field is read-only (one attempt only).
- **TopBar subtitle**: «Domanda k di N» (replaces «Sezione k di N»; the progress bar value is `(k − 1 + answered)/N`). **Decided (owner, 2026-11-29): option a** — the counter is in the TopBar only: the task is finite, up to 12 questions in ~10 minutes, and knowing where you are lowers uncertainty (goal gradient); it is **never** next to a verdict in the diagnostic, and never inside the card, so it does not become a score.
- **Reader tools.** In `branch_assessment` and `final_assessment` the highlight, ink (pen) and listen («Ascolta») tools are **hidden** (Decided, owner, 2026-12-06): the assessment stays a test, and marks or audio would turn it into study material. The diagnostic keeps them.
- **Context pane and index: absent** on every size (`lesson.md` §3.3 is not used): no glossary, no sources, no «Chiedi al Tutor» block, no `ask_agent`. On expanded the column is centred at `readingMaxWidth` 600 dp with the margins of `lesson.md` §3.
- **Question text**: rendered as in any exercise; the Generator puts no glossary markers in these questions (§10), so nothing is tappable in practice. Code of the question (`sdui.md` §4.1) is shown as in `_exercises.md` §10.
- **ContinueBar**: locked state «Rispondi alla domanda per continuare.»; after the answer «Avanti»; on the last question «Termina la diagnosi» / «Termina la verifica» (replaces «Completa lezione»; primary 56 dp). When the intro is the only step (a lesson with no question to show), the button reads «Completa lezione». Same lock behaviour as `lesson.md` §5.
- **Keyboard open, tablet landscape** (visible height ≈ 800 − 56 − ~330 ≈ 400 dp): the scroll target is the field with the last two lines of the question above it; the integrated problem (field of 6 lines ≈ 168 dp) shows the field and «Invia» and lets the question scroll away (as §7b on the phone).
- **Leaving**: ✕ and system Back save and return to the topic with no dialog (as `lesson.md` §4, rule 5). The lesson stays `in_progress` and reopens at the first unanswered question; answered questions stay answered (**one attempt**: the app never offers a change). The intro says so (§3-§5).
- **Offline**: attempts queue as in `lesson.md` §8.1. The diagnostic needs no network to proceed (no grading); the assessments need the server for each verdict (see §4); with no network the diagnostic shows its saved line; in the assessments, under the hold (§4), the card shows the same saved line as online, not a verdict and not «Risposta registrata» (that state appears only after the release, for a card still `pending`). «Avanti» unlocks.
- **Timer, score, streak, comparison**: none.

## 3. Diagnostic lesson (`kind = diagnostic`, every block `purpose = diagnostic`)

**Didactic purpose.** Place the person on each skill of the branch before any explanation, so that the first lesson starts at the right point and nothing is taught that is already known (expertise reversal; `skills.md` §7.4). Retrieval before instruction also primes the later teaching (pretesting). The placement is computed **after** all answers are graded; hence nothing is graded or explained while the person answers.

### 3.1 Intro (step 0)

`Surface static`, title `ui.title3` `ink` = `Lesson.title`; body `ui.bodyL` `ink`:
- «Qualche domanda per capire che cosa sai già, dalla più facile alla più difficile. Rispondi con parole tue, anche a intuito.»
- «Non ti dico com'è andata finché non finiamo: serve a partire dal punto giusto, non a giudicarti. Se non sai una cosa, va bene dirlo.»
- `ui.bodyS` `inkSoft`, **only when the map has more than one branch**: «Riguarda solo questo ramo: gli altri hanno la loro diagnosi più avanti.» (`socratic-flow.md` §6)
- `ui.bodyS` `inkSoft`: «Ogni domanda ha una sola risposta. Se esci, riprendi da dove eri.» (about 10 minutes, only if `estimated_minutes` ≥ 1: «Circa {n} minuti.»)

The sentence «dalla più facile alla più difficile» is the copy of `next-step.md` §3 row 7; the fixed set has a medium and a hard question per skill (`skills.md` §7.4), so the Generator must order the blocks **by ascending difficulty** (§10) to keep the sentence true. The app never shows `difficulty`.

### 3.2 A question step

```
┌ ExerciseCard ──────────────────────────────────────────┐
│ (✎) Risposta aperta                                    │  same header and instruction as practice
│ Che cosa succede ai riferimenti quando…                │
│ Rispondi con parole tue.                               │
│ ┌────────────────────────────────────────────────────┐ │
│ │                                                    │ │  field as open_answer.md
│ └────────────────────────────────────────────────────┘ │
│ [ Invia ]  [ Non lo so ancora ]   0 / 600              │  (diagnostic only)
└────────────────────────────────────────────────────────┘
(after Invia)
│ (lock) Risposta salvata. La vedremo alla fine.         │  ui.body inkSoft, icon lock 20 inkSoft
[ Avanti ]
```
- **After «Invia»**: the field becomes read-only, the attempt is saved `pending` by design (the server does not call the Grader; `lessons.md` §5.1) and the card shows the single line «Risposta salvata. La vedremo alla fine.» No `StatusPanel`, no spinner (nothing to wait for), **no «Valuta ora»**, **no automatic re-grade**, **no «Risposta registrata»**, no «Ne parlo col Tutor», no verdict colour. If the request fails, the answer goes to the local queue and the same line is shown (the diagnostic never blocks on the network). «Avanti» unlocks at once.
- The answer is **never** shown as «corretta» or «sbagliata» in the card, the TopBar, the progress bar or TalkBack.
- **«Non lo so ancora»** (**Decided (owner, 2026-11-29): option a, diagnostic only**): text button 48 dp beside «Invia», visible only in the diagnostic. It sends the fixed answer text «Non lo so.» (string resource in the Topic language) as a normal attempt; the Grader treats it as wrong. It gives an honest way out instead of junk text typed to unlock «Avanti», which would make the placement noisier and the person feel they are cheating. It is not offered in `branch_assessment` and `final_assessment`, which have no skip and no «Non lo so»: the lesson cannot be finished while a question is unanswered (the person must send an answer to each question to reach the end), so a person who does not know writes what they can. It is not offered on the other purposes (on `practice` it would be a shortcut into the follow-up scaffold and the explanation, bypassing retrieval).
- **Not shown during the lesson**: difficulty, skill name, the correct answer, any hint.

### 3.3 Ending the diagnostic

«Termina la diagnosi»: the queue of attempts is sent (up to 50 per request, at most one `open_answer` per request: the app sends them in sequence; for a diagnostic the server answers at once, so ~12 requests are quick), then `POST /lessons/{id}/complete`; error handling as `lesson.md` §7.2. The Summary of §6 opens.

## 4. Branch assessment (`kind = branch_assessment`, `purpose = assessment`)

**Didactic purpose.** Confirm that every skill of the branch holds unprompted, one open question per skill, no scaffolding. Each correct answer counts as spontaneous recall even if the lesson is not passed (`skills.md` §7.8); the person must not be afraid to try.

**Intro (step 0)**: title = `Lesson.title`; body: «Una domanda aperta per ogni abilità del ramo. Ogni domanda ha una sola risposta, senza rilanci.» · «Le risposte contano subito, anche se esci a metà. Una risposta giusta conta come prova anche se la verifica nel complesso non va a buon fine.» · «Qui «quasi» conta come da rivedere.» · «Vedrai l'esito delle domande alla fine.»

**A question step** (same card as §3.2 without «Non lo so ancora»; field, counter, «Invia» as `open_answer.md`). The verdict is **held** (below), so after «Invia» the card shows the saved line, not a panel.

**Held verdicts: one rule for both assessments** — **Decided (owner, 2026-11-29): the outcome comes at the end.** The app holds every verdict and feedback of an assessment lesson (`branch_assessment` and `final_assessment`) until the **last question of the lesson is sent**. Why: feedback on early questions teaches material that later questions measure, and the integrated problem needs the same protection. Grading, evidence and the contract are unchanged: the backend grades each answer at once (tech lead, `lessons.md` v1.17); holding the **display** is an app rule.
- **After «Invia»**: the answer box is read-only and the card shows one line, `ui.body` `inkSoft`, icon `lock` 20 `inkSoft`: «Risposta salvata. Vedrai l'esito alla fine della verifica.» No spinner, no `StatusPanel`, no verdict, no «Valuta ora» (the grade, if it arrives, is stored and not drawn; if it is `pending` the app retries grading once on its own, silently, and the closing job grades the rest). «Avanti» unlocks at once.
- **Held state is derived, not stored**: a question is held while **some question of the lesson has no attempt** (sent or in the local queue) in `LessonView.attempts` merged with the queue. If the person leaves and comes back before sending the last question, the cards are **still held** (same line), whatever the backend grades meanwhile. Reopening never draws a held verdict.
- **Reopening late**: when an unfinished branch assessment is reopened more than a day after the last attempt, and its verdicts are still held, a quiet line (`ui.body` `inkSoft`, above the first card) says «Le tue risposte contano già; l'esito arriva alla fine».
- **Release**: when the last question is sent (**also when the last answer is only in the offline queue**: the queue counts as an attempt, so the release fires without waiting for the network; cards drawn from the queue show «Risposta registrata» until graded), every card of the lesson is replaced **in place** by its normal state (verdict panel, feedback, «La tua risposta», the strict line for `partial`; `feedbackAppear`), with no focus change and no scroll. One polite announcement «Esiti delle domande disponibili.» The last question shows the progress panel «Sto valutando la tua risposta…» and then its own panel as soon as it is graded; a card still `pending` after the release becomes the «Risposta registrata» state with «Valuta ora».
- **No «Ne parlo col Tutor»** on any card (it would let the person ask about later questions in the middle of the measure; the Summary offers it). **No follow-up** (if `grade.follow_up` is not null, ignore it).
- «Avanti» is unlocked after the answer in every case, also when offline.
- The Summary (§6) shows everything in any case. Words and variants are the fixed ones of `_exercises.md` §4, with the strict `partial` rule.

## 5. Final assessment (`kind = final_assessment`) and the integrated problem

**Didactic purpose.** One question on the weakest skill of each branch, plus a problem that needs several skills together (transfer; the integrated problem tests use, not recall of facts).

**Intro (step 0)**: «Una domanda per ramo, sull'abilità più debole, e poi un problema che le mette insieme. Ogni domanda ha una sola risposta, senza rilanci.» (flat topic: «Una domanda per abilità, e poi un problema che le mette insieme.»; **not implemented**: the app always shows the branch wording) · «Le risposte contano subito, anche se esci a metà.» · «Per il problema servono tutti i passaggi.» · «Vedrai l'esito delle domande alla fine.»

**Question steps**: as §4.

**Integrated problem step** (`purpose = integrated`, no `skill`; the document the app receives has no `rubric_points`, `lessons.md` §6.4):
- Same `ExerciseCard` with the header «Problema» (icon `puzzle`) in place of «Risposta aperta» and the fixed instruction «Risolvi il problema scrivendo i passaggi, non solo il risultato.» (it states the form, not the content; no cue about the rubric).
- Field min 6 lines (≥ 168 dp), grows to 14 lines, then scrolls; `max_chars` of the block (the Generator sets 600-1500). Counter, «Invia» as `open_answer.md`.
- Verdict: `correct` / `partial` / `incorrect` with the Grader's `feedback` (what was missing, prose; **no list of rubric points**: the app never has them) and, for `partial`, the fixed line «Nel problema servono tutti i passaggi: «quasi» conta come da riprovare.»
- Verdict and feedback of the problem follow the held rule of §4 (they are drawn when it is graded, after the release).
- **The app does not depend on the problem being last.** The Generator puts it last (§10) because its result depends on the whole lesson, but the held rule is "some question has no attempt": once every question, in whatever order, is sent, nothing is held. The release is the same if the problem is sent before another question: it is held like any other until the last attempt exists.

## 6. Summary after «Termina…» (`lesson.md` §7 for these kinds)

The Summary of `lesson.md` §7 is reused (TopBar ✕, title, `objective` line, bottom actions) with these differences. Title: «Diagnosi completata» / «Verifica del ramo completata» / «Verifica finale completata». The parts «Cosa hai fatto» and «Da rivedere» of §7.1 are **replaced** by the hero below (the diagnostic would reveal verdicts; the assessments show them in the hero). The block «Cosa hai dimostrato» (the Recorder) stays, below the hero, **only when it has records or terms**: the «Questa volta non ho aggiunto niente al registro» state C is **not shown** for these kinds (it would sound like a result of the test).

### 6.1 The job and the `assessing` step

The hero is the job's progress panel while `lesson_completion` runs (`Surface` with a 1 dp `line` border, title `ui.title3` «Il tuo punto di partenza» for the diagnostic, «Esito della verifica» for the assessments, spinner 20 `accent` + one line, live region Polite, no percent, no estimate). The same panel, on the `assessing` line, stays while the job is done but the map (read for the names) or `assessment_result` has not arrived yet: nothing partial is drawn. One line per step, by kind:

| `progress.step` | diagnostic | branch / final assessment |
|---|---|---|
| `grading` | «Valuto le tue risposte…» (all of them are graded now, it may take about a minute) | «Valuto le risposte rimaste…» (usually passes at once: most are graded already) |
| `assessing` | «Calcolo da dove partire…» | «Controllo l'esito della verifica…» |
| `recording` / `saving` / unknown step | «Registro cosa hai dimostrato…» · «Salvo il registro…» · as `lesson.md` §7.2 | same |

The job **status** `queued` (`jobs.md` §2) is not a step: it uses the `recording` text. The steps are only `grading`, `assessing`, `recording`, `saving`.

Under the line, `ui.bodyS` `inkSoft`: «Puoi uscire: lo faccio comunque.» After 60 s: «Sta richiedendo più del solito. Puoi uscire: il risultato resta qui.» The `assessing` step is listed for every kind (stable `progress.step` list); for `kind = lesson` it passes at once and the text for `recording` is used if it is ever seen.

### 6.2 Diagnostic outcome: «Il tuo punto di partenza»

When the job `succeeded` the app reads `GET /topics/{id}/skills` (the job `result` and the `Lesson` carry no placement; resolved (tech lead): the app reads the map after the job succeeds) and draws, for the skills in `Lesson.skill_keys` (if empty: the skills of the branch `Lesson.branch_key`):

```
┌ Il tuo punto di partenza ──────────────────────────────┐
│ Ownership e borrowing                                  │  name ui.bodyL ink
│ [■■□□]  Livello 2 · Riesci a seguirlo                  │  LevelMeter + ui.bodyS inkSoft (skill-map.md §4.1-4.2)
│ ──────────────────────────────────────────────────     │
│ Lifetimes                                              │
│ [□□□□]  Livello 0 · Non lo conosci                     │
│ Un livello 0 non è un voto: è il punto da cui si parte.│  ui.bodyS inkSoft, only if some skill is at 0
│ Le prossime lezioni partono da qui.                    │  ui.body inkSoft
│ ✓ Diagnosi › ● Lezioni › ○ Verifica del ramo › ○ …     │  path strip, see below
│ Questa era la diagnosi del ramo «Fondamenti». Ora le   │  ui.body inkSoft, variant A-D
│ lezioni di questo ramo, poi la sua verifica. Gli altri │
│ rami li diagnostichi quando ci arrivi, uno alla volta. │
│ [ Rivedi le tue risposte ]                             │  text button 48 dp
└────────────────────────────────────────────────────────┘
[ Vai al prossimo passo ]  primary 56 dp (tab Lezioni, where the next step is)
[ Vedi la mappa ] [ Chiedi al Tutor ]   secondary
```
- **Path block** (decided from issue #57; wording and strip rules in `socratic-flow.md` §6): states the per-branch cycle **Diagnosi → Lezioni → Verifica del ramo → ramo successivo**, so the person knows the other branches are diagnosed later, one at a time, not now. Variants by the map read after the job: **A** branched, not the last branch: «Questa era la diagnosi del ramo «{nome}». Ora le lezioni di questo ramo, poi la sua verifica. Gli altri rami li diagnostichi quando ci arrivi, uno alla volta.» **B** last branch: «Questa era la diagnosi del ramo «{nome}». Ora le lezioni di questo ramo, poi la sua verifica e la verifica finale.» **C** flat: «Ora le lezioni, poi la verifica finale.» **D** skills request failed or branch unknown: «Ora le lezioni partono da qui. Il resto del percorso è sulla mappa.» The strip is a `FlowRow` (horizontal from 480 dp, wraps under large fonts, no font-scale cutoff; variant D shows only Diagnosi, Lezioni, Verifica del ramo), words plus icon (done `check` «fatta», now `circle-dot` «ora», later `circle` «dopo»), no progress bar, no percent, no count. Not drawn when the job failed (§6.4).
- Same `LevelMeter` and level words as `skill-map.md` §4.1-§4.2, without «all'obiettivo» ticks and without the estimate/peak lines (it is a snapshot, not the map). No bars on a topic total (P9 revised).
- Neutral on a repeated diagnosis too: the screen shows the *current* levels, never "you went up/down" (the app cannot know; `skills.md` §7.4: a repetition only restores).
- If the skills request fails: «Il punto di partenza è sulla mappa.» + «Vedi la mappa».
- **Decided (owner, 2026-11-29): option a** — the Grader writes a `feedback` for each diagnostic answer, offered **on demand**: «Rivedi le tue risposte» opens a read-only list (question, «La tua risposta», verdict word and feedback, in document order, **no difficulty, no level change**); a second text button «Nascondi le tue risposte» (48 dp, same place) collapses the list. An answer the Grader has not graded yet shows «Risposta registrata · la valuto a breve» (icon `clock`) and no feedback. The review exists **only in the diagnostic summary**. Feedback is worth reading once the measure is complete (Hattie); it is never drawn during the lesson and never expanded in the hero (it would turn the placement into a test result).

### 6.3 Assessment outcome (from `Lesson.assessment_result`)

The screen heading (`ui.title1`) of the branch and final assessments is «Verifica del ramo completata» / «Verifica finale completata»; «Esito della verifica» is the title of the progress panel (§6.1). The answer review list of §6.2 is **not implemented** for the assessments: the summary shows the rows below only.

`Lesson.assessment_result` is `null` until the `assessing` step succeeds (§6.1 shows the progress; there is no `pending` status, `lessons.md` §2), then `status` is `passed` or `failed`:

| Outcome | Hero (`Surface static` unless noted) | Body |
|---|---|---|
| `passed`, branch | `Surface` with a 1 dp `line` border and a polite live region; icon `check-circle` `correct` (icon + words), title «Ramo «{nome}» superato» (name unknown: «Ramo superato») | «Hai dimostrato tutte le abilità del ramo. Il prossimo ramo, «{nome}», comincia con la sua diagnosi.» Last branch: «Hai dimostrato tutte le abilità del ramo. Resta la verifica finale.» Next branch unknown (skills request failed): «Il prossimo ramo comincia con la sua diagnosi.» (`socratic-flow.md` §6) |
| `passed`, final | icon `check-circle` `correct`, title «Argomento completato» | «Hai dimostrato tutte le abilità e superato la verifica finale. I ripassi continueranno a tenerle allenate.» (no confetti, no animation, as `next-step.md` row 6) |
| `failed` | `StatusPanel info` (never `danger`/`warning`: it is not a fault), title «Verifica da ripetere» | «Alcune risposte non hanno ancora retto. Succede: la verifica serve a trovare dove rinforzare.» |

Below the hero, always:
1. **«Cosa hai fatto»** (shown for `passed` and `failed` only): one row per question in document order: skill name (from `GET skills` by the block's `skill`; unknown key: «Domanda {k}») + verdict as in `lesson.md` §7.1 (`check-circle` «Corretto» / `minus-circle` `partial` «Da rivedere»; a question never answered counts as «Da rivedere»; an answer still ungraded shows `clock` «Risposta registrata · la valuto a breve»). Only the first attempt counts. The integrated problem row, **only when `integrated_passed` is not null**: «Problema che mette insieme le abilità» + «Corretto» / «Da riprovare» from `integrated_passed` (no list of points: the app has no `rubric_points`).
2. When `failed`, first the list **«Da rinforzare»** (when `failed_skill_keys` is not empty, below), then **«Cosa succede ora»** (`ui.body` `ink`, three lines, none about the future checks):
   - «Le risposte giuste contano comunque come prova.» (`skills.md` §7.8, confirmed by the owner)
   - `failed_skill_keys` not empty: «Una risposta sbagliata può abbassare di uno il livello di quell'abilità (al massimo una volta al giorno); si risale.» Empty (only the integrated problem failed): «Il problema non cambia i livelli.» (never "no level changed": correct answers still write evidence)
   - «Le prossime lezioni si concentrano su queste abilità. Potrai ripetere la verifica {available_at}, quando sono tornate all'obiettivo. Il tempo fra due prove aiuta a fissare.» The third line is drawn only once the next step has been read, and the app reads it **only for a failed branch assessment**: for a failed final assessment it is **never drawn** today, although the map's `final_assessment.available_at` could feed it (mismatch, not fixed). `available_at`: absolute time of `skill-map.md` §6.1, read from the next step (`wait` / `assessment_cooldown`) or, for the final assessment, from `final_assessment.available_at` in the map while it is still ahead; if neither says: «Potrai ripetere la verifica quando sono tornate all'obiettivo e non prima di 24 ore.» Never a countdown (`topic.md` F9).
   The fail list «Da rinforzare»: the names of `failed_skill_keys` (unknown key: «Domanda {k}») with `minus-circle` + «Da rivedere». No red, no «hai fallito», no «non superata» in the title.
3. Actions: primary «Vai al prossimo passo» (56 dp, full width; returns to the Topic on the tab Lezioni, where the card is the new step), secondary «Vedi la mappa» and «Chiedi al Tutor» (the Tutor is allowed now that the measure is over; prompt «Ho appena finito la verifica «{titolo}». Puoi aiutarmi a ripassare i punti che non mi sono chiari?»). The two secondary buttons share one row on medium and expanded and stack full width on compact. **Mismatch**: «Vedi la mappa» opens the Topic on the «Cosa sai» tab at the voice already in use (default «Registro»), not on «Mappa».

### 6.4 Job failed

For these kinds a `failed` job usually means an attempt stayed `pending` (`lessons.md` §6: the placement and `assessment_result` depend on every grade). The copy of `lesson.md` §7.2 state D is **replaced** for `invalid_output`, `upstream_failed`, `timeout`, `interrupted`, `internal` by: title «Non ho potuto valutare tutte le risposte», body «Le tue risposte sono al sicuro. Per {stabilire da dove parti | calcolare l'esito} mi servono tutte le valutazioni: riprova, spesso basta.» + «Riprova» (`POST …/jobs/{job_id}/retry`, then §6.1) + `Disclosure` «Dettagli». `rate_limited` and the `llm_*` codes: as `lesson.md` §7.2 / `llm-key.md` (in the app the `llm_*` key, credit and budget codes show the panels of `llm-key.md`; `rate_limited` keeps the `lesson.md` §7.2 copy; every other code gets the copy above in a `danger` `StatusPanel` with «Riprova» and `Disclosure` «Dettagli»). **Nothing partial is shown** (no half placement, no half result). «Vai al prossimo passo» stays enabled: the next-step card will say what is pending.

**Result missing.** If the job is `succeeded` but `assessment_result` is still `null` after the lesson was read once more, the hero is a neutral `StatusPanel info` with the same title and assessment body as above and a secondary «Riprova» that reads the lesson again (no spinner, no result drawn).

## 7. Standard mode

An assessment lesson in a `standard` Topic (final assessment optional, `next-step.md` §6) looks and behaves the same (the kind and the purposes decide, not the mode). Only the surrounding copy differs (it is optional). Diagnostic lessons exist only in socratic mode in practice, but the app does not rely on that.

## 7b. Phone (compact)

- Paged presentation, intro, «Avanti», counter: unchanged, one column with 16 dp margins.
- «Invia» and «Non lo so ancora» stack (primary above, both full width) below 400 dp width or at font scale ≥ 1.3; on wider compact screens at normal font they sit on one row (gap 8 dp), «Invia» first.
- Keyboard open in portrait (visible height ≈ 400 dp): the scroll target is the field with the last two lines of the question above it; the integrated problem (field of 6 lines ≈ 168 dp) shows the field and «Invia» and lets the question scroll away. The `question` of the problem is ≤ 400 characters (`sdui.md` §4); the context goes inside the question itself, and code in the `code` field of the `open_answer` (no `paragraph` before it: `final_assessment` allows only `open_answer` blocks, `sdui.md` §11.4), so the context scrolls away with the question when the keyboard is open (§10).
- Summary hero: the `LevelMeter` moves **below** the skill name (as the map's `SkillRow` on compact); buttons stacked full width, primary first.

## 8. Accessibility

- Order per step: question → field → «Invia» (→ «Non lo so ancora») → saved line / panel → «Avanti». Each step is a group with `paneTitle` «Domanda k di N» (decision 5: the counter is in the TopBar subtitle and here only, never inside the card); new step: focus to the card's question, polite «Domanda k di N».
- Diagnostic saved line, and the held line in the branch and final assessments: `liveRegion = Polite` «Risposta salvata.»; nothing says right or wrong.
- Hero: the title is a `heading`; level text as `skill-map.md` §4.2 («Ownership e borrowing. Livello 2 di 4: riesci a seguirlo.»); `LevelMeter` hidden from the tree.
- Contrast: only existing pairs. Font 200 %: «Invia» and «Non lo so ancora» stack full width, «Invia» first; hero rows grow.
- Keyboard: Ctrl+Enter = «Invia» in a question, «Avanti» when the answer exists, «Vai al prossimo passo» in the Summary.

## 9. What these screens must not do

Show `difficulty`, the skill name or a hint during the questions; show any verdict in the diagnostic before the Summary; a Tutor button, a context pane or glossary taps during the questions; a countdown, a score, a percentage, a streak or confetti; red or «hai fallito» / «bocciato»; «Valuta ora» or a retry offer in the diagnostic card; a follow-up field; offering to change a submitted answer; a list of rubric points; saying that levels "went up" or "went down" in the lesson (the `Attempt` carries no level, and a demotion is limited to one a day).

## 10. Rules for the Generator (handed to llm-engineer)

- **Diagnostic**: order the blocks by ascending difficulty across the branch (all «medium» questions of the branch before the «hard» ones, skills in `position` order inside each group) so that the intro sentence is true and the person warms up; a level-1 title as first block, then only `open_answer` blocks, no other heading (validator, `sdui.md` v1.11 §11.4); questions self-contained, answerable in 2-4 sentences, `max_chars` 300-600; no question that is answered by the previous one (they are one-attempt, independent). Never mention the difficulty in the text.
- **Branch assessment**: one question per skill of the branch, in `position` order; each independent of the others; self-contained (code in its own `code` field).
- **Final assessment**: the branch questions first (weakest skill of each branch), the integrated problem **last**; the problem needs at least two skills and states what to produce (a plan, a short program, a diagnosis) without naming the skills; its `max_chars` 600-1500 (the answer length); its `question` ≤ 400 characters (`sdui.md` §4); the context of the scenario goes **in the question** (no `paragraph` or other block: the validator rejects anything but `open_answer` in a `final_assessment`, `sdui.md` §11.4), and code in the `open_answer` `code` field (`sdui.md` §4.1). `rubric_points` 2-6 observable steps.
- All: **no glossary markers (`[[ ]]`)** in the question text (a definition is a cue; the app renders markers as usual so that nothing differs from practice); the same register and the same instruction line as a practice question; no «attenzione, questa è la verifica» in the text; no hint; no question whose wording contains the answer of another question of the same lesson.

## 11. Decisions, contract status, notes for android-dev

**Decided (owner, 2026-11-29)**
- **Decision 5, option a:** «Domanda k di N» in the TopBar only (§2).
- **Decision 6, option a:** «Non lo so ancora» in the diagnostic only (§3.2).
- **Decision 7, option a:** the diagnostic's per-answer feedback on demand from the summary (§6.2).
- **Decision 8, option c, extended:** in **both** assessments the verdicts and feedback are held by the app until the last question of the lesson is sent (§4, §5). Decided (owner, 2026-11-29).

**Contract status (resolved, tech lead; `lessons.md` v1.17)**
- C5 resolved (tech lead), rejected: after the diagnostic job succeeds the app reads `GET /topics/{id}/skills`.
- C6 resolved (tech lead), rejected: retry times come from the skill map (`skills.md`): `final_assessment.available_at` in the map, and the next step for a branch.
- C7 resolved (tech lead), accepted: a diagnostic `open_answer` is saved `pending` without a Grader call; re-sending returns the saved `pending` attempt (no «Valuta ora»).
- Grading stays immediate in the backend for assessments; holding the display (decision 8, both assessments) is an app rule.
- Still open: whether a repeated diagnostic opens with `lesson_id` (resume) or is created with `start` (`next-step.md` §12 open 3).

**Not implemented or different in the app today** (report, not fixed): flat-topic wording of the final-assessment intro (§5); the answer review in the assessment summaries (§6.3, diagnostic only); the retry-time line for a failed *final* assessment (§6.3); «Vedi la mappa» opening «Cosa sai» on the voice in use instead of «Mappa» (§6.3).

**Notes for android-dev**
- One `LessonScreen`; paged presentation (`PagedSections`) selected by `Lesson.kind ≠ lesson`; document order is the step order; draft, answered and attempt state per `block.id` as today.
- The held state of an assessment is a pure function of the attempts: held while some question has no attempt (sent or queued); no stored flag.
- Strings per kind: `assessment_*` and `completion_step_*` in `feature/lesson`, `sdui_diagnostic_*` and `sdui_assessment_saved_held` in `sdui`; level words reuse `skill_level_0..5` of the map.
- Constants in code: integrated field 6 to 14 lines (min 168 dp), answer field 4 to 10 lines (min 120 dp), actions stack below 400 dp or at font scale 1.3; the scroll after a grade uses `sectionReveal` (300 ms). No change to `tokens.json`.
- Do not log answers, skill keys or levels.
