//! Both starters become the program on Unix.
#[cfg(unix)]
pub fn exec(program: &std::path::Path, arguments: impl IntoIterator<Item = std::ffi::OsString>) -> std::io::Result<()> {
    use std::io;
    use std::io::Read as _;
    use std::os::unix::process::CommandExt as _;
    use std::process::Command;
    // A shell could report success for a file left full of zeros after a power cut.
    let mut begins = [0; 4];
    std::fs::File::open(program)?.read_exact(&mut begins)?;
    if cfg!(target_os = "linux") && begins != *b"\x7fELF" {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "the file is damaged"));
    }
    Err(Command::new(program).args(arguments).exec())
}
