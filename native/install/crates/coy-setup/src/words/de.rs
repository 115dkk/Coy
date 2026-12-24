use super::Words;

pub const WORDS: Words = Words {
    tag: "de",
    kind: "KI-Agent zum Programmieren",

    install_title: "Coy installieren",
    remove_title: "Coy entfernen",
    welcome: "Coy, ein KI-Agent zum Programmieren, wird nur für Ihr Konto installiert. Administratorrechte sind nicht nötig.",
    folder: "Ordner: {folder}",
    room: "Benötigter Speicherplatz: etwa {size}",
    shortcut_box: "Verknüpfung auf dem Desktop anlegen",
    unsigned: "Windows hat gewarnt, weil Coy kein kostenpflichtiges Signaturzertifikat hat. Installiert wird nur, was nachweislich aus Coys \
               eigenem GitHub-Repository stammt.",

    installing: "Coy wird installiert",
    repairing: "Coy wird repariert",
    asking: "Die neueste Version wird auf GitHub gesucht",
    downloading: "Download: {done} von {of}",
    checking: "Der Download wird geprüft",
    unpacking: "Dateien werden entpackt",
    finishing: "Installation wird abgeschlossen",
    installed: "Coy ist installiert",
    in_menu: "Sie finden Coy im Startmenü.",
    in_list: "Sie finden Coy in der Liste Ihrer Anwendungen.",

    there: "Coy ist bereits installiert",
    version: "Version: {version}",
    repair_means: "„Reparieren“ lädt die neueste Version noch einmal herunter, installiert sie und legt die Verknüpfungen neu an.",
    repair_ask: "Coy schließen und reparieren?",
    remove_ask: "Coy entfernen?",
    remove_means: "Das Programm und seine Verknüpfungen werden gelöscht.",
    closes: "Offene Fenster von Coy werden geschlossen.",
    work_ends: "Laufende Aufgaben, die abgebrochen werden: {count}",
    data_stays: "Ihre Unterhaltungen, Einstellungen und ohne Projekt erstellten Dateien bleiben in {data}.",
    data_box: "Auch Unterhaltungen, Einstellungen und ohne Projekt erstellte Dateien in {data} löschen. Das lässt sich nicht rückgängig machen.",
    closing: "Coy wird geschlossen",
    removing: "Coy wird entfernt",
    deleting: "Dateien werden gelöscht",
    removed: "Coy ist entfernt",
    data_is: "Ihre Unterhaltungen, Einstellungen und ohne Projekt erstellten Dateien liegen weiterhin in {data}.",
    data_gone: "Ihre Unterhaltungen, Einstellungen und ohne Projekt erstellten Dateien sind ebenfalls gelöscht.",
    keys_stay: "Gespeicherte API-Schlüssel liegen weiterhin unter dem Namen coy im Schlüsselbund Ihres Systems.",
    others_files: "{folder} ist noch da, weil Dateien darin liegen, die nicht von Coy sind.",

    install: "Installieren",
    cancel: "Abbrechen",
    start: "Coy starten",
    close: "Schließen",
    repair: "Reparieren",
    remove: "Entfernen",
    retry: "Erneut versuchen",
    open_page: "Downloadseite öffnen",
    details: "Details",

    offline: [
        "GitHub ist nicht erreichbar",
        "Prüfen Sie Ihre Internetverbindung und versuchen Sie es erneut. Der Download geht dort weiter, wo er aufgehört hat.",
    ],
    no_room: ["Auf dem Datenträger ist zu wenig Platz", "Geben Sie mindestens {size} frei und versuchen Sie es erneut.\nOrdner: {folder}"],
    too_many: [
        "Das Limit von GitHub für dieses Netzwerk ist erreicht",
        "Alle Computer an Ihrem Internetanschluss werden zusammengezählt. Versuchen Sie es in einer Stunde erneut.",
    ],
    clock: ["Die Uhr dieses Computers geht falsch", "Stellen Sie Datum und Uhrzeit richtig ein und versuchen Sie es erneut."],
    busy: ["Coy wird bereits in einem anderen Fenster installiert oder aktualisiert", "Warten Sie, bis das fertig ist, und versuchen Sie es erneut."],
    not_writable: [
        "In den Ordner kann nicht geschrieben werden",
        "{folder}\nPrüfen Sie die Berechtigungen des Ordners. Falls Ihr Virenschutz Coy blockiert hat, lassen Sie Coy zu und versuchen Sie es erneut.",
    ],
    damaged: [
        "Der Download war beschädigt",
        "Die beschädigte Datei ist gelöscht. Versuchen Sie es erneut. Wenn das immer wieder passiert, nutzen Sie ein anderes Netzwerk.",
    ],
    unproven: [
        "Es ließ sich nicht bestätigen, dass diese Datei von Coy stammt",
        "Jemand könnte sie verändert haben. Ein solches Programm könnte Ihre Dateien lesen oder löschen. Deshalb wurde nichts installiert.\n\n\
         Das passiert auch, wenn dieses Setup zu alt ist. Laden Sie das neue von der Downloadseite herunter.",
    ],
    too_old: ["Dieses Setup ist zu alt für die neue Version", "Laden Sie das neue Setup von der Downloadseite herunter."],
    no_version: ["Es gibt keine Version zum Installieren", "Laden Sie das neue Setup von der Downloadseite herunter."],
    not_ours: [
        "Im Ordner liegen andere Dateien",
        "{folder}\nEs wurde nichts installiert, weil diese Dateien nicht von Coy sind. Verschieben Sie den Ordner oder benennen Sie ihn um, und \
         versuchen Sie es erneut.",
    ],
    still_open: ["Coy läuft noch", "Schließen Sie die Fenster von Coy und coy im Terminal, und versuchen Sie es erneut."],
    not_deleted: ["Einige Dateien ließen sich nicht löschen", "{folder}\nSchließen Sie die Programme, die sie verwenden, und versuchen Sie es erneut."],
    not_started: [
        "Coy ließ sich nicht starten",
        "Falls Ihr Virenschutz Coy blockiert hat, lassen Sie Coy zu. Führen Sie das Setup dann noch einmal aus und wählen Sie „Reparieren“.",
    ],

    go_on: "Fortfahren? [y/N] ",
    needs_yes: "Das ist kein Terminal. Mit --yes geht es ohne Rückfrage weiter.",
    stopped: "Abgebrochen. Beim nächsten Mal geht der Download hier weiter.",
    data_switch: "Mit --with-data werden sie ebenfalls gelöscht.",
    switches: "Reparieren: --repair   Entfernen: --uninstall",

    megabytes: "MB",
    gigabytes: "GB",
    point: ',',
};
