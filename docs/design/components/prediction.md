# `prediction`

> Contract: `sdui.md` §11.3 (`{type: "prediction", id, prompt}`, `prompt` *md* 1-400 characters, no `required`, no attempt, no grading, no evidence; the answer stays on the device, as for `checklist`). Common rules of exercises do **not** apply: it is not an exercise.

## Prediction block

> **Decided (owner, 2026-11-29):** the prediction block belongs to the Socratic lessons (option a). The spec below is normative. It is small, local-only and opens the socratic lessons of kind `lesson` (`sdui.md` v1.11 §11.4). The Generator puts it only in socratic lessons; the app renders it wherever it appears.

### Didactic purpose

**Pretesting / prediction before instruction** (Kornell, Hays and Bjork; prediction-observation-explanation): a wrong or vague guess made *before* the explanation improves what is learned afterwards, because the person attends to the gap between the guess and the idea (hypercorrection, P6) and the explanation answers a question the person already holds. It opens a socratic lesson of kind `lesson` (`sdui.md` v1.11 §11.4: exactly one, first block after the optional opening `heading`). It is **not graded and not shown as right or wrong**: the point is generation, not correctness (P9).

### Anatomy

```
┌ - - - Surface static (fill surface, DASHED border border 1,5 dp, radius md, padding 20 / 16 compact) - - ┐
│ (notebook-pen) Un'idea tua, prima della lezione  [Non è un test]   ui.label inkSoft, icon 20 inkSoft; pill ui.labelS
│ Cosa pensi che succeda se `b` viene modificata           prompt: reading.body ink (NOT reading.question), md inline,
│ dopo `let b = a;`?                                        interactive = false (no tappable terms)
│ Dì cosa ti aspetti, anche a intuito. Non è valutata e    ui.body inkSoft (fixed)
│ non cambia i tuoi livelli: serve a te, per confrontare dopo.
│ ┌──────────────────────────────────────────────────┐
│ │                                                  │     TeachTextField multiline, min 3 lines (>= 96 dp),
│ └──────────────────────────────────────────────────┘     grows to 8 lines, then scrolls; fill surfaceSunken, border 1,5
│                                           0 / 400         ui.bodyS inkSoft; 400 = app constant, not a contract field
│ [ Fissa la previsione ]    Non ne ho idea                primary button 48 dp + text button 48 dp (gap 8)
└──────────────────────────────────────────────────────────┘
```

- The header is **not** the exercise header (no «Risposta aperta», no `pen-line`): it must not look like a graded exercise. It uses a `Surface static` (not `ExerciseCard`).
- **Reads as «not graded, not a test» (issue #57, tablet test: it was taken for a quiz of the next branch).** Fixed app strings and style, no Generator or contract change: (1) label **«Un'idea tua, prima della lezione»** (it replaces «Prima di spiegarti», which repeated the first words of the diagnostic card, a real test, `next-step.md` §3 row 7); (2) a **pill «Non è un test»** next to the label (`ui.labelS`, `inkSoft` on `surfaceSunken` 8,15 / 11,30, radius full, height 24, not interactive; wraps under the label on compact or font scale &gt; 1.3; words, not colour); (3) the fixed line says the guess is not graded and does not touch the levels; (4) **visual distinction from practice**: dashed border (`border`, 1,5 dp, dash 6 dp / gap 4 dp; practice cards have a solid one), icon `notebook-pen` (a note-to-self, not the question mark of a quiz; now in the icon set, no fallback), prompt in `reading.body` instead of `reading.question`, no «Invia»/«Verifica» wording, no verdict colour in any state. Before this the label also implied that the lesson explained something the person had to know; now it says the idea is theirs. Flow context: `socratic-flow.md` §7.
- No «Facoltativo» chip: the block has no `required`; the chip belongs to exercises.
- Field: `reading.body` 17/28 `ink`, autocorrect on, **no placeholder with an example** (it would suggest an answer). Counter and limit behaviour as `open_answer.md` (truncate, 90 % label, «Limite raggiunto»).
- «Fissa la previsione» enabled with ≥ 1 character (trim); reason shown while disabled: «Scrivi cosa ti aspetti, o scegli «Non ne ho idea».»

### States

| State | Appearance | Notes |
|---|---|---|
| **idle / writing** | as above | draft saved per `block.id` (debounce 300 ms), restored |
| **fixed** | field read-only (text `ink` on `surfaceSunken`), buttons gone, one line `ui.label` `inkSoft` «Previsione fissata.» | no icon, no colour, **no verdict, no feedback, no Tutor button**; the text stays visible for the rest of the lesson |
| **skipped** («Non ne ho idea») | field and buttons gone, one line `ui.body` `inkSoft` «Va bene: partiamo da zero.» | counts as done for the gating below; not recorded anywhere |
| **restored** | as fixed/skipped | per `lesson_id` + `block.id` |
| **read-only (lesson completed)** | as fixed/skipped; no field | |

Local only: nothing is sent, nothing is stored on the server, nothing is synchronised between devices (a lesson opened on another device shows the empty state). Not an attempt: it never enters the queue of `lesson.md` §8.1 and never changes the progress bar value (`E` counts required exercises only).

### Gating of «Continua»

**Decided (owner, 2026-11-29):** option b, soft-lock of the first section.

The contract gives the block no `required`, and exercises are the only blocks that block today (`lesson.md` §5). The benefit of a prediction depends on the person actually generating one, and a free skip makes most people skip. Rule (local, no contract change):

- **The app hides the blocks that follow the `prediction` in its section** until a prediction is fixed or «Non ne ho idea» is tapped. The `ContinueBar` of the section is shown locked under the prediction card, line «Per continuare scrivi cosa ti aspetti, anche a intuito, o scegli «Non ne ho idea». Nessuna risposta è sbagliata.» (issue #57: the old line read like a gate on a quiz; the gating itself is unchanged; same soft-lock pattern as `lesson.md` §5; a tap scrolls to the field).
- **Reveal**: on fixing or skipping, the hidden blocks appear **in place** (`feedbackAppear` 200 ms, instant with "riduci animazioni"), with **no scroll jump**. The pressed button disappears, so focus cannot stay on it: **focus moves to the «Previsione fissata.» line** (or, for «Non ne ho idea», to the «Va bene: partiamo da zero.» line; both lines are focusable text). One combined polite announcement «Previsione fissata. Il resto della sezione è ora visibile.» (for skipping: «Va bene: partiamo da zero. Il resto della sezione è ora visibile.»).
- **Hidden means not composed**: the hidden blocks are absent from the composition, hence from the accessibility tree and the Tab order; reading and Tab stop at the locked `ContinueBar`. The context pane (tablet landscape, `lesson.md` §3.3) and the Indice sheet list glossary terms and section titles **only for blocks already shown**, so they never leak what is hidden.
- **The lock does not apply** to a section the person has already passed (local state), to a lesson with `status = completed`, or when the local state is lost (lesson opened on another device, reinstall): then **nothing is hidden** and nothing is locked. The hidden-blocks rule is never applied retroactively to content already seen.
- Rejected: never blocking (most people would skip) and blocking until non-empty text with no skip (junk text and shame, P13).

### Revisiting the prediction

**Decided (owner, 2026-11-29):** option a, one quiet recap row.

In the recap (`lesson.md` §7.1), one quiet row «All'inizio avevi pensato: «…»» (closed `Disclosure`, the text of the prediction, no judgement) so the person can compare it with what the lesson showed. It closes the prediction-observation loop at no server cost. The row appears only for a **fixed** prediction (never for skipped). Position: after «Cosa hai fatto», before «Da rivedere». It adds no job and no contract field.

### Behaviour and accessibility

- Tab order: prompt (read) → field → «Fissa la previsione» → «Non ne ho idea». Ctrl+Enter = «Fissa la previsione».
- Label of the field = the prompt; `contentDescription` «Previsione, modifica testo, N caratteri su 400».
- On fix: focus moves to the «Previsione fissata.» line and one polite announcement «Previsione fissata. Il resto della sezione è ora visibile.» is made (see Gating / Reveal; no second announcement); **no scroll**; no animation beyond the 100 ms control change.
- Contrast: only existing pairs (`ink`/`surface`, `inkSoft`/`surface` 9,35 / 10,08, `inkSoft`/`surfaceSunken` 8,15 / 11,30). The dashed border is `border` (4,08 / 5,16 on `surface`, ≥ 3). TalkBack reads the pill as part of the heading: «Un'idea tua, prima della lezione. Non è un test.»
- Font 200 % and compact width: buttons stack (primary above, text button below, both full width) below 400 dp width or at font scale ≥ 1.3. **Phone portrait with the IME open** (visible height ≈ 400 dp): the card (label, prompt up to 400 characters ≈ 8 lines, field of 3 lines ≈ 96 dp, buttons) is taller than the visible area when the prompt is long; the scroll target when the field gets focus is the field with the last two lines of the prompt above it, the buttons come into view on scroll (the prompt is read before the field is tapped).
- Tablet landscape: the block sits in the 600 dp reading column like any block; nothing in the context pane. **With the IME open** (visible height ≈ 800 − 56 − ~330 ≈ 400 dp) a long prompt (up to 400 characters, ≈ 6-8 lines) plus the field exceeds the visible area: the scroll target when the field gets focus is the field with the last two lines of the prompt above it, as on the phone.
- Old app (catalogue before v1.7): unknown type, `missing_component.md` (a neutral row).

### What the Generator must do and avoid

- **Exactly one**, first block after the optional `heading`, in socratic lessons only. `prompt` 1-2 sentences, ≤ 400 characters.
- Ask for a **prediction about behaviour, a consequence or a choice** that can be reasoned from common sense or earlier knowledge: «Cosa pensi che succeda se…», «Quale dei due casi ti aspetti più…?». The person must be able to answer **before** the lesson introduces its terms (pre-training: the terms come in the explanation, not in the prompt).
- Not a definition («Che cos'è…?»), not a recall question (the topic is new), not a yes/no, not a quiz in disguise (no options in the text), not a trick. No hint and no leading wording («non è vero che…»).
- The **first explanatory paragraph picks the prediction up** ((neutral wording: «Molti si aspettano… In realtà…»; never «ti aspettavi», which presumes what this person wrote)): a guess that never gets a response wastes the effect. The prompt must not say that the prediction "will be checked".
- Short code only as an inline `code` span; a prediction about a longer snippet needs a `code` block **before** it, and the prompt refers to it.
- It has no `skill`, `rubric` or `required`; do not put another exercise in the same section as the prediction.

### Contract status

No contract change. The 400-character limit of the learner's prediction text is a design rule of this spec (not a contract field). Resolved (tech lead, `lessons.md` v1.17): the Generator puts `prediction` only in socratic lessons; the app renders it wherever it appears.
