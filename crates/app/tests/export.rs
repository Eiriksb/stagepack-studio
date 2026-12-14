use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[path = "support/server.rs"]
mod server;

use slides_engine::FolderFiles;
use stagepack_studio::export::{
    ExportInput, ExportKind, file_stem_for, open_in_stagepack, run_export, stagepack_executable,
};
use zip::ZipArchive;

const TALK: &str = "---\ntitle: Review\n---\n\n# One\n\n---\n\n# Two\n";

fn input(source: &str) -> ExportInput {
    ExportInput {
        source: source.to_string(),
        files: Arc::new(FolderFiles::new(PathBuf::from("no-such-talk"))),
        talk_fonts: Vec::new(),
    }
}

fn target(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let out = dir.path().join(name);
    (dir, out)
}

#[test]
fn run_export_writes_a_pptx() {
    let (_dir, out) = target("talk.pptx");
    run_export(input(TALK), ExportKind::PowerPoint, &out).unwrap();
    assert!(std::fs::read(&out).unwrap().starts_with(b"PK"));
    let mut archive = ZipArchive::new(File::open(&out).unwrap()).unwrap();
    assert!(archive.by_name("ppt/slides/slide1.xml").is_ok());
}

#[test]
fn run_export_writes_a_pdf() {
    let (_dir, out) = target("talk.pdf");
    run_export(input(TALK), ExportKind::Pdf, &out).unwrap();
    assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF"));
}

#[test]
fn run_export_replaces_an_existing_file() {
    let (_dir, out) = target("talk.pdf");
    std::fs::write(&out, "the old file").unwrap();
    run_export(input(TALK), ExportKind::Pdf, &out).unwrap();
    assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF"));
}

#[test]
fn a_pdf_export_passes_on_what_the_slides_said() {
    let (_dir, out) = target("talk.pdf");
    let source = "# One\n\n---\nlayout: nope\n---\n\n# Two\n";
    let notices = run_export(input(source), ExportKind::Pdf, &out).unwrap();
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert!(
        notices[0].starts_with("Slide 2:") && notices[0].contains("nope"),
        "{notices:?}"
    );
}

#[test]
fn a_powerpoint_export_passes_on_what_the_slides_said() {
    let (_dir, out) = target("talk.pptx");
    let source = "# One\n\n---\nlayout: nope\n---\n\n# Two\n";
    let notices = run_export(input(source), ExportKind::PowerPoint, &out).unwrap();
    assert!(
        notices
            .iter()
            .any(|notice| notice.starts_with("Slide 2:") && notice.contains("nope")),
        "{notices:?}"
    );
}

#[test]
fn a_broken_talk_font_still_exports() {
    let (_dir, out) = target("talk.pdf");
    let mut broken = input(TALK);
    broken.talk_fonts.push(std::sync::Arc::new(b"not a font".to_vec()));
    run_export(broken, ExportKind::Pdf, &out).unwrap();
    assert!(std::fs::read(&out).unwrap().starts_with(b"%PDF"));
}

#[test]
fn a_target_in_a_missing_folder_says_so() {
    let (_dir, out) = target("missing/talk.pdf");
    let problem = run_export(input(TALK), ExportKind::Pdf, &out).unwrap_err();
    assert!(problem.contains("talk.pdf"), "{problem}");
}

#[cfg(unix)]
#[test]
fn a_failed_export_leaves_the_old_file_alone() {
    use std::os::unix::fs::PermissionsExt as _;

    let (dir, out) = target("talk.pdf");
    std::fs::write(&out, "the old file").unwrap();
    let set_mode =
        |mode| std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
    set_mode(0o555);
    let result = run_export(input(TALK), ExportKind::Pdf, &out);
    set_mode(0o755);

    let problem = result.unwrap_err();
    assert!(problem.contains("talk.pdf"), "{problem}");
    assert_eq!(std::fs::read(&out).unwrap(), b"the old file");
}

#[cfg(not(windows))]
#[test]
fn stagepack_is_found_where_it_installs() {
    let env = |name: &str| match name {
        "XDG_DATA_HOME" => Some("/data".to_string()),
        "HOME" => Some("/home/me".to_string()),
        _ => None,
    };
    let in_data_home = Path::new("/data/stagepack/stagepack");
    let in_home = Path::new("/home/me/.local/share/stagepack/stagepack");

    assert_eq!(
        stagepack_executable(env, |_| true).as_deref(),
        Some(in_data_home),
        "the data home comes first"
    );
    assert_eq!(
        stagepack_executable(env, |path| path == in_home).as_deref(),
        Some(in_home),
        "then the home folder"
    );
    let only_home = |name: &str| (name == "HOME").then(|| "/home/me".to_string());
    assert_eq!(
        stagepack_executable(only_home, |_| true).as_deref(),
        Some(in_home)
    );
}

#[cfg(windows)]
#[test]
fn stagepack_is_found_where_it_installs() {
    let env =
        |name: &str| (name == "LOCALAPPDATA").then(|| r"C:\Users\me\AppData\Local".to_string());
    assert_eq!(
        stagepack_executable(env, |_| true),
        Some(PathBuf::from(
            r"C:\Users\me\AppData\Local\Stagepack\stagepack.exe"
        ))
    );
}

#[cfg(not(windows))]
#[test]
fn a_relative_data_home_is_not_a_place_to_run_things_from() {
    let env = |name: &str| match name {
        "XDG_DATA_HOME" => Some("somewhere/relative".to_string()),
        "HOME" => Some("/home/me".to_string()),
        _ => None,
    };
    assert_eq!(
        stagepack_executable(env, |_| true).as_deref(),
        Some(Path::new("/home/me/.local/share/stagepack/stagepack"))
    );
}

#[test]
fn no_stagepack_means_no_offer() {
    let env = |name: &str| {
        matches!(name, "XDG_DATA_HOME" | "HOME" | "LOCALAPPDATA").then(|| {
            if cfg!(windows) {
                r"C:\Users\me".to_string()
            } else {
                "/home/me".to_string()
            }
        })
    };
    assert_eq!(stagepack_executable(env, |_| false), None);
    assert_eq!(stagepack_executable(|_| None, |_| true), None);
}

#[cfg(unix)]
#[test]
fn stagepack_is_asked_to_open_the_file() {
    use std::os::unix::fs::PermissionsExt as _;
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let said = dir.path().join("said");
    let stagepack = dir.path().join("stagepack");
    std::fs::write(
        &stagepack,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}.tmp'\nmv '{0}.tmp' '{0}'\n",
            said.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&stagepack, std::fs::Permissions::from_mode(0o755)).unwrap();

    open_in_stagepack(&stagepack, Path::new("/talks/a talk.sptx")).unwrap();

    let start = Instant::now();
    while !said.exists() {
        assert!(start.elapsed() < Duration::from_secs(10), "it never ran");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        std::fs::read_to_string(&said).unwrap(),
        "open\n/talks/a talk.sptx\n"
    );
}

#[test]
fn a_stagepack_that_will_not_start_says_so() {
    let dir = tempfile::tempdir().unwrap();
    assert!(open_in_stagepack(&dir.path().join("gone"), Path::new("a.sptx")).is_err());
}

#[test]
fn a_talks_name_is_a_safe_file_name() {
    assert_eq!(file_stem_for("Quarterly review"), "Quarterly review");
    assert_eq!(file_stem_for("../../etc/passwd"), "-..-etc-passwd");
    assert_eq!(file_stem_for(r"C:\temp\a:b*c?"), "C--temp-a-b-c-");
    assert_eq!(file_stem_for("  .hidden. "), "hidden");
    assert_eq!(file_stem_for("line\nbreak"), "line-break");
}

#[test]
fn a_talk_with_nothing_usable_in_its_name_is_still_called_something() {
    assert_eq!(file_stem_for(""), "talk");
    assert_eq!(file_stem_for(" ... "), "talk");
}

#[test]
fn a_very_long_name_fits_in_a_file_name() {
    let stem = file_stem_for(&"𝄞".repeat(1000));
    assert!(stem.len() <= 240, "{}", stem.len());
    assert!(!stem.is_empty());
}

// Videos, which PowerPoint and PDF get as their stills.

/// A video of three blue pictures, 64 by 36.
fn blue_clip() -> Vec<u8> {
    slides_video::make_test_video(64, 36, 3, 10, |_| [255, 0, 0, 255].repeat(64 * 36))
}

/// A talk folder of `source`, holding `video` as `assets/clip.mp4`, and its export input.
fn with_video(source: &str, video: &[u8]) -> (tempfile::TempDir, ExportInput) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("assets")).unwrap();
    std::fs::write(folder.path().join("assets/clip.mp4"), video).unwrap();
    let input = ExportInput {
        source: source.to_string(),
        files: Arc::new(FolderFiles::new(folder.path().to_path_buf())),
        talk_fonts: Vec::new(),
    };
    (folder, input)
}

const ONE_VIDEO: &str = "# Video\n\n<Video src=\"assets/clip.mp4\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n";

/// The pictures stored in the PowerPoint file at `out`, decoded.
fn pptx_pictures(out: &Path) -> Vec<image::RgbaImage> {
    let mut archive = ZipArchive::new(File::open(out).unwrap()).unwrap();
    let names: Vec<String> = archive.file_names().filter_map(Result::ok).map(|name| name.into_owned()).filter(|name| name.starts_with("ppt/media/")).collect();
    names
        .iter()
        .map(|name| {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut archive.by_name(name).unwrap(), &mut bytes).unwrap();
            image::load_from_memory(&bytes).unwrap().to_rgba8()
        })
        .collect()
}

fn slide_xml(out: &Path, index: usize) -> String {
    let mut archive = ZipArchive::new(File::open(out).unwrap()).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut archive.by_name(&format!("ppt/slides/slide{index}.xml")).unwrap(), &mut xml).unwrap();
    xml
}

/// Every stream of the PDF `pdf` that inflates, inflated.
fn pdf_streams(pdf: &[u8]) -> Vec<Vec<u8>> {
    let find = |from: usize, needle: &[u8]| pdf[from..].windows(needle.len()).position(|window| window == needle).map(|at| from + at);
    let mut streams = Vec::new();
    let mut at = 0;
    while let Some(start) = find(at, b"stream") {
        let mut body = start + b"stream".len();
        while matches!(pdf.get(body), Some(b'\r' | b'\n')) {
            body += 1;
        }
        let Some(end) = find(body, b"endstream") else { break };
        if let Ok(inflated) = miniz_oxide::inflate::decompress_to_vec_zlib(&pdf[body..end]) {
            streams.push(inflated);
        }
        at = end + b"endstream".len();
    }
    streams
}

fn holds(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

#[test]
fn a_video_is_a_picture_in_the_pdf_and_in_powerpoint() {
    let (_folder, input) = with_video(ONE_VIDEO, &blue_clip());
    let (_dir, out) = target("talk.pptx");
    run_export(input, ExportKind::PowerPoint, &out).unwrap();
    assert!(slide_xml(&out, 1).contains("<p:pic>"), "{}", slide_xml(&out, 1));
    let pictures = pptx_pictures(&out);
    assert_eq!(pictures.len(), 1);
    // Its first picture, blue, not the plain panel.
    let middle = pictures[0].get_pixel(pictures[0].width() / 2, pictures[0].height() / 2).0;
    assert!(middle[2] > 200 && middle[0] < 40 && middle[1] < 40, "{middle:?}");

    let (_folder, input) = with_video(ONE_VIDEO, &blue_clip());
    let (_dir, pdf) = target("talk.pdf");
    run_export(input, ExportKind::Pdf, &pdf).unwrap();
    let pdf_bytes = std::fs::read(&pdf).unwrap();
    assert!(holds(&pdf_bytes, b"/Subtype/Image"), "the still is a picture");
    // Its first picture, blue, as the PDF holds it.
    let pictures: Vec<Vec<u8>> = pdf_streams(&pdf_bytes).into_iter().filter(|stream| stream.len() == 64 * 36 * 3).collect();
    assert_eq!(pictures.len(), 1, "the still's 64 by 36 pixels");
    let at = (18 * 64 + 32) * 3;
    let middle = &pictures[0][at..at + 3];
    assert!(middle[2] > 200 && middle[0] < 40 && middle[1] < 40, "{middle:?}");

    // One that can't be played is its panel, and no picture.
    let (_folder, input) = with_video(ONE_VIDEO, b"these are words, not pictures");
    let (_dir, out) = target("talk.pptx");
    let notices = run_export(input, ExportKind::PowerPoint, &out).unwrap();
    assert!(pptx_pictures(&out).is_empty());
    assert!(!slide_xml(&out, 1).contains("<p:pic>"));
    assert!(notices.iter().any(|notice| notice == "Slide 1: This file isn't a video."), "{notices:?}");
    let (_folder, input) = with_video(ONE_VIDEO, b"these are words, not pictures");
    let (_dir, pdf) = target("talk.pdf");
    run_export(input, ExportKind::Pdf, &pdf).unwrap();
    assert!(!holds(&std::fs::read(&pdf).unwrap(), b"/Subtype/Image"));
}

#[test]
fn a_videos_still_picture_is_what_powerpoint_gets() {
    let mut poster = Vec::new();
    image::RgbaImage::from_pixel(16, 9, image::Rgba([0, 255, 0, 255]))
        .write_to(&mut std::io::Cursor::new(&mut poster), image::ImageFormat::Png)
        .unwrap();
    let source = ONE_VIDEO.replace(" x=", " poster=\"assets/still.png\" x=");
    for video in [blue_clip(), b"these are words, not pictures".to_vec()] {
        let (folder, input) = with_video(&source, &video);
        std::fs::write(folder.path().join("assets/still.png"), &poster).unwrap();
        let (_dir, out) = target("talk.pptx");
        let notices = run_export(input, ExportKind::PowerPoint, &out).unwrap();
        let pictures = pptx_pictures(&out);
        assert_eq!(pictures.len(), 1);
        let middle = pictures[0].get_pixel(pictures[0].width() / 2, pictures[0].height() / 2).0;
        assert!(middle[1] > 200 && middle[0] < 40 && middle[2] < 40, "green: {middle:?}");
        assert!(notices.iter().any(|notice| notice == "1 video was exported as a picture."), "{notices:?}");
    }
}

#[test]
fn the_export_says_how_many() {
    let three = format!("{ONE_VIDEO}\n<Video src=\"assets/clip.mp4\" x=\"900\" y=\"100\" w=\"640\" h=\"360\" />\n\n---\n\n{}", ONE_VIDEO.replace("# Video", "# Again"));
    for kind in [ExportKind::PowerPoint, ExportKind::Pdf] {
        let said = |source: &str| {
            let (_folder, input) = with_video(source, &blue_clip());
            let (_dir, out) = target(&format!("talk.{}", kind.extension()));
            run_export(input, kind, &out).unwrap()
        };
        let notices = said(&three);
        let counted: Vec<&String> = notices.iter().filter(|notice| notice.contains("exported as")).collect();
        assert_eq!(counted, ["3 videos were exported as pictures."], "{kind:?}: {notices:?}");
        let notices = said(ONE_VIDEO);
        assert!(notices.iter().any(|notice| notice == "1 video was exported as a picture."), "{kind:?}: {notices:?}");
        let notices = said(TALK);
        assert!(notices.iter().all(|notice| !notice.contains("exported as")), "{kind:?}: {notices:?}");
    }
    // One that can't be played is its panel, and isn't counted: its own notice says why.
    let mixed = format!("{ONE_VIDEO}\n<Video src=\"assets/words.mp4\" x=\"900\" y=\"100\" w=\"640\" h=\"360\" />\n");
    for kind in [ExportKind::PowerPoint, ExportKind::Pdf] {
        let (folder, input) = with_video(&mixed, &blue_clip());
        std::fs::write(folder.path().join("assets/words.mp4"), b"these are words, not pictures").unwrap();
        let (_dir, out) = target(&format!("talk.{}", kind.extension()));
        let notices = run_export(input, kind, &out).unwrap();
        let counted: Vec<&String> = notices.iter().filter(|notice| notice.contains("exported as")).collect();
        assert_eq!(counted, ["1 video was exported as a picture."], "{kind:?}: {notices:?}");
        assert!(notices.iter().any(|notice| notice == "Slide 1: This file isn't a video."), "{kind:?}: {notices:?}");
    }
    // A slide left out of the PDF leaves its videos out of the count.
    let hidden = format!("{ONE_VIDEO}\n---\nhidden: true\n---\n\n{ONE_VIDEO}");
    let (_folder, input) = with_video(&hidden, &blue_clip());
    let (_dir, out) = target("talk.pdf");
    let notices = run_export(input, ExportKind::Pdf, &out).unwrap();
    assert!(notices.iter().any(|notice| notice == "1 video was exported as a picture."), "{notices:?}");
}

// 3D models, which PowerPoint and PDF get as their stills.

static MODELS_ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A test drawing models, alone, as they share the app's one drawer, which is closed as it ends:
/// a program that ends while a driver lets go of a device can crash in the driver.
struct DrawingModels(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl Drop for DrawingModels {
    fn drop(&mut self) {
        let closed = stagepack_studio::model_view::close_drawer(std::time::Duration::from_secs(30));
        if !std::thread::panicking() {
            assert!(closed, "the drawer's thread never ended");
        }
    }
}

/// Draws models alone, on the software adapter where there is one, else on any, else `None` after
/// saying why `test` is skipped.
fn drawing_models(test: &str) -> Option<DrawingModels> {
    use slides_model::{AdapterKind, Drawer, DrawerOptions};
    let alone = DrawingModels(MODELS_ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    for options in [DrawerOptions { only: Some(AdapterKind::Software), ..DrawerOptions::default() }, DrawerOptions::default()] {
        let drawer = Drawer::start_with(options);
        let began = std::time::Instant::now();
        let can = loop {
            if let Some(ready) = drawer.ready() {
                break ready.is_ok();
            }
            assert!(began.elapsed() < std::time::Duration::from_secs(60), "the drawer never said whether it can draw");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        if let Some(old) = stagepack_studio::model_view::use_drawer(drawer) {
            assert!(old.join().unwrap(), "the drawer before let go of its device");
        }
        if can {
            return Some(alone);
        }
    }
    eprintln!("{test} skipped: no graphics adapter, not even a software one, can be had here.");
    None
}

/// A talk folder of `source`, holding the made box as `assets/box.glb`, and its export input.
fn with_model(source: &str, model: &[u8]) -> (tempfile::TempDir, ExportInput) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("assets")).unwrap();
    std::fs::write(folder.path().join("assets/box.glb"), model).unwrap();
    let input = ExportInput {
        source: source.to_string(),
        files: Arc::new(FolderFiles::new(folder.path().to_path_buf())),
        talk_fonts: Vec::new(),
    };
    (folder, input)
}

fn box_model() -> Vec<u8> {
    slides_model::make_test_glb(slides_model::MadeGlb::Boxes)
}

/// The box seen from the front, its blue face filling the middle of its still.
const ONE_MODEL: &str = "# Model\n\n<Model src=\"assets/box.glb\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" view=\"0 0 4 0 0.5 0\" />\n";

#[test]
fn a_model_is_a_picture_in_the_pdf_and_in_powerpoint() {
    let Some(_alone) = drawing_models("a_model_is_a_picture_in_the_pdf_and_in_powerpoint") else { return };
    let (_folder, input) = with_model(ONE_MODEL, &box_model());
    let (_dir, out) = target("talk.pptx");
    run_export(input, ExportKind::PowerPoint, &out).unwrap();
    assert!(slide_xml(&out, 1).contains("<p:pic>"), "{}", slide_xml(&out, 1));
    let pictures = pptx_pictures(&out);
    assert_eq!(pictures.len(), 1);
    // Its blue front, not the plain panel.
    let middle = pictures[0].get_pixel(pictures[0].width() / 2, pictures[0].height() / 2).0;
    assert!(middle[2] > middle[0] + 60 && middle[2] > middle[1] + 60, "blue: {middle:?}");

    let (_folder, input) = with_model(ONE_MODEL, &box_model());
    let (_dir, pdf) = target("talk.pdf");
    run_export(input, ExportKind::Pdf, &pdf).unwrap();
    assert!(holds(&std::fs::read(&pdf).unwrap(), b"/Subtype/Image"), "the still is a picture");

    // One that can't be drawn is its panel, and no picture, and says why.
    let (_folder, input) = with_model(ONE_MODEL, b"these are words, not a model");
    let (_dir, out) = target("talk.pptx");
    let notices = run_export(input, ExportKind::PowerPoint, &out).unwrap();
    assert!(pptx_pictures(&out).is_empty());
    assert!(notices.iter().any(|notice| notice == "Slide 1: This file isn't a 3D model."), "{notices:?}");
}

#[test]
fn the_export_says_how_many_models() {
    let Some(_alone) = drawing_models("the_export_says_how_many_models") else { return };
    let two = format!("{ONE_MODEL}\n---\n\n{}", ONE_MODEL.replace("# Model", "# Again"));
    for kind in [ExportKind::PowerPoint, ExportKind::Pdf] {
        let said = |source: &str| {
            let (_folder, input) = with_model(source, &box_model());
            let (_dir, out) = target(&format!("talk.{}", kind.extension()));
            run_export(input, kind, &out).unwrap()
        };
        let notices = said(&two);
        let counted: Vec<&String> = notices.iter().filter(|notice| notice.contains("exported as")).collect();
        assert_eq!(counted, ["2 models were exported as pictures."], "{kind:?}: {notices:?}");
        let notices = said(ONE_MODEL);
        assert!(notices.iter().any(|notice| notice == "1 model was exported as a picture."), "{kind:?}: {notices:?}");
        let notices = said(TALK);
        assert!(notices.iter().all(|notice| !notice.contains("exported as")), "{kind:?}: {notices:?}");
    }
    // One that can't be drawn is its panel, and isn't counted: its own notice says why. Videos
    // are counted apart.
    let mixed = format!(
        "{ONE_MODEL}\n<Model src=\"assets/words.glb\" x=\"900\" y=\"100\" w=\"640\" h=\"360\" />\n\n<Video src=\"assets/clip.mp4\" x=\"100\" y=\"600\" w=\"640\" h=\"360\" />\n"
    );
    for kind in [ExportKind::PowerPoint, ExportKind::Pdf] {
        let (folder, input) = with_model(&mixed, &box_model());
        std::fs::write(folder.path().join("assets/words.glb"), b"these are words, not a model").unwrap();
        std::fs::write(folder.path().join("assets/clip.mp4"), blue_clip()).unwrap();
        let (_dir, out) = target(&format!("talk.{}", kind.extension()));
        let notices = run_export(input, kind, &out).unwrap();
        let counted: Vec<&String> = notices.iter().filter(|notice| notice.contains("exported as")).collect();
        assert_eq!(counted, ["1 video was exported as a picture.", "1 model was exported as a picture."], "{kind:?}: {notices:?}");
        assert!(notices.iter().any(|notice| notice == "Slide 1: This file isn't a 3D model."), "{kind:?}: {notices:?}");
    }
}

#[test]
fn exports_say_how_many_recordings_became_their_last_screen() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("assets")).unwrap();
    std::fs::write(folder.path().join("assets/run.cast"), slides_terminal::make_test_cast(40, 6, &[(0.1, "o", "$ make\r\ndone\r\n")])).unwrap();
    std::fs::write(folder.path().join("assets/words.cast"), b"these are words, not a recording").unwrap();
    let one = "<Terminal src=\"assets/run.cast\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n";
    let broken = "<Terminal src=\"assets/words.cast\" x=\"900\" y=\"100\" w=\"640\" h=\"360\" />\n";
    for kind in [ExportKind::PowerPoint, ExportKind::Pdf] {
        let said = |source: String| {
            let input = ExportInput { source, files: Arc::new(FolderFiles::new(folder.path().to_path_buf())), talk_fonts: Vec::new() };
            let (_dir, out) = target(&format!("talk.{}", kind.extension()));
            run_export(input, kind, &out).unwrap()
        };
        let counted = |notices: &[String]| notices.iter().filter(|notice| notice.contains("exported as")).cloned().collect::<Vec<String>>();
        let notices = said(format!("# One\n\n{one}\n---\n\n# Two\n\n{one}{broken}"));
        assert_eq!(counted(&notices), ["2 terminal recordings were exported as their last screen."], "{kind:?}: {notices:?}");
        assert!(notices.iter().any(|notice| notice == "Slide 2: This file isn't a terminal recording."), "{kind:?}: {notices:?}");
        let notices = said(format!("# One\n\n{one}"));
        assert_eq!(counted(&notices), ["1 terminal recording was exported as its last screen."], "{kind:?}: {notices:?}");
        let notices = said(format!("# One\n\n{broken}"));
        assert!(counted(&notices).is_empty(), "{kind:?}: {notices:?}");
    }
    // From a pack, which holds a recording compressed, as one put on a slide and saved is.
    let talk = folder.path().join("talk");
    std::fs::create_dir_all(talk.join("assets")).unwrap();
    std::fs::write(talk.join("slides.md"), format!("# One\n\n{one}\n---\n\n# Two\n\n{one}")).unwrap();
    std::fs::copy(folder.path().join("assets/run.cast"), talk.join("assets/run.cast")).unwrap();
    let pack = folder.path().join("talk.sptx");
    slides_engine::pack_folder(&talk, &pack, "test").unwrap();
    for kind in [ExportKind::PowerPoint, ExportKind::Pdf] {
        let input = stagepack_studio::document::Document::open_packed(&pack, slides_engine::Fonts::bundled_only()).unwrap().export_input();
        let (_dir, out) = target(&format!("talk.{}", kind.extension()));
        let notices = run_export(input, kind, &out).unwrap();
        let counted: Vec<&String> = notices.iter().filter(|notice| notice.contains("exported as")).collect();
        assert_eq!(counted, ["2 terminal recordings were exported as their last screen."], "{kind:?}: {notices:?}");
        assert!(notices.iter().all(|notice| !notice.contains("couldn't be read")), "{kind:?}: {notices:?}");
    }
}

#[test]
fn exports_show_a_live_terminal_as_its_still() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("assets")).unwrap();
    std::fs::write(folder.path().join("assets/run.cast"), slides_terminal::make_test_cast(40, 6, &[(0.1, "o", "$ make\r\ndone\r\n")])).unwrap();
    let live = "<Terminal run=\"sh -c 'touch ran'\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n";
    let with_recording = "<Terminal run=\"sh -c 'touch ran'\" src=\"assets/run.cast\" x=\"900\" y=\"100\" w=\"640\" h=\"360\" />\n";
    let recording = "<Terminal src=\"assets/run.cast\" x=\"900\" y=\"600\" w=\"640\" h=\"360\" />\n";
    for kind in [ExportKind::PowerPoint, ExportKind::Pdf] {
        let said = |source: String| {
            let input = ExportInput { source, files: Arc::new(FolderFiles::new(folder.path().to_path_buf())), talk_fonts: Vec::new() };
            let (_dir, out) = target(&format!("talk.{}", kind.extension()));
            let notices = run_export(input, kind, &out).unwrap();
            assert!(std::fs::metadata(&out).unwrap().len() > 0);
            notices
        };
        let counted = |notices: &[String]| notices.iter().filter(|notice| notice.contains("shown as") || notice.contains("exported as")).cloned().collect::<Vec<String>>();
        let notices = said(format!("# One\n\n{live}{with_recording}"));
        assert_eq!(counted(&notices), ["2 live terminals are shown as their recording or a still."], "{kind:?}: {notices:?}");
        let notices = said(format!("# One\n\n{live}"));
        assert_eq!(counted(&notices), ["1 live terminal is shown as its recording or a still."], "{kind:?}: {notices:?}");
        // A recording alone is counted as it was, apart from them.
        let notices = said(format!("# One\n\n{live}{recording}"));
        assert_eq!(counted(&notices), ["1 terminal recording was exported as its last screen.", "1 live terminal is shown as its recording or a still."], "{kind:?}: {notices:?}");
        // One with a good recording and a command that can't run is still its recording.
        let bad = "<Terminal run=\"\" src=\"assets/run.cast\" x=\"100\" y=\"600\" w=\"640\" h=\"360\" />\n";
        let notices = said(format!("# One\n\n{bad}"));
        assert_eq!(counted(&notices), ["1 live terminal is shown as its recording or a still."], "{kind:?}: {notices:?}");
        // Nothing ran: no file was made in the talk's folder, or here.
        assert!(!folder.path().join("ran").exists());
        assert!(!std::path::Path::new("ran").exists());
    }
}

#[test]
fn exporting_a_web_page_says_it_is_a_picture() {
    let web = "<Web src=\"http://127.0.0.1:8765/\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n";
    for kind in [ExportKind::PowerPoint, ExportKind::Pdf] {
        let (_dir, out) = target(&format!("talk.{}", kind.extension()));
        let notices = run_export(input(&format!("# One\n\nWords.\n\n---\n\n# Two\n\n{web}")), kind, &out).unwrap();
        let said: Vec<&String> = notices.iter().filter(|notice| notice.contains("web page")).collect();
        assert_eq!(said, ["Slide 2's web page is a picture here; it's live only in the show."], "{kind:?}: {notices:?}");
    }
}

// Maps, which PowerPoint and PDF get as the still of their starting view.

/// A made-up square at 0, 0, as GeoJSON.
const SQUARE: &str = r#"{"type":"FeatureCollection","features":[{"type":"Feature","properties":{"name":"Lantern Square"},"geometry":{"type":"Polygon","coordinates":[[[-5,-5],[5,-5],[5,5],[-5,5],[-5,-5]]]}}]}"#;

/// A map of the square, starting at its middle, with a view a click goes on to.
const ONE_MAP: &str = "<Map src=\"assets/places.geojson\" center=\"0 0\" zoom=\"3\" views=\"40 40 6\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n";

/// A talk folder of `source`, holding the square as `assets/places.geojson`, and its export input.
fn with_map(source: &str) -> (tempfile::TempDir, ExportInput) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("assets")).unwrap();
    std::fs::write(folder.path().join("assets/places.geojson"), SQUARE).unwrap();
    let input = ExportInput { source: source.to_string(), files: Arc::new(FolderFiles::new(folder.path().to_path_buf())), talk_fonts: Vec::new() };
    (folder, input)
}

/// The still the first slide of `input`'s talk shows of its map, as the editor draws it.
fn map_still(input: &ExportInput) -> Arc<slides_engine::Pixmap> {
    let mut deck = slides_engine::Deck::open(Box::new(input.files.clone()), slides_engine::Fonts::bundled_only(), input.source.clone());
    let spec = deck.specs(0).iter().find(|spec| spec.map.is_some()).expect("the map has a layer").clone();
    spec.items
        .iter()
        .find_map(|item| match item {
            slides_engine::DisplayItem::Picture { pixmap, .. } => Some(pixmap.clone()),
            _ => None,
        })
        .expect("the map's still")
}

/// Whether two pictures' colours are the same, each channel within one.
fn same_colours(a: impl Iterator<Item = u8>, b: impl Iterator<Item = u8>) -> bool {
    let (a, b): (Vec<u8>, Vec<u8>) = (a.collect(), b.collect());
    a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= 1)
}

#[test]
fn a_map_exports_as_its_starting_view() {
    let source = format!("# Map\n\n{ONE_MAP}");
    let (_folder, input) = with_map(&source);
    let still = map_still(&input);
    let (w, h) = (still.width(), still.height());
    let rgb = || still.pixels().iter().flat_map(|pixel| {
        let pixel = pixel.demultiply();
        [pixel.red(), pixel.green(), pixel.blue()]
    });
    // The still is of the starting view: the square fills its middle, not the view a click goes to.
    let middle = still.pixel(w / 2, h / 2).unwrap().demultiply();
    let corner = still.pixel(2, 2).unwrap().demultiply();
    assert_ne!((middle.red(), middle.green(), middle.blue()), (corner.red(), corner.green(), corner.blue()), "the square shows");

    let (_dir, pdf) = target("talk.pdf");
    run_export(input, ExportKind::Pdf, &pdf).unwrap();
    let pdf = std::fs::read(&pdf).unwrap();
    assert!(holds(&pdf, b"/Subtype/Image"), "the still is a picture");
    let pictures: Vec<Vec<u8>> = pdf_streams(&pdf).into_iter().filter(|stream| stream.len() == (w * h * 3) as usize).collect();
    assert_eq!(pictures.len(), 1, "the still's {w} by {h} pixels");
    assert!(same_colours(pictures[0].iter().copied(), rgb()), "the PDF's picture is the slide's still");

    let (_folder, input) = with_map(&source);
    let (_dir, out) = target("talk.pptx");
    run_export(input, ExportKind::PowerPoint, &out).unwrap();
    let pictures = pptx_pictures(&out);
    assert_eq!(pictures.len(), 1);
    assert_eq!(pictures[0].dimensions(), (w, h));
    let pptx_rgb = pictures[0].pixels().flat_map(|pixel| [pixel.0[0], pixel.0[1], pixel.0[2]]);
    assert!(same_colours(pptx_rgb, rgb()), "PowerPoint's picture is the slide's still");
}

#[test]
fn a_map_with_no_src_is_not_counted_as_a_picture() {
    for kind in [ExportKind::PowerPoint, ExportKind::Pdf] {
        let said = |source: &str| {
            let (_folder, input) = with_map(source);
            let (_dir, out) = target(&format!("talk.{}", kind.extension()));
            run_export(input, kind, &out).unwrap()
        };
        let counted = |notices: &[String]| notices.iter().filter(|notice| notice.contains("exported as")).cloned().collect::<Vec<String>>();
        let notices = said("# Map\n\n<Map x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n");
        assert!(counted(&notices).is_empty(), "{kind:?}: {notices:?}");
        let notices = said(&format!("# Map\n\n{ONE_MAP}<Map x=\"900\" y=\"600\" w=\"640\" h=\"360\" />\n"));
        assert_eq!(counted(&notices), ["1 map was exported as a picture."], "{kind:?}: {notices:?}");
    }
}

#[test]
fn the_export_message_counts_maps_as_pictures() {
    let other = ONE_MAP.replace("x=\"100\" y=\"100\"", "x=\"900\" y=\"600\"");
    let three = format!("# Map\n\n{ONE_MAP}{other}\n---\n\n# Again\n\n{ONE_MAP}");
    for kind in [ExportKind::PowerPoint, ExportKind::Pdf] {
        let said = |source: &str| {
            let (_folder, input) = with_map(source);
            let (_dir, out) = target(&format!("talk.{}", kind.extension()));
            run_export(input, kind, &out).unwrap()
        };
        let counted = |notices: &[String]| notices.iter().filter(|notice| notice.contains("exported as")).cloned().collect::<Vec<String>>();
        let notices = said(&three);
        assert_eq!(counted(&notices), ["3 maps were exported as pictures."], "{kind:?}: {notices:?}");
        let notices = said(&format!("# Map\n\n{ONE_MAP}"));
        assert_eq!(counted(&notices), ["1 map was exported as a picture."], "{kind:?}: {notices:?}");
        let notices = said(TALK);
        assert!(counted(&notices).is_empty(), "{kind:?}: {notices:?}");
    }
}

// A map's background, which an export draws from the pack and the cache and never fetches.

/// The tiles of central Oslo at zooms 12 to 14, and their ancestors, as the engine keeps them.
fn oslo_tiles() -> Vec<u8> {
    std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../engine/tests/fixtures/basemap/area.pmtiles")).unwrap()
}

/// A map of the harbour with a light background that loads online, and a made-up square of data.
const ONLINE_MAP: &str = "<Map src=\"assets/places.geojson\" basemap=\"light\" online=\"true\" center=\"59.93 10.74\" zoom=\"13\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n";

/// A talk folder of `source`, holding a made-up square by the harbour and, if `packed`, the
/// tiles as `assets/basemap.pmtiles`; and its export input.
fn with_background(source: &str, packed: bool) -> (tempfile::TempDir, ExportInput) {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("assets")).unwrap();
    let ring = "[[10.734,59.924],[10.736,59.924],[10.736,59.926],[10.734,59.926],[10.734,59.924]]";
    let data = format!(r#"{{"type":"FeatureCollection","features":[{{"type":"Feature","properties":{{"name":"Pier Shed"}},"geometry":{{"type":"Polygon","coordinates":[{ring}]}}}}]}}"#);
    std::fs::write(folder.path().join("assets/places.geojson"), data).unwrap();
    if packed {
        std::fs::write(folder.path().join("assets/basemap.pmtiles"), oslo_tiles()).unwrap();
    }
    let input = ExportInput { source: source.to_string(), files: Arc::new(FolderFiles::new(folder.path().to_path_buf())), talk_fonts: Vec::new() };
    (folder, input)
}

/// Whether a still's pixels in `area` (x, y, w, h) aren't all one colour.
fn varies_in(still: &slides_engine::Pixmap, area: (u32, u32, u32, u32)) -> bool {
    let (x0, y0, w, h) = area;
    let first = still.pixel(x0, y0).unwrap();
    (y0..y0 + h).any(|y| (x0..x0 + w).any(|x| still.pixel(x, y).unwrap() != first))
}

/// The tests here share the engine's tile cache and the source's test hook.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A loopback source that counts what it's asked, with its tile template pointing back at itself,
/// so that a tile asked for anywhere reaches it; a scratch cache for tiles; and the app's fetcher
/// told to use both, as it is in a window whose talk has said yes. Nothing goes further than this
/// machine.
fn loopback_source() -> (server::Server, Arc<stagepack_studio::map_tiles::cache::DiskCache>, tempfile::TempDir) {
    let base: Arc<std::sync::OnceLock<String>> = Arc::new(std::sync::OnceLock::new());
    let server = server::Server::start({
        let base = base.clone();
        move |path| {
            if path == "/planet" {
                let template = format!("{}/planet/v1/{{z}}/{{x}}/{{y}}.pbf", base.get().unwrap());
                return server::ok(serde_json::to_vec(&serde_json::json!({ "tilejson": "3.0.0", "tiles": [template], "minzoom": 0, "maxzoom": 14 })).unwrap());
            }
            server::Reply::Fixed(404, Vec::new(), b"not here".to_vec())
        }
    });
    base.set(server.base.clone()).unwrap();
    stagepack_studio::map_tiles::source::set_tile_source_for_test(&server.url("/planet"));
    let scratch = tempfile::tempdir().unwrap();
    let cache = Arc::new(stagepack_studio::map_tiles::cache::DiskCache::in_folder(scratch.path().join("map-tiles"), 64 << 20));
    stagepack_studio::map_tiles::use_tiles_for_test(cache.clone());
    (server, cache, scratch)
}

/// Whether `still`'s pixels in `area` (x, y, w, h) are the same as `other`'s.
fn same_in(still: &slides_engine::Pixmap, other: &slides_engine::Pixmap, area: (u32, u32, u32, u32)) -> bool {
    let (x0, y0, w, h) = area;
    (y0..y0 + h).all(|y| (x0..x0 + w).all(|x| still.pixel(x, y) == other.pixel(x, y)))
}

#[test]
fn an_export_of_an_online_map_sends_nothing_and_keeps_its_attribution() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (server, _cache, _scratch) = loopback_source();
    // The map has no tiles anywhere: nothing packed, nothing cached. Its source is the counting
    // server, and the app's fetcher is there to ask it, as in a window whose talk said yes.
    let source = format!("# Map\n\n{ONLINE_MAP}");
    let (_folder, input) = with_background(&source, false);
    let still = map_still(&input);
    let (w, h) = (still.width(), still.height());
    // The attribution sits bottom-right, and differs from the same map with no background there.
    let strip = (w - 300, h - 24, 294, 18);
    let (_folder, none_input) = with_background(&source.replace("basemap=\"light\" ", ""), false);
    let bare = map_still(&none_input);
    assert!(!same_in(&still, &bare, strip), "the attribution is drawn, with no tiles");
    assert!(varies_in(&still, strip), "as text on its box");
    assert!(!varies_in(&bare, strip), "a map with no background has none");
    for kind in [ExportKind::Pdf, ExportKind::PowerPoint] {
        let (_folder, input) = with_background(&source, false);
        let (_dir, out) = target(&format!("talk.{}", kind.extension()));
        run_export(input, kind, &out).unwrap();
    }
    stagepack_studio::map_tiles::wait_tiles_idle_for_test();
    assert_eq!(server.hits.load(std::sync::atomic::Ordering::SeqCst), 0, "an export never asks the source for anything");
}

#[test]
fn an_export_draws_the_packed_background() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (server, _cache, _scratch) = loopback_source();
    let source = format!("# Map\n\n{ONLINE_MAP}");
    let (_folder, input) = with_background(&source, true);
    let still = map_still(&input);
    let (w, h) = (still.width(), still.height());
    // The same map with no tiles: the ground, the data and the attribution.
    let (_folder, unpacked_input) = with_background(&source, false);
    let unpacked = map_still(&unpacked_input);
    assert_eq!((unpacked.width(), unpacked.height()), (w, h));
    // The ground to the left of the data's square (which is by the middle), clear of the
    // attribution at the bottom right: water, roads and buildings are there only if packed.
    let ground = (8, 8, w / 4, h - 40);
    assert!(!varies_in(&unpacked, ground), "with no tiles the ground is flat");
    assert!(varies_in(&still, ground), "the packed tiles draw water, roads or buildings");
    assert!(!same_in(&still, &unpacked, ground), "and so differs from the unpacked map");
    let rgb = || still.pixels().iter().flat_map(|pixel| {
        let pixel = pixel.demultiply();
        [pixel.red(), pixel.green(), pixel.blue()]
    });
    let (_dir, pdf) = target("talk.pdf");
    run_export(input, ExportKind::Pdf, &pdf).unwrap();
    let pdf = std::fs::read(&pdf).unwrap();
    let pictures: Vec<Vec<u8>> = pdf_streams(&pdf).into_iter().filter(|stream| stream.len() == (w * h * 3) as usize).collect();
    assert_eq!(pictures.len(), 1, "the still's {w} by {h} pixels");
    assert!(same_colours(pictures[0].iter().copied(), rgb()), "the PDF's picture is the packed background");
    let (_folder, input) = with_background(&source, true);
    let (_dir, out) = target("talk.pptx");
    run_export(input, ExportKind::PowerPoint, &out).unwrap();
    let pictures = pptx_pictures(&out);
    assert_eq!(pictures.len(), 1);
    let pptx_rgb = pictures[0].pixels().flat_map(|pixel| [pixel.0[0], pixel.0[1], pixel.0[2]]);
    assert!(same_colours(pptx_rgb, rgb()), "PowerPoint's picture is the packed background");
    stagepack_studio::map_tiles::wait_tiles_idle_for_test();
    assert_eq!(server.hits.load(std::sync::atomic::Ordering::SeqCst), 0, "and nothing was fetched");
}

/// Cuts `fixtures/map/assets/basemap.pmtiles` from the engine's tiles: those a pack of the
/// example's map needs, so that it shows offline. Run by hand after the example's map changes:
/// `scripts/cargo-safe.sh test -p stagepack-studio --features test-hooks --test export -- --ignored cut_the_examples_background`.
#[test]
#[ignore = "writes fixtures/map/assets/basemap.pmtiles from the engine's tiles"]
fn cut_the_examples_background() {
    let example = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/map");
    let source = std::fs::read_to_string(example.join("slides.md")).unwrap();
    let mut deck = slides_engine::Deck::open(Box::new(FolderFiles::new(example.clone())), slides_engine::Fonts::bundled_only(), source);
    // Only what the example's views need at a pixel a slide unit, a zoom either side, and every
    // ancestor: the fuller pack the person gets from Pack for travel is more than an example needs.
    let mut wanted = std::collections::BTreeSet::new();
    for map in stagepack_studio::map_tiles::pack::background_maps(&mut deck) {
        let files = deck.talk_files();
        let start = slides_engine::map_starting_view(&map, files);
        for view in std::iter::once(start).chain(map.views.iter().copied()) {
            // The boxes Pack for travel and check hold the view to need: the ground square for a
            // tilted one, the box grown by half for a flat one.
            let view = view.cleaned();
            let zoom = slides_engine::tile_zoom(view.zoom, 1.0);
            let room = (f64::from(map.rect.w), f64::from(map.rect.h));
            for z in zoom.saturating_sub(1)..=(zoom + 1).min(slides_engine::MAP_MOST_TILE_ZOOM) {
                for mut tile in slides_engine::view_tiles_box(view, room, z).tiles() {
                    while wanted.insert(tile) {
                        match tile.parent() {
                            Some(parent) => tile = parent,
                            None => break,
                        }
                    }
                }
            }
        }
    }
    let wanted: Vec<_> = wanted.into_iter().collect();
    let all = slides_engine::MemoryFiles::new(vec![(slides_engine::MAP_TILES_FILE.to_string(), oslo_tiles().into())]);
    let engine = slides_engine::PackedTiles::open(&all, slides_engine::MAP_TILES_FILE).unwrap();
    let mut kept: Vec<(slides_engine::TileId, Vec<u8>)> = wanted.iter().filter_map(|&id| engine.tile(id).map(|bytes| (id, bytes))).collect();
    kept.sort_by_key(|(id, _)| id.hilbert());
    let mut out = Vec::new();
    slides_engine::write_pmtiles(&mut kept.into_iter(), slides_engine::MAP_ATTRIBUTION, &mut out).unwrap();
    std::fs::write(example.join("assets/basemap.pmtiles"), &out).unwrap();
    eprintln!("{} of the {} tiles wanted, {} bytes", wanted.iter().filter(|&&id| engine.covers(id)).count(), wanted.len(), out.len());
}

// Tilted maps, drawn flat where this computer can't draw 3D.

/// The square's map, tilted.
const TILTED_MAP: &str = "<Map src=\"assets/places.geojson\" center=\"0 0\" zoom=\"3\" tilt=\"45\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n";

/// Runs alone with the app's drawer having no adapter, as a computer that can't draw 3D.
fn drawing_no_3d() -> DrawingModels {
    use slides_model::{Drawer, DrawerOptions};
    let alone = DrawingModels(MODELS_ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    let drawer = Drawer::start_with(DrawerOptions { no_adapter: true, ..DrawerOptions::default() });
    let began = std::time::Instant::now();
    loop {
        if let Some(ready) = drawer.ready() {
            assert!(ready.is_err(), "no adapter, so it can't draw");
            break;
        }
        assert!(began.elapsed() < std::time::Duration::from_secs(60), "the drawer never said whether it can draw");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if let Some(old) = stagepack_studio::model_view::use_drawer(drawer) {
        assert!(old.join().unwrap(), "the drawer before let go of its device");
    }
    alone
}

#[test]
fn a_tilted_map_exported_with_no_3d_is_flat_and_says_so() {
    let _alone = drawing_no_3d();
    let two = format!("# Map\n\n{TILTED_MAP}\n---\n\n# Again\n\n{TILTED_MAP}{}", ONE_MAP.replace("x=\"100\" y=\"100\"", "x=\"900\" y=\"600\""));
    let one = format!("# Map\n\n{TILTED_MAP}{}", ONE_MAP.replace("x=\"100\" y=\"100\"", "x=\"900\" y=\"600\""));
    let flat_only = format!("# Map\n\n{ONE_MAP}");
    for kind in [ExportKind::PowerPoint, ExportKind::Pdf] {
        let said = |source: &str| {
            let (_folder, input) = with_map(source);
            let (_dir, out) = target(&format!("talk.{}", kind.extension()));
            run_export(input, kind, &out).unwrap()
        };
        let flat = |notices: &[String]| notices.iter().filter(|notice| notice.contains("exported flat")).cloned().collect::<Vec<String>>();
        let notices = said(&one);
        assert_eq!(flat(&notices), ["1 tilted map was exported flat, as this computer can't draw 3D."], "{kind:?}: {notices:?}");
        assert!(notices.iter().any(|notice| notice == "2 maps were exported as pictures."), "{kind:?}: {notices:?}");
        let notices = said(&two);
        assert_eq!(flat(&notices), ["2 tilted maps were exported flat, as this computer can't draw 3D."], "{kind:?}: {notices:?}");
        let notices = said(&flat_only);
        assert!(flat(&notices).is_empty(), "a flat map isn't counted: {notices:?}");
        assert!(notices.iter().all(|notice| !notice.contains("tilt")), "{notices:?}");
    }
}

#[test]
fn a_tilted_export_sends_nothing() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let _alone = drawing_no_3d();
    let (server, _cache, _scratch) = loopback_source();
    let source = format!("# Map\n\n{}", ONLINE_MAP.replace("zoom=\"13\"", "zoom=\"13\" tilt=\"60\" turn=\"-35\""));
    for kind in [ExportKind::Pdf, ExportKind::PowerPoint] {
        let (_folder, input) = with_background(&source, false);
        let (_dir, out) = target(&format!("talk.{}", kind.extension()));
        let notices = run_export(input, kind, &out).unwrap();
        assert!(notices.iter().any(|notice| notice == "1 tilted map was exported flat, as this computer can't draw 3D."), "{notices:?}");
    }
    stagepack_studio::map_tiles::wait_tiles_idle_for_test();
    assert_eq!(server.hits.load(std::sync::atomic::Ordering::SeqCst), 0, "a tilted export never asks the source for anything");
}

#[test]
fn the_export_message_counts_text_boxes_as_pictures() {
    let slide = |n: u32| format!("# Slide {n}\n\nUses <Box fill=\"#ff0000\" padding=\"4\">AGPL</Box> here.\n");
    let three = ["", &slide(1), "\n---\n\n", &slide(2), "\n---\n\n", &slide(3)].concat().trim_start().to_string();
    let (_dir, out) = target("talk.pptx");
    let notices = run_export(input(&three), ExportKind::PowerPoint, &out).unwrap();
    assert!(notices.iter().any(|n| n == "3 text boxes with a component in their text were exported as pictures."), "{notices:?}");

    let one = slide(1);
    let notices = run_export(input(&one), ExportKind::PowerPoint, &out).unwrap();
    assert!(notices.iter().any(|n| n == "1 text box with a component in its text was exported as a picture."), "{notices:?}");

    let (_dir, pdf) = target("talk.pdf");
    let notices = run_export(input(&three), ExportKind::Pdf, &pdf).unwrap();
    assert!(!notices.iter().any(|n| n.contains("text box")), "{notices:?}");

    // A plain talk says nothing of them.
    let notices = run_export(input("# One\n\nPlain words.\n"), ExportKind::PowerPoint, &out).unwrap();
    assert!(!notices.iter().any(|n| n.contains("text box")), "{notices:?}");
}
