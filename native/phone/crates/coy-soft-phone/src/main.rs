//! The phone's core in a console: what the app shows as rows and cards comes as lines here, and answers are typed.
//!
//! The conversation goes to stdout, and it is the same text whether it was watched as it came (`say`, `new`) or read afterwards
//! (`show`). Everything else goes to stderr: how the connection stands, what is asked, and what goes wrong.

#![allow(clippy::print_stdout, reason = "a phone without a screen: it speaks to the lab over its standard output")]

mod direct;
mod files;
mod local;
mod print;
mod seen;

use std::future::Future;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use coy_phone_core::presentation::cache::CacheStatus;
use coy_phone_core::presentation::computer_update::Stand;
use coy_phone_core::{
    Answer, ComputerUpdate, Connection, ConnectionOptions, CoreRef, Edit, LinkState, Message, NewTask, PhoneError, Question, QuestionAnswer, Request,
    RequestKind, Row, Update, UpdateAct, Updates,
};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::print::Printer;

const USAGE: &str = "usage: coy-soft-phone [--core <daemon.json> | --host <id>] [--device <name>] [--store <folder>] <command>

  pair <invitation> [--name <name>]   compare the code at the host, then remember it
  hosts                   the paired hosts and their ids

  archive <session>
  unarchive <session>
  setting <page>          the computer's settings; an empty page name opens the list
  set <page> <setting> <json>   one change, for example {\"On\":true}
  models                  the picker and the model for new tasks
  places                  where the host lets one begin to look for a folder: the kind, the path and the name of each
  look [<folder>]         the folder's path and its parent's (\"-\" for none), then the folders in it; none: the person's own
  make <folder> <name>    makes a folder in it and looks into that
  choose <folder>         makes it a project, which a phone may search
  starting <folder>       the tokens that a task there would begin with (\"-\" for no folder)
  set-model <session> --model <provider>/<id> [--effort <effort>]
  list                    the sessions, the most recent first
  show <session>          a conversation
  say <session> <text>    sends a message and shows its turn until that ends
  new <folder> <text>     starts a task in a folder of the core (\"-\" for none) and shows its first turn
  runs <session>          the current run strip, oldest first
  ultracode <session> on|off
  stop-run <session> <run>
  see <session> <path>    the file, or add text | picture <width> <height> | page <number> <width> [password] for its contents (pages from zero)
  thumbnail <reference>   writes image bytes to stdout
  take-back <session> <name>   prints the waiting message if it came back
  stop <session>          stops the running turn
  clear <session>         clears the context, keeping the transcript
  cache <session> [on|off]   how the prompt cache stands, after its renewal was stopped or taken up again
  versions [check | update | restart | restart-now | stop]
                          the versions of the Coy on the computer, or each step until that is done

  page <port>             the proxy of a page on the host, until stdin ends
  files                   the files between this phone and the host, the newest first
  send-file <path>        sends a file and ends when the host has it: [--session <session>] [--note <text>] [--transfer <id>]
  receive <folder>        takes every file that is offered and ends when one has landed, or [--count <files>]
  refuse-file | pause-file | resume-file | cancel-file <id>

What is asked meanwhile is answered on stdin, a line for each: allow, always, rules (allow the command from now on by the rules that the
host proposes), or deny with a reason;
for a question its options by number, or words of your own.
For a command: answer <id> type <text> | secret <text> | stop | again | close. Omit the text for Enter alone.
For new: [--ultracode on|off] [--model <provider>/<id> [--effort <effort>]]
--file <mime>=<path>: attach a file to say or new. Repeat for each file.
--transfer <id>: goes on with the file that was sent under this id. Files need --host.
--submission <uuid>: the saved name for say or new. A retry uses the same one.
--own <address>/<prefix>: this device's address in a network that it makes, where the host is looked for. With --host.
--store: the folder for hosts and the software key (default .coy-soft-phone in your home folder).
--core: the discovery file of the core, the one of this machine's core when it is not named.";

enum Command {
    List,
    Show(String),
    Archive(String, bool),
    Say(String, Message),
    New(NewTask),
    Settings(String, Option<(String, coy_phone_core::SettingChange)>),
    Models,
    Places,
    Look(Option<String>),
    Make(String, String),
    Choose(String),
    /// What a task in this folder would begin with.
    Starting(Option<String>),
    SetModel(String, coy_phone_core::ModelChoice),
    Switch(String, bool),
    Runs(String),
    StopRun(String, String),
    See(String, String, seen::What),
    Thumbnail(String),
    TakeBack(String, String),
    Stop(String),
    Clear(String),
    Cache(String, Option<bool>),
    Versions(Option<UpdateAct>),
    Page(u16),
    Files(files::Command),
}

enum Action {
    Hosts,
    Pair(String),
    Use(Command),
}

struct Options {
    host: Option<String>,
    core: Option<String>,
    device: String,
    own: Vec<coy_phone_core::reach::OwnNetwork>,
    store: Option<PathBuf>,
    action: Action,
}

fn parse(mut args: Vec<String>) -> Option<Options> {
    let mut option = |name: &str| {
        let at = args.iter().position(|arg| arg == name)?;
        let value = args.get(at + 1)?.clone();
        args.drain(at..=at + 1);
        Some(value)
    };
    let (core, device) = (option("--core"), option("--device"));
    let own = match option("--own") {
        Some(network) => {
            let (address, prefix) = network.split_once('/')?;
            vec![coy_phone_core::reach::OwnNetwork { address: address.parse().ok()?, prefix: prefix.parse().ok()?, cable: true }]
        }
        None => Vec::new(),
    };
    let (host, store, name) = (option("--host"), option("--store"), option("--name"));
    if host.is_some() && core.is_some() {
        return None;
    }
    let switch = |word: &str| match word {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    let ultracode = match option("--ultracode") {
        Some(value) => Some(switch(&value)?),
        None => None,
    };
    let submission = option("--submission");
    let (session, note, transfer, count) = (option("--session"), option("--note"), option("--transfer"), option("--count"));
    let effort = option("--effort");
    let model = match option("--model") {
        Some(value) => {
            let (provider, id) = value.split_once('/')?;
            Some(coy_phone_core::ModelChoice { provider: provider.into(), model: id.into(), effort })
        }
        None if effort.is_some() => return None,
        None => None,
    };
    let mut files = Vec::new();
    while let Some(value) = option("--file") {
        let (mime, path) = value.split_once('=')?;
        let name = std::path::Path::new(path).file_name()?.to_str()?.to_owned();
        files.push(coy_phone_core::PromptFile { path: path.into(), name, mime: mime.into() });
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    // Do not quietly discard a file or start work on a different model from the one the person asked for.
    let command = args.first().copied()?;
    if (ultracode.is_some() && command != "new")
        || (model.is_some() && !matches!(command, "new" | "set-model"))
        || ((!files.is_empty() || submission.is_some()) && !matches!(command, "new" | "say"))
    {
        return None;
    }
    if ((session.is_some() || note.is_some() || transfer.is_some()) && command != "send-file") || (count.is_some() && command != "receive") {
        return None;
    }
    let submission = || submission.unwrap_or_else(mixdog_app_server_client::engine::new_op_id);
    let action = match args[..] {
        ["hosts"] if host.is_none() && core.is_none() && name.is_none() => Action::Hosts,
        ["pair", invitation] if host.is_none() && core.is_none() => Action::Pair(invitation.to_string()),
        _ if name.is_some() => return None,
        _ => Action::Use(match args[..] {
            [action @ ("archive" | "unarchive"), session] => Command::Archive(session.into(), action == "archive"),
            ["setting", page] => Command::Settings(page.into(), None),
            ["set", page, setting, change] => Command::Settings(page.into(), Some((setting.into(), serde_json::from_str(change).ok()?))),
            ["models"] => Command::Models,
            ["starting", folder] => Command::Starting((folder != "-").then(|| folder.into())),
            ["set-model", session] => Command::SetModel(session.into(), model?),
            ["list"] => Command::List,
            ["show", session] => Command::Show(session.into()),
            ["say", session, text] => Command::Say(session.into(), Message { files, name: submission(), text: text.into() }),
            ["new", folder, text] => Command::New(NewTask {
                model,
                files,
                name: submission(),
                folder: Some(folder.to_owned()).filter(|folder| folder != "-"),
                text: text.into(),
                ultracode,
            }),
            ["places"] => Command::Places,
            ["look"] => Command::Look(None),
            ["look", folder] => Command::Look(Some(folder.into())),
            ["make", folder, name] => Command::Make(folder.into(), name.into()),
            ["choose", folder] => Command::Choose(folder.into()),
            ["ultracode", session, on] => Command::Switch(session.into(), switch(on)?),
            ["runs", session] => Command::Runs(session.into()),
            ["stop-run", session, run] => Command::StopRun(session.into(), run.into()),
            ["see", session, path, ref rest @ ..] => Command::See(session.into(), path.into(), seen::What::parse(rest)?),
            ["thumbnail", reference] => Command::Thumbnail(reference.into()),
            ["take-back", session, name] => Command::TakeBack(session.into(), name.into()),
            ["stop", session] => Command::Stop(session.into()),
            ["clear", session] => Command::Clear(session.into()),
            ["cache", session] => Command::Cache(session.into(), None),
            ["cache", session, on] => Command::Cache(session.into(), Some(switch(on)?)),
            ["versions"] => Command::Versions(None),
            ["versions", act] => Command::Versions(Some(match act {
                "check" => UpdateAct::Check,
                "update" => UpdateAct::Update,
                "restart" => UpdateAct::Restart,
                "restart-now" => UpdateAct::RestartNow,
                "stop" => UpdateAct::Stop,
                _ => return None,
            })),
            _ if host.is_none() => return None,
            ["page", port] => Command::Page(port.parse::<std::num::NonZeroU16>().ok()?.get()),
            ["files"] => Command::Files(files::Command::List),
            ["send-file", path] => Command::Files(files::Command::Send { path: path.into(), session, note, transfer }),
            ["receive", folder] => {
                let count = count.map_or(Some(1), |count| count.parse().ok())?;
                Command::Files(files::Command::Receive { folder: folder.into(), count })
            }
            ["refuse-file", id] => Command::Files(files::Command::Refuse(id.into())),
            ["pause-file", id] => Command::Files(files::Command::Pause(id.into())),
            ["resume-file", id] => Command::Files(files::Command::Resume(id.into())),
            ["cancel-file", id] => Command::Files(files::Command::Cancel(id.into())),
            _ => return None,
        }),
    };
    Some(Options { core, host, own, action, store: store.map(PathBuf::from), device: name.or(device).unwrap_or_else(|| "Soft phone".into()) })
}

#[tokio::main]
async fn main() -> ExitCode {
    let Some(options) = parse(std::env::args().skip(1).collect()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    match run(options).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("coy-soft-phone: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(options: Options) -> Result<(), Box<dyn std::error::Error>> {
    let Options { core, host, device, own, store, action } = options;
    let store = || store.clone().or_else(|| std::env::home_dir().map(|home| home.join(".coy-soft-phone"))).ok_or("name a folder with --store");
    let command = match action {
        Action::Hosts => return direct::list(&store()?),
        Action::Pair(invitation) => return direct::pair(&store()?, &invitation, &device).await,
        Action::Use(command) => command,
    };
    let (phone, updates) = if let Some(id) = host {
        let (phone, updates) = direct::connect(&store()?, &id, device)?;
        phone.set_own_networks(own);
        if let Command::Page(port) = command {
            let way = phone.open_page(port).await.map_err(|why| format!("{why:?}"))?;
            println!("proxy 127.0.0.1:{} {} {}", way.port(), way.user(), way.password());
            let mut lines = stdin();
            while lines.recv().await.is_some() {}
            drop(way);
            phone.close().await;
            return Ok(());
        }
        if let Command::Files(command) = command {
            return files::run(command, phone, updates, store()?).await;
        }
        (phone, updates)
    } else {
        let core = core.map_or_else(local::LocalCore::here, |file| local::LocalCore::new(file.into()));
        Connection::start(ConnectionOptions {
            core: CoreRef { id: "local".into(), name: "This machine".into() },
            connector: Arc::new(core),
            device,
            version: String::new(),
        })
    };
    let mut screen = Screen {
        phone: Arc::new(phone),
        updates,
        rows: Vec::new(),
        working: false,
        cache: None,
        context: None,
        printer: Printer::default(),
        lines: stdin(),
        asking: Vec::new(),
    };
    let done = screen.run(command).await;
    screen.phone.close().await;
    Ok(done?)
}

/// The lines typed, read on a thread of its own: a read of the console cannot be given up.
fn stdin() -> UnboundedReceiver<String> {
    let (sender, lines) = unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                return;
            }
        }
    });
    lines
}

/// What the app would show.
struct Screen {
    phone: Arc<Connection>,
    updates: Updates,
    rows: Vec<Arc<Row>>,
    working: bool,
    cache: Option<CacheStatus>,
    context: Option<coy_phone_core::ContextUse>,
    printer: Printer,
    lines: UnboundedReceiver<String>,
    /// The cards as they were printed last. A command can gain its context a little later.
    asking: Vec<Request>,
}

fn told(why: coy_phone_core::FolderFailure) -> PhoneError {
    PhoneError::Refused { code: None, message: format!("{why:?}") }
}

impl Screen {
    /// The calls for folders do not wait for a connection as others do. The app asks again once there is one.
    async fn known(&self) -> Result<(), PhoneError> {
        self.phone.projects().await.map(drop)
    }

    async fn run(&mut self, command: Command) -> Result<(), PhoneError> {
        match command {
            Command::Settings(id, change) => {
                use coy_phone_core::SettingsRefused;
                let answer = match change {
                    Some((key, change)) => self.phone.change_setting(&id, &key, change).await,
                    None => self.phone.settings_page(&id).await,
                };
                let page = answer.map_err(|e| match e {
                    SettingsRefused::Client(error) => PhoneError::from(error),
                    other => PhoneError::Refused { code: None, message: format!("{other:?}") },
                })?;
                println!("{}\t{}", page.id, page.title.text);
                for group in page.groups {
                    if let Some(title) = group.title {
                        println!("[{}]", title.text);
                    }
                    for setting in group.items {
                        println!("{}\t{}\t{}", setting.id, setting.title.text, serde_json::json!(setting));
                    }
                }
                Ok(())
            }
            Command::Places => {
                self.known().await?;
                for place in self.phone.folder_places().await.map_err(told)? {
                    println!("{}\t{}\t{}", format!("{:?}", place.kind).to_lowercase(), place.path, place.name);
                }
                Ok(())
            }
            Command::Look(folder) => {
                self.known().await?;
                let shown = self.phone.look_into(folder.as_deref()).await.map_err(told)?;
                println!("{}\t{}", shown.path, shown.parent.as_deref().unwrap_or("-"));
                for folder in shown.folders {
                    println!("{}\t{}\t{}", folder.name, folder.path, if folder.is_repository { "git" } else { "" });
                }
                Ok(())
            }
            Command::Make(folder, name) => {
                self.known().await?;
                println!("{}", self.phone.make_folder(&folder, &name).await.map_err(told)?.path);
                Ok(())
            }
            Command::Choose(folder) => {
                self.known().await?;
                println!("{}", self.phone.choose_folder(&folder).await.map_err(told)?.path);
                Ok(())
            }
            Command::Models => {
                for provider in self.phone.models().await? {
                    println!("{provider:?}");
                }
                println!("new: {:?}", self.phone.new_task_model().await?);
                Ok(())
            }
            Command::Starting(folder) => {
                println!("{:?}", self.phone.starting_context(folder.as_deref(), None, None).await?);
                Ok(())
            }
            Command::SetModel(session, choice) => self.phone.set_model(&session, choice).await,
            Command::List => {
                while !self.phone.sessions().known {
                    self.follow("").await?;
                }
                for session in self.phone.sessions().items {
                    println!("{}", print::session(&session));
                }
                Ok(())
            }
            // They need no conversation, and never come here.
            Command::Page(_) | Command::Files(_) => Ok(()),
            Command::Archive(session, true) => self.phone.archive(&session).await,
            Command::Archive(session, false) => self.phone.unarchive(&session).await,
            Command::Show(session) => {
                self.open(&session).await?;
                self.printer.all(&self.rows);
                Ok(())
            }
            Command::Say(session, message) => {
                eprintln!("submission {}", message.name);
                self.open(&session).await?;
                self.printer.skip(&self.rows);
                let (phone, to) = (self.phone.clone(), session.clone());
                let name = self.meanwhile(&session, async move { phone.send(&to, message).await }).await?;
                self.turn(&session, &name).await
            }
            Command::See(session, path, what) => {
                self.known().await?;
                what.show(&self.phone, &session, &path).await
            }
            Command::Thumbnail(reference) => {
                use std::io::Write;
                if let Some(bytes) = self.phone.thumbnail(&reference).await? {
                    std::io::stdout().write_all(&bytes).map_err(|error| PhoneError::Protocol(error.to_string()))?;
                }
                Ok(())
            }
            Command::TakeBack(session, name) => {
                if let Some(text) = self.phone.take_back(&session, &name).await? {
                    println!("{text}");
                }
                Ok(())
            }
            Command::Stop(session) => {
                let phone = self.phone.clone();
                if let Some(text) = self.meanwhile("", async move { phone.stop(&session).await }).await? {
                    println!("{text}");
                }
                Ok(())
            }
            Command::Clear(session) => {
                let result = self.phone.clear_context(&session).await?;
                println!("{}", serde_json::json!({"cleared":result.cleared,"tokensBefore":result.tokens_before}));
                Ok(())
            }
            Command::Switch(session, on) => self.phone.set_ultracode(&session, on).await,
            Command::Cache(session, on) => {
                self.open(&session).await?;
                if let Some(on) = on {
                    let status =
                        self.phone.set_cache_keep(&session, on).await.map_err(|refused| PhoneError::Refused { code: None, message: format!("{refused:?}") })?;
                    self.cache = Some(status);
                }
                println!("{:?}", self.cache);
                if let Some(context) = self.context {
                    println!("{context:?}");
                }
                Ok(())
            }
            Command::Versions(act) => self.versions(act).await,
            Command::Runs(session) => {
                // A one-shot command cannot wait for a change: a quiet run might never send another step.
                self.phone.open(&session).await?;
                for run in self.phone.refresh_runs(&session).await? {
                    println!("{run:?}");
                }
                Ok(())
            }
            Command::StopRun(session, run) => {
                self.phone.open(&session).await?;
                self.phone.refresh_runs(&session).await?;
                self.phone.stop_run(&session, &run).await
            }
            Command::New(task) => {
                eprintln!("submission {}", task.name);
                let phone = self.phone.clone();
                let session = self.meanwhile("", async move { phone.start_task(task).await }).await?;
                eprintln!("session {}", session.id);
                self.open(&session.id).await?;
                self.turn(&session.id, "").await
            }
        }
    }

    /// The version that the core runs, and what the desktop there says of the next one.
    fn version(&self) -> Option<(String, Option<ComputerUpdate>)> {
        match self.phone.link() {
            LinkState::Online(core) => Some((core.version, core.computer_update)),
            _ => None,
        }
    }

    async fn versions(&mut self, act: Option<UpdateAct>) -> Result<(), PhoneError> {
        // A desktop that has just connected tells nothing yet.
        let begun = Instant::now();
        while self.version().is_none_or(|(_, update)| update.is_none()) && begun.elapsed() < Duration::from_secs(20) {
            let _ = tokio::time::timeout(Duration::from_secs(1), self.follow("")).await;
        }
        let first = self.version();
        println!("{first:?}");
        let Some(act) = act else { return Ok(()) };
        let phone = self.phone.clone();
        self.meanwhile("", async move { phone.update_computer(act).await }).await?;
        let (mut last, mut moved) = (first.clone(), false);
        loop {
            let now = self.version();
            if now != last {
                println!("{:.1} s {now:?}", begun.elapsed().as_secs_f32());
                (last, moved) = (now.clone(), true);
            }
            if let Some((_, Some(update))) = &now {
                let goes_on = update.restarts || matches!(update.stand, Stand::Looking | Stand::Downloading | Stand::Installing);
                if moved && !goes_on {
                    return Ok(());
                }
            }
            self.follow("").await?;
        }
    }

    /// Asks something of the core, and goes on taking in what is told until it is answered.
    async fn meanwhile<T: Send + 'static>(
        &mut self,
        session: &str,
        asking: impl Future<Output = Result<T, PhoneError>> + Send + 'static,
    ) -> Result<T, PhoneError> {
        let mut asking = tokio::spawn(asking);
        loop {
            tokio::select! {
                answered = &mut asking => return answered.expect("a call does not panic"),
                followed = self.follow(session) => followed?,
            }
        }
    }

    /// Opens the conversation and has its rows.
    async fn open(&mut self, session: &str) -> Result<(), PhoneError> {
        let (phone, opened) = (self.phone.clone(), session.to_owned());
        self.meanwhile(session, async move { phone.open(&opened).await }).await?;
        // A new task can ask before we know its session id.
        self.questions(session, self.phone.requests());
        // Even an empty conversation has a state, which is told with its rows.
        while self.rows.is_empty() {
            self.follow(session).await?;
        }
        Ok(())
    }

    /// Shows the turn of the message that was sent under a name, or the first one, until it has ended.
    async fn turn(&mut self, session: &str, named: &str) -> Result<(), PhoneError> {
        loop {
            self.printer.more(&self.rows);
            let sent = |row: &Arc<Row>| matches!(row.as_ref(), Row::UserMessage { sent_as, .. } if sent_as.iter().any(|name| name == named));
            let from = if named.is_empty() { Some(0) } else { self.rows.iter().position(sent) };
            let ended = from.is_some_and(|from| self.rows[from..].iter().any(|row| matches!(row.as_ref(), Row::TurnEnd { .. })));
            if ended && !self.working {
                self.printer.all(&self.rows);
                return Ok(());
            }
            self.follow(session).await?;
        }
    }

    /// Takes in one update, or a line that was typed.
    async fn follow(&mut self, session: &str) -> Result<(), PhoneError> {
        let update = tokio::select! {
            update = self.updates.next() => update.ok_or(PhoneError::Closed)?,
            Some(line) = self.lines.recv(), if !self.asking.is_empty() => {
                self.answered(&line);
                return Ok(());
            }
        };
        match update {
            Update::Link(LinkState::Online(core)) => eprintln!("online: Coy {} on {} via {:?}", core.version, core.system, core.connected_from),
            Update::Link(LinkState::Connecting { problem: None, .. }) => {}
            Update::Link(LinkState::Connecting { attempt, problem: Some(problem) }) => eprintln!("not connected ({attempt}): {problem}"),
            Update::Link(LinkState::Reconnecting { attempt, problem }) => eprintln!("the connection was lost, connecting again ({attempt}): {problem:?}"),
            Update::Link(LinkState::Closed(why)) => eprintln!("closed: {why:?}"),
            Update::Conversation { session: of, edits, state } if of == session => {
                for edit in edits {
                    match edit {
                        Edit::Splice { at, remove, insert } => drop(self.rows.splice(at..at + remove, insert)),
                        Edit::Replace { at, item } => self.rows[at] = item,
                    }
                }
                if let Some(state) = state {
                    self.working = state.working;
                    self.cache.clone_from(&state.cache);
                    self.context = state.context.map(|context| context.used);
                    for waiting in state.queued {
                        eprintln!("waiting {}: {}", waiting.id, waiting.text);
                    }
                    if let Some(on) = state.ultracode {
                        eprintln!("ultracode: {on}");
                    }
                    for run in state.runs {
                        eprintln!("{run:?}");
                    }
                }
            }
            Update::ConversationEnded { .. } => return Err(PhoneError::Protocol("the session was deleted or archived".into())),
            Update::GivenBack { text, .. } => eprintln!("another device stopped it, and the message comes back: {text}"),
            Update::Requests(requests) => self.questions(session, requests),
            Update::Conversation { .. } | Update::Sessions { .. } | Update::Hooks { .. } | Update::SideChat { .. } | Update::SideRefused { .. } => {}
        }
        Ok(())
    }

    fn questions(&mut self, session: &str, requests: Vec<Request>) {
        let here: Vec<_> = requests.into_iter().filter(|request| request.session == session).collect();
        for request in &here {
            if !self.asking.contains(request) {
                eprintln!("{}", print::request(request));
            }
        }
        self.asking = here;
    }

    /// A command is answered by id, never by its place: an answer meant for it must not go to an agent.
    fn answered(&mut self, line: &str) {
        if line.trim() == "rules"
            && let Some(at) = self.asking.iter().position(|request| matches!(request.kind, RequestKind::Tool { .. }))
        {
            let id = self.asking.remove(at).id;
            let phone = self.phone.clone();
            tokio::spawn(async move {
                match phone.rules_for(&id).await {
                    Ok(rules) if rules.is_empty() => eprintln!("no rules: allow or deny it"),
                    Ok(rules) => {
                        eprintln!("rules: {}", rules.join(", "));
                        match phone.answer(&id, Answer::AllowBy { rules }).await {
                            Ok(()) => eprintln!("answered"),
                            Err(error) => eprintln!("not answered: {error}"),
                        }
                    }
                    Err(error) => eprintln!("no rules: {error}"),
                }
            });
            return;
        }
        let Some((request, answer)) = read(&self.asking, line) else {
            for request in &self.asking {
                eprintln!("{}", print::request(request));
            }
            return;
        };
        let id = request.id.clone();
        // A lost command reply needs another look, not an automatic retry. Keep the card until the core takes it away.
        if !matches!(request.kind, RequestKind::Command(_)) {
            self.asking.retain(|request| request.id != id);
        }
        let phone = self.phone.clone();
        // Beside the updates: the answer may wait for a connection, and what it brings about comes as updates.
        tokio::spawn(async move {
            match phone.answer(&id, answer).await {
                Ok(()) => eprintln!("answered"),
                Err(error) => eprintln!("not answered: {error}"),
            }
        });
    }
}

/// A typed answer; `None` when it is none to this request.
fn read<'a>(requests: &'a [Request], line: &str) -> Option<(&'a Request, Answer)> {
    if let Some(rest) = line.trim_start().strip_prefix("answer ") {
        let (id, rest) = rest.split_once(' ')?;
        let request = requests.iter().find(|request| request.id == id && matches!(request.kind, RequestKind::Command(_)))?;
        // Strip only the delimiter. Spaces at either end can be part of a password.
        let (word, text) = rest.split_once(' ').unwrap_or((rest, ""));
        let answer = match word {
            "type" => Answer::Type(text.into()),
            "secret" => Answer::TypeSecret(text.into()),
            "stop" if text.is_empty() => Answer::Stop,
            "again" if text.is_empty() => Answer::RunAgain,
            "close" if text.is_empty() => Answer::Dismiss,
            _ => return None,
        };
        return Some((request, answer));
    }
    let request = requests.iter().find(|request| !matches!(request.kind, RequestKind::Command(_)))?;
    let line = line.trim();
    let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let answer = match (&request.kind, word) {
        (RequestKind::Questions(questions), _) if line.is_empty() => (!questions.is_empty()).then_some(Answer::Dismiss),
        (RequestKind::Questions(questions), _) => Some(options(questions, line).map_or_else(|| Answer::Reply(line.to_owned()), Answer::Answers)),
        (_, "deny") => Some(Answer::Deny { reason: Some(rest.trim().to_owned()).filter(|reason| !reason.is_empty()) }),
        (RequestKind::Tool { .. }, "allow") => Some(Answer::Allow),
        (RequestKind::Tool { lasting: Some(_), .. }, "always") => Some(Answer::AllowAlways),
        _ => None,
    }?;
    Some((request, answer))
}

/// One number for each question, "-" for one that is skipped.
fn options(questions: &[Question], line: &str) -> Option<Vec<Option<QuestionAnswer>>> {
    let words: Vec<&str> = line.split_whitespace().collect();
    if words.len() != questions.len() {
        return None;
    }
    let pick = |(question, word): (&Question, &&str)| {
        if *word == "-" {
            return Some(None);
        }
        let option = question.options.get(word.parse::<usize>().ok()?.checked_sub(1)?)?;
        Some(Some(QuestionAnswer { selected: vec![option.label.clone()], text: None }))
    };
    questions.iter().zip(&words).map(pick).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_answered_by_id_and_spaces_are_part_of_the_answer() {
        let mut request = Request {
            id: "command:1".into(),
            session: "a".into(),
            reason: None,
            folder: Some("/w".into()),
            asked_at: 1,
            expires_at: None,
            kind: RequestKind::Command(coy_phone_core::CommandQuestion {
                command: "install".into(),
                said: None,
                sure: true,
                question: "Password:".into(),
                before: vec!["Ready".into()],
                kind: coy_phone_core::ShellPromptKind::Password,
                yes_no: None,
                takes_answer: true,
                can_run_again: false,
            }),
        };
        let card = print::request(&request);
        assert!(card.contains("Ready") && card.contains("answer command:1 secret") && !card.contains("type <text>"));
        let command = request.clone();
        request.id = "agent".into();
        request.kind = RequestKind::Questions(vec![]);
        let requests = [request, command];
        assert!(read(&requests, "answer command:2 secret wrong").is_none());
        for (line, answer) in [
            ("type", Answer::Type(String::new())),
            ("type a b", Answer::Type("a b".into())),
            ("secret  x ", Answer::TypeSecret(" x ".into())),
            ("stop", Answer::Stop),
            ("again", Answer::RunAgain),
            ("close", Answer::Dismiss),
        ] {
            assert_eq!(read(&requests, &format!("answer command:1 {line}")), Some((&requests[1], answer)));
        }
    }

    #[test]
    fn a_saved_submission_and_its_files_and_settings_go_to_the_right_command() {
        let args = |line: &str| parse(line.split_whitespace().map(str::to_owned).collect());
        let name = "4f0e4504-17a9-4e89-9f76-79415a3554cc";
        let files = format!("--submission {name} --file image/png=dir/one.png --file text/plain=two.txt");
        let Action::Use(Command::Say(_, message)) = args(&format!("say a hello {files}")).unwrap().action else { panic!() };
        assert_eq!(message.name, name);
        assert_eq!(message.files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), ["one.png", "two.txt"]);
        let Action::Use(Command::New(task)) = args(&format!("new - hello {files} --ultracode off --model p/a/b --effort high")).unwrap().action else {
            panic!()
        };
        assert_eq!(task.files, message.files);
        assert_eq!(task.name, name);
        assert_eq!(task.ultracode, Some(false));
        let choice = task.model.unwrap();
        assert_eq!((choice.provider.as_str(), choice.model.as_str(), choice.effort.as_deref()), ("p", "a/b", Some("high")));
        for bad in ["list --file text/plain=a", "new - x --effort high", "say a hello --model p/a", "show a --ultracode on"] {
            assert!(args(bad).is_none());
        }
    }

    #[test]
    fn host_and_store_apply_to_every_command_but_discovery_is_a_different_way_in() {
        let args = |line: &str| parse(line.split_whitespace().map(str::to_owned).collect());
        for command in [
            "list",
            "show a",
            "say a hello",
            "new - hello",
            "stop a",
            "take-back a n",
            "archive a",
            "unarchive a",
            "thumbnail ref",
            "models",
            "set-model a --model p/m",
            "ultracode a on",
            "cache a",
            "cache a off",
            "versions",
            "versions restart-now",
            "runs a",
            "stop-run a r",
            "page 5173",
            "files",
            "send-file a.bin --session s --note text --transfer id",
            "receive folder --count 3",
            "refuse-file id",
            "pause-file id",
            "resume-file id",
            "cancel-file id",
        ] {
            let options = args(&format!("{command} --host one --store folder")).unwrap();
            assert_eq!(options.host.as_deref(), Some("one"));
            assert_eq!(options.store, Some("folder".into()));
            assert!(matches!(options.action, Action::Use(_)));
        }
        assert!(args("--host one --core file list").is_none());
        for bad in ["page 5173", "page --host one", "page 0 --host one", "page 65536 --host one", "page xyz --host one"] {
            assert!(args(bad).is_none(), "{bad}");
        }
        for bad in ["files", "send-file a.bin", "receive a --host one --count many", "receive a --host one --note text", "list --count 2"] {
            assert!(args(bad).is_none(), "{bad}");
        }
        assert!(matches!(args("hosts --store folder").unwrap().action, Action::Hosts));
        let pair = args("pair invitation --name Pocket --store folder").unwrap();
        assert!(matches!(pair.action, Action::Pair(_)));
        assert_eq!(pair.device, "Pocket");
    }
}
