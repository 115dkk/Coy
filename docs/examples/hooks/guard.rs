//! A hook for PreToolUse: refuses to write to a .env file. Needs the crate serde_json.
use std::process::ExitCode;

fn main() -> ExitCode {
    let call: serde_json::Value = match serde_json::from_reader(std::io::stdin().lock()) {
        Ok(call) => call,
        Err(error) => {
            eprintln!("the guard cannot read its input: {error}");
            return ExitCode::from(1);
        }
    };
    let path = call["tool_input"]["file_path"].as_str().unwrap_or_default();
    if path.rsplit(['/', '\\']).next() == Some(".env") {
        eprintln!("Secrets stand in .env. Ask the person to change it.");
        return ExitCode::from(2);
    }
    ExitCode::SUCCESS
}
