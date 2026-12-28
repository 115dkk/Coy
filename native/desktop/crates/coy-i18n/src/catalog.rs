use std::collections::HashMap;
use std::sync::LazyLock;

use crate::Locale;

pub(crate) type Catalog = HashMap<String, String>;

/// A string of Mixdog's catalogs, key or translation, for Coy, which it calls Mixdog. In Korean what follows a name depends on
/// its last sound.
fn renamed(text: String) -> String {
    const NAMES: [(&str, &str); 5] = [("Mixdog을", "Coy를"), ("Mixdog은", "Coy는"), ("Mixdog이면", "Coy이면"), ("Mixdog이", "Coy가"), ("Mixdog", "Coy")];
    if !text.contains("Mixdog") {
        return text;
    }
    NAMES.iter().fold(text, |text, (from, to)| text.replace(from, to))
}

pub(crate) fn catalog(locale: Locale) -> &'static Catalog {
    // `locales/` holds Mixdog's catalogs and follows upstream; `coy/` holds the strings that only Coy's screens have, or that they
    // say in words of their own. Those name Mixdog where they mean it.
    macro_rules! catalog_file {
        ($folder:literal, $tag:literal) => {
            serde_json::from_str::<Catalog>(include_str!(concat!("../../../assets/i18n/", $folder, "/", $tag, ".json"))).expect(concat!(
                "invalid catalog: ",
                $folder,
                "/",
                $tag
            ))
        };
    }
    // Each expansion has its own static. A switch back to a previous language reuses it.
    macro_rules! translated {
        ($tag:literal) => {{
            static CATALOG: LazyLock<Catalog> = LazyLock::new(|| {
                let mut catalog: Catalog = catalog_file!("locales", $tag).into_iter().map(|(key, text)| (renamed(key), renamed(text))).collect();
                // Upstream words its strings for screens that Coy does not have, so what both have is said in Coy's words.
                catalog.extend(catalog_file!("coy", $tag));
                catalog
            });
            &CATALOG
        }};
    }
    match locale {
        Locale::En => &ENGLISH,
        Locale::Ko => translated!("ko"),
        Locale::Ja => translated!("ja"),
        Locale::ZhCn => translated!("zh-CN"),
        Locale::ZhTw => translated!("zh-TW"),
        Locale::Es => translated!("es"),
        Locale::Fr => translated!("fr"),
        Locale::De => translated!("de"),
        Locale::It => translated!("it"),
        Locale::PtBr => translated!("pt-BR"),
        Locale::Ru => translated!("ru"),
        Locale::Vi => translated!("vi"),
    }
}

// Only keys registered in reference/i18n.ts lose their context. A colon in
// ordinary interface copy (e.g. "Error: {{message}}") is part of the text.
const CONTEXT_KEYS: &[&str] = &[
    "Goal state: In progress",
    "State: Open",
    "Island: {{count}} agents",
    "Island: {{count}} shells",
    "Island: {{count}} files",
    "Island: View changes",
    "Git remote: Fetch",
    "Git remote: Fetch {{name}}",
    "Profile: Title",
    "Always allowed: Ask again",
    "Approval: Deny",
    "Imported: Starred",
    "Setup: {{current}} of {{total}}",
    "Effort: None",
    "Effort: Minimal",
    "Effort: Low",
    "Effort: Medium",
    "Effort: High",
    "Effort: XHigh",
    "Effort: Max",
    "Island: Running",
    "Island: Exited",
    "Island: Close all",
    "Island: Git actions",
    "Island: {{cost}} API value",
    "Turn changes: {{count}} files changed",
    "Preview badge: New",
    "Session send: Sent to {{name}}",
    "Action: Undo",
    "Model rule: Lead",
    "Model rule: Fallback",
    "Model rule: Language unknown",
    "Model rule: No match",
    "Model rule: Not configured",
    "Model rule: Provider",
    "Model rule: Response language",
    "Model rule: Applies to",
    "Settings: Storage",
    "Storage: Total",
    "Storage: and {{n}} more",
];

pub(crate) static ENGLISH: LazyLock<Catalog> = LazyLock::new(|| {
    let mut english = Catalog::new();
    for &key in CONTEXT_KEYS {
        let (_, label) = key.split_once(": ").expect("a key with a context has a colon after it");
        english.insert(key.into(), label.into());
    }
    english.insert("Island: Exited {{code}}".into(), "Exited · code {{code}}".into());
    english.insert("Island: Failed {{code}}".into(), "Failed · exit code {{code}}".into());
    english.insert(
        "The app on the server restarts, and {{count}} running sessions stop._one".into(),
        "The app on the server restarts, and {{count}} running session stops.".into(),
    );

    // Coy's own, for the languages in which the word follows the gender of what there is none of.
    english.insert("Fallback model: None".into(), "None".into());
    // What a person stops is said with another word than what stands still.
    english.insert("Steps: Stopped".into(), "Stopped".into());

    // Coy's own counted strings. `ui-plurals.json` is Mixdog's, and holds what Mixdog's catalogs translate.
    for (key, singular) in [
        ("{{count}} marketplaces", "{{count}} marketplace"),
        ("{{count}} plugins", "{{count}} plugin"),
        ("{{count}} hooks", "{{count}} hook"),
        ("{{count}} new hooks", "{{count}} new hook"),
        (
            "This folder has {{count}} hooks. Hooks are programs that run on this computer by themselves at certain moments.",
            "This folder has {{count}} hook. Hooks are programs that run on this computer by themselves at certain moments.",
        ),
        ("{{count}} updates available", "{{count}} update available"),
        ("Remove its {{count}} plugins too", "Remove its {{count}} plugin too"),
        ("Searched {{count}} times", "Searched {{count}} time"),
        ("Edit {{count}} files", "Edit {{count}} file"),
        ("Run {{count}} commands", "Run {{count}} command"),
        ("{{count}} calls", "{{count}} call"),
        ("{{count}} calls failed", "{{count}} call failed"),
        ("{{count}} unmerged commits", "{{count}} unmerged commit"),
        ("Partly undone, and {{count}} files were left as they are", "Partly undone, and {{count}} file was left as it is"),
        ("Partly reapplied, and {{count}} files were left as they are", "Partly reapplied, and {{count}} file was left as it is"),
        ("Nothing was undone, and {{count}} files were left as they are", "Nothing was undone, and {{count}} file was left as it is"),
        ("Nothing was reapplied, and {{count}} files were left as they are", "Nothing was reapplied, and {{count}} file was left as it is"),
    ] {
        english.insert(format!("{key}_one"), singular.into());
        english.insert(format!("{key}_other"), key.into());
    }

    let plurals: Catalog = serde_json::from_str(include_str!("../../../assets/i18n/ui-plurals.json")).expect("invalid English plural sources");
    for (key, singular) in plurals {
        english.insert(format!("{key}_one"), singular);
        let plural = english.get(&key).unwrap_or(&key).clone();
        english.insert(format!("{key}_other"), plural);
        // Unsuffixed English keys already fall back to themselves.
    }
    english
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstreams_strings_name_the_program_they_are_shown_in() {
        assert_eq!(
            renamed("Mixdog이 아니면 계속하고, Mixdog이면 Mixdog을 종료하세요. Mixdog은".into()),
            "Coy가 아니면 계속하고, Coy이면 Coy를 종료하세요. Coy는"
        );
        assert_eq!(catalog(Locale::Ko)["Notifications from Coy appear like this."], "Coy 알림은 이렇게 표시됩니다.");
        // Coy's own strings mean the other program.
        assert!(catalog(Locale::Ko)["An import from Mixdog is not finished"].contains("Mixdog"));
    }
}
