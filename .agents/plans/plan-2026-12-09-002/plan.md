# Estrazione delle utility di combattimento

1. Estrarre attack_utility, chase_utility e le relative costanti nel sottomodulo privato combat::compute_utility. Rendere accessibili al padre solo le due funzioni.
2. Condividere il calcolo di scafo, continuità, minacce e alleato. Conservare i pesi, l'ordine delle operazioni intere e i criteri di ammissibilità correnti. Documentare le condizioni di panic.
3. Verificare formattazione e test, preservando il lavoro preesistente. Registrare il risultato del refactoring e delle verifiche.
