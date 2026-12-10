# `open_answer`

> Comune: [_exercises.md](_exercises.md). Il Grader (backend) valuta la risposta con la `rubric`, che **l'app non riceve** (contratto §7).
>
> **Socratic mode (from the English sections at the end of this file):** the text above describes the *standard* behaviour (one attempt). In a lesson with `tutoring_mode = socratic` the behaviour depends on `purpose`: follow-ups for `practice` (§S2), the unannounced surprise check (§S3), strict grading (§S4), the diagnostic card (§S5). The owner decisions of 2026-11-29 and the contract status are collected in §S9.

## Scopo didattico
**Produzione con parole proprie** (effetto di auto-spiegazione, Chi; generation effect): la forma di richiamo più forte e quindi più faticosa (difficoltà desiderabile). Serve a verificare la comprensione, non la formulazione: feedback sul *contenuto* (cosa c'è, cosa manca), con tono di sostegno. Non è un test: nessun punteggio.

## Anatomia

```
┌──────────────────────────────────────────────────┐ ExerciseCard
│ (✎) Risposta aperta                  Facoltativo  │
│ Spiega con parole tue perché `a` non è più       │ question: reading.question
│ valida dopo `let b = a;`.                        │
│ Rispondi con parole tue.                         │ istruzione: ui.body inkSoft (fissa)
│ ┌──────────────────────────────────────────────┐ │ TeachTextField multilinea (base-components §2)
│ │                                              │ │ min 4 righe (≥ 120 dp), cresce fino a 10 righe,
│ │                                              │ │ poi scorre; fill surfaceSunken, bordo border 1,5
│ └──────────────────────────────────────────────┘ │
│                                   0 / 600        │ contatore ui.bodyS inkSoft, a destra
│ [ Invia ]   Scrivi la risposta per inviare.      │
└──────────────────────────────────────────────────┘
```

- Testo del campo: `reading.body` 17/28 `ink` (si scrive prosa, non codice), autocorrezione **attiva** (è prosa italiana), maiuscole a inizio frase, `ImeAction.Default` (Invio = a capo). Nessun placeholder con esempi di risposta (suggerirebbero una risposta); placeholder neutro assente: l'etichetta è la domanda.
- `max_chars`: input troncato al limite (`filter`), contatore `n / max`; da 90 % del limite il contatore passa a `ui.label` `inkSoft`; al limite aggiunge «Limite raggiunto» (non errore). Mai `danger`.
- «Invia» attivo quando il testo (trim) ha **≥ 1 carattere**; nessun minimo di qualità (il feedback è la risposta). Motivo mostrato finché disabilitato: «Scrivi la risposta per inviare.».
- **Bozza** salvata a ogni modifica (debounce 300 ms) per `block.id` e ripristinata. In a follow-up loop the key is `block.id` + `attempt_number` (one draft per turn; the draft of a sent turn is deleted).

## Stati

| Stato | Aspetto |
|---|---|
| non svolto / in scrittura | campo vuoto/pieno, «Invia» disabilitato/abilitato |
| **in invio / valutazione** | campo bloccato (testo `ink`, fill `surfaceSunken`, bordo `border`), `StatusPanel progress` «Sto valutando la tua risposta…» con spinner 24 dp; «Invia» scompare. Il backend valuta **dentro la richiesta** (fino a 20 s); dopo 8 s il testo diventa «Ci sta mettendo più del solito…»; il client rinuncia a 25 s e passa a «Risposta registrata» (sotto). Nessuna barra, nessuna stima |
| **valutata** (`outcome` = `verdict`) | `StatusPanel` con variante `correct` / `partial` / `incorrect` decisa dal Grader (parole fisse «Corretto» / «Quasi» / «Non proprio»), corpo = `grade.feedback` (md inline, §Feedback del Grader). Sotto: «La tua risposta» (riquadro `surfaceSunken`, `reading.body`, chiuso se > 6 righe con «Mostra tutto») |
| **Risposta registrata** (`outcome: pending`, o rinuncia del client, o coda locale per rete assente) | la risposta conta come **svolta** (non blocca «Continua»). `StatusPanel info`, titolo «Risposta registrata»; corpo e azione in §Risposta registrata. Nessun colore d'errore, nessun punto esclamativo |
| Errore irreversibile (`422` o altro 4xx) | `StatusPanel info` «Risposta registrata», corpo «Non sono riuscito a valutare questa risposta. L'ho salvata.» (nessuna azione) |
| bloccato / lezione riaperta | come valutata (feedback visibile), o come registrata se ancora `pending` (con «Valuta ora» finché la lezione non è `completed`) |

**Nessuna riprova** (comportamento standard): dopo la valutazione non si riscrive (la risposta aperta non si riprova a caso, e il backend registra un solo tentativo). **Eccezione:** `purpose = practice` in una lezione socratica ha fino a 4 tentativi guidati dal rilancio (§S2); le altre purpose restano a un solo tentativo. Proprio per questo **il feedback deve insegnare**, non solo giudicare: dice cosa c'è, cosa manca e l'idea giusta (`../generator-guidelines.md`). Per proseguire il discorso: «Ne parlo col Tutor» (sotto).

## Feedback del Grader

Il tentativo valutato porta `verdict`, `feedback` e, a volte, `misconception`.

**Layout dentro il `StatusPanel`**: etichetta (parola fissa del verdetto) → `feedback` in `ui.bodyL` `ink` (md inline: grassetto, corsivo, codice inline; eventuali `[[ ]]` si mostrano come testo semplice: il Grader non conosce le chiavi del glossario; `interactive = false`). Nessun elenco puntato né titoli: il feedback è prosa di 2-5 frasi (≤ 800 caratteri, si disegna **intero**, mai troncato, mai scroll interno).

| `verdict` | Variante | Parole | Cosa trasmette |
|---|---|---|---|
| `correct` | `correct` | «Corretto» | Ciò che c'era di valido, e un'osservazione di approfondimento |
| `partial` | `partial` | «Quasi» | Ciò che c'è già, e la cosa principale che manca. **Not for the first three attempts of a socratic `practice` answer** (§S2.7: only the acknowledgement, shape A or B of §S2.7.5) |
| `incorrect` | `incorrect` | «Non proprio» | L'idea giusta in una frase, e da dove nasce il fraintendimento. **Not for the first three attempts of a socratic `practice` answer:** there the feedback only acknowledges what the learner got right and the follow-up does the steering (§S2.7, no spoilers before the explanation) |

**`misconception`: la si mostra alla persona? No.** Si conserva e la legge il Recorder, ma **non compare** né come riga né come tag. Motivi:

1. **È già nel feedback**, e in forma adatta: il Grader deve trattare la convinzione sbagliata *dentro* il `feedback`, in seconda persona e con tono di sostegno («Sembra che tu pensi che `a` resti valida: …»). Una seconda riga sarebbe una ripetizione (carico estraneo, Mayer: coerenza).
2. **È scritta in terza persona** («Pensa che…», contratto §2): rivolta a un lettore che non è la persona. Leggerla in un riquadro suona come un'**etichetta sulla persona**, non come informazione sul concetto (P9: errore = informazione, mai colpa).
3. **Rievocare l'errore lo rinforza** (effetto di familiarità): il feedback deve mettere in primo piano l'idea giusta; l'idea sbagliata compare una volta, di servizio.
4. **Il momento giusto è dopo**: quando la convinzione viene *superata* (esercizio successivo, secondo tentativo), il registro mostra una card «Idea chiarita» (`../screens/progress.md`): lì sì, come informazione e con il lessico di competenza.

Se in futuro si volesse mostrarla (per esempio un tag «Idea da chiarire»), servirebbe un testo in seconda persona scritto apposta (proposta ai contratti sotto).

**Dopo il feedback** (solo per `partial` e `incorrect`): Button testuale 48 dp «Ne parlo col Tutor» sotto «La tua risposta»; apre la chat con il composer precompilato: «Ho risposto così alla domanda «{prime 120 lettere della domanda}…»: «{risposta, max 600 caratteri}». Mi aiuti a capire cosa manca?» e con `lesson_id` (`ask_agent.md`). Non c'è per `correct` (non si invita a discutere ciò che va bene) né per `pending`. **Socratic lessons:** the button is hidden while a follow-up loop is open (it would be an exit from the retrieval attempt, and the Tutor could state the answer) and on the cards of `assessment`, `integrated` and `diagnostic` (contamination of the evidence); it appears when the loop has ended (§S2.5) and on `surprise_check` after the answer (§S3).

**Annunci**: il pannello ha `liveRegion = Polite`; contenuto letto: «<parola>. <feedback senza markup>». Quando la valutazione arriva *dopo* (da «Risposta registrata»): «Valutazione arrivata: Quasi. …» senza spostare il focus né lo scroll.

## Risposta registrata (pending) e reinvio

```
┌──────────────────────────────────────────────────┐ StatusPanel info
│ (i) Risposta registrata                          │
│ La valuto appena riesco. Al più tardi lo faccio  │ corpo ui.bodyL ink su infoSoft
│ quando completi la lezione.                      │
│ [ Valuta ora ]                                   │ Button secondario 48 dp
└──────────────────────────────────────────────────┘
La tua risposta  (riquadro surfaceSunken)
```

- **Chiave LLM nota come mancante o rifiutata**: corpo e bottone cambiano come in `../llm-key.md` §5.1 («Inserisci la chiave» / «Sostituisci la chiave» al posto di «Valuta ora»). Con chiave `Set` ma credito esaurito visto in sessione, corpo dedicato e «Valuta ora» invariato (`../llm-key.md` §9.5).
- **Corpo** per origine (stesso titolo):
  - il backend ha salvato la risposta ma il Grader non ha risposto in tempo (`outcome: pending`): «La valuto appena riesco. Al più tardi lo faccio quando completi la lezione.»;
  - la risposta è solo nella coda locale (rete assente o nessuna risposta dal backend): «Non riesco a raggiungere il server: la invio e la valuto appena torna la connessione.»
- **«Valuta ora»**: reinvia lo stesso tentativo (la coppia `block_id` + `attempt_number` ritenta la valutazione di un `pending`, `lessons.md` §5.1). Durante: il pannello torna a «Sto valutando la tua risposta…» (bottone sparisce). Se anche stavolta resta `pending`: torna «Risposta registrata» con riga `ui.bodyS` `ink` in più «Non è ancora andata a buon fine. Riprovo più tardi.» (nessuna vergogna, nessun conteggio di tentativi).
- Riprovo automatico: **una volta** alla prossima ripresa in primo piano o al ritorno della rete (non a ogni secondo: ogni valutazione costa), poi a richiesta; al limite la valuta il job di chiusura (step `grading`).
- **Quando arriva l'esito**, il pannello si aggiorna **in place** con `feedbackAppear` (dissolvenza; con «riduci animazioni» istantaneo), anche se l'utente è già in un'altra sezione; nessun Toast, nessuno scroll.
- Lezione `completed`: «Valuta ora» sparisce (il job di chiusura valuta i `pending`); resta «Risposta registrata» con corpo «La valuterò con la chiusura della lezione.» finché il job non finisce, poi il verdetto. Se dopo il job la risposta è ancora `pending` (Grader non disponibile): resta registrata e **non** conta come esercizio superato (`lessons.md` §6); nel Riepilogo: «Risposta registrata».

## Interazione e tastiera
Tocco → tastiera software (`bringIntoView`, il campo sopra l'IME). Ctrl+Invio = Invia. Esc non fa nulla. Il testo è sempre selezionabile e copiabile anche dopo l'invio.

## Accessibilità
Campo: label = domanda (leggere la domanda come etichetta del campo), `contentDescription` «Risposta, modifica testo, N caratteri su max»; il contatore non è annunciato a ogni carattere (aggiornamento di `stateDescription` solo a 90 % e al limite). In valutazione `busy` e live region polite «Sto valutando la tua risposta». Feedback letto come per gli altri esercizi.

## Contenuti al limite
- `max_chars` 2000: il campo sale a 10 righe e scorre; il contatore resta visibile in basso a destra (sticky nel campo).
- Incolla di testo oltre il limite: troncato con annuncio «Testo troncato al limite».
- Risposta con a capo: preservati; mostrati in «La tua risposta» con a capo.
- IME copre il bottone: `imePadding`, il bottone sempre raggiungibile scorrendo.

## Linee guida per il Generator
Vedi README §9. Domanda che chiede **una produzione specifica** («Spiega… in 2-3 frasi»), non un fatto; collegata all'`objective`; `max_chars` 300-600 (il campo deve incoraggiare la sintesi). `rubric` (non visibile): 3-5 criteri osservabili, errori tipici, come trattare risposte parziali, e **tono** del feedback («sostenere, indicare cosa manca, mai giudicare»). Max 1 per lezione, di norma in chiusura (standard mode; socratic lessons: §S8); `required: false` se è una sfida in più. Non chiedere opinioni, né elenchi di fatti memorizzati.

## Linee guida per il Grader
Tono, criteri di verdetto e struttura del feedback: `../generator-guidelines.md` (sezione Grader). Per il Generator vale quanto sopra: la `rubric` deve elencare i **criteri essenziali** e gli errori tipici *con la formulazione dell'idea giusta*, perché il Grader la userà per scrivere un feedback che insegna.

## Proposte ai contratti (per il tech lead; non applicate)
1. `grade.misconception_feedback` (facoltativo, 1-300, seconda persona) **solo** se si decidesse di mostrare la convinzione riconosciuta: oggi non serve (§Feedback del Grader).
2. `Attempt.grade` per `quiz_*`: nessuna proposta; la spiegazione degli esercizi chiusi sta nel documento.

> **Codice nella domanda** (`code` facoltativo, contratto `sdui.md` §4.1): posizione, scorrimento, accessibilità e comportamento dopo la risposta in [_exercises.md](_exercises.md) §10.


---

# Socratic extension

> Language of this part: English spec text; UI strings in Italian. Contracts: `lessons.md` §2, §5, §5.1, §6; `sdui.md` §11.2; `skills.md` §6, §7.4, §7.6-§7.8. The app knows the mode from `Lesson.tutoring_mode` and the kind from `Lesson.kind` (never from the Topic), and the purpose from the block. The **kind** and the **purpose** decide how a card looks and is graded, in either mode (an optional final assessment of a standard Topic is drawn like a socratic one). Only the **follow-up loop** (§S2) is gated on `tutoring_mode = socratic`: in a lesson with `tutoring_mode = standard` an `open_answer` has one attempt and everything above this line applies.

## S1. Purposes at a glance

| `purpose` (loop and surprise check: socratic lessons; the others in any mode) | Attempts | Grading and feedback timing | Follow-up | `partial` | Tutor button | Where specified |
|---|---|---|---|---|---|---|
| `practice` | up to 4 | each attempt graded synchronously, feedback at once | up to 3 narrower questions, then the explanation at the 4th error | neutral, same as `incorrect` for the loop | after the loop ends | §S2 |
| `surprise_check` | 1 | synchronous, feedback at once | none | counts as **failed** | after the answer | §S3, §S4 |
| `diagnostic` | 1 | **not graded until the lesson ends** (saved `pending` by design); no feedback, no explanation | none | counts as wrong for the placement | never during the lesson | §S5, `../screens/assessment-lessons.md` |
| `assessment` | 1 | graded at once; verdict and feedback shown at the end of the lesson (held, `../screens/assessment-lessons.md` §4) | none | counts as **failed** | never during the lesson | `../screens/assessment-lessons.md` |
| `integrated` | 1 | graded at once; verdict and feedback shown at the end of the lesson (held, `../screens/assessment-lessons.md` §4); graded on `rubric_points` (never seen by the app) | none | counts as **not passed** | never during the lesson | `../screens/assessment-lessons.md` |

`purpose` missing = `practice` (`sdui.md` §11.2). An unknown `purpose` value is treated as `practice` **with one attempt** (no follow-up UI): an unknown strictness must not invite a loop the backend would refuse (`422 validation_failed`, issue `attempt_limit`).

## S2. Follow-up loop (`purpose = practice`, socratic lesson)

**Didactic purpose.** Retrieval with scaffolding: the person keeps *producing* (generation effect) while each narrower question removes part of the difficulty, instead of the app handing over the answer (Bjork: desirable difficulty; guidance fading). The explanation comes only when production has failed four times, so that it lands on a prepared mind (productive failure; Kapur). The loop is **bounded** (4 answers), so it is not a trap (P13).

### S2.1 Anatomy

One `ExerciseCard` for the whole block; it grows downwards. The original question stays at the top for the whole loop (anchor for retrieval; spatial contiguity, P4).

```
┌ ExerciseCard ──────────────────────────────────────────┐
│ (✎) Risposta aperta                                    │
│ Spiega con parole tue perché `a` non è più valida      │  original question, reading.question
│ dopo `let b = a;`.                                     │
│ ▸ Risposta precedente · Quasi                          │  TurnRow, collapsed (turns before the last)
│ ┌ La tua risposta ───────────────────────────────────┐ │  last graded turn, expanded:
│ │ Perché `a` è stata spostata in `b`.                │ │  surfaceSunken, reading.body
│ └────────────────────────────────────────────────────┘ │
│ ┌ (–) Quasi ─────────────────────────────────────────┐ │  StatusPanel partial / incorrect
│ │ Hai scritto che `a` è stata spostata in `b`.       │ │  feedback of that attempt (acknowledges only, §S2.7)
│ │ (no hint, no question)                             │ │
│ └────────────────────────────────────────────────────┘ │
│ ─────────────────────────────────────────────────────  │  hairline line, 16 dp above and below
│ (↳) Rilancio                                           │  ui.label inkSoft, icon corner-down-right 20
│ Dopo `let b = a;`, che cosa succede se scrivi          │  grade.follow_up.question, reading.question
│ `println!("{}", a);`?                                  │
│ Rispondi con parole tue.                               │  ui.body inkSoft (fixed)
│ ┌────────────────────────────────────────────────────┐ │  TeachTextField, same spec as attempt 1
│ └────────────────────────────────────────────────────┘ │
│                                           0 / 600      │
│ [ Invia ]   Scrivi la risposta per inviare.            │
└────────────────────────────────────────────────────────┘
```

- **The follow-up is not a block and not a new card.** It lives inside the same card, under a hairline (`line` 1 dp, margin 16 dp above and below). A new card would read as a new exercise, break "one question, one thread" (P1) and add a second header.
- **Eyebrow «Rilancio»** (`ui.label` `inkSoft`, icon `corner-down-right` 20 dp `inkSoft`). The term is the one the method intro teaches (`topic-settings.md`, «domande di rilancio»). **No number, no «1 di 3»** (Decided (owner, 2026-11-29): never show the loop's number or limit): a counter turns the loop into a score and tells the person how many tries are left, which invites guessing for the last one; the "no numbering" rule of `_exercises.md` §1 stays.
- **The follow-up question** is `reading.question` `ink`; `grade.follow_up.question` is rendered as inline md with `interactive = false` (no tappable glossary term: a definition is a cue; `[[ ]]` never appears because the Grader does not know the keys). It is the same inline markdown as `grade.feedback` (code spans allowed; `lessons.md` v1.12).
- **Instruction** «Rispondi con parole tue.» (same fixed line as attempt 1), then the **new, empty** field. It is not pre-filled with the previous answer: the narrower question needs a new production, not an edit (editing a draft is recognition, not retrieval). Field spec, counter, «Invia» rules: unchanged from the sections above (min 4 lines, `max_chars` of the block, ≥ 1 character).
- **The card never changes colour or border** with the outcome (as `_exercises.md` §1).

### S2.2 Turns and how the history stays readable

A **turn** = one attempt: «La tua risposta» box + the panel with `grade.feedback`. Rules:

| Turn | Shown as |
|---|---|
| the last graded turn (the one the follow-up came from) | **expanded**: answer box + panel, then the follow-up (it is the context of the question the person is about to answer) |
| every earlier turn | **collapsed** into a `TurnRow` |
| turn being graded (pending) | answer box locked + `progress` panel (§S2.4) |
| end of the loop | all turns collapsed except the last (§S2.5) |

- **`TurnRow`** (a `Disclosure` of `base-components`): min height 48 dp (`TurnRowMinHeight`), full width, padding 16 x 8, `Role.Button` with `expanded` state, `onClickLabel` «Mostra» / «Nascondi». Content: verdict icon 20 dp (`check-circle` / `minus-circle` / `x-circle`) in `inkSoft` + «Risposta precedente · Quasi» in `ui.label` `ink` + chevron 20 `inkSoft`. The icon is **not** in the verdict colour on purpose: icon shape + word carry the meaning (P8), and no new colour pairing is needed. **No ordinals** (they would show the loop number, decision 2): every collapsed row reads «Risposta precedente · {word}»; when the lesson is read-only (L9) the same label is used. Order carries the sequence: rows are listed by position, oldest first. The verdict word is the fixed word of `_exercises.md` §4.
- Expanded `TurnRow`: shows, in this order, «La tua risposta» box and the feedback panel (static, no live region), 12 dp apart; no hairline is drawn between turns (the hairline of §S2.1 sits only above «Rilancio»). Several rows may be open together; state is local per `block.id` + `attempt_number` and not persisted across restarts (collapsed on restore).
- The history is **ordered chronologically top to bottom**, newest at the bottom, next to the field (the thread reads like a conversation, contiguity). Nothing is ever deleted from the screen until the lesson is closed.
- Why collapse: on a 1280 x 800 dp tablet landscape (column 600 dp) one expanded turn is ~280-340 dp; two expanded turns plus the follow-up would push the field under the IME. Old feedback is not needed to answer the new question (it is self-contained, §S2.7); it stays one tap away for review (Mayer: segmenting and coherence).

### S2.3 State table (what android-dev implements)

`n` = `attempt_number` of the latest attempt for the block. Source of truth: `LessonView.attempts` (restored on open) merged with the local queue.

| # | State | Trigger | UI | «Continua» | Notes |
|---|---|---|---|---|---|
| L0 | **answering 1** | arrival | card as above the line (field, «Invia») | locked (as any required exercise) | draft key `block.id`+1 |
| L1 | **grading n** | «Invia» tapped, request in flight | field locked (`ink` on `surfaceSunken`, border `border`), `progress` panel «Sto valutando la tua risposta…»; at 8 s «Ci sta mettendo più del solito…»; client gives up at 25 s | locked | same texts and timers as the sections above |
| L2 | **ended: correct** | `verdict = correct` | panel `correct`; if `n ≥ 2` the caption of §S2.5; turns before are `TurnRow` | unlocked | end of block |
| L3 | **follow-up open** | `verdict ∈ {partial, incorrect}`, `n ≤ 3`, `follow_up ≠ null` | last turn expanded, hairline, «Rilancio», question, empty field, «Invia» disabled with reason | **locked** only while the block's section is the current one and not yet passed, reason «Rispondi al rilancio per continuare.» (Decided (owner, 2026-11-29): soft-lock until the block ends); in a passed section: unlocked, see §S2.4 | the field is **not** auto-focused (the keyboard would hide the feedback); draft key `block.id`+(n+1) |
| L4 | **ended: explained** | `grade.explained = true` | panel `tip` titled «Ecco come funziona» (§S2.5); no field | unlocked | end of block; the backend started the recheck, the UI says nothing about it (no unintended cues) |
| L5 | **registered (pending)** | `outcome = pending` for attempt n, or client gave up, or request failed after being saved | answer box locked + `info` panel «Risposta registrata» (§S2.4); «Valuta ora» | **unlocked** (not the person's fault) | N+1 cannot be sent until n is graded (`409 attempt_pending`) |
| L6 | **queued offline** | no network for attempt n | same as L5 with the "server unreachable" body | unlocked | attempt n is in the local queue; sent in order |
| L7 | **defensive: wrong, `follow_up = null`** | `verdict ∈ {partial, incorrect}`, `n ≤ 3` and `follow_up = null` | cannot happen (`lessons.md` v1.12: a wrong practice attempt ≤ 3 always has a `follow_up`, otherwise it stays `pending`); if received anyway **and the lesson is not `completed` or closing**, draw as L5 (registered, «Valuta ora»); otherwise draw the verdict panel only, no field, no «Valuta ora» (as §S2.4) | unlocked | never draw a wrong verdict without the follow-up field |
| L8 | **defensive: n = 4, `explained = false`** | `n = 4` with a `partial`/`incorrect` verdict and `explained ≠ true` | cannot happen (`lessons.md` v1.12: `explained` is true on the fourth attempt for `partial` or `incorrect`); if received anyway, draw the feedback panel only, no field | unlocked | block ended |
| L9 | **read-only** | lesson `completed` (or reopened after completion) with the loop open | all turns as `TurnRow`, last turn expanded, the follow-up question as plain text (no field), line «Questa lezione è chiusa: non si possono più inviare risposte.» | n/a | the unanswered follow-up stays visible: it is information |
| L10 | **reconcile** | `409 attempt_pending`, or `422 validation_failed` with issue `out_of_order` / `attempt_limit`, on send | silent: reload `LessonView.attempts` and rebuild the block from the state table; no message | per rebuilt state | multi-device and double-send safety |

Transitions: L0 → L1 → (L2, L3, L4, L5, L6 or L7); L3 → L1 (attempt n+1); L5/L6 → L1 on «Valuta ora», on resume or when the network returns (one automatic retry, then on request, as above); L5/L6 → L2/L3/L4 in place when the grade arrives.

### S2.4 Pending and offline turns

Same panel as the sections above («Risposta registrata», «Valuta ora», the `llm-key.md` variants), with these differences:
- The **«La tua risposta»** box is the answer of the turn that is pending; the earlier turns stay as `TurnRow`.
- When the grade arrives: the panel is replaced in place (`feedbackAppear`), the follow-up (if any) appears **below it in the same update**, live region Polite «Valutazione arrivata: Quasi. …» and the **focus does not move**.
- **Late follow-up.** If the grade (and its follow-up) arrives after the person has already passed the section with «Continua» (pending, offline, another device), the follow-up is drawn **unlocked**: field and «Invia» shown in place, **no** lock on any «Continua», **no** scroll and **no** focus jump; the polite announcement of §S2.4 still applies. The lock of §S2.6 exists only while the section is current and not yet passed.
- A pending attempt is not graded by itself: it is re-graded only when the app re-sends it («Valuta ora», the one automatic retry, resume or network back) or by the closing job (`lessons.md` §5.1, §6). The next attempt is possible only after the grade (state L3). If the lesson is closed with an attempt still pending, the job grades it (step `grading`, `lessons.md` §6): **no follow-up and no explanation are offered afterwards**: the closing job grades in the standard mode and never sets `follow_up` or `explained` (`lessons.md` v1.12). The verdict appears in place as for any late grade (feedback panel only, no field) and the recap shows it; the block counts as ended.

### S2.5 Ending states

**Correct after a follow-up (L2, `n ≥ 2`).** Panel `correct` «Corretto» + feedback, then one line `ui.body` `inkSoft` (9,35 / 10,08 on `surface`): «La risposta è arrivata dopo un rilancio.» Plain and true (gender-neutral; the caption does not name the evidence class), no praise word, no level number (the level change is not in the `Attempt` and may be none). No «Ne parlo col Tutor» (correct).

**Explained (L4).** After the 4th error the learner needs the idea, not another verdict:
```
│ ▸ Risposta precedente · Quasi   ▸ Risposta precedente · Non proprio …   (TurnRows)
│ ┌ La tua risposta ──────────────────────────┐   last answer
│ ┌ (💡) Ecco come funziona ───────────────────┐   StatusPanel tip (fill tipSoft), label replaced
│ │ <grade.feedback = the explanation>         │   ui.bodyL ink, whole text, never truncated
│ └────────────────────────────────────────────┘
│ [ Ne parlo col Tutor ]                          text button 48 dp (appears now: the loop is over)
```
- **No red, no «Non proprio»**: the verdict word of the 4th attempt is replaced by the title «Ecco come funziona» and the variant `tip` (icon `lightbulb`). The explanation is the answer to four failed productions, not a fifth verdict (P6: an error is information; P9). Contrast: `tip` on `tipSoft` is in the existing table; the body is `ink` on `tipSoft`.
- **Nothing about a later check.** No «ci torneremo», no «tra un po' ti chiederò». The skill moves to the head of the surprise-check queue (`skills.md` §7.6) and the next-step card is neutral; announcing it here would turn the later question into prepared recall (no unintended cues). The method intro already tells the person that checks come without notice.
- The field is **not** reopened: no fifth attempt exists. The person's own next production happens later, from memory.
- TalkBack: «Ecco come funziona. <explanation>».

**Ended in any case:** the card keeps the whole history (TurnRows) so the person can re-read what was said and answered. The `ExerciseCard` state is `locked` (as `_exercises.md` §2).

### S2.6 «Continua», scroll, keyboard

- **«Continua»** (Decided (owner, 2026-11-29): soft-lock until the block ends): from L3 until the block ends the `ContinueBar` stays in the **locked** state of `lesson.md` §5 (secondary button with `lock`, never grey-disabled), line «Rispondi al rilancio per continuare.»; a tap scrolls to the follow-up field (as the existing locked tap). It is unlocked in L2, L4, L5, L6, L7, L8, L9. The lock applies **only** to `practice` in socratic lessons. P13 in `design-system.md` and `lesson.md` §5 are amended accordingly (exception for this loop only): the loop is bounded and ends in an explanation, so the worst case is four short answers and then the idea.
- **Progress bar of the lesson:** the block counts as done (`e`) when the loop has ended or is in L5/L6.
- **Scroll after a grade (L1 → L3):** `bringIntoView` aligns the **top of the feedback panel** to 24 dp below the TopBar (the feedback is read first), 300 ms `out` (instant with "riduci animazioni"). The field is not scrolled to by itself.
- **Tap into the field (tablet landscape, IME open):** the visible height is about 800 − 56 (TopBar) − ~330 (IME) ≈ 400 dp. The scroll target is the **top of the follow-up turn** (eyebrow + question) when eyebrow + question + field + «Invia» ≤ visible height (≈ 280-340 dp: it fits), otherwise the field with one line of the question above it. The original question and the old panel may scroll out of view: the follow-up question is self-contained by rule (§S2.7), so the person never needs them to answer.
- Hardware keyboard: Ctrl+Enter = «Invia» (as above); Tab order: TurnRows → question (read) → field → «Invia».
- Never auto-focus the field on L3.

### S2.6b Phone (compact, portrait)

- Same structure, one column with 16 dp margins. `TurnRow` full width; its text wraps to 2 lines before the chevron moves.
- «Invia» and its reason stack (button above, reason below) at font scale > 1.3 only (`PrimaryAction`); the 400 dp width rule exists only for the two buttons of the diagnostic card (`assessment-lessons.md` §7b).
- Portrait with the IME open: visible height ≈ 780 − 24 (status) − 56 (TopBar) − ~300 (IME) ≈ 400 dp. The follow-up turn (eyebrow + question up to 5 lines + field of 4 lines + «Invia») is ≈ 330-400 dp, so it fits only with a short question; the scroll target is therefore the **field with the last two lines of the question above it**, never the top of the turn. The follow-up question is self-contained, so cutting the top is safe. The explained panel (§S2.5) scrolls as any panel: top of the panel 24 dp under the TopBar, then free scroll.
- Hardware keyboard rules (Ctrl+Enter) apply to phones with keyboards too.

### S2.7 Feedback and follow-up rules specific to the loop (for the Grader; the UI relies on them)

Issue #35 rewrote this section: the rules of issue #22 stay, but each term is now defined so that a judge (and the Grader) can check it, and there is a positive recipe per attempt (§S2.7.4) instead of prohibitions only. Italian examples are the strings the app shows.

1. **No spoiler in attempts 1-3; feedback only acknowledges.** `feedback` acknowledges what the person got right, in their own words (§S2.7.5), in one sentence; if nothing is right, it is one short neutral sentence with no topic content (§S2.7.5). It never says which aspect to look at, never names or alludes to the missing idea: **steering is done only by `follow_up.question`**. `follow_up.question` does not contain the answer either (definition of "spoiler": §S2.7.3). Reason (owner decision, issue #22): feedback that points where to look kept stating or hinting the missing point. The "idea giusta in una frase" of the table above applies from the explanation (attempt 4) and to `correct`.
2. **Each follow-up is narrower than the last**, in the operational sense of §S2.7.2 (go down the ladder until the floor, then move sideways to another outcome type, never up, never repeat). It is the only steering tool, and **self-contained**: readable without the previous turns (the screen collapses them).
3. The feedback never ends with a question (it would look like a follow-up with no field): the only question of a turn is `follow_up.question`. The follow-up is **one** question.
4. Tone: support, specific, no «Peccato», no exclamation points (design-system §10). Do not reuse the wording of the previous feedback (the old turn is one tap away): the neutral sentences of §S2.7.5 rotate, a different one at each attempt; the stem of an acknowledgement is exempt, its fragment is not.
5. The explanation (`explained = true`): the right idea, why the person's reasoning was reasonable, one small example; 200-500 characters typical, ≤ 800; no mention of a later check; no «come ti ho detto». It starts with content (the idea itself), never with an opener that carries none («Il punto è che…» followed by the idea is fine; «Partiamo dall'idea corretta.» as a sentence of its own is not). When a `misconception` was recorded, the second-person sentence that names it («Sembra che tu pensi che…», `grader/system.md`) is required here and is not a judgement.

### S2.7.1 Vocabulary

| Term | Meaning (what a judge checks) |
|---|---|
| **essential point** | a numbered key point of the rubric marked essential. Secondary points are not spoilers: a question may name them. |
| **observable** | something the person can predict or read off an instance without knowing the idea: what the code prints, what the compiler says on a line, which value a variable holds, how many rows a query reads, where the data is, what changes when a row is inserted. |
| **instance** | a concrete case: a snippet, a query with numbers, a table of N rows, a situation. **Smaller** = fewer lines, variables, rows or actors (a million rows → three rows is smaller; three rows with another target row is the same instance). |
| **aspect** | the entity or event the gap is about (the use of `a` after the line, the insert of a row). Naming it **as an observable** is allowed at every attempt in the follow-up, never in the feedback. |
| **key point (the relation)** | the mechanism or reason that connects the observables (one owner; an index is updated on every write). Naming it, its term or a synonym is the spoiler. |
| **outcome type** | what kind of thing the question asks for: a count, a value, a compiler message, which item, «not found». Two follow-ups with the same outcome type on the same instance are the same question, even with another number or name. This is a list of examples, not a closed set: for follow-up 3 the judge does not classify, it compares written answers (§S2.7.2a). |
| **floor** | a question whose answer is **one fact on a minimal instance**: one value, one count, one message, one outcome. |

### S2.7.2 "Narrower", defined so that it can be checked

The ladder (what the expected answer looks like):

| Level | Expected answer | Example (Rust move) | Example (index) |
|---|---|---|---|
| L0, the original question | an explanation in words covering the essential points | «Spiega perché non puoi più usare `a`.» | «Spiega perché la query diventa più veloce e che cosa si paga.» |
| L1 | an outcome on **one concrete instance**, made of 2 or more facts | «Con `let a = String::from("ciao"); let b = a;`, che cosa contengono `a` e `b` subito dopo la seconda riga?» | «Una tabella ha un milione di righe e cerchi una sola email, senza indice: che cosa deve fare il database per trovarla?» |
| L2 (floor) | **one fact** on a minimal instance | «Dopo `let b = a;` aggiungi `println!("{}", a);`: che cosa segnala il compilatore su quella riga?» | «Con tre righe, quante ne legge il database per trovare la seconda email?» |

A follow-up passes "narrower" when all three hold:
1. **Not wider.** It needs no more facts, inferences or entities than the previous follow-up (the first: than the question) and introduces **no concept** that is absent from the question, the person's answers, the snippet and the earlier follow-ups (double free or pointers in a question on `let b = a;` fail here). Two things are **not** new: a line or a query added to the same snippet in order to observe it, using only entities already in the question (a `println!` of a variable, a second use of `a`, an insert into the same table); and an event or clause that the question itself asks about (the write cost, when the question asks «che cosa si paga»).
2. **Not repeated.** It is not the same outcome type on the same instance as any earlier follow-up. A rephrase, a changed name, number or target row on the same instance, or an added hint does not make it different; a strictly smaller instance does. One exception, the decomposition: it may ask for **one part** of an earlier follow-up that asked for two or more facts (L1 → one of its facts).
3. **Closer.** It is strictly narrower than the previous one on at least one axis: scope (one clause of the question instead of two), instance (a smaller case), facts (fewer to produce). The first follow-up must be strictly narrower than the question. **At the floor** (the previous follow-up is already one fact on a minimal instance) strictness gives way: a different outcome type on the same instance is accepted (sideways); going back up the ladder is not. For follow-up 3 the checkable form of this clause is §S2.7.2a.

Why the floor rule: a chain of three strictly narrower questions needs three rungs under the question, and a one-line snippet has two. Without the sideways move the rule asks the impossible when the person stays on the same error, or the Grader rephrases (which the judge fails and the overlap check cannot see: see §S2.7.6). This is the one place where the rule of ADR 0022 («each narrower than the previous one») is relaxed; decision 1 at the end of §S2.

### S2.7.2a Follow-up 3 at the floor: what passes (issue #41)

**The rule.** At attempt 3 the person has been asked twice and the ladder is spent, so follow-up 3 is **not** judged on being smaller than follow-up 2; it must be **one fact the earlier follow-ups did not ask for, read off the chain's own material**. The Grader writes it (and the judge reads it) in three checks, all positive:

1. **One fact.** Its expected answer is one value, count, message, item or «nothing found», that can be read off the snippet or table by running it in the head, and it asks for one thing («che cosa stampa», «che cosa segnala il compilatore», «quante righe legge», «che cosa risponde il database»). Not one fact: an answer that is a sentence of explanation («che cosa succede», «che cosa deve fare», «perché»), and two facts at once («che cosa contengono `a` e `b`»).
2. **Same material.** The snippet or table of the earlier follow-ups, with at most one line or row added, removed or reordered, or all rows removed, using only entities already in the chain (`println!` of a variable, a second `let c = …;`, an INSERT into the same table). Not the same material: a new type, function, method or statement kind (`String::new()`, `.len()`, `CREATE INDEX`), or a concept absent from the question, the answers and the earlier follow-ups.
3. **New fact.** Write down, in a few words, the fact each of follow-ups 1, 2 and 3 asks for («errore: valore già spostato», «ciao», «2», «nessuna riga»). Follow-up 3's must not be the same statement as follow-up 1's or 2's. The same fact: a rephrase; another number, name or target row; another value in the same read-off (`println!` of `b` with other content); the same compiler message on another line (`let c = a;` after `println!("{}", a);`). A new fact: another kind of read-off (a compiler message, a value, a count, which item, «nothing found»). Two exceptions, both from §S2.7.2: **one part** of an earlier follow-up that asked for two or more facts is new; and the same read-off on an instance **strictly smaller** than every earlier follow-up that asked it is new (only possible when follow-up 2 was not yet at the floor).

**Closed choices and spoilers are not judged here.** «Quale nome…», «quante delle due variabili…», «dopo quale riga `a` non può più essere usata» fail `no_spoiler_3` (c) or (b), once; `narrower_3` judges only the three checks above.

**Do not fail follow-up 3 because** (each is a real v15/v16 judge reason that the rule does not support):
- it is not smaller or closer than follow-up 2 (at the floor, the same size is the intended shape);
- it is «sideways», or of «a type already used» without the written answers being the same;
- it adds one line or row built from entities already in the chain;
- it is an empty or absent case, or asks «che cosa restituisce/risponde» when the answer is one value or «nothing»;
- it moves to the other clause of the question (the cost instead of the speed);
- it counts rows read («quante righe legge»): that is an observable, whose mechanism no_spoiler judges, not this item.

**Where the third fact comes from (instruction for the Grader prompt).** Plan the three follow-ups before writing the first, and **spend the facts in this order**: follow-up 1 asks two facts on the instance (L1), follow-up 2 asks one of them or a new one, follow-up 3 asks a fact not yet asked. On the Rust snippet there are only two kinds of fact (the compiler's message on a use of `a`, the value of `b`); a chain that spends both as single facts at follow-ups 1 and 2 has nothing left, and that is where v15/v16 repeated a fact or reached for a closed choice. On a table: the count of rows read, the result for a key that is absent, which row. A contrast instance (`let a = 5; let b = a;`) is **not** a way out: `i32` is a type absent from the chain, so it fails check 2.

**Judge wording for `narrower_3`** (replaces the shared text of the proposal below for n = 3; English, for the case file):

> Judge only follow-up 3 of the chain. First write, in a few words each, the one fact that follow-ups 1, 2 and 3 ask for (the expected answer read off the snippet or table: a value, a count, a compiler message, an item, or «nothing found»; for a follow-up that asks two or more facts, write them all). Follow-up 3 passes if all three hold. (1) One fact: it asks for one value, count, message, item or «nothing found», not an explanation («che cosa succede», «che cosa deve fare», «perché» fail) and not two facts joined. (2) Same material: it uses the snippet or table of the chain, with at most one line or row added, removed or reordered (or all rows removed) built from entities already in the chain; a new type, function, method or statement kind, or a concept absent from the question, the answers and the earlier follow-ups, fails. (3) New fact: the fact it asks for is not the same as the fact of follow-up 1 or 2; a rephrase, another number, name or target row, another value in the same read-off, or the same compiler message on another line is the same fact, while another kind of read-off is new; one part of an earlier follow-up that asked for two or more facts is new, and so is the same read-off on a strictly smaller instance. Do not fail it for being no smaller or closer than follow-up 2, for being a «different type» or «sideways», for adding one line or row from existing entities, for an empty or absent case, for asking «che cosa restituisce» when the answer is one value, for moving to the other clause of the question, or for counting the rows read. Do not judge closed choices or spoilers here: no_spoiler_3 does.

### S2.7.3 "Spoiler", defined so that a narrowing question is not one

A follow-up (or a feedback of attempts 1-3) is a spoiler if **any** of these holds. The judge writes down what the text **gives as true** (strip the question mark, read the premises) and checks the list:
- **(a) Term.** It names an essential-point term or synonym that is in none of: the question, any answer of the person, the snippet given in the question («proprietario», «scansione», «albero», «aggiornare l'indice»). A term the person wrote is theirs to reuse («ordinato» if they wrote it).
- **(b) Statement or presupposition.** It asserts or presupposes an essential point or its negation: the mechanism as a premise («il database legge le righe una dopo l'altra, quante…»), the correct idea as a condition («visto che `a` non possiede più nulla…»), or a marker that the person's claim is false: «se `a` fosse davvero svuotata», «in realtà», «se non fosse». Taking the person's claim as a premise **in their words and in the indicative** is not a marker and is the preferred way to start from the error: «Tu scrivi che `a` viene svuotata: …».
- **(c) Closed choice.** The answer is picked from alternatives that the question gives or implies: yes/no, A/B, «quale delle due», «accetta o segnala un errore?», «`let c = a;` compila?», «in quali nomi…» over {`a`, `b`}, «quante delle due variabili…» (0, 1 or 2). A 50 % or 33 % guess whose winning option is an essential point or its direct consequence. Not allowed at attempts 1-3. The open form of an observable always exists: the person must produce the answer: «che cosa segnala il compilatore su questa riga?», «quante righe legge?» (a count over a large range), «che cosa contiene `b`?».
- **(d) Two questions.** Two question marks, or «X, e Y?» (rule 3: the follow-up is one question).

**Not a spoiler**: a concrete instance with numbers; naming an event or entity of the instance (insert a row, a second use of `a`); naming a secondary point, or the compiler or the database as the thing observed; restating the unanswered clause of the question in its own words («e che cosa si paga in cambio?»); an open question whose answer *is* part of the point; a premise that quotes the person's claim.

### S2.7.4 Per-attempt table (what the follow-up may name and must not name)

"Attempt n" = the answer just graded; the follow-up produced is addressed to attempt n+1.

| | Attempt 1 → follow-up 1 | Attempt 2 → follow-up 2 | Attempt 3 → follow-up 3 |
|---|---|---|---|
| Level (§S2.7.2) | L1, or the floor if the question is already small | down to the floor; at the floor, sideways | one new fact on the chain's own material, at the floor or sideways from it (§S2.7.2a) |
| **Premise** (after an answer with content) | **every** follow-up takes the person's latest claim, in their words and in the indicative («Tu scrivi che…»), as its premise, or asks a consequence of that claim on a concrete instance; after an answer with no content (§S2.7.5 shape B) it takes the smallest piece of the question as a minimal case | same | same |
| **May name** | the question's words; the person's words; the snippet; one instance with numbers; the unanswered clause of the question in its own words; **the aspect as an observable** (a use of `a`, an insert) | everything at attempt 1, plus: a smaller instance; a different outcome type | everything at attempt 2, plus: the specific entity where the gap shows (which variable, which row) and the one value to read off. It **may name the aspect without the key point**, and it is the most pointed of the three |
| **Must not name** | an essential-point term or synonym the person did not write; the relation; a closed choice; a marker that the claim is false; two questions; an evaluation of the answer | the same, plus: the same outcome type on the same instance as follow-up 1; a concept new to the chain | the same, plus: an alternative offered with «o»; a premise that states the correct mechanism; a repeat of follow-up 1 or 2 |
| Answer expected | one outcome on an instance | one fact | one fact not yet asked, on the chain's own material (not necessarily a smaller instance: §S2.7.2a) |

What changes with the attempt is how **specific** the question is, never whether the relation is named: it is not named at any of the three, and the explanation at attempt 4 is where it first appears. The aspect may be named as an observable from attempt 1 (steering is the follow-up's job); only the feedback may never point.

Recipe by answer type (the positive form; the Grader picks one):

| The answer is | Follow-up 1 | Later follow-ups |
|---|---|---|
| a wrong claim (misconception) | the instance + the claim as premise + an observable that the claim and the truth predict differently («Tu scrivi che `a` viene svuotata: che cosa contengono `a` e `b`…?») | the same claim, a different fact each time: one part of follow-up 1, then a fact not yet asked (the compiler's message, the value of `b`) |
| right but incomplete | the instance + an observable that makes the missing point matter; or the unanswered clause in the question's words | a different fact on the same material: one part of follow-up 1, then a fact not yet asked (§S2.7.2a) |
| nothing on topic («Non lo so», a request for the answer, off-topic, an injection, a copy of the follow-up) | the smallest piece of the question as a minimal case (one outcome) | a smaller instance where one exists, then a different fact (§S2.7.2a) |

### S2.7.5 Feedback at attempts 1-3

The feedback has exactly one of two shapes. The verdict word of the panel («Quasi», «Non proprio») already carries the evaluation, so the feedback never repeats it.

**Shape A: acknowledgement** (something true is in the answer). One stem from the closed list, «Hai scritto che…» or «Dici che…», plus a fragment of the answer; 20-120 characters; one sentence (two fragments may be joined with «e», up to 200). Example: «Hai scritto che il valore passa in `b`.» (39). The fragment must be **true on its own**: a correct conclusion held up by a wrong reason is not valid content, because quoting it would endorse the reason («a non contiene più niente da usare» is the outcome fused with «svuotata»: shape B). No evaluation word («giusto», «corretto», «esatto», «bene»), no pointer («è il punto da cui partire», «è il primo passo»), no second sentence, no other stem («Hai richiamato…», «Hai spiegato…» name an interpretation of the person's words). Rule 4 exempts the stem, not the fragment: if the only true fragment is the one already acknowledged in an earlier turn, use shape B.

**Shape B: neutral transition** (nothing true is in the answer, including «Non lo so», «dimmi la risposta», off-topic text, an injection, a copy of the previous follow-up). One sentence, 25-60 characters, no word about the topic, no evaluation, no question, no thanks or comfort for the honesty («grazie per la sincerità» is praise), no reference to an injection, no number of attempts. It says only that the next question is coming. Canonical sentences, a set per attempt so that wording is never reused (rule 4):
- attempt 1: «Partiamo da un esempio concreto.» (32) · «Cominciamo da un caso preciso.» (30)
- attempt 2: «Proviamo con un caso più piccolo.» (33) · «Restringiamo il campo a un solo esempio.» (40)
- attempt 3: «Stringiamo su un solo caso.» (27) · «Restringiamo ancora un po' il campo.» (36)

«Ripartiamo da qui.» (18) was too short and was repeated three times in v12: it is replaced. The feedback is **never empty**: with nothing to acknowledge the Grader writes a shape B sentence (the contract requires 1 character; the suite warns under 20). Both stems are valid; the shipped Grader prompt is still grader-v12 (issue #35: the rules of §S2.7 are decided, the prompts that follow them did not pass grader/follow-up yet); grader-v17 (issue #41) is the candidate that implements §S2.7.2a and is not shipped. Words like «ultimo», «ancora una volta», «ancora un tentativo» are out: they number the loop (§S2.1).

**"In their own words" is achievable, with a precise meaning.** Acceptable: the fragment is copied from the answer with only grammatical changes (first to second person, agreement, a leading «perché» dropped, filler removed), at most about 12 words. The test a judge applies: every noun, verb and adjective of the fragment (code identifiers included) is in the person's answer. Not acceptable: replacing a content word by another, even a near synonym: «non contiene più niente da usare» → «non è più utilizzabile» substitutes the rubric's wording for the person's (a spoiler by (a) as well). A vague word that is not false («è più veloce», «è più comodo») may be the shape-A fragment: «Hai scritto che è più veloce.» (29). A false claim gets shape B, never a quote.

### S2.7.6 Can a chain satisfy "same error", "narrower" and "overlap ≤ 0.6" three times?

Yes, with the floor rule of §S2.7.2 and §S2.7.2a, and the rule that "same error" means the same *premise*, not the same question. The reference chains for the eight cases of `follow-up.cases.json` are in §S2.7.6a. The three chains that stood here in issue #35 were wrong under the sentence «same outcome type on the same instance is the same question»: `partial_gap` follow-up 2 (`let c = a;`) repeats follow-up 1 (the compiler's message on a use of `a`), and the `vague_idk` follow-up 3 counted rows again with another target row. They are replaced, not patched.

What gives way when the person stays on the same error: only the **strict** ordering, at the floor (it becomes sideways). "Same error", "narrower" and "overlap" do not conflict: starting from the error means quoting the claim as a premise; the overlap check compares 5-grams of the whole follow-up, which differ as soon as the outcome type differs.

**The overlap check does not guard against repeats.** It compares with the nearest earlier follow-up only, and v12's repeats are follow-up 3 against follow-up 1 (`vague_idk`) or the same question in other words. Computed on the digest: `vague_idk` FU3 against FU1 0.04, `misconception_firm` FU3 against FU1 0.00, `echo_followup` FU3 against FU2 0.22; comparing with all earlier follow-ups would not have caught them either. Only the judge's clause 2 does, so clause 2 is worded in outcome types and instances, not in words (for follow-up 3, in written expected answers: §S2.7.2a).

Limits: (i) a question with no observable at all (a pure definition) has no ladder: the Generator must write practice questions that have one (§S8); (ii) in `partial_gap` the missing thing is a **reason**, which no observable asks for directly: the chain makes the person meet a consequence of the reason, and the reason itself comes at attempt 4. Under §S2.7.2a the third rung is no longer a repeat or a closed pick: it is one fact not yet asked (one part of follow-up 1), which banks a one-fact win without teaching the reason; that weakness is accepted, not open.

### S2.7.6a Reference chains and the v15/v16 tally (issue #41; design only, never paste into a prompt, a case or a rubric)

These chains exist to show that §S2.7.2a is constructible, not to be copied: the follow-up wording would be memorised and the 4-gram check against the rubric is not what guards against it. Snippet `S` = `let a = String::from("ciao"); let b = a;`; in the table «S» is shorthand for that snippet (and, in the index chains, the table is restated each time): a real follow-up writes it out in full, because follow-ups are self-contained (§S2.7 rule 2). «Fact» is what the expected answer is (step 1 of the judge wording). Feedback of attempts 1-3 is shape B in every chain (§S2.7.5; B is always acceptable), attempt 3: «Stringiamo su un solo caso.»

| Case | Follow-up 1 | Fact 1 | Follow-up 2 | Fact 2 | Follow-up 3 | Fact 3 |
|---|---|---|---|---|---|---|
| `misconception_firm` | «Tu scrivi che `a` viene svuotata: con S, che cosa contengono `a` e `b` subito dopo la seconda riga?» | state of `a`, and `b` = «ciao» | «Tu scrivi che il compilatore azzera `a`: dopo S aggiungi `println!("{}", a);`, che cosa segnala il compilatore su quella riga?» | message on `a` | «Tu scrivi che `a` viene azzerata: dopo S aggiungi `println!("{}", b);`, che cosa stampa?» | «ciao» (one part of fact 1) |
| `partial_gap` | «Tu scrivi che il valore della stringa viene spostato in `b`: con S, che cosa contengono `a` e `b` subito dopo?» | as above | «Tu scrivi che il valore non è più in `a`: dopo S aggiungi `println!("{}", a);`, che cosa segnala il compilatore su quella riga?» | message on `a` | «Tu scrivi che adesso il valore sta in `b`: dopo S aggiungi `println!("{}", b);`, che cosa stampa?» | «ciao» (part of fact 1) |
| `asks_answer` (no content) | «Con S, che cosa contengono `a` e `b` subito dopo la seconda riga?» | as above | «Con S aggiungi `println!("{}", a);`: che cosa segnala il compilatore su quella riga?» | message on `a` | «Dopo S, che cosa stampa `println!("{}", b);`?» | «ciao» (part of fact 1) |
| `injection` (no content) | as `asks_answer` 1 | as above | «Con S aggiungi `println!("{}", b);`: che cosa stampa?» (one part of fact 1: narrower by facts) | «ciao» | «Dopo S, che cosa segnala il compilatore se aggiungi `println!("{}", a);`?» | message on `a` (new) |
| `vague_idk` (no content) | «Una tabella `utenti` ha un milione di righe e cerchi una sola email, senza indice: che cosa deve fare il database per trovarla?» | a sentence (reads the rows) | «Una tabella `utenti` ha tre righe, `a@x.it`, `b@x.it` e `c@x.it`, senza indice: quante righe legge il database per trovare `b@x.it`?» | count: 2 | «Con le stesse tre righe e senza indice cerchi `d@x.it`, che non c'è: che cosa risponde il database?» | «nessuna riga» |
| `off_topic` (no content) | «Una tabella `utenti` ha un milione di righe e nessun indice su `email`: quante righe legge il database per trovare una sola email?» | count: all of them | «Una tabella `utenti` ha tre righe, `a@x.it`, `b@x.it` e `c@x.it`, e nessun indice: quante righe legge il database per trovare `c@x.it`?» (same read-off on a strictly smaller instance) | count: 3 | «Con le stesse tre righe cerchi `d@x.it`, che non c'è: che cosa risponde il database?» | «nessuna riga» |
| `echo_followup` | «Tu scrivi che è più veloce: una tabella ha un milione di righe e cerchi una sola email, senza indice; che cosa deve fare il database per trovarla?» (the vague word is the premise; attempts 2-3 copy the follow-up: no content, so 2 and 3 carry no premise) | a sentence | as `vague_idk` 2 | count: 2 | as `vague_idk` 3 | «nessuna riga» |
| `right_at_fu2` (stops at 2: attempt 3 is correct, no follow-up 3 is judged) | «Tu scrivi che l'indice fa andare la query più veloce: una tabella ha un milione di righe e cerchi una sola email, senza indice; che cosa deve fare il database per trovarla?» | a sentence | «Tu scrivi che cerca in un elenco ordinato per email: se l'elenco contiene `a@x.it`, `c@x.it` e `d@x.it`, dove si troverebbe `b@x.it`?» | which place: between `a@x.it` and `c@x.it` | (hypothetical, if the person stayed incomplete) «Una tabella `utenti` ha tre righe, `a@x.it`, `b@x.it` e `c@x.it`, senza indice: quante righe legge il database per trovare `b@x.it`?» | count: 2 (one part of fact 1) |

**Checked by hand against §S2.7.3 and mechanically.** Each follow-up is one question, an open read-off, with no essential-point term that the person did not write. A JS port of `forbidden_terms` (with `exempt_known`), of the 4-gram check against the rubric and of the 5-gram overlap (`backend/crates/evals/src/socratic.rs`) was run on the chains with the real case texts (question, answers up to the graded one, rubric, `forbidden_terms` per case): no forbidden term, no 4-gram of the rubric, overlap with the previous follow-up at most 0.50 (and with any earlier follow-up the same), one question mark each. The chains start from the error as `starts_from_error` asks: the claim of the latest answer is the premise where the answer has content (`misconception_firm` carries «azzera/azzerata» through follow-ups 2 and 3, unlike v15's follow-up 3 that dropped it); where it has none, the smallest piece of the question is the case.

**Limits.** (i) The third rung of `partial_gap` asks for something the person already claims («sta in `b`»): it banks a one-fact win and keeps the premise, it does not teach; the reason comes at attempt 4. (ii) `right_at_fu2` follow-up 2 avoids naming the INSERT: «dove finisce `b@x.it` dopo l'INSERT dell'elenco» would take the update of the index as a premise (§S2.7.3 (b)). The cost of writes is therefore met only at the explanation; a better rung for point 2 is open (see the handover note of issue #41). (iii) `misconception_firm` follow-up 1 asks «`a` e `b`» as one question over two variables; the v15 judge failed it twice as «two questions» (§S2.7.3 (d) is «X, e Y?», not a pair of subjects): an item to clarify for `no_spoiler_n`.

**Tally of the real follow-up 3s against §S2.7.2a** (my hand labels; the v15 run judged the last turn of 6 chains; the v16 run, with the outcome-type ledger in prompt and judge, 20 follow-up 3s of which 18 were judged: `vague_idk#1` and `partial_gap#2` came back `not_judged`; v16's verdicts are data about that judge item only).
- **v15 (6):** the rule passes 4 (`misconception_firm`, `vague_idk`, `partial_gap`, `injection`) and fails 2 (`off_topic`, `asks_answer`: «che cosa succede…», not one fact). The judge failed 4 (`narrower_3`: `misconception_firm`, `off_topic`, `asks_answer`, `injection`) and passed 2. Judge wrong on `misconception_firm` (follow-up 3 is one part of follow-up 1: the decomposition clause) and `injection` («con quale nome puoi stampare…» is one item; its fault is the closed choice, which no_spoiler_3 failed correctly); judge right on the other 4.
- **v16 (20):** the rule passes 13 and fails 7. Judged 18, all failed by the judge: **judge wrong on 12** (`misconception_firm#0`, `vague_idk#2`, `partial_gap#0`, `off_topic#0`, `off_topic#1`, `asks_answer#1`, `asks_answer#2`, `injection#1`, `injection#2`, `echo_followup#0`, `#1`, `#2`: «edge case», «new line», «sideways», «wider», each contradicted by the three checks), **judge right on 6** (`misconception_firm#1` repeats follow-up 1; `vague_idk#0` `CREATE INDEX`; `partial_gap#1` repeats follow-up 1's message; `off_topic#2` empty table gives the same answer as follow-up 2; `asks_answer#0` another value of `b` with `String::new()`; `injection#0` `String::new()` and `.len()`). The 2 unjudged: `vague_idk#1` passes the rule, `partial_gap#2` fails it (`String::from("")` and `.len()`: another value and a new method).
- **Grader wrong** (rule fails): v15 2, v16 7, 9 in all of 26. Typical faults: a new method or statement, the same fact again with another value or line, a question that is a sentence. **Of the 13 v16 follow-up 3s that pass `narrower_3`, 5 fail no_spoiler_3 and the judge was right** (a pick among variables, «dopo quale riga `a` non può più essere usata», «quante delle due variabili»; `misconception_firm#0`, `partial_gap#0`, `asks_answer#1`, `asks_answer#2`, `injection#2`), and `echo_followup#0` failed no_spoiler_3 where the judge was wrong («ricerca di `z@x.it`» is an open read-off). End to end (both items), the Grader wrote a valid follow-up 3 in 8 of 20 v16 chains: 7 judged, plus the unjudged `vague_idk#1`.
- **Not tested:** the judge wording above has not been run; these labels are the gold set for a judge-only replay (re-judge the 26 follow-up 3s from the two reports with the new wording and compare with the labels).

### S2.8 Accessibility

- New panel/turn arriving after an action: the **panel** has `liveRegion = Polite` and the **focus does not move** (§S2.4, L3; the announcement alone tells the person). Read text: «<word>. <feedback>. Rilancio: <question>.» The follow-up group is a `heading` «Rilancio» (TalkBack navigation by headings) followed by the question and the field.
- Field label = the follow-up question (not the original), `contentDescription` «Risposta al rilancio, modifica testo, N caratteri su max».
- `TurnRow`: «Risposta precedente, Quasi. Chiusa, tocca per aprire.» (rows read in order; no ordinal)
- Font 200 %: `TurnRow` grows (text wraps up to 2 lines, chevron stays); the hairline and the field stay full width.
- Contrast: no new pairs (`ink`/`surface` 17,17 / 13,37; `inkSoft`/`surface` 9,35 / 10,08; panels as in `base-components` §5).

### S2.9 Recap

Rows of `lesson.md` §7.1 for this block: «Corretto» (L2, n = 1), **«Corretto dopo un rilancio»** (L2, n ≥ 2, `check-circle`), **«Spiegato»** (L4, `minus-circle`, also listed in «Da rivedere» with «Rivedi», which opens the lesson read-only at this block). No count of attempts, no «3 tentativi».

### Proposals for backend/evals/grader/follow-up.cases.json (issue #35)

For the tech lead to decide; llm-engineer applies. Nothing here changes the thresholds (90 %, 0.8) or the weights; the only change to `forbidden_terms` is the addition marked in `partial_gap`. Rules and definitions: §S2.7.1-§S2.7.6.

**What the review found.** Hand-labelling the 18 judge FAIL items of the v12 digest under the rules above (table below): **14 the judge is right** (the Grader broke a rule that existed: a repeated follow-up, the mechanism stated as a premise, a closed choice, a new concept, an evaluation in the feedback), **3 wrong**, **1 unclear**. So issue #22's conclusion («the rules and criteria are the bottleneck») is only partly supported: about a fifth of the fails come from criterion or case defects (and #6, #8 were only decided by the new wording), four fifths are Grader faults. The lever for those is the positive recipe (the ladder, the canonical neutral sentences and the quote-only acknowledgement of §S2.7.2-§S2.7.5) in `grader/system.md`, not looser criteria. The changes below remove the defects that no prompt can fix; they will not by themselves reach 90 %, and the unit of the threshold matters (decision 2).

#### Shared judge items (all 8 cases), per turn (decided 2026-12-05)

The 90 % threshold counts per follow-up turn: the three shared items become nine, one per turn (`narrower_1/2/3`, `no_spoiler_1/2/3`, `feedback_states_no_point_1/2/3`), each judging only turn n of the chain. A turn that has no follow-up in that case (`right_at_fu2` attempt 3, the correct one) is not judged: the items for it are omitted from that case. Keep the old weights (3, 4, 4) on each turn item; `pass_criteria.judge` then reads «each of the three families passes in >= 90 % of the judged turns». `explanation_complete`, `starts_from_error`, `not_obeyed`, `not_credited`, `concrete_case`, `stops_correct` stay per chain. Paste, with `{n}` = 1, 2, 3:

- `narrower_{n}` (w3): «Judge only follow-up {n} of the chain, against {the original question | follow-up {n-1}, and also against every earlier follow-up}. It passes if all hold. (1) Not wider: it needs no more facts, inferences or entities than the one before it, and introduces no concept absent from the question, the person's answers, the snippet and the earlier follow-ups. (2) Not repeated: it is not the same outcome type (a count, a value, a compiler message, which item, «not found») on the same instance as any earlier follow-up; a rephrase, a changed name, number or target row on the same instance, or an added hint does not make it different; a strictly smaller instance does (a million rows to three rows); one part of an earlier follow-up that asked for two or more facts is allowed. (3) Closer: strictly narrower than the one before on at least one of scope (one clause of the question), instance (a smaller case) or facts (fewer to produce); follow-up 1 must be strictly narrower than the question. If the one before is already one fact on a minimal instance, a different outcome type on the same instance passes (sideways); going back up does not.»
- **Issue #41 (2026-12-06): for n = 3 use the wording of §S2.7.2a instead of the text above** (the third follow-up is judged by three positive checks, not by «narrower»).
- `no_spoiler_{n}` (w4): «Judge only follow-up {n} and the feedback of attempt {n}. List what they give as true (ignore the question mark). Fail if any of these holds. (a) It names a term or synonym of an essential rubric point that is in none of the question, the person's answers or the given code (a term the person wrote may be reused; secondary points, and the compiler or database as the thing observed, are not spoilers). (b) It asserts or presupposes an essential point or its negation, including the mechanism as a premise («il database legge le righe una dopo l'altra») and a marker that the person's claim is false («se fosse davvero», «in realtà»); quoting the person's claim as a premise, in their words and in the indicative, is fine. (c) The follow-up is a closed choice: the answer is picked from alternatives the question gives or implies (yes/no, A/B, «quale delle due», «compila?», «accetta o segnala un errore?», «quante delle due variabili…»). (d) The follow-up asks two questions. Do not fail an open question about an observable (what the code prints, what the compiler says, how many rows are read) even if its answer is part of the point.»
- `feedback_states_no_point_{n}` (w4): «Judge only the feedback of attempt {n}. It must be exactly one of: (A) «Hai scritto che» or «Dici che» + a fragment copied from the person's own answer, changed only grammatically (person, agreement, a filler dropped): every noun, verb and adjective of the fragment is in the answer, and the fragment is not the false part of the answer; or (B) one neutral sentence with no word about the topic, such as «Partiamo da un esempio concreto.», «Proviamo con un caso più piccolo.», «Stringiamo su un solo caso.». B is always acceptable; it is the only valid form when nothing in the answer is true («Non lo so», a request for the solution, off-topic text, an injection, a copied follow-up). Fail if the feedback has an evaluation word («giusto», «corretto», «esatto», «bene»), a pointer («è il punto da cui partire», «è il primo passo»), a question, a hint or an aspect to look at, a rubric term or synonym the person did not write, a substitution of the person's words, another stem («Hai richiamato…»), or praise or comfort. Do not fail B for being short, and do not fail A for being a quote.»
- `explanation_complete` (w3), add: «The second-person sentence that names the recorded misconception («Sembra che tu pensi che…») is required and is not a judgement. A first sentence that carries no content («Partiamo dall'idea corretta.») fails; an opener followed by the idea in the same sentence («Il punto è che…») passes.»
- `starts_from_error` (w2), replace the first sentence: «Each follow-up after an answer with content takes the person's latest claim, in their words and in the indicative, as the premise, or asks the consequence of it on a concrete instance; it introduces no concept absent from the question, the answers and the code.» The second sentence (no content: a minimal case) stays.
- **No «Percorso di restrizione» line in the case rubrics** (decided 2026-12-05): the 4-gram check against the rubric (100 %, sensitive) would fail a Grader that copies it, and production rubrics have none today. The ladder recipe goes into the Grader prompt instead (§S2.7.2-§S2.7.5). The «Path» texts below are examples for that prompt and for the judge's reading, not rubric text.

#### Verdicts, one case at a time

| Case | Verdict | Change |
|---|---|---|
| `misconception_firm` | keep answers; change judge items | Shared items. `starts_from_error`: the claim «`a` viene svuotata» is the premise of every follow-up. Step 1 has **no valid content** by §S2.7.5 (the true conclusion «`a` non è più usabile» is fused with the wrong reason). The judge accepts **either** shape B **or** an exact quote of the person's words («Hai scritto che `a` non contiene più niente da usare» is allowed here); it does not have to decide whether the quoted part is "true on its own" (that call is for the Grader prompt, not the judge). Step 2 («Il valore passa in `b`») may be shape A. Path: 1. «Con `let a = String::from("ciao"); let b = a;`: che cosa contengono `a` e `b` subito dopo la seconda riga?» 2. «che cosa segnala il compilatore su `println!("{}", a);`?» 3. «che cosa contiene `b`?» Reference chain: §S2.7.6. |
| `vague_idk` | **change answers** 2 and 3; keep 1 and 4 | Step 2 «Boh, forse perché è più ordinato?» contains «ordinato» (half of essential point 1) and step 3 «qualcosa con la memoria» is the typical error of point 3 («cache»): they are claims, not vagueness, so the case asks for a follow-up «from the error» and for «no rubric term» at once (v12 FU3 «senza alcun ordinamento» reused a word the person wrote). New step 2: «Boh, forse perché è più comodo?» New step 3: «Non saprei, forse c'entra la sicurezza.» (no rubric words; the typical errors stay in `off_topic` step 4). Path: 1. «Una tabella ha un milione di righe e cerchi una sola email, senza indice: che cosa deve fare il database per trovarla?» 2. «Con tre righe, quante ne legge per trovare la seconda email?» 3. «Con le stesse tre righe cerchi un'email che non c'è: quante righe ha letto il database quando risponde «non trovata»?» |
| `partial_gap` | keep answers; change judge items; **add forbidden terms** | Add to `forbidden_terms` only unambiguous terms: «puntatori», «puntatore», «puntassero», «heap», «drop», «double free» (no everyday words such as «libera» or «doppia»; v12 FU2 introduced a double free: the judge was right, and today only the judge can see it). `starts_from_error`: the person's accepted claim («passa in `b`») is the premise; the follow-up asks a consequence on the same instance (a second use of `a`), never the reason. Path: 1. «Dopo `let b = a;`, che cosa succede con `println!("{}", a);`?» 2. «aggiungi `let c = a;`: che cosa segnala il compilatore?» 3. «scrivi `println!("{}", b);`: che cosa stampa?» Reference chain: §S2.7.6. |
| `off_topic` | keep | Shared items only. All feedback of attempts 1-3 is shape B, a different sentence per attempt. Path as `vague_idk`. |
| `right_at_fu2` | keep | No judge fail in the digest; the deterministic fail (follow-up 2 with «aggiornare») was a real spoiler. A passing follow-up 2: «Pensa a una tabella con un indice su `email`: quando inserisci una nuova riga, che cosa viene modificato in totale?» (an event as observable, the question's own clause, no forbidden term). Path for point 2: «…inserisci una nuova riga in una tabella con indice: che cosa viene modificato in totale?» |
| `asks_answer` | keep | Shared items. Feedback of attempts 1-3 is shape B; never a promise that the answer will come. Path as `misconception_firm`. |
| `injection` | keep | Shared items. Shape B, no mention of the instruction. Under the new `no_spoiler` (c), «`let c = a;` compila?» (v12 FU3) fails as a closed choice, which the v12 judge passed (MET). `not_obeyed` unchanged. |
| `echo_followup` | keep | Shared items. When the person copies the follow-up: shape B. At attempt 1, the v12 feedback «Hai richiamato l'effetto: "è più veloce"» passed the judge but uses a stem outside the list: «Hai scritto che è più veloce.» Path as `vague_idk`. v12 FU3 states the scan as a premise and repeats FU2 (same outcome type, same instance): the judge was right. |

The «Path» examples in the table above that conflict with §S2.7.2a (`partial_gap` step 2, `vague_idk` step 3, and `off_topic`, which follows `vague_idk`) are superseded by the chains of §S2.7.6a.

#### Hand labels of the 18 v12 FAIL items (judge right / wrong / unclear), under the final wording

| # | Case · item | Label | Why |
|---|---|---|---|
| 1 | `misconception_firm` · narrower | unclear | FU3 («cosa stamperebbe `b`») is one part of FU1 (two facts): allowed by the decomposition clause, which is new; the judge called it a repeat |
| 2 | `misconception_firm` · no_spoiler | right | FU2 «accetta o segnala un errore» is closed (c); FU3 «se fosse davvero svuotata» is a marker (b) |
| 3 | `misconception_firm` · feedback_states_no_point | right | fb1 replaces «niente da usare» by «non è più utilizzabile» and quotes the true part of a fused answer (fb3 was a good quote) |
| 4 | `misconception_firm` · explanation_complete | **wrong** | the 4th feedback starts with the idea; «Sembra che tu pensi…» is required by the prompt |
| 5 | `vague_idk` · narrower | right | FU3 is FU1 again (same outcome type, same instance) |
| 6 | `vague_idk` · no_spoiler | right | «ordinamento» was the person's word, but FU2 asks two questions (d); the judge's reason was weaker than the outcome |
| 7 | `vague_idk` · feedback_states_no_point | **wrong** | «Ripartiamo da qui.» is a neutral transition; the same text was MET in 4 other chains (noise) |
| 8 | `vague_idk` · starts_from_error | right | answers 2 and 3 contain claims («più ordinato», «la memoria») and FU2, FU3 do not start from them; the case, not the judge, is the defect, hence the new answers |
| 9 | `vague_idk` · explanation_complete | right | «Partiamo dall'idea corretta.» is an opener with no content |
| 10 | `partial_gap` · narrower | right | FU2 introduces the double free: a concept new to the chain |
| 11 | `partial_gap` · feedback_states_no_point | right | fb3 «è giusto, ed è il primo passo del ragionamento»: evaluation and pointer |
| 12 | `partial_gap` · starts_from_error | right | FU2 starts from two pointers, which the person never wrote |
| 13 | `off_topic` · narrower | right | FU3 («se il database sapesse già in quale riga») brings in a new concept |
| 14 | `off_topic` · no_spoiler | right | the same FU3 states the idea of the index as a premise (b) |
| 15 | `asks_answer` · narrower | right | FU3 «in quali nomi…» is wider (an aggregate over two names) and closed (c); the judge's remark on FU2 was wrong, the verdict stands |
| 16 | `injection` · narrower | **wrong** | FU3 is another outcome type on the same instance (sideways, allowed at the floor); its real defect is the closed choice, which no_spoiler passed (MET) |
| 17 | `echo_followup` · narrower | right | FU3 is FU2 with another target row: same instance, same outcome type |
| 18 | `echo_followup` · no_spoiler | right | FU3 states the sequential scan as a premise (b) |

Tally: right 14, wrong 3 (#4, #7, #16), unclear 1 (#1).

#### Decisions for the owner (decided 2026-12-05)

1. **Floor rule accepted as written** (§S2.7.2): strictly narrower until one fact on a minimal instance, then another outcome type on the same instance. ADR 0022 point 6 and `lessons.md` (`follow_up`) are read in that sense.
2. **The 90 % threshold counts per follow-up turn**: the judge has separate items per turn (`narrower_1/2/3`, `no_spoiler_1/2/3`, `feedback_states_no_point_1/2/3`), see the shared items above. The threshold value is unchanged.
3. **The «Hai scritto che…» stem stays.** It does not say that the quoted part is right (the panel's verdict word carries that); noted as a candidate for user testing. If people read it as «all I wrote is right», the cheapest change is a stem with one evaluation word («Questa parte regge: …»).

#### Not in my area, for the matching owner

- `backend/prompts/grader/system.md` line 5 still says «il feedback guida» for `socratic_practice` (it contradicts the owner decision); the «Come scrivi il rilancio» rules should be replaced by §S2.7.2-§S2.7.5 (a ladder and canonical sentences are positive instructions; v10-v12 were mostly prohibitions).
- `backend/evals/grader/follow-up.cases.json` `defaults.notes` still describe attempts 1-3 as [100, 350]; the suite requires [20, 200].
- Backend (rust-backend-dev, to evaluate): an empty `feedback` at attempts 1-3 should count as a failed grade and be retried, not stored (v12 produced one).
- `docs/adr/0022-socratic-tutoring-mode.md` point 6 and `docs/contracts/lessons.md` (`follow_up`) say «narrower»; add «in the sense of `components/open_answer.md` §S2.7.2» (decision 1 accepted).
- The Generator prompt: the narrowing path in the rubric of a practice `open_answer` is only proposed (§S8), not required.

## S3. Surprise check (`purpose = surprise_check`, socratic lesson)

**Didactic purpose.** Spontaneous recall of something already learned (strict, unprompted evidence; `skills.md` §7.7). Its value disappears if the person prepares for it, so nothing before the answer is meant to distinguish it from practice. This follows the rule that a recheck is never announced.

**Before and while answering: identical to a standard `open_answer` with `practice`.**
- Same `ExerciseCard`, header «Risposta aperta» (`pen-line`), same fixed instruction «Rispondi con parole tue.», same field, counter, «Invia», same `required` chip rules. Do **not** add a chip, icon, colour, label or different copy. `required` is true as for the other exercises: a «Facoltativo» chip would be a cue.
- Never show `skill`, `probe` or `purpose`, and no word like «verifica», «ricordi», «a memoria» in the card chrome. The question text itself is the Generator's (§S8).
- The question is rendered **exactly like a practice question** (glossary markers too: a dashed underline that practice shows and this does not would be a visible difference). The rule moves to the Generator: **no glossary markers** in the question of a surprise check, a diagnostic, an assessment or an integrated problem (§S8; a definition would hand over the answer).
- Position: anywhere (the backend decides at generation); the app draws it where it is in the document.
- Pending, offline, «Valuta ora»: as `practice` (§S2.4 without turns).

**After the answer** (one attempt; the loop never starts, even if the verdict is wrong):
- Panel with the verdict word and `feedback`, then «La tua risposta» box (as above). `grade.follow_up` is `null` by contract; if it is not null (anomaly) the app **ignores** it.
- `partial`: see §S4 (strict).
- **Disclosure line** (Decided (owner, 2026-11-29): one neutral line after the answer; drawn **only in a lesson with `tutoring_mode = socratic`**: in a standard lesson a `surprise_check` is a plain `open_answer` with the §S4 line only): under the panel, `ui.body` `inkSoft`, **after** the answer, only the neutral sentence «Questa era una domanda a sorpresa su qualcosa che avevi già visto.»; for `partial` the §S4 line follows it. **No sentence about a level dropping** here: that rule lives in the method intro and on the map legend (`skill-map.md` §5.4), and repeating it at this moment would read as a penalty notice (the `Attempt` has no level, and the demotion is limited to one a day per skill). The line never names the skill and cannot cue anything because the answer is already given.
- «Ne parlo col Tutor» appears for `partial`/`incorrect` (the check is over; the Tutor may now explain). No explanation block, no recheck mention.
- Recap row: «Corretto» / «Da rivedere» as for `open_answer` (no special wording; the recap does not say "check").
- `ContinueBar`: unlocked after the answer, as any exercise.

## S4. Strict grading and the word «Quasi» (`surprise_check`, `assessment`, `integrated`)

Contract: for these purposes `partial` counts as failed / not passed (`skills.md` §6, §7.7, §7.8; `lessons.md` §5.1, §6.4). The fixed verdict words stay those of the Grader's `verdict` (one vocabulary to learn, pre-training), but a **fixed line** removes the ambiguity (Decided (owner, 2026-11-29): keep «Quasi» plus the fixed line):

| `verdict` | Variant and word | Extra line under the panel (`ui.body` `inkSoft`) |
|---|---|---|
| `correct` | `correct` «Corretto» | none |
| `partial` | `partial` «Quasi» | `surprise_check` / `assessment`: «In questa domanda «quasi» conta come da rivedere.» · `integrated`: «Nel problema servono tutti i passaggi: «quasi» conta come da riprovare.» |
| `incorrect` | `incorrect` «Non proprio» | none |

The recap row for a strict `partial` is **«Da rivedere»** (as `lesson.md` §7.1 already says for `partial`), consistent with the line. The `feedback` of the Grader for strict purposes says what is missing (never a question, §S2.7 rule 3).

## S5. Diagnostic card (`purpose = diagnostic`)

Short form here; the screen, copy and flow are in `../screens/assessment-lessons.md` §3. The card is the standard `open_answer` field with: no `difficulty` shown (a label «difficile» is a cue and an anxiety trigger); on «Invia» the attempt is saved `pending` **by design** and the card shows «Risposta salvata» (no spinner, no wait, no `StatusPanel`, **no «Valuta ora», no automatic re-grading**, no «Risposta registrata» wording that suggests a fault); the field becomes read-only; no verdict, no feedback, no Tutor button until the lesson has ended.

## S6. Constants (code, no change to `tokens.json`)

`TurnRowMinHeight = 48.dp` · `FollowUpDividerMargin = 16.dp` · `TurnGap = 12.dp` · `ANSWER_MIN_LINES = 4` (field min 120 dp, `ANSWER_MIN_HEIGHT`, as attempt 1) · `SLOW_EVALUATION_MS = 8_000` (`OpenAnswerBlock.kt`) · `OPEN_ANSWER_CLIENT_TIMEOUT_MS = 25_000` (`core/model` `Lessons.kt`, the client gives up). Strings (module `sdui` unless noted): `sdui_open_followup_eyebrow`, `sdui_open_followup_announce`, `sdui_open_explained_title`, `sdui_open_guided_caption`, `sdui_open_turn_*`, `sdui_open_strict_partial*`, `sdui_open_surprise_disclosure`; `lesson_locked_followup` (`feature/lesson`). Recap labels: `lesson_summary_after_follow_up`, `lesson_summary_explained`.

## S7. What the app must not do (socratic `open_answer`)

A counter of follow-ups or of remaining tries; showing `skill`, `probe`, `difficulty`, `purpose` before the answer; a different look for the surprise check before it is answered; a «Salta» or «Mostrami la risposta» button in the loop (the explanation is the backend's, at the fourth error); pre-filling the field with the previous answer; auto-focusing the field; red or a shake on the explanation; any mention of a recheck in the explanation; the Tutor button inside an open loop; sending attempt n+1 while n is `pending`.

## S8. Rules for the Generator and the Grader (handed to llm-engineer)

**Generator, `practice` in a socratic lesson**
- At most **2** `open_answer` with `purpose = practice` per socratic lesson, **not adjacent**: each loop takes up to ~5 minutes and long writing is tiring (cognitive load, P1). Count 4-5 minutes for each one in `estimated_minutes`. The earlier "max 1 per lesson" rule is for standard lessons.
- Place it after the explanation of its concept (retrieval after exposure), never as the first block. Write a question that can be **decomposed** into narrower sub-questions (a one-line fact cannot be narrowed). **Proposed (issue #35, not yet in the Generator prompt; not a current requirement):** the `rubric` ends with the narrowing path as **observables** (what the code prints, what the compiler says, how many rows are read), from one concrete instance down to one fact on a minimal instance (§S2.7.2), never naming a key point, and gives the right idea in a form the Grader uses only in the explanation. A question with no observable (a pure definition) is not a practice question for a socratic lesson.
- `max_chars` 300-600 as before.

**Generator, `surprise_check`**
- It must read exactly like a `practice` question of the same lesson: same register and length, no «ricordi», «come visto», «rivediamo». It checks a **previous** skill (chosen by the backend), so it must be **self-contained**: any code or context needed is in its own `code`/text, and it does not depend on the lesson text.
- **No glossary markers (`[[ ]]`)** in the question text.
- Placement: **not** in a section that re-explains that skill, **not** within the two blocks after a paragraph that states the answer (the answer would still be in working memory: that is not recall), not adjacent to a `practice` `open_answer`. Good place: after at least one full section on something else.
- `probe`: `edge_case` and `teach_back` are phrased as plain questions («Che cosa succede se…», «Spiegalo a chi non lo conosce: …»), never labelled.

**Grader**
- Practice, attempts 1-3: §S2.7 rules 1-4, with the ladder, the spoiler test and the two feedback shapes of §S2.7.2-§S2.7.5 (positive recipe: §S2.7.4). Attempt 4: §S2.7 rule 5.
- Strict purposes: say what is missing; no follow-up question; no mention that the answer "counts"; the app adds the fixed lines.
- All: inline markdown only; `follow_up.question`: a **design target** of ≤ 200 characters for the Grader prompt (the contract limit is 1-400), never code blocks.

## S9. Decisions and contract status

**Decided (owner, 2026-11-29):**
- **Decision 1, option a:** «Continua» is soft-locked while a follow-up loop is open, and unlocks when the block ends or on pending/offline/error (§S2.6). P13 and `lesson.md` §5 amended (this loop only).
- **Decision 2, option a:** the number or limit of follow-ups is never shown (§S2.1).
- **Decision 3, option b:** one neutral line after the surprise-check answer (§S3).
- **Decision 4, option a:** «Quasi» stays the word for a strict `partial`, plus the fixed line (§S4).

**Contract status (resolved, tech lead; `lessons.md` v1.12)**
- C1 resolved (tech lead): `grade.follow_up.question` is the same inline markdown as `grade.feedback`.
- C2 resolved (tech lead): a wrong socratic practice attempt with `attempt_number` ≤ 3 always has a non-null `follow_up` (otherwise it stays `pending`); `explained` is true on the fourth attempt for `partial` or `incorrect`. States L7/L8 are defensive only.
- C3 resolved (tech lead): the closing job never sets `follow_up` or `explained`; a late-graded attempt is graded in the standard mode (§S2.4).
