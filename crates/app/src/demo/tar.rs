//! A talk's packed image is never given to the engine as it came. The app reads its tar strictly,
//! refusing anything it can't read plainly, and writes a fresh tar of its own, which is what the
//! engine's `load` reads: every header is the app's, the manifest is the app's own naming only the
//! recipe's tag, and only the names an image has are passed on. Checking a tar the way an engine
//! reads it can't be done: engines read names, links, prefixes, keys and compression in ways that
//! keep differing, so the engine never sees one the app didn't write.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

/// Why a tar was refused. The owner is only ever told the one sentence, that the packed image
/// isn't the one its recipe makes; this says which rule it broke, for the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It can't be read: cut short, or not zstd.
    Unreadable,
    /// It decompresses past [`MOST_SCANNED`].
    TooLarge,
    /// A header's checksum doesn't hold, or it isn't a header at all.
    Checksum,
    /// A header isn't ustar or GNU.
    Magic,
    /// Something is in a header's prefix field or after it: a prefix, GNU times, a STAR trailer.
    Prefix,
    /// An entry of a kind other than a file, a folder, a symbolic link or a pax header.
    Kind,
    /// A pax header that isn't plain records of the keys allowed, or doesn't agree with its entry.
    Pax,
    /// A name that isn't plain: not printable ASCII, odd parts, or a file named like a folder.
    Name,
    /// A name an engine on a case-insensitive file system could take for `manifest.json`,
    /// `index.json` or `repositories`.
    Alias,
    /// A name that isn't one an image has.
    NotAllowed,
    /// A folder or link that says it holds data.
    HeaderOnlyData,
    /// The same name twice.
    Twice,
    /// A link that isn't a plain one to a file in the archive.
    Link,
    /// A `manifest.json` that can't be read plainly, or names anything but the recipe's tag.
    Manifest,
    /// An `index.json` that can't be read plainly, or names anything but the recipe's tag.
    Index,
    /// No `manifest.json`.
    NoManifest,
    /// The manifest or index names a file the archive hasn't got.
    Missing,
    /// It was stopped.
    Stopped,
    /// The fresh tar couldn't be written, as the engine stopped reading it.
    Output,
}

/// The most a `manifest.json`, `index.json`, `oci-layout`, `repositories` or pax header may be.
const MOST_SMALL: u64 = 1 << 20;
/// The most the tar may be once decompressed, so that a small archive can't unpack without end.
const MOST_SCANNED: u64 = 64 << 30;
/// The pieces data is copied through in.
const PIECE: usize = 256 * 1024;

/// What a zstd file holds, decompressed frame after frame to its end.
pub(crate) struct Frames<R: std::io::BufRead> {
    current: Option<ruzstd::decoding::StreamingDecoder<R, ruzstd::decoding::FrameDecoder>>,
    idle: Option<R>,
}

impl<R: std::io::BufRead> Frames<R> {
    pub(crate) fn new(source: R) -> Frames<R> {
        Frames { current: None, idle: Some(source) }
    }
}

impl<R: std::io::BufRead> Read for Frames<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if let Some(frame) = &mut self.current {
                let n = frame.read(buf)?;
                if n > 0 || buf.is_empty() {
                    return Ok(n);
                }
                self.idle = self.current.take().map(ruzstd::decoding::StreamingDecoder::into_inner);
            }
            let Some(mut source) = self.idle.take() else {
                return Ok(0);
            };
            if source.fill_buf()?.is_empty() {
                self.idle = Some(source);
                return Ok(0);
            }
            self.current = Some(ruzstd::decoding::StreamingDecoder::new(source).map_err(std::io::Error::other)?);
        }
    }
}

/// The tar as it is read, counted, and refused past [`MOST_SCANNED`].
struct Input<'a> {
    inner: &'a mut dyn Read,
    read: u64,
    stop: &'a AtomicBool,
}

impl Input<'_> {
    fn exact(&mut self, buf: &mut [u8]) -> Result<(), Refusal> {
        if self.stop.load(Ordering::SeqCst) {
            return Err(Refusal::Stopped);
        }
        self.read += buf.len() as u64;
        if self.read > MOST_SCANNED {
            return Err(Refusal::TooLarge);
        }
        self.inner.read_exact(buf).map_err(|_| Refusal::Unreadable)
    }

    /// Drops `count` bytes.
    fn skip(&mut self, count: u64) -> Result<(), Refusal> {
        self.through(count, &mut std::io::sink())
    }

    /// Passes `count` bytes to `out`, a piece at a time.
    fn through(&mut self, count: u64, out: &mut dyn Write) -> Result<(), Refusal> {
        let mut buffer = vec![0u8; PIECE.min(count as usize)];
        let mut left = count;
        while left > 0 {
            let want = left.min(PIECE as u64) as usize;
            self.exact(&mut buffer[..want])?;
            out.write_all(&buffer[..want]).map_err(|_| Refusal::Output)?;
            left -= want as u64;
        }
        Ok(())
    }

    /// Reads `count` bytes, at most [`MOST_SMALL`], and drops `pad`.
    fn small(&mut self, count: u64, pad: u64, too_big: Refusal) -> Result<Vec<u8>, Refusal> {
        if count > MOST_SMALL {
            return Err(too_big);
        }
        let mut bytes = vec![0u8; count as usize];
        self.exact(&mut bytes)?;
        self.skip(pad)?;
        Ok(bytes)
    }
}

/// A number in a tar header: octal, or base-256 when its first byte has its top bit set.
fn tar_number(field: &[u8]) -> Option<u64> {
    if field.first().is_some_and(|first| first & 0x80 != 0) {
        if field[0] & 0x40 != 0 {
            return None;
        }
        let mut value: u64 = u64::from(field[0] & 0x3f);
        for &byte in &field[1..] {
            value = value.checked_mul(256)?.checked_add(u64::from(byte))?;
        }
        return Some(value);
    }
    let text = std::str::from_utf8(field).ok()?;
    let text = text.trim_matches(|c: char| c == '\0' || c == ' ');
    if text.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(text, 8).ok()
}

/// Whether the header's checksum holds, summed as unsigned bytes or as signed ones.
fn checksum_holds(header: &[u8; 512]) -> bool {
    let Some(stated) = tar_number(&header[148..156]) else {
        return false;
    };
    let (mut unsigned, mut signed) = (0i64, 0i64);
    for (at, &byte) in header.iter().enumerate() {
        let byte = if (148..156).contains(&at) { b' ' } else { byte };
        unsigned += i64::from(byte);
        signed += i64::from(byte as i8);
    }
    stated as i64 == unsigned || stated as i64 == signed
}

/// A text field of a header: printable ASCII, then nothing but NULs. `None` for anything else.
fn plain_text(field: &[u8]) -> Option<String> {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    if field[end..].iter().any(|&b| b != 0) || !field[..end].iter().all(|&b| (0x20..0x7f).contains(&b)) {
        return None;
    }
    Some(String::from_utf8_lossy(&field[..end]).into_owned())
}

/// The pax keys a header may have: none of them names an entry or what it links to.
fn pax_key_allowed(key: &str) -> bool {
    matches!(key, "mtime" | "atime" | "ctime" | "size" | "uid" | "gid" | "uname" | "gname") || key.starts_with("SCHILY.") || key.starts_with("LIBARCHIVE.")
}

/// The records of a pax header, read exactly: the `size` it states, if it states one. `None` if a
/// record is malformed, a key comes twice, or a key isn't allowed.
fn pax_size(records: &[u8]) -> Option<Option<u64>> {
    let mut seen: Vec<&str> = Vec::new();
    let mut size = None;
    let mut at = 0;
    while at < records.len() {
        let rest = &records[at..];
        let space = rest.iter().position(|&b| b == b' ')?;
        let digits = std::str::from_utf8(&rest[..space]).ok()?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) || (digits.len() > 1 && digits.starts_with('0')) {
            return None;
        }
        let len: usize = digits.parse().ok()?;
        if len <= space + 1 || len > rest.len() || rest[len - 1] != b'\n' {
            return None;
        }
        let body = std::str::from_utf8(&rest[space + 1..len - 1]).ok()?;
        let (key, value) = body.split_once('=')?;
        if seen.contains(&key) || !pax_key_allowed(key) {
            return None;
        }
        seen.push(key);
        if key == "size" {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            size = Some(value.parse().ok()?);
        }
        at += len;
    }
    Some(size)
}

/// An entry's name in its parts: no leading `/`, no `\`, no empty, `.` or `..` part (one leading
/// `./` aside), and a trailing `/` only on a folder.
fn plain_name(name: &str, folder: bool) -> Option<String> {
    let name = name.strip_prefix("./").unwrap_or(name);
    let name = if folder { name.strip_suffix('/').unwrap_or(name) } else { name };
    if name.is_empty() || name.starts_with('/') || name.contains('\\') || name.starts_with("BZh") {
        return None;
    }
    if name.split('/').any(|part| part.is_empty() || part == "." || part == "..") {
        return None;
    }
    Some(name.to_string())
}

/// Whether `name` would be taken for one of the names that mean something to an engine, on a file
/// system that ignores case, or trailing dots and spaces, without being it.
fn is_alias(name: &str) -> bool {
    let folded = name.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    ["manifest.json", "index.json", "repositories", "oci-layout"].iter().any(|meant| folded == *meant && name != *meant)
}

fn is_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// What an allowed name is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Allowed {
    Folder,
    /// A layer, a config, a legacy layer's json or VERSION: data, passed on as it is.
    Blob,
    Manifest,
    Index,
    Layout,
    Repositories,
}

/// What `name` is, if it is a name an image has.
fn allowed(name: &str) -> Option<Allowed> {
    let parts: Vec<&str> = name.split('/').collect();
    Some(match parts[..] {
        ["manifest.json"] => Allowed::Manifest,
        ["index.json"] => Allowed::Index,
        ["oci-layout"] => Allowed::Layout,
        ["repositories"] => Allowed::Repositories,
        ["blobs"] | ["blobs", "sha256"] => Allowed::Folder,
        ["blobs", "sha256", hex] if is_hex(hex) => Allowed::Blob,
        [hex] if is_hex(hex) => Allowed::Folder,
        [hex, "layer.tar" | "json" | "VERSION"] if is_hex(hex) => Allowed::Blob,
        [file] => match file.rsplit_once('.') {
            Some((hex, "json" | "tar")) if is_hex(hex) => Allowed::Blob,
            _ => return None,
        },
        _ => return None,
    })
}

/// An image's manifest item, with only the keys an image's has, each once.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ManifestItem {
    #[serde(rename = "Config")]
    config: String,
    #[serde(rename = "RepoTags")]
    repo_tags: Option<Vec<String>>,
    #[serde(rename = "Layers")]
    layers: Vec<String>,
    #[serde(rename = "LayerSources", skip_serializing_if = "Option::is_none")]
    layer_sources: Option<BTreeMap<String, Descriptor>>,
}

/// An OCI descriptor, with only its own keys.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Descriptor {
    #[serde(skip_serializing_if = "Option::is_none")]
    media_type: Option<String>,
    digest: String,
    size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    annotations: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    platform: Option<Platform>,
    #[serde(skip_serializing_if = "Option::is_none")]
    urls: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    artifact_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<String>,
}

/// A descriptor's platform, with only its own keys.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Platform {
    architecture: String,
    os: String,
    #[serde(rename = "os.version", skip_serializing_if = "Option::is_none")]
    os_version: Option<String>,
    #[serde(rename = "os.features", skip_serializing_if = "Option::is_none")]
    os_features: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    variant: Option<String>,
}

/// An OCI image index, with only its own keys.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Index {
    schema_version: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    media_type: Option<String>,
    manifests: Vec<Descriptor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    annotations: Option<BTreeMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    artifact_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    subject: Option<Descriptor>,
}

/// Whether `name`, as an image names its tag, is `tag`: Podman puts `localhost/` before a local
/// name, and Docker may say its own registry's name in full.
pub(crate) fn is_tag(name: &str, tag: &str) -> bool {
    let bare = name.strip_prefix("localhost/").or_else(|| name.strip_prefix("docker.io/library/")).unwrap_or(name);
    bare == tag
}

/// Whether `name`, as an image names its tag, is the recipe's: its built tag `recipe`, or a tag
/// loaded from a packed image of it, `recipe` with `-` and 16 hex digits after, which is what a
/// Pack for travel of a loaded image names.
pub(crate) fn is_recipes(name: &str, recipe: &str) -> bool {
    let bare = name.strip_prefix("localhost/").or_else(|| name.strip_prefix("docker.io/library/")).unwrap_or(name);
    bare == recipe
        || bare.strip_prefix(recipe).and_then(|rest| rest.strip_prefix('-')).is_some_and(|hex| {
            hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
}

/// The names an annotation gives an image, which must be the tag.
const NAME_KEYS: [&str; 2] = ["io.containerd.image.name", "org.opencontainers.image.ref.name"];

/// Whether `annotations` name nothing but the recipe's tags, where they name anything: a
/// reference name may be the part after the `:` alone, as Docker writes it.
fn names_only(annotations: &Option<BTreeMap<String, String>>, recipe: &str) -> bool {
    let repository = recipe.rsplit_once(':').map_or("", |(repository, _)| repository);
    annotations.iter().flatten().all(|(key, value)| match key.as_str() {
        "io.containerd.image.name" => is_recipes(value, recipe),
        "org.opencontainers.image.ref.name" => {
            is_recipes(value, recipe) || (!value.contains(':') && is_recipes(&format!("{repository}:{value}"), recipe))
        }
        _ => true,
    })
}

/// The annotations written in place of a descriptor's: the names, as the app says them, each the
/// whole tag (Podman names an image loaded from an OCI layout by its reference name), and the
/// rest as they were.
fn fresh_annotations(annotations: Option<BTreeMap<String, String>>, tag: &str) -> Option<BTreeMap<String, String>> {
    annotations.map(|mut annotations| {
        if annotations.contains_key(NAME_KEYS[0]) {
            annotations.insert(NAME_KEYS[0].to_string(), format!("docker.io/library/{tag}"));
        }
        if annotations.contains_key(NAME_KEYS[1]) {
            annotations.insert(NAME_KEYS[1].to_string(), tag.to_string());
        }
        annotations
    })
}

/// Writes the header of one entry, as the app writes every one: plain ustar, the name in the name
/// field, no prefix, its mode by kind, owned by 0, dated 0, no pax.
fn write_header(out: &mut dyn Write, name: &str, kind: u8, size: u64, link: &str) -> Result<(), Refusal> {
    let mut header = [0u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    let mode: &[u8] = match kind {
        b'5' => b"0000755\0",
        b'2' => b"0000777\0",
        _ => b"0000644\0",
    };
    header[100..108].copy_from_slice(mode);
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    if size < 0o77777777777 {
        header[124..136].copy_from_slice(format!("{size:011o}\0").as_bytes());
    } else {
        header[124] = 0x80;
        header[128..136].copy_from_slice(&size.to_be_bytes());
    }
    header[136..148].copy_from_slice(b"00000000000\0");
    header[156] = kind;
    header[157..157 + link.len()].copy_from_slice(link.as_bytes());
    header[257..263].copy_from_slice(b"ustar\0");
    header[263..265].copy_from_slice(b"00");
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|&b| u32::from(b)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    out.write_all(&header).map_err(|_| Refusal::Output)
}

/// Writes `bytes` as a file called `name`.
fn write_file(out: &mut dyn Write, name: &str, bytes: &[u8]) -> Result<(), Refusal> {
    write_header(out, name, b'0', bytes.len() as u64, "")?;
    out.write_all(bytes).map_err(|_| Refusal::Output)?;
    pad(out, bytes.len() as u64)
}

fn pad(out: &mut dyn Write, size: u64) -> Result<(), Refusal> {
    let pad = size.div_ceil(512) * 512 - size;
    out.write_all(&vec![0u8; pad as usize]).map_err(|_| Refusal::Output)
}

/// The folders written so far, so that each is written once, before what is in it.
struct Folders(HashSet<String>);

impl Folders {
    /// Writes `name`'s folders that aren't written yet.
    fn above(&mut self, out: &mut dyn Write, name: &str) -> Result<(), Refusal> {
        let parts: Vec<&str> = name.split('/').collect();
        for end in 1..parts.len() {
            self.folder(out, &parts[..end].join("/"))?;
        }
        Ok(())
    }

    fn folder(&mut self, out: &mut dyn Write, name: &str) -> Result<(), Refusal> {
        if self.0.insert(name.to_string()) {
            write_header(out, &format!("{name}/"), b'5', 0, "")?;
        }
        Ok(())
    }
}

/// Where a link at `name` to `target` leads, walked from the link's folder: `None` if it climbs
/// out of the archive, has an empty part, or passes through or ends at a link (no chains).
fn link_leads(name: &str, target: &str, links: &HashMap<String, String>) -> Option<String> {
    if target.is_empty() || target.starts_with('/') || target.contains('\\') {
        return None;
    }
    let mut at: Vec<&str> = name.split('/').collect();
    at.pop();
    for part in target.split('/') {
        match part {
            "" => return None,
            "." => {}
            ".." => {
                at.pop()?;
            }
            part => {
                at.push(part);
                if links.contains_key(&at.join("/")) {
                    return None;
                }
            }
        }
    }
    Some(at.join("/"))
}

/// Reads the image's tar from `input`, decompressed, strictly, and writes the fresh tar the engine
/// is to read to `out`, naming only `tag`. The tar must name only the recipe's tags: its built tag
/// `recipe`, or a loaded tag of it. Nothing of the input's headers, prefixes, pax records,
/// manifest or index reaches `out`: only the data of the files an image has, under the app's own
/// headers, the app's own manifest and index, and links that lead plainly to those files. Run with
/// a sink for `out`, it is the check; run again into the engine's stdin, the load. Refused, it says
/// which rule.
pub fn rewrite(input: &mut dyn Read, recipe: &str, tag: &str, out: &mut dyn Write, stop: &AtomicBool) -> Result<(), Refusal> {
    let mut input = Input { inner: input, read: 0, stop };
    let mut folders = Folders(HashSet::new());
    // Always first, so that nothing the engine reads first could be a compression signature.
    folders.folder(out, "blobs")?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut files: HashSet<String> = HashSet::new();
    let mut links: HashMap<String, String> = HashMap::new();
    let mut link_order: Vec<String> = Vec::new();
    let (mut manifest, mut index, mut layout) = (None::<Vec<u8>>, None::<Vec<u8>>, false);
    // The size the pax header before an entry gives it, and whether there was one.
    let mut pax: Option<Option<u64>> = None;
    let mut header = [0u8; 512];
    loop {
        input.exact(&mut header)?;
        if header.iter().all(|&b| b == 0) {
            if pax.is_some() {
                return Err(Refusal::Pax);
            }
            break;
        }
        if !checksum_holds(&header) {
            return Err(Refusal::Checksum);
        }
        if !matches!(&header[257..265], b"ustar\x0000" | b"ustar  \0") {
            return Err(Refusal::Magic);
        }
        // No prefix is ever read: the field, and all after it, must be empty.
        if header[345..512].iter().any(|&b| b != 0) {
            return Err(Refusal::Prefix);
        }
        let size = tar_number(&header[124..136]).ok_or(Refusal::Checksum)?;
        let padded = size.div_ceil(512).checked_mul(512).ok_or(Refusal::Checksum)?;
        let kind = header[156];
        if kind == b'x' {
            if pax.is_some() {
                return Err(Refusal::Pax);
            }
            let records = input.small(size, padded - size, Refusal::Pax)?;
            pax = Some(pax_size(&records).ok_or(Refusal::Pax)?);
            continue;
        }
        if !matches!(kind, b'0' | 0 | b'5' | b'2') {
            return Err(Refusal::Kind);
        }
        if let Some(Some(stated)) = pax.take()
            && stated != size
        {
            return Err(Refusal::Pax);
        }
        let raw = plain_text(&header[..100]).ok_or(Refusal::Name)?;
        let folder = kind == b'5';
        if (folder || kind == b'2') && size != 0 {
            return Err(Refusal::HeaderOnlyData);
        }
        if !folder && raw.ends_with('/') {
            return Err(Refusal::Name);
        }
        let name = plain_name(&raw, folder).ok_or(Refusal::Name)?;
        if is_alias(&name) {
            return Err(Refusal::Alias);
        }
        let what = allowed(&name);
        if kind == b'2' {
            // A link only where a file of an image's goes, and never at what an engine reads first.
            if what != Some(Allowed::Blob) {
                return Err(if what.is_none() && !matches!(name.as_str(), "manifest.json" | "index.json") { Refusal::NotAllowed } else { Refusal::Link });
            }
        } else if what.is_none() {
            return Err(Refusal::NotAllowed);
        }
        let what = what.ok_or(Refusal::NotAllowed)?;
        if folder != (what == Allowed::Folder) {
            return Err(if folder { Refusal::NotAllowed } else { Refusal::Name });
        }
        if !folder && !seen.insert(name.clone()) {
            return Err(Refusal::Twice);
        }
        if kind == b'2' {
            let target = plain_text(&header[157..257]).ok_or(Refusal::Link)?;
            links.insert(name.clone(), target);
            link_order.push(name);
            continue;
        }
        match what {
            Allowed::Folder => folders.folder(out, &name)?,
            Allowed::Blob => {
                folders.above(out, &name)?;
                write_header(out, &name, b'0', size, "")?;
                input.through(size, out)?;
                input.skip(padded - size)?;
                pad(out, size)?;
                files.insert(name);
            }
            Allowed::Manifest => manifest = Some(input.small(size, padded - size, Refusal::Manifest)?),
            Allowed::Index => index = Some(input.small(size, padded - size, Refusal::Index)?),
            Allowed::Layout => {
                input.small(size, padded - size, Refusal::NotAllowed)?;
                layout = true;
            }
            // Read, and never passed on.
            Allowed::Repositories => {
                input.small(size, padded - size, Refusal::NotAllowed)?;
            }
        }
    }
    // The links, now that every file is known: each leads plainly to one.
    let mut leads: HashMap<String, String> = HashMap::new();
    for name in &link_order {
        let target = &links[name];
        let led = link_leads(name, target, &links).ok_or(Refusal::Link)?;
        if !files.contains(&led) {
            return Err(Refusal::Link);
        }
        leads.insert(name.clone(), led);
    }
    let present = |name: &str| files.contains(name) || leads.contains_key(name);
    // The manifest, read with only its own keys, each once, naming only the tag.
    let manifest = manifest.ok_or(Refusal::NoManifest)?;
    let items: Vec<ManifestItem> = serde_json::from_slice(&manifest).map_err(|_| Refusal::Manifest)?;
    if items.is_empty() {
        return Err(Refusal::Manifest);
    }
    let mut fresh = Vec::new();
    for mut item in items {
        match &item.repo_tags {
            Some(tags) if tags.len() == 1 && is_recipes(&tags[0], recipe) => {}
            _ => return Err(Refusal::Manifest),
        }
        if allowed(&item.config) != Some(Allowed::Blob) || item.layers.iter().any(|layer| allowed(layer) != Some(Allowed::Blob)) {
            return Err(Refusal::Manifest);
        }
        if !present(&item.config) || item.layers.iter().any(|layer| !present(layer)) {
            return Err(Refusal::Missing);
        }
        item.repo_tags = Some(vec![tag.to_string()]);
        fresh.push(item);
    }
    let index = match index {
        None => None,
        Some(json) => {
            let mut index: Index = serde_json::from_slice(&json).map_err(|_| Refusal::Index)?;
            let every = index.manifests.iter().chain(index.subject.as_ref());
            for descriptor in every {
                if !names_only(&descriptor.annotations, recipe) {
                    return Err(Refusal::Index);
                }
                let blob = descriptor.digest.strip_prefix("sha256:").filter(|hex| is_hex(hex)).ok_or(Refusal::Index)?;
                if !present(&format!("blobs/sha256/{blob}")) {
                    return Err(Refusal::Missing);
                }
            }
            if !names_only(&index.annotations, recipe) {
                return Err(Refusal::Index);
            }
            for descriptor in &mut index.manifests {
                descriptor.annotations = fresh_annotations(descriptor.annotations.take(), tag);
            }
            index.annotations = fresh_annotations(index.annotations.take(), tag);
            Some(index)
        }
    };
    // What remains is the app's own: the links, then the layout, index and manifest.
    for name in &link_order {
        folders.above(out, name)?;
        write_header(out, name, b'2', 0, &links[name])?;
    }
    if layout {
        write_file(out, "oci-layout", br#"{"imageLayoutVersion":"1.0.0"}"#)?;
    }
    if let Some(index) = index {
        write_file(out, "index.json", &serde_json::to_vec(&index).map_err(|_| Refusal::Index)?)?;
    }
    write_file(out, "manifest.json", &serde_json::to_vec(&fresh).map_err(|_| Refusal::Manifest)?)?;
    out.write_all(&[0u8; 1024]).map_err(|_| Refusal::Output)?;
    out.flush().map_err(|_| Refusal::Output)
}
