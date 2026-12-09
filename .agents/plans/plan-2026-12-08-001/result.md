# Opponents - Discussion and implementation results

## Stato del lavoro

Il modulo F (Opponent Modeling) della nave Backstabber è stato sviluppato in `ship/src/opponents.rs`, sulla branch
`feat/ship-interactions`. La versione di base conserva la conoscenza degli avversari, elabora gli eventi osservati,
stima le posizioni raggiungibili e ordina i potenziali bersagli. Il modulo non decide né esegue azioni: fornisce
informazioni e valutazioni agli altri componenti della Ship.

Lo studente ha sviluppato l'implementazione iniziale e i primi 20 test attraverso un percorso guidato, proponendo
soluzioni, discutendo gli errori e verificando il codice. ChatGPT ha fornito spiegazioni, esempi, suggerimenti,
correzioni e, quando necessario, implementazioni parziali o complete. Nella revisione conclusiva ChatGPT ha fornito
direttamente una versione revisionata del file, documentazione Rust in inglese, correzioni funzionali, sei ulteriori
test e le correzioni ai warning Clippy specifici del modulo. Lo studente ha integrato i file e svolto la validazione sul
proprio ambiente locale. ChatGPT non ha modificato direttamente il repository Git.

La versione revisionata ha superato tutti i 26 test del modulo. Restano da completare alcune estensioni strategiche,
l'integrazione con gli altri componenti e le verifiche globali del progetto.

## Percorso della discussione

- La discussione è iniziata dall'analisi dei documenti del progetto, dei moduli E, F e G e dei file Rust esistenti. Lo
  studente ha chiesto un percorso di apprendimento incrementale, non una soluzione da copiare senza comprenderla.
- Dopo la prima implementazione di Diplomacy, il lavoro si è concentrato sulla distinzione tra stato vitale, visibilità
  attuale e ultimo avvistamento. Sono stati definiti `Status`, `Presence`, `OpponentInfo` e `OpponentMemory`.
- Sono state discusse le responsabilità di World, Memory e Opponents, evitando di duplicare i tipi condivisi. In attesa
  delle dipendenze del gruppo, sono state sviluppate le parti indipendenti; successivamente è stato integrato
  `Observed<T>`.
- Lo studente ha implementato progressivamente gli aggiornamenti della memoria, gli eventi di combattimento, le
  alleanze, gli ormeggi, le dichiarazioni e gli affondamenti causati dalle rocce, con spiegazioni e revisioni dell'IA.
- Sono state progettate la stima geometrica conservativa dell'area raggiungibile, una prima euristica del valore
  strategico e la selezione deterministica dei bersagli.
- Il testing è stato organizzato in 20 casi incrementali, con mappe e snapshot fittizi. Durante la scrittura sono stati
  approfonditi pattern matching, `Option`, riferimenti, borrowing, ownership, iteratori e collezioni ordinate.
- Sono state integrate modifiche del gruppo a World e Memory; in particolare, lo stato della nostra alleanza è stato
  spostato in Memory. È stata discussa la separazione fra la memoria degli avversari e lo stato della nostra nave.
- La revisione finale ha aggiunto documentazione, semplificato il codice, rafforzato la coerenza delle alleanze, gestito
  gli overflow aritmetici e aggiunto sei test. Dopo la validazione locale, sono stati corretti quattro warning Clippy
  specifici di Opponents.

## Decisioni emerse dalla discussione

- `Status` distingue `Unknown`, `Afloat` e `Sunk(Round)`; `Presence` distingue `NeverSeen`,
  `Visible { position, round }` e `LastSeen(Observed<Cell>)`. Perdere di vista una nave non equivale a un affondamento.
- Le osservazioni conservano il round di acquisizione. Un dato storico sullo scafo o sull'ormeggio non garantisce che
  quel dato sia ancora attuale.
- `BTreeMap<ShipId, OpponentInfo>` mantiene i record degli avversari in ordine deterministico; `BTreeSet<IslandId>`
  evita di contare più volte una stessa isola visitata.
- L'inizializzazione dal roster esclude la nostra nave e preserva i record esistenti. L'aggiornamento elabora gli eventi
  ricevuti, aggiorna la visibilità e riconcilia la nostra alleanza con lo snapshot.
- Un affondamento viene registrato soltanto in presenza di un evento che lo conferma. La successiva osservazione di una
  nave già nota come affondata non la riporta in vita.
- Un affondamento rimuove l'ormeggio e i riferimenti alle alleanze della nave. La revisione gestisce anche la
  sostituzione di un'alleanza e la rottura di un'alleanza precedente senza cancellare quella nuova.
- `reachable_area` restituisce un insieme vuoto per una nave affondata, la posizione osservata per una nave visibile e
  tutte le celle d'acqua per una nave mai vista. Per l'ultimo avvistamento usa la distanza esagonale e un raggio pari ai
  round trascorsi più uno, con aritmetica saturante. È una sovrastima geometrica, non un calcolo dei percorsi legali.
- `target_value` assegna tre punti per ogni isola distinta visitata e un punto per un ormeggio registrato; una nave
  affondata vale zero. I pesi costituiscono un'euristica provvisoria, non una misura degli indizi posseduti.
- `target_candidates` esclude le navi affondate e gli alleati della nostra nave, ordinando per punteggio decrescente e,
  a parità, per ID crescente. La lista non garantisce che un attacco sia legalmente eseguibile.
- `update_opponents` riceve la memoria precedente e restituisce quella aggiornata, conservando i dati utili tra round
  successivi.
- Le firme esistenti sono state mantenute durante la revisione. Gli elementi `pub(crate)` sono documentati in inglese;
  le condizioni di panic di `reachable_area` sono esplicitate. `#![allow(dead_code)]` resta temporaneo in attesa dei
  consumatori del modulo.

## Validazione

Le verifiche sono state eseguite dallo studente sul repository locale; i risultati derivano dagli output del terminale
forniti nella conversazione.

| Comando                                                     | Risultato                                                                                                                                                                   |
|-------------------------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `cargo test -p ship opponents::tests`                       | Versione iniziale: 20 test superati. Versione finale dopo le correzioni Clippy: 26 superati, 0 falliti, 195 filtrati.                                                       |
| `cargo test -p ship`                                        | Dopo la revisione, prima delle ultime correzioni stilistiche: 220 superati, 0 falliti, 1 ignorato; 0 doctest.                                                               |
| `cargo clippy -p ship --all-targets -- -W clippy::pedantic` | Quattro warning di Opponents individuati e corretti. Presenti anche warning in altri moduli.                                                                                |
| Clippy con filtro `grep` su `ship/src/opponents.rs`         | Dopo le correzioni, nessuna segnalazione relativa al file nell'output fornito. Il filtro non prova da solo il successo del comando completo o l'assenza di warning globali. |
| `cargo fmt --all` e `cargo fmt --all --check`               | Bloccati dall'errore sintattico `d//!` alla prima riga di `chart/src/lib.rs`.                                                                                               |
| `cargo fmt -p ship -- --check`                              | Nessun output riportato dallo studente.                                                                                                                                     |
| `git diff --check`                                          | Nessuna segnalazione nell'output fornito.                                                                                                                                   |
| `git status --short`                                        | Prima della creazione dei documenti: modificati `ship/src/agent.rs` e `ship/src/opponents.rs`.                                                                              |

### Copertura dei test

| Gruppo                           | Test                                                                                                                                                                                                                       | Numero |
|----------------------------------|----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|-------:|
| Inizializzazione e registrazione | `test_new_opponent`, `test_register_opponent`, `test_duplicate_opponent`, `test_unknown_opponent`                                                                                                                          |      4 |
| Visibilità e stato               | `test_observe_opponent`, `test_lose_sight`, `test_mark_sunk`, `test_sunk_opponent_cannot_revive`                                                                                                                           |      4 |
| Eventi                           | `test_combat_events`, `test_combat_sinking`, `test_island_events`, `test_alliance_events`                                                                                                                                  |      4 |
| Area raggiungibile               | `test_reachable_area_sunk`, `test_reachable_area_visible`, `test_reachable_area_never_seen`, `test_reachable_area_last_seen`                                                                                               |      4 |
| Strategia e integrazione         | `test_target_value`, `test_target_candidates_exclusions`, `test_target_candidates_order`, `test_update_opponents`                                                                                                          |      4 |
| Revisione assistita dall'IA      | `test_miss_preserves_observed_hull`, `test_confirmed_sinking_events`, `test_unconfirmed_sinking_events`, `test_treasure_declaration`, `test_alliance_replacement_and_stale_break`, `test_snapshot_alliance_reconciliation` |      6 |
| Totale                           | Tutti superati nella validazione finale del modulo                                                                                                                                                                         |     26 |

## Passaggi della discussione: domande, proposte e risposte

Ricostruzione sintetica dei passaggi tecnici sul modulo F e sulle dipendenze direttamente pertinenti, basata sulla copia
della conversazione fornita dallo studente, sui tentativi di codice, sul sorgente e sugli output di validazione. Le
domande includono osservazioni e proposte; le risposte descrivono gli esiti del confronto e le scelte implementate, non
citazioni letterali. La copia disponibile non contiene tutte le risposte originali dell'IA; questa sezione non
costituisce una trascrizione integrale e non garantisce l'inclusione di ogni scambio richiesto da `AGENTS.md`.

| Domanda o proposta discussa                                                            | Risposta ed esito del confronto                                                                                                                                                                                                                |
|----------------------------------------------------------------------------------------|------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| Come organizzare il lavoro imparando Rust?                                             | Procedere per piccoli esercizi, tentativi dello studente, revisione e test, seguendo i moduli assegnati.                                                                                                                                       |
| Come individuare la branch e i file pertinenti?                                        | Verificare branch e status Git; i file di competenza sono `diplomacy.rs`, `opponents.rs` e `combat.rs`.                                                                                                                                        |
| Come lavorare quando il common code e Memory sono incompleti?                          | Sviluppare le parti indipendenti e adattarle quando le API effettive sono disponibili, senza inventare tipi condivisi definitivi.                                                                                                              |
| Le informazioni sugli avversari non dovrebbero stare in Memory?                        | Opponents conserva i record specifici dei rivali; Memory gestisce lo stato persistente della nostra nave e fornisce `Observed<T>`. Coordinare il confine con il gruppo.                                                                        |
| Perché separare `Status` e `Presence`?                                                 | Lo stato vitale e la conoscenza della posizione sono indipendenti: una nave non visibile può essere ancora a galla.                                                                                                                            |
| Come inizializzare `OpponentInfo`?                                                     | ID noto, stato sconosciuto, nessun avvistamento, contatori a zero, `Option` assenti e collezioni vuote.                                                                                                                                        |
| Come confrontare `Status::Sunk` senza conoscere il round?                              | Usare `matches!(self.status, Status::Sunk(_))`, ignorando il valore associato.                                                                                                                                                                 |
| Come aggiornare un avversario visibile?                                                | Registrare posizione e round, impostare `Afloat`, ma non modificare lo stato di una nave già nota come affondata.                                                                                                                              |
| Come funziona `lose_sight`?                                                            | Estrarre posizione e round da `Visible` mediante pattern matching e conservarli in `LastSeen`, senza aggiornare artificialmente il round.                                                                                                      |
| Come registrare un affondamento?                                                       | Conservare il primo round confermato, terminare la visibilità corrente, rimuovere ormeggio e alleanza; non permettere la reviviscenza del record.                                                                                              |
| Come organizzare i record in `OpponentMemory`?                                         | Usare una `BTreeMap` indicizzata per `ShipId`; collocare i metodi che modificano singoli record in `OpponentInfo` e quelli che gestiscono più record in `OpponentMemory`.                                                                      |
| Come evitare di sovrascrivere un avversario già registrato?                            | Controllare l'esistenza della chiave; nella revisione usare `entry(id).or_insert_with(...)` preservando i dati precedenti.                                                                                                                     |
| Come funzionano `get` e `get_mut`?                                                     | Restituiscono rispettivamente `Option<&OpponentInfo>` e `Option<&mut OpponentInfo>`; non è necessario ricostruire manualmente l'`Option`.                                                                                                      |
| Come ricavare le navi dal codice del collega?                                          | Consultare `StaticWorld::roster()` e `StaticWorld::id()`, escludendo il nostro ID.                                                                                                                                                             |
| Come aggiornare la visibilità attraverso lo snapshot?                                  | Iterare i record mutabili, consultare `visible_ship(id)` e chiamare `observe` oppure `lose_sight`.                                                                                                                                             |
| Come memorizzare un attacco ricevuto o un colpo a segno?                               | Registrare il round dell'attacco in `shot_us` e incrementare `hits_by_us` per gli esiti `Hit` o `Kill`; un `Miss` non modifica lo scafo osservato.                                                                                             |
| Come gestire gli eventi di combattimento?                                              | Usare `match` e recuperare il record mutabile della nave coinvolta, senza modificare direttamente l'identificativo `ShipId`.                                                                                                                   |
| Quale comportamento deve avere `ShotOutcome::Kill`?                                    | Registrare il colpo e l'affondamento, non impostare `Afloat`.                                                                                                                                                                                  |
| Come usare il valore `enemy_hull_hp`?                                                  | Estrarlo dal pattern di `Hit`, dereferenziarlo quando l'evento è preso in prestito e memorizzarlo con il round tramite `Observed::new`.                                                                                                        |
| I metodi dell'alleanza del collega servono anche a Opponents?                          | I record degli avversari hanno propri metodi di aggiornamento; non chiamare ricorsivamente `set_ally` o `remove_ally`, né duplicare lo stato autorevole della nostra alleanza.                                                                 |
| Come gestire formazione e rottura di alleanze tra rivali?                              | Aggiornare entrambi i record quando presenti; la revisione elimina riferimenti precedenti e rimuove solo le relazioni corrispondenti all'evento di rottura.                                                                                    |
| Come registrare le visite alle isole?                                                  | Inserire l'ID nel `BTreeSet` e memorizzare l'ormeggio osservato, distinguendo l'isola visitata dalla registrazione della nave.                                                                                                                 |
| Come gestire `Moored` e `Unmoored`?                                                    | Usare un `match` direttamente sull'evento; cancellare l'ormeggio soltanto se corrisponde all'isola indicata.                                                                                                                                   |
| Come conservare le dichiarazioni del tesoro?                                           | Registrare la coppia `(round, cell)` nel vettore dell'avversario che ha dichiarato.                                                                                                                                                            |
| Come riconoscere un affondamento osservato da terzi?                                   | Controllare esplicitamente `ObservedResult::Killed`, non confrontare il risultato con se stesso o con un booleano.                                                                                                                             |
| Come gestire `NavigationEvent::RockStruck`?                                            | Estrarre `ship` e `sunk` con pattern matching; registrare l'affondamento soltanto quando `sunk` è vero.                                                                                                                                        |
| Perché passare il round ai metodi che elaborano gli eventi?                            | Per datare l'informazione usando `observation.round`; adeguare le chiamate quando la firma cambia.                                                                                                                                             |
| `reachable_area` va definita fuori dall'`impl`?                                        | Sì: è una funzione del modulo che riceve esplicitamente avversario, round e mappa; non richiede un receiver `self`.                                                                                                                            |
| Cosa restituisce l'area per una nave mai vista?                                        | Tutte le celle d'acqua della mappa, senza inventare un punto di partenza.                                                                                                                                                                      |
| `collect()` è un iteratore?                                                            | No, è un metodo che consuma un iteratore e raccoglie gli elementi in una collezione, qui `Vec<Cell>`.                                                                                                                                          |
| Come calcolare l'area dopo l'ultimo avvistamento?                                      | Usare `Observed::age(now)`, aggiungere prudentemente un round e includere le celle d'acqua con distanza minore o uguale al raggio.                                                                                                             |
| Perché non ricostruire esattamente il percorso del rivale?                             | Le azioni e lo scheduling non sono completamente noti; la sovrastima geometrica evita esclusioni basate su informazioni non disponibili.                                                                                                       |
| Come calcolare il valore delle isole visitate?                                         | Usare `len()` sul set, senza contatore manuale; aggiungere il bonus per l'ormeggio registrato. Nella revisione, saturare gli overflow.                                                                                                         |
| Come escludere un bersaglio affondato o alleato?                                       | Saltare il record mediante `continue`, senza rimuoverlo dalla memoria; usare `world.id()` per identificare la nostra nave.                                                                                                                     |
| Come ordinare i candidati se il ritorno richiesto è `Vec<ShipId>`?                     | Calcolare coppie ID-punteggio, ordinarle e ricavare gli ID; nella revisione esplicitare il criterio di spareggio tramite `Reverse(score)` e ID.                                                                                                |
| Come conservare la memoria tra un round e l'altro?                                     | Passare la memoria a `update_opponents`, inizializzare senza sovrascrivere, elaborare eventi e snapshot, restituire la memoria aggiornata.                                                                                                     |
| Come compilare soltanto la propria parte?                                              | `cargo check -p ship` verifica il crate, non un singolo file Rust; `cargo test -p ship opponents::tests` seleziona i test del modulo ma compila le dipendenze necessarie.                                                                      |
| Come integrare modifiche dei compagni senza perdere il lavoro locale?                  | Verificare lo stato Git, usare stash e pull in modo controllato, recuperare soltanto le modifiche locali pertinenti e verificare la compilazione.                                                                                              |
| Come gestire la modifica di Diplomacy e lo spostamento di AllianceState in Memory?     | Integrare la PR del collega, aggiornare i riferimenti alle API effettive e non ripristinare indiscriminatamente il vecchio modulo.                                                                                                             |
| Come risolvere la mancata corrispondenza fra file mostrati nell'IDE e branch Git?      | Controllare lo stato effettivo del repository e riaprire o aggiornare i file nell'IDE prima di modificare il sorgente.                                                                                                                         |
| Come verificare una nuova memoria e un record duplicato?                               | Controllare campi iniziali, registrazione, lookup assente e conservazione dei dati dopo una registrazione ripetuta.                                                                                                                            |
| Come confrontare una variante enum contenente dati in un test?                         | Costruire la variante completa, ad esempio `Presence::Visible { position, round: 5 }`, e confrontare anche i valori associati.                                                                                                                 |
| Quali casi verificare per affondamento e perdita di visibilità?                        | Conservazione dell'ultimo avvistamento, pulizia di alleanza e ormeggio e impossibilità di riportare in vita una nave affondata.                                                                                                                |
| Come costruire osservazioni fittizie per i test?                                       | Creare `Observation` con round ed evento, elaborarla e controllare il record aggiornato.                                                                                                                                                       |
| Come creare una mappa e uno snapshot per testare l'area?                               | Usare `DefaultMap::try_new`, un disco esagonale di raggio 2, una cella isola e `SnapshotBuilder`; aggiungere `make_test_world` per il roster.                                                                                                  |
| Perché nel test dell'area mai vista ci sono 18 celle?                                  | Il disco di raggio 2 contiene 19 celle, di cui una è un'isola; i test controllano anche la corrispondenza con `water_cells()`.                                                                                                                 |
| Come testare il raggio dell'ultimo avvistamento?                                       | Verificare il raggio 1 al round dell'osservazione e il raggio 2 al round successivo, includendo il confine ed escludendo la terra.                                                                                                             |
| Da dove ricavare il punteggio atteso nei test e quali round usare?                     | Dai pesi dell'euristica; scegliere round fittizi coerenti e controllare visite distinte, duplicati, ormeggio, partenza e affondamento.                                                                                                         |
| Come verificare esclusioni e ordinamento dei bersagli?                                 | Costruire un roster con alleato, affondato e avversari con diversi punteggi; verificare anche la parità e lo spareggio per ID.                                                                                                                 |
| Perché non posso prendere più riferimenti mutabili dalla stessa mappa prima di usarli? | `get_mut` richiede un prestito mutabile esclusivo; completare l'uso del primo riferimento prima di ottenere il successivo.                                                                                                                     |
| Perché più `get_opponent` sono invece ammessi?                                         | I riferimenti immutabili possono coesistere. Dopo il loro ultimo utilizzo, il prestito termina e la memoria può essere trasferita alla funzione di aggiornamento.                                                                              |
| Come gestire `unwrap` e `None` nei test?                                               | Usare `unwrap` quando l'esistenza del record è parte della precondizione; per un record assente usare `is_none()`. `unwrap` consuma l'`Option`.                                                                                                |
| Perché il ventesimo test non veniva riconosciuto correttamente?                        | Controllare la chiusura del test precedente e la posizione delle parentesi; mantenere i test come funzioni separate nello stesso modulo.                                                                                                       |
| Cosa verifica il test di integrazione finale?                                          | Roster senza la nostra nave, visibilità, attacco ricevuto, nave mai vista, perdita di visibilità al round successivo e conservazione dei dati storici.                                                                                         |
| Quali modifiche sono state introdotte dall'IA nella revisione conclusiva?              | Documentazione, refactoring, aritmetica saturante, coerenza delle alleanze e sei test aggiuntivi, mantenendo le firme esistenti.                                                                                                               |
| Come risolvere i warning Clippy di Opponents?                                          | Sostituire il wildcard con la variante nota e semplificare tre `if` annidati mediante let chains. Ripetere i test.                                                                                                                             |
| Come gestire i warning e gli errori di altri membri?                                   | Separarli da quelli del proprio modulo; non applicare correzioni automatiche indiscriminate. Segnalare al responsabile di Chart il blocco della formattazione.                                                                                 |
| Dove archiviare la collaborazione con l'IA?                                            | Nella directory `.agents/plans/plan-2026-12-08-001/` con `initial-prompt.md`, `plan.md` e `result.md`, come previsto da `AGENTS.md`.                                                                                                           |
| È necessario riportare l'intera conversazione?                                         | `AGENTS.md` richiede tutte le domande e risposte; è stato scelto il formato sintetico già utilizzato in un documento del gruppo, esplicitando che non è una trascrizione integrale. L'accettazione di questa interpretazione non è verificata. |

## Lavoro rimanente

- Completare F4 con una valutazione più articolata dell'attività osservata, inclusa la durata degli ormeggi, e F5 con
  motivazioni e possibilità esplicita di includere gli alleati quando richiesto dalla strategia.
- Integrare Opponents con Combat e Brain; definire i getter strettamente necessari e rimuovere l'allowance temporanea
  per il codice inutilizzato quando possibile.
- Concordare la gestione di eventi ripetuti o fuori ordine e verificare le proprietà dell'area raggiungibile e gli
  scenari di integrazione. I 26 test attuali non costituiscono una prova completa di tutti i requisiti del modulo.
- Coordinare la modifica temporanea locale di `agent.rs` con il suo autore; non includerla nel commit di Opponents senza
  accordo.
- Risolvere, tramite i rispettivi responsabili, l'errore di Chart che blocca `cargo fmt --all` e i warning ancora
  presenti negli altri moduli. Ripetere le verifiche obbligatorie prima del commit.
- Completare commit atomico e convenzionale, push e pull request; non risultano ancora eseguiti per questa revisione
  finale.

## Nota di tracciabilità

Il piano è stato archiviato a posteriori l'8 dicembre 2026, anziché prima dell'implementazione come richiesto da
`AGENTS.md`. `initial-prompt.md` conserva le richieste iniziali generali recuperate dalla conversazione, relative al
progetto e ai moduli assegnati. Questo risultato adotta il formato sintetico del documento Brain del gruppo. Non
sostituisce una trascrizione integrale se questa è richiesta in sede di valutazione. Il testo originale parziale della
conversazione è stato fornito separatamente dallo studente e va conservato per eventuali integrazioni.
