//! Sites that are known not to work with the standard engine, because it has no video, no sound and none of the locks that films and music are sold
//! with (docs/adr/0002). They are not loaded with it: a page that stands there and does nothing says less than a sentence. Those that lack video
//! open with the Gecko engine where that is there (docs/adr/0040), and it has none of the locks either.

use url::Url;

/// What a site needs and does not get here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lacks {
    Video,
    /// Video and sound that only a licensed program may play.
    Protected,
}

/// Each with all that is below its name, and with the other names that lead to it.
const SITES: [(&str, &[&str], Lacks); 6] = [
    ("youtube.com", &["youtu.be"], Lacks::Video),
    ("netflix.com", &[], Lacks::Protected),
    ("disneyplus.com", &[], Lacks::Protected),
    ("tving.com", &[], Lacks::Protected),
    ("wavve.com", &[], Lacks::Protected),
    ("open.spotify.com", &[], Lacks::Protected),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub name: &'static str,
    pub lacks: Lacks,
}

/// The site that an address is of, if it is one of these.
pub fn site(url: &Url) -> Option<Site> {
    let host = host(url)?;
    let is_it = |(name, others, _): &(&str, &[&str], Lacks)| [*name].iter().chain(*others).any(|name| is_of(host, name));
    SITES.into_iter().find(is_it).map(|(name, _, lacks)| Site { name, lacks })
}

/// The names of those that only lack video.
pub fn with_video() -> impl Iterator<Item = &'static str> {
    SITES.into_iter().filter(|(_, _, lacks)| *lacks == Lacks::Video).map(|(name, ..)| name)
}

/// The host of an address without the dot that may end it.
pub fn host(url: &Url) -> Option<&str> {
    url.host_str().map(|host| host.strip_suffix('.').unwrap_or(host)).filter(|host| !host.is_empty())
}

/// Whether a host is the one of this name, or below it.
pub fn is_of(host: &str, name: &str) -> bool {
    host.strip_suffix(name).is_some_and(|below| below.is_empty() || below.ends_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_is_known_by_its_name_and_by_those_below_it() {
        let name = |address: &str| site(&Url::parse(address).unwrap()).map(|site| (site.name, site.lacks));
        for address in ["https://youtube.com/", "https://www.youtube.com/watch?v=1", "http://m.YouTube.com./", "https://youtu.be/1"] {
            assert_eq!(name(address), Some(("youtube.com", Lacks::Video)), "{address}");
        }
        assert_eq!(name("https://open.spotify.com/album/1"), Some(("open.spotify.com", Lacks::Protected)));
        for address in ["https://spotify.com/", "https://notyoutube.com/", "https://youtube.com.example.org/", "https://example.org/youtube.com", "about:blank"]
        {
            assert_eq!(name(address), None, "{address}");
        }
        assert_eq!(with_video().collect::<Vec<_>>(), ["youtube.com"], "what is protected plays with neither engine");
    }
}
