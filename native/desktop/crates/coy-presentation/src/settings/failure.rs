use super::words;
use mixdog_app_server_client::ClientError;
/// Why a setting is not on the disk, as far as a person can do something about it. The core's own words for it are the system's.
pub const NOT_WRITTEN: [(&str, &str); 3] = [
    ("configNoAccess", words::COY_MAY_NOT_WRITE_TO_ITS_SETTINGS),
    ("configDiskFull", words::THE_DISK_IS_FULL_OR_YOUR_SHARE),
    ("configInUse", words::ANOTHER_PROGRAM_IS_USING_THE_SETTINGS_FILE),
];

pub fn not_written(error: &ClientError) -> Option<&'static str> {
    let ClientError::Rpc(body) = error else { return None };
    let code = body.data.as_ref()?.get("code")?.as_str()?;
    NOT_WRITTEN.iter().find(|(known, _)| *known == code).map(|(_, words)| *words)
}
