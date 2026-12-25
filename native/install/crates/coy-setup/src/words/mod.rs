//! What the setup says, in the languages of the desktop. Each is a value of one type, so none can lack a sentence, and a test holds the places
//! that are filled in against the English ones.
mod de;
mod en;
mod es;
mod fr;
mod it;
mod ja;
mod ko;
mod pt;
mod ru;
mod vi;
mod zh_cn;
mod zh_tw;

/// `{...}` is filled in by [`fill`].
#[derive(Debug)]
pub struct Words {
    pub tag: &'static str,
    /// What Coy is, in the list of programs on Linux.
    pub kind: &'static str,

    pub install_title: &'static str,
    pub remove_title: &'static str,
    pub welcome: &'static str,
    /// The two ways to install it, and what each means for the person.
    pub for_me: &'static str,
    pub for_all: &'static str,
    pub no_rights_needed: &'static str,
    pub rights_needed: &'static str,
    /// What becomes of the Coy that is there for this account alone when there is one for all.
    pub gives_way: &'static str,
    /// `{folder}`
    pub folder: &'static str,
    /// `{size}`
    pub room: &'static str,
    pub shortcut_box: &'static str,
    /// They have just clicked away a warning of Windows.
    pub unsigned: &'static str,

    pub installing: &'static str,
    pub repairing: &'static str,
    pub asking: &'static str,
    /// `{done}` `{of}`
    pub downloading: &'static str,
    pub checking: &'static str,
    pub unpacking: &'static str,
    pub finishing: &'static str,
    pub installed: &'static str,
    pub in_menu: &'static str,
    /// The same on Linux.
    pub in_list: &'static str,
    /// As long as Windows asks for an administrator's rights and the second program works. A terminal needs no such words.
    pub second_window: &'static str,

    pub there: &'static str,
    pub there_for_all: &'static str,
    /// Beside the one for all accounts.
    pub own_too: &'static str,
    /// `{version}`
    pub version: &'static str,
    pub repair_means: &'static str,
    pub repair_ask: &'static str,
    pub remove_ask: &'static str,
    pub remove_means: &'static str,
    pub remove_for_all: &'static str,
    pub give_way_ask: &'static str,
    pub closes: &'static str,
    /// `{count}`
    pub work_ends: &'static str,
    /// `{data}`. A task in no project works in a folder there (`userdata/workspace`), and what it made is the person's.
    pub data_stays: &'static str,
    /// `{data}`
    pub data_box: &'static str,
    pub closing: &'static str,
    pub removing: &'static str,
    pub deleting: &'static str,
    pub removed: &'static str,
    /// `{data}`
    pub data_is: &'static str,
    pub data_gone: &'static str,
    /// Linux keeps them apart from the data.
    pub keys_stay: &'static str,
    /// `{folder}`
    pub others_files: &'static str,

    pub install: &'static str,
    pub cancel: &'static str,
    pub start: &'static str,
    pub close: &'static str,
    pub repair: &'static str,
    pub remove: &'static str,
    pub retry: &'static str,
    pub open_page: &'static str,
    pub open_folder: &'static str,
    pub install_for_all: &'static str,
    pub give_way: &'static str,
    pub details: &'static str,

    /// What went wrong, and what to do.
    pub offline: [&'static str; 2],
    /// `{folder}` `{size}`
    pub no_room: [&'static str; 2],
    pub too_many: [&'static str; 2],
    pub clock: [&'static str; 2],
    pub busy: [&'static str; 2],
    /// `{folder}`
    pub not_writable: [&'static str; 2],
    pub damaged: [&'static str; 2],
    pub unproven: [&'static str; 2],
    pub too_old: [&'static str; 2],
    pub no_version: [&'static str; 2],
    /// `{folder}`
    pub not_ours: [&'static str; 2],
    pub still_open: [&'static str; 2],
    /// `{folder}`
    pub not_deleted: [&'static str; 2],
    pub not_started: [&'static str; 2],
    pub no_rights: [&'static str; 2],
    pub in_use: [&'static str; 2],

    /// In a terminal.
    pub go_on: &'static str,
    pub needs_yes: &'static str,
    pub stopped: &'static str,
    pub data_switch: &'static str,
    pub switches: &'static str,

    pub megabytes: &'static str,
    pub gigabytes: &'static str,
    /// Between the whole and the tenths.
    pub point: char,
}

pub const ALL: [&Words; 12] =
    [&en::WORDS, &ko::WORDS, &ja::WORDS, &zh_cn::WORDS, &zh_tw::WORDS, &es::WORDS, &fr::WORDS, &de::WORDS, &it::WORDS, &pt::WORDS, &ru::WORDS, &vi::WORDS];

/// The first of the person's languages that there is here, and English if there is none. The same rule as in the desktop (coy-i18n).
pub fn negotiate<'a>(preferred: impl IntoIterator<Item = &'a str>) -> &'static Words {
    let one = |tag: &str| {
        let lower = tag.trim().to_ascii_lowercase();
        // `ko_KR.UTF-8` and `de@euro` are how Linux writes them.
        let mut parts = lower.split(['.', '@']).next()?.split(['-', '_']);
        let base = parts.next()?;
        let (hans, hant) = parts.fold((false, false), |(hans, hant), part| (hans || part == "hans", hant || matches!(part, "hant" | "tw" | "hk" | "mo")));
        let tag = match base {
            "zh" if hant && !hans => "zh-TW",
            "zh" => "zh-CN",
            "pt" => "pt-BR",
            base => base,
        };
        ALL.into_iter().find(|words| words.tag == tag)
    };
    preferred.into_iter().find_map(one).unwrap_or(&en::WORDS)
}

/// Puts the values in the places that are named after them.
pub fn fill(text: &str, values: &[(&str, &str)]) -> String {
    let mut filled = String::with_capacity(text.len());
    let mut rest = text;
    // From the left to the right and once, so a folder with such a name is no place again.
    while let Some((before, after)) = rest.split_once('{') {
        filled.push_str(before);
        let Some((name, after)) = after.split_once('}') else { break };
        filled.push_str(values.iter().find(|(place, _)| *place == name).map_or("", |(_, value)| value));
        rest = after;
    }
    filled.push_str(rest);
    filled
}

impl Words {
    /// `57 MB`, or `1.2 GB`.
    pub fn size(&self, bytes: u64) -> String {
        let megabytes = bytes.saturating_add(500_000) / 1_000_000;
        if megabytes < 1000 {
            return format!("{megabytes} {}", self.megabytes);
        }
        let tenths = bytes.saturating_add(50_000_000) / 100_000_000;
        format!("{}{}{} {}", tenths / 10, self.point, tenths % 10, self.gigabytes)
    }

    /// The same for what somebody has to free: a round number, and never less than what is missing.
    pub fn at_least(&self, bytes: u64) -> String {
        self.size(bytes.div_ceil(100_000_000).max(1).saturating_mul(100_000_000))
    }
}

#[cfg(test)]
mod tests;
