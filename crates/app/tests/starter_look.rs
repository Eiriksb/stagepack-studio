//! Pictures of each slide of the starter talk, for the owner to look at: run with `-- --ignored`
//! and `STARTER_LOOK_OUT` naming the folder to write them to, with the compiler bundle.

#[path = "support/starter.rs"]
mod starter;

#[test]
#[ignore = "writes pictures for the owner's look check; needs the compiler bundle and STARTER_LOOK_OUT"]
fn starter_slides_as_pictures() {
    let out = std::path::PathBuf::from(std::env::var_os("STARTER_LOOK_OUT").expect("STARTER_LOOK_OUT names a folder for the pictures"));
    assert!(starter::bundled(), "the starter set needs building: set STUDIO_BUNDLE");
    std::fs::create_dir_all(&out).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let talk = starter::starter_talk(dir.path());
    starter::always_build(dir.path(), &talk);
    let path = talk.to_str().unwrap();

    // Checking builds the components, and says nothing is wrong.
    let output = starter::run(&["check", path], dir.path());
    let said = |output: &std::process::Output| format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.status.code(), Some(0), "{}", said(&output));

    let outline = starter::run(&["outline", path, "--json"], dir.path());
    let slides: serde_json::Value = serde_json::from_slice(&outline.stdout).unwrap();
    let count = slides.as_array().unwrap().len();
    for slide in 1..=count {
        let file = out.join(format!("starter-{slide}.png"));
        let output = starter::run(&["picture", path, &slide.to_string(), "--out", file.to_str().unwrap()], dir.path());
        assert_eq!(output.status.code(), Some(0), "{}", said(&output));
        eprintln!("{}", file.display());
    }
}
