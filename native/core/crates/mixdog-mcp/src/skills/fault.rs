use std::path::{Path, PathBuf};

use super::{SkillDocumentError, SkillSource};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SkillFault {
    CannotRead,
    NoFrontmatter,
    InvalidYaml,
    NotMapping,
    NameMissing,
    NameInvalid,
    DescriptionMissing,
    DescriptionTooLong,
    WhenToUseInvalid,
    WhenToUseTooLong,
    NameDiffers,
}

#[derive(Debug)]
pub struct UnreadableSkill {
    pub file_path: PathBuf,
    pub folder: String,
    pub source: SkillSource,
    pub plugin: Option<String>,
    pub why: SkillFault,
    pub detail: Option<String>,
}

impl UnreadableSkill {
    pub(crate) fn new(file: &Path, source: SkillSource, plugin: Option<&str>, why: SkillFault) -> Self {
        let folder = file.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into_owned();
        Self { file_path: file.to_owned(), folder, source, plugin: plugin.map(str::to_owned), why, detail: None }
    }

    pub(crate) fn document(file: &Path, source: SkillSource, plugin: Option<&str>, error: SkillDocumentError) -> Self {
        use SkillDocumentError as E;
        let why = match error {
            E::NoFrontmatter => SkillFault::NoFrontmatter,
            E::InvalidYaml(_) => SkillFault::InvalidYaml,
            E::NotMapping => SkillFault::NotMapping,
            E::NameRequired => SkillFault::NameMissing,
            E::NameTooLong | E::NameCharset | E::NameHyphens | E::NotString("name") => SkillFault::NameInvalid,
            E::DescriptionRequired | E::NotString("description") => SkillFault::DescriptionMissing,
            E::DescriptionTooLong => SkillFault::DescriptionTooLong,
            E::NotString(_) => SkillFault::WhenToUseInvalid,
            E::WhenToUseTooLong => SkillFault::WhenToUseTooLong,
            E::Writer(_) | E::InstructionsRequired => unreachable!("only raised when saving"),
        };
        let mut issue = Self::new(file, source, plugin, why);
        if let E::InvalidYaml(message) = error {
            issue.detail = Some(message);
        }
        issue
    }
}
