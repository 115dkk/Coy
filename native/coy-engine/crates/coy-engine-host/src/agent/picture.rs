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

fn crop(frame: coy_frame_channel::Frame<'_>, p: &Value, scale: f64, clip: &Value) -> Reply {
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
    encode(image, p, partial)
}

impl Agent {
    pub(super) fn picture(&mut self, w: &mut Work, v: &mut View<'_, impl Page>, answer: Option<Value>) -> Progress {
        let clip = &w.p["clip"];
        if !clip["ref"].is_null() {
            if let Some(answer) = answer {
                let rect = script::answer("ref/call", &w.p, answer, &mut self.snapshot, &self.facts["documentId"])?;
                if !rect["value"]["width"].is_number() {
                    return Err(Refusal::failed("the element is not visible"));
                }
                w.p["clip"] = rect["value"].clone();
            } else {
                let short = script::element(clip, &self.snapshot)?;
                return self.ask(w, v, json!({"do":"call","snapshotId":self.snapshot,"ref":short,"name":"ref-rect"}));
            }
        }
        if !w.capture_started {
            w.sent_in = self.facts["documentId"].clone();
            w.capture_started = true;
            if v.tell.alone() {
                self.last_frame = self.published;
            }
        } else if w.sent_in != self.facts["documentId"] {
            return Err(Refusal::failed("document changed during capture"));
        }
        if v.tell.alone() {
            v.page.paint(v.frames).map_err(|e| Refusal::failed(e.0))?;
        }
        if let Some(frame) = v.frames.published().filter(|f| f.seq > self.last_frame && (f.width, f.height) == (self.size.width, self.size.height)) {
            self.published = frame.seq;

            let scale = f64::from(self.size.scale) * self.facts["zoom"].as_f64().unwrap_or(1.);
            return crop(frame, &w.p, scale, &w.p["clip"]).map(Some);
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
