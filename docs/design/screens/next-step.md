# Guided flow («Prossimo passo»)

> Contract: `docs/contracts/skills.md` §9 (NextStep, the 7 rules) and §10 (`GET next-step`, `POST next-step/start`), §11 (errors); `folders-topics.md` §1 (`tutoring_mode`, `last_check_via`). Decisions: ADR 0022. Where it lives: the **tab Lezioni** of the Topic screen (`topic.md` F3). Companion docs: `skill-map.md`, `topic-settings.md`. UI copy Italian, prose English. **No new colour token.** New small components: `NextStepCard`, `ViaChoice` (§4).

## 1. Didactic purpose

In socratic mode the path is imposed and the backend computes **one** next step (single source of truth). The screen's job is to make that single step **obvious, justified and easy to start**.

- **One idea, one action** (P1, Sweller): no menu of lessons-to-pick, no «genera un'altra lezione». Choice overload is removed, which is what an imposed path is for.
- **Imposed but explained** (autonomy, Deci and Ryan): every step shows its **reason** in a sentence. A constraint with a visible reason is experienced as guidance, one without as a lock.
- **Retrieval first** (Bjork): reviews due come before new material; the screen says so in words («La lezione successiva si sblocca dopo»), because the block is the point of the rule (P13: a block is always explained).
- **Chat or lesson, understood before choosing** (pre-training): each way has one neutral line saying what it is (lesson = «domande fisse», chat = «domande che si adattano», no «più veloce»); the last choice is remembered and becomes the single primary button, so the decision is made once, and can still be changed in one tap.
- **No cues**: the screen never names the skill of a recheck (`skill_key` is not shown), never says how many surprise checks remain, and never says that a step *is* a check: the recheck card is a plain invitation to the Tutor chat (no «verifica», no «ricordi», no «a memoria», no announcement). Spontaneous recall is what the evidence rules reward, so a cue would turn it into prepared recall.
- **Autonomy** (Deci and Ryan): a blocking card (reviews, recheck) carries one quiet line «Preferisci scegliere tu? Impostazioni dell'argomento»; a completed topic is not a dead end (§3 row 6).

## 2. Screen composition (tab Lezioni)

Socratic mode, top to bottom in the 600 dp column: **`NextStepCard`** (replaces the card «Prossima lezione» of `topic.md` F3.B and its states F3.A is unchanged) → text button «Vedi la mappa delle abilità» → label «Lezioni» → the lessons list (F4, unchanged: it is a **record** of lessons, reading a completed one is not an out-of-path action).

```
 expanded (>= 1100)                                         compact (360)
┌──────────── 600 ────────────┐ 32 ┌──── 280 ────┐          ┌────────────────────────┐
│ ┌────────────────────────┐  │    │ Perché lo    │          │ ┌────────────────────┐ │
│ │ PROSSIMO PASSO         │  │    │ studi …      │          │ │ PROSSIMO PASSO     │ │
│ │ Diagnosi: Fondamenti   │  │    │              │          │ │ Diagnosi           │ │
│ │ Prima di spiegarti     │  │    │ Hai già      │          │ │ Prima di spiegarti │ │
│ │ qualcosa vediamo cosa  │  │    │ dimostrato   │          │ │ …                  │ │
│ │ sai già.               │  │    │ …            │          │ │ ┌────────────────┐ │ │
│ │ ┌──────────┐┌─────────┐│  │    └──────────────┘          │ │ │ In chat        │ │ │
│ │ │ In chat  ││ Come    ││  │                              │ │ │ che si adattano│ │ │
│ │ │ domande  ││ lezione ││  │                              │ │ └────────────────┘ │ │
│ │ │ che si…  ││ fisse…  ││  │                              │ │ ┌────────────────┐ │ │
│ │ └──────────┘└─────────┘│  │                              │ │ │ Come lezione   │ │ │
│ └────────────────────────┘  │                              │ │ └────────────────┘ │ │
│ Vedi la mappa delle abilità │                              │ └────────────────────┘ │
│ Lezioni                     │                              │ Vedi la mappa…         │
│ … list …                    │                              │ Lezioni …              │
```

- The context pane of the tab (`topic.md` F5) is unchanged.
- **Reviews row** (`topic.md` F3.B2 «Ripassa questo argomento»): **not drawn in socratic mode**. When reviews are due the next step *is* `reviews` (§3), so the row would be a duplicate entry and a second route to an action the path already prescribes. In standard mode it stays as today.
- **Primary button**: the card's. At most one primary per tab, as everywhere (`base-components` §1).
- Generation states of a lesson (job `queued`/`running`: F3.C; `failed`: F3.D) keep their panels **instead of the card**, as today; they correspond to `wait` / `lesson_generating` (§3, row 5).
- **Standard mode** (`kind = unguided`, `reason = standard_mode`): the card `topic.md` F3.B and the list are **unchanged**, including «Genera un'altra lezione» and the reviews row. Nothing is blocked. The only planned addition, `StandardAssessmentHint` (§6), is **not implemented**.

### Data and refresh

`GET /topics/{id}/next-step` on opening the tab, on return to foreground, on `job_updated` / `topic_updated`, and when coming back from any review, lesson, chat session or assessment. The tab does not wait for it on a Topic already known to be socratic: the card shows a skeleton (`Surface static` 144 dp, bars `surfaceSunken`, `stateDescription` «Caricamento»); on error, `ErrorState` inside the column («Non riesco a leggere il prossimo passo.» + «Riprova»), never a fallback to free choices (that would hide the imposed path).
The call has the intended side effect of starting `skill_backfill`; the tab shows `wait` / `skills_generating` afterwards.

## 3. Every `kind` x `reason` pair

`NextStepCard`: `Surface emphasis` (fill `accentSoft`, no border), radius `md`, padding 20 (16 compact). Anatomy: **eyebrow** «Prossimo passo» (`ui.labelS`, `ink`), **title** (`ui.title3` `ink`), **reason** (`ui.body` `ink`: this is the *why* in one to two sentences, the field `reason`), optional **note** (`ui.bodyS` `ink`), then the action area. Text on `accentSoft` is always `ink` (13,92 / 8,60), never `inkSoft`. Waiting cards (`wait`) and `completed` use `Surface static`: no action to emphasise.

| # | `kind` / `reason` | Fields used | Title · reason (copy) | Action |
|---|---|---|---|---|
| 1 | `wait` / `skills_generating` | `job_id` | **Sto scomponendo l'argomento in abilità** · «Prima di cominciare preparo l'elenco di ciò che devi imparare. Puoi lasciare l'app.» `progress` panel as F3.C, a single current phase, no percent | none (the card explains why) |
| 2 | `confirm_skills` / `skills_to_confirm` | – | **Conferma le abilità da imparare** · «Ho scomposto l'argomento in abilità. Guardale e confermale prima di cominciare.» | **Primary «Guarda le abilità»** → tab «Cosa sai» › Mappa (`skill-map.md` §3.3). No `POST` |
| 3 | `reviews` / `reviews_due` | `due_count` | **Prima ripassa** · «Hai {due_count} schede da ripassare su questo argomento: richiamarle adesso le fissa. La prossima lezione si sblocca dopo.» (1: «Hai 1 scheda…»). Note: «Circa {n} minuti» only if `estimated_minutes` from `GET /reviews/due?topic_id=` is available (as F3.B2) | **Primary «Ripassa ora»** (icon `layers`) → `review.md` with `topic_id`, title «Ripasso · {argomento}». No `POST`. Back returns to the tab and the step is recomputed. Below, the **escape line** (rules under this table) |
| 4 | `recheck` / `recheck_due` | `skill_key` (**never shown**), `via = ["chat"]` | **Continua con il Tutor** · «Il Tutor ha una domanda per te, in chat.» Neutral on purpose: nothing about a check, memory or an earlier explanation (§1, no cues) | **One** button, the `via` of the contract is only chat: primary «Vai alla chat» (icon `message-circle`). No choice, so no `ViaChoice`. `POST start` `{kind:"recheck", branch_key, via:"chat"}`. Below, the **escape line** (rules under this table). **No «Nuovo passo» announcement** for this kind (§8) |
| 5 | `wait` / `lesson_generating` | `job_id` | **Sto preparando la prossima lezione** · as `topic.md` F3.C | none |
| 6 | `completed` / `all_done` | – | **Argomento completato** · «Hai dimostrato tutte le abilità e superato la verifica finale. I ripassi continueranno a tenerle allenate.» (`Surface static`, icon `check-circle` `correct`, no confetti) | Three text buttons (48 dp, stacked, none primary): «Vedi la mappa» → map; **«Parla con il Tutor»** → tab Chat, where the person can ask for more or widen the mission (a mission change is proposed by the Tutor; no lesson generation from here); **«Impostazioni dell'argomento»** → `topic-settings.md`. No «Genera lezione» (Open 4, resolved) |
| 7 | `diagnostic` / `branch_start` | `branch_key`, `lesson_id?`, `via`, `default_via` | **Diagnosi: {nome del ramo}** (flat: **Diagnosi**) · «Prima di spiegarti qualcosa vediamo che cosa sai già: qualche domanda, dalla più facile alla più difficile. Non serve a giudicarti, serve a partire dal punto giusto.» | `ViaChoice` (§4) |
| 8 | `lesson` / `skills_below_target` | `branch_key`, `lesson_id?`, `via = ["lesson"]` | **Prossima lezione** · «La scelgo io: si concentra sulle abilità del ramo «{nome}» che non sono ancora all'obiettivo.» (flat: «…sulle abilità che non sono ancora all'obiettivo.») | **Primary «Genera lezione»** (icon `sparkles`); if `lesson_id` is set: **«Riprendi la lezione»** opening that lesson, no `POST`. **No** «Genera un'altra lezione» |
| 9 | `branch_assessment` / `branch_ready` | `branch_key`, `lesson_id?`, `via`, `default_via` | **Verifica del ramo «{nome}»** · «Tutte le abilità del ramo sono all'obiettivo. Una domanda aperta per abilità, senza rilanci. Ogni risposta giusta conta come prova, anche se la verifica non è superata.» | `ViaChoice` |
| 10 | `wait` / `assessment_cooldown` | `branch_key` (null = final), `available_at` | **Verifica da ripetere** (branch: **Verifica del ramo «{nome}»**) · «Potrai ripeterla {available_at}. Il tempo fra due prove aiuta a fissare.» (absolute time, `skill-map.md` §6.1); when `available_at` is missing: «Potrai ripeterla più tardi. Il tempo fra due prove aiuta a fissare.» | none. `Surface static`, icon `clock` |
| 11 | `final_assessment` / `topic_ready` | `via`, `default_via`, `lesson_id?` | **Verifica finale** · «Tutte le abilità sono all'obiettivo. Ultimo passo: una domanda per ramo sull'abilità più debole e un problema che le mette insieme.» (flat: «una domanda per abilità e un problema…») | `ViaChoice` |
| 12 | `final_assessment` / `needs_recheck` | as 11 | **Verifica finale** · «Alcune abilità erano scese e ora sono tornate all'obiettivo. Per riconfermare l'argomento serve una nuova verifica finale.» | `ViaChoice` |
| 13 | `unguided` / `standard_mode` | – | not drawn (§2, standard) | – |
| – | unknown `kind` or `reason` | – | **Prossimo passo** · «Aggiorna l'app per vedere il prossimo passo.» | none; the map link stays |
| – | `GET next-step` answers `409 no_active_skills` (`skills.md` §9, §10: confirmed Topic with no `active` skill; also when `start` answers it) | – | `Surface static`, no eyebrow: **Nessuna abilità da imparare** · «Non ci sono abilità attive in questo argomento. Guarda la mappa per vedere cosa è cambiato.» (`NoActiveSkillsCard`) | text button «Vedi la mappa» |

Rules for the table:
- The **reason sentence is always present**, and always written from the `reason` code, never from the `kind` alone: two kinds can share a title but not a reason.
- A pair not in the table (kind and reason combined unexpectedly) uses the row of the `kind` and the generic reason of the unknown row; it never crashes and never hides the step.
- **Buttons come from `via`**, not from the `kind`: `["chat","lesson"]` → `ViaChoice`; `["chat"]` → one chat button; `["lesson"]` → one lesson button; `[]` → no `POST` button (`confirm_skills`, `reviews`, `wait`, `completed` navigate or inform). Kinds that cannot be started never produce a `POST` (they would answer `422 invalid`).
- **Out-of-path actions are absent, not disabled** (the card explains the step; disabled lookalikes would cost attention for nothing): no «Genera un'altra lezione», no free choice of branch, no «Salta». The reason for their absence is in the reason sentence and in the pointer to the map («Perché questo ordine?» opens the map, where the numbered branches show the path).
- **Escape line** on the blocking cards (rows 3 and 4): one line `ui.bodyS` `ink` under the action, «Preferisci scegliere tu? **Impostazioni dell'argomento**» (the link is a text button, 48 dp target, `accent` on `accentSoft` 6,19 / 6,49), opening `topic-settings.md`. Quiet: no icon, no warning, never on the other cards (they do not block anything the person could want instead). The path is explained and never a trap.
- **Free chat with the Tutor** stays available as the **Chat tab**; the card does not link it, to keep one action.

## 4. `ViaChoice`: chat or lesson

For steps that exist in both modes (diagnosis, branch assessment, final assessment). Two shapes, by `default_via`:

```
 default_via set (one primary + link)       default_via = null (two equal, secondary)
 ┌───────────────────────────────┐          ┌──────────────────┐ ┌──────────────────┐
 │ (chat) In chat                │          │ (chat) In chat   │ │ (list) Come      │
 │ Domande che si adattano       │          │ Domande che si   │ │ lezione          │
 │ (history) Ultima scelta       │          │ adattano         │ │ Domande fisse    │
 └───────────────────────────────┘          └──────────────────┘ └──────────────────┘
   Cambia: come lezione  (text link)          stacked below 400 dp or font > 1.3
```

| Property | Value |
|---|---|
| Layout, `default_via = null` | two equal buttons side by side; **stacked** (gap 12 dp) when the font scale is > 1.3 **or** the card inner width is < 400 dp (the one stacking rule of the app, also `skill-map.md` §2). Equal width, equal min height 72 dp (`ViaButtonMinHeight`), identical padding 16 x 12 dp (P7 applies to anything the person weighs) |
| Layout, `default_via` set | **one** primary button, full width of the card inner area, min height 72 dp; under it the link (below). No stacking rule needed |
| Label | `ui.label`: **«In chat»** / **«Come lezione»**, icon 20 (`message-circle` / `list-checks`) left |
| Explanation | `ui.body`, **inside** the button, under the label (contiguity, P4), neutral, same length: **«Domande che si adattano»** (chat) and **«Domande fisse»** (lesson). No «più veloce», no «consigliato»: nothing that ranks the two ways. The copy says **nothing** about what each way does to the evidence (`skills.md` §7 ties the levels to the way only in the placement rule of the diagnosis, which is the backend's business, not a promise to the person) |
| Order | chat first, lesson second, always (stable position, motor memory) |
| Remembered choice | `default_via` = the remembered choice (`last_check_via`, shared by diagnosis and assessments); null when the last choice is not one of the step's `via` |
| `default_via` set | the remembered way is the **primary** (fill `accent`, text `onAccent` 7,64 / 7,16) with a third line `ui.bodyS` «Ultima scelta» + icon `history` 16 (words + icon). Under it a **text link** (text button, 48 dp, `ui.label` `accent` on `accentSoft` 6,19 / 6,49) **«Cambia: come lezione»** or **«Cambia: in chat»** that starts the other way directly (one tap, no intermediate screen) |
| `default_via = null` | **both secondary**, equal (fill `surface`, border `border` 1,5 dp, text `ink`). Reason: with no history there is no basis to nudge, and an arbitrary primary would be a cue (autonomy, no unintended cue). The card then has no primary button, which the rule «at most one» allows |
| `via` has one value | the single button is primary, no link, no explanation line about the other |
| States | default, pressed (`surfacePressed` / `accentPressed`), focus (ring `focus` 3 dp; `focus` on `accentSoft` 6,12 / 5,81), disabled while a request is running (`loading` on the tapped one: spinner and «Avvio…», the others disabled), error handled by the card (§5) |
| Semantics | `Role.Button`; description «In chat: domande che si adattano. Ultima scelta.»; the link: «Cambia: come lezione». They form a group `paneTitle` «Come vuoi farlo?» (**visible heading** `ui.label` above: «Come vuoi farlo?») |
| Border on `accentSoft` | secondary button border `border` on `accentSoft` 3,31 / 3,32 (>= 3) |

If `lesson_id` is set (a lesson already generated and not completed), the lesson way reads **«Riprendi come lezione»** (link: «Cambia: riprendi la lezione»), same explanation, and **opens that lesson without a `POST`** (Open 3).

## 5. Starting a step: `POST next-step/start`

Body `{"kind", "branch_key", "via"}`, with the `kind` and `branch_key` **of the step currently shown**.

| Response | Behaviour |
|---|---|
| `202 {via:"lesson", job}` | the card becomes the preparation panel (F3.C), the panel is the generic one of F3.C, titled «Sto preparando la lezione» (`lessons_preparing_title`); the per-step titles first specified here («Preparo la diagnosi», «Preparo la lezione», «Preparo la verifica») are **not implemented**. On `job_updated` done, the next `GET next-step` gives the lesson to open: the card shows **«Apri la lezione»** (primary; `lesson_id`), and a Toast «La lezione è pronta.» if the person left the tab (as F3.C) |
| `201 {via:"chat", session}` / `200 {via:"chat", session}` | go to the tab **Chat** with the session open (`chat.md`). `201` = session created, `200` = the same step's open session is resumed (e.g. a second press on the recheck card «Vai alla chat»; `skills.md` v1.21 §10 check 7). **Recheck, `201`**: the backend also created the Tutor's opening message, so the chat opens with it already streaming (the recheck question; `chat.md` §14.4), no hint and no wait for the person. **`200`** (and the loser of a double tap): the existing conversation is shown, nothing new is generated. **Diagnostic, branch, final assessment**: unchanged, the person writes first (`chat.md` §14.4). Returning to Lezioni refetches the step |
| `409 not_next_step` | the step changed (another device, a job finished): silent refetch and Toast «Il passo è cambiato: ecco il prossimo.» |
| `409 session_active` | only for a **different** open exam session (not the same step's, which answers `200`): there is already an open conversation: Toast «C'è già una conversazione in corso.» with action «Vai alla chat» |
| `409 conflict` | only for a chat recheck start (existing code, `chat.md` §2, reason `TurnInProgress`): a Tutor reply of this Topic is still streaming. Nothing was created. Toast «Il Tutor sta ancora rispondendo. Riprova tra un momento.», the card stays, buttons re-enabled |
| `409 skills_not_confirmed` | refetch (the step becomes `confirm_skills`) |
| `409 attempt_pending` | Toast «Hai una risposta da completare.» + refetch; the lesson route handles the rest |
| `409 assessment_locked` | refetch + Toast «La verifica non è ancora sbloccata.» |
| `422` | refetch silently (a `kind` that cannot be started is a client bug; the tab never offers it) |
| network error | the card stays, `StatusPanel danger` above the buttons «Non sono riuscito a raggiungere il backend. Controlla la connessione.» + «Riprova»; `409`/`5xx` per `api-conventions` |
| `409 llm_key_missing` / `502 llm_key_rejected` / `502 llm_credit_exhausted` | panels of `../llm-key.md` (§5, §9.2) as for «Genera lezione» |

After a successful start the choice is saved by the backend (`Topic.last_check_via`); the app does not store it.

## 6. Standard mode: `StandardAssessmentHint` (not implemented)

> **Status (checked in `android/`, 2026-12-10):** the app has no such button, string or icon use: in standard mode the tab is unchanged and the optional final assessment is reachable only from the skill map, whose final block carries the word «Facoltativa.» (`skillmap_final_available_standard`, `SkillMapView.kt`). The text below is the intended design, kept for a decision (§12).

Only in standard mode, only when `GET /topics/{id}/skills` says `final_assessment.status = available` (the tab reads the map once on opening). A `Button` testuale 48 dp under the card, icon `clipboard-check` 20 `accent`, text **«Verifica finale disponibile · facoltativa»**, one line `ui.bodyS` `inkSoft` «Tutte le abilità sono all'obiettivo: se vuoi, la fai quando preferisci.» Tap → tab «Cosa sai» › Mappa, at the final-assessment block, which holds `ViaChoice`. No badge, no reminder, no repetition. Nothing is drawn in any other standard state.

## 7. Intro screen: where it is triggered (summary)

The «Introduzione al metodo» is specified in `topic-settings.md` §5. From this tab: after a successful switch to socratic, and **by itself the first time the next-step card appears in a Topic** (app-local flag per Topic and user, set when the intro opens; never repeated automatically; owner, 2026-11-29). It opens over the tab Lezioni and is dismissible; afterwards it stays re-readable from the map. **Amended (issue #57):** the trigger is now an event of the flow (right after «Conferma le abilità», which also switches to this tab by itself), not the first card of any kind; the waiting and «Conferma le abilità» cards no longer open it. Details and the chat-side pointer for those two cards: `socratic-flow.md` §2-§5.

## 8. Accessibility

- **Contrast** (script, light / dark): `ink`/`accentSoft` 13,92 / 8,60 (card text); `ink`/`surface` 17,17 / 13,37 (`static` cards); `onAccent`/`accent` 7,64 / 7,16 (primary); `onAccent`/`accentPressed` 10,04 / 5,82; `border`/`accentSoft` 3,31 / 3,32 (secondary button outline over the emphasis fill); `accent`/`bg` 7,32 / 10,89 (text buttons); `focus`/`accentSoft` 6,12 / 5,81; `correct`/`surface` 6,52 / 10,07 (`check-circle` of `completed`).
- **Never colour alone**: the remembered choice = «Ultima scelta» + icon; a waiting card = icon `clock`/spinner + text; completed = icon + words.
- **Targets** >= 48 dp: the choice buttons are 72 dp, the «Cambia» and escape links 48 dp, gap 12 dp (8 dp minimum). Links on `accentSoft` use `accent` 6,19 / 6,49; text beside them `ink` 13,92 / 8,60 (pairs already computed).
- **Font 200 %**: buttons stack (rule of §4); the explanation wraps inside the button, which grows; the eyebrow, title and reason wrap freely; no ellipsis.
- **TalkBack**: the card is a group with `paneTitle` «Prossimo passo»; reading order eyebrow → title → reason → «Come vuoi farlo?» → buttons. A transition (preparing → ready, failed) is a `liveRegion Polite`; a change of step after returning from a session is announced once: «Nuovo passo: {title}.» **Except** for `recheck`: that card is not announced (an announcement would cue the check); it is simply the card on screen.
- **Keyboard (tablet)**: Tab visits the card's buttons before the map link and the list. **Alt+G** (existing, `topic.md` F6) activates the **primary** of the card when it is «Genera lezione»; for `ViaChoice` no shortcut (with `default_via = null` two equal options must be chosen on purpose; with a remembered choice the primary is one tap anyway). Enter/Space activate; ← → move between the two via buttons when both are shown.
- **Reduce motion**: replacement of card contents is instantaneous.

## 9. Avoid

A list of upcoming steps («poi, poi…»), a counter of remaining steps, a progress bar of the path (the one allowed statement of the **method cycle** diagnosi, lezioni, verifica del ramo, ramo successivo is in the method sheet, the diagnostic intro and summary and the branch summary, `socratic-flow.md` §6: it names stages, never quantities or surprise checks), a visible schedule of surprise checks, the skill name on a recheck, a pre-selected primary when `default_via = null`, two equal buttons when `default_via` is set, «più veloce» or any ranking of chat versus lesson, any word on a recheck card that says it is a check or a memory test, a «Nuovo passo» announcement for a recheck, a disabled «Genera un'altra lezione», a «Salta il passo», a rating of the person («sei in ritardo»), a streak, any celebration on `completed`.

## 10. Constants (code, no change to `tokens.json`)

`ViaButtonMinHeight = 72.dp` · `StackBelowWidth = 400.dp` · `StackAboveFontScale = 1.3f` · `NextStepCardMinHeight = 144.dp` (skeleton) · `ContextPaneBreakpoint = 1100.dp`. Strings: `next_step_title_*`, `next_step_reason_*` (one per row of §3, keyed by the `reason` enum), `via_chat`, `via_lesson`.

## 11. Notes for android-dev

- `NextStepViewModel`: `GET next-step` → sealed `UiNextStep` (the table of §3 is the mapping; unknown enum values → the last row). The **backend is the only source of truth**: do not derive the step from the map or from lesson lists.
- Buttons are built from `via` (§3 rules). Do not hide or add buttons by `kind`.
- `POST start` always sends the `kind`/`branch_key` of the step **shown**; on `409 not_next_step` refetch (§5). Disable all buttons of the card while a request is in flight.
- `lesson_id` set: open the lesson, no `POST` (to confirm, Open 3).
- Never log or display `skill_key` of a `recheck`.
- Standard mode: the card is today's F3.B; the new code is only the `GET`, the hint of §6 and the settings.

## 12. Open (for the tech lead / owner)

1. **Final assessment readiness**: see `skill-map.md` §13.2 (`available` versus branches `passed` in socratic mode).
2. **Diagnosis versus estimate.** For an existing topic with `estimated` skills the step is a «confirmation diagnostic» (`branch_start` too, `skills.md` §7.5). The `reason` is the same, so the card shows the same text. If a different sentence is wanted («Confermiamo i livelli stimati»), the contract needs a distinct `reason` or a flag.
3. **`lesson_id` on diagnostic and assessment steps.** The card opens the existing lesson without calling `start`. Confirm that is the intended use of `lesson_id` (and that `start` is not meant to be re-called to resume).
4. **Resolved:** after `completed` in socratic mode no lesson can be generated from the card; the person gets «Parla con il Tutor» (mission change) and «Impostazioni dell'argomento» (§3 row 6).
5. **Resolved (owner, 2026-11-29; trigger amended by issue #57):** the intro opens by itself once per Topic and user, now on an event of the flow rather than on the first card (§7; `topic-settings.md` §5, `socratic-flow.md` §5).
6. **Discoverability of the optional assessment in standard mode** (`StandardAssessmentHint`, §6; not implemented, see the status note there) would cost one extra `GET /topics/{id}/skills` on opening the tab. Alternative with no extra call: a field `final_assessment_available` in the `unguided` NextStep. Owner/tech lead to choose.
