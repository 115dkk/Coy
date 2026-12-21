//! Coy's user-visible identity (ADR 0007). This first part holds where Coy is published and
//! how it names itself to other services. The shared identities join it next: programs, data
//! folder, environment prefix, keychain service, discovery and lock folders, and URL schemes.

pub const PRODUCT_NAME: &str = "Coy";
pub const PRODUCT_SLUG: &str = "coy";

macro_rules! repository {
    () => {
        "115dkk/coy"
    };
}

pub const REPOSITORY: &str = repository!();
pub const HOMEPAGE: &str = concat!("https://github.com/", repository!());
pub const ISSUES_URL: &str = concat!("https://github.com/", repository!(), "/issues");
pub const NEW_ISSUE_URL: &str = concat!("https://github.com/", repository!(), "/issues/new");
pub const RELEASES_PAGE: &str = concat!("https://github.com/", repository!(), "/releases");
/// Unlike `/releases/latest`, this includes pre-releases. Anonymous callers do not see drafts.
pub const RELEASES_API_URL: &str = concat!("https://api.github.com/repos/", repository!(), "/releases?per_page=30");

pub fn release_page(tag: &str) -> String {
    format!("{RELEASES_PAGE}/tag/{tag}")
}

pub fn release_asset_url(tag: &str, asset: &str) -> String {
    format!("{RELEASES_PAGE}/download/{tag}/{asset}")
}

pub fn user_agent(version: &str) -> String {
    format!("{PRODUCT_SLUG}/{version}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publication_urls_agree_with_the_repository() {
        assert_eq!(HOMEPAGE, format!("https://github.com/{REPOSITORY}"));
        assert_eq!(ISSUES_URL, format!("{HOMEPAGE}/issues"));
        assert_eq!(NEW_ISSUE_URL, format!("{ISSUES_URL}/new"));
        assert_eq!(RELEASES_PAGE, format!("{HOMEPAGE}/releases"));
        assert_eq!(RELEASES_API_URL, format!("https://api.github.com/repos/{REPOSITORY}/releases?per_page=30"));
    }

    #[test]
    fn release_links_use_the_tag_as_given() {
        assert_eq!(release_page("v0.1.0-pre.3"), format!("{RELEASES_PAGE}/tag/v0.1.0-pre.3"));
        assert_eq!(release_asset_url("v0.2.0", "server.tgz"), format!("{RELEASES_PAGE}/download/v0.2.0/server.tgz"));
    }

    #[test]
    fn user_agent_names_the_running_version() {
        assert_eq!(PRODUCT_NAME.to_lowercase(), PRODUCT_SLUG);
        assert_eq!(user_agent("0.1.0-pre.3"), "coy/0.1.0-pre.3");
    }
}
