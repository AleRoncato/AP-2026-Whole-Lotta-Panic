# Risultato

- Estratte le utility di attacco e inseguimento nel sottomodulo privato `combat::compute_utility`. Solo le due funzioni sono accessibili a `combat`.
- Riuniti i calcoli di scafo, continuità, minacce e alleato. I pesi specifici, i contributi di attacco e inseguimento e le regole di ammissibilità conservano il comportamento della versione iniziale del working tree.
- Spostate le costanti di scoring e documentate le condizioni di panic.

## Verifiche

- `rustfmt --edition 2024 --check ship/src/brain/combat.rs` e `git diff --check` superati.
- Un programma Rust temporaneo ha compilato il sottomodulo e confrontato ciascuna funzione con la versione iniziale su 367.416 casi, con risultati identici per tutti i casi.
- `cargo test -p ship --offline` si ferma sugli stessi errori di compilazione presenti prima del refactoring. Manca il campo `clues` in alcune inizializzazioni di `DecisionContext` e i punteggi di esplorazione usano `i32` dove è atteso `u32`.
- `cargo fmt --all -- --check` si ferma sul prefisso `d//!` già presente in `chart/src/lib.rs`. La formattazione del workspace è un prerequisito per il commit secondo AGENTS.md, quindi il refactoring resta nel working tree.

## Domande e risposte

- L'utente ha chiesto se conviene introdurre `compute_utility` e spostarvi le costanti usate solo per lo scoring. Sì, il sottomodulo privato raccoglie formule e pesi e offre a `combat` due funzioni di valutazione.
