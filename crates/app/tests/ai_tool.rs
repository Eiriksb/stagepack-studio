//! The commands that use a talk without a window, run as the built program.

use std::path::Path;
use std::process::{Command, Output};

#[path = "support/starter.rs"]
mod starter;

/// Runs the program with `args`, its folders for data, cache and settings inside `home`, and no
/// display to open a window on.
fn run(args: &[&str], home: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_stagepack-studio"))
        .args(args)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("the program runs")
}

/// [`run`] with one more environment variable.
fn run_with(args: &[&str], home: &Path, name: &str, value: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_stagepack-studio"))
        .args(args)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env(name, value)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .output()
        .expect("the program runs")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A talk of three slides: a title, a two-column slide with one click, a hidden one with notes.
fn scratch_talk(dir: &Path) -> std::path::PathBuf {
    let talk = dir.join("talk");
    std::fs::create_dir_all(&talk).unwrap();
    let slides = "---\nlayout: title\n---\n\n# Hello there\n\n---\nlayout: two-columns\n---\n\n# Two sides\n\nleft words\n\n<Region name=\"right\" />\n\n<Box x=\"100\" y=\"300\" w=\"300\" h=\"100\" click=\"1\" fill=\"#ff0000\" />\n\n---\nhidden: true\n---\n\n# Spare\n\n<Notes>\nsay this\n</Notes>\n";
    std::fs::write(talk.join("slides.md"), slides).unwrap();
    talk
}

#[test]
fn outline_lists_each_slide() {
    let dir = tempfile::tempdir().unwrap();
    let talk = scratch_talk(dir.path());
    let talk = talk.to_str().unwrap();
    let output = run(&["outline", talk], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let printed = text(&output.stdout);
    let lines: Vec<&str> = printed.lines().collect();
    assert_eq!(lines.len(), 3, "{printed}");
    assert!(lines[0].starts_with("1. ") && lines[0].contains("Hello there"), "{printed}");
    assert!(lines[1].starts_with("2. ") && lines[1].contains("1 click)"), "{printed}");
    assert!(lines[2].starts_with("3. ") && lines[2].contains("notes") && lines[2].ends_with(", hidden)"), "{printed}");

    let output = run(&["outline", talk, "--json"], dir.path());
    assert_eq!(output.status.code(), Some(0));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let slides = json.as_array().unwrap();
    let steps: Vec<u64> = slides.iter().map(|slide| slide["steps"].as_u64().unwrap()).collect();
    let hidden: Vec<bool> = slides.iter().map(|slide| slide["hidden"].as_bool().unwrap()).collect();
    assert_eq!(steps, [0, 1, 0]);
    assert_eq!(hidden, [false, false, true]);
    assert_eq!(slides[0]["layout"], "title");
    assert_eq!(slides[2]["notes"], true);
}

#[test]
fn long_text_is_cut_and_clicks_are_counted() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("talk");
    std::fs::create_dir_all(&talk).unwrap();
    let long = "word ".repeat(40);
    std::fs::write(talk.join("slides.md"), format!("# {long}\n\n<Box x=\"100\" y=\"100\" w=\"300\" h=\"100\" click=\"1\" fill=\"#ff0000\" />\n\n<Box x=\"100\" y=\"300\" w=\"300\" h=\"100\" click=\"2\" fill=\"#00ff00\" />\n")).unwrap();
    let output = run(&["outline", talk.to_str().unwrap(), "--json"], dir.path());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let words = json[0]["first_words"].as_str().unwrap();
    assert_eq!(words.chars().count(), 81, "{words}");
    assert!(words.ends_with('…'));
    assert_eq!(json[0]["steps"], 2);
    let output = run(&["outline", talk.to_str().unwrap()], dir.path());
    assert!(text(&output.stdout).contains("2 clicks)"));
}

#[test]
fn a_path_that_isnt_a_talk_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let empty = root.join("empty");
    std::fs::create_dir(&empty).unwrap();
    let bad_text = root.join("bad text");
    std::fs::create_dir(&bad_text).unwrap();
    std::fs::write(bad_text.join("slides.md"), [0xff, 0xfe]).unwrap();
    let random = root.join("x.sptx");
    std::fs::write(&random, (0..2000u32).map(|n| (n.wrapping_mul(2654435761) >> 7) as u8).collect::<Vec<u8>>()).unwrap();
    let paths = [root.join("missing"), empty, bad_text, random, root.join("a path with a space")];
    for path in paths {
        let output = run(&["outline", path.to_str().unwrap()], root);
        let (out, err) = (text(&output.stdout), text(&output.stderr));
        assert_eq!(output.status.code(), Some(2), "{path:?}: {err}");
        assert_eq!(out, "", "{path:?}");
        assert_eq!(err.lines().count(), 1, "{path:?}: {err}");
        assert!(!err.contains("panicked"), "{path:?}: {err}");
    }
}

#[test]
fn a_command_opens_no_window() {
    let dir = tempfile::tempdir().unwrap();
    let talk = scratch_talk(dir.path());
    let output = run(&["outline", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(!dir.path().join("data").join("stagepack-studio").exists());
    assert!(!dir.path().join(".local/share/stagepack-studio").exists());
}

#[test]
fn help_names_every_command() {
    let dir = tempfile::tempdir().unwrap();
    for word in ["help", "--help", "-h"] {
        let output = run(&[word], dir.path());
        assert_eq!(output.status.code(), Some(0));
        let printed = text(&output.stdout);
        for name in ["describe", "check", "outline", "picture", "guide", "mcp"] {
            assert!(printed.contains(name), "{word}: {printed}");
        }
    }
    let output = run(&["outline", "somewhere", "--frobnicate"], dir.path());
    assert_eq!(output.status.code(), Some(2));
    assert!(text(&output.stderr).contains("--frobnicate"));
    assert_eq!(text(&output.stdout), "");
}

const SCORE_SOURCE: &str = include_str!("../../components/tests/fixtures/v1/score.rs");
const SCORE_BUILD: &[u8] = include_bytes!("../../components/tests/fixtures/v1/score.wasm");

fn names(json: &serde_json::Value, key: &str) -> Vec<String> {
    json[key].as_array().unwrap().iter().map(|item| item["name"].as_str().unwrap().to_string()).collect()
}

#[test]
fn describe_without_a_talk_lists_every_built_in() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["describe", "--json"], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let tags = json["tags"].as_array().unwrap();
    for tag in ["Shape", "Box", "Icon", "Picture", "Video", "Model", "Terminal", "Web", "Chart"] {
        let found = tags.iter().find(|entry| entry["tag"] == tag).unwrap_or_else(|| panic!("no {tag}"));
        assert_eq!(found["built_in"], true);
    }
    let video = tags.iter().find(|entry| entry["tag"] == "Video").unwrap();
    let settings = video["settings"].as_array().unwrap();
    let src = settings.iter().find(|item| item["name"] == "src").unwrap();
    assert_eq!(src["needed"], true);
    assert!(src["meaning"].as_str().unwrap().len() > 10);
    assert!(settings.iter().any(|item| item["name"] == "loop" && item["label"] == "Loop"));
    for tag in tags {
        for item in tag["settings"].as_array().unwrap() {
            assert!(item["meaning"].as_str().is_some_and(|said| !said.is_empty()), "{tag}: {item}");
        }
    }

    let layouts = json["layouts"].as_array().unwrap();
    let named: Vec<&str> = layouts.iter().map(|layout| layout["name"].as_str().unwrap()).collect();
    assert_eq!(named, ["title", "content", "two-columns", "section", "blank"]);
    assert_eq!(layouts[2]["regions"], serde_json::json!(["title", "left", "right"]));
    assert_eq!(layouts[2]["main"], "left");

    assert_eq!(names(&json, "placement"), ["x", "y", "w", "h", "rotate", "click", "enter", "align", "id", "layer"]);
    let enter = json["placement"].as_array().unwrap().iter().find(|item| item["name"] == "enter").unwrap();
    assert_eq!(enter["values"], serde_json::json!(["appear", "fade", "fly-up"]));
    assert!(names(&json, "slide_settings").contains(&"transition".to_string()));
    assert!(names(&json, "talk_settings").contains(&"color.background".to_string()));
    for key in ["table.lines", "table.line", "table.header"] {
        let item = json["talk_settings"].as_array().unwrap().iter().find(|item| item["name"] == key).unwrap_or_else(|| panic!("{key}"));
        assert!(item["meaning"].as_str().is_some_and(|said| said.contains("table")), "{key}: {item}");
    }
}

#[test]
fn describe_as_text_has_a_heading_per_part() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["describe"], dir.path());
    assert_eq!(output.status.code(), Some(0));
    let printed = text(&output.stdout);
    for heading in ["Layouts\n", "Talk settings\n", "Slide settings\n", "Placement", "Tags\n"] {
        assert!(printed.contains(heading), "{heading}\n{printed}");
    }
    assert!(printed.contains("src (file, needed) — The video to play"), "{printed}");
}

#[test]
fn describe_with_a_talk_adds_its_components() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("talk");
    std::fs::create_dir_all(talk.join("components")).unwrap();
    std::fs::write(talk.join("slides.md"), "# One\n").unwrap();
    std::fs::write(talk.join("components/score.rs"), SCORE_SOURCE).unwrap();
    let compile: stagepack_studio::builds::Compile = std::sync::Arc::new(|_: &str, _: &str| Ok(SCORE_BUILD.to_vec()));
    let built = stagepack_studio::builds::build_components(&talk, &compile);
    assert_eq!(built.built, ["Score"], "{:?}", built.problems);

    let output = run(&["describe", talk.to_str().unwrap(), "--json"], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let score = json["tags"].as_array().unwrap().iter().find(|entry| entry["tag"] == "Score").expect("Score is listed");
    assert_eq!(score["built_in"], false);
    let settings: Vec<&str> = score["settings"].as_array().unwrap().iter().map(|item| item["name"].as_str().unwrap()).collect();
    assert_eq!(settings, ["team", "points", "colour"]);
    assert!(score["settings"][0]["meaning"].is_null());

    let none = run(&["describe", "--json"], dir.path());
    let json: serde_json::Value = serde_json::from_slice(&none.stdout).unwrap();
    assert!(json["tags"].as_array().unwrap().iter().all(|entry| entry["tag"] != "Score"));
}

#[test]
fn only_a_file_is_needed_and_the_rest_have_defaults() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["describe", "--json"], dir.path());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let setting = |tag: &str, name: &str| {
        let tag = json["tags"].as_array().unwrap().iter().find(|entry| entry["tag"] == tag).unwrap();
        tag["settings"].as_array().unwrap().iter().find(|item| item["name"] == name).unwrap().clone()
    };
    for (tag, name) in [("Box", "radius"), ("Shape", "outline-width")] {
        let item = setting(tag, name);
        assert_eq!(item["needed"], false, "{tag} {name}");
        assert_eq!(item["default"], "0", "{tag} {name}");
    }
    assert_eq!(setting("Video", "src")["needed"], true);
    assert!(setting("Video", "src")["default"].is_null());
    assert_eq!(setting("Chart", "kind")["default"], "bar");
    assert_eq!(setting("Chart", "labels")["needed"], false);

    // Left out, they lay out without a notice.
    let talk = dir.path().join("talk");
    std::fs::create_dir_all(&talk).unwrap();
    std::fs::write(talk.join("slides.md"), "# One\n\n<Box />\n\n<Shape />\n").unwrap();
    let mut open = stagepack_studio::ai_tool::open_talk(&talk).unwrap();
    assert!(open.deck.notices_whole(0).is_empty(), "{:?}", open.deck.notices_whole(0));
}

/// A talk of three slides where slide 2 names a picture that isn't there and slide 3 a video
/// that is a text file.
fn talk_with_two_problems(dir: &Path) -> std::path::PathBuf {
    let talk = dir.join("broken");
    std::fs::create_dir_all(talk.join("assets")).unwrap();
    std::fs::write(talk.join("assets/clip.mp4"), "this is not a video\n").unwrap();
    std::fs::write(
        talk.join("slides.md"),
        "# Fine\n\n---\n\n# Gone\n\n<Picture src=\"assets/missing.png\" x=\"100\" y=\"300\" w=\"300\" h=\"200\" />\n\n---\n\n# Clip\n\n<Video src=\"assets/clip.mp4\" x=\"100\" y=\"300\" w=\"300\" h=\"200\" />\n",
    )
    .unwrap();
    talk
}

#[test]
fn check_says_each_problem_by_slide() {
    let dir = tempfile::tempdir().unwrap();
    let talk = talk_with_two_problems(dir.path());
    let path = talk.to_str().unwrap();

    // What the engine says of those slides, taken from it.
    let mut open = stagepack_studio::ai_tool::open_talk(&talk).unwrap();
    let picture = open.deck.notices_whole(1);
    let video = stagepack_studio::ai_tool::slide_problems(&mut open, 2);
    assert_eq!(picture.len(), 1, "{picture:?}");
    assert!(video.iter().any(|said| said == "This file isn't a video."), "{video:?}");

    let output = run(&["check", path], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let printed = text(&output.stdout);
    assert!(printed.contains(&format!("Slide 2: {}", picture[0])), "{printed}");
    assert!(printed.contains("Slide 3: This file isn't a video."), "{printed}");
    assert!(!printed.contains("Slide 1:"), "{printed}");
    assert_eq!(printed.lines().last(), Some("2 problems on 2 slides."), "{printed}");

    let output = run(&["check", path, "--json"], dir.path());
    assert_eq!(output.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let slides = json["slides"].as_array().unwrap();
    let numbers: Vec<u64> = slides.iter().map(|slide| slide["slide"].as_u64().unwrap()).collect();
    assert_eq!(numbers, [2, 3]);
    assert_eq!(slides[0]["hidden"], false);
    assert_eq!(slides[0]["problems"][0], picture[0].as_str());
    assert_eq!(json["talk"], serde_json::json!([]));

    let clean = scratch_talk(dir.path());
    let output = run(&["check", clean.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stdout));
    assert_eq!(text(&output.stdout), "No problems found.\n");
}

#[test]
fn check_says_when_text_runs_past_its_region() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("talk");
    std::fs::create_dir_all(&talk).unwrap();
    let slides = "---\nlayout: two-columns\nregion.left: y=900 h=100\n---\n\n# Too much\n\n<Region name=\"left\" />\n\nOne one one\n\nTwo two two\n\nThree three three\n\nFour four four\n\nFive five five\n";
    std::fs::write(talk.join("slides.md"), slides).unwrap();

    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let printed = text(&output.stdout);
    assert!(printed.contains("Slide 1: The text in region left runs "), "{printed}");
    assert!(printed.contains(" units past its height."), "{printed}");
}

#[test]
fn check_says_when_text_is_covered() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("talk");
    std::fs::create_dir_all(&talk).unwrap();
    let slides = "# Hidden title\n\n<Box fill=\"#336699\" x=\"0\" y=\"0\" w=\"1920\" h=\"1080\" />\n";
    std::fs::write(talk.join("slides.md"), slides).unwrap();

    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let printed = text(&output.stdout);
    assert!(printed.contains("Slide 1: Region title's text is under the Box at 0, 0."), "{printed}");
}

#[cfg(unix)]
#[test]
fn a_link_out_of_the_talk_is_a_complaint() {
    let dir = tempfile::tempdir().unwrap();
    let outside = dir.path().join("outside.png");
    std::fs::write(&outside, "OUTSIDE-SECRET-BYTES").unwrap();
    let talk = dir.path().join("linked");
    std::fs::create_dir_all(talk.join("assets")).unwrap();
    std::os::unix::fs::symlink(&outside, talk.join("assets/x.png")).unwrap();
    std::fs::write(talk.join("slides.md"), "# One\n\n<Picture src=\"assets/x.png\" x=\"100\" y=\"100\" w=\"300\" h=\"200\" />\n").unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stdout));
    let printed = text(&output.stdout);
    assert!(printed.contains("Slide 1: "), "{printed}");
    assert!(!printed.contains("OUTSIDE-SECRET"), "{printed}");
    assert!(!text(&output.stderr).contains("OUTSIDE-SECRET"));
}

fn components_fixture(into: &Path) -> std::path::PathBuf {
    fn copy(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                copy(&entry.path(), &to.join(entry.file_name()));
            } else {
                std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
            }
        }
    }
    let talk = into.join("components-talk");
    copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/components"), &talk);
    let _ = std::fs::remove_dir_all(talk.join("build"));
    talk
}

#[test]
fn builds_only_where_always_built() {
    let dir = tempfile::tempdir().unwrap();
    let talk = components_fixture(dir.path());
    let path = talk.to_str().unwrap();

    // No permission: the unbuilt components are reported, and nothing is built.
    let output = run(&["check", path], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stdout));
    let printed = text(&output.stdout);
    assert!(printed.contains("needs building"), "{printed}");
    assert!(!talk.join("build").exists());

    // The owner has said this folder is always built, in the app's own file.
    let kept = dir.path().join("data/stagepack-studio");
    std::fs::create_dir_all(&kept).unwrap();
    let canonical = talk.canonicalize().unwrap();
    std::fs::write(kept.join("build-permissions.json"), serde_json::json!({ "always_build": [canonical] }).to_string()).unwrap();

    // A packed copy of the talk never builds, permission or not.
    let packed = dir.path().join("components.sptx");
    slides_engine::pack_folder(&talk, &packed, "test").unwrap();
    let output = run(&["check", packed.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stdout));
    assert!(!talk.join("build").exists());

    // The folder is built only where this copy of the app has its compiler, as the app finds it.
    let bundled = std::env::var_os("STUDIO_BUNDLE").is_some() && slides_components::Bundle::find().is_some();
    if !bundled {
        eprintln!("skipping the permitted build: no compiler bundle (set STUDIO_BUNDLE)");
        let output = run(&["check", path], dir.path());
        assert_eq!(output.status.code(), Some(1), "{}", text(&output.stdout));
        assert!(!talk.join("build").exists());
        return;
    }
    let output = run(&["check", path], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}{}", text(&output.stdout), text(&output.stderr));
    assert!(talk.join("build").is_dir());
}

#[test]
fn a_big_talk_is_checked_quickly() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("big");
    std::fs::create_dir_all(&talk).unwrap();
    let mut slides = String::new();
    for n in 1..=300 {
        if n > 1 {
            slides.push_str("\n---\n\n");
        }
        slides.push_str(&format!(
            "# Slide {n}\n\nSome words on slide {n}, enough to wrap onto a second line of the slide.\n\n<Box x=\"100\" y=\"500\" w=\"300\" h=\"100\" fill=\"#336699\" />\n\n<Chart kind=\"bar\" labels=\"A,B,C\" values=\"3,5,2\" x=\"600\" y=\"300\" w=\"500\" h=\"300\" />\n"
        ));
    }
    std::fs::write(talk.join("slides.md"), slides).unwrap();
    let started = std::time::Instant::now();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    let took = started.elapsed();
    assert!(took < std::time::Duration::from_secs(10), "took {took:?}");
    assert!(output.status.code().is_some_and(|code| code <= 1), "{}", text(&output.stderr));
    eprintln!("checked 300 slides in {took:?}: {}", text(&output.stdout).lines().last().unwrap_or(""));
}

#[test]
fn a_slide_that_cant_be_read_says_so_once() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("deep");
    std::fs::create_dir_all(&talk).unwrap();
    let deep = ">".repeat(100);
    std::fs::write(talk.join("slides.md"), format!("# Fine\n\n---\n\n{deep} too deep\n")).unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stdout));
    let printed = text(&output.stdout);
    assert_eq!(printed.matches("nested too deeply").count(), 1, "{printed}");
    assert!(printed.contains("Slide 2: "), "{printed}");
    assert_eq!(printed.lines().last(), Some("1 problem on 1 slide."), "{printed}");
}

#[test]
fn no_compiler_is_said_as_the_window_says_it() {
    let dir = tempfile::tempdir().unwrap();
    let talk = components_fixture(dir.path());
    let nowhere = dir.path().join("no-bundle");
    let output = run_with(&["check", talk.to_str().unwrap()], dir.path(), "STUDIO_BUNDLE", &nowhere);
    assert_eq!(output.status.code(), Some(1));
    let printed = text(&output.stdout);
    assert!(printed.contains("This copy of the app has no compiler, so components can't be built.\n"), "{printed}");
    assert!(!printed.contains("need building to show"), "{printed}");
    assert!(printed.lines().last().unwrap().ends_with(" and in the talk."), "{printed}");
    assert!(!talk.join("build").exists());
}

#[test]
fn the_summary_names_where_the_problems_are() {
    use stagepack_studio::ai_tool::{Checked, SlideProblems, check_text};
    let slide = |slide: usize, many: usize| SlideProblems { slide, hidden: false, problems: vec!["x".to_string(); many] };
    let said = |slides: Vec<SlideProblems>, talk: usize| {
        let checked = Checked { slides, talk: vec!["y".to_string(); talk] };
        check_text(&checked).lines().last().unwrap().to_string()
    };
    assert_eq!(said(vec![], 0), "No problems found.");
    assert_eq!(said(vec![], 1), "1 problem in the talk.");
    assert_eq!(said(vec![], 3), "3 problems in the talk.");
    assert_eq!(said(vec![slide(2, 1)], 0), "1 problem on 1 slide.");
    assert_eq!(said(vec![slide(2, 2), slide(5, 1)], 0), "3 problems on 2 slides.");
    assert_eq!(said(vec![slide(2, 2), slide(5, 1)], 1), "4 problems on 2 slides and in the talk.");
    assert_eq!(said(vec![slide(2, 1)], 1), "2 problems on 1 slide and in the talk.");
}

/// A talk folder with `slides.md` set to `source`, on a white background.
fn picture_talk(dir: &Path, source: &str) -> std::path::PathBuf {
    let talk = dir.join("pictured");
    std::fs::create_dir_all(talk.join("assets")).unwrap();
    std::fs::write(talk.join("slides.md"), format!("---\nbackground: \"#ffffff\"\n---\n\n{source}")).unwrap();
    talk
}

fn pixel(png: &[u8], x: u32, y: u32) -> [u8; 3] {
    let image = image::load_from_memory(png).unwrap().to_rgb8();
    image.get_pixel(x, y).0
}

#[test]
fn a_picture_is_the_slide_at_its_step() {
    let dir = tempfile::tempdir().unwrap();
    let talk = picture_talk(dir.path(), "<Shape kind=\"rect\" fill=\"#ff0000\" x=\"0\" y=\"0\" w=\"1920\" h=\"1080\" click=\"1\" />\n");
    let talk = talk.to_str().unwrap();
    let out = dir.path().join("out.png");
    let out_text = out.to_str().unwrap();
    let output = run(&["picture", talk, "1", "--step", "0", "--out", out_text], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}{}", text(&output.stderr), text(&output.stdout));
    let png = std::fs::read(&out).unwrap();
    assert_eq!(pixel(&png, 960, 540), [255, 255, 255]);
    assert!(text(&output.stdout).contains("Slide 1, click 0 of 1, written to"), "{}", text(&output.stdout));

    for args in [vec!["picture", talk, "1", "--step", "1", "--out", out_text], vec!["picture", talk, "1", "--out", out_text]] {
        let output = run(&args, dir.path());
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        assert_eq!(pixel(&std::fs::read(&out).unwrap(), 960, 540), [255, 0, 0]);
    }
    let output = run(&["picture", talk, "1", "--width", "640", "--out", out_text], dir.path());
    assert_eq!(output.status.code(), Some(0));
    let image = image::load_from_memory(&std::fs::read(&out).unwrap()).unwrap();
    assert_eq!((image.width(), image.height()), (640, 360));
    assert_eq!(pixel(&std::fs::read(&out).unwrap(), 320, 180), [255, 0, 0]);
}

#[test]
fn bad_numbers_are_said_plainly() {
    let dir = tempfile::tempdir().unwrap();
    let talk = picture_talk(dir.path(), "<Shape kind=\"rect\" fill=\"#ff0000\" x=\"0\" y=\"0\" w=\"1920\" h=\"1080\" click=\"1\" />\n");
    let talk = talk.to_str().unwrap();
    let out = dir.path().join("none.png");
    let out_text = out.to_str().unwrap();
    for extra in [vec!["0"], vec!["99"], vec!["1", "--step", "5"], vec!["1", "--width", "10"], vec!["1", "--width", "100000"]] {
        let mut args = vec!["picture", talk];
        args.extend(extra.iter());
        args.extend(["--out", out_text]);
        let output = run(&args, dir.path());
        assert_eq!(output.status.code(), Some(2), "{extra:?}");
        let said = text(&output.stderr);
        assert_eq!(said.trim_end().lines().count(), 1, "{extra:?}: {said}");
        assert_eq!(text(&output.stdout), "");
        assert!(!out.exists(), "{extra:?}");
    }
    let output = run(&["picture", talk, "99", "--out", out_text], dir.path());
    assert!(text(&output.stderr).contains("This talk has 1 slide, so there's no slide 99."), "{}", text(&output.stderr));
}

/// A still, one flat colour, as PNG bytes.
fn flat_png(colour: [u8; 3]) -> Vec<u8> {
    let image = image::RgbImage::from_pixel(64, 36, image::Rgb(colour));
    let mut bytes = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png).unwrap();
    bytes
}

#[test]
fn a_slide_with_a_big_video_is_drawn_from_its_still() {
    let dir = tempfile::tempdir().unwrap();
    let talk = picture_talk(dir.path(), "<Video src=\"assets/big.mp4\" poster=\"assets/still.png\" x=\"480\" y=\"270\" w=\"960\" h=\"540\" />\n");
    std::fs::write(talk.join("assets/still.png"), flat_png([0, 0, 255])).unwrap();
    let big = std::fs::File::create(talk.join("assets/big.mp4")).unwrap();
    big.set_len(400 * 1024 * 1024).unwrap();
    drop(big);
    let out = dir.path().join("out.png");
    let output = run_with(&["picture", talk.to_str().unwrap(), "1", "--out", out.to_str().unwrap()], dir.path(), "STUDIO_REPORT_PEAK", Path::new("1"));
    let said = text(&output.stderr);
    assert!(output.status.code() == Some(0) || output.status.code() == Some(1), "{said}");
    assert_eq!(pixel(&std::fs::read(&out).unwrap(), 960, 540), [0, 0, 255], "{said}{}", text(&output.stdout));
    let peak: u64 = said
        .lines()
        .find_map(|line| line.strip_prefix("peak memory "))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|kilobytes| kilobytes.parse().ok())
        .unwrap_or_else(|| panic!("no peak reported: {said}"));
    assert!(peak < 256 * 1024, "the picture took {peak} kB at its peak");
}

#[test]
fn models_and_recordings_are_drawn() {
    let dir = tempfile::tempdir().unwrap();
    let talk = picture_talk(
        dir.path(),
        "<Model src=\"assets/box.glb\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n\n<Terminal src=\"assets/run.cast\" x=\"1000\" y=\"500\" w=\"640\" h=\"360\" />\n",
    );
    std::fs::write(talk.join("assets/box.glb"), slides_model::make_test_glb(slides_model::MadeGlb::Boxes)).unwrap();
    std::fs::write(talk.join("assets/run.cast"), slides_terminal::make_demo_cast()).unwrap();
    let out = dir.path().join("out.png");
    let output = run(&["picture", talk.to_str().unwrap(), "1", "--out", out.to_str().unwrap()], dir.path());
    assert!(output.status.code() == Some(0) || output.status.code() == Some(1), "{}", text(&output.stderr));
    let image = image::load_from_memory(&std::fs::read(&out).unwrap()).unwrap().to_rgb8();
    let differs = |x0: u32, y0: u32, x1: u32, y1: u32| (y0..y1).any(|y| (x0..x1).any(|x| image.get_pixel(x, y).0 != [255, 255, 255]));
    assert!(differs(1000, 500, 1640, 860), "the recording's box is blank");
    // The model's box shows at least its plain panel, if the drawer found no device; with one it's drawn.
    assert!(differs(100, 100, 740, 460), "the model's box is blank");
}

/// The guide, as the program has it.
const GUIDE: &str = include_str!("../../../docs/guide/writing-talks-for-ai.md");

#[test]
fn guide_prints_the_guide() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["guide"], dir.path());
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(text(&output.stdout), GUIDE);
}

#[test]
fn the_guide_names_every_built_in() {
    for tag in slides_engine::builtin_registry().names() {
        assert!(GUIDE.contains(&format!("<{tag}")), "the guide never shows <{tag}");
    }
}

/// The fenced blocks marked `markdown` in `guide`, each the text between its fences. A fence is
/// as long as the one that closes it.
fn markdown_examples(guide: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut lines = guide.lines();
    while let Some(line) = lines.next() {
        let marks = line.chars().take_while(|c| *c == '`' || *c == '~').count();
        if marks < 3 || line[marks..].trim() != "markdown" {
            continue;
        }
        let fence: String = line[..marks].to_string();
        let mut body = String::new();
        for next in lines.by_ref() {
            if next.starts_with(&fence) && next.trim_end() == fence {
                break;
            }
            body.push_str(next);
            body.push('\n');
        }
        found.push(body);
    }
    found
}

#[test]
fn every_example_in_the_guide_checks_clean() {
    let dir = tempfile::tempdir().unwrap();
    let examples = markdown_examples(GUIDE);
    assert!(examples.len() >= 15, "only {} examples found", examples.len());
    for (n, example) in examples.iter().enumerate() {
        let talk = dir.path().join(format!("example{n}"));
        std::fs::create_dir_all(talk.join("assets")).unwrap();
        std::fs::write(talk.join("slides.md"), example).unwrap();
        std::fs::write(talk.join("assets/photo.png"), flat_png([200, 120, 40])).unwrap();
        std::fs::write(talk.join("assets/studio.png"), flat_png([40, 120, 200])).unwrap();
        std::fs::write(talk.join("assets/run.cast"), slides_terminal::make_demo_cast()).unwrap();
        std::fs::write(talk.join("assets/sales.csv"), "Quarter,Sales\nQ1,120\nQ2,180\nQ3,150\nQ4,240\n").unwrap();
        for name in ["fields.geojson", "walk.gpx", "stops.csv", "stops.style.json", "basemap.pmtiles"] {
            std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/map/assets").join(name), talk.join("assets").join(name)).unwrap();
        }
        std::fs::write(talk.join("assets/box.glb"), slides_model::make_test_glb(slides_model::MadeGlb::Boxes)).unwrap();
        std::fs::write(talk.join("assets/clip.mp4"), slides_video::make_test_video(64, 36, 3, 10, |_| [255, 0, 0, 255].repeat(64 * 36))).unwrap();
        let output = run(&["check", talk.to_str().unwrap()], dir.path());
        assert_eq!(output.status.code(), Some(0), "example {n} has problems:\n{example}\n{}{}", text(&output.stdout), text(&output.stderr));
    }
}

#[test]
fn clicks_in_the_guide_are_as_the_program_reads_them() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("talk");
    std::fs::create_dir_all(&talk).unwrap();
    let write = |source: &str| std::fs::write(talk.join("slides.md"), source).unwrap();
    // `each` on a tag is a complaint.
    write("# A\n\n<Box click=\"each\" x=\"1\" y=\"1\" w=\"9\" h=\"9\" />\n");
    let said = text(&run(&["check", talk.to_str().unwrap()], dir.path()).stdout);
    assert!(said.contains("isn't a whole number from 1 to 999"), "{said}");
    // A tag with no place ignores its click, and says nothing.
    write("# A\n\n<Shape click=\"2\" fill=\"#ff0000\" />\n");
    let output = run(&["outline", talk.to_str().unwrap()], dir.path());
    assert!(!text(&output.stdout).contains("click"), "{}", text(&output.stdout));
    assert_eq!(run(&["check", talk.to_str().unwrap()], dir.path()).status.code(), Some(0));
    // Steps run to the highest click used.
    write("# A\n\n<Box click=\"3\" x=\"1\" y=\"1\" w=\"9\" h=\"9\" />\n");
    assert!(text(&run(&["outline", talk.to_str().unwrap()], dir.path()).stdout).contains("3 clicks"));
}

#[test]
fn check_marks_a_hidden_slide() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("hid");
    std::fs::create_dir_all(&talk).unwrap();
    std::fs::write(talk.join("slides.md"), "# Fine\n\n---\nhidden: true\n---\n\n# Gone\n\n<Picture src=\"assets/missing.png\" x=\"100\" y=\"100\" w=\"300\" h=\"200\" />\n").unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stdout).starts_with("Slide 2 (hidden): "), "{}", text(&output.stdout));
}

#[test]
fn a_picture_is_never_written_over_a_file_that_isnt_one() {
    let dir = tempfile::tempdir().unwrap();
    let talk = picture_talk(dir.path(), "# Hi\n");
    let talk_text = talk.to_str().unwrap();
    let before = std::fs::read(talk.join("slides.md")).unwrap();
    let over = talk.join("slides.md");
    let output = run(&["picture", talk_text, "1", "--out", over.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(2), "{}", text(&output.stdout));
    assert_eq!(std::fs::read(&over).unwrap(), before);
    assert_eq!(text(&output.stderr).trim_end().lines().count(), 1);
    // A .png name over a file that isn't a PNG.
    let fake = dir.path().join("notes.PNG");
    std::fs::write(&fake, "my notes").unwrap();
    let output = run(&["picture", talk_text, "1", "--out", fake.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(std::fs::read_to_string(&fake).unwrap(), "my notes");
    // Not a .png name.
    let text_file = dir.path().join("x.txt");
    let output = run(&["picture", talk_text, "1", "--out", text_file.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(2));
    assert!(!text_file.exists());
    // A picture of a picture is fine, as is a new .PNG.
    let again = dir.path().join("again.PNG");
    for _ in 0..2 {
        let output = run(&["picture", talk_text, "1", "--out", again.to_str().unwrap()], dir.path());
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    }
}

#[test]
fn a_picture_of_a_model_ends_cleanly_and_soon() {
    let dir = tempfile::tempdir().unwrap();
    let talk = picture_talk(dir.path(), "<Model src=\"assets/box.glb\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n");
    std::fs::write(talk.join("assets/box.glb"), slides_model::make_test_glb(slides_model::MadeGlb::Boxes)).unwrap();
    let out = dir.path().join("out.png");
    let started = std::time::Instant::now();
    let output = run(&["picture", talk.to_str().unwrap(), "1", "--out", out.to_str().unwrap()], dir.path());
    assert!(matches!(output.status.code(), Some(0 | 1)), "{:?} {}", output.status, text(&output.stderr));
    assert!(started.elapsed() < std::time::Duration::from_secs(20), "{:?}", started.elapsed());
}

#[test]
fn describe_names_run_cols_rows() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["describe", "--json"], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let tags = json["tags"].as_array().unwrap();
    let terminal = tags.iter().find(|entry| entry["tag"] == "Terminal").unwrap();
    let settings = terminal["settings"].as_array().unwrap();
    let setting = |name: &str| settings.iter().find(|item| item["name"] == name).unwrap_or_else(|| panic!("no {name}: {settings:?}"));
    for name in ["src", "run", "cols", "rows"] {
        assert!(setting(name)["meaning"].as_str().is_some_and(|said| said.len() > 10), "{name}");
        // Either of `src` and `run` will do, so neither is needed alone.
        assert_eq!(setting(name)["needed"], false, "{name}");
    }
    let run_said = setting("run")["meaning"].as_str().unwrap();
    assert!(run_said.contains("never runs") && run_said.contains("asked first"), "{run_said}");
    assert!(setting("cols")["meaning"].as_str().unwrap().contains("500"));
    assert!(setting("rows")["meaning"].as_str().unwrap().contains("200"));
}

#[test]
fn nothing_runs_from_the_ai_tool() {
    let dir = tempfile::tempdir().unwrap();
    let talk = picture_talk(
        dir.path(),
        "<Terminal run=\"sh -c 'touch ran'\" src=\"assets/run.cast\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n\n<Terminal run=\"sh -c 'touch ran'\" x=\"1000\" y=\"100\" w=\"640\" h=\"360\" />\n",
    );
    std::fs::write(talk.join("assets/run.cast"), slides_terminal::make_demo_cast()).unwrap();
    let talk_text = talk.to_str().unwrap();
    let out = dir.path().join("out.png");
    for args in [vec!["check", talk_text], vec!["outline", talk_text], vec!["describe", talk_text], vec!["picture", talk_text, "1", "--out", out.to_str().unwrap()]] {
        let output = run(&args, dir.path());
        assert_eq!(output.status.code(), Some(0), "{args:?}: {}{}", text(&output.stdout), text(&output.stderr));
    }
    // Nothing ran, in the talk's folder, the working folder or the home folder.
    for folder in [talk.as_path(), dir.path(), Path::new(".")] {
        assert!(!folder.join("ran").exists(), "something ran in {folder:?}");
    }
    // A command that can't be read is said, and not run either.
    std::fs::write(talk.join("slides.md"), "# Hi\n\n<Terminal run=\"\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n\n<Terminal x=\"1000\" y=\"100\" w=\"640\" h=\"360\" />\n\n<Terminal run=\"bash\" cols=\"501\" x=\"100\" y=\"500\" w=\"640\" h=\"360\" />\n").unwrap();
    let output = run(&["check", talk_text], dir.path());
    assert_eq!(output.status.code(), Some(1));
    let said = text(&output.stdout);
    assert!(said.contains("This terminal has no recording and no command to run."), "{said}");
    assert!(said.contains("A terminal can be 1 to 500 columns and 1 to 200 rows."), "{said}");
    assert!(said.contains("The command to run is empty."), "{said}");
    assert!(!talk.join("ran").exists());
    // A good recording with a bad command still plays, and check says what's wrong with the command.
    std::fs::write(talk.join("slides.md"), "# Hi\n\n<Terminal run=\"\" src=\"assets/run.cast\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n").unwrap();
    let output = run(&["check", talk_text], dir.path());
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stdout).contains("The command to run is empty."), "{}", text(&output.stdout));
}

#[test]
fn describe_lists_the_button() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["describe", "--json"], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let button = json["tags"].as_array().unwrap().iter().find(|entry| entry["tag"] == "Button").expect("Button is listed");
    assert_eq!(button["built_in"], true);
    let settings = button["settings"].as_array().unwrap();
    let setting = |name: &str| settings.iter().find(|item| item["name"] == name).unwrap_or_else(|| panic!("no {name}")).clone();
    assert_eq!(setting("label")["needed"], true);
    assert_eq!(setting("look")["choices"], serde_json::json!(["primary", "secondary", "quiet"]));
    assert_eq!(setting("look")["needed"], false);
    for name in ["run", "in", "do", "on", "value", "step"] {
        assert_eq!(setting(name)["needed"], false, "{name}");
    }
    assert!(settings.iter().all(|item| item["name"] != "id"), "an id is a place's: {settings:?}");
    let placement: Vec<&str> = json["placement"].as_array().unwrap().iter().map(|item| item["name"].as_str().unwrap()).collect();
    assert!(placement.contains(&"id"), "{placement:?}");
}

#[test]
fn check_reports_what_a_button_names_that_isnt_there() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("buttons");
    std::fs::create_dir_all(&talk).unwrap();
    let slide = concat!(
        "# Buttons\n\n",
        "<Box x=\"900\" y=\"0\" click=\"2\">\n\nLater\n\n</Box>\n\n",
        "<Button label=\"Type\" run=\"ls\" in=\"t\" x=\"0\" y=\"0\" w=\"300\" h=\"80\" />\n\n",
        "<Button label=\"Act\" do=\"next\" on=\"m\" x=\"0\" y=\"200\" w=\"300\" h=\"80\" />\n\n",
        "<Button label=\"Jump\" step=\"9\" x=\"0\" y=\"400\" w=\"300\" h=\"80\" />\n\n",
        "<Button label=\"Fine\" step=\"2\" x=\"0\" y=\"600\" w=\"300\" h=\"80\" />\n",
    );
    std::fs::write(talk.join("slides.md"), slide).unwrap();
    let output = run(&["check", talk.to_str().unwrap(), "--json"], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["slides"],
        serde_json::json!([{
            "slide": 1,
            "hidden": false,
            "problems": [
                "This button's `in` names no live terminal on this slide.",
                "This button's `on` names nothing it can act on.",
                "This button's step is past the slide's last click.",
            ],
        }])
    );
}

#[test]
fn check_lists_a_map_whose_file_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("mapped");
    std::fs::create_dir_all(talk.join("assets")).unwrap();
    let places = r#"{"type":"Feature","properties":{"name":"Hilltop"},"geometry":{"type":"Point","coordinates":[10.0,59.0]}}"#;
    std::fs::write(talk.join("assets/places.geojson"), places).unwrap();
    let slide = "# A map\n\n<Map src=\"assets/places.geojson; assets/routes.gpx\" x=\"0\" y=\"200\" w=\"960\" h=\"540\" />\n";
    std::fs::write(talk.join("slides.md"), slide).unwrap();
    let output = run(&["check", talk.to_str().unwrap(), "--json"], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        json["slides"],
        serde_json::json!([{
            "slide": 1,
            "hidden": false,
            "problems": ["assets/routes.gpx is outside the talk, so this map can't show it."],
        }])
    );
}

#[test]
fn describe_lists_map_among_the_built_ins() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["describe", "--json"], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let tags = json["tags"].as_array().unwrap();
    let order: Vec<&str> = tags.iter().filter(|entry| entry["built_in"] == true).map(|entry| entry["tag"].as_str().unwrap()).collect();
    assert_eq!(order, ["Shape", "Box", "Icon", "Picture", "Video", "Model", "Map", "Terminal", "Web", "Chart", "Button"]);
    let map = tags.iter().find(|entry| entry["tag"] == "Map").expect("Map is listed");
    assert_eq!(map["takes_content"], false);
    let settings = map["settings"].as_array().unwrap();
    let setting = |name: &str| settings.iter().find(|item| item["name"] == name).unwrap_or_else(|| panic!("no {name}")).clone();
    assert_eq!(setting("src")["needed"], true);
    assert_eq!(setting("basemap")["choices"], serde_json::json!(["streets", "light", "dark", "none"]));
    assert_eq!(setting("fill")["kind"], "colour");
    assert_eq!(setting("line")["kind"], "colour");
    for name in ["center", "zoom", "tilt", "turn", "views", "basemap", "online", "fill", "line", "width", "point-size", "label", "height"] {
        assert_eq!(setting(name)["needed"], false, "{name}");
        assert!(setting(name)["meaning"].as_str().is_some_and(|said| said.len() > 10), "{name}");
    }
}

#[test]
fn the_map_example_checks_clean_with_its_background_packed() {
    let dir = tempfile::tempdir().unwrap();
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/map");
    std::fs::create_dir_all(dir.path().join("talk/assets")).unwrap();
    std::fs::copy(example.join("slides.md"), dir.path().join("talk/slides.md")).unwrap();
    for entry in std::fs::read_dir(example.join("assets")).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), dir.path().join("talk/assets").join(entry.file_name())).unwrap();
    }
    let talk = dir.path().join("talk");
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}{}", text(&output.stdout), text(&output.stderr));
    assert!(text(&output.stdout).contains("No problems found."), "{}", text(&output.stdout));
    // With the background's tiles gone, it says the show would need the internet.
    std::fs::remove_file(talk.join("assets/basemap.pmtiles")).unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert!(text(&output.stdout).contains("This map's background isn't packed, so the show needs the internet for it. Pack for travel to take it along."), "{}", text(&output.stdout));
}

#[test]
fn the_map_example_checks_clean_with_its_3d_slide_packed() {
    let dir = tempfile::tempdir().unwrap();
    let talk = example_talk(dir.path(), |slides| slides.to_string());
    let slides = std::fs::read_to_string(talk.join("slides.md")).unwrap();
    assert!(slides.contains("# The farm in 3D"), "the example has its 3D slide");
    assert!(slides.contains("tilt=\"45\"") && slides.contains("turn=\"-35\""), "the 3D slide is tilted and turned");
    // Two tilted views, far apart, to fly between by hand.
    let tag = slides.lines().find(|line| line.contains("id=\"farm3d\"")).expect("the 3D slide's map");
    let views = tag.split("views=\"").nth(1).and_then(|rest| rest.split('"').next()).expect("the 3D slide has views");
    let views: Vec<Vec<f64>> = views.split(';').map(|view| view.split_whitespace().map(|n| n.parse().unwrap()).collect()).collect();
    assert_eq!(views.len(), 2, "{views:?}");
    assert!(views.iter().all(|view| view.len() == 5 && view[4] > 0.0), "each view is tilted: {views:?}");
    assert!((views[0][0] - views[1][0]).abs() + (views[0][1] - views[1][1]).abs() > 0.03, "the views are far apart: {views:?}");
    assert!(slides.contains("assets/buildings.geojson"), "the 3D slide shows the buildings");
    let buildings = std::fs::read_to_string(talk.join("assets/buildings.geojson")).unwrap();
    assert!(buildings.matches("\"height\"").count() >= 12, "about a dozen buildings, each with a height");
    assert!(talk.join("assets/buildings.style.json").exists());
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}{}", text(&output.stdout), text(&output.stderr));
    assert!(text(&output.stdout).contains("No problems found."), "{}", text(&output.stdout));
}

/// The example's talk, copied into `dir/talk`, its map's tag changed by `edit`.
fn example_talk(dir: &Path, edit: impl Fn(&str) -> String) -> std::path::PathBuf {
    let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/map");
    std::fs::create_dir_all(dir.join("talk/assets")).unwrap();
    let slides = std::fs::read_to_string(example.join("slides.md")).unwrap();
    std::fs::write(dir.join("talk/slides.md"), edit(&slides)).unwrap();
    for entry in std::fs::read_dir(example.join("assets")).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), dir.join("talk/assets").join(entry.file_name())).unwrap();
    }
    dir.join("talk")
}

#[test]
fn check_says_a_tilted_map_whose_ground_isnt_packed_isnt_packed() {
    let dir = tempfile::tempdir().unwrap();
    let isnt_packed = "This map's background isn't packed, so the show needs the internet for it. Pack for travel to take it along.";
    // Flat, the example's pack covers it. Tilted, its ground square is three times as wide, which
    // the pack doesn't reach.
    let flat = example_talk(dir.path(), str::to_string);
    let output = run(&["check", flat.to_str().unwrap()], dir.path());
    assert!(!text(&output.stdout).contains(isnt_packed), "{}", text(&output.stdout));
    let tilted = example_talk(&dir.path().join("tilted"), |slides| slides.replace("zoom=\"13.6\"", "zoom=\"13.6\" tilt=\"45\""));
    let output = run(&["check", tilted.to_str().unwrap()], dir.path());
    assert!(text(&output.stdout).contains(isnt_packed), "{}", text(&output.stdout));
}

#[test]
fn a_tilted_map_says_nothing_of_tilt() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("talk");
    std::fs::create_dir_all(talk.join("assets")).unwrap();
    let places = r#"{"type":"Feature","properties":{"name":"Hilltop"},"geometry":{"type":"Point","coordinates":[10.0,59.0]}}"#;
    std::fs::write(talk.join("assets/places.geojson"), places).unwrap();
    let slide = "# A map\n\n<Map src=\"assets/places.geojson\" center=\"59 10\" zoom=\"12\" tilt=\"45\" views=\"59 10 13 20 60\" x=\"0\" y=\"200\" w=\"960\" h=\"540\" />\n";
    std::fs::write(talk.join("slides.md"), slide).unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}{}", text(&output.stdout), text(&output.stderr));
    assert!(text(&output.stdout).contains("No problems found."), "{}", text(&output.stdout));
    assert!(!text(&output.stdout).to_lowercase().contains("tilt"), "{}", text(&output.stdout));
}

const OWN_COLOUR: &str = "A colour of your own, as #rrggbb, or #rrggbbaa to see through it, named for tags, <Text> and components to use by its name; muted, panel, ok, warn and no have colours of their own until set.";

#[test]
fn describe_lists_the_talks_own_colours() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["describe", "--json"], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let own = json["talk_settings"].as_array().unwrap().iter().find(|item| item["name"] == "color.NAME").expect("color.NAME");
    assert_eq!(own["meaning"], OWN_COLOUR);
    let printed = text(&run(&["describe"], dir.path()).stdout);
    assert!(printed.contains(&format!("  color.NAME — {OWN_COLOUR}\n")), "{printed}");
}

#[test]
fn check_names_a_colour_it_cant_read() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("colours");
    std::fs::create_dir_all(&talk).unwrap();
    let slides = concat!(
        "---\ncolor.brand: blue-ish\ncolor.ok: #00ff00\n---\n\n# Colours\n\n",
        "<Box x=\"0\" y=\"0\" w=\"100\" h=\"100\" fill=\"mutd\" outline=\"muted\" />\n\n",
        "Words in <Text color=\"brandd\">a colour</Text> and <Text color=\"ok\">another</Text>\n",
    );
    std::fs::write(talk.join("slides.md"), slides).unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let printed = text(&output.stdout);
    assert!(printed.contains("Slide 1: color.brand \"blue-ish\" isn't a colour; use #rrggbb, or #rrggbbaa to see through it.\n"), "{printed}");
    assert!(printed.contains("Slide 1: \"mutd\" isn't a colour or one of the talk's colour names.\n"), "{printed}");
    assert!(printed.contains("Slide 1: \"brandd\" isn't a colour or one of the talk's colour names.\n"), "{printed}");
    assert!(!printed.contains("\"muted\"") && !printed.contains("\"ok\""), "{printed}");
    assert_eq!(printed.lines().last(), Some("3 problems on 1 slide."), "{printed}");

    // Once the talk sets the colour, the name is one it knows.
    std::fs::write(talk.join("slides.md"), "---\ncolor.brand: #112233\n---\n\n# Colours\n\n<Box x=\"0\" y=\"0\" w=\"100\" h=\"100\" fill=\"brand\" outline=\"panel\" />\n").unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(text(&output.stdout), "No problems found.\n");
}

#[test]
fn check_names_a_table_colour_it_cant_read() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("tables");
    std::fs::create_dir_all(&talk).unwrap();
    std::fs::write(talk.join("slides.md"), "---\ntable.line: nope\ntable.header: muted\n---\n\n# Tables\n\n| A | B |\n|---|---|\n| 1 | 2 |\n").unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let printed = text(&output.stdout);
    assert!(printed.contains("Slide 1: \"nope\" isn't a colour or one of the talk's colour names.\n"), "{printed}");
    assert!(!printed.contains("muted"), "{printed}");
    assert_eq!(printed.lines().last(), Some("1 problem on 1 slide."), "{printed}");
}

#[test]
fn check_names_a_colour_key_that_isnt_a_colour_name() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("keys");
    std::fs::create_dir_all(&talk).unwrap();
    let slides = "---\ncolor.Brand: #112233\ncolor.red: #ff0000\ncolor.accent: #2563eb\ncolor.brand-2: #445566\n---\n\n# Keys\n\n---\ncolor.Other: #000000\n---\n\n# Not the first\n";
    std::fs::write(talk.join("slides.md"), slides).unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let printed = text(&output.stdout);
    assert!(printed.contains("Slide 1: color.Brand isn't a colour name; use lower-case letters, digits and -.\n"), "{printed}");
    assert!(printed.contains("Slide 1: color.red isn't a colour name; use lower-case letters, digits and -.\n"), "{printed}");
    assert!(!printed.contains("color.accent") && !printed.contains("color.brand-2") && !printed.contains("color.Other"), "{printed}");
    assert_eq!(printed.lines().last(), Some("2 problems on 1 slide."), "{printed}");
}

#[test]
fn the_starter_talk_checks_clean() {
    let dir = tempfile::tempdir().unwrap();
    let talk = starter::starter_talk(dir.path());
    if !starter::bundled() {
        eprintln!("skipping the starter talk: no compiler bundle (set STUDIO_BUNDLE)");
        return;
    }
    starter::always_build(dir.path(), &talk);
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}{}", text(&output.stdout), text(&output.stderr));
    assert_eq!(text(&output.stdout), "No problems found.\n");
}

#[test]
fn the_outline_leaves_out_the_marks_of_a_component_in_a_line() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("talk");
    std::fs::create_dir_all(&talk).unwrap();
    std::fs::write(talk.join("slides.md"), "# Hello <Chip>big</Chip> there\n").unwrap();
    let output = run(&["outline", talk.to_str().unwrap(), "--json"], dir.path());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json[0]["first_words"], "Hello big there");
}

#[test]
fn see_through_colours_are_no_problem() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("see-through");
    std::fs::create_dir_all(&talk).unwrap();
    let check = |slides: &str| {
        std::fs::write(talk.join("slides.md"), slides).unwrap();
        text(&run(&["check", talk.to_str().unwrap()], dir.path()).stdout)
    };
    let printed = check("---\ncolor.shade: #0e1114cc\n---\n\n# Glass\n\n<Box x=\"0\" y=\"0\" w=\"100\" h=\"100\" fill=\"shade\" />\n");
    assert_eq!(printed, "No problems found.\n");
    let printed = check("# Glass\n\n<Text color=\"#ff000080\">tinted</Text>\n");
    assert_eq!(printed, "No problems found.\n");
    let printed = check("---\ncolor.background: #0e111480\n---\n\n# Glass\n");
    assert!(printed.contains("Slide 1: color.background can't be see-through; its last two digits are ignored.\n"), "{printed}");
    let printed = check("---\ncolor.panel: #12\n---\n\n# Glass\n");
    assert!(printed.contains("Slide 1: color.panel \"#12\" isn't a colour; use #rrggbb, or #rrggbbaa to see through it.\n"), "{printed}");
}

#[test]
fn fill_to_without_fill_is_a_problem() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("fades");
    std::fs::create_dir_all(&talk).unwrap();
    let slides = "# Fades\n\n<Box x=\"0\" y=\"0\" w=\"100\" h=\"100\" fill-to=\"#ffffff\" />\n\n<Box x=\"0\" y=\"0\" w=\"100\" h=\"100\" fill=\"#000000\" fill-to=\"nope\" />\n";
    std::fs::write(talk.join("slides.md"), slides).unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    let printed = text(&output.stdout);
    assert!(printed.contains("Slide 1: fill-to needs a fill to start from.\n"), "{printed}");
    assert!(printed.contains("Slide 1: \"nope\" isn't a colour or one of the talk's colour names.\n"), "{printed}");
    assert_eq!(printed.lines().last(), Some("2 problems on 1 slide."), "{printed}");
}

#[test]
fn a_box_colour_that_names_none_is_a_problem() {
    let dir = tempfile::tempdir().unwrap();
    let talk = dir.path().join("boxwords");
    std::fs::create_dir_all(&talk).unwrap();
    std::fs::write(talk.join("slides.md"), "# Words\n\n<Box x=\"0\" y=\"0\" w=\"100\" h=\"100\" color=\"nope\">\n\nCaption\n\n</Box>\n").unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1), "{}", text(&output.stderr));
    let printed = text(&output.stdout);
    assert!(printed.contains("Slide 1: \"nope\" isn't a colour or one of the talk's colour names.\n"), "{printed}");
}

#[test]
fn describe_lists_web_with_its_settings() {
    let dir = tempfile::tempdir().unwrap();
    let output = run(&["describe", "--json"], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let web = json["tags"].as_array().unwrap().iter().find(|entry| entry["tag"] == "Web").expect("Web is listed");
    assert_eq!(web["built_in"], true);
    assert_eq!(web["takes_content"], false);
    let settings = web["settings"].as_array().unwrap();
    let setting = |name: &str| settings.iter().find(|item| item["name"] == name).unwrap_or_else(|| panic!("no {name}")).clone();
    assert_eq!(setting("src")["needed"], true);
    for name in ["run", "stop", "wait", "poster"] {
        assert_eq!(setting(name)["needed"], false, "{name}");
    }
    assert!(setting("stop")["meaning"].as_str().unwrap().contains("asked first"));
    for name in ["src", "run", "stop", "wait", "poster"] {
        assert!(setting(name)["meaning"].as_str().is_some_and(|said| said.len() > 10), "{name}");
    }
}

#[test]
fn check_reports_a_web_without_a_poster_and_a_bad_src() {
    let dir = tempfile::tempdir().unwrap();
    let talk = picture_talk(
        dir.path(),
        "<Web src=\"http://127.0.0.1:8765/\" run=\"make up\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n\n<Web src=\"https://example.org/\" x=\"1000\" y=\"100\" w=\"640\" h=\"360\" />\n\n<Web x=\"100\" y=\"600\" w=\"640\" h=\"360\" />\n",
    );
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1));
    let said = text(&output.stdout);
    assert!(said.contains("A <Web> with a run needs a poster: it shows until the page answers, and in exports."), "{said}");
    assert!(said.contains("A web page's src must be an http or https address on this computer (localhost, 127.0.0.1 or [::1]), not https://example.org/."), "{said}");
    assert!(said.contains("A <Web> has no src, so it shows nothing."), "{said}");
    // A good one is no problem.
    std::fs::write(talk.join("slides.md"), "# Hi\n\n<Web src=\"http://localhost:3000/\" x=\"100\" y=\"400\" w=\"640\" h=\"360\" />\n").unwrap();
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stdout));
}

#[test]
fn check_reports_a_web_run_or_stop_that_cant_be_run() {
    let dir = tempfile::tempdir().unwrap();
    let talk = picture_talk(
        dir.path(),
        "<Web src=\"http://127.0.0.1:8765/\" run='sh -c \"unclosed' poster=\"still.png\" x=\"100\" y=\"100\" w=\"640\" h=\"360\" />\n\n---\n\n<Web src=\"http://127.0.0.1:8766/\" stop='make \"down' x=\"100\" y=\"600\" w=\"640\" h=\"360\" />\n",
    );
    let output = run(&["check", talk.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(1));
    let said = text(&output.stdout);
    assert!(said.contains("Slide 1: The command to run has a quote that isn't closed."), "{said}");
    assert!(said.contains("Slide 2: The stop command has a quote that isn't closed."), "{said}");
}

#[test]
fn picture_of_a_web_slide_draws_the_card() {
    let dir = tempfile::tempdir().unwrap();
    let talk = picture_talk(dir.path(), "<Web src=\"http://127.0.0.1:8765/\" x=\"0\" y=\"0\" w=\"1920\" h=\"1080\" />\n");
    let out = dir.path().join("out.png");
    let output = run(&["picture", talk.to_str().unwrap(), "1", "--out", out.to_str().unwrap()], dir.path());
    assert_eq!(output.status.code(), Some(0), "{}{}", text(&output.stderr), text(&output.stdout));
    let png = std::fs::read(&out).unwrap();
    let image = image::load_from_memory(&png).unwrap().to_rgb8();
    // The slide is white, and the card is not: its box is not left blank.
    let marked = image.pixels().filter(|pixel| pixel.0 != [255, 255, 255]).count();
    assert!(marked > 1000, "{marked} pixels differ from the slide's white");
    let first = image.get_pixel(0, 0).0;
    assert!(image.pixels().any(|pixel| pixel.0 != first));
}
