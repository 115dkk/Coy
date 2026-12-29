//! The scripts' side of the connection in tests/program.rs. Nothing else starts this example.
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpStream, UdpSocket};
use std::path::PathBuf;
use std::{env, fs, process};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let profile = PathBuf::from(env::args_os().next_back().ok_or("no profile")?);
    let install = env::current_exe()?.parent().ok_or("no installation")?.to_owned();
    let other = fs::read_to_string(install.join("other"))?;
    assert!(TcpStream::connect(other).is_err());
    assert!(UdpSocket::bind("127.0.0.1:0").is_err());
    assert!(fs::read(install.join("../outside")).is_err());
    assert!(process::Command::new("/bin/true").status().is_err());
    #[cfg(target_os = "linux")]
    {
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        // SAFETY: the call fills in one rlimit.
        assert_eq!(unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) }, 0);
        assert_eq!(limit.rlim_cur, limit.rlim_max);
    }
    fs::write(profile.join("pid"), process::id().to_string())?;
    let mut stream = TcpStream::connect(env::var("COY_GECKO_AT")?)?;
    writeln!(stream, "COY {}", env::var("COY_GECKO_KEY")?)?;
    writeln!(stream, "{}", json!({"type":"ready","gecko":"test"}))?;
    let mut path = PathBuf::new();
    for line in BufReader::new(stream.try_clone()?).lines() {
        let said: Value = serde_json::from_str(&line?)?;
        let page = &said["page"];
        let reply = match said["type"].as_str() {
            Some("connect") if install.join("no-proof").exists() => break,
            Some("connect") => json!({"type":"connected","id":said["id"],"ok":false}),
            Some("cookies") if said["last"] != true => continue,
            Some("cookies") => json!({"type":"done","id":said["id"],"count":said["cookies"].as_array().map(Vec::len)}),
            Some("forget") => json!({"type":"done","id":said["id"],"count":null}),
            Some("open") => {
                path = said["frames"].as_str().ok_or("no frames")?.into();
                continue;
            }
            Some("visible") if said["on"] == true => {
                fs::OpenOptions::new().write(true).open(&path)?.write_all(&[1, 2, 3, 255])?;
                json!({"type":"frame","page":page,"number":1,"width":1280,"height":900,"x":0,"y":0,"w":1280,"h":900})
            }
            Some("key") => json!({"type":"copied","page":page,"text":said["text"]}),
            Some("close") => {
                fs::write(profile.join("closed"), "yes")?;
                json!({"type":"closed","page":page})
            }
            Some("reload") => {
                writeln!(stream, "{}", json!({"type":"nonsense"}))?;
                writeln!(stream, "{}", json!({"type":"frame","page":page,"number":1,"width":1280,"height":900,"x":0,"y":0,"w":1,"h":1}))?;
                for id in 1..=65 {
                    writeln!(stream, "{}", json!({"type":"dialog","kind":"alert","id":id,"page":page,"message":"question"}))?;
                }
                continue;
            }
            Some("leave") if said["id"] == 65 => json!({"type":"copied","page":page,"text":"left"}),
            Some("stop") => json!({"type":"caret","page":2}),
            Some("end") => break,
            _ => continue,
        };
        writeln!(stream, "{reply}")?;
    }
    Ok(())
}
