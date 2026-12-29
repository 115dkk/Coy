//! The real program and fence, with a stand-in or, when COY_GECKO_DIR is set, Gecko itself.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, reason = "a test stops with a panic")]

#[path = "../../coy-engine-host/tests/support/mod.rs"]
mod support;

use coy_frame_channel::{FrameReader, InputEvent};
use coy_page_link::{Folders, PageClient, Shows, ToDesktop, ToEngine};
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{fs, thread};

struct Program(Child, PathBuf);
impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = fs::remove_dir_all(&self.1);
    }
}

#[test]
fn gecko_draws_korean_with_either_the_programs_fonts_or_the_persons() {
    if std::env::var_os("COY_GECKO_DIR").is_none() {
        return;
    }
    assert!(!different("none", None), "DejaVu alone has no Hangul");
    assert!(different("installed", Some("fonts")));
    assert!(different("personal", Some("A&B/.local/share/fonts")));
}

fn different(name: &str, font_dir: Option<&str>) -> bool {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><canvas width="80" height="80"></canvas><script>
        const canvas = document.querySelector('canvas'), ctx = canvas.getContext('2d');
        function draw(letter) {
            ctx.clearRect(0, 0, 80, 80);
            ctx.fillText(letter, 4, 56);
            return canvas.toDataURL();
        }
        // At larger sizes Gecko puts a different hexadecimal number in each missing glyph.
        // Gecko may finish reading character maps after the first draw.
        const until = performance.now() + 1500;
        function compare() {
            ctx.font = '10px sans-serif';
            if (draw('가') !== draw('힣')) fetch('/different');
            else if (performance.now() >= until) fetch('/same');
            else setTimeout(compare, 50);
        }
        compare();
    </script>"#;
    let data = support::data(name);
    let home = data.join("A&B");
    fs::create_dir(&data).unwrap();
    fs::create_dir(&home).unwrap();
    let program = data.join("coy-gecko");
    fs::copy(env!("CARGO_BIN_EXE_coy-gecko"), &program).unwrap();
    if let Some(dir) = font_dir {
        let folder = data.join(dir);
        fs::create_dir_all(&folder).unwrap();
        let font = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../desktop/assets/fonts/Pretendard-Medium.otf");
        fs::copy(font, folder.join("test.otf")).unwrap();
    }
    let base = data.join("dejavu.conf");
    fs::write(&base, "<fontconfig><dir>/usr/share/fonts/truetype/dejavu</dir></fontconfig>").unwrap();
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let folders = Folders::of(&data, Shows::Here);
    let child = Command::new(program)
        .args(["--guest", "here", "letters"])
        .arg(format!("http://{}/", server.local_addr().unwrap()))
        .arg(folders.profile())
        .env("HOME", home)
        .env("FONTCONFIG_FILE", base)
        .env_remove("XDG_DATA_HOME")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_DIRS")
        .spawn()
        .unwrap();
    let mut program = Program(child, data);
    let deadline = Instant::now() + Duration::from_secs(35);
    let result = loop {
        assert!(program.0.try_wait().unwrap().is_none() && Instant::now() < deadline, "no canvas result for {name}");
        let Ok((mut stream, _)) = server.accept() else {
            thread::sleep(Duration::from_millis(10));
            continue;
        };
        stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut lines = BufReader::new(&stream).lines();
        let Some(Ok(line)) = lines.next() else { continue };
        let path = line.split_whitespace().nth(1).unwrap();
        for header in lines {
            if header.unwrap().is_empty() {
                break;
            }
        }
        let body = if path == "/" { PAGE } else { "" };
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        if matches!(path, "/same" | "/different") {
            break path == "/different";
        }
    };
    let mut reader = FrameReader::open(&folders.frames(), "letters").unwrap();
    reader.send_input(&InputEvent::Ping { sent_at_micros: coy_engine_host::self_test::metrics::CLOSE }).unwrap();
    while program.0.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "Gecko did not close");
        thread::sleep(Duration::from_millis(10));
    }
    assert!(program.0.wait().unwrap().success());
    result
}

#[test]
fn a_page_paints_takes_keys_and_closes_despite_bad_messages_and_too_many_questions() {
    exercise("close");
}

#[test]
fn losing_gecko_tells_the_page_and_ends_the_program() {
    exercise("kill");
}

#[test]
fn a_page_number_used_only_for_a_connection_proof_ends_the_program() {
    exercise("unknown");
}

fn exercise(action: &str) {
    let (mut program, listener, _other) = start(action);
    let folders = Folders::of(&program.1, Shows::Web);
    let deadline = Instant::now() + Duration::from_secs(35);
    let wait = || {
        assert!(Instant::now() < deadline, "the program did not answer");
        thread::sleep(Duration::from_millis(10));
    };
    let mut core = thread::scope(|scope| {
        let task = scope.spawn(|| support::accept(&listener));
        while !task.is_finished() {
            if program.0.try_wait().unwrap().is_some() || Instant::now() >= deadline {
                let _ = std::net::TcpStream::connect(listener.local_addr().unwrap());
                panic!("the program ended or did not claim");
            }
            wait();
        }
        task.join().unwrap()
    });
    core.socket.get_ref().set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    core.take_on(Shows::Web);
    // Before any page is open. The stand-in counts the cookies of the last message alone, and says that it could not forget.
    let cookies = |count| vec![json!({"url":"https://a.test/","name":"n","value":"secret","path":"/","expires":1,"secure":true,"httpOnly":true}); count];
    for (given, last) in [(1, 1), (50, 50), (51, 1)] {
        assert_eq!(core.ask("host/browser/signIns/put", json!({"cookies":cookies(given)}))["result"], json!({"put":last}));
    }
    let refused = core.ask("host/browser/signIns/forget", json!({"site":"a.test"}));
    assert_eq!(refused["error"]["code"], -32000, "{refused}");
    {
        let answer = core.attach(json!({"url":"https://www.example.com/","engine":"web"}));
        assert_eq!(core.next_count(), 1);
        let (client, incoming) = PageClient::connect(answer["address"].as_str().unwrap(), answer["token"].as_str().unwrap());
        let said = support::follow(incoming);
        let next = || said.recv_timeout(deadline.saturating_duration_since(Instant::now())).unwrap();
        let ToDesktop::Ready { frames, .. } = next() else { panic!("not ready") };
        let mut channel = FrameReader::open(&folders.frames(), &frames).unwrap();
        channel.send_input(&InputEvent::Resize { width: 1280, height: 900, scale_milli: 1000 }).unwrap();
        client.input_waits(1).unwrap();
        loop {
            if let Some(frame) = channel.latest() {
                assert_eq!(&frame.bgra[..4], &[1, 2, 3, 255]);
                break;
            }
            wait();
        }
        channel.send_input(&InputEvent::KeyDown { key: "a".into(), text: Some("a".into()), modifiers: 0 }).unwrap();
        client.input_waits(1).unwrap();
        while !matches!(next(), ToDesktop::Copied { text } if text == "a") {}
        if action == "close" {
            client.send(&ToEngine::Reload).unwrap();
            let mut questions = 0;
            loop {
                match next() {
                    ToDesktop::Dialog(_) => questions += 1,
                    ToDesktop::Copied { text } if text == "left" => break,
                    ToDesktop::Failed { why, .. } => panic!("{why}"),
                    _ => {}
                }
            }
            assert_eq!(questions, 64);
            client.send(&ToEngine::Close).unwrap();
            assert_eq!(core.next_count(), 0);
            drop(core);
        } else {
            if action == "kill" {
                let id: i32 = fs::read_to_string(folders.profile().join("pid")).unwrap().parse().unwrap();
                assert!(id > 1);
                // SAFETY: this is the positive process number written by our stand-in.
                assert_eq!(unsafe { libc::kill(id, libc::SIGKILL) }, 0);
            } else {
                client.send(&ToEngine::Stop).unwrap();
            }
            while !matches!(next(), ToDesktop::Failed { .. }) {}
        }
    }
    while program.0.try_wait().unwrap().is_none() {
        wait();
    }
    assert_eq!(program.0.wait().unwrap().success(), action == "close");
    assert_eq!(folders.profile().join("closed").exists(), action == "close");
}

#[test]
fn a_child_that_does_not_answer_the_proof_never_claims() {
    let (mut program, listener, _other) = start("no-proof");
    listener.set_nonblocking(true).unwrap();
    let deadline = Instant::now() + Duration::from_secs(12);
    while program.0.try_wait().unwrap().is_none() {
        assert!(listener.accept().is_err(), "joined the core without proving the rule");
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!program.0.wait().unwrap().success());
}

fn start(test: &str) -> (Program, std::net::TcpListener, std::net::TcpListener) {
    let data = support::data(test);
    let install = data.join("install");
    fs::create_dir_all(&install).unwrap();
    let binary = std::env::current_exe().unwrap();
    let stand_in = binary.ancestors().map(|p| p.join("examples/gecko-stand-in")).find(|p| p.is_file()).unwrap();
    fs::copy(stand_in, install.join("firefox-bin")).unwrap();
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    fs::write(install.join("other"), other.local_addr().unwrap().to_string()).unwrap();
    fs::write(data.join("outside"), "private").unwrap();
    if test == "no-proof" {
        fs::write(install.join("no-proof"), "").unwrap();
    }
    let (listener, line) = support::listen_for(&data, Shows::Web);
    let mut start: Value = serde_json::from_str(&line).unwrap();
    start["gecko"] = json!(install);
    use std::os::unix::process::CommandExt;
    let mut command = Command::new(env!("CARGO_BIN_EXE_coy-gecko"));
    // SAFETY: only async-signal-safe system calls in the child before exec. The test runner's limit stays as it was.
    unsafe {
        command.pre_exec(|| {
            let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
            if libc::getrlimit(libc::RLIMIT_NOFILE, &raw mut limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            limit.rlim_cur = limit.rlim_max.min(64);
            if libc::setrlimit(libc::RLIMIT_NOFILE, &raw const limit) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let child = command.arg("--serve").stdin(Stdio::piped()).spawn().unwrap();
    let mut program = Program(child, data);
    writeln!(program.0.stdin.take().unwrap(), "{start}").unwrap();
    (program, listener, other)
}
