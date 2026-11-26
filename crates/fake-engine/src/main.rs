//! A stand-in for `docker` and `podman`, for tests. It never runs a container: it keeps a record
//! of what it was asked in `$FAKE_ENGINE_STATE` and `$FAKE_ENGINE_LOG`, and `exec` runs the
//! program on the host in the folder that `run` was given as the mount's source.
//!
//! A setting is read from `$FAKE_ENGINE_<NAME>`, or else from the file `fake-engine-<name>`
//! (lower case) beside this program, so that a test can copy the program to its own folder, as
//! `docker`, and give that copy its own settings without touching the shared environment.
//! The settings are VERSION (printed by `version`; default 29.0.0), VERSION_MS (how long `version`
//! takes, as an engine that is still starting does), DOWN (set: the engine isn't running) and BUILD_MS (how long `build` takes) and LINGER (set: leaves a child holding the output for 10 s),
//! SAVE_MS (how long `save` waits halfway through its output), BUILD_SAYS (what `build` prints
//! last on its error output before it fails), BUILD_TAGS_FIRST (set: `build` makes its tag before
//! it waits), LOAD_MS (how long `load` waits once it has read its input) and LOAD_FAILS (set:
//! `load` makes the tags its archive names, then fails) and NO_CAT (set: the image has no `cat`,
//! so `run` fails at once).
//!
//! Its images are kept as lines of `<tag> <id>`. `save` writes a tar as an engine does, with a
//! `manifest.json` naming the tag, and `load` makes the tags the `manifest.json` it is given names.

use std::io::{Read as _, Write as _};
use std::path::PathBuf;
use std::process::{Command, ExitCode};

fn setting(name: &str) -> Option<String> {
    if let Ok(value) = std::env::var(format!("FAKE_ENGINE_{name}")) {
        return Some(value);
    }
    let file = format!("fake-engine-{}", name.to_lowercase().replace('_', "-"));
    let beside = std::env::current_exe().ok()?.parent()?.join(file);
    std::fs::read_to_string(beside).ok().map(|text| text.trim().to_string())
}

fn state() -> PathBuf {
    let dir = PathBuf::from(std::env::var_os("FAKE_ENGINE_STATE").unwrap_or_else(|| std::env::temp_dir().join("fake-engine-state").into()));
    let _ = std::fs::create_dir_all(dir.join("running"));
    dir
}

fn value_of<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    args.iter().position(|arg| arg == flag).and_then(|at| args.get(at + 1)).map(String::as_str)
}

fn image_lines() -> Vec<(String, String)> {
    std::fs::read_to_string(state().join("images"))
        .map(|text| {
            text.lines()
                .map(|line| match line.split_once(' ') {
                    Some((tag, id)) => (tag.to_string(), id.to_string()),
                    None => (line.to_string(), format!("sha256:built-{line}")),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn write_images(lines: &[(String, String)]) {
    let text: String = lines.iter().map(|(tag, id)| format!("{tag} {id}\n")).collect();
    std::fs::write(state().join("images"), text).expect("the image list can be written");
}

fn images() -> Vec<String> {
    image_lines().into_iter().map(|(tag, _)| tag).collect()
}

fn id_of(tag: &str) -> Option<String> {
    image_lines().into_iter().find(|(known, _)| known == tag).map(|(_, id)| id)
}

fn forget_image(tag: &str) {
    let mut lines = image_lines();
    lines.retain(|(known, _)| known != tag);
    write_images(&lines);
}

/// `tag` names the image `id` from now on, whatever it named before.
fn record_image_as(tag: &str, id: &str) {
    let mut lines = image_lines();
    lines.retain(|(known, _)| known != tag);
    lines.push((tag.to_string(), id.to_string()));
    write_images(&lines);
}

fn record_image(tag: &str) {
    record_image_as(tag, &format!("sha256:built-{tag}"));
}

/// A tar of `entries`, in ustar form.
fn tar_of(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    for (name, bytes) in entries {
        let mut header = [0u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..108].copy_from_slice(b"0000644\0");
        header[108..116].copy_from_slice(b"0000000\0");
        header[116..124].copy_from_slice(b"0000000\0");
        header[124..136].copy_from_slice(format!("{:011o}\0", bytes.len()).as_bytes());
        header[136..148].copy_from_slice(b"00000000000\0");
        header[156] = if name.ends_with('/') { b'5' } else { b'0' };
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        header[148..156].copy_from_slice(b"        ");
        let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
        header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        out.extend_from_slice(&header);
        out.extend_from_slice(bytes);
        out.resize(out.len().div_ceil(512) * 512, 0);
    }
    out.extend_from_slice(&[0u8; 1024]);
    out
}

/// The entries of the tar `bytes`, by name.
fn entries_of(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    let mut at = 0;
    while at + 512 <= bytes.len() {
        let header = &bytes[at..at + 512];
        if header.iter().all(|&b| b == 0) {
            break;
        }
        let name = String::from_utf8_lossy(&header[..100]).trim_end_matches('\0').to_string();
        let size = usize::from_str_radix(String::from_utf8_lossy(&header[124..136]).trim_matches(|c: char| c == '\0' || c == ' '), 8).unwrap_or(0);
        at += 512;
        let end = (at + size).min(bytes.len());
        found.push((name, bytes[at..end].to_vec()));
        at += size.div_ceil(512) * 512;
    }
    found
}

fn fail(message: &str) -> ExitCode {
    eprintln!("{message}");
    ExitCode::from(1)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(log) = std::env::var_os("FAKE_ENGINE_LOG") {
        let line = serde_json::to_string(&args).unwrap();
        // One write, so that lines of engines run at once never mix.
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
            let _ = file.write_all(format!("{line}\n").as_bytes());
        }
    }
    // A child that keeps our output open for a while after we have gone, as an engine's helper may.
    #[cfg(unix)]
    if setting("LINGER").is_some() {
        let _ = Command::new("sleep").arg("10").spawn();
    }
    let word = |at: usize| args.get(at).map(String::as_str);
    match word(0) {
        Some("version") => {
            if let Some(ms) = setting("VERSION_MS").and_then(|ms| ms.parse::<u64>().ok()) {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            if setting("DOWN").is_some() {
                return fail("Cannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?");
            }
            println!("{}", setting("VERSION").unwrap_or_else(|| "29.0.0".into()));
            ExitCode::SUCCESS
        }
        Some("build") => {
            let Some(tag) = value_of(&args, "-t") else {
                return fail("build needs -t");
            };
            println!("STEP 1/2 : the first step");
            println!("building {tag}");
            if setting("BUILD_TAGS_FIRST").is_some() {
                record_image(tag);
            }
            if let Some(ms) = setting("BUILD_MS").and_then(|ms| ms.parse::<u64>().ok()) {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            if let Some(says) = setting("BUILD_SAYS") {
                eprintln!("{says}");
                eprintln!();
                return ExitCode::from(1);
            }
            record_image(tag);
            println!("Successfully tagged {tag}");
            ExitCode::SUCCESS
        }
        Some("load") => {
            let mut bytes = Vec::new();
            let _ = std::io::stdin().read_to_end(&mut bytes);
            if let Some(ms) = setting("LOAD_MS").and_then(|ms| ms.parse::<u64>().ok()) {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            let entries = entries_of(&bytes);
            let manifest = entries.iter().find(|(name, _)| name == "manifest.json");
            let Some(manifest) = manifest.and_then(|(_, json)| serde_json::from_slice::<serde_json::Value>(json).ok()) else {
                return fail("Error: open manifest.json: no such file or directory");
            };
            let config = manifest[0]["Config"].as_str().unwrap_or("config.json").to_string();
            let id = entries
                .iter()
                .find(|(name, _)| *name == config)
                .and_then(|(_, json)| serde_json::from_slice::<serde_json::Value>(json).ok())
                .and_then(|config| config["id"].as_str().map(str::to_string))
                .unwrap_or_else(|| "sha256:loaded".to_string());
            let mut named = false;
            for image in manifest.as_array().into_iter().flatten() {
                for tag in image["RepoTags"].as_array().into_iter().flatten().filter_map(|tag| tag.as_str()) {
                    record_image_as(tag, &id);
                    println!("Loaded image: {tag}");
                    named = true;
                }
            }
            if !named {
                println!("Loaded image ID: {id}");
            }
            if setting("LOAD_FAILS").is_some() {
                return fail("Error: the load failed halfway");
            }
            ExitCode::SUCCESS
        }
        Some("image") if word(1) == Some("inspect") => {
            let tag = args.last().map(String::as_str).unwrap_or_default();
            if let Some(id) = id_of(tag) {
                println!("{id}");
                ExitCode::SUCCESS
            } else {
                fail(&format!("Error: No such image: {tag}"))
            }
        }
        Some("save") => {
            let tag = args.last().map(String::as_str).unwrap_or_default();
            if !images().iter().any(|known| known == tag) {
                return fail(&format!("Error: No such image: {tag}"));
            }
            let seed = tag.bytes().fold(7u8, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte));
            let layer: Vec<u8> = (0..4096u32).map(|at| seed.wrapping_add((at % 251) as u8)).collect();
            let (config_name, layer_name) = (format!("blobs/sha256/{}", "c".repeat(64)), format!("blobs/sha256/{:064x}", seed));
            let manifest = serde_json::json!([{ "Config": config_name, "RepoTags": [tag], "Layers": [layer_name] }]).to_string();
            let config = serde_json::json!({ "id": id_of(tag) }).to_string();
            let out = tar_of(&[
                ("blobs/", Vec::new()),
                ("blobs/sha256/", Vec::new()),
                (&config_name, config.into_bytes()),
                (&layer_name, layer),
                ("manifest.json", manifest.into_bytes()),
            ]);
            let mut stdout = std::io::stdout().lock();
            let half = out.len() / 2;
            let _ = stdout.write_all(&out[..half]);
            let _ = stdout.flush();
            if let Some(ms) = setting("SAVE_MS").and_then(|ms| ms.parse::<u64>().ok()) {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            let _ = stdout.write_all(&out[half..]);
            let _ = stdout.flush();
            ExitCode::SUCCESS
        }
        Some("run") => {
            let Some(name) = value_of(&args, "--name") else {
                return fail("run needs --name");
            };
            let source = value_of(&args, "--mount")
                .and_then(|mount| mount.split(',').find_map(|part| part.strip_prefix("source=")))
                .unwrap_or_default();
            if setting("NO_CAT").is_some() {
                eprintln!("docker: Error response from daemon: failed to create task: exec: \"cat\": executable file not found in $PATH");
                return ExitCode::from(127);
            }
            let record = state().join("running").join(name);
            std::fs::write(&record, source).expect("the record can be written");
            // Like `cat`: until the input ends.
            let mut sink = Vec::new();
            let _ = std::io::stdin().read_to_end(&mut sink);
            let _ = std::fs::remove_file(record);
            ExitCode::SUCCESS
        }
        Some("inspect") => {
            let name = args.last().map(String::as_str).unwrap_or_default();
            println!("{}", state().join("running").join(name).is_file());
            ExitCode::SUCCESS
        }
        Some("exec") => exec(&args[1..]),
        Some("rmi") => {
            for tag in &args[1..] {
                forget_image(tag);
            }
            ExitCode::SUCCESS
        }
        Some("rm") => {
            if let Some(name) = args.last() {
                let _ = std::fs::remove_file(state().join("running").join(name));
            }
            ExitCode::SUCCESS
        }
        other => fail(&format!("fake-engine: unknown command {other:?}")),
    }
}

/// `exec [-i] [-t] [-it] [-w DIR] [-e K=V]... NAME WORD...`
fn exec(args: &[String]) -> ExitCode {
    let mut envs = Vec::new();
    let mut at = 0;
    while at < args.len() && args[at].starts_with('-') {
        match args[at].as_str() {
            "-w" => at += 1,
            "-e" => {
                at += 1;
                if let Some((key, value)) = args.get(at).and_then(|pair| pair.split_once('=')) {
                    envs.push((key.to_string(), value.to_string()));
                }
            }
            _ => {}
        }
        at += 1;
    }
    let Some(name) = args.get(at) else {
        return fail("exec needs a container");
    };
    let Ok(source) = std::fs::read_to_string(state().join("running").join(name)) else {
        return fail(&format!("Error: No such container: {name}"));
    };
    let Some(program) = args.get(at + 1) else {
        return fail("exec needs a program");
    };
    let status = Command::new(program).args(&args[at + 2..]).envs(envs).current_dir(source).status();
    match status {
        Ok(status) => ExitCode::from(status.code().unwrap_or(1).clamp(0, 255) as u8),
        Err(error) => fail(&format!("exec: {program}: {error}")),
    }
}
