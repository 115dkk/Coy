//! `coy-engine --trial <folder> <steps>`: one page on the web, driven by a list of steps, with pictures of what came of them. For the times when
//! a site is to be tried where no desktop is. Only a build with the feature `the-web` has it.
use std::fs;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use coy_engine_host::self_test::pixels::Picture;
use coy_engine_host::{Engine, EngineError, Page, Size, Tell};
use coy_frame_channel::{FrameReader, FrameWriter, InputEvent};
use serde_json::{Value, json};
use url::Url;

use crate::adapter::{ServoEngine, ServoPage};

const SIZE: Size = Size { width: 1280, height: 860, scale: 1. };

struct Trial {
    engine: ServoEngine,
    page: ServoPage,
    frames: FrameWriter,
    shown: FrameReader,
    picture: Picture,
    woken: mpsc::Receiver<()>,
}

/// The steps are a list of lists: `["go", url]`, `["wait", ms]`, `["click", x, y]`, `["type", text]`, `["key", name]`, `["wheel", x, y, dy]`,
/// `["back"]`, `["reload"]` and `["shot", name]`, which also says where the page is.
pub fn run(folder: &Path, steps: &str) -> Result<(), EngineError> {
    let failed = |what: &dyn std::fmt::Display| EngineError(format!("the trial: {what}"));
    let steps: Vec<Vec<Value>> = serde_json::from_str(steps).map_err(|error| failed(&error))?;
    fs::create_dir_all(folder).map_err(|error| failed(&error))?;
    let name = format!("coy-trial-{}", std::process::id());
    let frames = FrameWriter::create(&name, SIZE.width, SIZE.height).map_err(|error| failed(&error))?;
    let shown = FrameReader::open(&name).map_err(|error| failed(&error))?;
    let (wake, woken) = mpsc::sync_channel(1);
    let mut engine = ServoEngine::new(&folder.join("profile"), move || drop(wake.try_send(())));
    let tell = Tell::default();
    let mut page = engine.open(&Url::parse("about:blank").map_err(|error| failed(&error))?, tell.clone())?;
    page.resize(SIZE);
    page.visible(true);
    page.focus(true);
    let mut trial = Trial { engine, page, frames, shown, picture: Picture::default(), woken };
    trial.runs(Duration::from_secs(1))?;
    for step in steps {
        let text = |at: usize| step.get(at).and_then(Value::as_str).unwrap_or_default();
        let number = |at: usize| step.get(at).and_then(Value::as_f64).unwrap_or_default() as f32;
        match text(0) {
            "go" => trial.page.navigate(&Url::parse(text(1)).map_err(|error| failed(&error))?),
            "wait" => trial.runs(Duration::from_millis(number(1) as u64))?,
            "click" => {
                let (x, y) = (number(1), number(2));
                trial.page.input(InputEvent::PointerMove { x, y });
                trial.page.input(InputEvent::PointerDown { x, y, button: 0, clicks: 1 });
                trial.page.input(InputEvent::PointerUp { x, y, button: 0 });
            }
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
                tell.facts(|facts| {
                    let said = json!({"shot": text(1), "url": facts.url, "title": facts.title, "loading": facts.loading});
                    coy_engine_host::self_test::metrics::emit(said);
                });
            }
            other => return Err(failed(&format!("no such step: {other}"))),
        }
    }
    Ok(())
}

impl Trial {
    fn runs(&mut self, time: Duration) -> Result<(), EngineError> {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.engine.turn();
            self.page.paint(&mut self.frames)?;
            if let Some(frame) = self.shown.latest() {
                self.picture.copy(frame);
            }
            let _ = self.woken.recv_timeout(Duration::from_millis(8));
        }
        Ok(())
    }
}
