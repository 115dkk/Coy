//! GitHub and Sigstore on this computer. The tests of this crate run against them, and so can a program that uses it, for a trial by hand: the
//! feature `stand-in`, which no release is built with. The rules for addresses and proofs are those of a program; only what they start from is
//! another.
#![allow(clippy::unwrap_used, reason = "a test stops with a panic, and so does a trial")]
#![cfg_attr(not(test), allow(dead_code, reason = "only a test looks at what was asked"))]

pub(crate) mod server;
pub(crate) mod sigstore;

#[cfg(feature = "stand-in")]
pub use trial::{StandIn, serve};

pub(crate) use server::Here;

#[cfg(feature = "stand-in")]
mod trial {
    use super::server::{Here, Question, Server, ok, part, redirect, status};
    use super::sigstore::{Run, Sigstore};
    use crate::net::Wire;
    use crate::releases::{System, proof};
    use crate::{Checker, Error, GitHub, Home, Version, Work};
    use sigstore_verify::trust_root::TrustedRoot;

    /// What a program has to know of them.
    #[derive(Clone, Debug)]
    pub struct StandIn {
        here: Here,
        roots: String,
    }

    impl StandIn {
        /// From what [`serve`] gave back.
        pub fn from_text(text: &str) -> Self {
            let (here, roots) = text.split_once('\n').unwrap();
            Self { here: Here::from_text(here), roots: roots.to_owned() }
        }

        fn wire(&self) -> Wire {
            Wire { here: Some(self.here.clone()), ..Wire::default() }
        }

        /// In place of [`GitHub::new`].
        pub fn github(&self) -> GitHub {
            let mut github = GitHub::new();
            github.wire = self.wire();
            github
        }

        /// In place of [`Work::begin`].
        pub fn work(&self, home: &Home) -> Result<Work, Error> {
            let mut work = Work::begin(home)?;
            work.checker = Checker::with(&TrustedRoot::from_json(&self.roots).unwrap());
            work.wire = self.wire();
            Ok(work)
        }
    }

    /// Serves `archive` as the newest version, with a proof that the workflow made it, or with one that is about other bytes. It goes on until the
    /// program ends. Gives back what [`StandIn::from_text`] reads.
    pub fn serve(version: &Version, archive: Vec<u8>, proven: bool) -> String {
        let (sigstore, name) = (Sigstore::new(), System::HERE.archive(version));
        let mut run = Run::that_made(&name, if proven { &archive } else { b"something else" });
        if !proven {
            run.branch = "refs/heads/elsewhere";
        }
        let (proof_name, proof) = (proof(version), sigstore.prove(&run));
        let asset = |name: &str, bytes: &[u8]| serde_json::json!({ "name": name, "size": bytes.len(), "state": "uploaded" });
        let assets = [asset(&name, &archive), asset(&proof_name, &proof)];
        let release = serde_json::json!({ "tag_name": format!("v{version}"), "draft": false, "prerelease": crate::releases::tries(version), "assets": assets });
        let (one, list) = (release.to_string(), serde_json::json!([release]).to_string());
        let page = format!("/115dkk/Coy/releases/download/v{version}/");
        let server = Server::with(move |question: &Question| {
            let path = question.path.split('?').next().unwrap();
            let file = path.rsplit('/').next().unwrap();
            let bytes = [(&name, &archive), (&proof_name, &proof)].into_iter().find(|(name, _)| *name == file).map(|(_, bytes)| bytes);
            match (&*question.host, bytes) {
                ("api.github.com", _) if path == "/repos/115dkk/Coy/releases" => ok(list.clone()),
                ("api.github.com", _) if path == "/repos/115dkk/Coy/releases/latest" => ok(one.clone()),
                ("github.com", Some(_)) if path.starts_with(&page) => redirect(format!("https://objects.githubusercontent.com/files/{file}")),
                ("objects.githubusercontent.com", Some(bytes)) => part(question, bytes),
                _ => status(404),
            }
        });
        format!("{}\n{}", server.here.to_text(), sigstore.roots_as_text())
    }
}
