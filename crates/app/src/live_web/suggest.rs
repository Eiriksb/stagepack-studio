//! How a project could be started for a live web page: the ways found by reading its Makefile,
//! compose file and Dockerfile. Nothing is run to find out, neither the project's nor Docker, and
//! what's found is only a suggestion: it's shown, can be changed, and is asked about as any
//! `run` is before it runs.

use std::io::Read as _;
use std::path::{Path, PathBuf};

/// The most of a file that is read.
const MOST_BYTES: u64 = 256 * 1024;
/// The most things in the project's folder that are looked at.
const MOST_ENTRIES: usize = 500;
/// The most ways offered.
const MOST_WAYS: usize = 8;
/// The port a Dockerfile that names none is guessed to use.
const GUESSED_PORT: u16 = 8080;

pub const NOTHING_FOUND: &str = "There's no Makefile, compose file or Dockerfile here that starts something. You can still write the address and the command yourself.";
pub const CANT_WRITE: &str = "This project's path has a character a command can't hold, such as a quote. Rename or move the folder.";
pub const NO_SHELL: &str = "A Dockerfile on its own can't be started on Windows yet. Add a compose file beside it.";

/// One way to start a project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Way {
    /// What it is, as `make up`.
    pub title: String,
    /// The file it was found in, from the project's folder.
    pub from: String,
    /// What to know about it, in a few words, if there's anything.
    pub about: String,
    /// Its page's address, if the project says which port it uses.
    pub address: Option<String>,
    pub run: String,
    pub stop: Option<String>,
    /// How many seconds the page is waited for: the first start can build or fetch images.
    pub wait: u32,
    /// The program it needs.
    pub program: &'static str,
}

/// What looking at a project found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// The ways to start it, the likeliest first.
    pub ways: Vec<Way>,
    /// What to say instead of, or beside, the ways.
    pub note: Option<&'static str>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Make,
    Compose,
    Docker,
}

fn kind_of(name: &str) -> Option<Kind> {
    let name = name.to_ascii_lowercase();
    let yaml = name.ends_with(".yaml") || name.ends_with(".yml");
    if name == "makefile" || name == "gnumakefile" {
        Some(Kind::Make)
    } else if yaml && (name.starts_with("compose") || name.starts_with("docker-compose")) {
        Some(Kind::Compose)
    } else if ["dockerfile", "containerfile"].iter().any(|word| {
        name == *word || name.strip_prefix(word).is_some_and(|rest| rest.starts_with('.')) || name.strip_suffix(word).is_some_and(|rest| rest.ends_with('.'))
    }) && !name.ends_with(".dockerignore")
    {
        Some(Kind::Docker)
    } else {
        None
    }
}

/// The ways to start the project at `path`: its folder, or one of its files, which is then the
/// only one read. `engine` is the program containers are run with, `docker` or `podman`. Paths
/// inside `talk`, the talk's folder, are written from there, so they move with the talk.
pub fn look_at(path: &Path, talk: Option<&Path>, engine: &'static str) -> Found {
    let mut ways = Vec::new();
    let mut note = None;
    if path.is_file() {
        let project = path.parent().unwrap_or(path);
        // A file picked by hand needn't have a name that tells: a YAML file is a compose file.
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let lower = name.to_ascii_lowercase();
        let kind = kind_of(&name).or((lower.ends_with(".yaml") || lower.ends_with(".yml")).then_some(Kind::Compose));
        if let Some(kind) = kind {
            let root = if kind == Kind::Docker { context_of(project) } else { project };
            read_one(path, kind, root, talk, engine, &mut ways, &mut note);
        }
    } else {
        let (files, folders) = listed(path);
        for (file, kind) in files {
            read_one(&file, kind, path, talk, engine, &mut ways, &mut note);
        }
        for folder in folders {
            for (file, kind) in listed(&folder).0 {
                let root = if kind == Kind::Docker { context_of(&folder) } else { &folder };
                read_one(&file, kind, root, talk, engine, &mut ways, &mut note);
            }
        }
    }
    let found = ways.len();
    ways.retain(|way| [Some(&way.run), way.stop.as_ref()].into_iter().flatten().all(|command| command_ok(command)));
    if ways.len() < found {
        note = Some(CANT_WRITE);
    }
    ways.truncate(MOST_WAYS);
    if ways.is_empty() && note.is_none() {
        note = Some(NOTHING_FOUND);
    }
    Found { ways, note }
}

/// Whether `command` can be written in a talk and run as it is.
pub fn command_ok(command: &str) -> bool {
    !(command.contains('"') && command.contains('\''))
        && !command.chars().any(char::is_control)
        && slides_terminal::split_command(command).is_ok_and(|words| crate::live_terminal::words_problem(&words).is_none())
}

/// The folder a Dockerfile in `folder` is built from: the project itself when the folder only
/// holds how it's built, as `docker/` does.
fn context_of(folder: &Path) -> &Path {
    let only_recipe = folder.file_name().and_then(|name| name.to_str()).is_some_and(|name| matches!(name.to_ascii_lowercase().as_str(), "docker" | "container" | "containers" | "deploy" | "build"));
    if only_recipe { folder.parent().unwrap_or(folder) } else { folder }
}

/// The files in `folder` that may say how to start something, Makefiles first, and the folders in
/// it, each in name order. Links to folders, and hidden and installed ones, are left alone.
fn listed(folder: &Path) -> (Vec<(PathBuf, Kind)>, Vec<PathBuf>) {
    let (mut files, mut folders) = (Vec::new(), Vec::new());
    let Ok(entries) = std::fs::read_dir(folder) else { return (files, folders) };
    for entry in entries.flatten().take(MOST_ENTRIES) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            if !name.starts_with('.') && !matches!(name.as_str(), "node_modules" | "target" | "venv" | "vendor") {
                folders.push(entry.path());
            }
        } else if let Some(kind) = kind_of(&name)
            && entry.path().is_file()
        {
            files.push((entry.path(), kind));
        }
    }
    files.sort_by(|(one, a), (other, b)| (*a as u8, one).cmp(&(*b as u8, other)));
    folders.sort();
    (files, folders)
}

fn read_one(file: &Path, kind: Kind, root: &Path, talk: Option<&Path>, engine: &'static str, ways: &mut Vec<Way>, note: &mut Option<&'static str>) {
    let mut bytes = Vec::new();
    if std::fs::File::open(file).and_then(|opened| opened.take(MOST_BYTES).read_to_end(&mut bytes)).is_err() {
        return;
    }
    let text = String::from_utf8_lossy(&bytes);
    let written = |path: &Path| {
        let inside = talk.and_then(|talk| path.strip_prefix(talk).ok());
        let path = inside.unwrap_or(path).to_str()?.to_string();
        Some(if path.is_empty() { ".".to_string() } else { path })
    };
    let (Some(file_word), Some(root_word)) = (written(file), written(root)) else {
        *note = Some(CANT_WRITE);
        return;
    };
    let from = match (file.parent().and_then(Path::file_name), file.file_name()) {
        (Some(folder), Some(name)) => format!("{}/{}", folder.to_string_lossy(), name.to_string_lossy()),
        _ => file_word.clone(),
    };
    match kind {
        Kind::Make => make_ways(&text, &root_word, &from, ways),
        Kind::Compose => compose_ways(&text, &file_word, &from, engine, ways),
        Kind::Docker if cfg!(windows) => *note = Some(NO_SHELL),
        Kind::Docker => {
            let project = std::path::absolute(root).ok();
            let name = project.as_deref().and_then(Path::file_name).map(|name| slug(&name.to_string_lossy())).unwrap_or_default();
            ways.push(docker_way(&text, &file_word, &root_word, &from, &name, engine));
        }
    }
}

/// `word` as a command has it: in quotes if it has to be.
fn word(word: &str) -> String {
    if !word.is_empty() && !word.contains([' ', '"']) { word.to_string() } else { format!("\"{}\"", word.replace('\\', "\\\\").replace('"', "\\\"")) }
}

fn local(port: u16) -> String {
    format!("http://127.0.0.1:{port}/")
}

/// The first few words of what a file says of itself.
fn short(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= 90 { text.to_string() } else { format!("{}…", text.chars().take(89).collect::<String>().trim_end()) }
}

/// The targets of a Makefile that start something, with the one that stops it.
fn make_ways(text: &str, root: &str, from: &str, ways: &mut Vec<Way>) {
    let mut targets: Vec<(&str, &str)> = Vec::new();
    let (mut port, mut opens_browser) = (None, false);
    for line in text.lines().filter(|line| !line.starts_with(['\t', '#', ' '])) {
        if let Some((name, value)) = line.split_once('=') {
            let name = name.trim_end_matches(['?', ':']).trim();
            let value = value.split('#').next().unwrap_or_default().trim();
            if !name.contains([' ', ':']) {
                match name {
                    "PORT" => port = value.parse::<u16>().ok().filter(|port| *port > 0),
                    "BROWSER" => opens_browser = value == "1",
                    _ => {}
                }
                continue;
            }
        }
        if let Some((names, rest)) = line.split_once(':') {
            let about = rest.split_once("## ").map_or("", |(_, about)| about);
            targets.extend(names.split_whitespace().filter(|name| !name.starts_with('.')).map(|name| (name, about)));
        }
    }
    let has = |name: &str| targets.iter().any(|(target, _)| *target == name);
    for start in ["up", "start", "serve", "dev", "run"] {
        let Some((_, about)) = targets.iter().find(|(target, _)| *target == start) else { continue };
        let ends: &[&str] = if start == "up" { &["down", "stop"] } else { &["stop", "down"] };
        // `stop` belongs to `up` where there is one: `make run` beside it is something else.
        let ends = if start == "up" || !has("up") { ends } else { &[] };
        let root = word(root);
        ways.push(Way {
            title: format!("make {start}"),
            from: from.to_string(),
            about: short(about),
            address: port.map(local),
            // The page is shown on the slide, not in a browser beside it.
            run: format!("make -C {root} {start}{}", if opens_browser { " BROWSER=0" } else { "" }),
            stop: ends.iter().find(|end| has(end)).map(|end| format!("make -C {root} {end}")),
            wait: 300,
            program: "make",
        });
    }
}

/// A service of a compose file: its name, the ports it gives this computer, and whether it only
/// starts when a profile is asked for.
#[derive(Default)]
struct Service {
    name: String,
    ports: Vec<u16>,
    profiled: bool,
}

/// The services of a compose file, read by its lines' indents: as much of YAML as compose files
/// are written in. What isn't understood is passed over, so a port may be missing, never made up.
fn services(text: &str) -> Vec<Service> {
    let mut services: Vec<Service> = Vec::new();
    let (mut in_services, mut service_indent, mut key_indent) = (false, None, None);
    let mut in_ports = false;
    for line in text.lines() {
        let content = match line.find(" #") {
            Some(at) => &line[..at],
            None => line,
        };
        let said = content.trim();
        if said.is_empty() || said.starts_with('#') {
            continue;
        }
        let indent = content.len() - content.trim_start().len();
        if indent == 0 {
            in_services = said == "services:";
            (service_indent, key_indent, in_ports) = (None, None, false);
            continue;
        }
        if !in_services {
            continue;
        }
        if indent <= *service_indent.get_or_insert(indent) {
            (key_indent, in_ports) = (None, false);
            let name = said.split(':').next().unwrap_or_default().trim_matches(['"', '\'']);
            services.push(Service { name: name.to_string(), ..Service::default() });
            continue;
        }
        let Some(service) = services.last_mut() else { continue };
        let item = said.starts_with('-');
        if indent <= *key_indent.get_or_insert(indent) && !item {
            let (key, value) = said.split_once(':').unwrap_or((said, ""));
            in_ports = key == "ports";
            service.profiled |= key == "profiles" && value.trim() != "[]";
            if in_ports {
                let list = value.trim().trim_start_matches('[').trim_end_matches(']');
                service.ports.extend(list.split(',').filter_map(published));
            }
        } else if in_ports {
            let entry = said.trim_start_matches('-').trim();
            match entry.strip_prefix("published:") {
                Some(port) => service.ports.extend(number(port)),
                None => service.ports.extend(published(entry)),
            }
        }
    }
    services
}

/// `${PORT:-8000}` as 8000, and a plain number as itself.
fn number(text: &str) -> Option<u16> {
    let text = text.trim().trim_matches(['"', '\'']);
    let text = text.strip_prefix("${").and_then(|rest| rest.strip_suffix('}')).map_or(text, |inner| inner.split_once('-').map_or("", |(_, default)| default));
    text.parse().ok().filter(|port| *port > 0)
}

/// The port of this computer that `[address:]port:port[/tcp]` gives.
fn published(entry: &str) -> Option<u16> {
    let entry = entry.trim().trim_matches(['"', '\'']);
    let entry = match entry.split_once('/') {
        Some((ports, "tcp")) => ports,
        Some(_) => return None,
        None => entry,
    };
    // A colon inside `${…}` isn't one between ports.
    let mut depth = 0;
    let parts: Vec<&str> = entry
        .split(|c| {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            c == ':' && depth == 0
        })
        .collect();
    if parts.len() < 2 { None } else { number(parts[parts.len() - 2]) }
}

/// One way for each port a compose file gives this computer, all started by the same command.
fn compose_ways(text: &str, file: &str, from: &str, engine: &'static str, ways: &mut Vec<Way>) {
    let services: Vec<Service> = services(text).into_iter().filter(|service| !service.profiled).collect();
    let names = services.iter().map(|service| service.name.as_str()).collect::<Vec<_>>().join(", ");
    let pages = services.iter().flat_map(|service| service.ports.iter().map(|port| (service.name.as_str(), Some(*port))));
    let mut pages: Vec<(&str, Option<u16>)> = pages.collect();
    if pages.is_empty() && !services.is_empty() {
        pages.push((services[0].name.as_str(), None));
    }
    let file = word(file);
    for (name, port) in pages {
        ways.push(Way {
            title: format!("{engine} compose: {name}"),
            from: from.to_string(),
            about: short(&format!("Starts {names}")),
            address: port.map(local),
            // Not `-d`: the services then end with the app, even if it ends suddenly.
            run: format!("{engine} compose -f {file} up"),
            stop: Some(format!("{engine} compose -f {file} down -t 5")),
            wait: 300,
            program: engine,
        });
    }
}

/// A Dockerfile built and run, on the port it exposes.
fn docker_way(text: &str, file: &str, root: &str, from: &str, project: &str, engine: &'static str) -> Way {
    let mut exposed = text.lines().filter_map(|line| {
        let (word, rest) = line.trim().split_once(char::is_whitespace)?;
        if !word.eq_ignore_ascii_case("expose") {
            return None;
        }
        rest.split_whitespace().find_map(|port| number(port.trim_end_matches("/tcp")))
    });
    // The last stage is the one that runs.
    let exposed = exposed.next_back();
    let port = exposed.unwrap_or(GUESSED_PORT);
    let name = format!("stagepack-{project}");
    // An image that can't be built now, as with no network, is run as it was last built: hence
    // `;`. Never one fetched from elsewhere by that name. The paths are given beside the script,
    // so that nothing in them is read as part of it.
    let script = format!(
        "{engine} build -t {name} -f \\\"$1\\\" \\\"$2\\\"; exec {engine} run --rm --init --pull=never --name {name} -p 127.0.0.1:{port}:{port} {name}"
    );
    Way {
        title: format!("{engine} run"),
        from: from.to_string(),
        about: if exposed.is_some() { "Builds the image, then runs it".to_string() } else { format!("It doesn't say which port it uses: {port} is a guess") },
        address: Some(local(port)),
        run: format!("sh -c \"{script}\" sh {} {}", word(file), word(root)),
        stop: Some(format!("{engine} stop -t 5 {name}")),
        wait: 600,
        program: engine,
    }
}

/// `name` as an image may be called.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.chars().take(40).collect::<String>();
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() { "page".to_string() } else { slug.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
        let folder = tempfile::Builder::new().prefix("example").tempdir().unwrap();
        for (name, text) in files {
            let path = folder.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        folder
    }

    const MAKE: &str = "PORT    ?= 8765\nBROWSER ?= 1\nFLAGS := a:b\n.PHONY: up down\nhelp: ## List\nup: deps ## Start the studio\n\t@echo run: x\ndown: ## Stop it\nrestart: down up ## Again\n";

    #[cfg(unix)]
    #[test]
    fn a_makefile_comes_first_with_its_stop_and_port() {
        let folder = project(&[
            ("Makefile", MAKE),
            ("compose.yaml", "services:\n  tiles:\n    ports:\n      - \"127.0.0.1:3000:3000\"\n"),
            ("container/Containerfile", "FROM scratch\n"),
        ]);
        let root = folder.path().to_str().unwrap();
        let found = look_at(folder.path(), None, "docker");
        assert_eq!(found.note, None);
        let way = &found.ways[0];
        assert_eq!((way.title.as_str(), way.about.as_str()), ("make up", "Start the studio"));
        assert_eq!(way.run, format!("make -C {root} up BROWSER=0"));
        assert_eq!(way.stop, Some(format!("make -C {root} down")));
        assert_eq!(way.address.as_deref(), Some("http://127.0.0.1:8765/"));
        assert_eq!(found.ways.iter().map(|way| way.title.as_str()).collect::<Vec<_>>(), ["make up", "docker compose: tiles", "docker run"]);
        // Its recipe's folder only says how it's built, so the project is what it's built from.
        assert!(found.ways[2].run.ends_with(&format!(" sh {root}/container/Containerfile {root}")), "{}", found.ways[2].run);
        assert!(found.ways[2].about.contains("guess"));
    }

    #[test]
    fn a_compose_files_published_ports_are_its_pages() {
        let text = "# a comment\nversion: '3'\nservices:\n  db:\n    image: postgres\n  web:\n    build: .\n    environment:\n      - A=1:2\n    ports: # the page\n    - \"${PORT:-8000}:80\"\n    - 9000\n    - 5000:5000/udp\n  api:\n    ports: [\"127.0.0.1:8081:81\", '8082:82/tcp']\n  long:\n    ports:\n      - target: 80\n        published: \"8083\"\n        protocol: tcp\n  extra:\n    profiles: [\"extra\"]\n    ports:\n      - 8084:80\nvolumes:\n  data:\n";
        let folder = project(&[("docker-compose.yml", text)]);
        let found = look_at(folder.path(), Some(folder.path()), "docker");
        let pages: Vec<_> = found.ways.iter().map(|way| (way.title.as_str(), way.address.as_deref().unwrap())).collect();
        assert_eq!(
            pages,
            [
                ("docker compose: web", "http://127.0.0.1:8000/"),
                ("docker compose: api", "http://127.0.0.1:8081/"),
                ("docker compose: api", "http://127.0.0.1:8082/"),
                ("docker compose: long", "http://127.0.0.1:8083/"),
            ]
        );
        assert_eq!(found.ways[0].about, "Starts db, web, api, long");
        // Inside the talk's folder the path is from there, so the talk can be moved.
        assert_eq!(found.ways[0].run, "docker compose -f docker-compose.yml up");
        assert_eq!(found.ways[0].stop.as_deref(), Some("docker compose -f docker-compose.yml down -t 5"));
    }

    #[cfg(unix)]
    #[test]
    fn a_dockerfile_picked_by_hand_is_built_and_run_on_its_port() {
        let folder = project(&[("my app/web.Dockerfile", "FROM a AS one\nEXPOSE 1000\nFROM b\nexpose 5173/tcp\n"), ("my app/Makefile", MAKE)]);
        let file = folder.path().join("my app/web.Dockerfile");
        let found = look_at(&file, None, "podman");
        assert_eq!(found.ways.len(), 1, "only the file picked is read");
        let way = &found.ways[0];
        assert_eq!(way.address.as_deref(), Some("http://127.0.0.1:5173/"));
        let words = slides_terminal::split_command(&way.run).unwrap();
        assert_eq!(words[..2], ["sh", "-c"]);
        assert_eq!(
            words[2],
            "podman build -t stagepack-my-app -f \"$1\" \"$2\"; exec podman run --rm --init --pull=never --name stagepack-my-app -p 127.0.0.1:5173:5173 stagepack-my-app"
        );
        assert_eq!(words[3..], ["sh".to_string(), file.display().to_string(), folder.path().join("my app").display().to_string()]);
        assert_eq!(way.stop.as_deref(), Some("podman stop -t 5 stagepack-my-app"));
    }

    /// The command run for real, with a stand-in for Docker that writes down what it's given and
    /// can't build: the image built before is run all the same.
    #[cfg(unix)]
    #[test]
    fn a_dockerfiles_command_builds_then_runs_though_the_build_fails() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = project(&[("my $app/Dockerfile", "EXPOSE 80\n"), ("bin/docker", "#!/bin/sh\nprintf '[%s]' \"$@\" >> \"$LOG\"\necho >> \"$LOG\"\n[ \"$1\" = run ]\n")]);
        let (bin, log) = (folder.path().join("bin"), folder.path().join("log"));
        std::fs::set_permissions(bin.join("docker"), std::fs::Permissions::from_mode(0o755)).unwrap();
        let app = folder.path().join("my $app");
        let words = slides_terminal::split_command(&look_at(&app, None, "docker").ways[0].run).unwrap();
        let status = std::process::Command::new("/bin/sh").args(&words[1..]).env("PATH", &bin).env("LOG", &log).status().unwrap();
        assert!(status.success());
        let app = app.display();
        assert_eq!(
            std::fs::read_to_string(log).unwrap(),
            format!("[build][-t][stagepack-my-app][-f][{app}/Dockerfile][{app}]\n[run][--rm][--init][--pull=never][--name][stagepack-my-app][-p][127.0.0.1:80:80][stagepack-my-app]\n")
        );
    }

    #[test]
    fn a_folder_with_nothing_to_start_says_so() {
        let folder = project(&[("README.md", "up:\n"), ("Makefile", "test:\n\techo\n"), (".dockerignore", "x"), ("Dockerfile.dockerignore", "x")]);
        assert_eq!(look_at(folder.path(), None, "docker"), Found { ways: Vec::new(), note: Some(NOTHING_FOUND) });
        assert_eq!(look_at(&folder.path().join("gone"), None, "docker").note, Some(NOTHING_FOUND));
    }

    #[cfg(unix)]
    #[test]
    fn a_path_a_command_cant_hold_is_said() {
        let folder = project(&[("it's here/Dockerfile", "EXPOSE 80\n"), ("two  spaces/Makefile", "up:\n")]);
        for name in ["it's here", "two  spaces"] {
            assert_eq!(look_at(&folder.path().join(name), None, "docker"), Found { ways: Vec::new(), note: Some(CANT_WRITE) }, "{name}");
        }
    }
}
