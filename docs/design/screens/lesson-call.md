# Call bar inside the lesson (voice call with the teacher)

Screen spec for issue #111, resolving Decision #107 of Map #104. Normative source for behaviour: ADR 0026 (§ numbers below refer to it). UI strings are Italian (`design-system.md` §11); prose is English. Tokens come from `tokens.json`; the few new constants are in §12.

## 0. Principles and what is decided

**The lesson stays full screen. The call is a compact bar docked at the bottom, on tablet landscape (expanded, reference 1280 x 800 dp) and on phone (compact) alike.** The teacher guides the lesson in view instead of covering it.

- **No chat panel. No large avatar. No transcript, no captions.** Nothing of the conversation is shown as text (ADR 0026 §8: no transcript is kept). The only conversational signal is the speaking indicator in the bar.
- Why (Sweller, Mayer): the learner's attention belongs to the lesson block the teacher is explaining (spatial contiguity: voice and the block it explains are on the same screen). A panel or an avatar would add a second thing to watch (split attention) and would cover content.
- Signalling only where it matters: the bar is always the same small object; the only highlight in the lesson is the exercise the teacher sent the learner to (§5).
- Spoken questions are never graded (§4). The call has no score, no timer pressure, no streak. Time is shown as information, never as a countdown to beat.
- A call is something the learner started and can leave at any moment: **End call is always visible** (ADR §15), in every state, paused included.

## 1. Where the call starts (entry point)

| Item | Spec |
|---|---|
| Control | Icon button `call` 24 dp in a 48 x 48 target in the lesson `TopBar`, on the right, left of the `cloud-off` indicator and the Index button. `contentDescription` «Chiama il professore». One extra icon; no menu (lesson.md §3: no ⋮) |
| Shown when | the server offers the call (ADR §9). Not offered: control absent (not disabled: nothing to explain to the learner). Offline: shown, tap says «Serve la connessione per chiamare il professore.» (toast, `toastBg`) |
| Lesson states | any lesson, including a `completed` one reopened to re-read. Not during loading or in the error panels of lesson.md §8 |
| While a call runs | the control is hidden (the bar is the control): no second start possible |
| Start position | the teacher starts from the first block of the section currently in view (proposal to the contract, see §15) |

Start flow: tap → (first time) microphone dialog §10 → (only if over the monthly threshold) warning §7 → bar appears in **connecting** state (§4).

## 2. The bar: anatomy

Docked to the bottom edge of the window, above the system navigation inset (`WindowInsets.navigationBars`), full width. Fill `surfaceRaised`, top edge `line` 1 dp (`stroke.hairline`), shadow `raised` (content scrolls under it). The bar slides up 200 ms (`base`, `out`) on start and down 200 ms (`in`) when dismissed; reduced motion: instant.

The bar's content is centered and capped at **912 dp** on expanded (the lesson group width: column 600 + gap 32 + pane 280), so controls align with the content; the fill is full-bleed.

### 2.1 Expanded (>= 840 dp), reference 1280 x 800

```
 1280 dp (fill surfaceRaised, line on top)
┌──────────────────────────────────────────────────────────────────────────────────────────┐
│        ┌──────────────────────── 912 dp content ───────────────────────────────┐        │
│        │ ▂▅▇▅▂   Il professore parla      12:34 / 30:00   [🎤]   [ ☎ Termina ]  │  72 dp │
│        │ 48 dp   ui.bodyL, flex             ui.label tnum  48     48 high, danger│        │
│        └─────────────────────────────────────────────────────────────────────────┘        │
└──────────────────────────────────────────────────────────────────────────────────────────┘
```

Single row, height **72 dp** (12 dp vertical padding + 48 dp controls), gaps `xs` 8 (16 `md` before the time and before the buttons). Left to right: speaking indicator 48, status text (flex, 1-2 lines), elapsed time, Mute, End call.

### 2.2 Compact (< 600 dp), and medium (600-839 dp)

```
 360 dp
┌────────────────────────────────────┐
│ ▂▅▇▅▂  Il professore parla         │  row 1: indicator 40 + status, ui.body, 1-2 lines
│ 12:34 / 30:00      [🎤]  [☎ Termina]│  row 2: 48 dp controls, margin 16
└────────────────────────────────────┘  height >= 96 dp
```

Two rows because the paused text «In pausa: completa l'esercizio» does not fit next to the controls at 360 dp. Padding 8 top, 8 bottom + row gap 4. Medium uses the compact layout with margin 24. Landscape phone (window height < 480 dp) and **soft keyboard open** (the learner is typing an answer): row 1 is hidden, the bar is one 56 dp row (indicator, time, Mute, End call); the state is still carried by the indicator and the live announcements. Status text returns when the keyboard closes.

### 2.3 Parts

| Part | Spec |
|---|---|
| Speaking indicator | §3. 48 dp (expanded), 40 dp (compact), decorative to TalkBack (state is in the status text) |
| Status text | `ui.bodyL` (expanded) / `ui.body` (compact), `ink`, one line, up to 2 at font >= 1.3. Priority: connecting/reconnecting/error > paused > teacher speaking > muted > learner speaking > listening (§3.2). Never truncated with an ellipsis: it wraps |
| Elapsed time | §6. `ui.label`, tabular figures, `ink` |
| Mute | §8. 48 x 48 dp |
| End call | §9. 48 dp high, min width 48 (icon) + label, fill `danger`, text/icon `callEndInk` (§12), radius `md`. Icon `call-end` 20 dp + «Termina». At fontScale >= 1.5 the label stays; the button grows in width and the status text wraps |
| Content inset | the lesson scroll area gets bottom padding = bar height + `blockGap` 24 while the bar is shown (the 96 dp of lesson.md §3 becomes max(96, bar height + 24)), so the last block and the `ContinueBar` are never hidden. The bar height is measured (grows with font scale and with 2-line status text), never hard-coded. On expanded the context pane (lesson.md §3: bottom = viewport - 48) ends 24 dp above the bar. |

## 3. Speaking indicator

### 3.1 Waveform

Five vertical bars, width 4 dp, gap 3 dp, radius `full`, centered in the indicator box; height between 4 dp (silence) and 32 dp (expanded) / 26 dp (compact), driven by the audio level of the active speaker, smoothed, updated at most every 66 ms (about 15 fps; not a 60 fps animation). Bars move around the center line (symmetric), so the shape reads as a voice, not as a loading bar.

| Who | Colour | Where the level comes from |
|---|---|---|
| **Teacher** | `accent` | output level of the agent audio |
| **Learner** | `knowledge` (teal) | microphone input level, only while not muted |

Two colours **and** two other cues, never colour alone: the status text («Il professore parla» / «Stai parlando») and the shape: the teacher's bars sit on a solid `accentSoft` disc, the learner's on a `knowledgeSoft` ring of 2 dp (disc vs ring). Contrast (computed, WCAG relative luminance): `accent` on `surfaceRaised` 7.64 light (on `surface` #FFFFFF) / 8.86 dark; `knowledge` 6.39 light / 8.85 dark; both >= 3:1 non-text.

### 3.2 States of the indicator

| State | Indicator | Status text |
|---|---|---|
| Connecting | spinner 24 dp (`accent`, the only looping animation allowed by design-system §8, always with text) | «Mi collego…» |
| Listening (quiet) | five bars frozen at 4 dp in `inkMuted`, no movement | «Ti ascolto» |
| Teacher speaking | teacher waveform | «Il professore parla» |
| Learner speaking | learner waveform | «Stai parlando» |
| Muted | `mic-off` 24 dp in `inkSoft` on a plain disc | «Microfono spento» |
| Paused | `pause` 24 dp in `inkSoft` | «In pausa: completa l'esercizio» |
| Reconnecting / error | `cloud-off` 24 dp in `warning` | §4 |

Barge-in (ADR §3): when the learner interrupts, the indicator switches from teacher to learner within one update (no fade), text follows. No «interrupted» message.

**Reduced motion** («Riduci animazioni»): no moving bars. The indicator shows a static glyph: `volume-up` (teacher, on the `accentSoft` disc) or `mic` (learner, in the `knowledgeSoft` ring), swapped instantly; the status text is the main signal. The spinner is replaced by the static text «Mi collego…» with a static `progress` glyph.

## 4. Lifecycle states

```mermaid
stateDiagram-v2
  [*] --> Warning: tap call (over threshold)
  [*] --> Connecting: tap call
  Warning --> Connecting: Chiama lo stesso
  Connecting --> Active
  Connecting --> Error: fails
  Active --> Paused: teacher sends to exercise
  Paused --> Active: exercise has final outcome
  Active --> Reconnecting: connection lost
  Paused --> Reconnecting
  Reconnecting --> Active: back
  Reconnecting --> Error: after 20 s
  Active --> Ended: End call / 30 min / silence guard / teacher hangs up
  Paused --> Ended: End call / 10 min guard
  Error --> Connecting: Riprova
  Error --> [*]: Chiudi
  Ended --> [*]: Chiudi
```

| State | Bar content | Notes |
|---|---|---|
| **Connecting** | spinner · «Mi collego…» · time «00:00 / 30:00» · Mute · **End call** | Mute is active (its state is applied when audio starts). Timeout 15 s → Error. The lesson does not scroll yet |
| **Active** | §3 states, time running, Mute, End | The teacher goes through the blocks in order; at each `show_block` the lesson scrolls (§5.1) |
| **Paused** | pause glyph · «In pausa: completa l'esercizio» · time (keeps running, see §15) · Mute **muted by the app, learner can unmute** · End | §5 |
| **Reconnecting** | `cloud-off` · «Connessione persa. Mi ricollego…» · End · Mute | Audio is silent. Up to 20 s; announce Polite once |
| **Error** | bar fill `warningSoft` with `warning` text/icon (5.72 light / 5.62 dark); text «La chiamata si è interrotta.» (or the specific line below); buttons **«Riprova»** (secondary, 48 dp) and **«Chiudi»** (text). No red End call (nothing to end) | The lesson is untouched; exercises answered keep their attempts. «Riprova» starts a new call (counts as a new call) |
| **Ended** | §4.1 | |
| **Mic denied** | §10 | |

Error lines (one at a time): connection fails at start «Non riesco a collegarmi al professore.»; call lost «La chiamata si è interrotta.»; microphone revoked during the call «Il microfono non è disponibile.» + «Apri impostazioni» replacing «Riprova». No technical detail, no blame (design-system §10).

### 4.1 Ended

After End call, the 30-minute limit, the silence guard, the paused guard or a teacher hang-up, the bar becomes a quiet **summary strip** (same position, same height rules, fill `surfaceRaised`), no sound, no auto-dismiss (no time limits, WCAG 2.2.1):

```
Chiamata terminata · 12 min
<reason line, only when not the learner's choice>          [Richiama]  [Chiudi]
```

| Reason | Reason line (`ui.body`, `inkSoft`) |
|---|---|
| Learner ended | none |
| 30-minute limit | «Hai raggiunto il limite di 30 minuti.» |
| Silence guard | «La chiamata è finita perché non rispondevi.» |
| Paused guard | «La chiamata è finita mentre eri in pausa su un esercizio.» |
| Teacher ended (lesson done) | «Il professore ha finito la lezione.» |

Always one more line, `ui.bodyS`: «Le domande a voce non contano nei voti: contano gli esercizi della lezione.» (once per call; it tells the learner where evidence lives, ADR §4-5). No score, no stars, no praise, no comparison with previous calls. «Richiama» opens the start flow again (§1); «Chiudi» removes the strip (slide down 200 ms) and the bottom inset. The lesson view stays where it is; exercises answered during the call show as in any lesson. Focus is not forced onto «Chiudi»: it goes to the strip title.

## 5. Paused on an exercise

When the teacher sends the learner to an exercise (`start_exercise`, ADR §6):

1. **Scroll.** The lesson scrolls to the exercise block, 300 ms `out` (`sectionReveal` timing; instant with reduced motion), block top 24 dp below the TopBar. If the section is still locked/not revealed, it is revealed first with the normal reveal of lesson.md §4. If the block is taller than the free viewport (viewport - TopBar - bar), the block top is aligned and the rest is reached by normal scrolling.
2. **Highlight.** A closed ring around the exercise block: 2 dp (`stroke.selected`) `accent`, radius `md` + 4 dp, drawn **outside** the block (4 dp gap, in the margin), so **nothing reflows**. No fill (the fill stays free for the user's own highlights, as in lesson-audio §2). The ring is not the only signal: bar text, pause glyph and the block's `stateDescription` «Esercizio della chiamata: tocca a te». Contrast: `accent` vs `bg` 7.32 light; dark >= 3:1.
3. **Bar.** Text «In pausa: completa l'esercizio» (ui.body; wraps), pause glyph, mic muted (§8), End call still red and visible, time still shown.
4. **Focus.** Accessibility focus moves to the exercise block (once, at the pause) and a Polite announcement says «In pausa: completa l'esercizio».
5. **Allowed.** The learner does the exercise normally (check, retry, Socratic follow-ups of an `open_answer` included): same attempt, same grading (ADR §5). The learner can scroll away, read, highlight, use the Index; the ring stays on the block and the status text is not a button. To return, the learner scrolls; there is **no** «torna all'esercizio» button in v1 (see §15 for an optional one). `ContinueBar` keeps its normal rules.
6. **Read-aloud** is unavailable (§11).
7. **Resume.** When the exercise has its **final outcome** (checked; for `open_answer` after grading and all follow-ups) the ring fades out 200 ms (`base`; instant with reduced motion), the bar shows «Il professore commenta il tuo risultato…» with the teacher indicator in the quiet state (no spinner), and returns to §3 states as soon as the teacher speaks. The mic returns to the state the learner had before the pause (§8). The teacher then resumes with the next block and the lesson scrolls to it.
8. **Paused guard** (10 min, ADR §13): when the teacher asks if the learner wants to go on, the bar shows the teacher waveform and text «Il professore ti chiede se vuoi continuare»; the mic is unmuted for the answer (the app does this itself; the mute button reflects it). Silence → the call ends (§4.1).
9. **End call while paused:** hangs up at once; the ring disappears; the exercise stays open and answerable as in any lesson.

### 5.1 Scroll while the teacher explains (Active)

At each `show_block` the lesson scrolls so the block top sits 24 dp below the TopBar (300 ms `out`). **No highlight, no mark** on the explained block: the read-aloud bar (lesson-audio §2, 4 dp `accent` bar at the left margin) is not used by the call, and a second highlight would compete with the exercise ring (signalling only for what needs action). The scroll always happens: the learner's own gesture stops an animation in progress and the next `show_block` scrolls again. Reason: the teacher leads (ADR §2); a «go to block» button would be a control that competes with the voice.

## 6. Elapsed time and the 30-minute limit

| Item | Spec |
|---|---|
| Format | `mm:ss`, always two digits: «12:34 / 30:00». Compact and expanded alike. Updates each second visually |
| Near the limit | from **25:00** the part «/ 30:00» is replaced by the pill «Restano 5 min» (fill `warningSoft`, text `warning`, `ui.labelS`, radius `full`); from **29:00** «Ultimo minuto». Calm wording, no countdown seconds, no red, no shake. Each change announced once (Polite): «Restano 5 minuti», «Ultimo minuto» |
| At the limit | the teacher says goodbye and hangs up (ADR §10); the indicator shows the teacher waveform, then the Ended strip with the limit line. No overtime offered |
| Scope | counts from the moment the call is connected (not from the tap) |
| TalkBack | the time node has `contentDescription` «Tempo di chiamata 12 minuti e 34 secondi, limite 30 minuti», refreshed only at each full minute (a node that changes every second is read again and again) |

## 7. Monthly minutes warning (before starting, non-blocking)

ADR §11: above the monthly per-user threshold the app warns before starting; the warning **never prevents** the call. ADR 0026 decides nothing about "minutes fully exhausted": there is no blocking state (see §15).

| Item | Spec |
|---|---|
| When | on tap of the call control, only if the user's minutes of this month are over the threshold; below it nothing is shown (no counters, no usage meter: no anxiety) |
| Form | `ConfirmDialog` family (base-components §8; 360 dp, 480 dp on expanded). Not a toast and not a banner: it must be read before the microphone goes live (feedback before an irreversible cost) |
| Title | «Hai già parlato molto questo mese» |
| Body | «Questo mese hai usato {n} minuti di chiamata, oltre la soglia prevista. Puoi chiamare lo stesso: non ti blocco.» (`plurals`: «1 minuto», «n minuti») |
| Actions | «Non ora» (text) · «Chiama lo stesso» (primary, `accent`). Initial focus on «Chiama lo stesso» (the call is allowed; the owner asked for a warning, not a gate). Back/outside tap = «Non ora» |
| After | «Chiama lo stesso» → connecting. No more warnings in the same lesson session after the first one is accepted |
| Not shown | during the call (the bar stays quiet), nor at its end |

The count is not shown anywhere else. The backend must expose «minutes this month» and «over threshold» (proposal in §15).

## 8. Mute

| State | Visual | `stateDescription` |
|---|---|---|
| Mic on | 48 x 48 button, fill `surface`, border `border` 1.5 dp, icon `mic` 24 dp `ink` | «Microfono acceso» |
| Muted (by learner) | fill `warningSoft`, border `warning` 2 dp, icon `mic-off`; indicator shows `mic-off` too | «Microfono spento» |
| Muted by the app (pause) | same visual as muted by learner | «Microfono spento per la pausa» |
| Pressed | fill `surfacePressed` (100 ms) | |
| Focus | ring 3 dp `focus`, offset 2 | |
| Disabled | never: during Connecting it is active (the choice applies when audio starts); during Error/Ended it is absent | |

Rules. Label for TalkBack «Microfono», role `Role.Switch`-like toggle (`toggleable`). Muting while the teacher speaks does not stop the teacher. When the app mutes for a pause (ADR §6) it remembers the learner's own choice: **on resume the mic returns to what the learner had chosen before the pause**; if the learner unmuted during the pause it stays unmuted. Contrast: `warning` on `warningSoft` 5.72 light / 5.62 dark; `border` on `surface` 4.08 light / 4.53 dark (non-text >= 3:1).

## 9. End call

- Red button, icon `call-end` + «Termina», 48 dp high. Accessible name «Termina la chiamata». Fill `danger` #A8322B light / #FFB4A9 dark, text and icon `callEndInk` (#FFFFFF light / #690005 dark): **6.65 light / 7.71 dark** (text), button vs bar >= 3:1 (6.65 / 8.89). Red is the one sanctioned use of `danger` for an action: it marks the exit, not a mistake of the learner.
- Always present in Connecting, Active, Paused, Reconnecting (ADR §15). Gap from Mute >= 8 dp (accidental taps), on expanded 16 dp.
- **No confirmation dialog.** Decision: ending a call is cheap and reversible (the call can be started again; nothing is lost: no transcript, no grading depends on it), while a confirmation adds a second step to the one action the learner must always reach quickly (ADR §14-15, the microphone is live; a hard-to-find or two-step exit is a trust problem). The risk of a mistaken tap is lowered by the 8-16 dp gap from Mute and by the Ended strip with «Richiama». Owner to confirm (§15).
- Ending is instant: audio stops at tap; the bar goes to Ended. The Android notification «Termina chiamata» (ADR §14) does the same.

## 10. Microphone permission and first use

Reuse the pattern of `components/dictation.md` §8 (`RECORD_AUDIO`), same dialog family, same flags; dialogs open from the start flow, before the bar appears.

1. **First call ever** (flag per device; separate from the dictation flag, because the use is different): dialog «Chiamare il professore» / «Per parlare con il professore, l'app usa il microfono mentre la chiamata è attiva. La tua voce e il testo della lezione vengono inviati a ElevenLabs, un servizio esterno. Il microfono è acceso solo durante la chiamata e vedi sempre la barra in basso.» / «Non ora» · «Continua» → system dialog. (Wording on external audio pending the owner's decision on the 0024 §5 notice; see §15.) If the dictation flag is already set, the call dialog is still shown once.
2. **Denied once:** «Serve il microfono» / «Senza il permesso per il microfono non posso chiamare il professore. Puoi leggere la lezione e fare gli esercizi come sempre.» / «Non ora» · «Consenti».
3. **Denied permanently:** «Microfono disattivato» / «Hai disattivato il permesso per il microfono. Per chiamare il professore, riattivalo nelle impostazioni di sistema.» / «Annulla» · «Apri impostazioni». On return nothing starts by itself: the learner taps the call control again. The control stays visible.
4. In all denial cases **no bar appears**. Revoked during a call → Error state (§4).

## 11. Read-aloud during a call

Read-aloud (lesson-audio §1-3) and the call both produce voice: they never play together. **Starting a call stops read-aloud** (block and continuous reading) and removes its `accent` bar. While a call runs, the «Ascolta» controls keep their place (no layout jump) and show the disabled style with the reason: tap shows a toast «Durante la chiamata la lettura ad alta voce è sospesa.» (not a mute button). After the call the controls are normal; reading does not resume by itself. Dictation (mic buttons in free-text fields) is also unavailable during a call (the microphone is held by the call): the `DictationButton` shows the same pattern with «Durante la chiamata non puoi dettare.» The learner types the answer.

## 12. Constants (new; tokens not in `tokens.json`)

| Constant | Value |
|---|---|
| `callBar.heightExpanded` | 72 dp |
| `callBar.heightCompactMin` | 96 dp (single-row mode 56 dp) |
| `callBar.contentMaxWidth` | 912 dp (= column + `contextPaneGap` + `contextPaneWidth`) |
| `callBar.indicatorSize` | 48 dp expanded / 40 dp compact |
| `callBar.wave` | 5 bars, 4 dp wide, 3 dp gap, 4 dp min, 32/26 dp max, update <= 66 ms |
| `callBar.endButtonHeight` | 48 dp |
| `callBar.buttonGap` | 8 dp compact / 16 dp expanded |
| `callBar.callEndInk` | light #FFFFFF, dark #690005 |
| `callBar.nearLimitAt` / `lastMinuteAt` / `limit` | 25:00 / 29:00 / 30:00 |
| `callBar.connectTimeout` / `reconnectTimeout` | 15 s / 20 s |
| `callBar.exerciseRing` | 2 dp `accent`, outside offset 4 dp, radius md + 4 |
| `callBar.contentBottomInset` | bar height + `blockGap` 24 |
| Icons (new in the set) | `call`, `call-end`, `pause`, `mic-off`, `volume-up` |

## 13. Accessibility

- **Live regions.** One hidden Polite live region carries lifecycle announcements only: «Chiamata avviata», «In pausa: completa l'esercizio», «Chiamata ripresa», «Connessione persa», «Restano 5 minuti», «Ultimo minuto», «Chiamata terminata». The speaking indicator and the elapsed time are **never** live regions: TalkBack speaking over the teacher's voice for each turn would make the call unusable. Status text node: not live; its text is available by focus.
- **Targets.** All controls >= 48 x 48 dp, >= 8 dp apart. The bar itself is not a focus trap and does not take focus when it appears (focus stays where it was, except the single move to the exercise at a pause).
- **Order.** Status text, time, Mute, End call (reading order = visual order). Heading role not used.
- **Names.** «Microfono» (toggle with state), «Termina la chiamata», «Chiama il professore».
- **Font 200 %.** Status wraps, the bar grows (measured height); at fontScale >= 1.5 on compact the time and the buttons may wrap to two lines: End call keeps priority at the right/bottom, never clipped.
- **Colour.** No meaning by colour alone (§3.1, §8, §9, §5). Contrast values computed in this file: all >= 4.5:1 for text, >= 3:1 for non-text.
- **Reduced motion.** §3.2. No animated scroll, no slide of the bar, no moving waveform, no pulsing ring. Nothing flashes.
- **Audio.** The call respects audio focus: phone call or other app taking focus → Reconnecting-style quiet state with «La chiamata è in pausa perché un'altra app usa l'audio.»; the learner decides whether to resume or end.
- **Hearing.** Learners who cannot hear get no transcript in v1 (privacy, ADR §8): the call is not a required path; the lesson works fully without it. Stated in Open.

## 14. Notes for android-dev

- Bar = a composable at the bottom of the lesson `Scaffold` `bottomBar`; content padding from the measured bar height (`onSizeChanged`), also for the context pane. Use `imePadding` so the bar sits above the keyboard.
- Run the call in a foreground service of type `microphone` with the ongoing notification and the «Termina chiamata» action (ADR §14); the bar and the notification share one state source. Request `RECORD_AUDIO` with the dictation flow (§10).
- Waveform: draw on a `Canvas`, sample levels off the main thread, throttle to ~15 fps, no recomposition per sample. Reduced motion: `ANIMATOR_DURATION_SCALE == 0` → static glyph.
- Exercise ring: draw with `drawBehind`/outline outside the block bounds so no layout changes. The pause event comes from the `start_exercise` tool; the end of the pause from the final outcome (attempt queue + `LessonView.attempts`, lesson.md §8.1).
- Time counts from audio connected; refresh the `contentDescription` at each full minute only.
- End call: no dialog; stop audio, close the service, call the end endpoint, show §4.1.

## 15. Open (for the tech lead / owner)

1. **End call without confirmation** (§9): my decision, justified; owner to confirm.
2. **Pre-start warning as a dialog** (§7): «non-blocking» is read as «never prevents the call»; a dialog costs one tap. Alternative: no dialog, a one-line notice in the Connecting state. Owner to choose.
3. **Teacher name and call wording**: «professore» is a placeholder (design-system §11 has no term for the teacher); «Chiama il professore» and «Il professore parla» to be validated, and the term added to §11.
4. **Does paused time count toward the 30 minutes?** ADR §10 does not say; this spec shows one running clock (counts it). Contract to decide.
5. **Start position** (§1): from the section in view. Proposal for contract #110: `start` accepts the current block id.
6. **Usage figures**: the backend must give «minutes this month» and «threshold exceeded» to the app (proposal to #110/#112). No design for «minutes fully exhausted»: ADR §11 never blocks. If the owner later wants a hard limit, a new design is needed.
7. **Notice that audio leaves the home server** (ADR open point): text in §10 assumes it is shown at first call; to change if the ADR decides otherwise.
8. **Mic state at the paused guard** (§5.8): the app must unmute for the teacher's «do you want to go on?»; contract to say so.
9. **Optional «Torna all'esercizio» control** when the learner scrolls away during a pause: not in v1; to add if the prototype (#109) shows learners lose the block.
10. **No transcript for deaf and hard-of-hearing learners**: consequence of ADR §8; the call is optional, so the lesson stays accessible. Revisit only with an ADR change.
11. Result of the prototype (#109) on latency and barge-in may change the connecting/reconnecting timings of §12.
