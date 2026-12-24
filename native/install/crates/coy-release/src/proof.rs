//! Whether Coy's release workflow made an archive (docs/adr/0028, decision 3). GitHub gives each run of a workflow a certificate that says
//! which workflow of which repository it is, the run signs the names and digests of its archives with it, and a public log keeps that. All of
//! it is in one file beside the archives, and is checked here with the roots that the library carries, without a network.
use crate::releases::{REPOSITORY, System};
use crate::{Error, Version};
use sigstore_verify::crypto::CertificateInfo;
use sigstore_verify::trust_root::{SigstoreInstance, TrustedRoot};
use sigstore_verify::types::{Bundle, Sha256Hash, SignatureContent, Statement};
use sigstore_verify::{IdentityMatcher, TransparencyLogError, VerificationPolicy, Verifier};

const WORKFLOW: &str = "https://github.com/115dkk/Coy/.github/workflows/release.yml@refs/heads/main";
const BRANCH: &str = "refs/heads/main";
/// GitHub's number of the repository. A name can be given up, or lost with its account, and then somebody else can have it, with a workflow that
/// is called the same. The number stays with the repository, also when that gets another name, and no other one ever gets it.
const REPOSITORY_NUMBER: &str = "1476114460";
const GITHUB: &str = "https://token.actions.githubusercontent.com";
/// What a proof of this kind says: where a file comes from, and not, say, what is wrong with it.
const PROVENANCE: &str = "https://slsa.dev/provenance/v1";

/// What a proof has shown: the archive of this version has these bytes and no others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proven {
    pub(crate) version: Version,
    pub(crate) sha256: Sha256Hash,
    /// When the public log took it in.
    pub(crate) made: u64,
    pub(crate) system: System,
}

impl Proven {
    pub fn version(&self) -> &Version {
        &self.version
    }
}

/// Checks proofs.
pub struct Checker(Verifier);

impl Checker {
    /// With the roots of Sigstore's public instance, as the library had them when this Coy was built. New ones come with a new Coy: a version
    /// that is so old that they have all been replaced takes nothing any more, and its person gets the next one by hand.
    pub fn new() -> Self {
        let roots = TrustedRoot::from_embedded(SigstoreInstance::PublicGood).expect("the library's own roots can be read");
        Self::with(&roots)
    }

    pub(crate) fn with(roots: &TrustedRoot) -> Self {
        Self(Verifier::new(roots).expect("the roots are whole"))
    }

    /// What `proof` says about the archive of `version` for this system.
    pub fn check(&self, proof: &[u8], version: &Version) -> Result<Proven, Error> {
        self.check_for(proof, version, System::HERE)
    }

    pub(crate) fn check_for(&self, proof: &[u8], version: &Version, system: System) -> Result<Proven, Error> {
        let name = system.archive(version);
        let unproven = |why: &str| {
            log::warn!("the proof of {name}: {why}");
            Error::Unproven
        };
        let bundle: Bundle = serde_json::from_slice(proof).map_err(|error| unproven(&error.to_string()))?;
        // The name is part of what was signed, and the version is part of the name. So an older archive with its own true proof does not pass
        // for a newer one, and the archive for another system does not pass for this one's.
        let SignatureContent::DsseEnvelope(envelope) = &bundle.content else { return Err(unproven("it names no files")) };
        let statement: Statement = serde_json::from_slice(envelope.payload.as_bytes()).map_err(|error| unproven(&error.to_string()))?;
        let mut named = statement.subject.iter().filter(|subject| subject.name == name);
        let (Some(subject), None) = (named.next(), named.next()) else { return Err(unproven("it does not name this archive once")) };
        let sha256 = subject.digest.sha256.ok_or_else(|| unproven("it has no SHA-256 of this archive"))?;
        if statement.predicate_type != PROVENANCE {
            return Err(unproven("it is a proof of something else"));
        }
        // Nothing of the above is known to be true before this.
        let policy = VerificationPolicy::new(IdentityMatcher::Uri(WORKFLOW.into()), GITHUB);
        let checked = self.0.verify(sha256, &bundle, &policy).map_err(|error| {
            log::warn!("the proof of {name}: {error}");
            match error {
                sigstore_verify::Error::TransparencyLog(TransparencyLogError::IntegratedTimeInFuture { .. }) => Error::Clock,
                _ => Error::Unproven,
            }
        })?;
        if !checked.certificate().is_some_and(is_ours) {
            return Err(unproven("the workflow ran for another repository or branch"));
        }
        let made = checked.verified_timestamps().iter().min().and_then(|made| u64::try_from(made.as_second()).ok());
        Ok(Proven { version: version.clone(), sha256, made: made.ok_or_else(|| unproven("it has no time"))?, system })
    }
}

impl Default for Checker {
    fn default() -> Self {
        Self::new()
    }
}

/// The certificate names the workflow by the file it is written in. A repository of somebody else's can call that file and have it work for
/// itself, if the workflow ever allows that, so the certificate also has to say that it ran for this repository.
fn is_ours(certificate: &CertificateInfo) -> bool {
    let claims = &certificate.ci_claims;
    claims.source_repository_uri.as_deref() == Some(REPOSITORY)
        && claims.source_repository_identifier.as_deref() == Some(REPOSITORY_NUMBER)
        && claims.source_repository_ref.as_deref() == Some(BRANCH)
}
