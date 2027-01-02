//! Hangul lays out the source once. Turning a page never prints the rest of the document.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mixdog_hwp::{HwpError, HwpPages};
use mixdog_ooxml_text::read_office_file;
use mixdog_rt::time::{self, Instant};
use mixdog_rt::{CancellationToken, CpuBulk, DurabilityIo, InLane, InteractiveIo};

use super::cache::{Identity, cache_key};
use super::convert::{password_protected, wrong_password};
use super::{DocumentPreview, PagesOptions, PreviewError, RawImage, RawPages, job, lock};

pub(super) struct Held {
    key: String,
    pages: HwpPages,
    until: Instant,
}

fn remember(preview: &DocumentPreview, key: String, pages: HwpPages, until: Instant) {
    *lock(&preview.state.hangul) = Some(Held { key, pages, until });
    // A timer owns neither the document nor the worker and cannot evict a later opening.
    let state = Arc::downgrade(&preview.state);
    tokio::spawn(async move {
        time::sleep_until_unrefed(until).await;
        if let Some(state) = state.upgrade() {
            let mut slot = lock(&state.hangul);
            if slot.as_ref().is_some_and(|held| held.until <= until) {
                *slot = None;
            }
        }
    });
}

fn error(cause: HwpError) -> PreviewError {
    match cause {
        HwpError::PasswordProtected => password_protected(),
        HwpError::WrongPassword => wrong_password(),
        other => PreviewError::plain(other.to_string()),
    }
}

fn check(cancel: &CancellationToken) -> Result<(), PreviewError> {
    if cancel.is_cancelled() { Err(PreviewError::aborted()) } else { Ok(()) }
}

async fn draw<R: Send + 'static>(
    preview: &DocumentPreview,
    path: &Path,
    identity: Option<Identity>,
    password: &str,
    cancel: &CancellationToken,
    render: impl FnOnce(&mut HwpPages, &CancellationToken) -> Result<R, PreviewError> + Send + 'static,
) -> Result<R, PreviewError> {
    check(cancel)?;
    let key = identity.map(|id| cache_key(&path.to_string_lossy(), id));
    let held = key.as_ref().and_then(|key| lock(&preview.state.hangul).take().filter(|held| held.key == *key && held.until > Instant::now()));
    let (mut pages, until) = if let Some(held) = held {
        (held.pages, held.until)
    } else {
        let file = path.to_path_buf();
        let read = job(preview.lanes.interactive_io, move |lane: &InLane<InteractiveIo>| read_office_file(lane, &file)).await?;
        let bytes = read.map_err(PreviewError::plain)?;
        check(cancel)?;
        let password = (!password.is_empty()).then(|| password.to_owned());
        let pages = job(preview.lanes.cpu_bulk, move |_: &InLane<CpuBulk>| HwpPages::open(&bytes, password.as_deref())).await?.map_err(error)?;
        (pages, Instant::now() + Duration::from_secs(60))
    };
    let token = cancel.clone();
    let (pages, result) = job(preview.lanes.cpu_bulk, move |_: &InLane<CpuBulk>| {
        check(&token)?;
        let result = render(&mut pages, &token)?;
        Ok::<_, PreviewError>((pages, result))
    })
    .await??;
    check(cancel)?;
    if let (Some(key), Some(before)) = (key, identity)
        && until > Instant::now()
        && super::pages::unchanged_since(preview, path, before).await?
    {
        remember(preview, key, pages, until);
    }
    Ok(result)
}

/// The pool caller owns the deadline. Keep the CPU job attached to the call until it returns or the worker is ended.
pub(super) async fn pdf(preview: &DocumentPreview, path: &Path, output: &Path, identity: Identity, cancel: &CancellationToken) -> Result<(), PreviewError> {
    let bytes = draw(preview, path, Some(identity), "", cancel, |pages, _| {
        let all = (1..=pages.count()).collect::<Vec<_>>();
        pages.pdf(&all).map_err(error)
    })
    .await?;
    if !super::pages::unchanged_since(preview, path, identity).await? {
        return Err(PreviewError::plain("The document changed while it was being printed."));
    }
    check(cancel)?;
    let output = output.to_path_buf();
    job(preview.lanes.durability_io, move |lane: &InLane<DurabilityIo>| mixdog_fsio::write(lane, output, bytes))
        .await?
        .map_err(|cause| PreviewError::plain(cause.to_string()))?;
    check(cancel)
}

pub(super) async fn pictures(
    preview: &DocumentPreview,
    path: &Path,
    identity: Option<Identity>,
    missing: Vec<u64>,
    options: &PagesOptions,
) -> Result<RawPages, PreviewError> {
    let width = options.max_width;
    draw(preview, path, identity, &options.password, &options.cancel, move |pages, cancel| {
        let page_count = pages.count() as u64;
        let mut images = Vec::with_capacity(missing.len());
        for page in missing {
            check(cancel)?;
            if !(1..=page_count).contains(&page) {
                return Err(PreviewError::plain(format!("render page out of range: {page} (document has {page_count})")));
            }
            let picture = pages.picture(page as usize, width).map_err(error)?;
            images.push(RawImage {
                page,
                width: u64::from(picture.width),
                height: u64::from(picture.height),
                mime_type: None,
                data: STANDARD.encode(picture.png),
            });
        }
        Ok(RawPages { page_count, images })
    })
    .await
}
