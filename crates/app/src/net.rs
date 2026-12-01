//! The app's careful HTTP, for everything it gets over the network: the Slidev add-on, and a
//! background map's tiles. Only https is asked, of a host on the internet at large: a name is
//! connected to only at its global addresses, whatever it resolves to, and a host written as a
//! local or private one is refused before anything is sent. What is read is held within a size
//! and a time, redirects are followed only so far, and each request carries only `User-Agent`
//! and `Accept`, with no cookies, no `Accept-Encoding` and no query string of the app's own.
//!
//! With the test hook, plain http may go to the loopback origins a test allowed, and to no other.

use std::io::Read as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::NextTimeout;

/// How long connecting may take.
const CONNECT_TIME: Duration = Duration::from_secs(10);
/// The most redirects followed.
pub(crate) const MAX_REDIRECTS: usize = 5;
/// How much is read at a time, between looks at the stop.
const CHUNK: usize = 64 * 1024;

/// Why [`get_capped`] got nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetFailure {
    /// The host couldn't be reached, or broke off.
    Unreachable,
    /// It took longer than the time given.
    TooSlow,
    /// It was larger than the cap.
    TooLarge,
    /// It answered with this status instead.
    Status(u16),
    /// The address, or one it sent the app on to, is one the app won't go to.
    Refused,
    /// The stop was set.
    Cancelled,
}

/// The body at `url`, if it is at most `cap` bytes and comes within `time`, redirects and all,
/// asked for with `Accept: accept`. Only redirects on `url`'s own origin are followed; one to
/// another host is refused. `stop` is looked at between reads.
pub fn get_capped(url: &str, cap: u64, time: Duration, accept: &str, stop: &AtomicBool) -> Result<Vec<u8>, NetFailure> {
    let ask = Ask { url, cap, time, accept, same_origin: true, length: None, progress: &|_| {} };
    get_via(&ask, stop, &DefaultResolver::default).map_err(|failed| match failed {
        Failed::Refused { .. } | Failed::Private { .. } | Failed::OtherOrigin | Failed::TooManyRedirects => NetFailure::Refused,
        Failed::NoLocation(status) | Failed::Status(status) => NetFailure::Status(status),
        Failed::Unreachable | Failed::Insecure | Failed::BrokeOff => NetFailure::Unreachable,
        Failed::TooSlow => NetFailure::TooSlow,
        Failed::TooLarge | Failed::LengthDiffers(_) => NetFailure::TooLarge,
        Failed::Cancelled => NetFailure::Cancelled,
    })
}

/// What is asked for, by [`get_via`].
pub(crate) struct Ask<'a> {
    pub url: &'a str,
    /// The most that is read.
    pub cap: u64,
    /// How long it may take, from asking to the last byte, redirects and all.
    pub time: Duration,
    pub accept: &'a str,
    /// Whether redirects are followed only on `url`'s own origin.
    pub same_origin: bool,
    /// The length the body must be, if its length is said.
    pub length: Option<u64>,
    /// Told the bytes had so far, after each read.
    pub progress: &'a dyn Fn(u64),
}

/// Why [`get_via`] got nothing, in enough detail for the add-on's sentences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Failed {
    /// `url`, reached after `redirects` redirects, isn't one the app may ask: not https, a user
    /// name before its host, or a host written as a local or private one.
    Refused { url: String, redirects: usize },
    /// A name that resolved only to local or private addresses, after `redirects` redirects.
    Private { redirects: usize },
    /// A redirect to another origin, where only the same one is followed.
    OtherOrigin,
    /// A redirect with this status and nowhere to go on to.
    NoLocation(u16),
    TooManyRedirects,
    /// An answer of this status, not 200.
    Status(u16),
    Unreachable,
    /// The connection couldn't be made securely.
    Insecure,
    TooSlow,
    TooLarge,
    /// The body's said length, where another was wanted.
    LengthDiffers(u64),
    /// The body broke off part way.
    BrokeOff,
    Cancelled,
}

/// What a test allowed: the loopback origins plain http may go to.
#[cfg(feature = "test-hooks")]
static TEST_ORIGINS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

#[cfg(feature = "test-hooks")]
fn test_origins() -> std::sync::MutexGuard<'static, Vec<String>> {
    TEST_ORIGINS.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Lets plain http go to `url`'s origin, for the whole process, if it is `http://127.0.0.1:<port>`,
/// and to no other.
#[cfg(feature = "test-hooks")]
pub fn allow_loopback_for_test(url: &str) {
    if let Some(rest) = url.strip_prefix("http://127.0.0.1:") {
        let port = rest.split('/').next().unwrap_or("");
        if !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()) {
            let origin = format!("http://127.0.0.1:{port}");
            let mut origins = test_origins();
            if !origins.contains(&origin) {
                origins.push(origin);
            }
        }
    }
}

/// How many requests the app has sent, for the tests that pin when it does.
#[cfg(feature = "test-hooks")]
static REQUESTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// How many requests the app has sent since it started, for anything, to any address.
#[cfg(feature = "test-hooks")]
pub fn requests_for_test() -> usize {
    REQUESTS.load(Ordering::SeqCst)
}

/// Whether `url` is one the app may ask: https, or a loopback address a test allowed.
pub(crate) fn allowed(url: &str) -> bool {
    if url.bytes().any(|byte| !byte.is_ascii_graphic()) || url.contains('\\') {
        return false;
    }
    if url.starts_with("https://") && url.len() > "https://".len() && !private_host(url) {
        return true;
    }
    #[cfg(feature = "test-hooks")]
    if test_origins().iter().any(|origin| url.strip_prefix(origin.as_str()).is_some_and(|rest| rest.starts_with('/'))) {
        return true;
    }
    false
}

/// Whether `url` names a user before its host, which only hides which host it is.
pub(crate) fn has_user(url: &str) -> bool {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or("").contains('@')
}

/// Whether `url`'s host is written as one that isn't on the internet at large: `localhost`, an
/// address [`global`] refuses, or one written as a number the resolver might read as such (as
/// `2130706433` or `0x7f.1`), or a user name before it. A name is looked at once it's resolved,
/// by [`GlobalOnly`], which keeps only the addresses [`global`] takes.
pub(crate) fn private_host(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else { return true };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if has_user(url) {
        return true;
    }
    let host = if let Some(v6) = authority.strip_prefix('[') {
        let Some((v6, _)) = v6.split_once(']') else { return true };
        return match v6.parse::<Ipv6Addr>() {
            Ok(address) => !global(IpAddr::V6(address)),
            Err(_) => true,
        };
    } else {
        authority.rsplit_once(':').map_or(authority, |(host, _)| host)
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    // No top-level name starts with a digit: such a host is a number, which only a dotted IPv4
    // address of four parts may be, and a global one.
    let last = host.rsplit('.').next().unwrap_or("");
    if last.starts_with(|c: char| c.is_ascii_digit()) {
        return match host.parse::<Ipv4Addr>() {
            Ok(address) => !global(IpAddr::V4(address)),
            Err(_) => true,
        };
    }
    false
}

/// Whether `address` is on the internet at large: not this computer's, a private or local
/// network's, a carrier's shared space, one set aside for benchmarks, documentation, multicast
/// or later use, nor an IPv6 address that only carries an IPv4 one. A NAT64 or 6to4 address is
/// as global as the IPv4 address it carries.
pub(crate) fn global(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => global_v4(v4),
        IpAddr::V6(v6) => global_v6(v6),
    }
}

fn global_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    let refused = a == 0 // this network, and unspecified
        || a == 10 // private
        || a == 127 // loopback
        || (a == 100 && (b & 0xc0) == 64) // shared carrier-grade NAT, 100.64/10
        || (a == 169 && b == 254) // link-local
        || (a == 172 && (b & 0xf0) == 16) // private
        || (a == 192 && b == 168) // private
        || (a == 192 && b == 0 && c == 0) // IETF protocol assignments
        || (a == 192 && b == 0 && c == 2) // documentation
        || (a == 192 && b == 88 && c == 99) // 6to4 relay anycast, deprecated
        || (a == 198 && (b & 0xfe) == 18) // benchmarking, 198.18/15
        || (a == 198 && b == 51 && c == 100) // documentation
        || (a == 203 && b == 0 && c == 113) // documentation
        || a >= 224; // multicast 224/4, reserved 240/4 and broadcast
    !refused
}

fn global_v6(address: Ipv6Addr) -> bool {
    let s = address.segments();
    let carried = |high: u16, low: u16| Ipv4Addr::from((u32::from(high) << 16) | u32::from(low));
    // NAT64's well-known prefix, 64:ff9b::/96, and 6to4, 2002::/16: as global as what they carry.
    if s[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return global_v4(carried(s[6], s[7]));
    }
    if s[0] == 0x2002 {
        return global_v4(carried(s[1], s[2]));
    }
    let refused = s[..5] == [0; 5] && (s[5] == 0 || s[5] == 0xffff) // IPv4-compatible (with :: and ::1) and IPv4-mapped
        || s[..6] == [0, 0, 0, 0, 0xffff, 0] // IPv4-translated
        || (s[0] == 0x64 && s[1] == 0xff9b && s[2] == 1) // NAT64 for local use, 64:ff9b:1::/48
        || s[..4] == [0x100, 0, 0, 0] // discard only, 100::/64
        || (s[0] == 0x2001 && s[1] < 0x0200) // IETF protocol assignments, 2001::/23 (Teredo, benchmarking, ORCHID)
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        || s[0] == 0x5f00 // segment routing, 5f00::/16
        || (s[0] == 0x3fff && s[1] < 0x1000) // documentation, 3fff::/20
        || (s[0] & 0xfe00) == 0xfc00 // unique local, fc00::/7
        || (s[0] & 0xffc0) == 0xfe80 // link-local
        || (s[0] & 0xffc0) == 0xfec0 // site-local, fec0::/10
        || (s[0] & 0xff00) == 0xff00; // multicast
    !refused
}

/// A resolver that keeps only the [`global`] addresses `inner` finds for a name, so that a name
/// that resolves to this computer or a private network, or is made to later, is never connected
/// to; and refuses the connection, setting `refused`, when none are left. The proxy the
/// environment names is resolved as it is, since the owner chose it, and the app's addresses are
/// then resolved by the proxy. With the test hook, so are the loopback origins a test allowed.
#[derive(Debug)]
pub(crate) struct GlobalOnly<R> {
    pub inner: R,
    pub refused: Arc<AtomicBool>,
}

impl<R: Resolver> Resolver for GlobalOnly<R> {
    fn resolve(&self, uri: &ureq::http::Uri, config: &ureq::config::Config, timeout: NextTimeout) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let found = self.inner.resolve(uri, config, timeout)?;
        let is_proxy = config.proxy().is_some_and(|proxy| {
            uri.host().is_some_and(|host| host.eq_ignore_ascii_case(proxy.host())) && uri.port_u16().or_else(|| default_port(uri)) == Some(proxy.port())
        });
        if is_proxy || test_origin(uri) {
            return Ok(found);
        }
        let mut kept = self.inner.empty();
        for address in found.iter().filter(|address| global(address.ip())) {
            kept.push(*address);
        }
        if kept.is_empty() {
            self.refused.store(true, Ordering::SeqCst);
            return Err(ureq::Error::HostNotFound);
        }
        Ok(kept)
    }
}

fn default_port(uri: &ureq::http::Uri) -> Option<u16> {
    match uri.scheme_str() {
        Some("https") => Some(443),
        Some("http") => Some(80),
        _ => None,
    }
}

/// Whether `uri` is on a loopback origin a test allowed.
#[cfg(feature = "test-hooks")]
fn test_origin(uri: &ureq::http::Uri) -> bool {
    let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else { return false };
    let origin = format!("{scheme}://{authority}");
    test_origins().contains(&origin)
}

#[cfg(not(feature = "test-hooks"))]
fn test_origin(_: &ureq::http::Uri) -> bool {
    false
}

/// Whether the requests to `url` skip a proxy the environment names: only a test's own server.
fn is_loopback(url: &str) -> bool {
    url.starts_with("http://127.0.0.1:")
}

/// `url`'s scheme and authority, lowercased.
fn origin(url: &str) -> String {
    let scheme_end = url.find("://").map_or(0, |at| at + 3);
    let end = url[scheme_end..].find(['/', '?', '#']).map_or(url.len(), |at| scheme_end + at);
    url[..end].to_ascii_lowercase()
}

/// What `ask` names, with names resolved by what `resolver` makes, keeping only global
/// addresses: follows up to [`MAX_REDIRECTS`] redirects, each to an allowed address only, then
/// reads the body within the cap.
pub(crate) fn get_via<R: Resolver>(ask: &Ask, stop: &AtomicBool, resolver: &dyn Fn() -> R) -> Result<Vec<u8>, Failed> {
    if stop.load(Ordering::SeqCst) {
        return Err(Failed::Cancelled);
    }
    let deadline = Instant::now() + ask.time;
    let first_origin = origin(ask.url);
    let mut url = ask.url.to_string();
    let mut redirects = 0;
    let response = loop {
        if !allowed(&url) {
            return Err(Failed::Refused { url, redirects });
        }
        if ask.same_origin && origin(&url) != first_origin {
            return Err(Failed::OtherOrigin);
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Failed::TooSlow);
        }
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .user_agent(concat!("stagepack-studio/", env!("CARGO_PKG_VERSION")))
            .accept(ask.accept)
            .accept_encoding("")
            .timeout_connect(Some(CONNECT_TIME))
            .timeout_global(Some(left));
        // ureq refuses plain http itself too, so that only the test hook can open it.
        #[cfg(not(feature = "test-hooks"))]
        let config = config.https_only(true);
        #[cfg(feature = "test-hooks")]
        let config = config.https_only(!is_loopback(&url));
        let config = if is_loopback(&url) { config.proxy(None) } else { config };
        let refused = Arc::new(AtomicBool::new(false));
        let agent = ureq::Agent::with_parts(config.build(), ureq::unversioned::transport::DefaultConnector::default(), GlobalOnly { inner: resolver(), refused: refused.clone() });
        #[cfg(feature = "test-hooks")]
        REQUESTS.fetch_add(1, Ordering::SeqCst);
        let response = agent.get(&url).call().map_err(|error| if refused.load(Ordering::SeqCst) { Failed::Private { redirects } } else { before_response(error) })?;
        if stop.load(Ordering::SeqCst) {
            return Err(Failed::Cancelled);
        }
        let status = response.status().as_u16();
        if (300..400).contains(&status) && status != 304 {
            let location = response.headers().get("location").and_then(|value| value.to_str().ok()).map(str::to_string);
            let Some(location) = location else {
                return Err(Failed::NoLocation(status));
            };
            redirects += 1;
            if redirects > MAX_REDIRECTS {
                return Err(Failed::TooManyRedirects);
            }
            url = resolved(&url, &location);
            continue;
        }
        if status != 200 {
            return Err(Failed::Status(status));
        }
        break response;
    };
    let body = response.into_body();
    if let (Some(wanted), Some(length)) = (ask.length, body.content_length())
        && length != wanted
    {
        return Err(Failed::LengthDiffers(length));
    }
    if body.content_length().is_some_and(|length| length > ask.cap) {
        return Err(Failed::TooLarge);
    }
    let mut reader = body.into_reader().take(ask.cap + 1);
    let mut bytes = Vec::new();
    let mut chunk = vec![0; CHUNK];
    loop {
        if stop.load(Ordering::SeqCst) {
            return Err(Failed::Cancelled);
        }
        let read = match reader.read(&mut chunk) {
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                return Err(match ureq::Error::from(error) {
                    ureq::Error::Timeout(_) => Failed::TooSlow,
                    _ => Failed::BrokeOff,
                });
            }
        };
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read]);
        if bytes.len() as u64 > ask.cap {
            return Err(Failed::TooLarge);
        }
        (ask.progress)(bytes.len() as u64);
    }
    Ok(bytes)
}

/// The address `location` names, from a response to `url`: as it is if it has a scheme, or on
/// `url`'s origin if it is a path. Anything else is left as it is, to be refused.
fn resolved(url: &str, location: &str) -> String {
    let scheme_end = url.find("://").map_or(0, |at| at + 3);
    if location.starts_with("//") {
        return format!("{}{location}", &url[..scheme_end.saturating_sub(2)]);
    }
    if location.starts_with('/') {
        let origin_end = url[scheme_end..].find(['/', '?', '#']).map_or(url.len(), |at| scheme_end + at);
        return format!("{}{location}", &url[..origin_end]);
    }
    location.to_string()
}

/// What `error`, met before any answer came, is.
fn before_response(error: ureq::Error) -> Failed {
    match error {
        ureq::Error::Timeout(ureq::Timeout::Connect | ureq::Timeout::Resolve) => Failed::Unreachable,
        ureq::Error::Timeout(_) => Failed::TooSlow,
        ureq::Error::Tls(_) => Failed::Insecure,
        _ => Failed::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;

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

    fn resolved(found: &[&str], uri: &str, config: &ureq::config::Config) -> (Result<Vec<SocketAddr>, ureq::Error>, bool) {
        let refused = Arc::new(AtomicBool::new(false));
        let resolver = GlobalOnly { inner: Stub(addresses(found)), refused: refused.clone() };
        let result = resolver.resolve(&uri.parse().unwrap(), config, NextTimeout::default()).map(|kept| kept.to_vec());
        (result, refused.load(Ordering::SeqCst))
    }

    const REFUSED: &[&str] = &[
        "0.0.0.0", "0.1.2.3", "10.1.2.3", "100.64.0.1", "100.127.255.254", "127.0.0.1", "127.9.9.9", "169.254.169.254", "172.16.0.1",
        "172.31.255.255", "192.0.0.8", "192.0.2.1", "192.168.1.1", "198.18.0.1", "198.19.255.255", "198.51.100.7", "203.0.113.9", "224.0.0.1",
        "239.255.255.250", "240.0.0.1", "255.255.255.255", "::", "::1", "::127.0.0.1", "::8.8.8.8", "::ffff:127.0.0.1", "::ffff:8.8.8.8",
        "::ffff:0:8.8.8.8", "64:ff9b::7f00:1", "64:ff9b::a00:1", "64:ff9b:1::808:808", "2002:7f00:1::", "2002:c0a8:101::1", "100::1",
        "2001:db8::1", "2001::1", "2001:2::1", "2001:1ff::1", "5f00::1", "192.88.99.1", "3fff::1", "fc00::1", "fd12:3456::1", "fe80::1", "febf::1", "fec0::1", "feff::1", "ff02::1", "ff0e::1",
    ];

    const KEPT: &[&str] = &[
        "8.8.8.8", "140.82.121.3", "185.199.108.133", "1.1.1.1", "100.63.255.255", "100.128.0.1", "172.15.255.255", "172.32.0.1", "198.17.255.255",
        "198.20.0.1", "223.255.255.255", "2606:50c0:8000::153", "2a00:1450:4001:80b::200e", "64:ff9b::808:808", "2002:808:808::1", "2001:db9::1", "2001:200::1", "192.88.98.1",
        "3fff:1000::1",
    ];

    #[test]
    fn only_global_addresses_are_global() {
        for address in REFUSED {
            assert!(!global(address.parse().unwrap()), "{address} is not global");
        }
        for address in KEPT {
            assert!(global(address.parse().unwrap()), "{address} is global");
        }
    }

    #[test]
    fn a_name_is_connected_to_only_at_its_global_addresses() {
        let config = ureq::config::Config::default();
        let (kept, refused) = resolved(&["10.0.0.1:443", "140.82.121.3:443", "[::1]:443", "[2606:50c0:8000::153]:443"], "https://github.com/x", &config);
        assert_eq!(kept.unwrap(), addresses(&["140.82.121.3:443", "[2606:50c0:8000::153]:443"]));
        assert!(!refused);

        // A name with none, as one made to resolve to this computer or a private network.
        for address in REFUSED {
            let found = format!("{}:443", if address.contains(':') { format!("[{address}]") } else { address.to_string() });
            let (kept, refused) = resolved(&[found.as_str()], "https://rebound.example/x", &config);
            assert!(matches!(kept, Err(ureq::Error::HostNotFound)), "{address}: {kept:?}");
            assert!(refused, "{address}");
        }
    }

    #[test]
    fn the_proxy_the_environment_names_is_resolved_as_it_is() {
        let proxy = ureq::Proxy::new("http://10.1.2.3:3128").unwrap();
        let config = ureq::config::Config::builder().proxy(Some(proxy)).build();
        let (kept, refused) = resolved(&["10.1.2.3:3128"], "http://10.1.2.3:3128", &config);
        assert_eq!(kept.unwrap(), addresses(&["10.1.2.3:3128"]));
        assert!(!refused);
        // But nothing else on that network, nor the proxy's host on another port.
        for uri in ["https://rebound.example/x", "http://10.1.2.3:80"] {
            let (kept, refused) = resolved(&["10.1.2.3:3128"], uri, &config);
            assert!(kept.is_err() && refused, "{uri}");
        }
    }

    #[cfg(feature = "test-hooks")]
    #[test]
    fn a_loopback_origin_a_test_allowed_is_resolved_as_it_is() {
        allow_loopback_for_test("http://127.0.0.1:9/index.json");
        let config = ureq::config::Config::default();
        let (kept, _) = resolved(&["127.0.0.1:9"], "http://127.0.0.1:9/index.json", &config);
        assert_eq!(kept.unwrap(), addresses(&["127.0.0.1:9"]));
        // Another port isn't.
        let (kept, refused) = resolved(&["127.0.0.1:10"], "http://127.0.0.1:10/index.json", &config);
        assert!(kept.is_err() && refused);
    }

    #[test]
    fn a_name_resolving_to_a_private_address_is_refused() {
        let stub = || Stub(addresses(&["192.168.1.1:443", "[fd00::1]:443"]));
        let ask = Ask { url: "https://rebound.example/tile.pbf", cap: 1024, time: Duration::from_secs(5), accept: "*/*", same_origin: true, length: None, progress: &|_| {} };
        assert_eq!(get_via(&ask, &AtomicBool::new(false), &stub), Err(Failed::Private { redirects: 0 }));
    }

    #[test]
    fn origins_are_compared_by_scheme_host_and_port() {
        assert_eq!(origin("https://Tiles.Example/a/b?c"), "https://tiles.example");
        assert_eq!(origin("http://127.0.0.1:80/x"), "http://127.0.0.1:80");
        assert_ne!(origin("http://127.0.0.1:80/x"), origin("http://127.0.0.1:81/x"));
        assert_eq!(origin("https://example.com"), "https://example.com");
    }

    #[test]
    fn a_user_name_before_the_host_is_seen() {
        assert!(has_user("https://user@example.com/x"));
        // An @ in the query string is no user name.
        assert!(!has_user("https://example.com/x?a=b@c"));
    }
}
