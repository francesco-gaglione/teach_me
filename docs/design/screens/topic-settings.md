# Topic settings and method intro («Impostazioni dell'argomento»)

> Contract: `docs/contracts/folders-topics.md` §1 (Topic: `tutoring_mode`, `target_level`, `completion`, `skills_state`; «Tutoring mode (ADR 0022)»), §2 (`PATCH /topics/{id}`), §3 (422 issues); `skills.md` §3, §5, §7.1-7.2, §8, §9. Decisions: ADR 0022 points 1, 2, 9. Companion docs: `skill-map.md`, `next-step.md`. UI copy Italian, prose English. **No new colour token.** New small component: `ModeOption` (§3.2). Reuses `SegmentedSwitch` (`progress.md` §2), `StatusPanel`, `ConfirmDialog`, `TopBar`.

## 1. Didactic purpose

Two decisions belong to the person, per Topic: **how strictly to be guided** and **how deep to go**. Both are easy to change, and both are explained *before* they are saved.

- **Autonomy** (Deci and Ryan): the strict method is the default and the recommended path, but it is never a trap. Leaving it costs nothing the person has earned (levels and evidence stay), so choosing is safe.
- **Informed change** (metacognition, no hidden consequences): «Cosa cambia» is computed from the actual state of the Topic (`skills_state`, current mode and target) and shown **before** the button, contiguous to the choice (P4).
- **Pre-training** (P12, Mayer): the intro explains the four terms of the method (diagnosi, rilanci, verifiche a sorpresa, livelli) *before* the person meets them in a lesson.
- **Low extraneous load** (P1): two controls, one explanation each, one button.

## 2. Entry points

| From | Label | Notes |
|---|---|---|
| Topic screen ⋮ menu (`topic.md`) | **«Impostazioni dell'argomento»**, first item, above «Rinomina argomento» / «Elimina argomento» | always present |
| Skill map header and pane (`skill-map.md` §5.1) | «Cambia» next to «Modalità socratica · Obiettivo: livello 4» | the place where the effect of the target is visible |
| Standard-mode note on a `proposed` map | «Impostazioni dell'argomento» | `skill-map.md` §3.3 |

Because it sits next to the numbers it changes, the map is the primary entry; the menu is the discoverable one.

## 3. Settings screen

Not a `ConfirmDialog`: the content (two choices with descriptions and a consequences panel) does not fit it at 200 % font. **Shell by size**: on **tablet landscape** (width >= 600 dp, font scale < 2.0) a **centred sheet 480 dp wide** (`SettingsSheetWidth`, `dialogWidthWide`) over a scrim, max height 90 % of the window, content scrolls; header = title «Impostazioni dell'argomento» (`ui.title2`) + close `x` (48 dp). On a **phone** (width < 600 dp) **or** at font scale >= 2.0 (200 %) a **full-window page** over the Topic screen with `TopBar`: Back (`arrow-left`), the same title, no actions. Content padding 24 (16 on phone). The method intro (§5) uses the same shell. Back and the system gesture with unsaved changes ask «Scartare le modifiche?» (`ConfirmDialog`, «Scarta» destructive / «Continua a modificare» secondary); with no changes they just close.

```
 tablet landscape (1280 x 800): sheet 480           phone (360), or font >= 200 %: page
 ┌──── scrim ─────────────────────────────┐         ┌──────────────────────────┐
 │      ┌───────────────────────────┐     │         │ ← Impostazioni dell'arg. │
 │      │ Impostazioni dell'arg.  ✕ │     │         │ Modalità                 │
 │      │ Modalità                  │     │         │ ┌──────────────────────┐ │
 │      │ ┌───────────────────────┐ │     │         │ │ (●) Socratica        │ │
 │      │ │ (●) Socratica         │ │     │         │ │ Ti guido passo per…  │ │
 │      │ │ Ti guido passo per…   │ │     │         │ └──────────────────────┘ │
 │      │ └───────────────────────┘ │     │         │ ┌──────────────────────┐ │
 │      │ ┌───────────────────────┐ │     │         │ │ ( ) Standard         │ │
 │      │ │ ( ) Standard          │ │     │         │ └──────────────────────┘ │
 │      │ └───────────────────────┘ │     │         │ Livello obiettivo        │
 │      │ Livello obiettivo         │     │         │ [ ✓ 4 | 5 ]              │
 │      │ [ ✓ 4 | 5 ] Sai farlo…    │     │         │ Sai farlo da solo.       │
 │      │ ┌ Cosa cambia ──────────┐ │     │         │ ┌ Cosa cambia ─────────┐ │
 │      │ [ Salva ]                 │     │         │ │ …                    │ │
 │      └───────────────────────────┘     │         │ [ Salva ]  (ancorato)    │
 └────────────────────────────────────────┘         └──────────────────────────┘
```

The two `ModeOption`s are **always stacked** (full width, gap 12 dp): their descriptions are long, and a 480 dp sheet (432 dp inside) would leave about 210 dp per option, so the stacking rule (font scale > 1.3 or width < 400 dp, `StackBelowWidth` / `StackAboveFontScale`, as `SegmentedSwitch`) never has a side-by-side case to decide for them. The save button is inline at the end of the content in the sheet and **anchored at the bottom** (above the keyboard, `windowInsets`) on the full-window page, always visible.

### 3.1 Sections, in order

1. **Modalità** (`ui.title3`, heading): the two `ModeOption`s.
2. **Livello obiettivo**: `SegmentedSwitch` with **«4»** and **«5»**, then one line `ui.body` `ink` describing the selected level.
3. **Cosa cambia**: the consequences panel (§4), only when the draft differs from the saved values.
4. **Salva**: primary button, 48 dp.
5. After a divider, in socratic mode only: text button **«Come funziona il metodo»** → intro (§5).

### 3.2 `ModeOption` (a `ChoiceRow` for a larger content)

A card-sized radio: same anatomy as `ChoiceRow` (`base-components` §9) with a 24 dp radio, a title (`ui.title3`) and a description (`ui.body` `ink`).

| State | Look |
|---|---|
| default | fill `surface`, border `border` 1,5 dp (4,08 / 5,16) |
| selected | fill `accentSoft`, border `accent` 2 dp, filled radio `accent`; **plus** the title gets the icon `check` 18 `accent` (so selection is not colour alone) |
| pressed | fill `surfacePressed` |
| focus | ring `focus` 3 dp |
| disabled | not used (both always available) |

Both options have **identical** size, style and weight (P7). Min height 96 dp; padding 16; radius `md`. `Role.RadioButton`, `selectableGroup`, `selected`. Text on `accentSoft` is `ink` (13,92 / 8,60).

| Option | Title | Description |
|---|---|---|
| `socratic` | **Socratica** | «Ti guido passo per passo, un passo alla volta. Prima una diagnosi, poi lezioni nell'ordine dei rami, con domande di rilancio invece di risposte e verifiche a sorpresa. L'argomento si completa con la verifica finale.» |
| `standard` | **Standard** | «Nessun percorso imposto: scegli tu cosa fare e in che ordine. I livelli si aggiornano comunque in silenzio e la mappa resta visibile. La verifica finale è facoltativa.» |

Neither is labelled «consigliata» in the settings: the intro and the default already carry the recommendation, and a badge on an option is a cue to the person's own decision. The current saved mode shows the words «In uso» (`ui.labelS`, `inkSoft`, icon `circle-dot`) at the end of its title row.

### 3.3 Target level

`SegmentedSwitch` (stacking rule: font scale > 1.3 or width < 400 dp; with two single-digit segments it keeps 2 x 48 dp, so in practice it never stacks), 2 segments («4», «5») 48 dp each, max width 240 dp, label above «Livello obiettivo» and the supporting line below:

| Selected | Line (`ui.body` `ink`) |
|---|---|
| 4 | «Livello 4: sai farlo da solo.» |
| 5 | «Livello 5: sai insegnarlo e gestire i casi limite. Servono due prove in più per ogni abilità: un caso limite e una spiegazione a parole tue.» |

(`skills.md` §7.2: level 5 needs a `edge_case` and a `teach_back` probe.) The level names are the same as the map's (`skill-map.md` §4.2). Default 4 (`folders-topics.md`); 5 is an explicit choice (ADR 0022 point 2).

## 4. «Cosa cambia»

`StatusPanel info` (icon `info`, label «Cosa cambia», body `ink` on `infoSoft`: 14,16 / 7,44). It appears only when the draft ≠ saved, and **updates live** as the controls change (live region `Polite`, debounced 300 ms). Bullets are `ui.bodyL`, one idea each, **max 4 per group** (a group = the mode change, or the target change). Every bullet is a rule of the contracts; the table gives the condition.

**Always** (any mode change): «Vale dalla prossima lezione: quelle già pronte restano come sono.» (`folders-topics.md`).

| Change | Condition | Bullets |
|---|---|---|
| standard → socratica | `skills_state = proposed` | «Prima confermi le abilità proposte, poi riparti dal ramo corrente.» |
| | `skills_state = confirmed` | «Riparti dal ramo corrente: la diagnosi c'è solo se quel ramo non ne ha una finita o ha livelli stimati, altrimenti si prosegue con lezioni e verifica del ramo.» (`skills.md` §9 rule 6) |
| | `skills_state = generating` or `none` (abilità in preparazione; `skills.md` §9 treats `none` like `generating`: `wait` / `skills_generating`) | «Le abilità sono in preparazione: quando sono pronte le confermi e riparti dal ramo corrente.» Never «argomento non pronto» |
| | always | «Un passo alla volta, nell'ordine dei rami, con domande di rilancio e verifiche a sorpresa: le altre azioni non sono disponibili.» |
| socratica → standard | always | «Cadono i vincoli del percorso: scegli tu cosa fare, senza domande di rilancio né verifiche a sorpresa.» · «Livelli e prove restano e continuano ad aggiornarsi.» · «La verifica finale diventa facoltativa.» |
| target 4 → 5 | always | «Servono due prove in più per abilità: un caso limite e una spiegazione a parole tue.» · «Le abilità al livello 4 risulteranno sotto l'obiettivo e le percentuali si ricalcolano.» · «Livelli e prove restano.» |
| | `completion = completed` | adds, as the second line: «L'argomento può tornare «da verificare»: succede se due o più abilità risultano sotto l'obiettivo.» (same rule as when levels drop, `skills.md` §8) |
| target 5 → 4 | always | «Le percentuali si ricalcolano sul livello 4.» · «Un livello 5 già raggiunto resta.» · «Livelli e prove restano.» |
| | `completion = needs_recheck` | adds: «Abbassare l'obiettivo non completa l'argomento da solo: serve la verifica finale.» |

If both change, the panel shows two groups with a sub-label (`ui.label`) «Modalità» then «Obiettivo»; the «Vale dalla prossima lezione» line appears once, at the top. Within a group the order above is the order of importance: the first line carries the consequence that costs the most. The «Cosa cambia» panel is what tells the person, **before saving**, what happens when going back to socratic: the app does not add a second explanation after the save (the intro, §5, is offered anyway).

**Target and completion** (owner, 2026-11-29): raising the target on a `completed` Topic recomputes `completion` with the same rule as a level drop, so it can become `needs_recheck`; lowering the target never completes a Topic by itself. A **mode** change recomputes nothing (`folders-topics.md`). The contract text is the tech lead's to record. After saving, the refetched Topic shows the banner of `skill-map.md` §3.6.

**Standard → socratic on a `completed` Topic** shows no extra bullet (nothing changes by itself, `skills.md` §8).

## 5. Introduction to the method («Come funziona»)

Shown **after a successful `PATCH` to `socratic`** (app-only, `folders-topics.md`) and by **events of the flow** (default-socratic topics never receive that `PATCH`; owner, 2026-11-29): right after «Conferma le abilità» (the automatic landing in Lezioni), or, as a fallback for topics already past confirmation, the first time a next-step card other than «Sto scomponendo…» and «Conferma le abilità…» is drawn. Triggers, order and exclusions: `socratic-flow.md` §5 (issue #57). All use the same app-local flag per Topic and user: once it is set (the intro was opened), nothing opens it again automatically. It is re-openable from the skill map (pane or end-of-column link, socratic mode) and from the settings (§3.1.5). Opened by a flow trigger it is only «Ho capito, continua» (no «Torna alla modalità standard»: the person did not just switch).

Same shell as the settings (§3: 480 dp sheet on tablet landscape, full-window page on phone or at 200 % font), with a Close (`x`, `contentDescription` «Chiudi») and no title bar text; content column = the shell's inner width (see §5 for line length).

```
 expanded                                               compact
 ┌─────────────────────────────────────────┐            ┌─────────────────────────┐
 │ ✕                                       │            │ ✕                       │
 │      Come funziona la modalità          │            │ Come funziona la        │
 │      socratica                          │            │ modalità socratica      │
 │      Quattro idee, poi si comincia.     │            │ Quattro idee…           │
 │                                         │            │ (compass) 1  Diagnosi   │
 │  (compass)  1  Diagnosi                 │            │ Parti da ciò che sai…   │
 │  Parti da ciò che sai. …                │            │ (corner…) 2  Rilanci    │
 │  (corner-down-right)  2  Rilanci        │            │ …                       │
 │  …                                      │            │ [ Ho capito ]           │
 │  (zap)  3  Verifiche a sorpresa         │            │ Torna alla standard     │
 │  (signal)  4  Livelli                   │            └─────────────────────────┘
 │      [ Ho capito, continua ]            │
 │      Torna alla modalità standard       │
 └─────────────────────────────────────────┘
```

Title `ui.title1` («Come funziona la modalità socratica»), subtitle `ui.bodyL` `inkSoft` «Quattro idee, poi si comincia.» Four items, each: icon 24 `accent` inside a 40 dp circle `accentSoft` (`accent`/`accentSoft` 6,19 / 6,49), number + title `ui.title3` `ink`, text `reading.body` 17/28 `ink` (about 45-50 characters per line next to the icon in the 480 dp sheet, within the 45-75 range). All four visible at once (a single idea each, segmenting is by item; no carousel: the person can re-read, and a swipe-through is an unnecessary control). Text:

1. **Un ramo alla volta** (`route`; flat map: title **Il percorso**): the per-branch cycle, with the diagnosis. Branched: «L'argomento è diviso in rami. Ogni ramo ha lo stesso percorso: 1 Diagnosi, qualche domanda dalla più facile alla più difficile, per partire dal punto giusto (non serve a giudicarti). 2 Lezioni, finché le abilità del ramo arrivano all'obiettivo. 3 Verifica del ramo. Poi passi al ramo successivo e ricominci dalla sua diagnosi: gli altri rami li diagnostichi più avanti, non adesso. Alla fine, una verifica finale.» (the three stages are a numbered list inside the item). Flat: «Prima una diagnosi, qualche domanda dalla più facile alla più difficile, per partire dal punto giusto (non serve a giudicarti). Poi le lezioni, finché le abilità arrivano all'obiettivo. Alla fine, una verifica finale.»
2. **Rilanci, non risposte** (`corner-down-right`): «Se sbagli, non ti do la soluzione: ti faccio una domanda più piccola, fino a tre volte. Alla quarta ti spiego e ti rifaccio la domanda più avanti, da un'altra angolazione.»
3. **Verifiche a sorpresa** (`zap`): «Ogni tanto ti chiedo, senza preavviso, qualcosa che hai già studiato. Rispondere a memoria è ciò che fissa le idee. Se sbagli, il livello di quell'abilità scende di uno (al massimo una volta al giorno), e puoi risalire.»
4. **Livelli** (`signal`): «Ogni abilità ha un livello da 0 a 5. Sale dopo due prove indipendenti, in giorni diversi. Il tuo obiettivo: livello {target_level}.» (target from the Topic).

Footer, after 32 dp: primary **«Ho capito, continua»** (48 dp, `fillMaxWidth` on compact) → closes and shows the tab Lezioni (the next step); a line `ui.body` `inkSoft` «Puoi tornare alla modalità standard quando vuoi: livelli e prove restano.»; text button **«Torna alla modalità standard»** (only when the intro was opened by the switch, with `PATCH tutoring_mode = standard`; Toast «Modalità standard.»). Opened from the map or from the settings: only «Chiudi»/«Ho capito» (label «Chiudi»), no «Torna…».

Close (`x`) and Back are equivalent to «Ho capito». The intro is never blocking, never repeated automatically, never gated by a quiz.

## 6. Saving

- **Salva** disabled while the draft equals the saved values. Not mute: under the button, `ui.bodyS` `inkSoft`, «Cambia la modalità o il livello per salvare.»
- Tap: `PATCH /topics/{id}` with **only the changed fields** (`{"tutoring_mode": …}`, `{"target_level": …}` or both). Button `loading` «Salvo…»; controls disabled during the request.
- Success: the Topic is replaced by the response. Mode → socratic: open the intro (§5), the settings page stays below it (Back from the intro returns to the Topic, not to the settings). Mode → standard: close the page, Toast «Modalità standard attiva. Vale dalla prossima lezione.» Target only: close, Toast «Obiettivo: livello 5.» The map and the next step refetch.
- `422 validation_failed` (`tutoring_mode` or `target_level` `invalid`): impossible with these controls, handled as a generic error: `StatusPanel danger` above the button «Non sono riuscito a salvare. Riprova.» and the draft kept.
- `404`: Toast «Questo argomento non esiste più.» and back to the folder (as `topic.md`).
- Network error / `5xx`: `StatusPanel danger` «Non sono riuscito a raggiungere il backend. Controlla la connessione.» + «Riprova»; the draft is kept.
- A lesson being generated is unaffected (stated in the always-bullet).

## 7. Accessibility

- **Contrast** (script, light / dark): `ink`/`accentSoft` 13,92 / 8,60 (selected option, intro text on cards); `ink`/`surface` 17,17 / 13,37; `inkSoft`/`surface` 9,35 / 10,08; `border`/`surface` 4,08 / 5,16 (radio and option outline); `accent`/`accentSoft` 6,19 / 6,49 (check icon, intro icons); `ink`/`infoSoft` 14,16 / 7,44 and `info`/`infoSoft` 5,53 / 5,55 (consequences panel); `onAccent`/`accent` 7,64 / 7,16 (Salva); `focus`/`surface` 7,55 / 9,04.
- **Not colour alone**: selected = radio + `check` icon + border weight + (for the saved one) «In uso».
- **Targets** >= 48 dp (options 96 dp min, segments 48 dp), 12 dp apart.
- **Font 200 %**: the shell becomes the full-window page (§3); options stack, descriptions wrap, the `SegmentedSwitch` of the target stays 2 x 48 (labels are single digits); the anchored Save stays above the keyboard and the column scrolls beneath it; the intro scrolls.
- **TalkBack**: heading structure «Impostazioni dell'argomento» → «Modalità» (radio group, each option «Socratica, selezionata, in uso. Ti guido passo per passo…») → «Livello obiettivo» (radio group) → «Cosa cambia» (live region) → Salva. Intro: heading, then four items as headings level 2 with their paragraph.
- **Keyboard (tablet)**: Tab order top to bottom; ↑↓ / ←→ move inside a radio group; Enter/Space select or press; Ctrl+S = Salva (only while enabled).
- **Reduce motion**: the panel appears without animation; the intro has none.

## 8. What the generator and the app must avoid

«Consigliata» badges on options, a confirm dialog on every switch (the panel is the confirmation), copy that shames the standard choice («modalità facile»), lock-in wording («non potrai tornare indietro» is false: switching back is always allowed), auto-opening the intro at every start, a quiz on the intro, a streak or reward for staying in socratic mode.

## 9. Constants (code, no change to `tokens.json`)

`ModeOptionMinHeight = 96.dp` · `ConsequencesDebounce = 300.ms` · `IntroIconCircle = 40.dp` · `SettingsSheetWidth = 480.dp` · `StackBelowWidth = 400.dp` · `StackAboveFontScale = 1.3f`. Strings: `settings_*`, `mode_option_*`, `consequence_*`, `method_intro_*`.

## 10. Notes for android-dev

- `TopicSettingsViewModel`: draft state from the Topic, derived `consequences` from (`draft`, `saved`, `skills_state`); pure function, unit-testable against the table of §4. `PATCH` only changed fields.
- The «intro seen» flag is **app-local** (DataStore, key per Topic id + user), set when the intro **opens** (so a crash or kill does not reopen it), and checked by the three triggers of `socratic-flow.md` §5 (`methodSheetFallbackDue`, `methodIntroCanOpen` in `SocraticFlowLogic.kt`); a trigger that fires while the learner is not on Lezioni is parked until it is.
- After a successful switch to socratic, navigate settings → intro → Topic (Back stack: Topic ← intro, the settings page removed).
- The choice mode/target is not stored locally: always the server's Topic.
- Reuse `SegmentedSwitch` (generic, `n` segments, from `skill-map.md` §12), `StatusPanel`, `ConfirmDialog`.

## 11. Open (for the tech lead / owner)

1. **Resolved (owner, 2026-11-29; trigger amended by issue #57):** the intro opens by itself once per Topic and user (app-local flag), now on an event of the flow rather than on the first card (§5, `socratic-flow.md` §5), and stays re-readable from the map.
2. **Resolved (owner, 2026-11-29):** raising the target on a completed Topic recomputes completion like a level drop; lowering never completes by itself (§4, «Target and completion»).
