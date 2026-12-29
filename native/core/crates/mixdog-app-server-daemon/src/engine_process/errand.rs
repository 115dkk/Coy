//! What the core asks of an engine that names no page: to take the cookies of a site, and to forget one (ADR 0057).
//!
//! An engine answers once it has written what it was asked, so its answer lasts however its program ends. A program that was started for this
//! ends like any other that nobody uses.
//!
//! What an engine could not be told to forget is told to the next program before it is asked for a page ([`EngineSupervisor::prepare`]).

use super::*;

pub(crate) const PUT: Method = Method("host/browser/signIns/put");
pub(crate) const FORGET: Method = Method("host/browser/signIns/forget");

pub(crate) struct Errand {
    /// None: the engine could not be asked, or did not do it. Its own words are not passed on, for they could quote what it was given.
    pub answer: Option<Value>,
    /// It was asked, and may have done it without an answer.
    pub asked: bool,
}

impl EngineSupervisor {
    /// The engines that show pages of the web to this target, and are installed.
    pub(crate) async fn engines_of(&self, target: BrowserSignInTarget) -> Vec<BrowserSurfaceEngine> {
        let (servo, gecko) = match target {
            BrowserSignInTarget::Agents => (BrowserSurfaceEngine::Agent, BrowserSurfaceEngine::AgentGecko),
            BrowserSignInTarget::Person => (BrowserSurfaceEngine::Web, BrowserSurfaceEngine::Gecko),
        };
        let mut there = vec![servo];
        let engine = self.engine(gecko);
        if engine.find().await.is_some() && engine.launcher.gecko_folder().await.is_ok() {
            there.push(gecko);
        }
        there
    }

    /// Asks the engine that runs, or one started for it.
    pub(crate) async fn errand(&self, kind: BrowserSurfaceEngine, method: Method, params: Value) -> Errand {
        let engine = self.engine(kind);
        let refused = Errand { answer: None, asked: false };
        // Held until the answer is there: nobody sends the program away before.
        let (asking, connection) = loop {
            let name_servers = engine.launcher.name_servers().await;
            let asking = match engine.join(name_servers) {
                Err(_) => return refused,
                Ok(Joined::Leaving(run)) => {
                    run.over().await;
                    continue;
                }
                Ok(Joined::Asking(asking)) => asking,
            };
            let phase = asking.0.reached(|phase| !matches!(phase, Phase::Starting)).await;
            match phase {
                Phase::Serving(connection) => break (asking, connection),
                Phase::Over(_) => return refused,
                Phase::Starting | Phase::Leaving => {
                    asking.0.over().await;
                }
            }
        };
        let run = asking.0.clone();
        self.prepare(engine, &run).await;
        let (answer, asked) = match timeout(ANSWER, engine.door.ask(connection, method, params)).await {
            Ok(Ok(answer)) => (Some(answer), true),
            Ok(Err(HostError::Rpc { .. })) => (None, true),
            // It has no connection any more, and may have been asked before that.
            Ok(Err(HostError::Core(CoreError::CapabilityUnavailable { detail, .. }))) if [NO_CLAIMANT, CLAIMANT_CLOSED].contains(&&*detail) => {
                run.lost.cancel();
                (None, &*detail == CLAIMANT_CLOSED)
            }
            Ok(Err(HostError::Core(_))) => (None, false),
            Err(_) => {
                engine.give_up(&run);
                (None, true)
            }
        };
        Errand { answer, asked }
    }

    /// Tells a program that has just started what it still has to forget. Whoever is the first to use it waits for that, and so do all others.
    pub(super) async fn prepare(&self, engine: &Inner, run: &Arc<Run>) {
        let Some(sign_ins) = self.sign_ins.get().and_then(std::sync::Weak::upgrade) else { return };
        run.prepared
            .get_or_init(|| async {
                let Phase::Serving(connection) = *run.phase.borrow() else { return };
                let mut told = Vec::new();
                for site in sign_ins.to_forget(engine.kind) {
                    match timeout(ANSWER, engine.door.ask(connection, FORGET, json!({ "site": site }))).await {
                        Ok(Ok(_)) => told.push(site),
                        // It is told again the next time. The person's pages do not wait for ever for an engine that cannot.
                        _ => tracing::warn!("a browser engine did not forget a site"),
                    }
                }
                if !told.is_empty() {
                    sign_ins.told(engine.kind, told).await;
                }
            })
            .await;
    }

    /// Throws away what the engines of this target have stored, and the note of what was taken over with it. Done to the end, whoever waits.
    pub(super) async fn clear_of(&self, target: BrowserSignInTarget) -> Result<(), NoPage> {
        let engines = match target {
            BrowserSignInTarget::Agents => vec![self.agent.clone(), self.agent_gecko.clone()],
            BrowserSignInTarget::Person => vec![self.here.clone(), self.web.clone(), self.gecko.clone()],
        };
        if target == BrowserSignInTarget::Agents
            && let Some(pages) = self.directory.get().and_then(std::sync::Weak::upgrade)
        {
            pages.close_agents();
        }
        let sign_ins = self.sign_ins.get().and_then(std::sync::Weak::upgrade);
        let cleared = mixdog_rt::spawn("engines-clear", TaskClass::Work, async move {
            // Nothing is taken over meanwhile: it would be gone, and noted all the same.
            let alone = match &sign_ins {
                Some(sign_ins) => Some((sign_ins, sign_ins.alone().await)),
                None => None,
            };
            Self::clear_profiles(engines).await?;
            if let Some((sign_ins, _alone)) = alone {
                sign_ins.cleared(target).await;
            }
            Ok(())
        });
        cleared.await.unwrap_or(Err(NoPage::NotServing))
    }
}
