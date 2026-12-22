//! Explicit cyber program selection on the ChatGPT route.

use serde_json::Value;

pub const STANDARD: &str = "standard";
pub const BLUE: &str = "daybreak_blue";
pub const RED: &str = "daybreak_red";

/// With no roster, only an explicit Daybreak choice goes to the server.
pub fn access_program(listed: Option<&[String]>, parameters: Option<&Value>) -> Option<&'static str> {
    let program = match parameters?.get("daybreak")?.as_str()?.trim().to_ascii_lowercase().as_str() {
        "off" => STANDARD,
        "on" => BLUE,
        "red" => RED,
        _ => return None,
    };
    match listed {
        Some(programs) => programs.iter().any(|p| p.trim().eq_ignore_ascii_case(program)).then_some(program),
        None => (program != STANDARD).then_some(program),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn selection_respects_even_an_empty_list() {
        for (listed, expected) in [
            (None, [None, Some(BLUE), Some(RED)]),
            (Some(vec![]), [None, None, None]),
            (Some(vec![STANDARD]), [Some(STANDARD), None, None]),
            (Some(vec![BLUE]), [None, Some(BLUE), None]),
            (Some(vec![RED]), [None, None, Some(RED)]),
            (Some(vec![STANDARD, BLUE, RED]), [Some(STANDARD), Some(BLUE), Some(RED)]),
        ] {
            let listed = listed.map(|v| v.into_iter().map(str::to_owned).collect::<Vec<_>>());
            let select = |value| access_program(listed.as_deref(), Some(&json!({"daybreak": value})));
            assert_eq!([select(" Off"), select("ON "), select(" rEd ")], expected, "{listed:?}");
            assert_eq!(select("other"), None);
            assert_eq!(access_program(listed.as_deref(), None), None);
            assert_eq!(access_program(listed.as_deref(), Some(&json!({"daybreak": true}))), None);
        }
    }
}
