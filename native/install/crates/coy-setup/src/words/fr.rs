use super::Words;

pub const WORDS: Words = Words {
    tag: "fr",
    kind: "Agent de programmation par IA",

    install_title: "Installer Coy",
    remove_title: "Désinstaller Coy",
    welcome: "Coy, un agent de programmation par IA, sera installé pour votre compte uniquement. Aucun droit d’administrateur n’est nécessaire.",
    folder: "Dossier : {folder}",
    room: "Espace nécessaire : environ {size}",
    shortcut_box: "Créer un raccourci sur le Bureau",
    unsigned: "Windows vous a averti parce que Coy n’a pas de certificat de signature payant. Le fichier téléchargé n’est installé que s’il est \
               confirmé qu’il provient du dépôt GitHub de Coy.",

    installing: "Installation de Coy",
    repairing: "Réparation de Coy",
    asking: "Recherche de la dernière version sur GitHub",
    downloading: "Téléchargement : {done} sur {of}",
    checking: "Vérification du téléchargement",
    unpacking: "Décompression",
    finishing: "Finalisation",
    installed: "Coy est installé",
    in_menu: "Vous trouverez Coy dans le menu Démarrer.",
    in_list: "Vous trouverez Coy dans la liste de vos applications.",

    there: "Coy est déjà installé",
    version: "Version : {version}",
    repair_means: "« Réparer » télécharge et installe de nouveau la dernière version, et recrée les raccourcis.",
    repair_ask: "Fermer Coy et le réparer ?",
    remove_ask: "Désinstaller Coy ?",
    remove_means: "Le programme et ses raccourcis seront supprimés.",
    closes: "Les fenêtres ouvertes de Coy seront fermées.",
    work_ends: "Tâches en cours qui seront interrompues : {count}",
    data_stays: "Vos conversations, vos réglages et les fichiers créés sans projet restent dans {data}.",
    data_box: "Supprimer aussi les conversations, les réglages et les fichiers créés sans projet dans {data}. Cette action est irréversible.",
    closing: "Fermeture de Coy",
    removing: "Désinstallation de Coy",
    deleting: "Suppression des fichiers",
    removed: "Coy est désinstallé",
    data_is: "Vos conversations, vos réglages et les fichiers créés sans projet sont toujours dans {data}.",
    data_gone: "Vos conversations, vos réglages et les fichiers créés sans projet ont aussi été supprimés.",
    keys_stay: "Les clés d’API enregistrées sont toujours dans le trousseau du système, sous le nom coy.",
    others_files: "{folder} est conservé, car il contient des fichiers qui ne viennent pas de Coy.",

    install: "Installer",
    cancel: "Annuler",
    start: "Démarrer Coy",
    close: "Fermer",
    repair: "Réparer",
    remove: "Désinstaller",
    retry: "Réessayer",
    open_page: "Ouvrir la page de téléchargement",
    details: "Détails",

    offline: ["GitHub est injoignable", "Vérifiez votre connexion Internet et réessayez. Le téléchargement reprend là où il s’est arrêté."],
    no_room: ["L’espace disque est insuffisant", "Libérez au moins {size} et réessayez.\nDossier : {folder}"],
    too_many: [
        "La limite de GitHub pour ce réseau est atteinte",
        "Tous les ordinateurs qui partagent votre connexion Internet sont comptés ensemble. Réessayez dans une heure.",
    ],
    clock: ["L’horloge de cet ordinateur n’est pas à l’heure", "Réglez la date et l’heure, puis réessayez."],
    busy: ["Coy est en cours d’installation ou de mise à jour dans une autre fenêtre", "Attendez que ce soit terminé, puis réessayez."],
    not_writable: [
        "Impossible d’écrire dans le dossier",
        "{folder}\nVérifiez les autorisations du dossier. Si votre antivirus a bloqué Coy, autorisez-le et réessayez.",
    ],
    damaged: ["Le téléchargement était endommagé", "Le fichier endommagé a été supprimé. Réessayez. Si cela se répète, utilisez un autre réseau."],
    unproven: [
        "Impossible de confirmer que ce fichier vient de Coy",
        "Quelqu’un l’a peut-être modifié. Un tel programme pourrait lire ou supprimer vos fichiers, rien n’a donc été installé.\n\n\
         Cela arrive aussi quand ce programme d’installation est trop ancien. Téléchargez le nouveau depuis la page de téléchargement.",
    ],
    too_old: [
        "Ce programme d’installation est trop ancien pour la nouvelle version",
        "Téléchargez le nouveau programme d’installation depuis la page de téléchargement.",
    ],
    no_version: ["Il n’y a aucune version à installer", "Téléchargez le nouveau programme d’installation depuis la page de téléchargement."],
    not_ours: [
        "Le dossier contient d’autres fichiers",
        "{folder}\nRien n’a été installé, car ces fichiers ne viennent pas de Coy. Déplacez ou renommez le dossier, puis réessayez.",
    ],
    still_open: ["Coy est toujours en cours d’exécution", "Fermez les fenêtres de Coy et coy dans le terminal, puis réessayez."],
    not_deleted: ["Certains fichiers n’ont pas pu être supprimés", "{folder}\nFermez les programmes qui les utilisent, puis réessayez."],
    not_started: [
        "Coy n’a pas pu démarrer",
        "Si votre antivirus a bloqué Coy, autorisez-le. Relancez ensuite ce programme d’installation et choisissez « Réparer ».",
    ],

    go_on: "Continuer ? [y/N] ",
    needs_yes: "Ceci n’est pas un terminal. Ajoutez --yes pour continuer sans question.",
    stopped: "Interrompu. La prochaine fois, le téléchargement reprend ici.",
    data_switch: "Ajoutez --with-data pour les supprimer aussi.",
    switches: "Réparer : --repair   Désinstaller : --uninstall",

    megabytes: "Mo",
    gigabytes: "Go",
    point: ',',
};
