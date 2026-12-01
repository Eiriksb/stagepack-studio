//! Getting the Slidev add-on over the network, only when the owner asks: a small index from a
//! fixed https address, the one of the app's own line of add-on interface and Slidev, naming the
//! package, then the package itself. Both are read
//! within hard caps of size and time, and the download is checked against the index, then by
//! its signature, then against the index again by its signed `addon.json`. The index proves
//! nothing; only the signature decides what runs.
//!
//! Nothing personal is sent: each request carries only `User-Agent` and `Accept`, with no
//! cookies and no query string of the app's own. The requests are [`crate::net`]'s; what the
//! app says of each way they fail is said here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

pub use addon_abi::package::Index;
use addon_abi::package::{index_url, read_package, version_numbers as numbers, ADDON_NAME};
use sha2::{Digest, Sha256};
use ureq::unversioned::resolver::{DefaultResolver, Resolver};

use super::{key, SLIDEV_VERSION};
use crate::net::{self, Ask, Failed, allowed, has_user, private_host, MAX_REDIRECTS};

// The addresses are made as the packaging tool makes them, which writes the index, so they can't drift.
pub use addon_abi::package::PACKAGE_PREFIX;

/// Where the index of the app's own line is: the one for add-on interface [`addon_abi::ABI_VERSION`]
/// and Slidev [`SLIDEV_VERSION`]'s major version, in the release tagged `index`. It never moves,
/// so an app keeps finding the last add-on made for it, whatever is published for later apps.
pub static INDEX_URL: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| index_url(addon_abi::ABI_VERSION, SLIDEV_VERSION));

/// The most an index may be.
pub const MAX_INDEX_BYTES: u64 = 64 * 1024;
/// The most a download may be.
pub const MAX_DOWNLOAD_BYTES: u64 = 48 * 1024 * 1024;
/// How long the index may take, from asking to the last byte, redirects and all.
const INDEX_TIME: Duration = Duration::from_secs(20);
/// How long the package may take, in the same way.
const PACKAGE_TIME: Duration = Duration::from_secs(180);
/// How often a cancel is looked for.
const CANCEL_TICK: Duration = Duration::from_millis(50);

/// What the app says when the download page can't be reached at all.
pub const UNREACHABLE: &str = "Couldn't reach the add-on's download page. Check the internet connection, or install it from a file.";
/// What the app says of a download the owner cancelled.
pub const CANCELLED: &str = "The download was cancelled.";

/// Where the add-on is got from: its index, and what the index's package address must start with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub index_url: String,
    pub package_prefix: String,
}

impl Source {
    /// The add-on's releases.
    pub fn official() -> Source {
        Source { index_url: INDEX_URL.clone(), package_prefix: PACKAGE_PREFIX.to_string() }
    }
}

/// The source the app gets the add-on from: [`Source::official`], unless a test put another in
/// its place.
pub fn source() -> Source {
    #[cfg(feature = "test-hooks")]
    if let Some(source) = test_hook().clone() {
        return source;
    }
    Source::official()
}

/// What a test put in place of the official source.
#[cfg(feature = "test-hooks")]
static TEST_SOURCE: std::sync::Mutex<Option<Source>> = std::sync::Mutex::new(None);

#[cfg(feature = "test-hooks")]
fn test_hook() -> std::sync::MutexGuard<'static, Option<Source>> {
    TEST_SOURCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Puts `source` in place of the official one for the whole process, and lets plain http go to
/// its addresses if they are on `http://127.0.0.1:<port>/`, and to no other.
#[cfg(feature = "test-hooks")]
pub fn set_source_for_test(source: Source) {
    for url in [&source.index_url, &source.package_prefix] {
        if let Some(rest) = url.strip_prefix("http://127.0.0.1:") {
            let port = rest.split('/').next().unwrap_or("");
            if rest.len() > port.len() {
                net::allow_loopback_for_test(url);
            }
        }
    }
    *test_hook() = Some(source);
}

/// How many requests the app has sent since it started, to any address: [`net::requests_for_test`].
#[cfg(feature = "test-hooks")]
pub use crate::net::requests_for_test;

/// Why the app won't go to `url`, the address it was sent to after `redirects` redirects.
fn refusal(url: &str, redirects: usize) -> String {
    let first = redirects == 0;
    if has_user(url) {
        return if first {
            "The add-on's download address has a user name in it, so the app won't go there.".into()
        } else {
            "The add-on's download page sent the app on to an address with a user name in it, so it stopped there.".into()
        };
    }
    if url.starts_with("https://") && private_host(url) {
        return private_refusal(redirects);
    }
    if first {
        "The add-on's download address isn't an https one, so the app won't go there.".into()
    } else {
        "The add-on's download page sent the app on to an address that isn't https, so it stopped there.".into()
    }
}

/// What the app says of an address on this computer or a private network, after `redirects`.
fn private_refusal(redirects: usize) -> String {
    if redirects == 0 {
        "The add-on's download address leads to a local or private address, so the app won't go there.".into()
    } else {
        "The add-on's download page sent the app on to a local or private address, so it stopped there.".into()
    }
}

/// The index of the app's line from `source`, if it is one the app takes. `cancel` stops it.
pub fn check(source: &Source, cancel: &AtomicBool) -> Result<Index, String> {
    if !allowed(&source.index_url) {
        return Err("The add-on's index isn't at an https address, so the app won't ask for it.".into());
    }
    let bytes = fetch(&source.index_url, What::Index, cancel, &|_, _| {})?;
    let index = parse_index(&bytes)?;
    validate(source, &index)?;
    Ok(index)
}

/// The index in `bytes`, or why it isn't one.
fn parse_index(bytes: &[u8]) -> Result<Index, String> {
    let looks_like_json = bytes.iter().find(|byte| !byte.is_ascii_whitespace()) == Some(&b'{');
    if !looks_like_json {
        return Err("The page the app got isn't the add-on's index; the network may want a sign-in first. Check the internet connection, or install it from a file.".into());
    }
    // serde's own words would carry the server's (an unknown field is named in them), so only
    // where it stopped is said.
    serde_json::from_slice(bytes).map_err(|error| format!("The add-on's index can't be read (line {}, column {}).", error.line(), error.column()))
}

/// Why `index` isn't one the app takes from `source`, if it isn't.
fn validate(source: &Source, index: &Index) -> Result<(), String> {
    if index.name != ADDON_NAME {
        return Err("The add-on's index offers another add-on than the Slidev add-on.".into());
    }
    if numbers(&index.version).is_none() {
        return Err("The add-on's index gives a version that isn't three numbers.".into());
    }
    if index.abi != addon_abi::ABI_VERSION {
        return Err(format!("The add-on on offer is made for add-on interface {}, where the app takes {}.", index.abi, addon_abi::ABI_VERSION));
    }
    if index.slidev != SLIDEV_VERSION {
        // Said back only if it is a version, so that none of the server's words are.
        return Err(if numbers(&index.slidev).is_some() && index.slidev.len() <= 32 {
            format!("The add-on on offer writes for Slidev {}, where Stagepack's talks are for Slidev {SLIDEV_VERSION}.", index.slidev)
        } else {
            format!("The add-on on offer writes for another Slidev than Stagepack's talks, which are for Slidev {SLIDEV_VERSION}.")
        });
    }
    if index.size == 0 || index.size > MAX_DOWNLOAD_BYTES {
        return Err(format!("The add-on's index gives a size of {} bytes, where a download may be 1 byte to {} MiB.", index.size, MAX_DOWNLOAD_BYTES >> 20));
    }
    if index.sha256.len() != 64 || !index.sha256.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) {
        return Err("The add-on's index gives a sha256 that isn't 64 lowercase hex digits.".into());
    }
    let in_releases = index.url.strip_prefix(source.package_prefix.as_str()).is_some_and(|rest| {
        !rest.is_empty()
            && rest.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'/'))
            && rest.split('/').all(|part| !part.is_empty() && part != "." && part != "..")
    });
    if !in_releases || !allowed(&index.url) {
        return Err("The add-on's index points somewhere other than the add-on's releases, so it was refused.".into());
    }
    Ok(())
}

/// The package `index` names, from `source`, if it is what the index says, its signature holds,
/// and its signed `addon.json` agrees with the index. `progress` is told the bytes had so far
/// and the bytes in all; `cancel` stops it. Nothing is written anywhere.
pub fn download(source: &Source, index: &Index, cancel: &AtomicBool, progress: &dyn Fn(u64, u64)) -> Result<Vec<u8>, String> {
    validate(source, index)?;
    let bytes = fetch(&index.url, What::Package(index.size), cancel, progress)?;
    if bytes.len() as u64 != index.size {
        return Err(format!("The download is {} bytes, where the add-on's index gives a size of {}, so it was refused.", bytes.len(), index.size));
    }
    let digest: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    if digest != index.sha256 {
        return Err("The download's sha256 doesn't match the add-on's index, so it was refused.".into());
    }
    let package = read_package(&bytes, &key::addon_key())?;
    let signed = &package.manifest;
    for (field, signed, offered) in [
        ("name", signed.name.clone(), index.name.clone()),
        ("version", signed.version.clone(), index.version.clone()),
        ("interface", signed.abi.to_string(), index.abi.to_string()),
        ("Slidev version", signed.slidev.clone(), index.slidev.clone()),
    ] {
        if signed != offered {
            return Err(format!(
                "The add-on's signed addon.json gives the {field} {}, where its index gives {}, so it was refused.",
                slides_components::shortened(&signed, 40),
                slides_components::shortened(&offered, 40)
            ));
        }
    }
    Ok(bytes)
}

/// Whether `offered` is a later version than `installed`. One on offer that isn't three numbers
/// is never later. One installed that isn't, as one from a file may be, is older than any that
/// is, so that it can always be updated.
pub fn newer(installed: &str, offered: &str) -> bool {
    match (numbers(installed), numbers(offered)) {
        (_, None) => false,
        (None, Some(_)) => true,
        (Some(installed), Some(offered)) => offered > installed,
    }
}

/// What is being fetched, for its caps and sentences.
#[derive(Clone, Copy)]
enum What {
    Index,
    /// The package, of the size its index gives.
    Package(u64),
}

impl What {
    /// The most that is read: the package no more than its index's size.
    fn cap(self) -> u64 {
        match self {
            What::Index => MAX_INDEX_BYTES,
            What::Package(size) => size.min(MAX_DOWNLOAD_BYTES),
        }
    }

    fn time(self) -> Duration {
        match self {
            What::Index => INDEX_TIME,
            What::Package(_) => PACKAGE_TIME,
        }
    }

    fn too_large(self) -> String {
        match self {
            What::Index => "The add-on's index is larger than 64 KiB, so it was refused.".into(),
            What::Package(size) => format!(
                "The download is larger than the {} bytes its index gives (a download may be at most {} MiB), so it was refused.",
                size.min(MAX_DOWNLOAD_BYTES),
                MAX_DOWNLOAD_BYTES >> 20
            ),
        }
    }

    fn too_slow(self) -> String {
        match self {
            What::Index => "The add-on's download page took longer than 20 seconds to answer. Check the internet connection, or install it from a file.".into(),
            What::Package(_) => "The download took longer than 3 minutes, so it was stopped. Check the internet connection, or install it from a file.".into(),
        }
    }
}

/// What the fetching thread tells the caller.
enum Said {
    Progress(u64, u64),
    Done(Result<Vec<u8>, String>),
}

/// The body at `url`, read on a thread of its own so that `cancel` is seen within a tick
/// whatever the network does; the thread, left behind, stops at its next read or its time.
fn fetch(url: &str, what: What, cancel: &AtomicBool, progress: &dyn Fn(u64, u64)) -> Result<Vec<u8>, String> {
    if cancel.load(Ordering::SeqCst) {
        return Err(CANCELLED.into());
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (tell, told) = mpsc::channel();
    let url = url.to_string();
    let stopped = stop.clone();
    std::thread::Builder::new()
        .name("addon-fetch".into())
        .spawn(move || {
            let result = fetch_here(&url, what, &stopped, &tell);
            let _ = tell.send(Said::Done(result));
        })
        .map_err(|_| "The download couldn't be started.".to_string())?;
    loop {
        match told.recv_timeout(CANCEL_TICK) {
            Ok(Said::Progress(done, total)) => progress(done, total),
            Ok(Said::Done(result)) => return result,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err("The download stopped unexpectedly.".into()),
        }
        if cancel.load(Ordering::SeqCst) {
            stop.store(true, Ordering::SeqCst);
            return Err(CANCELLED.into());
        }
    }
}

/// [`fetch`], on the fetching thread: follows up to [`MAX_REDIRECTS`] redirects, each to an
/// allowed address only, then reads the body within the cap.
fn fetch_here(url: &str, what: What, stop: &AtomicBool, tell: &mpsc::Sender<Said>) -> Result<Vec<u8>, String> {
    fetch_via(url, what, stop, tell, &DefaultResolver::default)
}

/// [`fetch_here`], with names resolved by what `resolver` makes, keeping only global addresses.
fn fetch_via<R: Resolver>(url: &str, what: What, stop: &AtomicBool, tell: &mpsc::Sender<Said>, resolver: &dyn Fn() -> R) -> Result<Vec<u8>, String> {
    let total = match what {
        What::Package(size) => size,
        What::Index => 0,
    };
    let progress = |done: u64| {
        let _ = tell.send(Said::Progress(done, total));
    };
    let length = match what {
        What::Package(size) => Some(size),
        What::Index => None,
    };
    let ask = Ask { url, cap: what.cap(), time: what.time(), accept: "application/octet-stream", same_origin: false, length, progress: &progress };
    net::get_via(&ask, stop, resolver).map_err(|failed| match failed {
        Failed::Refused { url, redirects } => refusal(&url, redirects),
        Failed::Private { redirects } => private_refusal(redirects),
        // Not asked for: the add-on's releases are sent on to another host.
        Failed::OtherOrigin => refusal(url, 0),
        Failed::NoLocation(status) => format!("The add-on's download page answered {status} with nowhere to go on to."),
        Failed::TooManyRedirects => format!("The add-on's download page sent the app on more than {MAX_REDIRECTS} times, so it stopped (too many redirects)."),
        Failed::Status(status) => format!("The add-on's download page answered {status} instead of the file, so nothing was downloaded."),
        Failed::Unreachable => UNREACHABLE.into(),
        Failed::Insecure => "The add-on's download page couldn't be reached securely (its certificate or connection didn't check out). Check the internet connection, or install it from a file.".into(),
        Failed::TooSlow => what.too_slow(),
        Failed::TooLarge => what.too_large(),
        Failed::LengthDiffers(length) => format!("The download page gives a length of {length} bytes, where the add-on's index gives a size of {total}, so it was refused."),
        Failed::BrokeOff => "The download broke off part way. Check the internet connection, and try again or install it from a file.".into(),
        Failed::Cancelled => CANCELLED.into(),
    })
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

    use ureq::unversioned::resolver::ResolvedSocketAddrs;
    use ureq::unversioned::transport::NextTimeout;

    use super::*;

    /// A resolver of the test's own, finding `found` for every name.
    #[derive(Debug)]
    struct Stub(Vec<SocketAddr>);

    impl Resolver for Stub {
        fn resolve(&self, _: &ureq::http::Uri, _: &ureq::config::Config, _: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
            let mut found = self.empty();
            for address in &self.0 {
                found.push(*address);
            }
            Ok(found)
        }
    }

    fn addresses(list: &[&str]) -> Vec<SocketAddr> {
        list.iter().map(|address| address.parse().unwrap()).collect()
    }

    #[test]
    fn a_name_resolving_to_a_private_address_is_refused_in_one_sentence() {
        let (tell, _told) = mpsc::channel();
        let stub = || Stub(addresses(&["192.168.1.1:443", "[fd00::1]:443"]));
        let refused = fetch_via("https://rebound.example/index.json", What::Index, &AtomicBool::new(false), &tell, &stub).unwrap_err();
        assert_eq!(refused, "The add-on's download address leads to a local or private address, so the app won't go there.");
    }

    #[test]
    fn the_official_addresses_pass_the_checks() {
        for url in [INDEX_URL.as_str(), &format!("{PACKAGE_PREFIX}slidev-v0.1.0/slidev-0.1.0.spaddon")] {
            assert!(allowed(url) && !private_host(url), "{url}");
        }
        // And where GitHub sends a release's file on to, signed query string and all.
        for url in [
            "https://release-assets.githubusercontent.com/github-production-release-asset/1/2?sp=r&sv=2018-11-09&sr=b&spr=https&se=2026-11-24T10%3A00%3A00Z&sig=abc%2Bdef%3D",
            "https://objects.githubusercontent.com/github-production-release-asset-2e65be/1/2?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Credential=a%2F20261124%2Fus-east-1",
        ] {
            assert!(allowed(url), "{url}");
        }
    }

    #[test]
    fn a_user_name_before_the_host_has_its_own_sentence() {
        assert_eq!(refusal("https://user@example.com/x", 0), "The add-on's download address has a user name in it, so the app won't go there.");
        assert_eq!(refusal("https://user@example.com/x", 1), "The add-on's download page sent the app on to an address with a user name in it, so it stopped there.");
        // An @ in the query string is no user name.
        assert!(!has_user("https://example.com/x?a=b@c"));
    }
}
