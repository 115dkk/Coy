//! What the core asks of an engine that names no page: to take the cookies of a site, and to forget one (ADR 0057).
//!
//! Servo writes its cookies at its end, and only when it ends well. So a program that nobody else uses is ended as soon as it has answered,
//! and what it was asked counts when that went well. One with pages open stays, and [`Disk::AtTheEnd`] waits for its own end. Gecko writes by
//! itself. The same order does it no harm.
//!
//! What a running Servo has forgotten is back when that program is killed, and at the core's end it is. So whatever an engine still has to
//! forget is told to the next program before it is asked for a page ([`EngineSupervisor::prepare`]).

use super::*;

pub(crate) const PUT: Method = Method("host/browser/signIns/put");
pub(crate) const FORGET: Method = Method("host/browser/signIns/forget");

pub(crate) struct Errand {
    /// None: the engine could not be asked, or did not do it. Its own words are not passed on, for they could quote what it was given.
    pub answer: Option<Value>,
    pub disk: Disk,
}

/// Whether the engine's profile has what the engine was asked to do.
pub(crate) enum Disk {
    No,
    Yes,
    /// Pages are open there, and Servo writes at its end.
    AtTheEnd(Ending),
    /// Gecko was asked and then did not do as it should. It may have written.
    Perhaps,
}

/// An engine that runs on.
pub(crate) struct Ending(Arc<Run>);

impl Ending {
    /// Waits for its end, and says whether it has written.
    pub async fn wrote(self) -> bool {
        self.0.over().await;
        self.0.wrote.load(Ordering::Relaxed)
    }
}

pub(crate) fn is_gecko(kind: BrowserSurfaceEngine) -> bool {
    matches!(kind, BrowserSurfaceEngine::Gecko | BrowserSurfaceEngine::AgentGecko)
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

    /// Asks the engine that runs, or one started for it, and sees to it that the answer lasts.
    pub(crate) async fn errand(&self, kind: BrowserSurfaceEngine, method: Method, params: Value) -> Errand {
        let engine = self.engine(kind);
        let refused = Errand { answer: None, disk: Disk::No };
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
        if !engine.sends_away(asking) && !run.lost.is_cancelled() {
            let disk = match (is_gecko(kind), &answer) {
                _ if !asked => Disk::No,
                (false, _) => Disk::AtTheEnd(Ending(run)),
                (true, Some(_)) => Disk::Yes,
                (true, None) => Disk::Perhaps,
            };
            return Errand { answer, disk };
        }
        run.over().await;
        let disk = match asked {
            false => Disk::No,
            true if run.wrote.load(Ordering::Relaxed) => Disk::Yes,
            // It had written before it answered, however it ended then.
            true if is_gecko(kind) && answer.is_some() => Disk::Yes,
            true if is_gecko(kind) => Disk::Perhaps,
            true => Disk::No,
        };
        Errand { answer, disk }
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
                    sign_ins.told(engine.kind, told, Ending(run.clone()));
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

impl Inner {
    /// Ends the program if the one who asks is the only one that uses it. Decided under the lock that [`Self::join`] takes.
    fn sends_away(&self, asking: Asking) -> bool {
        let _state = locked(&self.state);
        let alone = locked(&asking.0.usage).unused_but_for(1);
        if alone {
            asking.0.leaves();
        }
        alone
    }
}
