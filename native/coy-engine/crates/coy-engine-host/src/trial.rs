//! `coy-engine --trial <folder> <steps>`, and the same of `coy-gecko`: one page on the web, driven by a list of steps, with pictures of what came
//! of them. For the times when a site is to be tried where no desktop is. It is the engine of the web in all but the fence of this program, for it
//! reads and writes wherever its steps say. (Gecko is behind its own as ever.) So only a build with the feature `the-web` has it, and no release
//! is one.
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use coy_frame_channel::{FrameReader, FrameWriter, InputEvent};
use serde_json::{Value, json};
use url::Url;

use crate::self_test::metrics::emit;
use crate::self_test::pixels::Picture;
use crate::{Edit, Engine, EngineError, Facts, Page, Shows, Size, Tell, ToDesktop};

const SIZE: Size = Size { width: 1280, height: 860, scale: 1. };

/// To be called whenever the engine has something to do.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

struct Trial<E: Engine> {
    tell: Tell,
    facts: Facts,
    /// The number of the last list, files or menu that the page has asked for.
    asked: u64,
    engine: E,
    page: E::Page,
    frames: FrameWriter,
    shown: FrameReader,
    picture: Picture,
    woken: mpsc::Receiver<()>,
}

/// The steps are a list of lists: `["go", url]`, `["wait", ms]`, `["click", x, y]`, `["type", text]`, `["key", name]`, `["wheel", x, y, dy]`,
/// `["back"]`, `["reload"]` and `["shot", name]`, which also says where the page is. `["press", x, y]` is the right button. What the page then asks
/// a person is said too, and answered with `["choose", number, ...]`, `["pick", path, ...]`, `["edit", "cut" | "copy" | "selectAll"]` or
/// `["leave"]`. `build` starts the engine of the web, with its profile in the folder that it is given.
pub fn run<E: Engine>(folder: &Path, steps: &str, build: impl FnOnce(&Path, Wake) -> Result<E, EngineError>) -> Result<(), EngineError> {
    let failed = |what: &dyn std::fmt::Display| EngineError(format!("the trial: {what}"));
    let steps: Vec<Vec<Value>> = serde_json::from_str(steps).map_err(|error| failed(&error))?;
    let profile = folder.join("profile");
    fs::create_dir_all(&profile).map_err(|error| failed(&error))?;
    let name = format!("coy-trial-{}", std::process::id());
    let frames = FrameWriter::create(folder, &name, SIZE.width, SIZE.height).map_err(|error| failed(&error))?;
    let shown = FrameReader::open(folder, &name).map_err(|error| failed(&error))?;
    let (wake, woken) = mpsc::sync_channel(1);
    let wake = move || {
        let _ = wake.try_send(());
    };
    let mut engine = build(&profile, Arc::new(wake))?;
    let tell = Tell::of(Shows::Web);
    let mut page = engine.open(&Url::parse("about:blank").map_err(|error| failed(&error))?, tell.clone())?;
    page.resize(SIZE);
    page.visible(true);
    page.focus(true);
    let (facts, asked) = (Facts::default(), 0);
    let mut trial = Trial { tell, facts, asked, engine, page, frames, shown, picture: Picture::default(), woken };
    trial.runs(Duration::from_secs(1))?;
    for step in steps {
        let text = |at: usize| step.get(at).and_then(Value::as_str).unwrap_or_default();
        let number = |at: usize| step.get(at).and_then(Value::as_f64).unwrap_or_default() as f32;
        match text(0) {
            "go" => trial.page.navigate(&Url::parse(text(1)).map_err(|error| failed(&error))?),
            "wait" => trial.runs(Duration::from_millis(number(1) as u64))?,
            "click" | "press" => {
                let (x, y, button) = (number(1), number(2), if text(0) == "press" { 2 } else { 0 });
                trial.page.input(InputEvent::PointerMove { x, y });
                trial.page.input(InputEvent::PointerDown { x, y, button, clicks: 1 });
                trial.page.input(InputEvent::PointerUp { x, y, button });
            }
            "choose" => trial.page.choose(trial.asked, step[1..].iter().filter_map(Value::as_u64).map(|option| option as usize).collect()),
            "pick" => trial.page.pick(trial.asked, step[1..].iter().filter_map(Value::as_str).map(PathBuf::from).collect()),
            "edit" => trial.page.edit(trial.asked, serde_json::from_value::<Edit>(json!(text(1))).map_err(|error| failed(&error))?),
            "leave" => trial.page.leave(trial.asked),
            "type" => {
                for letter in text(1).chars() {
                    let key = letter.to_string();
                    trial.page.input(InputEvent::KeyDown { key: key.clone(), text: Some(key.clone()), modifiers: 0 });
                    trial.page.input(InputEvent::KeyUp { key, modifiers: 0 });
                    trial.runs(Duration::from_millis(30))?;
                }
            }
            "key" => {
                trial.page.input(InputEvent::KeyDown { key: text(1).into(), text: None, modifiers: 0 });
                trial.page.input(InputEvent::KeyUp { key: text(1).into(), modifiers: 0 });
            }
            "wheel" => trial.page.input(InputEvent::Scroll { x: number(1), y: number(2), dx: 0., dy: number(3) }),
            "back" => trial.page.back(),
            "reload" => trial.page.reload(),
            "shot" => {
                trial.picture.save(&folder.join(format!("{}.png", text(1)))).map_err(|error| failed(&error))?;
                trial.hear();
                let Facts { url, title, loading, missing, .. } = &trial.facts;
                emit(json!({"shot": text(1), "url": url, "title": title, "loading": loading, "missing": missing}));
            }
            other => return Err(failed(&format!("no such step: {other}"))),
        }
    }
    Ok(())
}

impl<E: Engine> Trial<E> {
    /// Says what the page asks a person and where else it leads, and what became of it.
    fn hear(&mut self) {
        let (facts, said) = self.tell.take();
        self.facts = facts.unwrap_or(std::mem::take(&mut self.facts));
        for message in said {
            match &message {
                ToDesktop::Choice(choice) => self.asked = choice.id,
                ToDesktop::Files(files) => self.asked = files.id,
                ToDesktop::Menu(menu) => self.asked = menu.id,
                ToDesktop::DialogGone { .. } | ToDesktop::Copied { .. } | ToDesktop::Open { .. } | ToDesktop::Elsewhere { .. } | ToDesktop::Dialog(_) => {}
                _ => continue,
            }
            emit(json!(message));
        }
    }

    fn runs(&mut self, time: Duration) -> Result<(), EngineError> {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.engine.turn();
            self.page.paint(&mut self.frames)?;
            self.hear();
            if let Some(frame) = self.shown.latest() {
                self.picture.copy(frame);
            }
            let _ = self.woken.recv_timeout(Duration::from_millis(8));
        }
        Ok(())
    }
}
