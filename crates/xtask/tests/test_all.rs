//! The two scripts that run every test name the same steps in the same order.

use std::path::PathBuf;
use std::process::Command;

fn repo() -> PathBuf {
    xtask::stage::repo_root()
}

const STEPS: [&str; 5] = ["clippy", "workspace", "components", "release", "packaging"];

#[test]
fn test_all_lists_its_steps() {
    let script = repo().join("scripts/test-all.sh");
    // On Windows `bash` may be WSL's launcher, which can't read a Windows path, or not there at all.
    let can_run = Command::new("bash").arg("-c").arg("[ -r \"$0\" ]").arg(&script).status().is_ok_and(|s| s.success());
    if !can_run {
        eprintln!("skipped: bash can't run {}", script.display());
        return;
    }
    let out = Command::new("bash").arg(&script).arg("--list").output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    let names: Vec<&str> = text.lines().map(|l| l.split('\t').next().unwrap()).collect();
    assert_eq!(names, STEPS);
}

#[test]
fn test_all_ps1_names_the_same_steps() {
    let text = std::fs::read_to_string(repo().join("scripts/test-all.ps1")).unwrap().replace("\r\n", "\n");
    // The steps table: lines of the form `@{ Name = 'clippy'; Text = '...' }`.
    let names: Vec<&str> = text
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix("@{ Name = '"))
        .map(|rest| rest.split('\'').next().unwrap())
        .collect();
    assert_eq!(names, STEPS);
    // Quick and List are switches, a step's failure doesn't stop the next, and the end is explicit.
    assert!(text.contains("[switch]$Quick") && text.contains("[switch]$List"));
    assert!(text.contains("$ErrorActionPreference = 'Continue'") && text.contains("$LASTEXITCODE"));
    assert!(text.trim_end().ends_with("exit 0") && text.contains("exit 1"));
    // The step function must return the one variable its scriptblock writes (it once didn't, so every
    // step but one looked ok), and a rerun counts a test only when its own line says it passed.
    assert!(text.contains("$script:worst = 0") && text.contains("return $script:worst"));
    assert!(text.contains("{ $script:worst = $LASTEXITCODE }"));
    assert!(!text.contains("$worst") || text.matches("$worst").count() == text.matches("$script:worst").count());
    assert!(text.contains("\"test $_ ... ok\""));
    // Clippy is strict unless -Lax.
    assert!(text.contains("if ($Lax)") && text.contains("'-D', 'warnings'"));
    // The same release tests and the twin of test-components.sh exist.
    let sh = std::fs::read_to_string(repo().join("scripts/test-all.sh")).unwrap();
    for test in sh.lines().filter(|l| l.contains("slides-") || l.contains("stagepack-studio ui_")).flat_map(|l| l.split_whitespace().skip(2)) {
        let test = test.trim_end_matches('"');
        if test.contains('_') {
            assert!(text.contains(test), "test-all.ps1 lacks the release test {test}");
        }
    }
    assert!(repo().join("scripts/test-components.ps1").is_file());
}

#[test]
fn test_all_ps1_runs_the_same_everywhere() {
    let text = std::fs::read_to_string(repo().join("scripts/test-all.ps1")).unwrap().replace("\r\n", "\n");
    // test_all skips its bash test itself, so it is always run, whatever `bash` is.
    assert!(text.contains("'--test', 'test_all'") && !text.contains("Get-Command bash"));
    // The components run under the PowerShell that runs this script.
    assert!(text.contains("(Get-Process -Id $PID).Path"));
    assert!(!text.contains("& powershell "));
    // $LASTEXITCODE is set before anything reads it (StrictMode stops on an unset variable).
    let set = text.find("$global:LASTEXITCODE = 0").expect("$LASTEXITCODE is set first");
    assert!(text.lines().position(|l| l.contains("$global:LASTEXITCODE = 0")) < text.lines().position(|l| l.contains("function Invoke-Step")) && set > 0);
    // A rerun of the components doesn't leave STUDIO_BUNDLE set for the later steps.
    let at = text.find("$env:STUDIO_BUNDLE = ").expect("the rerun sets STUDIO_BUNDLE");
    let rest = &text[at..];
    assert!(text[..at].contains("$saved = $env:STUDIO_BUNDLE") && rest.contains("$env:STUDIO_BUNDLE = $saved"), "STUDIO_BUNDLE must be put back");
}

/// The text of `script` from the line holding `from` up to the next line holding `to`.
fn part<'a>(script: &'a str, from: &str, to: &str) -> &'a str {
    let start = script.find(from).unwrap_or_else(|| panic!("no {from:?}"));
    let rest = &script[start..];
    &rest[..rest[from.len()..].find(to).map_or(rest.len(), |end| end + from.len())]
}

#[test]
fn both_scripts_leave_xtask_out_of_the_workspace_step() {
    let sh = std::fs::read_to_string(repo().join("scripts/test-all.sh")).unwrap();
    let ps1 = std::fs::read_to_string(repo().join("scripts/test-all.ps1")).unwrap().replace("\r\n", "\n");
    // The workspace step runs every crate's tests but xtask's, which the packaging step runs.
    assert!(part(&sh, "step_workspace()", "\n").contains("--exclude xtask"));
    assert!(part(&ps1, "'workspace' {", "}").contains("'--exclude', 'xtask'"));
    // A quick run's packaging step never runs the tests that stage the whole app (linux.rs).
    let quick = part(&sh, "step_packaging()", "if [ \"$quick\" -eq 0 ]");
    assert!(!quick.contains("--test linux") && quick.contains("quick"), "{quick}");
    assert!(!part(&ps1, "'packaging' {", "if (-not $Quick)").contains("'linux'"));
}

#[test]
fn windows_packaging_step_names_every_xtask_test_file_but_linux() {
    let ps1 = std::fs::read_to_string(repo().join("scripts/test-all.ps1")).unwrap().replace("\r\n", "\n");
    let packaging = part(&ps1, "'packaging' {", "if (-not $Quick)");
    assert!(packaging.contains("'--lib'") && packaging.contains("'--bins'"), "{packaging}");
    for entry in std::fs::read_dir(repo().join("crates/xtask/tests")).unwrap() {
        let path = entry.unwrap().path();
        let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
        if path.extension().is_some_and(|ext| ext == "rs") && stem != "linux" {
            assert!(packaging.contains(&format!("'--test', '{stem}'")), "{stem} isn't run on Windows:\n{packaging}");
        }
    }
}

/// What only compiles or runs on Unix: its file system calls and its programs.
const UNIX_ONLY: [&str; 3] = ["std::os::unix", "\"/bin/", "objdump"];

#[test]
fn xtask_tests_run_on_windows_keep_unix_code_behind_cfg_unix() {
    for entry in std::fs::read_dir(repo().join("crates/xtask/tests")).unwrap() {
        let path = entry.unwrap().path();
        let stem = path.file_stem().unwrap().to_str().unwrap().to_string();
        if path.extension().is_none_or(|ext| ext != "rs") || stem == "linux" {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        if text.contains("#![cfg(unix)]") {
            continue;
        }
        let lines: Vec<&str> = text.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            if !UNIX_ONLY.iter().any(|unix| line.contains(unix)) || line.trim_start().starts_with("//") {
                continue;
            }
            // The item it's in starts at the nearest line before it that isn't indented; the
            // attributes above that item, or a `#[cfg(unix)]` on the line before it, gate it.
            let item = (0..=at).rev().find(|&i| !lines[i].starts_with(' ') && !lines[i].is_empty()).unwrap_or(0);
            let attributes = (0..item).rev().take_while(|&i| lines[i].starts_with("#[")).any(|i| lines[i].contains("cfg(unix)"));
            let just_before = at > 0 && lines[at - 1].contains("cfg(unix)");
            assert!(attributes || just_before, "{stem}.rs:{}: Unix-only code without #[cfg(unix)]: {line}", at + 1);
        }
    }
}
