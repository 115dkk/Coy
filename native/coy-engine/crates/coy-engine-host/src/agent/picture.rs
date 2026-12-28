//! A picture comes from the same BGRA publication as the desktop, never a page script.
use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use image::{
    ImageEncoder, RgbImage,
    codecs::{jpeg::JpegEncoder, png::PngEncoder},
    imageops,
};

const LIMIT: usize = 8_000_000;

fn encode(mut image: RgbImage, p: &Value, partial: bool) -> Reply {
    let (width, height) = image.dimensions();
    let quality = p["quality"].as_u64().unwrap_or(85).clamp(1, 100) as u8;
    loop {
        let (w, h) = image.dimensions();
        let mut bytes = Vec::new();
        let (mime, result) = match p["format"].as_str() {
            Some("png") => ("image/png", PngEncoder::new(&mut bytes).write_image(&image, w, h, image::ExtendedColorType::Rgb8)),
            Some("jpeg") => ("image/jpeg", JpegEncoder::new_with_quality(&mut bytes, quality).write_image(&image, w, h, image::ExtendedColorType::Rgb8)),
            _ => return Err(Refusal::invalid("expected PNG or JPEG")),
        };
        result.map_err(|_| Refusal::failed("could not encode the picture"))?;
        if bytes.len().div_ceil(3) * 4 <= LIMIT {
            let mut result = json!({"width":w,"height":h,"mimeType":mime,"data":STANDARD.encode(bytes),"partial":partial});
            if (w, h) != (width, height) {
                result["scaledFrom"] = json!({"width":width,"height":height,"scale":f64::from(w)/f64::from(width)});
            }
            return Ok(result);
        }
        image = imageops::resize(&image, (w * 3 / 4).max(1), (h * 3 / 4).max(1), imageops::FilterType::Nearest);
    }
}

pub(super) struct Capture {
    id: u64,
    size: Size,
    scale: f64,
    masks: Vec<Rect>,
    image: Option<Crop>,
}
struct Crop {
    image: RgbImage,
    x: u32,
    y: u32,
    partial: bool,
}
#[derive(serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Mask {
    Field,
    Frame,
}
#[derive(serde::Deserialize)]
struct Rect {
    kind: Mask,
    key: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

fn masks(response: Value) -> Result<Vec<Rect>, Refusal> {
    let invalid = || Refusal::failed("could not locate private fields");
    let rects = response["ok"]["rects"].as_array().filter(|r| r.len() <= 256).ok_or_else(invalid)?;
    rects
        .iter()
        .map(|value| {
            let rect: Rect = serde_json::from_value(value.clone()).map_err(|_| invalid())?;
            if rect.width <= 0. || rect.height <= 0. {
                return Err(invalid());
            }
            Ok(rect)
        })
        .collect()
}

impl Crop {
    fn cover(&mut self, rect: &Rect, scale: f64) -> bool {
        let left = ((rect.x * scale).floor() as u32).saturating_sub(self.x);
        let top = ((rect.y * scale).floor() as u32).saturating_sub(self.y);
        let right = (((rect.x + rect.width) * scale).ceil() as u32).saturating_sub(self.x).min(self.image.width());
        let bottom = (((rect.y + rect.height) * scale).ceil() as u32).saturating_sub(self.y).min(self.image.height());
        if left >= right || top >= bottom {
            return false;
        }
        let stride = self.image.width() as usize * 3;
        for row in top..bottom {
            let at = row as usize * stride;
            self.image.as_mut()[at + left as usize * 3..at + right as usize * 3].fill(0);
        }
        true
    }
}

fn crop(frame: coy_frame_channel::Frame<'_>, p: &Value, scale: f64, clip: &Value) -> Result<Crop, Refusal> {
    let (width, height) = (frame.width, frame.height);
    let mut partial = p["fullPage"] == true;
    let (x, y, right, bottom) = if clip.is_null() {
        (0, 0, width, height)
    } else {
        let number = |name: &str| clip[name].as_f64().map(|v| v * scale).ok_or_else(|| Refusal::invalid("expected a clip rectangle"));
        let (x, y) = (number("x")?, number("y")?);
        let (r, b) = (x + number("width")?, y + number("height")?);
        partial |= x < 0. || y < 0. || r > f64::from(width) || b > f64::from(height);
        (x.floor() as u32, y.floor() as u32, (r.ceil() as u32).min(width), (b.ceil() as u32).min(height))
    };
    if x >= right || y >= bottom {
        return Err(Refusal::failed("the clip is outside the painted viewport"));
    }
    let image = RgbImage::from_fn(right - x, bottom - y, |i, j| {
        let at = ((y + j) * frame.stride + (x + i) * 4) as usize;
        image::Rgb([frame.bgra[at + 2], frame.bgra[at + 1], frame.bgra[at]])
    });
    Ok(Crop { image, x, y, partial })
}

impl Agent {
    pub fn capturing(&self) -> bool {
        self.running.iter().any(|w| w.capture.as_ref().is_some_and(|c| c.image.is_none()))
    }

    pub(super) fn picture(&mut self, w: &mut Work, v: &mut View<'_, impl Page>, answer: Option<Value>) -> Progress {
        let clip = &w.p["clip"];
        if !clip["ref"].is_null() {
            if let Some(answer) = answer {
                let rect = script::answer("ref/call", &w.p, answer, &mut self.snapshot, &self.facts["documentId"])?;
                if !rect["value"]["width"].is_number() {
                    return Err(Refusal::failed("the element is not visible"));
                }
                w.p["clip"] = rect["value"].clone();
                return self.ask(w, v, json!({"do":"masks"}));
            } else {
                let short = script::element(clip, &self.snapshot)?;
                return self.ask(w, v, json!({"do":"call","snapshotId":self.snapshot,"ref":short,"name":"ref-rect"}));
            }
        }
        let scale = f64::from(self.size.scale) * self.facts["zoom"].as_f64().unwrap_or(1.);
        if w.capture.is_none() {
            let Some(before) = answer else {
                return self.ask(w, v, json!({"do":"masks"}));
            };
            w.capture = Some(Capture { id: self.serial, size: self.size, scale, masks: masks(before)?, image: None });
        } else if let Some(after) = answer {
            let mut capture = w.capture.take().expect("capture started");
            if self.size != capture.size || scale != capture.scale {
                return Err(Refusal::failed("the viewport changed during capture"));
            }
            let mut crop = capture.image.take().ok_or_else(|| Refusal::failed("missing picture"))?;
            // A moving field needs both rectangles but counts only once.
            let mut covered = std::collections::HashSet::new();
            let mut fields = 0;
            for rect in capture.masks.into_iter().chain(masks(after)?) {
                if crop.cover(&rect, scale) && covered.insert(rect.key) && matches!(rect.kind, Mask::Field) {
                    fields += 1;
                }
            }
            let mut result = encode(crop.image, &w.p, crop.partial)?;
            if !covered.is_empty() {
                result["covered"] = json!({"fields":fields,"frames":covered.len() - fields});
            }
            return Ok(Some(result));
        }
        let capture = w.capture.as_mut().expect("capture started");
        if w.sent_in != self.facts["documentId"] || self.size != capture.size || scale != capture.scale {
            return Err(Refusal::failed("the page changed during capture"));
        }
        if v.page.capture(capture.id, v.frames).map_err(|e| Refusal::failed(e.0))? == crate::Painted::Frame {
            let frame = v
                .frames
                .published()
                .filter(|f| (f.width, f.height) == (self.size.width, self.size.height))
                .ok_or_else(|| Refusal::failed("no current picture"))?;
            capture.image = Some(crop(frame, &w.p, scale, &w.p["clip"])?);
            return self.ask(w, v, json!({"do":"masks"}));
        }
        w.next = Instant::now() + TICK;
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn noisy_picture_is_reduced_until_even_base64_fits() {
        let mut image = RgbImage::new(2048, 1100);
        getrandom::fill(image.as_mut()).unwrap();
        let result = encode(image, &json!({"format":"png"}), false).unwrap();
        assert_eq!(result["scaledFrom"]["width"], 2048);
        assert!(result["data"].as_str().unwrap().len() <= LIMIT);
    }
}
