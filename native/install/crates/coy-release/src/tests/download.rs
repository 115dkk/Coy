use super::*;
use crate::Progress;
use std::sync::Mutex;
use std::time::Instant;

/// What a test needs for one release, with a server that answers for it. How it answers when the archive is asked for says
/// `change`, which hears how often that was so before.
struct Way {
    trial: Trial,
    sigstore: Sigstore,
    released: Released,
    server: Server,
}

impl Way {
    fn with(change: impl Fn(usize, Reply) -> Reply + Send + Sync + 'static) -> Self {
        Self::of(move |time, question, released| change(time, released.answer(question)))
    }

    fn of(change: impl Fn(usize, &Question, &Released) -> Reply + Send + Sync + 'static) -> Self {
        let sigstore = Sigstore::new();
        let released = Released::new(&sigstore, "0.2.0");
        let times = AtomicU32::new(0);
        let server = Server::with({
            let released = released.clone();
            move |question| {
                if !released.is_archive(question) {
                    return released.answer(question);
                }
                change(times.fetch_add(1, Ordering::Relaxed) as usize, question, &released)
            }
        });
        Self { trial: Trial::with(&["0.1.0"]), sigstore, released, server }
    }

    fn work(&self) -> Work {
        work(&self.trial.0, &self.server.here, &self.sigstore)
    }

    fn take(&self) -> Result<(), Error> {
        take(&self.work(), &self.released.release)
    }

    /// The parts of the archive that were asked for, by where they begin.
    fn begins(&self) -> Vec<usize> {
        self.server.asked().iter().filter(|question| self.released.is_archive(question)).map(Question::from).collect()
    }

    fn part(&self) -> Option<u64> {
        let part = self.trial.0.downloads().join(format!("{}.part", self.released.release.archive.name));
        std::fs::metadata(part).ok().map(|part| part.len())
    }

    #[track_caller]
    fn assert_untouched(&self) {
        assert_eq!(self.trial.current(), Some(v("0.1.0")));
        assert_eq!(self.trial.versions(), ["0.1.0"]);
    }
}

#[test]
fn a_release_is_downloaded_checked_and_there_from_the_next_start_on() {
    let way = Way::with(|_, right| right);
    let seen = Mutex::new(Vec::new());
    way.work().take(&way.released.release, &Stop::new(), &mut |progress| seen.lock().unwrap().push(progress)).unwrap();
    assert_taken(&way.trial, "0.2.0");
    assert_eq!(way.trial.versions(), ["0.1.0", "0.2.0"]);
    let state = way.trial.0.state().unwrap();
    assert_eq!((state.previous(), state.arrived()), (Some(v("0.1.0")), None));

    let archive = &way.released.release.archive.name;
    let proof = &way.released.release.proof.name;
    let from_github = |file: &str| format!("github.com/115dkk/Coy/releases/download/v0.2.0/{file}");
    let from_the_store = |file: &str| format!("objects.githubusercontent.com/files/{file}?key=secret");
    assert_eq!(way.server.paths(), [from_github(proof), from_the_store(proof), from_github(archive), from_the_store(archive)]);

    let (seen, size) = (seen.into_inner().unwrap(), way.released.release.archive.size);
    assert!(seen.contains(&Progress::Downloading { done: size, of: size }), "{seen:?}");
    assert!(seen.contains(&Progress::Checking { done: size, of: size }), "{seen:?}");
    let Some(&Progress::Unpacking { done, of }) = seen.last() else { panic!("{seen:?}") };
    assert!(done == of && of > 700_000, "{done} of {of}");

    // Once more is nothing to do.
    way.take().unwrap();
    assert_eq!(way.server.paths(), [""; 0]);
}

#[test]
fn it_goes_on_where_the_connection_broke_off() {
    let way = Way::with(|time, right| Reply { cut: (time < 4).then_some(150_000), ..right });
    way.take().unwrap();
    assert_taken(&way.trial, "0.2.0");
    assert_eq!(way.begins(), [0, 150_000, 300_000, 450_000, 600_000]);
}

#[test]
fn it_goes_on_at_the_next_start_of_the_program() {
    let way = Way::with(|time, right| if time == 1 { status(503) } else { Reply { cut: (time < 3).then_some(150_000), ..right } });
    assert_eq!(way.take(), Err(Error::Unreachable));
    assert_eq!(way.part(), Some(150_000));
    way.assert_untouched();
    way.take().unwrap();
    assert_taken(&way.trial, "0.2.0");
    assert_eq!(way.begins(), [0, 150_000, 150_000, 300_000]);
}

#[test]
fn a_server_that_cannot_go_on_begins_anew() {
    let whole: fn(&Question, &Released) -> Reply = |_, released| ok(released.archive.clone());
    let no_such_part: fn(&Question, &Released) -> Reply = |question, released| match question.from() {
        0 => released.answer(question),
        _ => status(416),
    };
    let another_part: fn(&Question, &Released) -> Reply = |question, released| match question.from() {
        0 => released.answer(question),
        _ => {
            let length = released.archive.len();
            Reply { status: 206, headers: vec![("content-range", format!("bytes 0-{}/{length}", length - 1))], ..ok(released.archive.clone()) }
        }
    };
    for (answer, begins) in [(whole, &[0, 200_000][..]), (no_such_part, &[0, 200_000, 0]), (another_part, &[0, 200_000, 0])] {
        let way = Way::of(move |time, question, released| Reply { cut: (time == 0).then_some(200_000), ..answer(question, released) });
        way.take().unwrap();
        assert_taken(&way.trial, "0.2.0");
        assert_eq!(way.begins(), begins);
    }
}

/// A proxy that knows no parts and lets nothing through that takes longer than a while. It would bring the same beginning for ever.
#[test]
fn it_does_not_begin_anew_for_ever() {
    let whole: fn(&Question, &Released) -> Reply = |_, released| ok(released.archive.clone());
    let no_such_part: fn(&Question, &Released) -> Reply = |question, released| match question.from() {
        0 => released.answer(question),
        _ => status(416),
    };
    for (answer, begins) in [(whole, &[0, 200_000, 200_000][..]), (no_such_part, &[0, 200_000, 0, 200_000])] {
        // It would not end here by itself either.
        let way = Way::of(move |time, question, released| if time < 20 { Reply { cut: Some(200_000), ..answer(question, released) } } else { status(500) });
        assert_eq!(way.take(), Err(Error::Unreachable));
        assert_eq!(way.begins(), begins);
        way.assert_untouched();
    }
}

/// Whoever answers for GitHub can say any number.
#[test]
fn a_size_that_cannot_be_is_not_even_asked_for() {
    let way = Way::with(|_, right| right);
    for size in [u64::MAX, u64::MAX / 4, (8 << 30) + 1] {
        let mut release = way.released.release.clone();
        release.archive.size = size;
        assert_eq!(take(&way.work(), &release), Err(Error::Unfit), "{size}");
        assert_eq!(way.server.paths(), [""; 0]);
    }
    way.assert_untouched();
}

#[test]
fn what_is_not_the_archive_is_thrown_away() {
    let longer = |body: &[u8]| [body, &[0; 10]].concat();
    type Change = Box<dyn Fn(Reply) -> Reply + Send + Sync>;
    let changes: [(&str, Change); 5] = [
        (
            "one bit is another",
            Box::new(|mut right| {
                right.body[5000] ^= 1;
                right
            }),
        ),
        ("it is another file", Box::new(|right| Reply { body: vec![0; right.body.len()], ..right })),
        ("it is longer and says so", Box::new(move |right| Reply { body: longer(&right.body), ..right })),
        ("it is longer and does not say so", Box::new(move |right| Reply { body: longer(&right.body), endless: true, ..right })),
        (
            "it is shorter and says so",
            Box::new(|mut right| {
                right.body.truncate(1000);
                right
            }),
        ),
    ];
    for (what, change) in changes {
        let way = Way::with(move |time, right| if time == 0 { change(right) } else { right });
        assert_eq!(way.take(), Err(Error::Damaged), "{what}");
        assert_eq!(way.part(), None, "{what}");
        way.assert_untouched();
        way.take().unwrap();
        assert_taken(&way.trial, "0.2.0");
        assert_eq!(way.begins(), [0, 0], "{what}");
    }
}

/// The version was made and published a second time, while the download of the first one had only begun. Both proofs are true.
#[test]
fn a_proof_of_other_bytes_is_not_kept() {
    let way = Way::with(|_, right| right);
    let first = way.sigstore.prove(&Run::that_made(&way.released.release.archive.name, b"the first one"));
    std::fs::create_dir_all(way.trial.0.downloads()).unwrap();
    std::fs::write(way.trial.0.downloads().join(&way.released.release.proof.name), first).unwrap();
    assert_eq!(way.take(), Err(Error::Damaged));
    way.assert_untouched();
    way.take().unwrap();
    assert_taken(&way.trial, "0.2.0");
}

/// A file is on GitHub under the right name, with a true proof of something else, or with none.
#[test]
fn nothing_is_downloaded_without_a_proof() {
    let sigstore = Sigstore::new();
    let good = Released::new(&sigstore, "0.2.0");
    let older = Released::new(&sigstore, "0.1.5");
    for (what, proof) in [
        ("none", b"Not Found".to_vec()),
        ("somebody else's", Sigstore::new().prove(&Run::that_made(&good.release.archive.name, &good.archive))),
        ("the older version's, with the older archive", older.proof.clone()),
    ] {
        let mut released = Released { proof, archive: older.archive.clone(), ..good.clone() };
        released.release.proof.size = released.proof.len() as u64;
        let server = Server::with({
            let released = released.clone();
            move |question| released.answer(question)
        });
        let trial = Trial::with(&["0.1.0"]);
        assert_eq!(take(&work(&trial.0, &server.here, &sigstore), &released.release), Err(Error::Unproven), "{what}");
        assert!(server.asked().iter().all(|question| question.path.contains("sigstore.json")), "{what}");
        assert_eq!((trial.current(), trial.versions(), trial.downloads()), (Some(v("0.1.0")), vec!["0.1.0".into()], vec![]), "{what}");
    }
}

#[test]
fn a_proof_that_is_longer_than_the_release_says_is_given_up() {
    let way = Way::with(|_, right| right);
    let mut release = way.released.release.clone();
    release.proof.size -= 1;
    assert_eq!(take(&way.work(), &release), Err(Error::Unreachable));
    way.assert_untouched();
}

/// Silence, and a server that sends a byte now and then so that nobody notices.
#[test]
fn a_server_that_keeps_it_waiting_is_left() {
    let pause = Duration::from_millis(30);
    // A connection that brought much and then nothing is followed by another one at once, so there silence has to come twice.
    for (silence, span, pause, times) in [(pause * 10, pause * 1000, pause * 1000, 2), (pause * 100, pause * 20, pause, 1)] {
        let way = Way::with(move |time, right| Reply { slow: (time < times).then_some((if time == 0 { 100_000 } else { 0 }, pause)), ..right });
        let mut work = way.work();
        (work.wire.silence, work.wire.span) = (silence, span);
        let begun = Instant::now();
        assert_eq!(take(&work, &way.released.release), Err(Error::Unreachable));
        assert!(begun.elapsed() < Duration::from_secs(10), "{:?}", begun.elapsed());
        assert!(way.part().is_some_and(|part| (100_000..101_000).contains(&part)), "{:?}", way.part());
        way.assert_untouched();
        drop(work);
        way.take().unwrap();
        assert_taken(&way.trial, "0.2.0");
    }
}

#[test]
fn it_stops_when_it_is_asked_to() {
    let way = Way::with(|time, right| Reply { slow: (time == 0).then_some((100_000, Duration::from_secs(3600))), ..right });
    let stop = Stop::new();
    let mut work = way.work();
    if cfg!(windows) {
        // This server stays silent, and Windows does not wake who waits for it.
        work.wire.silence = Duration::from_secs(2);
    }
    let begun = Instant::now();
    let taken = std::thread::scope(|threads| {
        threads.spawn(|| {
            while way.part() != Some(100_000) && begun.elapsed() < Duration::from_secs(10) {
                std::thread::sleep(Duration::from_millis(5));
            }
            stop.stop();
        });
        work.take(&way.released.release, &stop, &mut |_| ())
    });
    assert_eq!(taken, Err(Error::Stopped));
    assert!(begun.elapsed() < Duration::from_secs(10), "it waited for the server: {:?}", begun.elapsed());
    assert_eq!(work.take(&way.released.release, &stop, &mut |_| ()), Err(Error::Stopped), "it stays asked");
    way.assert_untouched();
    drop(work);
    way.take().unwrap();
    assert_taken(&way.trial, "0.2.0");
    assert_eq!(way.begins(), [0, 100_000]);

    // While it checks and unpacks, too.
    for kind in [|progress| matches!(progress, Progress::Checking { .. }), |progress| matches!(progress, Progress::Unpacking { .. })] {
        let way = Way::with(|_, right| right);
        let stop = Stop::new();
        let taken = way.work().take(&way.released.release, &stop, &mut |progress| {
            if kind(progress) {
                stop.stop()
            }
        });
        assert_eq!(taken, Err(Error::Stopped));
        way.assert_untouched();
        way.take().unwrap();
        assert_taken(&way.trial, "0.2.0");
        assert_eq!(way.begins(), [0], "what was downloaded is still there");
    }
}

#[test]
fn it_leaves_room_on_the_disk() {
    let way = Way::with(|_, right| right);
    let mut work = way.work();
    work.room = Room { kept: 1 << 60, ..Room::default() };
    let Err(Error::NoRoom { folder, missing }) = take(&work, &way.released.release) else { panic!("there cannot be so much room") };
    assert_eq!(folder, way.trial.0.downloads());
    assert!(missing > 1 << 59, "{missing}");
    assert!(way.begins().is_empty(), "it says so before it downloads");
    way.assert_untouched();

    // An archive becomes a version of up to four times its size.
    const FREE: u64 = 100_000_000;
    let needed = 5 * way.released.release.archive.size;
    work.room = Room { kept: FREE - needed + 5, free: |_| Ok(FREE), ..ENOUGH };
    assert_eq!(take(&work, &way.released.release), Err(Error::NoRoom { folder, missing: 5 }));
    work.room.kept -= 5;
    take(&work, &way.released.release).unwrap();
}

/// Somebody else fills the disk up meanwhile.
#[test]
fn it_ends_when_the_room_goes() {
    /// So many times there is room, and then there is none.
    static LOOKS: AtomicU32 = AtomicU32::new(0);
    let free = |_: &std::path::Path| Ok(LOOKS.try_update(Ordering::Relaxed, Ordering::Relaxed, |looks| looks.checked_sub(1)).map_or(1, |_| 1 << 60));
    // It looks once before the download and seven times in it, and then in the same way when it unpacks.
    for looks in [3, 10] {
        let way = Way::with(|_, right| right);
        let mut work = way.work();
        LOOKS.store(looks, Ordering::Relaxed);
        work.room = Room { kept: 1000, free, ..ENOUGH };
        let taken = take(&work, &way.released.release);
        assert!(matches!(taken, Err(Error::NoRoom { .. })), "{taken:?}");
        way.assert_untouched();
        // What came down stays, for when there is room again.
        assert!(way.part().is_some_and(|part| part > 100_000 && (part < way.released.release.archive.size) == (looks == 3)));
        work.room = ENOUGH;
        take(&work, &way.released.release).unwrap();
        assert_taken(&way.trial, "0.2.0");
    }
}

/// Nothing is left of an older download that nobody will finish.
#[test]
fn only_the_newest_download_is_kept() {
    let way = Way::with(|_, _| status(500));
    std::fs::create_dir_all(way.trial.0.downloads()).unwrap();
    for older in [format!("{}.part", HERE.archive(&v("0.1.5-pre.1"))), "coy-0.1.5.sigstore.json".into(), "coy-0.1.5.sigstore.json.new".into()] {
        std::fs::write(way.trial.0.downloads().join(older), b"old").unwrap();
    }
    assert_eq!(way.take(), Err(Error::Unreachable));
    let of_this_one = &way.released.release;
    assert_eq!(way.trial.downloads(), [format!("{}.part", of_this_one.archive.name), of_this_one.proof.name.clone()]);
}

/// The person had Coy put into a folder that has a `downloads` already. In the one of a person on Windows that is where the browser puts things.
#[test]
fn what_coy_did_not_download_stays() {
    let way = Way::with(|_, right| right);
    let theirs = ["coy-.part", "coy-0.1.5-notes.txt", "holiday.part", "photos", "taxes.pdf", "x.sigstore.json"];
    std::fs::create_dir_all(way.trial.0.downloads().join("photos").join("2026")).unwrap();
    for file in theirs.iter().filter(|name| **name != "photos") {
        std::fs::write(way.trial.0.downloads().join(file), b"mine").unwrap();
    }
    way.take().unwrap();
    assert_eq!(way.trial.current(), Some(v("0.2.0")));
    assert_eq!(way.trial.downloads(), theirs);
    assert!(way.trial.0.downloads().join("photos").join("2026").is_dir());
}

/// A virus scanner takes the program out of a version. Once that can be put right, and then it would go on for ever, with 200 MB each time.
#[test]
fn a_version_that_is_taken_away_each_time_is_fetched_twice() {
    let way = Way::with(|_, right| right);
    let release = std::slice::from_ref(&way.released.release);
    let mut fetched = 0;
    // What the version before finds, which the starter starts then.
    while releases::next(release, &v("0.1.0-pre.1"), &way.trial.0.state().unwrap().failed()).is_some() {
        way.take().unwrap();
        fetched += 1;
        assert!(way.trial.0.has(&v("0.2.0")) && fetched < 10, "there is no end to it");
        std::fs::remove_file(way.trial.0.program(&v("0.2.0"))).unwrap();
    }
    assert_eq!((fetched, way.begins().len()), (2, 2));
}

#[test]
fn an_older_release_is_not_taken() {
    let way = Way::with(|_, right| right);
    let trial = Trial::with(&["0.1.0", "0.3.0"]);
    take(&work(&trial.0, &way.server.here, &way.sigstore), &way.released.release).unwrap();
    assert_eq!((trial.current(), way.server.paths()), (Some(v("0.3.0")), vec![]), "another window was faster");
}
