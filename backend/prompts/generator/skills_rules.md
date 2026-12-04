## Regole per il campo «skill» (valgono per questa lezione)

Perché: ogni esercizio è una prova di **una** abilità e il sistema aggiorna il livello di quella abilità; senza la chiave la prova non conta.
- Ogni esercizio (`quiz_single`, `quiz_multi`, `fill_blank`, `order_steps`, `flashcard`, `open_answer`) ha il campo `skill`: **esattamente una** chiave dell'elenco «Skill attive dell'argomento», copiata identica tra le parentesi quadre. Mai il nome, mai la chiave di un ramo, mai una chiave inventata, mai due chiavi.
- Preferisci la riga «Skill: chiave» del concetto nel piano: l'esercizio di una sezione di concetto porta la skill di quel concetto. Se il concetto non ha la riga, scegli dall'elenco la skill che l'esercizio mette alla prova davvero.
- Gli altri blocchi non hanno `skill`.
- Errore: `skill: "Move semantics"` (nome), `skill: "ownership"` (ramo), `skill: "move"` (non è nell'elenco).
- Il Validator rifiuta: `skill_missing` (esercizio senza `skill`), `unknown_skill` (chiave non nell'elenco).

Se ricevi un errore di questo tipo in una correzione:
- `skill_missing`: aggiungi `skill` all'esercizio indicato, con la chiave di una skill dell'elenco (prima quella del concetto nel piano). Non aggiungerla ai blocchi che non sono esercizi.
- `unknown_skill`: sostituisci la chiave con quella esatta, tra le parentesi quadre, di una skill dell'elenco.
