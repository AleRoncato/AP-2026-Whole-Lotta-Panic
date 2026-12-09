# Piano — Opponent Modeling (modulo F)

> Nota di tracciabilità: il presente piano è stato ricostruito e archiviato a posteriori, l'8 dicembre 2026, sulla base del lavoro di sviluppo già svolto. Non costituisce un piano salvato prima dell'implementazione, come richiesto da `AGENTS.md`.

1. Definire `Status`, `Presence`, `OpponentInfo` e `OpponentMemory` in `ship/src/opponents.rs`, distinguendo osservazioni attuali, informazioni storiche e dati sconosciuti.
2. Inizializzare gli avversari a partire dal roster di `StaticWorld`, escludendo la nostra nave e preservando i dati già registrati. Aggiornare la visibilità mediante `GameSnapshot`.
3. Elaborare gli eventi osservati di combattimento, diplomazia, ormeggio, dichiarazione del tesoro e navigazione, senza dedurre informazioni non disponibili.
4. Stimare in modo conservativo l'area raggiungibile dalle navi non più visibili usando l'ultimo avvistamento, il tempo trascorso e la geometria condivisa.
5. Implementare una prima euristica del valore strategico dei bersagli e un ordinamento deterministico, escludendo le navi affondate e gli alleati della nostra nave.
6. Integrare gli aggiornamenti in `update_opponents` e verificare la persistenza della memoria fra turni.
7. Scrivere 20 unit test incrementali; revisionare poi il modulo, aggiungere test mirati per gli eventi non ancora coperti e documentare le garanzie degli elementi esposti. Verificare anche la coerenza delle alleanze e la gestione degli overflow.
8. Eseguire i test di Opponents e di Ship, Clippy pedantic, `cargo fmt --all` e `git diff --check`. Registrare separatamente gli eventuali impedimenti esterni al modulo. Non modificare codice di altri autori.
9. Completare l'archivio della conversazione, verificare la diff e creare un commit atomico e convenzionale, solo dopo il completamento delle verifiche obbligatorie.

## Perimetro

Il modulo produce informazioni e valutazioni, non sceglie né esegue azioni. L'integrazione con Combat e Brain e le estensioni strategiche di F4/F5 rimangono attività successive.
