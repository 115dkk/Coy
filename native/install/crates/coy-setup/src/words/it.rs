use super::Words;

pub const WORDS: Words = Words {
    tag: "it",
    kind: "Agente IA per programmare",

    install_title: "Installa Coy",
    remove_title: "Rimuovi Coy",
    welcome: "Coy, un agente IA per programmare, verrà installato solo per il tuo account. Non servono diritti di amministratore.",
    folder: "Cartella: {folder}",
    room: "Spazio necessario: circa {size}",
    shortcut_box: "Crea un collegamento sul desktop",
    unsigned: "Windows ti ha avvisato perché Coy non ha un certificato di firma a pagamento. Il file scaricato viene installato solo se risulta \
               creato dal repository GitHub di Coy.",

    installing: "Installazione di Coy",
    repairing: "Riparazione di Coy",
    asking: "Ricerca della versione più recente su GitHub",
    downloading: "Download: {done} di {of}",
    checking: "Controllo del file scaricato",
    unpacking: "Estrazione dei file",
    finishing: "Completamento",
    installed: "Coy è installato",
    in_menu: "Trovi Coy nel menu Start.",
    in_list: "Trovi Coy nell’elenco delle applicazioni.",

    there: "Coy è già installato",
    version: "Versione: {version}",
    repair_means: "«Ripara» scarica e installa di nuovo la versione più recente e ricrea i collegamenti.",
    repair_ask: "Chiudere Coy e ripararlo?",
    remove_ask: "Rimuovere Coy?",
    remove_means: "Verranno eliminati il programma e i suoi collegamenti.",
    closes: "Le finestre aperte di Coy verranno chiuse.",
    work_ends: "Attività in corso che verranno interrotte: {count}",
    data_stays: "Le conversazioni, le impostazioni e i file creati senza progetto restano in {data}.",
    data_box: "Elimina anche le conversazioni, le impostazioni e i file creati senza progetto in {data}. L’operazione non si può annullare.",
    closing: "Chiusura di Coy",
    removing: "Rimozione di Coy",
    deleting: "Eliminazione dei file",
    removed: "Coy è stato rimosso",
    data_is: "Le conversazioni, le impostazioni e i file creati senza progetto sono ancora in {data}.",
    data_gone: "Sono stati eliminati anche le conversazioni, le impostazioni e i file creati senza progetto.",
    keys_stay: "Le chiavi API salvate sono ancora nel portachiavi del sistema, con il nome coy.",
    others_files: "{folder} è ancora presente, perché contiene file che non sono di Coy.",

    install: "Installa",
    cancel: "Annulla",
    start: "Avvia Coy",
    close: "Chiudi",
    repair: "Ripara",
    remove: "Rimuovi",
    retry: "Riprova",
    open_page: "Apri la pagina dei download",
    details: "Dettagli",

    offline: ["GitHub non è raggiungibile", "Controlla la connessione a Internet e riprova. Il download riprende da dove si è fermato."],
    no_room: ["Lo spazio sul disco non basta", "Libera almeno {size} e riprova.\nCartella: {folder}"],
    too_many: [
        "È stato raggiunto il limite di GitHub per questa rete",
        "Vengono contati insieme tutti i computer che usano la tua connessione a Internet. Riprova tra un’ora.",
    ],
    clock: ["L’orologio di questo computer è sbagliato", "Imposta la data e l’ora e riprova."],
    busy: ["Coy è in fase di installazione o aggiornamento in un’altra finestra", "Attendi che finisca e riprova."],
    not_writable: [
        "Impossibile scrivere nella cartella",
        "{folder}\nControlla le autorizzazioni della cartella. Se l’antivirus ha bloccato Coy, consentilo e riprova.",
    ],
    damaged: ["Il file scaricato era danneggiato", "Il file danneggiato è stato eliminato. Riprova. Se succede ancora, usa un’altra rete."],
    unproven: [
        "Non è stato possibile confermare che questo file sia di Coy",
        "Qualcuno potrebbe averlo modificato. Un programma simile potrebbe leggere o eliminare i tuoi file, quindi non è stato installato nulla.\n\n\
         Succede anche quando questo programma di installazione è troppo vecchio. Scarica quello nuovo dalla pagina dei download.",
    ],
    too_old: [
        "Questo programma di installazione è troppo vecchio per la nuova versione",
        "Scarica il nuovo programma di installazione dalla pagina dei download.",
    ],
    no_version: ["Non c’è nessuna versione da installare", "Scarica il nuovo programma di installazione dalla pagina dei download."],
    not_ours: [
        "Nella cartella ci sono altri file",
        "{folder}\nNon è stato installato nulla, perché questi file non sono di Coy. Sposta o rinomina la cartella e riprova.",
    ],
    still_open: ["Coy è ancora in esecuzione", "Chiudi le finestre di Coy e coy nel terminale, poi riprova."],
    not_deleted: ["Non è stato possibile eliminare alcuni file", "{folder}\nChiudi i programmi che li usano e riprova."],
    not_started: [
        "Non è stato possibile avviare Coy",
        "Se l’antivirus ha bloccato Coy, consentilo. Poi esegui di nuovo questo programma di installazione e scegli «Ripara».",
    ],

    go_on: "Continuare? [y/N] ",
    needs_yes: "Questo non è un terminale. Aggiungi --yes per continuare senza domande.",
    stopped: "Interrotto. La prossima volta il download riprende da qui.",
    data_switch: "Aggiungi --with-data per eliminare anche queste.",
    switches: "Ripara: --repair   Rimuovi: --uninstall",

    megabytes: "MB",
    gigabytes: "GB",
    point: ',',
};
