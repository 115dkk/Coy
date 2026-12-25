//! Sites that are known not to work in the tab, because the engine has no video, no sound and none of the locks that films and music are sold
//! with (docs/adr/0002). They are not loaded: a page that stands there and does nothing says less than a sentence.

use url::Url;

/// What a site needs and does not get here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lacks {
    Video,
    /// Video and sound that only a licensed program may play.
    Protected,
}

/// Each with all that is below its name.
const SITES: [(&str, Lacks); 7] = [
    ("youtube.com", Lacks::Video),
    ("youtu.be", Lacks::Video),
    ("netflix.com", Lacks::Protected),
    ("disneyplus.com", Lacks::Protected),
    ("tving.com", Lacks::Protected),
    ("wavve.com", Lacks::Protected),
    ("open.spotify.com", Lacks::Protected),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub name: &'static str,
    pub lacks: Lacks,
}

/// The site that an address is of, if it is one of these.
pub fn site(url: &Url) -> Option<Site> {
    let host = url.host_str()?;
    let host = host.strip_suffix('.').unwrap_or(host);
    let is_of = |name: &str| host.strip_suffix(name).is_some_and(|below| below.is_empty() || below.ends_with('.'));
    SITES.into_iter().find(|(name, _)| is_of(name)).map(|(name, lacks)| Site { name, lacks })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_site_is_known_by_its_name_and_by_those_below_it() {
        let name = |address: &str| site(&Url::parse(address).unwrap()).map(|site| (site.name, site.lacks));
        for address in ["https://youtube.com/", "https://www.youtube.com/watch?v=1", "http://m.YouTube.com./"] {
            assert_eq!(name(address), Some(("youtube.com", Lacks::Video)), "{address}");
        }
        assert_eq!(name("https://youtu.be/1"), Some(("youtu.be", Lacks::Video)));
        assert_eq!(name("https://open.spotify.com/album/1"), Some(("open.spotify.com", Lacks::Protected)));
        for address in ["https://spotify.com/", "https://notyoutube.com/", "https://youtube.com.example.org/", "https://example.org/youtube.com", "about:blank"]
        {
            assert_eq!(name(address), None, "{address}");
        }
    }
}
