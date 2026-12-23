//! Params larger than a frame. The core closes the connection on a text frame over `limits.maxInboundFrameBytes`, so the longest
//! strings of such params go ahead as blobs (`blob/put`), and the params name them. The core takes a name only at the places its
//! table lists for the method (`boundary::blob_fields`): the texts, pictures and files of a prompt among them.

use std::io;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use mixdog_app_protocol::boundary::blob_fields;
use serde_json::json;

use crate::api::{ClientError, Json, ProtocolClient};

/// Room for the id, the method's name and what holds them together.
const ENVELOPE_BYTES: usize = 256;
/// A string that is no longer than this gains nothing by going ahead.
const NAME_BYTES: usize = 256;

/// `params` as they fit into a frame of `limit` bytes. Some of them may be too large even so: the engine refuses such a frame.
pub(crate) async fn fit(client: &impl ProtocolClient, method: &str, mut params: Json, limit: u64) -> Result<Json, ClientError> {
    let room = usize::try_from(limit).unwrap_or(usize::MAX).saturating_sub(ENVELOPE_BYTES);
    if written_bytes(&params) <= room {
        return Ok(params);
    }
    let mut places = Vec::new();
    for pointer in blob_fields::fields(method) {
        let segments: Vec<&str> = pointer.split('/').skip(1).collect();
        long_strings(&params, &segments, String::new(), &mut places);
    }
    places.sort_by_key(|(bytes, _)| std::cmp::Reverse(*bytes));
    for (_, place) in places {
        if written_bytes(&params) <= room {
            break;
        }
        let Some(Json::String(text)) = params.pointer_mut(&place).map(Json::take) else { continue };
        // Read back, either form is the same string: the standard decoder takes no other spelling of the same bytes.
        let (bytes, form) = match STANDARD.decode(&text) {
            Ok(bytes) => (bytes, "base64"),
            Err(_) => (text.into_bytes(), "text"),
        };
        let stored = client.put_blob(&bytes, "application/octet-stream").await?;
        if let Some(value) = params.pointer_mut(&place) {
            *value = json!({ "$blobRef": stored.blob.digest, "as": form });
        }
    }
    Ok(params)
}

/// The strings of `value` at `segments`, `*` for every one there, each with its length and its JSON pointer.
fn long_strings(value: &Json, segments: &[&str], at: String, found: &mut Vec<(usize, String)>) {
    let Some((segment, rest)) = segments.split_first() else {
        if let Some(text) = value.as_str().filter(|text| text.len() > NAME_BYTES) {
            found.push((text.len(), at));
        }
        return;
    };
    match value {
        Json::Object(fields) => {
            for (key, field) in fields.iter().filter(|(key, _)| *segment == "*" || segment == key) {
                long_strings(field, rest, format!("{at}/{}", key.replace('~', "~0").replace('/', "~1")), found);
            }
        }
        Json::Array(items) if *segment == "*" => {
            for (index, item) in items.iter().enumerate() {
                long_strings(item, rest, format!("{at}/{index}"), found);
            }
        }
        _ => {}
    }
}

/// How many bytes `value` is as JSON text.
fn written_bytes(value: &Json) -> usize {
    struct Count(usize);
    impl io::Write for Count {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, value).expect("a JSON value is written");
    count.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_found_at_the_listed_places_alone() {
        let long = "x".repeat(300);
        let params = json!({ "input": {
            "prompt": [{ "type": "text", "text": long, "other": long }, { "type": "image", "data": long }, { "type": "text", "text": "short" }],
            "options": { "pastedTexts": { "a/b~c": { "text": long } } }
        } });
        let mut found = Vec::new();
        for pointer in ["/input/prompt", "/input/prompt/*/text", "/input/prompt/*/data", "/input/options/pastedTexts/*/text", "/input/gone/*/text"] {
            long_strings(&params, &pointer.split('/').skip(1).collect::<Vec<_>>(), String::new(), &mut found);
        }
        let places: Vec<&str> = found.iter().map(|(_, place)| place.as_str()).collect();
        assert_eq!(places, ["/input/prompt/0/text", "/input/prompt/1/data", "/input/options/pastedTexts/a~1b~0c/text"]);
        assert!(places.iter().all(|place| params.pointer(place).is_some_and(|text| *text == long)));
    }

    #[test]
    fn a_length_is_that_of_the_text_that_is_sent() {
        let value = json!({ "a": "줄\n\"둘\"", "b": [1, null] });
        assert_eq!(written_bytes(&value), value.to_string().len());
    }
}
