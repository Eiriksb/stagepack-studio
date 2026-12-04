use slides_engine::*;

#[test]
fn reads_a_file_inside_the_talk() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    std::fs::write(dir.path().join("assets/a.txt"), b"hi").unwrap();
    assert_eq!(FolderFiles::new(dir.path().into()).read("assets/a.txt"), Some(b"hi".to_vec()));
}

#[test]
fn reading_outside_the_talk_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("secret.txt"), b"no").unwrap();
    let talk = dir.path().join("talk");
    std::fs::create_dir(&talk).unwrap();
    let files = FolderFiles::new(talk.clone());
    assert_eq!(files.read("../secret.txt"), None);
    assert_eq!(files.read("\\\\server\\share\\x"), None);
    assert_eq!(files.read("C:\\x"), None);
    assert_eq!(files.read("a\\b"), None);
    assert_eq!(files.read(dir.path().join("secret.txt").to_str().unwrap()), None);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), talk.join("link.txt")).unwrap();
        assert_eq!(files.read("link.txt"), None);
    }
}

#[test]
fn a_stamp_is_a_files_length_and_modified_time() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.txt"), b"hi").unwrap();
    let modified = std::fs::metadata(dir.path().join("a.txt")).unwrap().modified().unwrap();
    assert_eq!(FolderFiles::new(dir.path().into()).stamp("a.txt"), Some((2, modified)));
}

#[test]
fn a_stamp_cannot_reach_outside_the_talk() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("secret.txt"), b"no").unwrap();
    let talk = dir.path().join("talk");
    std::fs::create_dir(&talk).unwrap();
    let files = FolderFiles::new(talk.clone());
    assert_eq!(files.stamp("../secret.txt"), None);
    assert_eq!(files.stamp(dir.path().join("secret.txt").to_str().unwrap()), None);
    assert_eq!(files.stamp("missing.txt"), None);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("secret.txt"), talk.join("link.txt")).unwrap();
        assert_eq!(files.stamp("link.txt"), None);
    }
}

#[test]
fn a_file_over_the_limit_reads_as_absent() {
    let dir = tempfile::tempdir().unwrap();
    let huge = std::fs::File::create(dir.path().join("huge.ttf")).unwrap();
    // Sparse, so the test costs no disk.
    huge.set_len(MAX_FILE_BYTES + 1).unwrap();
    assert_eq!(FolderFiles::new(dir.path().into()).read("huge.ttf"), None);
}

#[cfg(unix)]
#[test]
fn a_named_pipe_reads_as_absent_without_waiting_for_a_writer() {
    let dir = tempfile::tempdir().unwrap();
    let made = std::process::Command::new("mkfifo").arg(dir.path().join("pipe.png")).status().unwrap();
    assert!(made.success());
    let files = FolderFiles::new(dir.path().into());
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(files.read("pipe.png")));
    let read = finished.recv_timeout(std::time::Duration::from_secs(5)).expect("the read came back");
    assert_eq!(read, None);
}

#[test]
fn a_talks_text_is_read_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slides.md");
    std::fs::write(&path, "# Hei på deg\n").unwrap();
    assert_eq!(read_talk_text(&path).unwrap(), "# Hei på deg\n");
}

#[test]
fn a_talks_text_over_the_limit_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slides.md");
    // Sparse, so the test costs no disk.
    std::fs::File::create(&path).unwrap().set_len(MAX_FILE_BYTES + 1).unwrap();
    assert!(read_talk_text(&path).unwrap_err().to_string().contains("limit"));
}

#[test]
fn a_talks_text_that_is_not_utf8_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slides.md");
    std::fs::write(&path, [0xFF, 0xFE, 0x00]).unwrap();
    assert!(read_talk_text(&path).is_err());
}

#[cfg(unix)]
#[test]
fn a_named_pipe_is_refused_as_a_talks_text_without_waiting_for_a_writer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slides.md");
    let made = std::process::Command::new("mkfifo").arg(&path).status().unwrap();
    assert!(made.success());
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(read_talk_text(&path).is_err()));
    let refused = finished.recv_timeout(std::time::Duration::from_secs(5)).expect("the read waited for a writer");
    assert!(refused);
}

#[test]
fn a_folder_reads_as_absent() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    assert_eq!(FolderFiles::new(dir.path().into()).read("assets"), None);
}

#[test]
fn a_pack_takes_entries_as_big_as_a_folder_reads() {
    assert_eq!(PackLimits::default().entry_bytes, MAX_FILE_BYTES);
}

fn with_added(root: &std::path::Path) -> (WithAdded, std::sync::Arc<AddedSet>) {
    let under: std::sync::Arc<dyn TalkFiles + Send + Sync> = std::sync::Arc::new(FolderFiles::new(root.into()));
    let added = std::sync::Arc::new(AddedSet::new());
    (WithAdded::new(under, added.clone()), added)
}

#[test]
fn an_added_file_is_read_with_the_talks_own() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    std::fs::write(dir.path().join("assets/a.txt"), b"on disk").unwrap();
    let (files, added) = with_added(dir.path());
    assert_eq!(files.read("assets/c.txt"), None);
    assert_eq!(files.stamp("assets/c.txt"), None);

    let before = added.stamp();
    assert!(added.add("assets/c.txt", b"added".to_vec().into()));
    assert_ne!(added.stamp(), before);

    assert_eq!(files.read("assets/c.txt"), Some(b"added".to_vec()));
    assert_eq!(files.read("./assets/c.txt"), Some(b"added".to_vec()));
    assert_eq!(files.len("assets/c.txt"), Some(5));
    assert!(files.stamp("assets/c.txt").is_some());
    assert_eq!(files.read("assets/a.txt"), Some(b"on disk".to_vec()));
    assert_eq!(files.names_in("assets"), ["assets/a.txt", "assets/c.txt"]);
    assert_eq!(added.names_in("assets"), ["assets/c.txt"]);
    assert_eq!(added.get("assets/c.txt").as_deref(), Some(&b"added"[..]));
    // What can be added to changes.
    assert!(!files.never_changes());
}

#[test]
fn an_added_file_is_never_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let (files, added) = with_added(dir.path());
    assert!(added.add("assets/c.txt", b"first".to_vec().into()));
    let stamp = added.stamp();
    let file_stamp = files.stamp("assets/c.txt");
    assert!(!added.add("assets/c.txt", b"second".to_vec().into()));
    assert_eq!(added.stamp(), stamp);
    assert_eq!(files.read("assets/c.txt"), Some(b"first".to_vec()));
    assert_eq!(files.stamp("assets/c.txt"), file_stamp);
}

#[test]
fn a_released_file_is_read_from_the_talks_own() {
    let dir = tempfile::tempdir().unwrap();
    let (files, added) = with_added(dir.path());
    assert!(added.add("assets/c.txt", b"added".to_vec().into()));
    // A save writes it, and another program changes it after.
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    std::fs::write(dir.path().join("assets/c.txt"), b"changed on disk").unwrap();
    assert_eq!(files.read("assets/c.txt"), Some(b"added".to_vec()), "held, it's read from memory");
    let stamp = added.stamp();
    assert!(added.release(&["./assets/c.txt".to_string(), "assets/none.txt".to_string()]));
    assert_ne!(added.stamp(), stamp, "what reads it knows to read it again");
    assert_eq!(files.read("assets/c.txt"), Some(b"changed on disk".to_vec()));
    assert_eq!(files.len("assets/c.txt"), Some(15));
    assert_eq!(added.get("assets/c.txt"), None);
    assert!(added.names_in("assets").is_empty());
    let stamp = added.stamp();
    assert!(!added.release(&["assets/c.txt".to_string()]), "nothing more to let go of");
    assert_eq!(added.stamp(), stamp);
    // Its name can be given again.
    assert!(added.add("assets/c.txt", b"again".to_vec().into()));
}

#[test]
fn a_packs_files_keep_one_stamp_under_what_is_added() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("talk");
    std::fs::create_dir_all(talk.join("assets")).unwrap();
    std::fs::write(talk.join("slides.md"), "# One\n").unwrap();
    std::fs::write(talk.join("assets/a.png"), b"a").unwrap();
    let out = dir.path().join("talk.sptx");
    pack_folder(&talk, &out, "0.1.0").unwrap();
    let under: std::sync::Arc<dyn TalkFiles + Send + Sync> = std::sync::Arc::new(open_packed(&out).unwrap());
    let files = WithAdded::new(under, std::sync::Arc::new(AddedSet::new()));
    let stamp = files.stamp("assets/a.png");
    assert!(stamp.is_some());
    assert_eq!(files.stamp("assets/a.png"), stamp);
    assert_eq!(files.stamp("assets/none.png"), None);
}

#[test]
fn the_engine_tells_a_picture_from_its_bytes() {
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(3, 2, image::Rgba([255, 0, 0, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    assert_eq!(picture_format(&png), Some(PictureFormat::Png));
    let mut bmp = Vec::new();
    image::RgbaImage::from_pixel(3, 2, image::Rgba([0, 0, 255, 255]))
        .write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp)
        .unwrap();
    assert_eq!(picture_format(&bmp), Some(PictureFormat::Bmp));
    let again = picture_as_png(&bmp).unwrap();
    assert_eq!(picture_format(&again), Some(PictureFormat::Png));
    let decoded = image::load_from_memory(&again).unwrap().to_rgba8();
    assert_eq!((decoded.width(), decoded.height()), (3, 2));
    assert_eq!(decoded.get_pixel(1, 1).0, [0, 0, 255, 255]);
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"><rect width="4" height="4"/></svg>"#;
    assert_eq!(picture_format(svg), Some(PictureFormat::Svg));
    assert_eq!(picture_format(b"hello"), None);
    assert_eq!(picture_format(b""), None);
    assert_eq!(picture_format(&png[..png.len() / 2]), None);
}

fn held(files: &[(&str, &[u8])]) -> MemoryFiles {
    MemoryFiles::new(files.iter().map(|(name, bytes)| (name.to_string(), std::sync::Arc::from(*bytes))).collect())
}

#[test]
fn memory_files_read_what_they_were_given() {
    let files = held(&[("assets/a.png", b"abc"), ("components/c.rs", b"fn main() {}")]);
    assert_eq!(files.read("assets/a.png"), Some(b"abc".to_vec()));
    assert_eq!(files.read("./assets/a.png"), Some(b"abc".to_vec()));
    assert_eq!(files.len("assets/a.png"), Some(3));
    assert_eq!(files.read("assets/missing.png"), None);
    assert_eq!(files.len("assets/missing.png"), None);
    assert!(files.never_changes());
}

#[test]
fn names_in_lists_a_folder() {
    let files = held(&[("assets/b.png", b"1"), ("assets/a.png", b"2"), ("assets/deeper/c.png", b"3"), ("build/x.wasm", b"4")]);
    assert_eq!(files.names_in("assets"), vec!["assets/a.png".to_string(), "assets/b.png".to_string()]);
    assert_eq!(files.names_in("assets/"), files.names_in("assets"));
    assert_eq!(files.names_in("assets/deeper"), vec!["assets/deeper/c.png".to_string()]);
    assert!(files.names_in("nothing").is_empty());
}

#[test]
fn a_path_that_leaves_the_talk_is_dropped() {
    let bad = ["../x", "/etc/x", "a/../../x", "a/../x", "C:\\x", "a\\b", "assets/a\0b", "", "assets/"];
    let mut given: Vec<(String, std::sync::Arc<[u8]>)> = bad.iter().map(|name| (name.to_string(), std::sync::Arc::from(&b"x"[..]))).collect();
    given.push(("assets/fine.png".to_string(), std::sync::Arc::from(&b"ok"[..])));
    let files = MemoryFiles::new(given);
    for name in bad {
        assert_eq!(files.read(name), None, "{name:?}");
    }
    assert_eq!(files.names_in("assets"), vec!["assets/fine.png".to_string()]);
    assert_eq!(files.read("assets/fine.png"), Some(b"ok".to_vec()));
}

// ---- Plan G1: read in pieces ----

fn read_all(mut reader: Box<dyn ReadSeek>) -> Vec<u8> {
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut reader, &mut bytes).unwrap();
    bytes
}

#[test]
fn a_folders_file_opens_and_seeks() {
    use std::io::{Read, Seek, SeekFrom};
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    let bytes: Vec<u8> = (0..10_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(dir.path().join("assets/clip.mp4"), &bytes).unwrap();
    let files = FolderFiles::new(dir.path().into());
    let mut reader = files.open("assets/clip.mp4").unwrap();
    reader.seek(SeekFrom::Start(9_000)).unwrap();
    let mut piece = [0u8; 100];
    reader.read_exact(&mut piece).unwrap();
    assert_eq!(&piece[..], &bytes[9_000..9_100]);
    assert_eq!(reader.seek(SeekFrom::End(0)).unwrap(), 10_000);
    assert_eq!(read_all(files.open("./assets/clip.mp4").unwrap()), bytes);
    let at = files.lies_at("assets/clip.mp4").unwrap();
    assert_eq!(at, dir.path().join("assets/clip.mp4").canonicalize().unwrap());
}

#[test]
fn open_refuses_what_read_refuses() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("secret.mp4"), b"no").unwrap();
    let talk = dir.path().join("talk");
    std::fs::create_dir_all(talk.join("assets")).unwrap();
    let files = FolderFiles::new(talk.clone());
    let mut refused = vec!["../secret.mp4", "assets", "assets/missing.mp4", "a\\b", "C:\\x"];
    let absolute = dir.path().join("secret.mp4").to_str().unwrap().to_string();
    refused.push(&absolute);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.path().join("secret.mp4"), talk.join("assets/link.mp4")).unwrap();
        refused.push("assets/link.mp4");
        assert!(std::process::Command::new("mkfifo").arg(talk.join("assets/pipe.mp4")).status().unwrap().success());
        refused.push("assets/pipe.mp4");
    }
    for name in refused {
        assert_eq!(files.read(name), None, "{name}");
        // Asked on a thread of its own: opening a named pipe would wait for a writer.
        let (done, finished) = std::sync::mpsc::channel();
        let talk = talk.clone();
        let asked = name.to_string();
        std::thread::spawn(move || {
            let files = FolderFiles::new(talk);
            let _ = done.send((files.open(&asked).is_none(), files.lies_at(&asked).is_none()));
        });
        let answer = finished.recv_timeout(std::time::Duration::from_secs(5)).expect("the open came back");
        assert_eq!(answer, (true, true), "{name}");
    }
}

#[test]
fn the_default_open_reads_the_whole_file() {
    use std::io::{Read, Seek, SeekFrom};
    let files = held(&[("assets/clip.mp4", &b"abcdefgh"[..])]);
    let mut reader = files.open("assets/clip.mp4").unwrap();
    reader.seek(SeekFrom::Start(5)).unwrap();
    let mut rest = Vec::new();
    reader.read_to_end(&mut rest).unwrap();
    assert_eq!(rest, b"fgh");
    assert!(files.open("assets/missing.mp4").is_none());
    assert_eq!(files.lies_at("assets/clip.mp4"), None);

    // What's added is read first, and what's under it lies where it lies.
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("assets")).unwrap();
    std::fs::write(dir.path().join("assets/own.mp4"), b"own").unwrap();
    let (files, added) = with_added(dir.path());
    added.add("assets/new.mp4", std::sync::Arc::from(&b"new"[..]));
    assert_eq!(read_all(files.open("assets/new.mp4").unwrap()), b"new");
    assert_eq!(files.lies_at("assets/new.mp4"), None);
    assert_eq!(read_all(files.open("assets/own.mp4").unwrap()), b"own");
    assert!(files.lies_at("assets/own.mp4").is_some());
    let shared: std::sync::Arc<dyn TalkFiles + Send + Sync> = std::sync::Arc::new(files);
    assert_eq!(read_all(shared.open("assets/own.mp4").unwrap()), b"own");
    assert!(shared.lies_at("assets/own.mp4").is_some());
}

#[test]
fn large_kinds_are_told_by_their_ending() {
    for name in ["assets/a.mp4", "assets/a.M4V", "assets/deeper/a.Mov", "assets/a.glb", "assets/a.PLY", "./assets/a.mp4"] {
        assert!(is_large_kind(name), "{name}");
    }
    for name in ["a.mp4", "components/a.mp4", "build/a.glb", "assets/a.png", "assets/a.mp4.txt", "assets/mp4", "../assets/a.mp4"] {
        assert!(!is_large_kind(name), "{name}");
    }
    assert_eq!(MAX_LARGE_FILE, 4 * 1024 * 1024 * 1024);
}

#[cfg(unix)]
#[test]
fn a_named_pipe_put_in_after_the_look_is_refused_without_waiting() {
    // What a talk's file is opened with, after it's been looked at: given a named pipe, as one
    // swapped in between would be, it doesn't wait for a writer; nor does it follow a link.
    let dir = tempfile::tempdir().unwrap();
    let pipe = dir.path().join("pipe.mp4");
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().unwrap().success());
    let file = dir.path().join("clip.mp4");
    std::fs::write(&file, b"pictures").unwrap();
    let link = dir.path().join("link.mp4");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    let (done, finished) = std::sync::mpsc::channel();
    let (pipe_at, link_at) = (pipe.clone(), link.clone());
    std::thread::spawn(move || done.send((open_plain_file(&pipe_at).is_none(), open_plain_file(&link_at).is_none())));
    let refused = finished.recv_timeout(std::time::Duration::from_secs(5)).expect("the open waited for a writer");
    assert_eq!(refused, (true, true));
    let mut read = Vec::new();
    std::io::Read::read_to_end(&mut open_plain_file(&file).unwrap(), &mut read).unwrap();
    assert_eq!(read, b"pictures");
}

#[test]
fn a_replaced_file_is_read_over_the_talks_own() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("components")).unwrap();
    std::fs::write(dir.path().join("components/kicker.rs"), b"size 24").unwrap();
    let (files, added) = with_added(dir.path());
    let stamp = files.stamp("components/kicker.rs");
    let added_stamp = added.stamp();

    added.replace("components/kicker.rs", b"size 30".to_vec().into());
    assert_eq!(files.read("components/kicker.rs"), Some(b"size 30".to_vec()));
    assert_eq!(files.read_prefix("components/kicker.rs", 4), Some(b"size".to_vec()));
    assert_eq!(files.len("components/kicker.rs"), Some(7));
    assert_eq!(files.lies_at("components/kicker.rs"), None, "held in memory");
    assert_eq!(files.names_in("components"), ["components/kicker.rs"]);
    assert_ne!(added.stamp(), added_stamp);
    let replaced_stamp = files.stamp("components/kicker.rs");
    assert_ne!(replaced_stamp, stamp, "what reads it knows to read it again, though it's as long");
    assert_eq!(added.replaced(), [("components/kicker.rs".to_string(), std::sync::Arc::<[u8]>::from(&b"size 30"[..]))]);
    // The disk isn't touched.
    assert_eq!(std::fs::read(dir.path().join("components/kicker.rs")).unwrap(), b"size 24");

    // Replaced again, with what it was: still read from memory, and told apart again.
    added.replace("components/kicker.rs", b"size 24".to_vec().into());
    assert_eq!(files.read("components/kicker.rs"), Some(b"size 24".to_vec()));
    assert_ne!(files.stamp("components/kicker.rs"), replaced_stamp);

    // Once a save has written it, it's read from the talk's own again.
    let written = added.replaced();
    std::fs::write(dir.path().join("components/kicker.rs"), b"size 24").unwrap();
    assert!(added.forget_replaced(&written, &[]));
    assert!(added.replaced().is_empty());
    assert_eq!(files.stamp("components/kicker.rs"), FolderFiles::new(dir.path().into()).stamp("components/kicker.rs"));

    // A file added and not yet saved is replaced where it's held.
    assert!(added.add("components/chip.rs", b"chip one".to_vec().into()));
    added.replace("components/chip.rs", b"chip two".to_vec().into());
    assert_eq!(files.read("components/chip.rs"), Some(b"chip two".to_vec()));
    assert_eq!(added.get("components/chip.rs").as_deref(), Some(&b"chip two"[..]));
    assert!(added.replaced().is_empty(), "it's still a file added, written as one");
}

#[test]
fn a_replaced_build_wins_over_the_talks_entry() {
    use slides_components::{BuildEntry, BuildIndex, INDEX_FILE, Origin};
    let entry = |tag: &str, file: &str, hash: &str, library: Option<&str>| BuildEntry {
        tag: tag.into(),
        file: file.into(),
        source_hash: hash.into(),
        origin: library.map(|library| Origin { library: library.into(), name: tag.into(), source_hash: hash.into() }),
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("build")).unwrap();
    let own = BuildIndex { format: 1, components: vec![entry("Kicker", "kicker", "old", Some("lib")), entry("Chip", "chip", "c", None)] };
    std::fs::write(dir.path().join(INDEX_FILE), serde_json::to_vec(&own).unwrap()).unwrap();
    let (files, added) = with_added(dir.path());
    let stamp = files.stamp(INDEX_FILE);
    let read = |files: &WithAdded| serde_json::from_slice::<BuildIndex>(&files.read(INDEX_FILE).unwrap()).unwrap().components;

    // An entry entered is never in place of the talk's own; a replaced one is.
    added.enter_build(entry("Kicker", "kicker", "entered", None));
    assert_eq!(read(&files), own.components);
    added.forget_builds(&[entry("Kicker", "kicker", "entered", None)]);
    added.replace_build(entry("Kicker", "kicker", "new", Some("lib")));
    let components = read(&files);
    assert_eq!(components.len(), 2);
    assert!(components.contains(&entry("Kicker", "kicker", "new", Some("lib"))), "{components:?}");
    assert!(components.contains(&entry("Chip", "chip", "c", None)));
    assert_ne!(files.stamp(INDEX_FILE), stamp, "what reads it knows to read it again");
    assert_eq!(added.replaced_builds(), [entry("Kicker", "kicker", "new", Some("lib"))]);
    // The disk isn't touched.
    assert_eq!(serde_json::from_slice::<BuildIndex>(&std::fs::read(dir.path().join(INDEX_FILE)).unwrap()).unwrap(), own);

    // Replaced again, the last is the one.
    added.replace_build(entry("Kicker", "kicker", "old", Some("lib")));
    assert_eq!(added.replaced_builds(), [entry("Kicker", "kicker", "old", Some("lib"))]);
    assert!(read(&files).contains(&entry("Kicker", "kicker", "old", Some("lib"))));
    let written = added.replaced_builds();
    assert!(added.forget_replaced(&[], &written));
    assert!(added.replaced_builds().is_empty());

    // One entered and not yet saved is replaced where it's entered.
    added.enter_build(entry("Card", "card", "one", Some("lib")));
    added.replace_build(entry("Card", "card", "two", Some("lib")));
    assert_eq!(added.builds_entered(), [entry("Card", "card", "two", Some("lib"))]);
    assert!(added.replaced_builds().is_empty(), "it's still an entry entered, written as one");
    assert!(read(&files).contains(&entry("Card", "card", "two", Some("lib"))));
}
