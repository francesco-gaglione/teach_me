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
| `partial` | `partial` | «Quasi» | Ciò che c'è già, e la cosa principale che manca |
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
│ │ Hai visto che il valore si sposta. Pensa a cosa    │ │  feedback of that attempt (direction, no answer)
│ │ succede al *proprietario* del valore.              │ │
│ └────────────────────────────────────────────────────┘ │
│ ─────────────────────────────────────────────────────  │  hairline line, 16 dp above and below
│ (↳) Rilancio                                           │  ui.label inkSoft, icon corner-down-right 20
│ Quanti proprietari può avere un valore in Rust?        │  grade.follow_up.question, reading.question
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
- Expanded `TurnRow`: shows, in this order, «La tua risposta» box and the feedback panel (static, no live region), 12 dp apart; hairline `line` between turns. Several rows may be open together; state is local per `block.id` + `attempt_number` and not persisted across restarts (collapsed on restore).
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
- «Invia» and its reason stack (button above, reason below) below 400 dp width or at font scale ≥ 1.3 (`StackBelowWidth = 400.dp`, `StackAboveFontScale = 1.3f`, as `skill-map.md` §11).
- Portrait with the IME open: visible height ≈ 780 − 24 (status) − 56 (TopBar) − ~300 (IME) ≈ 400 dp. The follow-up turn (eyebrow + question up to 5 lines + field of 4 lines + «Invia») is ≈ 330-400 dp, so it fits only with a short question; the scroll target is therefore the **field with the last two lines of the question above it**, never the top of the turn. The follow-up question is self-contained, so cutting the top is safe. The explained panel (§S2.5) scrolls as any panel: top of the panel 24 dp under the TopBar, then free scroll.
- Hardware keyboard rules (Ctrl+Enter) apply to phones with keyboards too.

### S2.7 Feedback rules specific to the loop (for the Grader; the UI relies on them)

1. **No spoiler in attempts 1-3; feedback only acknowledges.** `feedback` acknowledges what the person got right, in their own words (one sentence is enough; design target ≤ 200 characters, contract limit 400). If nothing is right, it is one short neutral sentence that does not hint at content. It never says which aspect to look at, never names or alludes to the missing idea: **steering is done only by `follow_up.question`**. `follow_up.question` does not contain the answer either (a yes/no question, or one whose wording is the answer, is a spoiler). Reason (owner decision, issue #22): feedback that points where to look kept stating or hinting the missing point. The "idea giusta in una frase" of the table above applies from the explanation (attempt 4) and to `correct`.
2. **Each follow-up is narrower than the last**, and it is the only steering tool (a sub-question of the original, one concept, one step) and **self-contained**: readable without the previous turns (the screen collapses them).
3. The feedback never ends with a question (it would look like a follow-up with no field): the only question of a turn is `follow_up.question`.
4. Tone: support, specific, no «Peccato», no exclamation points (design-system §10). Do not reuse the wording of the previous feedback (the old turn is one tap away).
5. The explanation (`explained = true`): the right idea, why the person's reasoning was reasonable, one small example; 200-500 characters typical, ≤ 800; no mention of a later check; no «come ti ho detto».

### S2.8 Accessibility

- New panel/turn arriving after an action: the **panel** has `liveRegion = Polite` and gets the focus (as `_exercises.md` §4). Read text: «<word>. <feedback>. Rilancio: <question>.» The follow-up group is a `heading` «Rilancio» (TalkBack navigation by headings) followed by the question and the field.
- Field label = the follow-up question (not the original), `contentDescription` «Risposta al rilancio, modifica testo, N caratteri su max».
- `TurnRow`: «Risposta precedente, Quasi. Chiusa, tocca per aprire.» (rows read in order; no ordinal)
- Font 200 %: `TurnRow` grows (text wraps up to 2 lines, chevron stays); the hairline and the field stay full width.
- Contrast: no new pairs (`ink`/`surface` 17,17 / 13,37; `inkSoft`/`surface` 9,35 / 10,08; panels as in `base-components` §5).

### S2.9 Recap

Rows of `lesson.md` §7.1 for this block: «Corretto al primo tentativo» (L2, n = 1), **«Corretto dopo un rilancio»** (L2, n ≥ 2, `check-circle`), **«Spiegato»** (L4, `minus-circle`, also listed in «Da rivedere» with «Rivedi», which opens the lesson read-only at this block). No count of attempts, no «3 tentativi».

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
- **Disclosure line** (Decided (owner, 2026-11-29): one neutral line after the answer): under the panel, `ui.body` `inkSoft`, **after** the answer, only the neutral sentence «Questa era una domanda a sorpresa su qualcosa che avevi già visto.»; for `partial` the §S4 line follows it. **No sentence about a level dropping** here: that rule lives in the method intro and on the map legend (`skill-map.md` §5.4), and repeating it at this moment would read as a penalty notice (the `Attempt` has no level, and the demotion is limited to one a day per skill). The line never names the skill and cannot cue anything because the answer is already given.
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

`TurnRowMinHeight = 48.dp` · `FollowUpDividerMargin = 16.dp` · `TurnGap = 12.dp` · `FollowUpFieldMinLines = 4` (120 dp, as attempt 1) · `GradeSlowAfter = 8.seconds` · `GradeGiveUpAfter = 25.seconds` (unchanged). Strings: `open_answer_followup_eyebrow`, `open_answer_explained_title`, `open_answer_guided_caption`, `open_answer_locked_reason_followup`, `open_answer_strict_partial_*`, `open_answer_surprise_disclosure_*`.

## S7. What the app must not do (socratic `open_answer`)

A counter of follow-ups or of remaining tries; showing `skill`, `probe`, `difficulty`, `purpose` before the answer; a different look for the surprise check before it is answered; a «Salta» or «Mostrami la risposta» button in the loop (the explanation is the backend's, at the fourth error); pre-filling the field with the previous answer; auto-focusing the field; red or a shake on the explanation; any mention of a recheck in the explanation; the Tutor button inside an open loop; sending attempt n+1 while n is `pending`.

## S8. Rules for the Generator and the Grader (handed to llm-engineer)

**Generator, `practice` in a socratic lesson**
- At most **2** `open_answer` with `purpose = practice` per socratic lesson, **not adjacent**: each loop takes up to ~5 minutes and long writing is tiring (cognitive load, P1). Count 4-5 minutes for each one in `estimated_minutes`. The earlier "max 1 per lesson" rule is for standard lessons.
- Place it after the explanation of its concept (retrieval after exposure), never as the first block. Write a question that can be **decomposed** into narrower sub-questions (a one-line fact cannot be narrowed). The `rubric` lists the narrowing path (3 steps from the whole idea to the smallest piece) and the right idea in a form the Grader uses only in the explanation.
- `max_chars` 300-600 as before.

**Generator, `surprise_check`**
- It must read exactly like a `practice` question of the same lesson: same register and length, no «ricordi», «come visto», «rivediamo». It checks a **previous** skill (chosen by the backend), so it must be **self-contained**: any code or context needed is in its own `code`/text, and it does not depend on the lesson text.
- **No glossary markers (`[[ ]]`)** in the question text.
- Placement: **not** in a section that re-explains that skill, **not** within the two blocks after a paragraph that states the answer (the answer would still be in working memory: that is not recall), not adjacent to a `practice` `open_answer`. Good place: after at least one full section on something else.
- `probe`: `edge_case` and `teach_back` are phrased as plain questions («Che cosa succede se…», «Spiegalo a chi non lo conosce: …»), never labelled.

**Grader**
- Practice, attempts 1-3: §S2.7 rules 1-4. Attempt 4: §S2.7 rule 5.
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
