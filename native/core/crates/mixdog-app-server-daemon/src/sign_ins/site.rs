//! What a person types for a site, and the name under which its cookies are found: the registrable domain.

use mixdog_browser_rules::suffix::registrable_domain;
use url::Host;
use url::Url;

/// Why there is no site by that name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NoSite {
    /// No name at all, or the address of something else than a site.
    Unreadable,
    /// An IP address. It belongs to a device of somebody's, and to no site.
    Address,
    /// `localhost`, or a name without a dot: a computer of this house.
    Home,
    /// Many sites of different people are below it, as below `co.kr` or `github.io`.
    Suffix,
}

impl NoSite {
    pub fn word(self) -> &'static str {
        match self {
            Self::Unreadable => "unreadable",
            Self::Address => "address",
            Self::Home => "home",
            Self::Suffix => "suffix",
        }
    }
}

/// The site that `typed` names: `github.com` of `github.com`, `www.github.com:443` and `https://github.com/login`.
pub(crate) fn named(typed: &str) -> Result<String, NoSite> {
    let typed = typed.trim();
    let whole = if typed.contains("://") { typed.to_owned() } else { format!("https://{typed}") };
    let url = Url::parse(&whole).map_err(|_| NoSite::Unreadable)?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(NoSite::Unreadable);
    }
    let name = match url.host() {
        Some(Host::Domain(name)) => name.trim_end_matches('.'),
        Some(Host::Ipv4(_) | Host::Ipv6(_)) => return Err(NoSite::Address),
        None => return Err(NoSite::Unreadable),
    };
    if !name.contains('.') || name.ends_with(".localhost") {
        return Err(NoSite::Home);
    }
    registrable_domain(name).ok_or(NoSite::Suffix)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_and_an_address_of_the_site_name_the_same_site() {
        for typed in
            ["github.com", " GitHub.com ", "www.github.com", "github.com:443", "github.com/login", "https://github.com/login?x=1", "http://a.b.github.com."]
        {
            assert_eq!(named(typed).as_deref(), Ok("github.com"), "{typed}");
        }
        assert_eq!(named("mail.naver.co.kr").as_deref(), Ok("naver.co.kr"));
        assert_eq!(named("somebody.github.io").as_deref(), Ok("somebody.github.io"), "its neighbours are other people's");
        // Firefox keeps the host as it goes over the wire.
        assert_eq!(named("www.한국.한국").as_deref(), Ok("xn--3e0b707e.xn--3e0b707e"));
    }

    #[test]
    fn what_is_no_site_is_refused_with_its_reason() {
        for (typed, why) in [
            ("co.kr", NoSite::Suffix),
            ("github.io", NoSite::Suffix),
            ("https://co.uk/", NoSite::Suffix),
            ("127.0.0.1", NoSite::Address),
            ("http://192.168.0.1:8080/", NoSite::Address),
            ("[::1]", NoSite::Address),
            ("localhost", NoSite::Home),
            ("http://localhost:3000/", NoSite::Home),
            ("app.localhost", NoSite::Home),
            ("com", NoSite::Home),
            ("fileserver", NoSite::Home),
            ("", NoSite::Unreadable),
            ("a b", NoSite::Unreadable),
            ("file:///etc/passwd", NoSite::Unreadable),
            ("ftp://example.com", NoSite::Unreadable),
        ] {
            assert_eq!(named(typed), Err(why), "{typed}");
        }
    }
}
