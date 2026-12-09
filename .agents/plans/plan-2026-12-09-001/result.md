# Combat Module — Discussion results

## Stato del lavoro

La discussione è partita dalla prima implementazione Rust di Attack presentata dallo studente, dai pesi da lui proposti e dalla precedente ricerca su Utility AI. Studente e ChatGPT hanno discusso insieme il modello, il significato strategico dei fattori, le forme delle funzioni e la loro calibrazione. Lo studente ha definito i comportamenti desiderati e ha progressivamente modificato il proprio codice; ChatGPT ha proposto modelli matematici, esempi numerici, alternative e frammenti Rust, discutendone i limiti con lo studente. Non sono state apportate direttamente modifiche al repository da ChatGPT.

## Ricerca e scelta del modello

- La base è una Utility AI associata agli stati strategici: ogni candidato ammissibile riceve un punteggio da confrontare con gli altri candidati.
- Sono stati approfonditi concettualmente la normalizzazione dei fattori, le response curve lineari e non lineari, la somma pesata e la differenza tra un peso nominale e la sua effettiva influenza.
- Il modello iniziale proposto dallo studente è additivo: `U = sum(W_i * f_i(x))`, con `f_i` normalizzata tra 0 e 1. I pesi iniziali di Attack e Chase sommano a 1000; è stato concordato l'uso di `u32` per le utility non negative.
- La discussione ha evidenziato la compensabilità della somma pesata: bonus offensivi possono compensare una condizione tattica sfavorevole. Le priorità P0/P1 e i vincoli di ammissibilità rimangono separati dalla utility.
- Per Chase è stato discusso e adottato nel codice dello studente un modello ibrido: somma pesata dei contributi, attenuata globalmente in funzione del tempo residuo. Non tutti i fattori devono essere necessariamente additivi.
- La scelta delle curve è stata guidata da requisiti comportamentali e da confronti numerici, non da un'ottimizzazione empirica. Non è stata condotta una nuova ricerca bibliografica in questa fase.

## Attack — Discussione delle response curve

| Fattore | Esigenza o proposta dello studente | Proposta di ChatGPT ed esito del confronto |
|---|---|---|
| HP propri | Essere aggressivi finché la salute non diventa critica. Lo studente ha proposto inizialmente una potenza quadratica. | Confronto tra lineare, quadratica e quadratica complementare. Concordata la complementare, che penalizza maggiormente la perdita degli ultimi HP. |
| Numero di minacce | L'utility deve diminuire non linearmente all'aumentare delle navi in grado di colpirci. | Proposta una quadratica complementare con penalità incrementali crescenti. Discusse anche l'iperbolica iniziale e l'interazione HP/minacce; quest'ultima rinviata. |
| ATTACK_ALLY | Il tradimento in early game ha poco senso; deve dipendere dalla fase della partita. | Discusse conoscenza del tesoro e progressione temporale. Scelta iniziale: bonus quadratico crescente con round/round_cap. Un bonus nullo non impedisce di attaccare un alleato. |
| ADJ_TO_ISLAND | Lo studente ritiene valida la strategia di preferire navi potenzialmente ormeggiate. | Mantenuto il bonus binario; discusso il peso perché l'adiacenza non prova l'ormeggio. |
| CONTINUE_ATTACK | Premiare la persistenza sullo stesso bersaglio, anche tra Attack e Chase. | Proposto un bonus binario e discussa la possibilità di differenziare le transizioni. Lo studente ha lasciato la decisione definitiva in sospeso. |
| ENEMY_HP | Preferire bersagli vulnerabili, tenendo conto che gli HP osservati possono diventare obsoleti. | Mantenuta la curva iperbolica, con affidabilità temporale moltiplicativa. Evidenziato l'errore di mettere la confidenza al denominatore e proposta una convergenza al punteggio degli HP ignoti; questa variante non è stata adottata. |
| RELIABILITY | Lo studente ha aggiunto due getter al modulo Clue e proposto di preservare qualsiasi nave affidabile, non solo gli alleati, se dispone di uno storico significativo. | Discusse integrazione in ATTACK_ALLY e separazione in un peso autonomo. Proposta una funzione di confidenza crescente con il numero di indizi e un'attenuazione dipendente dalla fase della partita. Lo studente ha integrato la formula nel proprio codice. |

## Formule discusse

Notazione: H = HP massimi, h = HP propri, M = massimo numero di avversari, m = minacce, t = round / round_cap, W = peso del fattore.

- HP propri: `W * (1 - ((H - h)/(H - 1))^2)`.
- Minacce: `W * (1 - (m/M)^2)`; caso M = 0 gestito separatamente.
- Alleanza: `W * t^2` per un alleato, altrimenti 0.
- Isola e continuità: bonus binari (continuità provvisoria).
- Vulnerabilità: `W / hp_enemy * confidence(age)` se gli HP sono osservati; `W / H` se ignoti. Il decadimento della confidence resta da definire; il ramo con confidence nulla non coincide con quello degli HP ignoti.
- Reliability: `W * (1 - r * c(n) * (1 - t^2))`, con `r = reliability / 100` e `c(n) = n / (n + K)`. Il valore K = 3 è una proposta iniziale, non un parametro validato. Il conteggio degli indizi è quello descritto dallo studente per il suo getter; non misura necessariamente il valore informativo degli indizi. Il punteggio offensivo è massimo in assenza di informazioni: scelta ancora da verificare. La confidenza è euristica, non una misura statistica dimostrata.

## Discussione dei pesi di Attack

| Costante | Prima proposta dello studente | Redistribuzione discussa e accettata come baseline |
|---|---:|---:|
| OWN_HP | 150 | 200 |
| NUMBER_OF_THREATS_ATK | 100 | 175 |
| ATTACK_ALLY | 250 | 200 |
| ADJ_TO_ISLAND | 150 | 75 |
| CONTINUE_ATTACK | 200 | 150 |
| ENEMY_HP | 150 | 200 |
| Totale | 1000 | 1000 |

La redistribuzione è stata proposta da ChatGPT e accettata dallo studente come punto di partenza: maggior peso a sopravvivenza e vulnerabilità, minore influenza dell'adiacenza e della continuità. Successivamente è stato aggiunto RELIABILITY, per il quale non è stata concordata una nuova redistribuzione complessiva. I valori della tabella si riferiscono quindi alla versione precedente a tale aggiunta.

## Chase — Discussione congiunta

- Lo studente ha proposto che la propensione a inseguire un alleato cresca da mid a late game, ma si attenui per i bersagli lontani quando rimane poco tempo. Ha sollevato il problema della sovrapposizione con DISTANCE.
- ChatGPT ha proposto prima una curva con interazione distanza/fase, poi ha discusso tre alternative: attenuazione in CHASE_ALLY, attenuazione in DISTANCE, attenuazione globale. Dal confronto è emersa la preferenza per la terza, implementata dallo studente.
- CHASE_ALLY mantiene il significato strategico del tradimento (`W * t^2`); DISTANCE misura il costo assoluto di avvicinamento; il moltiplicatore globale misura la sostenibilità temporale dell'intero inseguimento, anche per navi non alleate.
- Lo studente e ChatGPT hanno concordato di non invocare A* per ogni candidato durante evaluate. La stima economica è `ETA = distance.saturating_sub(bombard_range)`; è ottimistica perché ignora vento, ostacoli e movimento del bersaglio. Il routing effettivo è previsto in select_action.
- Il modello implementato dallo studente è `U_chase = sum(S_i) * max(0, 1 - ETA / remaining_rounds)`. ChatGPT ha proposto di gestire a monte il caso di tempo insufficiente, riservare un round per bombardare e utilizzare aritmetica intera senza conversioni floating point non supportate.
- La curva DISTANCE iniziale è `W / (1 + ETA)`. ChatGPT ha proposto `W / max(1, ETA)` se Chase esclude bersagli già bombardabili, per consentire il punteggio massimo a un inseguimento di un round. La modifica non risulta ancora confermata.
- Gli HP nemici, la reliability e l'adiacenza non compaiono nell'ultima versione di Chase mostrata: è stata discussa l'opportunità di includere almeno i primi due, senza una decisione definitiva.

## Validazione e lavoro rimanente

Sono stati confrontati scenari analitici e curve mediante esempi e controlli interattivi: scontro normale, opportunità di affondamento, tradimento early/late, nave circondata, salute critica e continuità. Il confronto ha evidenziato che la somma pesata può produrre utility alte anche a salute critica e che i fattori comuni a tutti i bersagli incidono sulla scelta dello stato, non sull'ordinamento dei bersagli Attack.

Non sono stati eseguiti test in partita o compilazioni del codice da parte di ChatGPT. Restano da verificare la legalità dei candidati, i tipi numerici, i denominatori e gli overflow, la convenzione di conteggio dei round, la gestione degli HP osservati e la continuità rispetto all'isteresi del Brain. Rimangono da calibrare i pesi di Attack dopo l'aggiunta di RELIABILITY e quelli di Chase, e soprattutto da confrontare le utility con Exploration e Survival. Il risultato è una base condivisa di progettazione, non una strategia ottimizzata o validata sperimentalmente.
