use super::*;
use mixdog_app_protocol::v2::params::{InstructionsGetOutputStyleParams, InstructionsSaveOutputStyleParams};
use mixdog_core_config::config::output_style::{Catalog, Kind};

#[allow(clippy::disallowed_methods, reason = "inside the instruction read or write lane")]
fn catalog(paths: &InstructionPaths) -> Catalog {
    let user = paths.data_dir.join("output-styles");
    Catalog::read(
        [&paths.shipped_output_styles, &user],
        |dir| {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        },
        |path| decode_file(&std::fs::read(path).ok()?).ok(),
    )
}

fn revision(style: &Kind, body: &str) -> String {
    instruction_revision(style.own, None, &format!("{}\0{body}", style.id()))
}

fn state(paths: &InstructionPaths, stored: Option<&Value>) -> Result<Value, CoreError> {
    let catalog = catalog(paths);
    let style = catalog.chosen(stored).ok_or_else(|| bad_argument("no output style available".into()))?;
    let body = style.body(&catalog);
    let kinds: Vec<_> = catalog
        .kinds()
        .iter()
        .map(|kind| {
            json!({
                "id": kind.id(), "label": kind.label(), "description": kind.description(), "body": kind.body(&catalog), "own": kind.own,
            })
        })
        .collect();
    Ok(json!({
        "group": "outputStyle", "id": "chosen", "label": "Output style", "kind": style.id(),
        "revision": revision(style, &body), "body": body, "kinds": kinds,
    }))
}

/// The editor shows the whole text, so a saved copy must not get the shared format a second time.
fn render(style: &Kind, body: &str) -> String {
    let mut header = String::new();
    if style.own
        && let Found::Text(text) = read_instruction_file(&style.path)
        && let Some(block) = frontmatter().find(js_trim(&text))
    {
        for line in block.as_str().lines().skip(1) {
            if !line.starts_with("keep-shared-format:") && line.trim_end() != "---" {
                header.push_str(line);
                header.push('\n');
            }
        }
    }
    if !style.own || (style.id() == "own" && header.is_empty()) {
        header.push_str("name: own\ntitle: Own text\n");
    }
    format!("---\n{header}keep-shared-format: false\n---\n\n{body}\n")
}

fn destination(paths: &InstructionPaths, style: &Kind) -> PathBuf {
    if style.own { style.path.clone() } else { paths.data_dir.join("output-styles/own.md") }
}

fn save(
    paths: &InstructionPaths,
    stored: Option<&Value>,
    body: &str,
    expected: Option<&Value>,
    lane: &mixdog_rt::InLane<DurabilityIo>,
) -> Result<String, CoreError> {
    let current = catalog(paths);
    let chosen = current.chosen(stored).ok_or_else(|| bad_argument("no output style available".into()))?;
    let target = destination(paths, chosen);
    locked(&target, || {
        let catalog = catalog(paths);
        let style = catalog.chosen(stored).ok_or_else(|| bad_argument("no output style available".into()))?;
        if destination(paths, style) != target {
            return Err(coded(DOMAIN, CONFLICT, format!("{CONFLICT}: output style changed since it was loaded")));
        }
        let before = json!({"revision": revision(style, &style.body(&catalog))});
        InstructionsService::assert_current(expected, &before, "chosen")?;
        for kind in catalog.kinds().iter().filter(|kind| !kind.own) {
            if kind.body(&catalog).replace("\r\n", "\n") == body {
                return Ok(kind.id().to_owned());
            }
        }
        let id = if style.own { style.id() } else { "own" };
        write_text(lane, &target, render(style, body))?;
        Ok(id.to_owned())
    })
}

impl InstructionsService {
    async fn output_style_state(&self, req: &CoreRequest) -> Result<Value, CoreError> {
        let paths = self.paths.clone();
        let styles = self.styles.clone();
        on_lane(self.interactive, &req.ctx.cancel, move |_| state(&paths, styles.selection().as_ref())).await?
    }

    pub(super) async fn get_output_style(&self, req: &CoreRequest) -> Result<Value, CoreError> {
        let _: InstructionsGetOutputStyleParams = decode(req)?;
        self.output_style_state(req).await
    }

    pub(super) async fn save_output_style(&self, req: &CoreRequest) -> Result<Value, CoreError> {
        let params: InstructionsSaveOutputStyleParams = decode(req)?;
        let body = instruction_text(&params.input)?;
        let paths = self.paths.clone();
        let styles = self.styles.clone();
        self.ops_run(
            req,
            || async {
                on_lane(self.durability, &req.ctx.cancel, move |lane| {
                    styles.edit(lane, |stored| save(&paths, stored, &body, params.input.get("expectedRevision"), lane))
                })
                .await??;
                self.changed.changed().await;
                self.output_style_state(req).await
            },
            || self.output_style_state(req),
        )
        .await
    }
}
