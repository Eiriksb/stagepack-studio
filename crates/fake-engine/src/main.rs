//! A stand-in for `docker` and `podman`, for tests. It never runs a container: it keeps a record
//! of what it was asked in `$FAKE_ENGINE_STATE` and `$FAKE_ENGINE_LOG`, and `exec` runs the
//! program on the host in the folder that `run` was given as the mount's source.
//!
//! A setting is read from `$FAKE_ENGINE_<NAME>`, or else from the file `fake-engine-<name>`
//! (lower case) beside this program, so that a test can copy the program to its own folder, as
//! `docker`, and give that copy its own settings without touching the shared environment.
//! The settings are VERSION (printed by `version`; default 29.0.0), DOWN (set: the engine isn't
//! running) and BUILD_MS (how long `build` takes) and LINGER (set: leaves a child holding the output for 10 s),
//! SAVE_MS (how long `save` waits halfway through its output), BUILD_SAYS (what `build` prints
//! last on its error output before it fails) and LOAD_EXTRA (a tag `load` makes, and says it
//! made, as well as the one in the archive).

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

fn images() -> Vec<String> {
    std::fs::read_to_string(state().join("images")).map(|text| text.lines().map(str::to_string).collect()).unwrap_or_default()
}

fn forget_image(tag: &str) {
    let kept: Vec<String> = images().into_iter().filter(|known| known != tag).collect();
    let text: String = kept.iter().map(|tag| format!("{tag}\n")).collect();
    std::fs::write(state().join("images"), text).expect("the image list can be written");
}

fn record_image(tag: &str) {
    if !images().iter().any(|known| known == tag) {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(state().join("images")).expect("the image list can be written");
        writeln!(file, "{tag}").unwrap();
    }
}

fn fail(message: &str) -> ExitCode {
    eprintln!("{message}");
    ExitCode::from(1)
}

const SAVE_HEAD: &str = "fake-image:";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(log) = std::env::var_os("FAKE_ENGINE_LOG") {
        let line = serde_json::to_string(&args).unwrap();
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
            let _ = writeln!(file, "{line}");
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
            let text = String::from_utf8_lossy(&bytes);
            match text.strip_prefix(SAVE_HEAD).and_then(|rest| rest.lines().next()) {
                Some(tag) => {
                    record_image(tag);
                    println!("Loaded image: {tag}");
                    if let Some(extra) = setting("LOAD_EXTRA") {
                        record_image(&extra);
                        println!("Loaded image: {extra}");
                    }
                    ExitCode::SUCCESS
                }
                None => fail("Error: not an image archive"),
            }
        }
        Some("image") if word(1) == Some("inspect") => {
            let tag = args.last().map(String::as_str).unwrap_or_default();
            if images().iter().any(|known| known == tag) {
                println!("sha256:{:064x}", tag.bytes().fold(0u128, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte as u128)));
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
            let mut out = format!("{SAVE_HEAD}{tag}\n").into_bytes();
            let seed = tag.bytes().fold(7u8, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte));
            out.extend((0..4096u32).map(|at| seed.wrapping_add((at % 251) as u8)));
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
