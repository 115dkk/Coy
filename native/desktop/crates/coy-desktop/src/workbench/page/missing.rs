//! What is said of a page of the web that could not be loaded. The engine has a page of its own for it, in English and with no more in it than that
//! something went wrong, and does not paint it.
//!
//! There is no way past a wrong certificate here (docs/adr/0030). The person's browser judges for itself.

use coy_page_link::Why;

/// Whether another try may help.
pub fn is_worth_a_try(why: Why) -> bool {
    why != Why::Home
}

/// What has happened, with the address in it, and what is to be known or done about it.
pub fn words(why: Why) -> (&'static str, &'static str) {
    const LATER: &str = "The site may be down for a moment. Try again later.";
    const UNSAFE: &str = "There is no safe connection to {{address}}.";
    match why {
        Why::Name => ("{{address}} was not found.", "Check the address and your internet connection."),
        Why::Refused => ("{{address}} refused the connection.", LATER),
        Why::Silent => ("{{address}} does not answer.", LATER),
        Why::NoWay => ("There is no connection to {{address}}.", "Check your internet connection."),
        Why::Home => ("{{address}} leads to this computer or to a device in your network.", "Such an address does not open here. Open it in your browser."),
        Why::Proxy => ("{{address}} could not be reached through the proxy.", "Check the proxy in the settings of your system."),
        Why::Expired => (UNSAFE, "The certificate of the site has expired. If other sites say the same, check the date and time of this computer."),
        Why::NotYetValid => (UNSAFE, "The certificate of the site is not valid yet. Check the date and time of this computer."),
        Why::OtherName => (UNSAFE, "The certificate of the site belongs to another address."),
        Why::UnknownIssuer => (
            UNSAFE,
            "The certificate of the site comes from an unknown issuer. \
             A company, a school or an antivirus program that inspects connections can also cause this.",
        ),
        Why::Certificate => (UNSAFE, "The certificate of the site is not valid."),
        Why::Unencrypted => (UNSAFE, "The site did not agree on an encrypted connection."),
        Why::Broken => ("{{address}} closed the connection without an answer.", LATER),
        Why::Redirects => ("{{address}} keeps leading to other addresses.", "The page never arrives, so loading was stopped."),
        Why::Other => ("The page at {{address}} could not be loaded.", LATER),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Why; 15] = [
        Why::Name,
        Why::Refused,
        Why::Silent,
        Why::NoWay,
        Why::Home,
        Why::Proxy,
        Why::Expired,
        Why::NotYetValid,
        Why::OtherName,
        Why::UnknownIssuer,
        Why::Certificate,
        Why::Unencrypted,
        Why::Broken,
        Why::Redirects,
        Why::Other,
    ];

    #[test]
    fn every_reason_is_said_in_every_language_and_names_the_address() {
        let said = ALL.map(words);
        assert!(said.iter().all(|(what, more)| what.contains("{{address}}") && !more.contains("{{")));
        assert_eq!(crate::strings::tests::untranslated(said.into_iter().flat_map(|(what, more)| [what, more])), [""; 0]);
    }
}
