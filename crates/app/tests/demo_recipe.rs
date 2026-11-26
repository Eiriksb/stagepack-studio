//! The recipe of a talk's demo: finding it, hashing it, holding it to its limits, and carrying it.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use stagepack_studio::demo::recipe::*;
use stagepack_studio::permissions::BuildPermissions;

fn talk(dir: &Path) -> PathBuf {
    let talk = dir.join("talk");
    std::fs::create_dir_all(&talk).unwrap();
    std::fs::write(talk.join("slides.md"), "# One\n").unwrap();
    talk
}

fn demo_file(talk: &Path, name: &str, bytes: &[u8]) {
    let path = talk.join("demo").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn found(talk: &Path) -> Recipe {
    Recipe::find(talk).unwrap().expect("a recipe")
}

fn image_json(recipe: &str, bytes: u64) -> Vec<u8> {
    format!(r#"{{"recipe":"{recipe}","bytes":{bytes}}}"#).into_bytes()
}

#[test]
fn a_talk_without_demo_has_no_recipe() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    assert_eq!(Recipe::find(&talk), Ok(None));
    // A demo folder with no Containerfile or Dockerfile has none either.
    demo_file(&talk, "notes.txt", b"x");
    assert_eq!(Recipe::find(&talk), Ok(None));
}

#[test]
fn containerfile_wins_over_dockerfile() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    demo_file(&talk, "Dockerfile", b"FROM alpine:3\n");
    let only = found(&talk);
    assert_eq!(only.file, talk.join("demo/Dockerfile"));
    demo_file(&talk, "Containerfile", b"FROM busybox:1\n");
    let both = found(&talk);
    assert_eq!(both.file, talk.join("demo/Containerfile"));
    assert_eq!(both.text, "FROM busybox:1\n");
    assert_eq!(both.from, ["FROM busybox:1"]);
}

#[test]
fn the_hash_is_stable_and_ignores_the_packed_image() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    demo_file(&talk, "Containerfile", b"FROM alpine:3\nCOPY run.sh /run.sh\n");
    demo_file(&talk, "bin/run.sh", b"echo hi\n");
    let first = found(&talk);
    assert_eq!(first, found(&talk));
    assert_eq!(first.hex().len(), 64);
    assert_eq!(first.tag(), format!("stagepack-demo:{}", &first.hex()[..16]));

    // The hash is the one the constraints give: path, 0, length (u64 LE), bytes, in path order.
    use sha2::{Digest as _, Sha256};
    let mut by_hand = Sha256::new();
    for (name, bytes) in [("Containerfile", &b"FROM alpine:3\nCOPY run.sh /run.sh\n"[..]), ("bin/run.sh", b"echo hi\n")].iter() {
        by_hand.update(name.as_bytes());
        by_hand.update([0u8]);
        by_hand.update((bytes.len() as u64).to_le_bytes());
        by_hand.update(bytes);
    }
    let by_hand: [u8; 32] = by_hand.finalize().into();
    assert_eq!(first.hash, by_hand);

    demo_file(&talk, "image.tar.zst", b"zstd");
    demo_file(&talk, "image.json", &image_json(&"0".repeat(64), 4));
    assert_eq!(found(&talk).hash, first.hash);

    demo_file(&talk, "bin/run.sh", b"echo ho\n");
    assert_ne!(found(&talk).hash, first.hash);
    demo_file(&talk, "bin/run.sh", b"echo hi\n");
    assert_eq!(found(&talk).hash, first.hash);
    demo_file(&talk, "Containerfile", b"FROM alpine:3\nCOPY run.sh /run.sh\n#");
    assert_ne!(found(&talk).hash, first.hash);
}

#[test]
fn from_lines_are_read() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    demo_file(
        &talk,
        "Containerfile",
        b"# FROM nothing\nFROM golang:1.22 AS build\nRUN true\n  from alpine:3.19\nFROMAGE x\nCMD [\"x\"]\n",
    );
    assert_eq!(found(&talk).from, ["FROM golang:1.22 AS build", "from alpine:3.19"]);
}

#[cfg(unix)]
#[test]
fn a_link_in_demo_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    demo_file(&talk, "Containerfile", b"FROM alpine:3\n");
    let outside = dir.path().join("secret.txt");
    std::fs::write(&outside, b"secret").unwrap();
    std::os::unix::fs::symlink(&outside, talk.join("demo/secret.txt")).unwrap();
    assert_eq!(Recipe::find(&talk), Err(HOLDS_A_LINK.to_string()));
    std::fs::remove_file(talk.join("demo/secret.txt")).unwrap();
    assert!(Recipe::find(&talk).unwrap().is_some());

    // A link to a folder, deep inside, and a second name for a file.
    demo_file(&talk, "deep/x", b"x");
    std::os::unix::fs::symlink(dir.path(), talk.join("demo/deep/up")).unwrap();
    assert_eq!(Recipe::find(&talk), Err(HOLDS_A_LINK.to_string()));
    std::fs::remove_file(talk.join("demo/deep/up")).unwrap();
    std::fs::hard_link(&outside, talk.join("demo/second-name")).unwrap();
    assert_eq!(Recipe::find(&talk), Err(HOLDS_A_LINK.to_string()));
    std::fs::remove_file(talk.join("demo/second-name")).unwrap();

    // Even the packed image's own place can't be a link.
    std::os::unix::fs::symlink(&outside, talk.join("demo/image.tar.zst")).unwrap();
    assert_eq!(Recipe::find(&talk), Err(HOLDS_A_LINK.to_string()));
    std::fs::remove_file(talk.join("demo/image.tar.zst")).unwrap();

    // And the demo folder itself can't be one.
    let real = dir.path().join("real-demo");
    std::fs::rename(talk.join("demo"), &real).unwrap();
    std::os::unix::fs::symlink(&real, talk.join("demo")).unwrap();
    assert_eq!(Recipe::find(&talk), Err(HOLDS_A_LINK.to_string()));
}

#[test]
fn over_256_mb_or_1000_files_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    demo_file(&talk, "Containerfile", b"FROM alpine:3\n");

    // Over 256 MB, with a file that is only said to be big, and never read.
    let big = std::fs::File::create(talk.join("demo/big.bin")).unwrap();
    // The Containerfile's 14 bytes count too.
    big.set_len(256 * 1024 * 1024 - 14).unwrap();
    assert!(Recipe::find(&talk).is_ok(), "exactly 256 MB is the limit");
    demo_file(&talk, "one-more", b"x");
    assert_eq!(Recipe::find(&talk), Err(OVER_SIZE.to_string()));
    std::fs::remove_file(talk.join("demo/one-more")).unwrap();
    std::fs::remove_file(talk.join("demo/big.bin")).unwrap();

    // The packed image doesn't count, however big.
    let image = std::fs::File::create(talk.join("demo/image.tar.zst")).unwrap();
    image.set_len(300 * 1024 * 1024).unwrap();
    assert!(Recipe::find(&talk).is_ok());
    std::fs::remove_file(talk.join("demo/image.tar.zst")).unwrap();

    // 1,000 files with the Containerfile among them; one more is over.
    for i in 0..999 {
        demo_file(&talk, &format!("many/{i}"), b"");
    }
    assert!(Recipe::find(&talk).is_ok());
    demo_file(&talk, "many/last", b"");
    assert_eq!(Recipe::find(&talk), Err(OVER_FILES.to_string()));
}

#[test]
fn the_context_copy_leaves_out_the_image() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    demo_file(&talk, "Containerfile", b"FROM alpine:3\n");
    demo_file(&talk, "bin/run.sh", b"echo hi\n");
    demo_file(&talk, "image.tar.zst", b"zstd");
    demo_file(&talk, "image.json", b"{}");
    let recipe = found(&talk);
    let to = dir.path().join("context");
    recipe.copy_context(&to, &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::read(to.join("Containerfile")).unwrap(), b"FROM alpine:3\n");
    assert_eq!(std::fs::read(to.join("bin/run.sh")).unwrap(), b"echo hi\n");
    assert!(!to.join("image.tar.zst").exists());
    assert!(!to.join("image.json").exists());
    // What was copied is a recipe of its own: with the same hash.
    let again = dir.path().join("again");
    std::fs::create_dir_all(&again).unwrap();
    std::fs::rename(&to, again.join("demo")).unwrap();
    assert_eq!(Recipe::find(&again).unwrap().unwrap().hash, recipe.hash);
    // Stopped, it says so.
    assert_eq!(recipe.copy_context(&dir.path().join("never"), &AtomicBool::new(true)), Err(STOPPED.to_string()));
}

#[test]
fn an_image_json_with_unknown_fields_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    demo_file(&talk, "Containerfile", b"FROM alpine:3\n");
    assert_eq!(Packed::read(&talk), Ok(None));
    let hex = "a".repeat(64);
    demo_file(&talk, "image.tar.zst", b"1234");
    demo_file(&talk, "image.json", &image_json(&hex, 4));
    assert_eq!(Packed::read(&talk), Ok(Some(Packed { recipe: hex.clone(), bytes: 4 })));
    demo_file(&talk, "image.json", format!(r#"{{"recipe":"{hex}","bytes":4,"extra":1}}"#).as_bytes());
    assert_eq!(Packed::read(&talk), Err(IMAGE_JSON_UNREADABLE.to_string()));
    demo_file(&talk, "image.json", br#"{"recipe":"nothex","bytes":4}"#);
    assert_eq!(Packed::read(&talk), Err(IMAGE_JSON_UNREADABLE.to_string()));
    // The size must be the image's.
    demo_file(&talk, "image.json", &image_json(&hex, 4));
    assert!(Packed::read(&talk).unwrap().is_some());
    demo_file(&talk, "image.tar.zst", b"12345");
    assert_eq!(Packed::read(&talk), Err(IMAGE_SIZE_DIFFERS.to_string()));
}

#[test]
fn a_packed_image_from_an_older_recipe_is_out_of_date() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    demo_file(&talk, "Containerfile", b"FROM alpine:3\n");
    let recipe = found(&talk);
    assert_eq!(image_state(&recipe, None), ImageFile::None);
    let current = Packed { recipe: recipe.hex(), bytes: 4 };
    assert_eq!(image_state(&recipe, Some(&current)), ImageFile::Current);
    demo_file(&talk, "Containerfile", b"FROM alpine:3.19\n");
    let changed = found(&talk);
    assert_eq!(image_state(&changed, Some(&current)), ImageFile::OutOfDate);
}

fn checked(talk: &Path) -> Vec<String> {
    let mut open = stagepack_studio::ai_tool::open_talk(talk).unwrap();
    let permissions = BuildPermissions::load(talk.parent().unwrap().join("permissions.json"));
    stagepack_studio::ai_tool::check(&mut open, &permissions).talk
}

#[test]
fn check_says_the_packed_image_is_out_of_date() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    assert_eq!(checked(&talk), Vec::<String>::new());
    demo_file(&talk, "Containerfile", b"FROM alpine:3\n");
    demo_file(&talk, "image.tar.zst", b"1234");
    demo_file(&talk, "image.json", &image_json(&found(&talk).hex(), 4));
    assert_eq!(checked(&talk), Vec::<String>::new());

    demo_file(&talk, "Containerfile", b"FROM alpine:3.19\n");
    assert_eq!(checked(&talk), [OUT_OF_DATE.to_string()]);

    // A packed talk says the same, from its own copy.
    let sptx = dir.path().join("talk.sptx");
    slides_engine::pack_folder(&talk, &sptx, "0.1.0").unwrap();
    assert_eq!(checked(&sptx), [OUT_OF_DATE.to_string()]);

    // And the folder's limits are said for either.
    for i in 0..1001 {
        demo_file(&talk, &format!("many/{i}"), b"");
    }
    assert!(checked(&talk).contains(&OVER_FILES.to_string()));
    // Such a folder isn't packed: the pack is refused with the same sentence.
    let packed_over = dir.path().join("over.sptx");
    assert_eq!(slides_engine::pack_folder(&talk, &packed_over, "0.1.0").err().map(|e| e.to_string()).as_deref(), Some(OVER_FILES));
    // A pack made some other way, with that many, is told of all the same.
    let mut files: Vec<(String, Vec<u8>)> = vec![("demo/Containerfile".to_string(), b"FROM alpine:3.19\n".to_vec())];
    files.extend((0..1001).map(|i| (format!("demo/many/{i}"), Vec::new())));
    slides_engine::pack_new(&packed_over, "# T\n", "0.1.0", &files).unwrap();
    assert!(checked(&packed_over).contains(&OVER_FILES.to_string()));
}

#[test]
fn a_packed_talks_recipe_hashes_as_its_folder() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    demo_file(&talk, "Containerfile", b"FROM alpine:3\nCOPY bin /bin2\n");
    demo_file(&talk, "bin/run.sh", b"echo hi\n");
    demo_file(&talk, "image.tar.zst", b"1234");
    demo_file(&talk, "image.json", &image_json(&"b".repeat(64), 4));
    let recipe = found(&talk);

    let sptx = dir.path().join("talk.sptx");
    slides_engine::pack_folder(&talk, &sptx, "0.1.0").unwrap();
    let unpacked = dir.path().join("scratch");
    unpack_demo(&sptx, &unpacked, &AtomicBool::new(false)).unwrap();
    assert!(!unpacked.join("demo/image.tar.zst").exists());
    assert!(!unpacked.join("demo/image.json").exists());
    assert_eq!(Recipe::find(&unpacked).unwrap().unwrap().hash, recipe.hash);

    // The image stays in the pack, and says what it says there.
    let files = slides_engine::open_packed(&sptx).unwrap();
    assert_eq!(Packed::from_files(&files), Ok(Some(Packed { recipe: "b".repeat(64), bytes: 4 })));

    // A scratch folder that isn't empty isn't written into, and a stop leaves nothing.
    assert!(unpack_demo(&sptx, &unpacked, &AtomicBool::new(false)).is_err());
    let stopped = dir.path().join("stopped");
    assert!(unpack_demo(&sptx, &stopped, &AtomicBool::new(true)).is_err());
    assert!(!stopped.exists());
}

#[test]
fn an_image_json_without_its_archive_is_no_packed_image() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    demo_file(&talk, "Containerfile", b"FROM alpine:3\n");
    let recipe = found(&talk);
    demo_file(&talk, "image.json", &image_json(&recipe.hex(), 4));
    let packed = Packed::read(&talk).unwrap();
    assert_eq!(packed, None);
    assert_eq!(image_state(&recipe, packed.as_ref()), ImageFile::None);
    assert_eq!(checked(&talk), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn a_linked_or_folder_recipe_name_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk(dir.path());
    let outside = dir.path().join("Containerfile.real");
    std::fs::write(&outside, b"FROM alpine:3\n").unwrap();
    std::fs::create_dir_all(talk.join("demo")).unwrap();
    for name in ["Containerfile", "Dockerfile"] {
        std::os::unix::fs::symlink(&outside, talk.join("demo").join(name)).unwrap();
        assert_eq!(Recipe::find(&talk), Err(HOLDS_A_LINK.to_string()), "{name}");
        std::fs::remove_file(talk.join("demo").join(name)).unwrap();
    }
    // A link to nothing is a link too.
    std::os::unix::fs::symlink(dir.path().join("nowhere"), talk.join("demo/Containerfile")).unwrap();
    assert_eq!(Recipe::find(&talk), Err(HOLDS_A_LINK.to_string()));
    std::fs::remove_file(talk.join("demo/Containerfile")).unwrap();
    // A folder with the name isn't a recipe, and isn't "no recipe".
    std::fs::create_dir(talk.join("demo/Containerfile")).unwrap();
    assert_eq!(Recipe::find(&talk), Err(NOT_A_RECIPE_FILE.to_string()));
}

fn pack_entries(path: &Path, entries: &[(String, Vec<u8>)]) {
    use std::io::Write as _;
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let own = [("talk.json".to_string(), br#"{"format":1,"app":"0.1.0","entry":"slides.md"}"#.to_vec()), ("slides.md".to_string(), b"# One\n".to_vec())];
    for (name, bytes) in own.iter().chain(entries.iter()) {
        // The packed image is stored, as a pack stores it.
        let options = if name == "demo/image.tar.zst" { options.compression_method(zip::CompressionMethod::Stored) } else { options };
        zip.start_file(name.clone(), options).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap();
}

#[test]
fn a_packed_demo_over_the_limits_is_refused_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = dir.path().join("scratch");

    // Over 1,000 files, none of them empty.
    let many: Vec<(String, Vec<u8>)> = (0..1001).map(|i| (format!("demo/many/{i}"), b"x".to_vec())).collect();
    let sptx = dir.path().join("many.sptx");
    pack_entries(&sptx, &many);
    assert_eq!(unpack_demo(&sptx, &scratch, &AtomicBool::new(false)), Err(OVER_FILES.to_string()));
    assert!(!scratch.exists());

    // Over 256 MB as the pack states it: three 100 MB entries of zeros, which deflate to little.
    let big: Vec<(String, Vec<u8>)> = (0..3).map(|i| (format!("demo/big{i}"), vec![0u8; 100 * 1024 * 1024])).collect();
    let sptx = dir.path().join("big.sptx");
    pack_entries(&sptx, &big);
    assert_eq!(unpack_demo(&sptx, &scratch, &AtomicBool::new(false)), Err(OVER_SIZE.to_string()));
    assert!(!scratch.exists());

    // The packed image doesn't count, however big.
    let mut with_image = vec![("demo/Containerfile".to_string(), b"FROM alpine:3\n".to_vec())];
    with_image.push(("demo/image.tar.zst".to_string(), vec![1u8; 300 * 1024 * 1024]));
    let sptx = dir.path().join("image.sptx");
    pack_entries(&sptx, &with_image);
    unpack_demo(&sptx, &scratch, &AtomicBool::new(false)).unwrap();
    assert!(scratch.join("demo/Containerfile").exists());
    assert!(!scratch.join("demo/image.tar.zst").exists());
}

#[test]
fn an_honest_packed_demo_of_200_mb_unpacks() {
    let dir = tempfile::tempdir().unwrap();
    let scratch = dir.path().join("scratch");
    let mut entries = vec![("demo/Containerfile".to_string(), b"FROM alpine:3\n".to_vec())];
    entries.extend((0..2).map(|i| (format!("demo/big{i}"), vec![0u8; 100 * 1024 * 1024])));
    let sptx = dir.path().join("honest.sptx");
    pack_entries(&sptx, &entries);
    unpack_demo(&sptx, &scratch, &AtomicBool::new(false)).unwrap();
    assert_eq!(std::fs::metadata(scratch.join("demo/big1")).unwrap().len(), 100 * 1024 * 1024);
    assert_eq!(Recipe::find(&scratch).unwrap().unwrap().from, ["FROM alpine:3"]);
}
