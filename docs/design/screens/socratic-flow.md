# Socratic flow: guided transitions (mission → skills → diagnostic → branch cycle)

> Source: GitHub issue #57 (tablet test of #19). Contracts used, none changed: `skills.md` §3, §9, §10 (map `status`, `job_id`, NextStep); `jobs.md` (kinds `skill_decomposition`, `skill_backfill`; events `job_updated`); `mission.md` and `chat.md` (events `topic_updated`, `mission_confirmed`). Companion specs: `next-step.md` (the card of the tab Lezioni), `skill-map.md` §3.2-3.4, `mission.md` §3 and §5, `chat.md` §10c, `topic-settings.md` §5 (method sheet), `assessment-lessons.md` §3.1 and §6, `components/prediction.md`. UI copy Italian, prose English. **No new colour token.** Reference: tablet landscape (1280 x 800), then phone. New small component: `PathStepCard` (§3).

## 1. Didactic purpose

A new learner crosses four screens in a row (Chat, Cosa sai, Lezioni, a lesson) before the first diagnostic question. Each hand-over is a place where working memory drops the thread (Sweller) and motivation leaks.

- **One next action, always visible where the learner is** (Hick, P1). The app does not ask people to find the next tab: it either shows a single native pointer in the place they are looking at, or, when the learner has just pressed a button whose result is the next step, it takes them there.
- **The reason travels with the pointer** (autonomy, Deci and Ryan): every pointer says what is happening and why it comes next, in one sentence.
- **Pre-training before first use** (Mayer): the method sheet is shown when the method becomes actionable, not when the learner happens to open a tab.
- **The cycle is stated, not implied** (advance organiser): after the first diagnostic the learner must know that the other branches are diagnosed later, one at a time. The same three-stage cycle (diagnosis, lessons, branch assessment) is worded identically in the method sheet, in the diagnostic intro, in the diagnostic summary and in the branch summary.
- **Never take control of an act in progress** (P9, no pressure): an automatic tab switch happens only as the direct result of a tap; everything else is a pointer the learner can ignore.
- **No cues** (unchanged, `next-step.md` §1): nothing here mentions rechecks or surprise checks.

## 2. Transitions

All data comes from existing endpoints: `GET /topics/{id}` (`state`, `tutoring_mode`), `GET /topics/{id}/skills` (`status`, `job_id`, `branches`), `GET /topics/{id}/next-step` (`kind`, `reason`), the job list. Events: `topic_updated`, `job_updated`, `mission_confirmed`.

| # | Transition (trigger) | Where the learner lands | What tells them the next action | Exact strings (Italian) | Must NOT happen when |
|---|---|---|---|---|---|
| T1 | **Mission saved** (`mission_confirmed`, Topic `researching`, socratic) | Stays in Chat (no automatic switch: `mission.md` §3.3 stands) | The confirmed `MissionCard` already shows the research line (`mission.md` §5); in socratic mode it gets **one more sentence** under it, so the learner knows what comes after the sources | Research line (existing): «Sto cercando le fonti per la tua mission.» New, socratic only: «Poi scompongo l'argomento in abilità: le confermi tu prima di cominciare.» | Standard mode (sentence absent). The sentence is not repeated in the chip, the tabs or a Toast |
| T2 | **Skill map generating** (Topic `ready`, `next-step` = `wait`/`skills_generating`, map `generating` with a running job or `job_id = null`) | Learner's current tab. **In Chat**: `PathStepCard` (§3), state *generating*. **In another tab** of the Topic: nothing new (Lezioni already shows the `wait` card, `next-step.md` §3 row 1; the map tab shows `skill-map.md` §3.2) | `PathStepCard`, *generating*: one title, one sentence, one text link to the map tab (where the real progress panel is) | Title «Sto scomponendo l'argomento in abilità» · body «Ho trovato le fonti. Preparo l'elenco di ciò che devi imparare, poi te lo mostro da confermare. Puoi lasciare l'app.» · link «Vedi la mappa» | Standard mode. A turn is in progress (§3.3). The learner has left the Topic (no pointer outside the Topic; on re-entry the Topic opens on Lezioni, which carries the card). No spinner when `job_id = null` after two reloads (state *stalled*, §3.2) |
| T3 | **Map proposed** (`job_updated` `skill_decomposition` `succeeded`, then `next-step` = `confirm_skills` / `skills_to_confirm`) | **No automatic switch.** Reading the proposal (branches, skills) is a deliberate task and the person may be typing to the Tutor. Pointer instead: in Chat, `PathStepCard` becomes *proposed*; in Lezioni, the `NextStepCard` row 2; in other tabs, a Toast | `PathStepCard` *proposed* with one primary button; Toast (only when the learner is in a tab of this Topic that shows neither the card nor the map) | Title «Conferma le abilità da imparare» · body «Ho scomposto l'argomento in abilità. Guardale e confermale prima di cominciare.» · primary «Guarda le abilità» (→ tab «Cosa sai» › Mappa, `skill-map.md` §3.3). Toast: «Le abilità sono pronte da confermare.» + action «Guarda le abilità» (6 s) | Learner on the map tab (the proposal is on screen) or on Lezioni (the card is there): no Toast. Learner in Chat and the card is in view: no Toast. Learner outside the Topic, in a lesson, a review or a summary: no Toast and no pointer. The map is regenerating after a mission change (`generating` with branches): no *proposed* pointer (confirm is absent, `skill-map.md` §3.2) |
| T4 | **Map confirmed** (tap on «Conferma le abilità», `POST skills/confirm` `200`) | **Automatic switch** to the tab **Lezioni** (§4), the one place where the next step is shown, with the method sheet over it the first time (§5) | The tab switch itself, then the `NextStepCard` of whatever step is current (usually the diagnostic: row 7), announced as «Nuovo passo: {titolo}» | Toast (only when the sheet does not open) «Abilità confermate.» (no action: the switch already happened). Under the confirm button before the tap: «Dopo la conferma ti porto al prossimo passo.» | The learner left the map tab or the Topic before the response arrived: no switch, Toast «Abilità confermate.» with action «Vai al prossimo passo» (as `skill-map.md` §3.3 had it). `409 conflict` with the map already `confirmed` (another device): no switch; Toast «Le abilità sono già confermate.» with action «Vai al prossimo passo». Never hard-code «diagnosi» in the post-confirm text: reviews due or a pending estimate can come first (`skills.md` §9 rules 2-3) |
| T5 | **Diagnostic finished** (Summary of `assessment-lessons.md` §6.2) | Summary screen, as today | Placement hero, then the **path block** (§6): the diagnosis was this branch's only; lessons follow; the other branches are diagnosed later, one at a time. Primary «Vai al prossimo passo» (→ Lezioni) | See §6.2 | Job failed (`assessment-lessons.md` §6.4): no path block (nothing partial is shown). Skills request failed: short variant (§6.2 variant D) |
| T6 | **Branch completed** (Summary of `assessment-lessons.md` §6.3, branch `passed`) | Summary screen, as today | Hero body states what comes next: the next branch **starts with its diagnosis** (or, if it was the last, the final assessment). Primary «Vai al prossimo passo» → Lezioni, where the card is the diagnostic of the next branch (`next-step.md` row 7) | See §6.3 | `failed` assessment: unchanged («Cosa succede ora»). Branch name unknown: «Il prossimo ramo comincia con la sua diagnosi.» |

Rules common to all rows:
- **At most one pointer per transition.** Each one has a key (`topicId`, transition, map `version` or the generating `job_id`; when there is no job, a per-generation counter); the Toast and the live-region announcement fire **once per key per device session**; the card is state-derived and may be redrawn any number of times.
- **No pointer is dismissible**: it disappears when its condition is no longer true (the step changed). It is also never a badge on a tab (`topic.md` F1).
- **TalkBack focus is never moved by a pointer** (`chat.md` §11). The only focus move is after the automatic switch of T4 (§4).
- **Composer focused or holding a draft**: a pointer never scrolls the list and never steals focus (§3.3); Toast only.
- **Background / left the Topic**: no in-app notice exists for it; the Topic opens on Lezioni (`topic.md` F1) and the card there is the pointer.

## 3. `PathStepCard` (the native pointer in the Chat tab)

### 3.1 What it is and why it is client-derived

MissionCard and LessonRequestCard are *parts* of a Tutor message (backend data). This pointer has no message behind it and the contracts do not provide one, so it is an **element of the chat list that is not a message**: derived on the device from the Topic, the map and `next-step`. It is the chat-side face of the `NextStepCard` rows 1 and 2, with the same data and the same vocabulary (`next-step.md` §3), so there is no second source of truth.

It exists only for `wait`/`skills_generating` and `confirm_skills`. Later steps (diagnostic and beyond) are reached by the automatic switch of T4 or by the Lezioni tab, never from a card in chat (the diagnostic needs `ViaChoice`, which lives in Lezioni).

### 3.2 Anatomy and states

`Surface emphasis` (fill `accentSoft`, no border) for *proposed*; `Surface static` (fill `surface`, border `line` 1 dp) for *generating* and *stalled*. Radius `md`, padding 16, full column width (600 dp expanded, `min(600, w − 2·margin)` compact), text always `ink` on `accentSoft` (13,92 / 8,60) and `ink`/`inkSoft` on `surface` (17,17 / 13,37 and 9,35 / 10,08). Eyebrow «Prossimo passo» (`ui.labelS` `ink`), title `ui.title3`, body `ui.body`.

```
 expanded (600 dp column)                              compact
┌────────────────────────────────────────────┐       ┌───────────────────────────┐
│ PROSSIMO PASSO                             │       │ PROSSIMO PASSO            │
│ Conferma le abilità da imparare            │       │ Conferma le abilità da    │
│ Ho scomposto l'argomento in abilità.       │       │ imparare                  │
│ Guardale e confermale prima di cominciare. │       │ Ho scomposto…             │
│ ┌──────────────────┐                       │       │ ┌───────────────────────┐ │
│ │ Guarda le abilità│  (primary, 48 dp)     │       │ │ Guarda le abilità     │ │
│ └──────────────────┘                       │       │ └───────────────────────┘ │
└────────────────────────────────────────────┘       └───────────────────────────┘
```

| State | When | Content | Action |
|---|---|---|---|
| **generating** | `next-step` `wait`/`skills_generating` and the job (via `job_id`) is `queued`/`running` | spinner 20 `accent` beside the title «Sto scomponendo l'argomento in abilità»; body «Ho trovato le fonti. Preparo l'elenco di ciò che devi imparare, poi te lo mostro da confermare. Puoi lasciare l'app.»; no phase list, no percent | text button «Vedi la mappa» (48 dp) → tab Cosa sai › Mappa |
| **proposed** | `confirm_skills` / `skills_to_confirm` | title «Conferma le abilità da imparare»; body «Ho scomposto l'argomento in abilità. Guardale e confermale prima di cominciare.» | primary «Guarda le abilità» (`arrow-right` 20) |
| **stalled** | `wait`/`skills_generating` with `job_id = null` after the two bounded reloads of `skill-map.md` §3.2 (no model key, no job started) | no spinner; icon `info` 20; title «La mappa non è ancora partita»; body «Non riesco a prepararla adesso. Controlla che la chiave del modello sia impostata e riprova.» | text button «Vedi la mappa» (it holds the `ErrorState` and `LlmKeyNotice`) |
| **failed** | the job read through `job_id` is `failed` | `StatusPanel danger` (`alert-circle`); title «Non sono riuscito a scomporre l'argomento»; body «Puoi riprovare dalla mappa.» | text button «Vedi la mappa» (retry lives there, `skill-map.md` §3.2) |

Transitions between states happen in place with `feedbackAppear` 200 ms (instant with «riduci animazioni»). Stacking: below the expanded width class (compact and medium) or at font scale &gt; 1.3 the button is full width under the text (as `LessonRequestCard`, `chat.md` §10b.4).

### 3.3 Insertion rule in the list

- **Position**: the **last item of the message list**, after the last message and before the composer. It is not inside any message, so: no avatar, no bubble, no «Copia» footer, no «Il Tutor ha risposto», not in a `SelectionContainer`, not counted in the unread/«Nuovi messaggi» logic.
- **When drawn**: socratic Topic, `state ≥ ready`, one of the states of §3.2, **and no turn in progress** (no streaming message, no pending send). While a turn runs the card is absent (it would sit under a growing message); on `message_completed` / `message_failed` it returns with `feedbackAppear`. If the learner keeps chatting, the card stays the last item, below the newest message.
- **Reload and pagination**: nothing is stored in the list. After a reload or loading older messages (which prepend) the card is re-derived and is still last; loading older messages never moves it.
- **Scrolling**: the card scrolls into view **only when it first appears** (whatever state it first appears in). Then, if the learner is at the bottom with the IME closed and the composer holds no draft, align its top edge to the top of the list if it fits, as `mission.md` §2.4; if the learner is scrolled up, the IME is open, or the composer holds a draft, **do not scroll and do not move focus**: the card is simply there when they reach the bottom, and the Toast of T3 covers the case in which it is out of view. **In-place state changes (generating → proposed) never scroll**, whatever the guards say: they are announced through the live region (§3.4). No «Nuovi messaggi» pill for it.
- **Composer**: stays active. Discussing the map with the Tutor in words is always possible.
- **A second device** shows the same card (derived state). A card never lingers after the learner confirmed elsewhere: the next `GET next-step` removes it.
- **Refetch**: `GET next-step` on `topic_updated` (to `ready`), `job_updated` of the decomposition kinds, `topic_updated` after a mission change, and on foreground. This refetch is done by the **Topic-level** view model, **whatever tab is open**: the contract starts the decomposition as a side effect of that `GET` (`skills.md` §10), so a learner who stays in Chat after the research must still trigger it.

### 3.4 Accessibility

Group with `paneTitle` «Prossimo passo»; title is a heading level 3; spinner and icons decorative; reading order title → body → button. Announcements through the persistent polite live region of `chat.md` §11 (one node, one per key): generating «Sto scomponendo l'argomento in abilità.» · proposed «Le abilità sono pronte da confermare. Il pulsante «Guarda le abilità» è disponibile.»; none on history load; none if the card is already in its final state when the screen opens. Button label = visible text (WCAG 2.5.3). Target 48 dp, focus ring 3 dp, Enter/Space activate. State is icon plus words, never colour alone.

## 4. After «Conferma le abilità»: automatic landing in Lezioni

The only automatic navigation of the flow, justified because the learner has just pressed the button whose whole meaning is «go on» (and `skill-map.md` §3.3 promised it).

1. `200` → map is `confirmed` (the panel is replaced by the working map, `skill-map.md` §3.4).
2. **If the learner is still on the map tab of this Topic**: switch to the tab **Lezioni** (phone and tablet; the tab bar and the context pane follow). The `NextStepCard` shows its skeleton (`next-step.md` §2) until the `GET` answers; it must not show the previous step.
3. If the method sheet has never opened for this Topic (§5), it opens **over** Lezioni after the switch, and the Toast is skipped. Otherwise the Toast «Abilità confermate.» (no action) shows for 4 s.
4. Closing the sheet (or, with no sheet, 300 ms after the card is drawn): TalkBack focus goes to the card title, with the polite announcement «Nuovo passo: {titolo}.» (`next-step.md` §8; not for `recheck`). Without TalkBack nothing else moves. Reduced motion: no crossfade between tabs.
5. If the next step is the diagnostic, the card is row 7 with `ViaChoice`: the first diagnostic question is **two taps away** (choose the way, then the first question), and nothing is left to search for.

## 5. Method sheet («Come funziona la modalità socratica»)

Shell, layout and accessibility: `topic-settings.md` §5 (unchanged). What changes here is **when** and **what**.

**When (once, only socratic mode).** App-local flag per Topic and user (set when the sheet opens, as today; not synchronised: a second device shows it once more, accepted, owner 2026-11-29). The trigger is an **event of the flow**, not a visit to a tab:

1. **T4**: right after «Conferma le abilità» (§4). This is the moment the method becomes actionable (the diagnosis is next) and the learner has just learnt the word «diagnosi» in the confirm panel.
2. After a successful `PATCH tutoring_mode = socratic` (unchanged, `topic-settings.md` §6).
3. **Fallback**: the first time a `NextStepCard` **other than** `wait`/`skills_generating` and `confirm_skills` is drawn on a Topic whose flag is unset (topics whose map was confirmed before this flow existed, or on another device, or default-socratic topics already past confirmation). This replaces the old trigger «the first card of any kind», which fired on the waiting card and then competed with it.

**Never opens** while the learner is inside a lesson, a review, a summary or the settings page, in standard mode, or when another sheet is open. If a trigger fires while the learner is not on Lezioni (or another sheet or the settings is open) it is **parked** (not dropped) and the sheet opens when Lezioni is next shown; this holds for all three triggers, not only 3. Two triggers at once open it once. Order when several things coincide: tab switch → sheet → (sheet closed) focus and «Nuovo passo» announcement; the Toast is skipped whenever the sheet opens.

**How to reopen** (unchanged places, all socratic only): the skill map («Come funziona il metodo», pane and end-of-column link, `skill-map.md` §6/§7), and the settings (`topic-settings.md` §3.1.5). Opened by a trigger it shows only the primary; opened by hand it shows «Chiudi».

**Text.** Still «Quattro idee, poi si comincia.»; item 1 is now the **path** (it absorbs the old «Diagnosi» item, so the sheet does not grow). Items 2-4 unchanged. Flatness for choosing the variant is derived from the map **and** from `step.branch_key == "main"` of the current next-step. The text of item 1 (the single copy, edit in `topic-settings.md` §5):

- Branched map (more than one branch, or map unknown): title **«Un ramo alla volta»**, icon `route`. Text: «L'argomento è diviso in rami. Ogni ramo ha lo stesso percorso: 1 Diagnosi, qualche domanda dalla più facile alla più difficile, per partire dal punto giusto (non serve a giudicarti). 2 Lezioni, finché le abilità del ramo arrivano all'obiettivo. 3 Verifica del ramo. Poi passi al ramo successivo e ricominci dalla sua diagnosi: gli altri rami li diagnostichi più avanti, non adesso. Alla fine, una verifica finale.» The three stages are a numbered list inside the item (not prose), one line each.
- Flat map (one branch with `branch_key = null`): title **«Il percorso»**. Text: «Prima una diagnosi, qualche domanda dalla più facile alla più difficile, per partire dal punto giusto (non serve a giudicarti). Poi le lezioni, finché le abilità arrivano all'obiettivo. Alla fine, una verifica finale.»

## 6. The per-branch cycle in the lessons

One wording of the cycle everywhere: **Diagnosi → Lezioni → Verifica del ramo → ramo successivo** (flat: Diagnosi → Lezioni → Verifica finale). Edits are written into `assessment-lessons.md` §3.1, §6.2, §6.3; this is the summary.

- **Diagnostic intro (§3.1, before answering)**: one added line, branched maps only: «Riguarda solo questo ramo: gli altri hanno la loro diagnosi più avanti.» (`ui.bodyS` `inkSoft`).
- **Diagnostic summary (§6.2)**: under «Le prossime lezioni partono da qui.», the **path block**, a three or four step strip (words plus icon, no progress bar, no percent) and one sentence, by variant:
  - A, branched, not the last branch: «Questa era la diagnosi del ramo «{nome}». Ora le lezioni di questo ramo, poi la sua verifica. Gli altri rami li diagnostichi quando ci arrivi, uno alla volta.»
  - B, last branch: «Questa era la diagnosi del ramo «{nome}». Ora le lezioni di questo ramo, poi la sua verifica e la verifica finale.»
  - C, flat: «Ora le lezioni, poi la verifica finale.»
  - D, skills request failed or branch unknown: «Ora le lezioni partono da qui. Il resto del percorso è sulla mappa.»
- **Branch summary, `passed` (§6.3)**: «Hai dimostrato tutte le abilità del ramo. Il prossimo ramo, «{nome}», comincia con la sua diagnosi.» (last branch: «…Resta la verifica finale.»).

**Next / last branch** follows the backend rule: next = the first branch by `position`, other than the current one, that has an active skill and is not `passed`; last = none remains. Variant and strip depend on it. Strip: items «Diagnosi» · «Lezioni» · «Verifica del ramo» (A: plus «Ramo successivo»; B, last branch: plus «Verifica finale»; C flat: «Verifica finale» instead of «Verifica del ramo»; **D, branch unknown: only the three items, no later branch named**; branch `passed` with the next branch unknown: body «Il prossimo ramo comincia con la sua diagnosi.» alone, no name). States by icon and words: done `check` + «fatta» (Diagnosi), now `circle-dot` + «ora» (Lezioni), later `circle` + «dopo». `ui.bodyS`; colours `ink` done/now, `inkSoft` later (`inkSoft`/`surface` 9,35 / 10,08). Layout: a `FlowRow`; horizontal items with `chevron-right` from 480 dp inner width, a vertical list below it. Under large fonts the row wraps instead of switching layout: **no font-scale cutoff** (supersedes the old «font ≤ 1.3» rule; also in `assessment-lessons.md` §6.2). TalkBack: «Diagnosi, fatta. Lezioni, ora. Verifica del ramo, dopo. Ramo successivo, dopo.»

This does not contradict `next-step.md` §9 («a list of upcoming steps», «a counter of remaining steps»): the strip describes the **method**, not a schedule of lessons or checks, and it never shows quantity. §9 is amended to say so.

## 7. Prediction block (summary; spec in `components/prediction.md`)

The block was read as a quiz for the next branch. Fix in app-fixed strings and style, no prompt change: label «Prima di spiegarti» (which echoed the diagnostic card, a real test) becomes «Un'idea tua, prima della lezione»; a pill «Non è un test» next to it; the fixed line says it is not graded and does not change levels; the card gets a dashed border and the icon `notebook-pen` (not a question mark), and its prompt uses `reading.body` rather than the practice question style. The lock line no longer reads like a gate on a quiz.

## 8. Constants

`PathStepCard` padding = `spacing.md` (16 dp) · `PATH_STEP_STACK_FONT_SCALE = 1.3f` (the card also stacks below the expanded width class; there is no 840 dp constant) · method-sheet flag key `method_intro_seen:{userId-scope}:{topicId}` (DataStore, per user and Topic) · toasts use the shared `TeachToast` durations (4 s, 6 s with an action) · `NEW_STEP_FOCUS_DELAY_MS = 300`.

## 9. Notes for android-dev

- `NextStepViewModel` (Topic-scoped, not the Lezioni tab, not `TopicViewModel`) owns the next-step refetch and the pointer state; the Chat tab and the map only read it. Refetch on `topic_updated` / `job_updated` whatever the tab, otherwise the decomposition is never queued while the learner stays in Chat.
- `PathStepCard`: last item of the chat `LazyColumn`, drawn from a `PathStep?` state (null outside §3.3 conditions). Do not add it to the message list model.
- T4: after `POST skills/confirm` 200, switch with `selectTab` (not `TopicTabInbox`) to Lezioni only if the map tab is still the selected tab of the same Topic; then open the method sheet if the flag is unset. Reuse the existing `skillmap_toast_next_step` for the «learner left» and 409 cases.
- Toast dedupe key: the generating `job_id`, or a per-generation counter when there is none.
- Method sheet triggers: replace «first time the card appears» by the three triggers of §5; fallback trigger 3 counts only cards other than `wait`/`skills_generating` and `confirm_skills`.
- Strings changed (old → new), tests that assert the old ones must be updated:
  - `skillmap_proposal_after` «Dopo la conferma parte la diagnosi del primo ramo.» → «Dopo la conferma ti porto al prossimo passo.» (`skillmap_proposal_after_flat` the same; `SkillProposalUiTest` lines 61 and 154).
  - `sdui_prediction_label` «Prima di spiegarti» → «Un'idea tua, prima della lezione»; `sdui_prediction_hint` «Dì cosa ti aspetti, anche a intuito. Dopo ne parliamo.» → «Dì cosa ti aspetti, anche a intuito. Non è valutata e non cambia i tuoi livelli: serve a te, per confrontare dopo.» (`PredictionBlockTest` lines 94, 96); new `sdui_prediction_not_a_test` «Non è un test».
  - `lesson_locked_prediction` «Scrivi la tua previsione, o scegli «Non ne ho idea», per continuare.» → «Per continuare scrivi cosa ti aspetti, anche a intuito, o scegli «Non ne ho idea». Nessuna risposta è sbagliata.» (`PredictionUiTest` lines 75, 80).
  - `method_intro_item_1_*` per §5 (two variants); method sheet trigger code.
  - `assessment_placement_next` «Le prossime lezioni partono da qui.» **stays**; the path block is added under it (new strings per §6).
- Icons `route` and `notebook-pen` are now in the icon set: no fallback needed.

## 10. Open (for the tech lead / owner)

1. **Tutor message at mission confirmation** (proposal, not required): a short backend-written Tutor message after `mission_confirmed` («Cerco le fonti, poi preparo le abilità da confermare») would put the pointer in the conversation itself. It needs `mission.md` contract (today: no new message) and prompt work. The native pointer covers the need without it; decide only if the owner wants the Tutor's voice there.
2. **Wording «diagnosi» after confirm** can be false for an existing topic whose `next-step` is `reviews` or `estimates_to_confirm` (`skills.md` §9). The new confirm text avoids the word; the map panel for existing topics might want its own sentence.
3. **Pinned pointer instead of last list item**: if testing shows the pointer disappearing during chat turns is confusing, pin it above the composer (costs 72-96 dp of height on a phone with the IME open).
4. **Tab dot or badge** for «abilità pronte» was rejected (`topic.md` F1, no badges). Reopen only if the Toast of T3 proves too easy to miss.
5. **Method sheet link from the diagnostic summary** («Come funziona il metodo»), to re-read the cycle at the moment it matters: not added to keep the summary at one primary and three secondary actions; decide after the next tablet test.
6. **Flag not synchronised across devices**: a second device opens the sheet once more (accepted in 2026-11-29; a server flag would need a contract change).
7. **Prediction gating** (soft-lock of the section) is an owner decision of 2026-11-29 and is untouched; if the tablet test still shows the block read as a quiz after the wording change, the next lever is to make it optional (a contract field `required` on `prediction`), not more wording.
