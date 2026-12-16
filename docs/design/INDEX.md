# Indice di `docs/design/`

Apri il file alla sezione che serve (`grep -n '^#' <file>` per i numeri di riga); non leggere i file interi.

## Radice di `design/`

- [`base-components.md`](base-components.md) · 36.0 KB — Specifica dei componenti base (Button, campi, Surface, TopBar, dialog) da costruire su Compose foundation.
  - Titoli: 1. Button · 2. Campo di testo (`TeachTextField`) · 3. Card / superficie (`Surface`) · 4. Lista / riga (`ListRow`) · 5. Indicatore di stato / esito (`StatusPanel` e `StatusChip`) · 6. Barra in alto (`TopBar`) · 7. Tab (`TabRow`) · 8. Dialog di conferma (`ConfirmDialog`) · 9. Altri componenti usati dalle schermate · 10. Dialog di input, menu, chip, skeleton ed errore · 11. Checklist per android-dev · 11. Dialog su expanded (tablet orizzontale) · 12. Componenti della Chat · 13. Componenti della Mission · 14. Componenti della Lezione e dei blocchi SDUI · 15. Componenti di Lezioni, Registro e Glossario · 16. Multiutenza: nessun componente nuovo
- [`design-system.md`](design-system.md) · 39.1 KB — Design system v1: principi, tipografia, colori, spaziature, motion, accessibilità, terminologia.
  - Titoli: 0. Struttura di `tokens.json` · 1. Principi, con la loro base · 2. Linguaggio visivo "carta e inchiostro" · 3. Tipografia · 4. Stati dei componenti (regole comuni) · 5. Spacing e layout · 6. Shape e stroke · 7. Elevazione · 8. Motion · 9. Accessibilità (checklist trasversale) · 10. Voce dell'interfaccia · 11. Terminologia dell'interfaccia (italiano) · 12. Indice
- [`generator-guidelines.md`](generator-guidelines.md) · 23.8 KB — Linee guida per Grader e Recorder, lessico da usare e da evitare, controlli di qualità.
  - Titoli: 1. Lessico: parole da usare e da evitare (valido per tutti gli output visibili) · 2. Grader · 3. Recorder · 4. Note per il Planner (cosa l'interfaccia promette) · 5. Controlli di qualità (prima di consegnare un output) · 6. Lezioni dal PDF dell'utente · 7. Sintesi per il prompt del Generator: lezioni più ricche
- [`llm-key.md`](llm-key.md) · 34.8 KB — Messaggi e punti di ingresso per chiave LLM mancante, rifiutata, credito o budget giornaliero esaurito; schermata «Aggiorna l'app»; quota di spazio.
  - Titoli: 1. Principio · 2. Il componente: `LlmKeyNotice` (composizione, non componente nuovo) · 3. Cosa cambia nel flusso dell'utente · 4. Primo accesso senza chiave (guida senza bloccare) · 5. Richiesta rifiutata (`blocking`, risposta sincrona) · 6. Fallimento di job o messaggio (`error_code`) · 7. Accessibilità · 8. Cosa evitare · 9. Credito esaurito (`llm_credit_exhausted`) · 10. Budget giornaliero esaurito (`llm_budget_exceeded`) e altri stati di sistema (aggiunto 2026-11-22)
- [`quality-warnings.md`](quality-warnings.md) · 13.6 KB — Controlli del Validator (errori e avvisi non bloccanti): soglie, codici, messaggi e resa nell'app.
  - Titoli: 0. Regole comuni · 1. Errori bloccanti · 2. Avvisi non bloccanti · 3. App: dove e come si vedono · 4. Per android-dev e per il backend · 5. Decisioni del tech lead
- [`review-mvp.md`](review-mvp.md) · 10.2 KB — Revisione dell'esperienza MVP contro i principi P1-P13: cosa funziona, problemi, misure.
  - Titoli: 1. Cosa funziona · 2. Problemi, per impatto sull'apprendimento · 3. Controllo per principio (sintesi) · 4. Da rimandare dopo l'MVP · 5. Misure da raccogliere con i dati che già abbiamo
- [`tokens.json`](tokens.json) · 12.6 KB — Token del design system (colori, tipografia, spaziature), fonte dei valori.

## Componenti (`components/`)

- [`components/README.md`](components/README.md) · 28.2 KB — Catalogo dei 17 blocchi SDUI: regole comuni e linee guida per il Generator.
  - Titoli: Indice · Regole comuni a tutti i blocchi · Linee guida generali per il Generator · Costanti di lezione (per android-dev)
- [`components/_exercises.md`](components/_exercises.md) · 25.4 KB — Regole comuni a tutti gli esercizi: cornice, stati, feedback, riprova, tastiera, TalkBack.
  - Titoli: 1. Cornice: `ExerciseCard` · 2. Stati · 3. Azione di controllo · 4. Feedback (`StatusPanel`) · 5. Riprova (facoltativa) · 6. Tastiera fisica (tablet con tastiera) · 7. TalkBack · 8. Contenuti al limite · 9. Cosa il Generator deve evitare (comune) · 10. Codice di un esercizio (`code`, contratto `sdui.md` §4.1)
- [`components/ask_agent.md`](components/ask_agent.md) · 6.5 KB — Blocco che apre la Chat del Topic dalla lezione: scopo, anatomia, stati.
  - Titoli: Scopo didattico · Anatomia · Cosa succede al tocco · Stati · Accessibilità · Contenuti al limite · Linee guida per il Generator
- [`components/callout.md`](components/callout.md) · 3.3 KB — Blocco di segnalazione (info, tip, warning) costruito come StatusPanel.
- [`components/checklist.md`](components/checklist.md) · 3.2 KB — Blocco di 2-5 azioni autodichiarate da fare fuori dall'app.
- [`components/code.md`](components/code.md) · 5.9 KB — Blocco di codice di esempio: misure, stati, interazioni, accessibilità.
  - Titoli: Scopo didattico · Anatomia · Stati · Interazioni · Accessibilità · Contenuti al limite · Linee guida per il Generator
- [`components/diagram.md`](components/diagram.md) · 20.6 KB — Blocco diagram (flow, tree, cycle): quando serve, layout, tema, fallback testuale.
  - Titoli: Scopo didattico · Anatomia · Tre layout · Tema chiaro e scuro · Stati · Fallback testuale · Accessibilità · Contenuti al limite · Linee guida per il Generator
- [`components/dictation.md`](components/dictation.md) · 32.7 KB — Dettatura (speech to text) nei campi di testo libero: controllo microfono, stati, regole di inserimento, errori con testi in italiano, flusso dei permessi, interazione con la lettura ad alta voce, gruppo «Dettatura» nelle Impostazioni (scelta del motore locale/ElevenLabs e avviso sull'audio esterno).
  - Titoli: 0. Didactic purpose and principles · 1. The control: `DictationButton` · 2. States at a glance · 3. Recording · 4. Transcribing · 5. Inserted · 6. Accessibility · 7. Errors and notices · 8. First use and permission (`RECORD_AUDIO`) · 9. Read-aloud playback (`lesson-audio.md`) · 10. Content edge cases · 11. Settings: group «Dettatura» (11.1 Engine, 11.2 Language) · 12. Notes for android-dev · 13. What the Generator must avoid · 14. Open
- [`components/fill_blank.md`](components/fill_blank.md) · 6.5 KB — Esercizio di richiamo libero: completare una parola in una frase.
  - Titoli: Scopo didattico · Anatomia · Misure e token · Interazione e tastiera · Accessibilità · Contenuti al limite · Linee guida per il Generator
- [`components/flashcard.md`](components/flashcard.md) · 6.0 KB — Scheda fronte/retro dentro la lezione con autovalutazione.
  - Titoli: Scopo didattico · Anatomia · Misure e token · Stati · Interazione e tastiera · Accessibilità · Contenuti al limite · Linee guida per il Generator
- [`components/glossary_term.md`](components/glossary_term.md) · 4.6 KB — Blocco glossary_term in-flow e sheet del glossario.
- [`components/handwriting.md`](components/handwriting.md) · 46.5 KB — Scrittura a mano sulla lezione: tavolozza, gomma, sincronizzazione, proposta per il contratto.
  - Titoli: 1. Scopo didattico · 2. Il modello in una pagina · 3. Tavolozza (estende `highlight.md` §6) · 4. Aspetto del tratto · 5. Dove si scrive · 6. Gomma, Annulla e Ripeti · 7. Penna attiva sugli esercizi, su termini e link · 8. Limiti e messaggi · 9. Sincronizzazione · 10. Accessibilità · 11. Per android-dev · 12. Per il Generator (linee guida, da passare a llm-engineer) · 13. Proposta per il contratto (`lessons.md` §11, da applicare al tech lead) · Contenuti al limite e casi particolari
- [`components/heading.md`](components/heading.md) · 4.0 KB — Titoli di livello 1-3 che dividono la lezione in sezioni.
- [`components/highlight.md`](components/highlight.md) · 29.3 KB — Evidenziatore con la penna: aspetto, tavolozza, gomma, contrasti WCAG, sincronizzazione.
  - Titoli: 1. Scopo didattico · 2. Quando esiste qualcosa di visibile (regola «nessun elemento nuovo») · 3. Aspetto · 4. Il tratto (penna) · 5. Interazione con evidenziazioni esistenti (nuovo tratto con colore C) · 6. Tavolozza (strumento e colore) · 7. Gomma e tasto della penna · 8. «Rimuovi» con un tocco · 9. Selezione del testo di sistema · 10. Contrasti calcolati (WCAG 2.x, `tools/contrast_check.py`, 130 coppie per tema) · 11. Sincronizzazione e errori · 12. Accessibilità · 13. Per android-dev (riassunto) · 14. Per il Generator (linee guida) · Contenuti al limite e casi particolari
- [`components/lesson_link.md`](components/lesson_link.md) · 2.4 KB — Blocco che collega la lezione alle altre dello stesso argomento.
- [`components/missing_component.md`](components/missing_component.md) · 3.6 KB — Blocco missing_component e blocchi sconosciuti: fallback senza rompere la lezione.
- [`components/open_answer.md`](components/open_answer.md) · 90.9 KB — Open-answer exercise with Grader feedback and pending answer; socratic extension (follow-up loop, surprise check, strict grading, diagnostic card) aligned with the app.
  - Titoli: Scopo didattico · Anatomia · Stati · Feedback del Grader · Risposta registrata (pending) e reinvio · Interazione e tastiera · Accessibilità · Contenuti al limite · Linee guida per il Generator · Linee guida per il Grader · Proposte ai contratti (per il tech lead; non applicate) · Estensione socratica (S1–S9): ciclo di rilancio, domanda a sorpresa, valutazione rigorosa, diagnostic card, constants, decisions
- [`components/order_steps.md`](components/order_steps.md) · 8.5 KB — Esercizio per riordinare una sequenza causale o procedurale.
  - Titoli: Scopo didattico · Anatomia · Misure e token · Stati · Interazione · Accessibilità · Contenuti al limite · Linee guida per il Generator
- [`components/paragraph.md`](components/paragraph.md) · 6.4 KB — Blocco paragrafo e markdown inline dei campi testo.
  - Titoli: Scopo didattico · Anatomia e misure · Markdown inline (campi *md* di tutti i blocchi) · Stati · Interazioni · Contenuti al limite · Linee guida per il Generator
- [`components/primary_source.md`](components/primary_source.md) · 4.3 KB — Blocco della fonte primaria in chiusura, anche per il PDF dell'utente.
- [`components/prediction.md`](components/prediction.md) · 11.6 KB — Blocco `prediction` delle lezioni socratiche: previsione scritta prima della spiegazione, non valutata; «Continua» della sezione resta bloccato finché non è fissata o saltata; riga nel riepilogo.
  - Titoli: Prediction block · Didactic purpose · Anatomy · States · Gating of «Continua» · Revisiting the prediction · Behaviour and accessibility · What the Generator must do and avoid · Contract status
- [`components/quiz_multi.md`](components/quiz_multi.md) · 5.4 KB — Quiz a più risposte corrette: differenze rispetto a quiz_single.
  - Titoli: Scopo didattico · Anatomia · Differenze di stato/misura rispetto a `quiz_single` · Contenuti al limite · Linee guida per il Generator
- [`components/quiz_single.md`](components/quiz_single.md) · 8.5 KB — Quiz a risposta singola con feedback spiegato su ogni opzione.
  - Titoli: Scopo didattico · Anatomia · Misure e token (`ChoiceRow`, `base-components` §9) · Interazione · Accessibilità · Contenuti al limite · Linee guida per il Generator

## Schermate (`screens/`)

- [`screens/assessment-lessons.md`](screens/assessment-lessons.md) · 35.2 KB — Lezioni di verifica (`diagnostic`, `branch_assessment`, `final_assessment`): one question per step, verdicts held until the last question in both assessments, summary with outcome.
  - Titoli: 1. Didactic purpose and principles · 2. Shared presentation: one question per step · 3. Diagnostic lesson · 4. Branch assessment · 5. Final assessment and the integrated problem · 6. Summary after «Termina…» · 7. Standard mode · 7b. Phone (compact) · 8. Accessibility · 9. What these screens must not do · 10. Rules for the Generator · 11. Decisions, contract status, notes for android-dev
- [`screens/chat.md`](screens/chat.md) · 73.2 KB — Schermata Chat con il Tutor dentro l'Argomento: layout, messaggi, streaming, composer, Tutor exam sessions (indicator, abandon, resume).
  - Titoli: 1. Scopo didattico · 2. Layout expanded (tablet orizzontale, riferimento 1280 × 800 dp) · 3. Layout compact (telefono) · 4. Lista dei messaggi · 5. Markdown del Tutor · 6. Risposta in arrivo e streaming · 7. Scroll · 8. Composer · 9. Stato vuoto, errori e casi limite · 10. Card nativa di proposta della mission · 10b. Card della lezione richiesta (`LessonRequestCard`) · 10c. Puntatore al passo successivo (`PathStepCard`) · 11. Accessibilità · 12. Indicazioni per il Generator/Tutor (da passare a llm-engineer) · 13. Costanti (non in `tokens.json`; metterle in codice con questi nomi) · Aggiunte del tech lead · 14. Tutor sessions: exam indicator, abandon, resume
- [`screens/folder.md`](screens/folder.md) · 12.7 KB — Schermata Cartella: argomenti con stato in parole, creazione, rinomina, eliminazione.
  - Titoli: Scopo didattico · Layout (compact, 360 dp) · Stati · Crea argomento · Rinomina argomento · Elimina argomento · Elimina / rinomina la cartella da qui · Spostare un argomento in un'altra cartella: **rimandato** · Accessibilità · Evitare · Expanded / tablet orizzontale (layout principale)
- [`screens/home.md`](screens/home.md) · 32.7 KB — Schermata Home: cartelle, ripasso di oggi (con filtro per argomento); layout tablet e telefono.
  - Titoli: Scopo didattico · Layout (compact, 360 dp) · Stati · Crea cartella · Rinomina cartella · Elimina cartella · Accessibilità · Evitare · Expanded / tablet orizzontale (layout principale, ADR 0003) · Ripasso di oggi
- [`screens/lesson-audio.md`](screens/lesson-audio.md) · 22.1 KB — Read-aloud: Ascolta control per block, continuous reading, on-request audio (#75), settings (4.1 engine choice, #64).
  - Titoli: 0. Principi · 1. Controllo «Ascolta» per blocco · 2. Segno «ora in lettura» · 3. «Ascolta la lezione» (lettura continua) · 4. Impostazioni → sezione «Ascolto» · 5. Cosa deve evitare il Generator · 6. Token e icone · 7. Aperto · Changelog
- [`screens/lesson-call.md`](screens/lesson-call.md) · 26.6 KB — Voice-call bar docked at the bottom of the lesson (tablet and phone): speaking indicator, time and 30-min limit, mute, End call, paused exercise, monthly minutes warning, lifecycle states (#111).
  - Titoli: 0. Principles and what is decided · 1. Where the call starts (entry point) · 2. The bar: anatomy · 3. Speaking indicator · 4. Lifecycle states · 5. Paused on an exercise · 6. Elapsed time and the 30-minute limit · 7. Monthly minutes warning (before starting, non-blocking) · 8. Mute · 9. End call · 10. Microphone permission and first use · 11. Read-aloud during a call · 12. Constants (new; tokens not in `tokens.json`) · 13. Accessibility · 14. Notes for android-dev · 15. Open (for the tech lead / owner)
- [`screens/lesson.md`](screens/lesson.md) · 49.1 KB — Schermata Lezione: documento in sezioni, flusso, obbligatorietà, riepilogo, stati.
  - Titoli: 1. Scopo didattico · 2. Modello: documento → sezioni · 3. Layout expanded (≥ 840 dp) di riferimento: 1280 × 800 dp · 4. Regole di flusso · 5. Obbligatorietà e sblocco · 6. Tastiera fisica (tablet con tastiera) · 7. Riepilogo (dopo «Completa lezione») · 8. Stati della schermata · 9. Accessibilità · 10. Proposte ai contratti (per il tech lead; non applicate)
- [`screens/login.md`](screens/login.md) · 20.3 KB — Schermata di accesso: primo accesso, campi, errori, sessione finita.
  - Titoli: Scopo · Quando si vede · Layout (compact, 360 dp), primo accesso · Campi · Pulsante «Accedi» · Stati ed errori (testi definitivi) · Variante *Sessione finita* e *Aggiornamento*: l'avviso del motivo · Focus e tastiera: riepilogo · Accessibilità · Cosa non c'è (di proposito)
- [`screens/mission.md`](screens/mission.md) · 39.5 KB — Card di proposta della mission, vista Mission e testi definitivi.
  - Titoli: 1. Scopo didattico · 2. La card di proposta (`MissionCard`) · 3. Cosa succede dopo la conferma · 4. Vista Mission dell'argomento · 5. Chip di stato e ricerca delle fonti per `researching` · 6. Accessibilità · 7. Testi definitivi (riepilogo) · 8. Cosa evitare
- [`screens/next-step.md`](screens/next-step.md) · 26.7 KB — Prossimo passo nel tab Lezioni (socratica): tabella kind × reason (con `no_active_skills`), scelta chat o lezione, avvio del passo; `StandardAssessmentHint` segnato come non implementato.
  - Titoli: 1. Didactic purpose · 2. Screen composition (tab Lezioni) · 3. Every `kind` x `reason` pair · 4. `ViaChoice`: chat or lesson · 5. Starting a step: `POST next-step/start` · 6. Standard mode: `StandardAssessmentHint` · 7. Intro screen: where it is triggered (summary) · 8. Accessibility · 9. Avoid · 10. Constants (code, no change to `tokens.json`) · 11. Notes for android-dev · 12. Open (for the tech lead / owner)

- [`screens/progress.md`](screens/progress.md) · 20.8 KB — Tab «Cosa sai»: Registro delle competenze dimostrate e Glossario.
  - Titoli: 1. Scopo didattico · 2. Struttura della tab · 3. Registro («Cosa hai dimostrato») · 4. Glossario · 5. Motion · 6. Costanti · 7. Proposte ai contratti (per il tech lead) · 8. Aperto
- [`screens/resources.md`](screens/resources.md) · 53.7 KB — Tab Fonti: stati della ricerca, gaps, card delle fonti, documenti caricati.
  - Titoli: 1. Scopo didattico · 2. Posizione, presenza e tab iniziale · 3. Layout · 4. Stati della tab · 5. Gaps: «Cosa non ho trovato» · 6. Rifacimento dopo un cambio di mission · 7. Come chat e pannello Mission segnalano la ricerca · 8. Card di una fonte (`ResourceRow`) · 9. Motion · 10. Proposte di contratto (per il tech lead) · 11. Aperto · 12. Indicazioni per llm-engineer (Researcher) · 13. «I tuoi documenti» (PDF caricati)
- [`screens/review.md`](screens/review.md) · 43.9 KB — Schermata Ripasso: fronte, retro, «Apri la lezione», voto, annulla, sessione (anche filtrata per argomento), coda offline.
  - Titoli: 1. Scopo didattico · 2. Flusso · 3. Misure comuni · 4. Fronte, rivelazione, retro · 5. Dopo il voto: annulla (`UndoRow`) · 6. Menu ⋮ (azioni della scheda) · 7. Sessione, arretrato e fine · 8. Voti offline: coda locale · 9. Responsive · 10. Tastiera fisica e accessibilità · 11. Stati e testi · 12. Cosa evitare
- [`screens/settings.md`](screens/settings.md) · 30.6 KB — Impostazioni: account, chiave LLM, password, ripasso, notifiche, Ascolto (motore e voci ElevenLabs) e Dettatura in sintesi, connessione, licenze.
  - Titoli: Scopo · Layout (compact, 360 dp) · Sezione Account · Sezione Chiave LLM · Sezione Password → sotto-schermata «Cambia password» · Sezioni Ascolto e Dettatura (motore e voce) · Sezione Connessione · Righe di servizio · Stati dei controlli · Accessibilità · Casi particolari · Cosa non c'è (di proposito) · Sotto-schermata: Componenti mancanti · Sotto-schermata: Licenze open source
- [`screens/skill-map.md`](screens/skill-map.md) · 39.3 KB — Skill map (third voice of the «Cosa sai» tab): states from proposal to confirmed, branches, levels, final assessment; parts the app does not implement are marked (§13 item 6).
  - Titoli: 1. Didactic purpose · 2. Where it lives · 3. States of the screen · 4. Anatomy · 5. Layout · 6. Final assessment block («Verifica finale») · 7. Standard versus socratic: what differs on the map · 8. Interactions · 9. Accessibility · 10. What the generator and the app must avoid · 11. Constants (code, no change to `tokens.json`) · 12. Notes for android-dev · 13. Open (for the tech lead / owner)

- [`screens/socratic-flow.md`](screens/socratic-flow.md) · 27.6 KB — Flusso guidato della modalità socratica (issue #57): tabella delle transizioni (missione salvata, mappa in preparazione/proposta/confermata, diagnosi, ramo completato), `PathStepCard` nativa in chat, atterraggio automatico in Lezioni dopo la conferma, trigger del foglio del metodo, testo del ciclo per ramo.
  - Titoli: 1. Didactic purpose · 2. Transitions · 3. `PathStepCard` · 4. After «Conferma le abilità» · 5. Method sheet · 6. The per-branch cycle in the lessons · 7. Prediction block (summary) · 8. Constants · 9. Notes for android-dev · 10. Open
- [`screens/suspended.md`](screens/suspended.md) · 10.0 KB — Schede sospese dall'utente e loro riattivazione.
  - Titoli: 1. Scopo e accesso · 2. Layout · 3. Riattivazione · 4. Stati della lista · 5. Accessibilità e stringhe · 6. Evitare
- [`screens/topic.md`](screens/topic.md) · 37.1 KB — Schermata Argomento con tab (Lezioni, Chat, Cosa sai, Fonti, Mission): struttura, chip di stato, tab Lezioni.
  - Titoli: Struttura della schermata · Scopo didattico · Contenuto delle tab · Accessibilità · Evitare · Fonti nella schermata Argomento · Struttura delle tab: Lezioni e «Cosa sai» · Lezioni che seguono il tuo PDF

- [`screens/topic-settings.md`](screens/topic-settings.md) · 22.2 KB — Impostazioni dell'argomento: modalità socratica o standard, livello obiettivo, «Cosa cambia», introduzione al metodo.
  - Titoli: 1. Didactic purpose · 2. Entry points · 3. Settings screen · 4. «Cosa cambia» · 5. Introduction to the method («Come funziona») · 6. Saving · 7. Accessibility · 8. What the generator and the app must avoid · 9. Constants (code, no change to `tokens.json`) · 10. Notes for android-dev · 11. Open (for the tech lead / owner)

## Strumenti (`tools/`)

- [`tools/contrast_check.py`](tools/contrast_check.py) · 11.5 KB — Script Python che verifica i contrasti WCAG delle coppie colore.

## Campioni JSON (una riga per cartella)

- **`samples/`**: 2 file JSON di lezioni di esempio (`lesson-01`, `lesson-02`). Da non leggere: servono ai test.
