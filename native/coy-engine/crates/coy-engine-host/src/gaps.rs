//! The places in a page's history where there is no page, because it could not be loaded.
use coy_page_link::Missing;

/// A page keeps its history while it is there, and a person may come back to one that was missing: the engine has it still and asks nobody.
#[derive(Debug, Default)]
pub struct Gaps(Vec<(usize, Missing)>);

impl Gaps {
    /// The page is at this place of its history, which has so many. `loaded` says that it was loaded for it just now and does not only come back,
    /// and `failed` what an engine has heard of that load. Answers what is missing there.
    pub fn at(&mut self, place: usize, places: usize, loaded: bool, failed: Option<Missing>) -> Option<Missing> {
        self.0.retain(|(gap, _)| *gap < places && !(loaded && *gap == place));
        if let Some(missing) = failed {
            self.0.retain(|(gap, _)| *gap != place);
            self.0.push((place, missing));
        }
        self.0.iter().find(|(gap, _)| *gap == place).map(|(_, missing)| missing.clone())
    }
}

#[cfg(test)]
mod tests {
    use coy_page_link::Why;

    use super::*;

    #[test]
    fn a_missing_page_is_missing_until_its_place_is_loaded_again_or_gone() {
        let missing = |why| Some(Missing { at: "https://example.com".into(), why });
        let mut gaps = Gaps::default();
        assert_eq!(gaps.at(0, 1, true, None), None);
        assert_eq!(gaps.at(1, 2, true, missing(Why::Name)), missing(Why::Name));
        assert_eq!(gaps.at(0, 2, false, None), None, "back");
        assert_eq!(gaps.at(1, 2, false, None), missing(Why::Name), "and forward, which loads nothing");
        assert_eq!(gaps.at(1, 2, true, missing(Why::Silent)), missing(Why::Silent), "it is tried again");
        assert_eq!(gaps.at(1, 2, true, None), None, "and is there");
        assert_eq!(gaps.at(1, 2, true, missing(Why::Broken)), missing(Why::Broken));
        assert_eq!(gaps.at(0, 1, true, None), None, "what was ahead is gone");
        assert_eq!(gaps.at(1, 2, false, None), None);
    }
}
