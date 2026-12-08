# Dictation (speech to text) in free-text fields

> GitHub issue #10. Not an SDUI block: a control that lives inside the free-text fields of the app. Extends `base-components.md` §2 (`TeachTextField`), §12 (`ChatComposer`), `open_answer.md` and `screens/settings.md`. Cross-references `screens/lesson-audio.md` (read-aloud). Tablet landscape first, then compact. UI copy is Italian (app strings); the rest of this file is English.
> Already decided by the owner (not reopened here): transcription on the home server; tap to start, tap to stop, max 120 s with auto-stop; the text is inserted at the cursor; mic only in free-text fields; hidden if the server says dictation is unavailable or the user turned it off.

## 0. Didactic purpose and principles

- **Dictation lowers the cost of producing text, not the effort of recalling.** In an open answer or a chat reply the learner still has to retrieve and formulate from memory (Bjork); speaking is often easier than typing on a tablet and favours longer, more complete explanations (self-explanation). So the mic is available in `open_answer` on equal terms with the keyboard. It adds no cue and no hint.
- **The learner stays the author.** The dictated text is inserted, never sent: no auto-send in chat, no auto-submit of an answer. The caret is placed after it so the learner rereads and corrects (the transcript is a draft; an open answer is graded on it).
- **One thing at a time (Sweller).** While recording, the interface says only what matters: that it is recording, for how long, and how to stop or discard. No sounds, no animation that pulls the eye, no new dialogs once the permission is granted.
- **Quiet when idle.** One icon, `inkSoft`, 48 dp. No label, no badge, no tooltip pop-up (long-press shows the name). A control that is always shouting is noise (coherence, Mayer).
- **Errors are never the learner's fault and never lose work** (feedback principle): the recording is kept for a retry, the typed text is untouched, the wording is calm (`warning`/`info`, never `danger`).
- **Privacy is said in plain words once**, at first use (§8) and in Settings (§11): the audio goes to the home server, or to ElevenLabs when that is the effective engine (§11.1).

## 1. The control: `DictationButton`

| Aspect | Value |
|---|---|
| Icon | Lucide `mic` 24 dp, stroke 1,75 dp, `inkSoft` (idle). Recording: `square` 20 dp `accent`. No new icon set |
| Visible shape | no fill at rest; pressed fill `surfacePressed`, shape `full` (circle 40 dp inside the 48 dp target); focus ring 3 dp `focus`, offset 2 dp |
| Touch target | **48 × 48 dp**, always, inside the field's border (the field's own 12 dp padding does not shrink it) |
| Hover/long-press | tooltip «Detta con la voce» (long-press, 4 s) |
| Shortcut (hardware keyboard) | **Ctrl+Maiusc+M** toggles dictation in the focused field; **Esc** while recording = «Annulla» (§3), it does not close a dialog on the same keypress |
| Contrast | `inkSoft` on `surface` 9,35:1 light / 10,08:1 dark; on `surfaceSunken` 8,15 / 11,30. `accent` on `accentSoft` 6,19 / 6,49; on `surface` 7,64 / 10,09. Field border `border` on `surface` 4,08 / 5,16 (all ≥ 3:1 for UI components, ≥ 4,5:1 for the icon). All existing roles; no new colour tokens |

The button is **opt-in per field**: `TeachTextField(dictation = DictationConfig(...))`, default off, so a secret or short field can never get a mic by forgetting a flag. Hard rules enforced in code, whatever the caller passes: no mic when `keyboardType` is Password/Uri/Number/Email, when `visualTransformation` is not None, in the fill-in-the-blank gaps, and in the token/URL/password fields of Login and Settings.

### 1.1 Placement by field type

The mic sits **inside the field border, at the bottom-end corner**, 48 dp wide, always right of the text and left of anything that was already in the trailing slot. The text area reserves its width (padding-end 48 dp) so text never runs under it. Bottom-end for every multi-line field (same place as `Invia` in chat, reachable by the thumb on a tablet held in landscape, does not jump as the field grows to the top). Single-line fields: the field is 48 dp tall, so the mic fills the right end.

| Field | Where | Detail |
|---|---|---|
| **ChatComposer** | inside the field, bottom-end; `Invia` stays outside to the right (8 dp gap) | `[ text …            (mic) ] [ ➤ ]`. The mic is the quiet icon, `Invia` the filled `accent` circle: different place, different weight, never confused. **No send/mic swap** (a button that changes meaning with the text moves the target under the thumb and prevents "dictate after a few typed words"). At 360 dp the text column is 224 dp (360 − 32 margins − 48 send − 8 gap − 48 mic): acceptable, grows in height first |
| **OpenAnswerBlock** | inside the multi-line field (min 4 lines), bottom-end, above nothing else; the counter `0 / 600` stays below the field, right-aligned, and the recording strip (§3) sits between field and counter | applies to every `purpose` (practice, diagnostic, surprise_check, assessment, integrated, follow-up turns) and to `prediction` if it reuses this field. In assessment lessons nothing changes: dictating is not a hint |
| **TeachTextField** (multi-line / free text) | inside, bottom-end; **mic left of the existing `trailing`** (trailing keeps its place at the far end, e.g. clear button), the text area reserves 48 + 48 dp | if the field would leave < 120 dp of text width (narrow card, font 200%), the mic moves out of the field to the row below, end-aligned, same 48 dp button, where the strip appears. Android-dev: list the current callers that use `trailing` and check none is a masked field |
| **TeachInputDialog** | **excluded: short name fields** (folder/topic names, 80/120 chars). No mic in `InputDialog` | the hard rule "short fields get no mic" applies |

The mic is visible always, not only on focus (touch has no hover; a hidden control is not discovered). Tapping it on an unfocused field focuses that field first (caret = last known position, or end of text if never focused).

**Only one dictation at a time in the whole app.** While one field records or transcribes, every other `DictationButton` is disabled (`disabledInk`, `enabled = false`, state «Un'altra dettatura è in corso»).

## 2. States at a glance

| State | Mic button | Strip below the field | Field | Primary action of the host (Invia, Crea…) |
|---|---|---|---|---|
| **idle** | `mic` `inkSoft` | none | editable | normal rules of the host |
| **requesting permission** | `mic`, pressed | none | editable | normal |
| **recording** | `square` `accent`, fill `accentSoft`, border `accent` 2 dp, circle | recording strip (§3) | editable-looking but **read-only** (IME hidden) | disabled |
| **transcribing** | `mic` disabled (`disabledInk`), `busy` | transcribing strip (§4) | **read-only** (looks normal, text `ink`) | disabled |
| **inserted** | back to idle | none (optional info line, §5) | editable, caret after the new text | normal |
| **error** | back to idle (enabled) | notice (§7) | editable, text intact | normal |
| **disabled** (another field is busy, or host disabled) | `mic` `disabledInk` | none | per host | per host |
| **hidden** | not composed | none | per host | per host |

Hidden means not composed at all and the field reflows as if it never had the 48 dp (no empty gap): when dictation is unavailable on the server, or the Settings switch is off, or the field is on the forbidden list (§1).

## 3. Recording

```
┌─────────────────────────────────────────┐
│ Il testo scritto finora …               │
│                                    (■)  │  ← mic becomes stop: accentSoft circle, accent border, square icon
└─────────────────────────────────────────┘
 ▂▅▇▅▂  Sto registrando · 0:23 / 2:00      [ Annulla ]      ← RecordingStrip, 48 dp, between field and counter
```

- **Start**: one tap. Order: (1) permission OK (§8); (2) stop any read-aloud (§9) and take transient audio focus; (3) hide the IME (the learner is speaking, the room is needed; the field keeps focus and caret; the IME is **not** reopened at the end, the learner taps the field to type); (4) start the recorder; (5) short haptic tick (`HapticFeedbackType.ContextClick`, only if system haptics are on). No start sound.
- **Stop affordance**: the same button, same place (muscle memory: tap to start, tap again to stop), now `square` in `accent` inside an `accentSoft` circle with a 2 dp `accent` border. The change is of **shape and text**, not only of colour. The strip says «Sto registrando» in words.
- **Strip** (`RecordingStrip`): height min 48 dp, full field width, no fill, margin 4 dp above, `ui.label` `ink`.
  - Level indicator (optional but specified): 5 vertical bars 4 dp wide, 4 dp gap, height 4 to 20 dp following the input level, `accent`, update ≤ 10 Hz, smoothed. It tells the learner the mic hears them (feedback). With reduced motion: replaced by a static filled `circle` 8 dp `accent`.
  - Time: «0:23 / 2:00», `ui.label` tabular figures, `ink`. From **1:45** the text becomes «Restano 15 s» (then 14, 13…) with a `clock` icon 16 dp, still `ink` (no red, no flashing).
  - «Annulla»: text button, `ui.label` `accent`, 48 dp high, at the end. Discards the audio, nothing is uploaded, nothing inserted. No confirmation (a recording is cheap to redo).
  - Silence hint: if the input level stays below the noise floor for 6 s, the label changes to «Non sento niente. Controlla il microfono.» with `info` icon 16 dp; it clears when sound returns. Non-blocking.
- **Stop with the button**: the recording ends and goes to *transcribing* (§4). A recording shorter than 1 s is not uploaded: notice «Non ho sentito niente…» (§7).
- **Limit**: at 120 s the app stops by itself, same flow as a manual stop, with a short double haptic tick. The info line after the insertion says why (§5). There is no spoken announcement (§6).
- **Interruptions**: incoming call, other app takes the mic, audio focus lost → the recording stops as at the limit and what was captured (≥ 1 s) goes to transcription; nothing is silently lost. The same holds for a recorder failure: whatever was captured up to that point is transcribed.
- **Field leaves the screen** (e.g. scrolled out of view in a lesson) **while recording**: the recording is cancelled and the audio discarded. **While transcribing**: the transcription continues; the text is inserted at the captured point when the field returns, otherwise (screen gone) the «left screen» notice below is shown and the text is dropped.
- **Leaving** (ON_STOP / app in background, screen off, navigating to another screen or tab, Back): recording stops **at once and the audio is discarded**. The app never records in the background. If the screen is still alive when the learner comes back, an `info` notice shows once: «Ho interrotto la registrazione perché hai lasciato la schermata.» Rotation, window-class change, split-screen resize, keyboard attach/detach: **not** an interruption (the recorder lives in the ViewModel and the strip continues). Losing field focus because the learner taps elsewhere on the same screen does not stop it.

## 4. Transcribing

- Strip: `progress` spinner 24 dp (`accent`, static arc if reduced motion), text «Sto trascrivendo…» `ui.label` `ink`, «Annulla» at the end (aborts the request and discards the audio).
- After 8 s the text becomes «Ci sta mettendo più del solito…» (same pattern as `open_answer` evaluation). The client gives up at 150 s (CPU engine on the home server) → timeout notice (§7).
- **The field is read-only** (not greyed: text stays `ink`, border `border`). Why: the insertion point is captured when the recording stops; typing while the server works would move the text under that point and either corrupt the sentence or insert in the wrong place. Typical wait is a few seconds. `semantics.busy = true`, IME hidden. The host's primary action stays disabled (Send/Submit/Create), so a half-dictated message cannot go out.
- The audio stays only in memory for a retry (§7) and is dropped on success, cancel, process death, or when the field leaves the screen **during recording**. If the field leaves during transcribing, the audio and request continue (see §3 "Field leaves the screen"). Never written to disk.

## 5. Inserted

Insertion point = the selection captured **when the recording stopped** (not when it started: the learner may have moved the caret while speaking). A non-empty selection is replaced.

| Rule | Behaviour |
|---|---|
| Text | trim the server text; collapse runs of spaces; in single-line fields turn line breaks into spaces. Do not change case or punctuation (the engine decides; the learner edits) |
| Space before | add one space if there is a character before the insertion point that is not whitespace and not an opening mark `( [ « “ " ' ` and the text does not start with `. , ; : ! ? ) » ”` |
| Space after | add one space if there is a character after the insertion point that is a letter or digit. **No trailing space when inserting at the end of the field** (cleaner text, exact counters; a second dictation adds the leading space by the rule above) |
| Caret | collapsed, **right after the inserted text** (after the added space if any). The field keeps focus; the IME stays closed (§3) |
| Limits | open answer (`max_chars` filter): the text is cut at the last word that fits and the info line says «Ho inserito solo la parte che entra nel limite.». Chat (8000, no truncation of pasted/dictated text): inserted whole; the existing over-limit error applies |
| Undo | the whole insertion is **one** undo step (Ctrl+Z on hardware keyboard, IME undo) |
| Signalling | the inserted range has an `accentSoft` background for 2 s, then it is removed (a static change, no animation; with reduced motion identical). It shows the learner what arrived so they can reread. It is not the user's highlighter (that exists only on lesson text, never in a field) |
| Info line | normally none. After a limit stop: `info` notice «Ho inserito i primi 2 minuti. Per continuare, tocca di nuovo il microfono.»; after a truncation: the line above. Dismissed on the next edit, record or after navigating away |
| Haptic | one soft tick (`Confirm`) |
| Never | auto-send, auto-submit, auto-grade, auto-capitalise, auto-reopen the IME |

## 6. Accessibility

- **TalkBack voice would be picked up by the microphone.** So while recording there are **no spoken announcements and no live regions** updating: the strip is visual plus haptics (start tick, 1:45 double tick, stop tick). Spoken feedback comes **after** the recording ends. Android-dev: verify on device that the start announcement of the button (state change) is not captured; if it is, delay the recorder start by 600 ms for TalkBack users or discard the first 600 ms of audio.
- Names and states (Italian):

| State | `contentDescription` | `stateDescription` / role |
|---|---|---|
| idle | «Detta con la voce» | role Button |
| recording | «Ferma e inserisci il testo» | «Registrazione in corso» (set once, not updated per second) |
| transcribing | «Detta con la voce» | «Trascrizione in corso», disabled, busy |
| disabled by another field | «Detta con la voce» | «Un'altra dettatura è in corso» |

- Strip: grouped as one node «Registrazione in corso, {m:ss} di 2 minuti» read only if the learner focuses it by touch; «Annulla» is a separate focusable button. In the transcribing strip: «Trascrizione in corso».
- After insertion: polite announcement «Testo inserito: {first 200 chars}» (adds «e altro» if longer). After errors: the notice is a live region Polite (recording is over, so it does not leak into audio). After cancel: «Registrazione annullata».
- **Reduced motion** (system animator scale 0 or the app setting): level bars → static dot, spinner → static arc with the words, notice and strip appear instantly, no 2 s highlight fade (it is already a step change).
- **Not colour alone**: recording = `square` icon + the words «Sto registrando» + the timer; errors = icon + words; the 2 s inserted range is also announced.
- Font scaling to 200%: strip and notice wrap, `Annulla`/actions go below the text on their own line (`> 1.3`), targets stay 48 dp, min heights never fixed.
- Focus order: field → mic → (strip actions) → host's primary action. Hardware keyboard: Tab reaches the mic, Space/Enter toggles, Ctrl+Maiusc+M, Esc cancels (§1).
- Light and dark: only existing roles, contrasts listed in §1.

## 7. Errors and notices

All notices use the `StatusPanel` compact form (icon + one body, no title), directly under the field in the strip's place, `liveRegion = Polite`, appear with `feedbackAppear` (instant with reduced motion). Variant `warning` for failures with a retry, `info` for neutral outcomes. **Never `danger`**: a failed transcription is not a mistake of the learner. The typed text is never touched. Actions are 48 dp text buttons in the notice. A notice disappears on the next record, the next edit of the field or leaving the screen; there is no timer (the learner may be reading something else).

| Situation | Variant · icon | Body (Italian) | Actions |
|---|---|---|---|
| Nothing recognised (silence, < 1 s, empty result) | `info` · `info` | «Non ho capito niente. Riprova parlando più vicino al microfono.» | none (tap the mic) |
| Network (offline, DNS, refused, connection lost) | `warning` · `cloud-off` | «Non riesco a raggiungere il server. La registrazione è ancora qui.» | «Riprova» · «Scarta» |
| Timeout (150 s) | `warning` · `clock` | «La trascrizione sta impiegando troppo. La registrazione è ancora qui.» | «Riprova» · «Scarta» |
| Engine unavailable (server answers 503 / engine down) | `warning` · `alert-circle` | «La trascrizione non è disponibile in questo momento. La registrazione è ancora qui.» | «Riprova» · «Scarta» |
| Other server error (5xx, 4xx) | `warning` · `alert-circle` | «Non sono riuscito a trascrivere. La registrazione è ancora qui.» | «Riprova» · «Scarta» |
| Dictation became unavailable (server now reports it so; the app re-reads the capability after any engine error) | `info` · `info` | «La dettatura non è più disponibile sul server.» | none; the mic is then hidden |
| Limit reached | `info` · `info` | see §5 (shown after the text is inserted) | none |
| Mic in use by another app / recorder failed to start | `warning` · `mic-off` (new Lucide icon) | «Il microfono è occupato da un'altra app. Chiudila e riprova.» | none |
| Recording interrupted by leaving the screen | `info` · `info` | «Ho interrotto la registrazione perché hai lasciato la schermata.» | none |
| Permission denied (first time, not permanent) | none: back to idle, the next tap shows the rationale again (§8) | | |
| Permission denied permanently | dialog (§8), not a notice | | |

- «Riprova» re-uploads the **same** audio, goes back to *transcribing* with the same insertion point (the caret position captured at stop; if the text changed meanwhile it clamps to the end of the field). «Scarta» deletes the audio. A new recording also discards the pending audio. Only one retry buffer at a time.
- Offline: no queue and no later insertion (the insertion point would be meaningless): retry is manual.

## 8. First use and permission (`RECORD_AUDIO`)

1. **First tap ever on any mic** (flag per device, saved locally): in-context dialog before the system prompt, `ConfirmDialog` family (§8 of base-components, 360/480 dp, focus on «Non ora»):
   - Title: «Scrivere con la voce»
   - Body: «Per trasformare la tua voce in testo, l'app registra l'audio dal microfono e lo invia al tuo server di casa. Registra solo mentre vedi il contatore, e per un massimo di 2 minuti. L'audio non viene conservato dopo la trascrizione.»
   - **Effective engine external** (§11.1): body instead «Per trasformare la tua voce in testo, l'app registra l'audio dal microfono e lo invia a ElevenLabs, un servizio esterno, che può conservarlo secondo le proprie regole. Registra solo mentre vedi il contatore, e per un massimo di 2 minuti. Puoi cambiare motore in Impostazioni › Dettatura.» (no «non viene conservato»: it would be false). The flag is the same one; if the learner first used the local engine and later switches to the cloud, Settings §11.1 carries the notice, no second dialog.
   - Actions: «Non ora» (text) · «Continua» (primary) → system permission dialog. «Non ora» closes with no flag change (it will show again next time).
2. **Denied once** (system says rationale should be shown): next tap shows a dialog «Serve il microfono» / «Senza il permesso per il microfono non posso registrare la tua voce. Puoi scrivere con la tastiera, come sempre.» / «Non ora» · «Consenti» (asks again).
3. **Denied permanently** (system dialog no longer appears): tap shows «Microfono disattivato» / «Hai disattivato il permesso per il microfono. Per usare la dettatura, riattivalo nelle impostazioni di sistema.» / «Annulla» · «Apri impostazioni» (opens the app's system settings). On return nothing starts by itself: the learner taps the mic again. The icon stays `mic` (permission is not "unavailable"; a vanished control would be a mystery).
4. If permission was granted, later taps start at once (no dialog, no extra confirmation).
5. After the first grant the flag is never shown again. Revoked later in system settings → case 3.

## 9. Read-aloud playback (`lesson-audio.md`)

- Starting a recording **stops any read-aloud immediately**, block or continuous («Ascolta la lezione»), exactly as starting another block would (audio contract §6): the app must not hear itself and the learner cannot listen and speak at once. The stop is silent: the `AudioStrip` leaves with its normal `fast` exit, no toast. Playback is **never resumed automatically** (the learner chose to answer; resuming would pull them away from the answer).
- While recording or transcribing, every «Ascolta» control and the TopBar `volume-2` are disabled (`inkSoft` icon, state «In registrazione»; not `disabledInk`, same rule as in `lesson-audio.md` §1), so tapping them cannot start audio over the microphone. They re-enable when the dictation ends.
- The recorder holds transient audio focus (`AUDIOFOCUS_GAIN_TRANSIENT`) so music from other apps pauses and resumes by itself.
- The «Prova» voice samples in Settings are not reachable while recording (different screen: leaving the screen already stopped it).

## 10. Content edge cases

- Several free-text fields on one screen (lesson with 3 open answers): the mic belongs to its own field; the strip appears under that field; others are disabled until it ends (§1).
- Dictating in a different language from the setting: the engine may translate or fail; not handled specially. Setting «Automatica» is the safe default.
- Very quiet or noisy rooms: only the silence hint (§3) and the «Non ho capito niente» notice.
- Text with numbers, code, symbols: whatever the engine returns; the learner edits. Do not offer dictation in code or `fill_blank` (§1).
- Multi-window: the focused app is the one that records; the other window's mic buttons are unaffected until they start.

## 11. Settings: group «Dettatura»

Position in `settings.md`: **right after «Ascolto»** (or after «Notifiche» if «Ascolto» is hidden), before «Connessione». Header `ui.label` `inkSoft`, 24 dp above, 8 below, content in a static `Surface`. **Hidden entirely** when the server reports dictation unavailable (no empty section, no error); if the capability request fails for network reasons the last known value is kept, and with none the group is hidden. Values are **local to the device**. Source of the engine list and default: `GET /stt` (`stt.md` §2.1, §5).

```
Dettatura
┌──────────────────────────────────────────┐
│ Dettatura vocale                [ ✓ ▮ ]  │ row 56 dp, ui.bodyL ink, Switch at the end
│ Mostra il microfono nei campi di testo   │ ui.bodyS inkSoft
│ libero.                                  │
│                                          │
│ Motore                                   │ ui.label ink (switch on AND 2+ engines)
│ ◉ Sul tuo server        Predefinito      │ single-choice rows 56 dp, like «Voce»
│ ○ ElevenLabs (cloud)                     │
│ ⓘ L'audio viene inviato al tuo server    │ engine notice, ui.bodyS inkSoft, live region
│   per essere trascritto.                 │
│                                          │
│ Lingua                                   │ ui.label ink (only when the switch is on)
│ ◉ Automatica                             │
│ ○ Italiano   ○ English   ○ Español ...   │
│ Con «Automatica» il server riconosce la  │ ui.bodyS inkSoft
│ lingua da solo. Se parli poco o mischi   │
│ le lingue, scegli quella che usi.        │
│ Solo su questo dispositivo.              │
└──────────────────────────────────────────┘
```

Tablet landscape: the group sits in the settings column (max 560 dp), unchanged. No side-by-side layout: three short sections read top to bottom.

- **Switch row**: the whole row is the target (`toggleable`, `Role.Switch`), 56 dp, label «Dettatura vocale». Switch: track 52 × 32 dp `full`; off = fill `surface`, border `border` 2 dp, thumb 16 dp `inkSoft`; on = fill `accent`, thumb 24 dp `onAccent` **with a `check` icon 16 dp inside the thumb** (not colour alone). `stateDescription` «Attiva» / «Disattivata». Saves on tap, default **on**. (If the design system already has a switch by the time of implementation, use it and drop this paragraph.) The supporting text no longer mentions where the audio goes: that is the engine notice's job (one source of truth).
- Turning it off hides every mic at once (the next recomposition) and stops a recording in progress, discarding it. The engine and language sections collapse (`fast`, instant with reduced motion). It never deletes anything else.

### 11.1 Engine («Motore»)

- **Visibility**: only when `engines` has 2+ entries and the switch is on. With one engine there is nothing to choose: no row, but the notice (below) still shows if that single engine is external.
- **Control**: single choice (`selectableGroup`, `Role.RadioButton`), same rows as «Lingua» (radio + `accentSoft` fill on the selected row). Order as the server list (`local`, then `elevenlabs`). Labels: `local` → «Sul tuo server»; `elevenlabs` → «ElevenLabs (cloud)». Any unknown future `id`: show the `id` itself, with «(cloud)» if `external`.
- **Default before a choice**: the row whose `id` = `default_engine` is selected and carries a trailing tag «Predefinito» (`ui.label` `inkSoft`, text only, so the two rows stay equal in shape: no cue that one is "better"). The tag stays after the user chooses (it says what the server proposes, not what is selected).
- **Tap**: selects at once and saves locally (no Save button, no dialog); every later upload sends `engine=<id>`. Tapping the row that is already effective by default still stores an explicit choice (so a later change of the server default does not silently move the learner to the cloud). There is no «reset to default» control (open item 7). Recording in progress is not affected (the engine is read when the upload starts).
- **No confirmation dialog** when switching to the cloud. Reasoning: the learner is on the settings screen, deliberately choosing, and the notice appears on the same screen at the moment of the choice (contiguity); a modal for a reversible one-tap setting is friction without learning value and trains people to tap «OK» blindly. The same notice is also repeated where the audio is about to be recorded for the first time (§8), which is the moment that matters.
- **Notice (below the rows, always visible when the effective engine is known)**: follows the **effective** engine (choice, or `default_engine` when no choice), so it is right even if the learner never opened the row. Icon `info` 16 dp + `ui.bodyS` `inkSoft` (never `warning`/red: this is information, not an error). Region `liveRegionPolite`; swap is instant, no animation.
  - Effective engine `external: false`: «L'audio viene inviato al tuo server per essere trascritto.» (unchanged wording, stays true).
  - Effective engine `external: true`: «L'audio viene inviato a ElevenLabs, un servizio esterno, per essere trascritto. ElevenLabs può conservarlo secondo le proprie regole. Se non risponde, la trascrizione passa al tuo server.»
  - The fallback sentence appears only if `local` is in `engines` (fallback exists only then).
  - Use the engine name, not a generic «cloud», in the copy: for an unknown future external `id` use «un servizio esterno» without a name.
- **Stored engine no longer in the list** (removed on the server): treat as no choice (`stt.md` §5): the `default_engine` row shows selected with «Predefinito», the stale value is dropped silently on next write, no error, no toast. The notice follows the new effective engine, so the learner sees where the audio goes now. If only one engine remains, the row disappears per the visibility rule.
- **Capability refresh**: engines and default are re-read with the capability (login, app start, opening Settings); on network failure keep the last known list.
- **Accessibility**: group label «Motore» (heading). Row announced «Sul tuo server, predefinito, selezionata, 1 di 2» / «ElevenLabs, servizio esterno nel cloud, non selezionata, 2 di 2» (`contentDescription` for the cloud row says «servizio esterno» so the privacy meaning is not lost to «cloud» alone). The notice is a separate focusable text after the rows (`info` icon decorative); on engine change it is announced by the live region («L'audio viene inviato a ElevenLabs…»). Targets 56 dp, state not by colour alone (radio + fill + tag text).

### 11.2 Language

- **Language**: single choice (`selectableGroup`, `Role.RadioButton`), radio + `accentSoft` fill on the selected row as in the voice list of `lesson-audio.md` §4. Default **Automatica**. Names in their own language so they are recognisable: Automatica · Italiano · English · Español · Français · Deutsch · Português. The code (or none for Automatica) is sent with each upload.
- TalkBack order: heading → switch («Dettatura vocale, attiva») → note → «Motore» heading → rows → notice → «Lingua» heading → rows («Italiano, selezionata»).
- No «Prova» button and no test recording here: the first real use is the test.

## 12. Notes for android-dev

- Composition: `DictationController` (ViewModel-scoped, one per app) owns recorder, state machine (`Idle, RequestingPermission, Recording(startedAt), Transcribing, Error(kind, retainedAudio)`), the active field id and the captured selection. Fields are stateless; `DictationButton` and `RecordingStrip` read the controller. Opt-in parameter on `TeachTextField` (§1); `ChatComposer` and `OpenAnswerBlock` pass it.
- Audio: mono, 16 kHz suggested to the backend contract, in a format the server accepts; level from `getMaxAmplitude` or RMS; elapsed from the monotonic clock; auto-stop at 120 000 ms.
- Strings in `strings.xml` (Italian, the app's translated texts); constants in code with these names: `DictationMaxSeconds = 120`, `DictationWarnFromSeconds = 105`, `DictationMinSeconds = 1`, `DictationSlowAfter = 8 s`, `DictationTimeout = 150 s`, `DictationSilenceHint = 6 s`, `InsertedHighlight = 2 s`.
- Capability (`available` only): read at login, on app start and on opening Settings; keep the last known value on network failure. The language list is a fixed app-side list (§11).
- No new colour or type tokens. New Lucide icons: `mic`, `mic-off`, `square` (already used by audio).

## 13. What the Generator must avoid

Nothing in lesson content depends on dictation, and nothing may mention it («dillo a voce», «detta la risposta»): the control belongs to the app, not to the lesson. `open_answer` prompts must still read well when spoken aloud (full sentences as the expected answer shape) but must not ask for a spoken format. Do not ask for answers where punctuation or symbols matter to the grade.

## 14. Open

1. **Audio retention**: decided: the backend never stores audio (ADR 0023); the §8 copy stays.
2. **TeachInputDialog**: decided: excluded (short name fields); §1.1.
3. **Languages**: decided: fixed app-side list (§11); the server does not expose it.
4. **TalkBack capture** of its own voice at start (§6): needs a device test.
5. **Switch component**: none in `base-components.md`; §11 defines one.
6. **`prediction` and follow-up turns**: decided: they reuse the open-answer field and get the mic.
7. **Following the server default**: once the learner has tapped a row the choice is explicit and never follows the server default again; a «reset» is not offered to keep the group light. Revisit if the server default changes often.
