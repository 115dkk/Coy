//! `send_to_phone`: files of this computer for the person's own phone (ADR 0027, decision 6). The tool offers them and answers at
//! once; the phone fetches them when it can.
//!
//! What the session's `read` may not open is not sent: each path is put to the session's policy as a call of `read`, which asks
//! what a `read` would ask. A file that can hold a secret is asked about besides, every time and in every mode, because the file
//! itself goes to another device.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use mixdog_core_api::domain::approval::ApprovalAsk;
use mixdog_core_api::domain::approval::ApprovalKind;
use mixdog_core_api::domain::tool::Tool;
use mixdog_core_api::domain::tool::ToolContext;
use mixdog_core_api::domain::tool::ToolError;
use mixdog_core_api::domain::tool::ToolOutcome;
use mixdog_core_api::domain::tool::ToolOutput;
use mixdog_core_api::domain::tool::ToolPart;
use mixdog_core_api::domain::tool::ToolSpec;
use mixdog_fsio::metadata;
use mixdog_protocol::ApprovalResolution;
use mixdog_protocol::JsonValue;
use mixdog_protocol::SEND_TO_PHONE_META;
use mixdog_protocol::ThreadId;
use mixdog_protocol::ToolMeta;
use mixdog_protocol::ToolMetaFile;
use mixdog_rt::InLane;
use mixdog_rt::InteractiveIo;
use mixdog_rt::LaneToken;
use mixdog_workspace::sensitive;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::schema::value_error;
use super::util::cancelled;
use super::util::invalid;
use super::util::one_line;
use super::util::spec_from_def;
use super::util::unavailable;

pub const SEND_TO_PHONE_TOOL: &str = "send_to_phone";

/// Asked about files that can hold a secret. A card shows it word for word, with the files below it.
pub const SECRET_QUESTION: &str = "This can hold passwords, keys or other credentials. Send it to your phone?";

const NO_PHONE: &str = "No phone is paired with this computer, so nothing was sent. The user pairs one in Coy, in Settings under Phone.";
const NO_LIST: &str = "Coy cannot read its list of paired phones, so nothing was sent. Coy tells the user more in Settings under Phone.";

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct PairedPhone {
    pub id: String,
    pub name: String,
    pub connected: bool,
}

/// The phones as they are now.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct PairedPhones {
    pub phones: Vec<PairedPhone>,
    /// Whether they may connect: the person can switch that off and keep them paired.
    pub may_connect: bool,
    /// The list could not be read, so that it is empty says nothing.
    pub unreadable: bool,
}

/// A file that was offered: the transfer it became, and the name it has there.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Offered {
    pub transfer: String,
    pub name: String,
}

/// Why a file was not offered.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct NotSent {
    /// For a screen, which words it itself ([`ToolMetaFile::why`]).
    pub code: &'static str,
    /// For the model.
    pub words: String,
}

impl NotSent {
    pub fn new(code: &'static str, words: impl Into<String>) -> Self {
        Self { code, words: words.into() }
    }
}

/// The phones of this computer, and the book of the files that pass between them.
#[async_trait]
pub trait Phones: Send + Sync {
    /// No phone where the core serves nobody.
    fn paired(&self) -> PairedPhones;

    /// Offers the file at `path` to `phone` on behalf of `session`.
    async fn offer(&self, phone: &str, path: &Path, note: Option<&str>, session: &ThreadId) -> Result<Offered, NotSent>;
}

/// What the tool asks of the session that calls it.
#[async_trait]
pub trait SendingSession: Send + Sync {
    /// Puts a `read` of `path` to the session's policy, with the questions that call would ask. `Err` is why it may not read it.
    async fn may_read(&self, ctx: &ToolContext, path: &Path) -> Result<(), String>;

    /// Whether a person is behind the session's work who can answer a question.
    async fn attended(&self, thread: &ThreadId) -> bool;

    /// The session a person sees this one's work in: a sub-agent's is the one at the top of its delegation.
    async fn shown_in(&self, thread: &ThreadId) -> ThreadId;
}

/// What the tool stands on.
pub struct Parts {
    pub phones: Arc<dyn Phones>,
    pub session: Arc<dyn SendingSession>,
    /// Coy's own folders as [`sensitive::scopes`] makes them: of these only the secret part counts as secret.
    pub secrets: Vec<Vec<String>>,
    pub io: InteractiveIo,
}

pub struct SendToPhoneTool {
    spec: ToolSpec,
    parts: Parts,
}

/// The arguments of a call.
struct Asked {
    paths: Vec<String>,
    note: Option<String>,
    phone: Option<String>,
}

/// A file as it is now.
struct Seen {
    path: PathBuf,
    size: u64,
    can_hold_a_secret: bool,
}

/// One file of the answer, under the name the call gave it.
struct Row {
    asked: String,
    fate: Result<(Offered, u64), NotSent>,
}

/// The size as a person reads it.
fn size_words(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["kB", "MB", "GB", "TB"];
    if bytes < 1000 {
        return format!("{bytes} bytes");
    }
    let mut size = bytes as f64 / 1000.0;
    let mut unit = 0;
    while size >= 999.95 && unit + 1 < UNITS.len() {
        size /= 1000.0;
        unit += 1;
    }
    format!("{size:.1} {}", UNITS[unit])
}

fn quoted(names: impl Iterator<Item = impl AsRef<str>>) -> String {
    names.map(|name| format!("\"{}\"", name.as_ref())).collect::<Vec<_>>().join(", ")
}

/// The refusals of the file tools, as part of a sentence.
fn bare(refusal: &str) -> String {
    one_line(refusal.strip_prefix("Error: ").unwrap_or(refusal))
}

fn look(lane: &InLane<InteractiveIo>, path: PathBuf, secrets: &[Vec<String>]) -> Result<Seen, NotSent> {
    let about = metadata(lane, &path).map_err(|error| match error.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => NotSent::new("noSuchFile", "there is no such file"),
        _ => NotSent::new("unreadable", format!("it cannot be read: {error}")),
    })?;
    if about.is_dir() {
        return Err(NotSent::new("folder", "it is a folder, and only files can be sent: pack it into an archive and send that"));
    }
    if !about.is_file() {
        return Err(NotSent::new("notAFile", "it is not a file"));
    }
    let can_hold_a_secret = sensitive::is_sensitive(&path, secrets);
    Ok(Seen { size: about.len(), path, can_hold_a_secret })
}

impl SendToPhoneTool {
    pub fn new(parts: Parts) -> Self {
        Self { spec: spec_from_def(include_str!("defs/send_to_phone.json"), true, &[]), parts }
    }

    #[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
    fn asked(&self, args: &JsonValue) -> Result<Asked, ToolError> {
        if let Some(wrong) = value_error(args, &self.spec.input_schema, SEND_TO_PHONE_TOOL) {
            return Err(invalid("arguments", wrong));
        }
        let text = |key: &str| args[key].as_str().map(one_line).filter(|text| !text.is_empty());
        let paths = args["paths"].as_array().into_iter().flatten().filter_map(JsonValue::as_str).map(str::to_owned).collect();
        Ok(Asked { paths, note: text("note"), phone: text("phone") })
    }

    /// The phone the files go to. Which of several it is, the tool does not guess: they may be two people's.
    #[allow(clippy::result_large_err, reason = "Preserve the canonical structured ToolError and ToolOutcome contract without per-error boxing.")]
    fn phone(&self, named: Option<&str>) -> Result<(PairedPhone, bool), ToolError> {
        let PairedPhones { phones, may_connect, unreadable } = self.parts.phones.paired();
        let names = || quoted(phones.iter().map(|phone| &phone.name));
        let Some(first) = phones.first() else { return Err(unavailable("phone", if unreadable { NO_LIST } else { NO_PHONE })) };
        let Some(named) = named else {
            if phones.len() > 1 {
                let which = format!("Several phones are paired: {}. Nothing was sent. Say which in `phone`; ask the user when it is not clear.", names());
                return Err(invalid("phone", which));
            }
            return Ok((first.clone(), may_connect));
        };
        let exact = phones.iter().filter(|phone| phone.name == named).collect::<Vec<_>>();
        let found = if exact.is_empty() { phones.iter().filter(|phone| phone.name.to_lowercase() == named.to_lowercase()).collect() } else { exact };
        match found[..] {
            [phone] => Ok((phone.clone(), may_connect)),
            [] => Err(invalid("phone", format!("No paired phone is called \"{named}\". Nothing was sent. Paired: {}.", names()))),
            _ => Err(invalid(
                "phone",
                format!("More than one paired phone is called \"{named}\". Nothing was sent. The user can rename one in Coy, in Settings under Phone."),
            )),
        }
    }

    async fn on_lane<T: Send + 'static>(
        &self,
        cancel: &CancellationToken,
        job: impl FnOnce(&InLane<InteractiveIo>) -> Result<T, NotSent> + Send + 'static,
    ) -> Result<T, NotSent> {
        // A lane that takes no job because the call was stopped is not one that is busy.
        let busy = || if cancel.is_cancelled() { stopped() } else { NotSent::new("stopping", "the core cannot look at its files now") };
        self.parts.io.submit_wait(cancel, job).await.map_err(|_| busy())?.await.map_err(|_| busy())?
    }

    /// Where the file is that `raw` names, found and refused as `read` finds and refuses it.
    async fn place(&self, cwd: &Path, raw: &str, cancel: &CancellationToken) -> Result<PathBuf, NotSent> {
        let (cwd, raw) = (cwd.to_owned(), raw.to_owned());
        self.on_lane(cancel, move |_| crate::fs::admit_read_path(&cwd, &raw).map_err(|refusal| NotSent::new("refused", bare(&refusal)))).await
    }

    async fn look(&self, path: PathBuf, cancel: &CancellationToken) -> Result<Seen, NotSent> {
        let secrets = self.parts.secrets.clone();
        self.on_lane(cancel, move |lane| look(lane, path, &secrets)).await
    }

    /// Whether the person lets the files go that can hold a secret. One question for all of them, and no answer is remembered.
    async fn may_send_secrets(&self, ctx: &ToolContext, phone: &PairedPhone, files: &[&Seen]) -> Result<(), NotSent> {
        let nobody = || NotSent::new("nobodyToAsk", "it can hold credentials, so the user has to agree, and nobody is there to be asked");
        if !self.parts.session.attended(&ctx.thread_id).await {
            return Err(nobody());
        }
        let paths: Vec<_> = files.iter().map(|file| file.path.to_string_lossy()).collect();
        let ask = ApprovalAsk {
            kind: ApprovalKind::Tool,
            call_id: Some(ctx.call_id.clone()),
            tool: Some(SEND_TO_PHONE_TOOL.to_owned()),
            action_kind: None,
            reason: Some(SECRET_QUESTION.to_owned()),
            payload: json!({
                "name": SEND_TO_PHONE_TOOL,
                "kind": "approval",
                "args": { "paths": paths, "phone": phone.name },
                "target": paths.join("\n"),
                "cwd": ctx.cwd.as_path().to_string_lossy(),
                "reason": SECRET_QUESTION,
                "remember": ["once"],
            }),
            remember: Vec::new(),
            expires_after: None,
        };
        match ctx.approvals.request(ask).await {
            ApprovalResolution::Decided { decision, .. } if decision.approved => Ok(()),
            ApprovalResolution::Decided { decision, .. } => {
                let said = decision.reason.as_deref().map(one_line).filter(|said| !said.is_empty()).map(|said| format!(" ({said})")).unwrap_or_default();
                Err(NotSent::new("declined", format!("it can hold credentials, and the user did not agree{said}. Do not send its content another way")))
            }
            ApprovalResolution::TimedOut { .. } => Err(NotSent::new("nobodyToAsk", "it can hold credentials, and nobody answered whether it may be sent")),
            ApprovalResolution::Unavailable { .. } => Err(nobody()),
            ApprovalResolution::Interrupted { .. } | ApprovalResolution::Cancelled { .. } | ApprovalResolution::Withdrawn { .. } => Err(stopped()),
        }
    }

    /// The answer in words, a line for each file.
    fn answer(phone: &PairedPhone, may_connect: bool, rows: &[Row]) -> String {
        let sent = rows.iter().filter(|row| row.fate.is_ok()).count();
        let files = |count: usize| if count == 1 { "1 file".to_owned() } else { format!("{count} files") };
        let mut text = match (sent, rows.len()) {
            (0, 1) => format!("Error: the file was not offered to \"{}\".", phone.name),
            (0, all) => format!("Error: none of the {all} files was offered to \"{}\".", phone.name),
            (sent, all) if sent == all => format!("Offered {} to \"{}\".", files(sent), phone.name),
            (sent, all) => format!("Offered {sent} of {} to \"{}\".", files(all), phone.name),
        };
        if sent > 0 {
            let it = if sent == 1 { "it" } else { "them" };
            let next = match (may_connect, phone.connected) {
                (false, _) => "Access for phones is off, so nothing moves until the user turns it on in Coy, in Settings under Phone. Tell them.".to_owned(),
                (true, true) => format!("The phone fetches {it} by itself; on mobile data it asks the user first. Do not wait for that."),
                (true, false) => {
                    format!("The phone is not connected now. It fetches {it} by itself once it is back, which can take a day. Do not wait for that.")
                }
            };
            text.push_str(&format!(" {next} Do not send {it} again."));
        }
        for Row { asked, fate } in rows {
            text.push_str(&match fate {
                Ok((_, size)) => format!("\n- {asked} ({}): offered", size_words(*size)),
                Err(why) => format!("\n- {asked}: not sent: {}", why.words),
            });
        }
        text
    }

    fn meta(phone: &PairedPhone, rows: &[Row]) -> ToolMeta {
        let name = |asked: &str| asked.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(asked).to_owned();
        let files = rows.iter().map(|row| match &row.fate {
            Ok((offered, size)) => ToolMetaFile { name: offered.name.clone(), transfer: Some(offered.transfer.clone()), size: Some(*size), why: None },
            Err(why) => ToolMetaFile { name: name(&row.asked), transfer: None, size: None, why: Some(why.code.to_owned()) },
        });
        ToolMeta {
            code: SEND_TO_PHONE_META.to_owned(),
            phone: Some(phone.id.clone()),
            phone_name: Some(phone.name.clone()),
            files: files.collect(),
            ..ToolMeta::default()
        }
    }
}

fn stopped() -> NotSent {
    NotSent::new("stopped", "the call was stopped before its turn came")
}

#[async_trait]
impl Tool for SendToPhoneTool {
    fn spec(&self) -> &ToolSpec {
        &self.spec
    }

    async fn effect(&self, _: &ThreadId, cwd: &Path, args: &JsonValue) -> Option<JsonValue> {
        let asked = self.asked(args).ok()?;
        let cancel = CancellationToken::new();
        let mut files = Vec::with_capacity(asked.paths.len());
        for raw in &asked.paths {
            let seen = match self.place(cwd, raw, &cancel).await {
                Ok(path) => self.look(path, &cancel).await,
                Err(why) => Err(why),
            };
            files.push(match seen {
                Ok(Seen { path, size, can_hold_a_secret }) => json!({ "path": path.to_string_lossy(), "bytes": size, "canHoldCredentials": can_hold_a_secret }),
                Err(why) => json!({ "path": raw, "notSent": why.words }),
            });
        }
        Some(json!({
            "leavesThisComputer": true,
            "what": "Offers these files of this computer to the user's own phone, which is paired with it and downloads them.",
            "files": files,
        }))
    }

    async fn call(&self, ctx: &ToolContext, args: JsonValue) -> ToolOutcome {
        let asked = self.asked(&args)?;
        let (phone, may_connect) = self.phone(asked.phone.as_deref())?;
        let session = self.parts.session.shown_in(&ctx.thread_id).await;
        let offer = async |file: &Seen| {
            if ctx.cancel.is_cancelled() {
                return Err(stopped());
            }
            let offered = self.parts.phones.offer(&phone.id, &file.path, asked.note.as_deref(), &session).await?;
            Ok((offered, file.size))
        };
        let mut rows: Vec<Row> = Vec::new();
        let mut named: Vec<PathBuf> = Vec::new();
        // The rows of files that wait for the person's word. The others do not wait for it.
        let mut waiting: Vec<(usize, Seen)> = Vec::new();
        for raw in asked.paths {
            let seen = async {
                let path = self.place(ctx.cwd.as_path(), &raw, &ctx.cancel).await?;
                if named.contains(&path) {
                    return Ok(None);
                }
                named.push(path.clone());
                // Before anything says whether the file is there: a `read` that is refused does not say it either.
                let refused = |why: String| NotSent::new("refused", format!("this session may not read it: {}", bare(&why)));
                self.parts.session.may_read(ctx, &path).await.map_err(refused)?;
                self.look(path, &ctx.cancel).await.map(Some)
            };
            let fate = match seen.await {
                // The same file twice is one.
                Ok(None) => continue,
                Ok(Some(file)) if file.can_hold_a_secret => {
                    waiting.push((rows.len(), file));
                    Err(stopped())
                }
                Ok(Some(file)) => offer(&file).await,
                Err(why) => Err(why),
            };
            rows.push(Row { asked: raw, fate });
        }
        if !waiting.is_empty() && !ctx.cancel.is_cancelled() {
            let may = self.may_send_secrets(ctx, &phone, &waiting.iter().map(|(_, file)| file).collect::<Vec<_>>()).await;
            for (row, file) in &waiting {
                rows[*row].fate = match &may {
                    Ok(()) => offer(file).await,
                    Err(why) => Err(why.clone()),
                };
            }
        }
        let any = rows.iter().any(|row| row.fate.is_ok());
        // What was offered stays offered, so a stopped call that got that far says what it did.
        if ctx.cancel.is_cancelled() && !any {
            return Err(cancelled());
        }
        Ok(ToolOutput {
            parts: vec![ToolPart::Text(Self::answer(&phone, may_connect, &rows))],
            meta: Some(json!(Self::meta(&phone, &rows))),
            explicit_success: any,
            ..ToolOutput::default()
        })
    }
}
