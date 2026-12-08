# Skill map («Mappa delle abilità»)

> Contract: `docs/contracts/skills.md` (§3 SkillMap, §4 SkillBranch, §5 Skill, §8 completion, §10 endpoints), `folders-topics.md` §1 (mode, target, completion). Decision record: `docs/adr/0022-socratic-tutoring-mode.md` (point 10). Components: `../base-components.md`. Reference: tablet landscape (1280 x 800 dp, ADR 0003), then medium and compact. UI copy is Italian (`../design-system.md` §10-11: «argomento», «lezione», «Tutor»; never «skill», «job», «branch» in the UI: «abilità», «ramo»).
> **No new colour token.** New small components, built from existing tokens: `LevelMeter`, `BranchHeader`, `SkillRow` (§4). Companion docs: `next-step.md` (the guided flow, where the next step is started), `topic-settings.md` (mode, target level, method intro).

## 1. Didactic purpose

The map answers one question: **«che cosa so fare, e quanto manca?»**. It is the only place where the app measures something numerically, so it has to measure **demonstrated ability**, never activity.

1. **Calibrated self-knowledge** (metacognition; Bandura, self-efficacy). A level is a concrete sentence («Sai farlo con aiuto»), not a grade. The percent is relative to the person's own target, so it reads as «distance to the goal I chose».
2. **Transparency of the path** (autonomy, Deci and Ryan). In socratic mode the path is imposed; the map shows *why this order*: branches are numbered in path order, the current one is open, the weakest skill is flagged. Imposed but explained.
3. **Segmenting** (Mayer; Sweller). With 2-5 branches of 3-8 skills (up to 40 rows), only the branch you are working on is open; the others are one line each.
4. **Error is information** (P6). A demotion is shown as «Un tempo eri al livello 4», a recoverable state, never as a loss in red.
5. **Retrieval stays honest.** The map **never reveals which skill will be asked next** in a surprise check or recheck (`recheck_due_at` and `last_checked_at` are not drawn): a cue would turn spontaneous recall (what the evidence rules reward) into prepared recall. This is the no-unintended-cues rule applied outside quizzes.

### 1.1 P9 revised (ADR 0022 point 10)

Design principle P9 («no scores, percentages, levels») is **replaced for this screen only** by:

> **P9 (revised).** No gamification: no streaks, points, badges, leaderboards, celebrations, time pressure. The *only* numbers in the app are the levels 0-5 and the percent of the **skill map**, because they measure what was *demonstrated* against the person's own target. They never measure activity (lessons read, time spent, messages sent). A percent of «lessons done», a topic-level progress bar fed by activity, or a counter-as-goal remain forbidden (`topic.md` F9, `progress.md` §1).
>
> **Form of the exception.** A **bar** is drawn only on a branch header (`average_percent`) and as a skill's `LevelMeter`. The percent of the whole topic is **text only**, never a bar (a bar at topic level is a goal-gradient meter to fill).

Where the numbers may appear: this screen; the pointer to it in `next-step.md`; and the texts that explain them: the settings and the method intro (`topic-settings.md`: levels, target, «Cosa cambia»). Nowhere else (not in lesson rows, tabs, Home).

## 2. Where it lives

Not a new tab (`topic.md` F1 rejected a sixth tab: cognitive load of too many peer choices, no room at 360 dp / font 200%). The map is the **third voice of the «Cosa sai» tab**: «Mappa · Registro · Glossario». It fits the tab's own question («che cosa ho dimostrato?»): the map says *how well*, the register says *what exactly*, the glossary *with which words*.

- `SegmentedSwitch` (`progress.md` §2) gets a third segment, **«Mappa»**, placed **first**. Width: full column (max 480 dp; the two-voice max of 360 dp does not fit three labels). **Stacking rule (one rule, also for `ViaChoice`)**: the segments stack vertically (3 rows of 48 dp, same selected style, radio semantics unchanged) when the font scale is > 1.3 **or** the container is narrower than 400 dp (`StackBelowWidth`, `StackAboveFontScale`).
- **Initial voice**: «Registro» in both modes (as today): «Cosa sai» is a voluntary consolidation tab, and opening it on a number first would turn it into a score check; what was demonstrated (words) comes first, the map is one tap away. Then the last voice chosen in the session. The tab is opened on «Mappa» only from the pointers of `next-step.md` («Vedi la mappa delle abilità», «Guarda le abilità», «Vedi la mappa»).
- Content shown only for a Topic with `state = ready` (§3.1). Data: `GET /topics/{id}/skills`, reloaded on opening the tab, on return to foreground, on `job_updated` of the decomposition job and after any evidence-producing session ends. The `GET` has a side effect on a `ready` Topic without decomposition (starts `skill_backfill` once): opening the tab on such a Topic is allowed to trigger it, and the screen is the «generating» state (§3.2).
- Column `min(600, w - 2 x margin)`; **expanded >= 1100 dp: context pane 280 dp** to the right (gap 32), same grid as the other tabs (`topic.md` F2). The pane holds what is needed to *read* the map (levels legend, mode and target, link to the method intro). Below 1100 dp the legend moves to a `BottomSheet` (it is not shown anywhere else, unlike the Lezioni pane) and mode/target become the header row (§5.1).

## 3. States of the screen

Every state maps to a field of `SkillMap`.

### 3.1 Not available yet (Topic `state` ≠ `ready`)

`Surface static`, title `ui.title3`, body `ui.body` `inkSoft`, no button (the right tab is already in the chip): **«La mappa nasce dopo la ricerca»** / «Quando ho trovato le fonti scompongo l'argomento in abilità: le vedrai qui, e potrai confermarle prima di cominciare.»

### 3.2 `status = generating`

Three situations, told apart by `version` and `job_id`; the app never shows a «failed» map state (the contract has none: the failure lives in the job, `jobs.md` §3-4).

| Situation | Detection | Screen |
|---|---|---|
| **First decomposition** (or backfill) running | `generating`, `version = null`, `branches = []`, job `queued`/`running` | `StatusPanel progress`: «Sto scomponendo l'argomento in abilità…» + one line «Di solito ci vogliono pochi minuti. Puoi lasciare l'app.» Skeleton below: 2 branch headers of 72 dp (bars `surfaceSunken`, no shimmer). No button. `liveRegion Polite` on the transition to proposed. |
| **Job failed** | `generating` and the job read through `job_id` is `failed` | `StatusPanel danger` (`alert-circle`), same title/body table and «Riprova» (`POST /topics/{id}/jobs/{job_id}/retry`, `rotate-ccw`, 48 dp, loading «Riprovo…») as `topic.md` F3.D, with the title «Non sono riuscito a scomporre l'argomento». `Disclosure` «Dettagli» for `error.message`. LLM key / credit errors use the panels of `../llm-key.md` as everywhere. |
| **`job_id = null`** | `generating`, no job yet (existing topic, backfill about to start) | Same as the first situation: the `GET` has just started it; reload after 3 s. If after two reloads `job_id` is still `null`: `ErrorState` «Non riesco a preparare la mappa.» + «Riprova». |
| **Regenerating after a mission change** | `generating`, `version = null`, `branches` **not empty** (last saved map) | The last saved map is drawn normally (§3.3-3.4) **under a banner** `StatusPanel progress` in the column header: «Sto aggiornando le abilità dopo il cambio di mission.» The confirm button, if the map was `proposed`, is **absent** (the contract answers 409) and the banner says why. Levels and rows stay readable. |

### 3.3 `status = proposed`: decomposition to confirm

**In socratic mode** (the person has to confirm before the diagnosis; `skills.md` §1):

```
 ┌──────────────────────────────────────────────┐
 │ (i) Proposta di abilità                      │  StatusPanel info
 │ Ho scomposto l'argomento in 3 rami e 14      │  (counts come from branches[].skills.length)
 │ abilità. Diagnosi e lezioni seguono questo   │
 │ elenco, ramo per ramo, nell'ordine proposto. │
 │ Le abilità cambiano solo se cambi la mission.│
 │ [ Conferma le abilità ]  Voglio cambiare qlc.│  primary 48 dp + text button
 └──────────────────────────────────────────────┘
 ▾ 1  Fondamenti del linguaggio  5 abilità       BranchHeader: name + count; open (first)
     Ownership e borrowing                       skills with name + description in full
     …
 ▸ 2  Tipi e tratti               4 abilità       closed (opening one closes the other)
```

- **Primary «Conferma le abilità»** (`POST /topics/{id}/skills/confirm` with `{"version": n}`), the one primary of the screen. Under the panel's text, `ui.bodyS` `inkSoft`: «Dopo la conferma ti porto al prossimo passo.» (contiguous with the button, P4; the word «diagnosi» is not used because reviews or a pending estimate can come first, `skills.md` §9).
- **Text button «Voglio cambiare qualcosa»** → tab Chat. The contract has **no edit and no reject endpoint**: skills change only through a mission change proposed by the Tutor (`propose_mission_change`). The button's job is only to say where that conversation happens; it does not prefill text.
- **Body of the screen**: reviewing the proposal means seeing its **shape first**: every branch is one header with the **name and the count** («5 abilità»; no %, no status), and **one branch is open at a time** (accordion: opening one closes the previous; the first starts open; Sweller, same as §5.3). The open branch shows its skills with `name` and `description` in full (it is the content to evaluate), **no level meter** unless some skill has `level > 0` or `estimated` (an all-zero meter on a new topic is noise; for existing topics the estimate is shown, see §4.3).
- `409 conflict` on confirm (the map changed or another device confirmed): silent reload plus Toast «La proposta è cambiata: ecco l'elenco aggiornato.»; if the reloaded map is already `confirmed`, the Toast is «Le abilità sono già confermate.»
- Success: the map becomes `confirmed` and, if the person is still on this tab, the app **switches to the tab Lezioni** by itself, with the method sheet over it the first time and otherwise the Toast «Abilità confermate.» (no action). If the person has already left the tab, or on `409` with the map already confirmed, no switch: Toast «Abilità confermate.» / «Le abilità sono già confermate.» with action «Vai al prossimo passo». Full flow: `socratic-flow.md` §4.
- While the request runs: button `loading` «Confermo…»; the text button stays active.

**In standard mode** the map stays `proposed` (it only records evidence). **No confirm button.** The panel (variant `neutral`, icon `info`) says: «Elenco non confermato» / «Qui serve solo a tenere traccia di ciò che dimostri. Lo confermi se attivi la modalità socratica.» + text button «Impostazioni dell'argomento» (opens `topic-settings.md`). Levels are drawn normally (§4).

### 3.4 `status = confirmed`

The working state. Elements, top to bottom: header (§5.1) · completion banner if any (§3.6) · summary (§5.2) · branches (§5.3) · final assessment block (§6). Flat maps show no branch header (§5.3).

### 3.5 All skills at target

Not a field of the contract: derived from `below_target = false` for every `active` skill. Effects (display only):
- the summary line says **«Tutte le abilità sono al livello 4.»** (target in the sentence) with icon `check-circle` `correct` (never a trophy, no animation);
- the final-assessment block (§6) **stays last** (visual order = TalkBack order = §9) and is `Surface emphasis` when `available` (signalling by fill, not by position);
- branch headers keep their `status`; the weakest-skill hint disappears (nothing is weak).

### 3.6 `completion` (from `folders-topics.md`)

| `completion` | Banner under the header |
|---|---|
| `in_progress` | none |
| `completed` | `StatusPanel tip`-like calm panel, icon `check-circle`, title «Argomento completato», body «Hai dimostrato tutte le abilità. I ripassi le terranno allenate.» In socratic, add «Hai superato la verifica finale.» only when `final_assessment.status = passed` |
| `needs_recheck` | `StatusPanel info` (never `danger`/`warning`: it is not a fault), icon `info`, title «Da riverificare», body «Alcune abilità sono scese sotto l'obiettivo. Quando le hai riportate su, una nuova verifica finale conferma l'argomento.» In standard, the same body ends with «…oppure riporti tutte le abilità all'obiettivo.» (`skills.md` §8) |

### 3.7 Loading, errors, empty

- **Loading** (first fetch): the summary and 3 branch-header skeletons (72 dp, bars `surfaceSunken`, no shimmer, `stateDescription` «Caricamento»); after 8 s «Sto ancora caricando…».
- **First load fails**: `ErrorState` «Non riesco a caricare la mappa.» + «Riprova». A failed refresh with data on screen: banner `StatusPanel danger` with «Riprova», the map stays.
- **A `confirmed` map with no `active` skill** cannot be returned (§3 of the contract: a branch without `active` skills is not returned; a Topic with none never completes): the app treats an empty `branches` with `status ≠ generating` as `ErrorState` (the HTTP answer for a confirmed map with no active skill comes with the next-step endpoint: Open 5).

## 4. Anatomy

### 4.1 `LevelMeter`

A segmented bar: **one segment per level up to the target** (`target_level` = 4 or 5 segments), so «full» always means «at my target».

| Property | Value |
|---|---|
| Segment | height 8 dp, min width 16 dp, flexible width (bar max 240 dp), gap 2 dp, radius `sm` (6, clamped to 4) |
| Filled | fill `accent` (7,64 / 10,09 on `surface`) |
| Empty | fill `surface`, border 1 dp `border` (4,08 / 5,16 on `surface`; >= 3:1 as a non-text graphic) |
| Filled count | `min(level, target_level)` |
| Level above target (target dropped from 5 to 4, level 5 kept) | all filled; the text says «Livello 5» (§4.2) |

Never colour alone: the same value is always written next to the bar (§4.2). Never animated except the 300 ms `progress` width/fill change when a level changes while the screen is open (instant with «Riduci animazioni»). `semantics`: `progressBarRangeInfo(current = min(level, target), range = 0..target, steps = target - 1)` and the row's description (§4.2).

### 4.2 `SkillRow` (an `active` Skill)

```
┌────────────────────────────────────────────────────┐
│ Ownership e borrowing                           ›  │ name ui.bodyL ink (max 2 lines at 1x, then free)
│ [■■■□]  Livello 3 · Sai farlo con aiuto            │ LevelMeter + ui.bodyS inkSoft
│ ◌ Livello stimato: lo confermiamo con la diagnosi  │ only if estimated          (icon help-circle 16)
│ ⟲ Un tempo eri al livello 4                        │ only if peak_level > level (icon history 16)
├────────────────────────────────────────────────────┤  separator line, inset 16
```

| Element | Rule |
|---|---|
| Name | `ui.bodyL` `ink` (17,17 / 13,37 on `surface`) |
| Level text | `ui.bodyS` `inkSoft` (9,35 / 10,08): «Livello {n} · {level name}». Names: 0 «Non lo conosci», 1 «Ne hai sentito parlare», 2 «Riesci a seguirlo», 3 «Sai farlo con aiuto», 4 «Sai farlo da solo», 5 «Sai insegnarlo» (ADR 0022 point 3) |
| At target (`below_target = false`) | the text ends with « · all'obiettivo» and the row gets a trailing-of-text icon `check` 16 `correct` (6,52 / 10,07 on `surface`): icon + words, not colour |
| **Not yet placed** (level 0, `estimated = false`, and the branch `status` is `not_started` or `diagnosing`) | no level words; the text is «Da valutare con la diagnosi» and the meter is empty. A 0 before the diagnosis would be a verdict that nobody has measured |
| `estimated = true` | extra line, icon `help-circle` 16, `ui.bodyS` `inkSoft`: «Livello stimato: lo confermiamo con la diagnosi.» The level text is prefixed «Circa » («Circa livello 2 · Riesci a seguirlo») |
| `peak_level > level` | extra line, icon `history` 16, `ui.bodyS` `inkMuted` (6,52 / 6,96): «Un tempo eri al livello {peak_level}.» Neutral, no red, no «sei sceso» |
| Not drawn | `recheck_due_at`, `last_checked_at`, `level_changed_at`, `percent` of the skill (the percent is in the sheet, §4.4) |
| Size | min height 72 dp (`SkillRowMinHeight`), padding 16 x 8 dp, grows with text |
| Target | the whole row is **one** target (`Role.Button`), opens the skill sheet (§4.4); `onClickLabel` «Dettagli» |
| `contentDescription` | «Ownership e borrowing. Livello 3 di 4: sai farlo con aiuto. Un tempo eri al livello 4.» (adds «All'obiettivo.» / «Livello stimato.» as applicable) |

### 4.3 Estimate on existing topics

Topics that were `ready` before skills show `estimated` levels (capped at 3, `skills.md` §7.5), also while `proposed`. The first time the map opens with at least one `estimated` skill, the summary adds a line (`ui.body` `inkSoft`): «I livelli con «circa» sono una stima dalle tue lezioni passate. Una breve diagnosi li conferma.» No separate dialog.

### 4.4 Skill sheet (`BottomSheet`, expanded: centred `dialogWidthWide` 480 dp)

Opened from a `SkillRow`. Title `ui.title3` = `name`; body `ui.bodyL` `ink` = `description` (1-300 chars, in full); below, `ui.body` `inkSoft`: «Livello 3 · Sai farlo con aiuto», «60% dell'obiettivo» (`percent`), the estimate/peak lines as in the row, the sentence of the legend «Il livello scende di uno dopo una verifica a memoria sbagliata, al massimo una volta al giorno; due prove in giorni diversi lo riportano su.» (`ui.bodyS` `inkSoft` on `surface` 9,35 / 10,08), and the closing button «Chiudi» (secondary, 48 dp). Nothing else: no history, no dates, no evidence (the contract exposes none, and the dates would cue surprise checks).

### 4.5 Retired skills

If a branch lists `retired` skills (after the active ones): one `Disclosure` row (collapsed) «Abilità non più nel percorso ({k})», `ui.bodyS` `inkSoft`. Expanded: the rows, name in `inkSoft`, the level text, a line «Tolta con un cambio di mission. Il livello resta registrato.» No meter, not tappable beyond the sheet. They do not count in any percent (the contract's `average_percent` counts `active` only).

## 5. Layout

### 5.1 Header, mode and target

```
 «Cosa sai»  ·  [ Mappa | Registro | Glossario ]
 ┌────────────────────────────────────────────────────────────┐
 │ Modalità socratica · Obiettivo: livello 4      [ Cambia ]  │  ui.body ink + text button (48 dp)
 └────────────────────────────────────────────────────────────┘
```

`Surface sunken` row, padding 12 x 16. Text from `tutoring_mode` and `target_level` (`SkillMap` copies them): «Modalità socratica · Obiettivo: livello 4» / «Modalità standard · Obiettivo: livello 4». «Cambia» opens `topic-settings.md`. On expanded >= 1100 this block lives in the **context pane** instead (with the legend, §5.4), so the column starts directly with the summary.

### 5.2 Summary

- **flat and tree alike**: one block, **text only, no bar** (§1.1): label «Le tue abilità» `ui.label`, the topic's `SkillMap.average_percent` as text «62%» `ui.title3`, `ui.bodyS` `inkSoft` below: «Percentuale del tuo obiettivo (livello 4).» `semantics`: text «62 per cento dell'obiettivo» (no progress role).
- No counter of branches or skills to chase, no «ora lavori su» line: the numbers are the percent and, per branch, the header. The percent comes from the backend (average of the `percent` of all `active` skills, like the branch one); the device never computes it.
- In both: when any skill is `estimated`, the line of §4.3.

### 5.3 Branches

`structure = flat`: no `BranchHeader`; the `SkillRow`s of `main` sit directly in one `Surface static`, in `position` order. (The `name` of the single branch is the Topic title and is not shown.)

`structure = tree`: each branch is one `Surface static` with a `BranchHeader` and, when open, its rows.

```
 ┌──────────────────────────────────────────────────┐
 │ (1)  Fondamenti del linguaggio              ⌄    │ BranchHeader, min 72 dp, one target
 │      ◐ In studio                          62%    │ status icon+word · average_percent
 │      ▰▰▰▰▰▰▱▱▱▱                                  │ ProgressBar 4 dp
 │      Da rinforzare: Lifetimes                    │ ui.bodyS, icon target 16
 ├──────────────────────────────────────────────────┤
 │ Ownership e borrowing                         ›  │ SkillRow (open branch)
 │ [■■■■]  Livello 4 · Sai farlo da solo ✓          │
 │ Borrowing e riferimenti                       ›  │
 │ [■■□□]  Livello 2 · Riesci a seguirlo            │
 └──────────────────────────────────────────────────┘
 ┌──────────────────────────────────────────────────┐
 │ (2)  Tipi e tratti                          ⌄    │ closed: header only
 │      ○ Da iniziare                          0%   │
 └──────────────────────────────────────────────────┘
```

| Part | Rule |
|---|---|
| Number | circle 32 dp `surfaceSunken`, `ui.label` `ink`: the `position` + 1, i.e. the order of the path |
| Name | `ui.title3` `ink`, up to 2 lines at 1x, free after |
| `status` | icon 16 + word `ui.bodyS` `inkSoft`: `not_started` `circle` «Da iniziare» · `diagnosing` `search` «Diagnosi in corso» · `learning` `circle-dot` `accent` «In studio» · `assessment_ready` `clipboard-check` «Verifica pronta» · `passed` `check-circle` `correct` «Superato». Unknown value: as `not_started` |
| `average_percent` | `ui.label` `ink` right-aligned («62%») + `ProgressBar` 4 dp full header width under the status. Always both number and bar |
| `weakest_skill_key` | line «Da rinforzare: {skill name}» `ui.bodyS` `inkSoft`, icon `target` 16, **only if** that skill has `below_target = true` (branch `passed` or all at target: nothing). Tapping the header is not needed to read it: the signal sits on the closed header (signalling, Mayer) |
| Open/closed | whole header = one target, `Role.Button`, `expanded` state, trailing `chevron-down`/`chevron-up` 24 `inkSoft`. `onClickLabel` «Apri il ramo» / «Chiudi il ramo». Several branches may be open |
| Initial open set | **proposed** (§3.3): the first branch, one open at a time. **socratic**: the branch of the next step (`GET next-step` `branch_key`, else the first branch not `passed`). **standard**: the first branch with a skill `below_target`. Never all branches open when there are more than 2 (Sweller). A user's toggles are kept for the session |
| Gap | 16 dp between branch cards, 24 dp between blocks |

**Sequence signal in standard mode.** The numbers stay (they are the proposed order), but the sentence in the pane/header is «Ordine proposto, puoi seguirlo o no.» instead of «Ordine del percorso.»

### 5.4 Pane (>= 1100 dp) and legend

```
 expanded (1280 x 800)                                    compact (360)
 ┌────────── 600 ──────────┐ 32 ┌──── 280 ────┐          ┌─────────────────────────┐
 │ [Mappa|Registro|Glossa.]│    │ Modalità     │          │ [Mappa|Registro|Gloss.] │
 │ Le tue abilità     62%  │    │ Socratica    │          │ ┌ Socratica · Obiett. 4 ┐│
 │ (text only, no bar)      │    │ Obiettivo: 4 │          │ │            [Cambia]   ││
 │ ┌ (1) Fondamenti  ⌄ ──┐ │    │ [Cambia]     │          │ Le tue abilità     62%  │
 │ │ rows…               │ │    │              │          │ ┌ (1) Fondamenti    ⌄ ┐ │
 │ └─────────────────────┘ │    │ Livelli      │          │ │ rows…               │ │
 │ ┌ (2) Tipi e tratti ⌄ ┐ │    │ 0 Non lo…    │          │ └─────────────────────┘ │
 │ └─────────────────────┘ │    │ 1 Ne hai…    │          │ ┌ Verifica finale ────┐ │
 │ ┌ Verifica finale ────┐ │    │ …            │          │ Come funziona il metodo │
 │ └─────────────────────┘ │    │ Come funziona│          │ Cosa significano i liv. │
 └─────────────────────────┘    │ il metodo    │          └─────────────────────────┘
                                └──────────────┘
```

Pane blocks, no frame (like `ContextPane`), titles `ui.label`:
1. **Modalità e obiettivo**: «Socratica» / «Standard», «Obiettivo: livello 4», text button «Cambia».
2. **Livelli**: six lines «0 Non lo conosci … 5 Sai insegnarlo» (`ui.bodyS` `inkSoft`); the level equal to the target gets «obiettivo» after it. Levels above the target are written in `inkMuted`. Then one neutral sentence (same style), also at the end of the legend `BottomSheet`: **«Il livello scende di uno dopo una verifica a memoria sbagliata, al massimo una volta al giorno; due prove in giorni diversi lo riportano su.»** (`skills.md` §7.1, §7.3: a demotion must not be a surprise).
3. **Come funziona il metodo**: text button, re-opens the method intro (`topic-settings.md` §5). Shown **only in socratic mode** (in standard the method is not in force; the entry is in the settings).

Below 1100 dp: the header row of §5.1, plus two text buttons at the **end** of the column, after the final-assessment block: «Cosa significano i livelli» (opens a `BottomSheet` with the legend) and «Come funziona il metodo» (socratic only). Reading order on any size: header → summary → branches → final assessment → help links.

## 6. Final assessment block («Verifica finale»)

At the end of the column, always present when the map is `confirmed` (it is the culmination of the topic; `final_assessment.status` is always defined). `Surface` variant by state; title `ui.title3` «Verifica finale»; status always **icon + words**.

| `final_assessment.status` | Surface, icon | Text | Action |
|---|---|---|---|
| `locked` | `static`, `lock` | «Si sblocca quando tutte le abilità sono al livello {target}.» (socratic with `structure = tree`: adds «Prima superi la verifica di ogni ramo.»). Standard adds «Facoltativa: l'argomento si completa anche senza, quando tutte le abilità sono all'obiettivo.» | none (not a disabled button: the reason is the text) |
| `available` | `emphasis`, `clipboard-check` | «Tutte le abilità sono all'obiettivo. Una domanda per ramo sull'abilità più debole, più un problema che le mette insieme.» (flat: «Una domanda per abilità, più un problema che le mette insieme.»). Standard adds «Facoltativa.» | **Socratic**: informational, one text button «Vai al prossimo passo» (→ tab Lezioni; the assessment starts only from there, `next-step.md`, because starting out of path answers `409 not_next_step`). **Standard**: the `ViaChoice` of `next-step.md` §4, inline (the map is the only place to start it) → `POST next-step/start` `{kind: "final_assessment", via}`; `409 assessment_locked` → reload + Toast «La verifica non è ancora sbloccata.» |
| `cooldown` | `static`, `clock` | «Potrai ripeterla {available_at}.» (absolute time, §6.1) «Si ripete quando le abilità sono tornate all'obiettivo. Nel frattempo le lezioni si concentrano su quelle da rinforzare.» | none |
| `passed` | `static`, `check-circle` `correct` | «Superata.» + «Se due o più abilità scendessero sotto l'obiettivo, l'argomento tornerebbe «da riverificare».» (`skills.md` §8). No date, no score, no animation | none |

*What the final assessment contains* (`skills.md` §7.8): one question per branch on its weakest skill **and** an integrated problem graded with a points rubric (partial = not passed; it changes no level). The branch assessment of `next-step.md` §3 row 9 is a different step: one open question per skill of that branch. Each text lives in its own place; do not mix them.

*Cooldown caveat*: the **branch** assessments have no cooldown value in the map (`SkillBranch.status` has no such value). A branch cooldown surfaces only in the next step (`wait` / `assessment_cooldown`, `next-step.md` §3); the branch header then keeps its `assessment_ready` («Verifica pronta») status.

### 6.1 Formatting `available_at`

Absolute, local time zone, 24 h: «oggi alle 18:30», «domani alle 09:00», otherwise «il 3 dicembre alle 09:00». Never a countdown, never «tra 5 ore 12 minuti» (anxiety, `topic.md` F9). If `available_at` is already past when the screen is open, the app reloads (the state may have become `available`).

## 7. Standard versus socratic: what differs on the map

| Aspect | Socratic | Standard |
|---|---|---|
| Map visible | yes | yes |
| `proposed` decomposition | confirm button + explanation (§3.3) | no button, «Elenco non confermato» note |
| Branch numbers | «Ordine del percorso.» | «Ordine proposto.» |
| Open branch | that of the next step | first with a skill below target |
| Final assessment | informational; starts from the next step | optional, starts from the map |
| Method help link | yes | no (in settings) |
| Levels and percent | identical, same rules | identical (evidence is recorded silently, so switching loses nothing) |

## 8. Interactions

- Branch header: toggle (`motion`: height 200 ms `out`, instant with «Riduci animazioni»; scroll position is kept; focus stays on the header).
- Skill row: opens the sheet; Back closes it, focus returns to the row.
- `SegmentedSwitch`, header buttons, help links as described. No pull-to-refresh required.
- A level that changes while the screen is open (the person came back from a session): the meter animates 300 ms and a `liveRegion Polite` says the **direction** too: «Ownership e borrowing: sale a livello 4.» / «Ownership e borrowing: scende a livello 3.»; **no Toast, no celebration**. The text of the row is the whole message.
- Physical keyboard: Tab through summary → branch headers → rows; Enter/Space toggles or opens; ← → move among the segments.

## 9. Accessibility

- **Contrast** (computed with a script from `design-system.md` §2.2, light / dark): `ink`/`surface` 17,17 / 13,37; `inkSoft`/`surface` 9,35 / 10,08; `inkMuted`/`surface` 6,52 / 6,96; `inkSoft`/`surfaceSunken` 8,15 / 11,30; `inkMuted`/`surfaceSunken` 5,68 / 7,81; `accent`/`surface` 7,64 / 10,09 (filled segment, `circle-dot`); `border`/`surface` 4,08 / 5,16 (empty segment outline, >= 3 required); `correct`/`surface` 6,52 / 10,07 (`check`, `check-circle`); `ink`/`accentSoft` 13,92 / 8,60 (emphasis surface of §6); `ink`/`infoSoft` 14,16 / 7,44; `info`/`infoSoft` 5,53 / 5,55; `focus`/`surface` 7,55 / 9,04; `onAccent`/`accent` 7,64 / 7,16 (primary button).
- **Meaning never by colour**: level = number + words + segments; at target = `check` + words; branch status = icon + words; final assessment state = icon + words; branch percent = number + bar; topic percent = number (text).
- **Targets** >= 48 dp: rows 72 dp, branch headers 72 dp, segments of the switch 48 dp, text buttons 48 dp, 8 dp apart.
- **Font 200 %**: no truncation; the level text wraps under the meter; the meter drops below the name (already its position); the `SegmentedSwitch` stacks; the branch header status and percent go on separate lines; sheets scroll.
- **TalkBack**: order = header → summary (heading) → each branch (heading level 3, with state expanded/collapsed) → rows → final assessment (heading) → help links. A branch header reads «Ramo 1: Fondamenti del linguaggio. In studio. 62 per cento dell'obiettivo. Da rinforzare: Lifetimes. Chiuso.» The `LevelMeter` is hidden from the tree (its information is in the row's description).
- **Reduce motion**: no animation (§8).
- **Dark theme**: same tokens, same pairs (computed above).

## 10. What the generator and the app must avoid

Overall percent of lessons done; any ranking or comparison between topics; streaks; «+1 livello!» toasts, confetti, trophies, badges; red for a level that went down (use the peak line); showing which skill the next surprise check will touch, or any date of last check; a countdown to the cooldown; a bar of any kind on the topic summary (flat or tree); a «Modifica abilità» button (changes go through the Tutor); showing `retired` skills as active.

## 11. Constants (code, no change to `tokens.json`)

`SkillRowMinHeight = 72.dp` · `BranchHeaderMinHeight = 72.dp` · `LevelMeterSegmentHeight = 8.dp` · `LevelMeterSegmentGap = 2.dp` · `LevelMeterMaxWidth = 240.dp` · `StackBelowWidth = 400.dp` · `StackAboveFontScale = 1.3f` · `MapReloadWhileGeneratingNull = 3.seconds` · `ContextPaneBreakpoint = 1100.dp`. Level names and copy in `strings.xml` (`skill_level_0`…`skill_level_5`, `branch_status_*`, `final_assessment_*`).

## 12. Notes for android-dev

- One `SkillMapViewModel` over `GET /topics/{id}/skills` (+ `GET /topics/{id}/next-step` only to know the open branch) and the generating job (`jobs.md`). Unknown enum values map to `Unknown` and render as the neutral default (`not_started`, `locked`).
- `percent` and `average_percent` come from the backend: **do not recompute** them on the device.
- Derived-only values (all at target, branches passed count, weakest below target) are computed from fields already in the response; none is persisted.
- The `SegmentedSwitch` of `progress.md` §2 becomes generic (`n` segments, vertical stacking).
- The confirmation is atomic: disable the button on tap, treat `409 conflict` as a reload (§3.3).

## 13. Open (for the tech lead / owner)

1. **Resolved (owner, 2026-11-29): `SkillMap.average_percent`** is being added to the contract (`skills.md`; backend-computed over all `active` skills). §5.2 shows it as text for flat and tree; the fallbacks are removed. Original note: **`SkillMap.average_percent`** (int 0-100, the average of the `percent` of all `active` skills, computed by the backend like the branch one). ADR 0022 point 10 says «an overall percentage»; the contract has it only per branch. The weighting (average of skills or of branches) is a tech-lead decision, hence not computed on the device.
2. **`final_assessment.status` versus branches (socratic, tree).** §7.8 unlocks the final assessment when all skills are at target; the path (§9 rule 7) also needs every branch `passed`. If `available` can be returned while a branch is still `assessment_ready`, the map would say «available» and the next step would say «verifica del ramo». Proposed: `available` only when the path allows starting it. The copy of §6 assumes this.
3. **Branch cooldown on the map.** `SkillBranch.status` has no cooldown value; the map shows `assessment_ready` and the cooldown is visible only in the next step. If the owner wants it on the branch header, propose `SkillBranch.assessment_available_at` (datetime or `null`).
4. **Resolved (owner, 2026-11-29): confirmed**, with «Registro» as the first voice shown. The map as the third voice of «Cosa sai» (versus a dedicated sixth tab, which `topic.md` F1 rejected on load and width).
5. **Confirmed map with no active skill** (§3.7): the app shows an `ErrorState`; the HTTP answer for that case is defined with the next-step endpoint, so the copy and the retry behaviour may change then.
