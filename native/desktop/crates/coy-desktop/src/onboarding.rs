//! The first-run wizard without a window (OnboardingWizard.tsx, onboarding-wizard-chrome.tsx): the steps that apply to
//! Coy in Mixdog's order, where a wizard that was closed resumes, and the profile its first step edits. Mixdog's Git and
//! GitHub-star steps are left out (a later package).

use serde_json::Value;

/// One step of the wizard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Profile,
    Appearance,
    Providers,
}

/// The steps in Mixdog's order.
pub const STEPS: [Step; 3] = [Step::Profile, Step::Appearance, Step::Providers];

impl Step {
    /// The progress bar's name (its tooltip and "Go to step" label).
    pub fn label(self) -> &'static str {
        match self {
            Step::Profile => "Profile",
            Step::Appearance => "Theme",
            Step::Providers => "Providers",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Step::Profile => "Make it yours",
            Step::Appearance => "Pick how the app looks",
            Step::Providers => "Connect your providers",
        }
    }

    /// Mixdog's subtitles, except two: its first step did not say that nothing has to be filled in, and its appearance step named a
    /// picture skin, which Coy does not have.
    pub fn subtitle(self) -> &'static str {
        match self {
            Step::Profile => "What Coy calls you, your development experience and the language of the answers. You can leave it as it is.",
            Step::Appearance => "Follow your system, or choose dark or light. You can change it later in Settings.",
            Step::Providers => "Sign in with API keys or OAuth. Local models are set up through chat.",
        }
    }
}

/// What Next did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Advance {
    Moved,
    /// Next on the last step is Finish.
    Finish,
}

/// Where the wizard stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wizard {
    step: usize,
}

impl Wizard {
    /// Resumes at the saved step (Mixdog's `savedStep`): a step past the first that exists, else the first.
    pub fn resume(saved: usize) -> Wizard {
        Wizard { step: if saved > 0 && saved < STEPS.len() { saved } else { 0 } }
    }

    pub fn index(&self) -> usize {
        self.step
    }

    pub fn step(&self) -> Step {
        STEPS[self.step]
    }

    pub fn is_last(&self) -> bool {
        self.step == STEPS.len() - 1
    }

    pub fn advance(&mut self) -> Advance {
        if self.is_last() {
            return Advance::Finish;
        }
        self.step += 1;
        Advance::Moved
    }

    pub fn back(&mut self) {
        self.step = self.step.saturating_sub(1);
    }

    /// A progress bar's click.
    pub fn go(&mut self, index: usize) {
        if index < STEPS.len() {
            self.step = index;
        }
    }

    /// The resume marker to keep: the step when past the first, none (0) at the first, as Mixdog removed it there.
    pub fn marker(&self) -> usize {
        self.step
    }
}

/// The profile the first step edits (`config/getProfile`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Profile {
    pub title: String,
    pub experience_level: String,
    pub language: String,
    /// `(id, label)`; the labels are catalog keys (`System (locale)`, `English`, …).
    pub languages: Vec<(String, String)>,
    pub levels: Vec<(String, String)>,
}

fn choices(list: &Value) -> Vec<(String, String)> {
    list.as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let id = entry["id"].as_str().or_else(|| entry["value"].as_str())?.to_owned();
            let label = entry["label"].as_str().or_else(|| entry["name"].as_str()).unwrap_or(&id).to_owned();
            Some((id, label))
        })
        .collect()
}

impl Profile {
    pub fn from_value(value: &Value) -> Profile {
        let text = |key: &str| value[key].as_str().unwrap_or_default().to_owned();
        let mut levels = choices(&value["experienceLevels"]);
        if levels.is_empty() {
            // Mixdog's fallback when the core sent no list.
            levels = [("beginner", "Beginner"), ("vibe-coder", "Vibe coder"), ("junior", "Junior"), ("expert", "Expert")]
                .into_iter()
                .map(|(id, label)| (id.to_owned(), label.to_owned()))
                .collect();
        }
        let mut languages = choices(&value["languages"]);
        if languages.is_empty() {
            languages = vec![("system".to_owned(), "System".to_owned())];
        }
        let language = Some(text("language")).filter(|language| !language.is_empty()).unwrap_or_else(|| "system".to_owned());
        Profile { title: text("title"), experience_level: text("experienceLevel"), language, languages, levels }
    }
}

/// The profile card's greeting: `Hello, {{name}} 👋` with the trimmed title, or `Hello there 👋`.
pub fn greeting(title: &str) -> (&'static str, Option<String>) {
    let name = title.trim();
    if name.is_empty() { ("Hello there 👋", None) } else { ("Hello, {{name}} 👋", Some(name.to_owned())) }
}

/// The avatar's letter: the title's first character.
pub fn initial(title: &str) -> Option<String> {
    title.trim().chars().next().map(String::from)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_steps_are_mixdogs_without_git_and_star() {
        let labels: Vec<&str> = STEPS.iter().map(|step| step.label()).collect();
        assert_eq!(labels, ["Profile", "Theme", "Providers"]);
        assert_eq!(STEPS.map(Step::title), ["Make it yours", "Pick how the app looks", "Connect your providers"]);
    }

    #[test]
    fn next_walks_the_steps_and_finishes_on_the_last() {
        let mut wizard = Wizard::resume(0);
        assert_eq!(wizard.step(), Step::Profile);
        assert_eq!(wizard.advance(), Advance::Moved);
        assert_eq!(wizard.step(), Step::Appearance);
        assert_eq!(wizard.advance(), Advance::Moved);
        assert!(wizard.is_last());
        assert_eq!(wizard.advance(), Advance::Finish);
        assert_eq!(wizard.step(), Step::Providers, "Finish stays on the last step");
        wizard.back();
        wizard.back();
        wizard.back();
        assert_eq!(wizard.index(), 0, "Back stops at the first step");
        wizard.go(2);
        assert_eq!(wizard.step(), Step::Providers);
        wizard.go(9);
        assert_eq!(wizard.step(), Step::Providers, "a step that does not exist is ignored");
    }

    #[test]
    fn a_closed_wizard_resumes_where_it_was() {
        let mut wizard = Wizard::resume(0);
        wizard.advance();
        assert_eq!(wizard.marker(), 1);
        assert_eq!(Wizard::resume(wizard.marker()).step(), Step::Appearance);
        assert_eq!(Wizard::resume(2).step(), Step::Providers);
        assert_eq!(Wizard::resume(3).step(), Step::Profile, "a marker past the last step (Mixdog's Git) starts over");
        assert_eq!(Wizard::resume(7).index(), 0);
    }

    #[test]
    fn the_profile_reads_the_core_answer() {
        let profile = Profile::from_value(&json!({
            "title": "Kim", "language": "ko", "experienceLevel": "expert",
            "languages": [{"id":"system","label":"System (locale)","prompt":null},{"id":"ko","label":"한국어","prompt":"Korean"}],
            "experienceLevels": [{"id":"beginner","label":"Beginner"},{"id":"expert","label":"Expert"}]
        }));
        assert_eq!((profile.title.as_str(), profile.language.as_str(), profile.experience_level.as_str()), ("Kim", "ko", "expert"));
        assert_eq!(profile.languages[1], ("ko".to_owned(), "한국어".to_owned()));
        assert_eq!(profile.levels.len(), 2);
        let empty = Profile::from_value(&json!({}));
        assert_eq!(empty.language, "system");
        assert_eq!(empty.levels.len(), 4, "Mixdog's four levels when the core sent none");
        assert_eq!(greeting("  Kim "), ("Hello, {{name}} 👋", Some("Kim".to_owned())));
        assert_eq!(greeting(" "), ("Hello there 👋", None));
        assert_eq!(initial("김민수").as_deref(), Some("김"));
    }
}
