//! Whether a page answers yet. For `http` that is any HTTP status line in answer to a plain GET;
//! for `https` it is any TLS record in answer to a hello, so a page on a certificate made for the
//! demo still counts, and nothing is verified because nothing is read. A redirect is an answer, and
//! is never followed. Only addresses on this computer are ever asked, as the engine allows no other.

use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs as _};
use std::time::{Duration, Instant};

/// An address split into what the check needs.
struct Address {
    tls: bool,
    /// The host as written, with its brackets for `[::1]`.
    host: String,
    port: u16,
    /// The path and query, never empty.
    target: String,
}

fn address(url: &str) -> Option<Address> {
    // The check defends itself: an address with a space, a control byte or anything outside ASCII
    // is never asked, so nothing in it can add a line to the request.
    if url.bytes().any(|byte| byte <= 0x20 || byte >= 0x7f) {
        return None;
    }
    let (scheme, rest) = url.split_once("://")?;
    let tls = if scheme.eq_ignore_ascii_case("https") {
        true
    } else if scheme.eq_ignore_ascii_case("http") {
        false
    } else {
        return None;
    };
    let rest = rest.split('#').next().unwrap_or_default();
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, target) = rest.split_at(end);
    if authority.contains('@') || authority.is_empty() {
        return None;
    }
    let (host, port) = match authority.rfind(':') {
        Some(at) if !authority[at..].contains(']') => (&authority[..at], authority[at + 1..].parse().ok()?),
        _ => (authority, if tls { 443 } else { 80 }),
    };
    let target = match target {
        "" => "/".to_string(),
        query if query.starts_with('?') => format!("/{query}"),
        path => path.to_string(),
    };
    Some(Address { tls, host: host.to_string(), port, target })
}

/// Whether the page at `url` answers within `timeout`, all told.
pub fn page_answers(url: &str, timeout: Duration) -> bool {
    let Some(address) = address(url) else { return false };
    let deadline = Instant::now() + timeout;
    let bare = address.host.trim_start_matches('[').trim_end_matches(']');
    let Ok(places) = (bare, address.port).to_socket_addrs() else { return false };
    let places: Vec<SocketAddr> = places.filter(|place| place.ip().is_loopback()).collect();
    places.into_iter().any(|place| {
        let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) else { return false };
        let Ok(stream) = TcpStream::connect_timeout(&place, left) else { return false };
        if address.tls { tls_answers(stream, &address, deadline) } else { http_answers(stream, &address, deadline) }
    })
}

/// Reads into `buffer` until `enough` says it has enough, the other end closes, or `deadline`.
fn read_until(mut stream: TcpStream, deadline: Instant, enough: impl Fn(&[u8]) -> bool) -> Vec<u8> {
    let mut got = Vec::new();
    let mut chunk = [0u8; 512];
    while !enough(&got) && got.len() < 4096 {
        let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) else { break };
        if stream.set_read_timeout(Some(left)).is_err() {
            break;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => got.extend_from_slice(&chunk[..read]),
        }
    }
    got
}

fn send(stream: &mut TcpStream, bytes: &[u8], deadline: Instant) -> bool {
    let Some(left) = deadline.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) else { return false };
    stream.set_write_timeout(Some(left)).is_ok() && stream.write_all(bytes).is_ok() && stream.flush().is_ok()
}

fn http_answers(mut stream: TcpStream, address: &Address, deadline: Instant) -> bool {
    let default_port = if address.tls { 443 } else { 80 };
    let host = if address.port == default_port { address.host.clone() } else { format!("{}:{}", address.host, address.port) };
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: stagepack-studio\r\nAccept: */*\r\nConnection: close\r\n\r\n",
        address.target
    );
    if !send(&mut stream, request.as_bytes(), deadline) {
        return false;
    }
    let got = read_until(stream, deadline, |got| got.contains(&b'\n'));
    status_line(&got)
}

/// Whether `got` starts with a status line: `HTTP/1.x NNN`.
fn status_line(got: &[u8]) -> bool {
    let line = got.split(|&byte| byte == b'\n').next().unwrap_or_default();
    let line = String::from_utf8_lossy(line);
    let mut parts = line.split(' ');
    let version = parts.next().unwrap_or_default();
    let status = parts.next().unwrap_or_default().trim_end_matches('\r');
    version.starts_with("HTTP/") && status.len() == 3 && status.bytes().all(|byte| byte.is_ascii_digit())
}

fn tls_answers(mut stream: TcpStream, address: &Address, deadline: Instant) -> bool {
    if !send(&mut stream, &client_hello(&address.host), deadline) {
        return false;
    }
    let got = read_until(stream, deadline, |got| got.len() >= 3);
    // A handshake record (the server's hello) or an alert, from a TLS 1.x server.
    got.len() >= 3 && matches!(got[0], 0x15 | 0x16) && got[1] == 0x03 && got[2] <= 0x04
}

/// A TLS ClientHello offering TLS 1.2 and 1.3 with the usual suites, naming `host` if it's a name.
fn client_hello(host: &str) -> Vec<u8> {
    fn with_length16(body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u16).to_be_bytes().to_vec();
        out.extend_from_slice(body);
        out
    }
    fn extension(kind: u16, body: &[u8]) -> Vec<u8> {
        let mut out = kind.to_be_bytes().to_vec();
        out.extend(with_length16(body));
        out
    }
    let mut random = [0u8; 32];
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_nanos());
    for (index, byte) in random.iter_mut().enumerate() {
        *byte = (seed >> ((index % 16) * 8)) as u8 ^ (index as u8).wrapping_mul(97);
    }
    let mut extensions = Vec::new();
    let is_name = host.parse::<std::net::IpAddr>().is_err() && !host.starts_with('[');
    if is_name {
        let mut name = vec![0u8];
        name.extend(with_length16(host.as_bytes()));
        extensions.extend(extension(0x0000, &with_length16(&name)));
    }
    // Supported groups: x25519, secp256r1, secp384r1.
    extensions.extend(extension(0x000a, &with_length16(&[0x00, 0x1d, 0x00, 0x17, 0x00, 0x18])));
    // Point formats: uncompressed.
    extensions.extend(extension(0x000b, &[0x01, 0x00]));
    // Signature algorithms.
    extensions.extend(extension(0x000d, &with_length16(&[0x04, 0x03, 0x08, 0x04, 0x04, 0x01, 0x05, 0x03, 0x08, 0x05, 0x05, 0x01, 0x08, 0x07])));
    // Supported versions: TLS 1.3, 1.2.
    extensions.extend(extension(0x002b, &[0x04, 0x03, 0x04, 0x03, 0x03]));
    let suites: &[u8] = &[0x13, 0x01, 0x13, 0x02, 0x13, 0x03, 0xc0, 0x2b, 0xc0, 0x2f, 0xc0, 0x2c, 0xc0, 0x30, 0xcc, 0xa9, 0xcc, 0xa8, 0x00, 0x9c, 0x00, 0x2f];
    let mut body = vec![0x03, 0x03];
    body.extend_from_slice(&random);
    body.push(0);
    body.extend(with_length16(suites));
    body.extend_from_slice(&[0x01, 0x00]);
    body.extend(with_length16(&extensions));
    let mut handshake = vec![0x01];
    handshake.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
    handshake.extend(body);
    let mut record = vec![0x16, 0x03, 0x01];
    record.extend(with_length16(&handshake));
    record
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_split_with_their_default_ports() {
        let one = address("http://localhost:8765/a/b?c=d#e").unwrap();
        assert_eq!((one.tls, one.host.as_str(), one.port, one.target.as_str()), (false, "localhost", 8765, "/a/b?c=d"));
        let two = address("HTTPS://[::1]").unwrap();
        assert_eq!((two.tls, two.host.as_str(), two.port, two.target.as_str()), (true, "[::1]", 443, "/"));
        let three = address("http://127.0.0.1?x").unwrap();
        assert_eq!((three.port, three.target.as_str()), (80, "/?x"));
        let four = address("http://[::1]:9000/").unwrap();
        assert_eq!((four.host.as_str(), four.port), ("[::1]", 9000));
        assert!(address("ftp://localhost/").is_none());
        assert!(address("http://me@localhost/").is_none());
        assert!(address("http://localhost/a\r\nX: y").is_none());
        assert!(address("http://localhost/a b").is_none());
        assert!(address("http://localhost/\u{7f}").is_none());
        assert!(address("http://localhost/é").is_none());
    }

    #[test]
    fn a_status_line_is_any_three_digits_after_http() {
        assert!(status_line(b"HTTP/1.1 200 OK\r\n"));
        assert!(status_line(b"HTTP/1.0 503\r\n"));
        assert!(!status_line(b"SSH-2.0-OpenSSH\r\n"));
        assert!(!status_line(b""));
    }

    #[test]
    fn the_hello_is_one_well_formed_record() {
        let hello = client_hello("localhost");
        assert_eq!(&hello[..3], &[0x16, 0x03, 0x01]);
        assert_eq!(u16::from_be_bytes([hello[3], hello[4]]) as usize, hello.len() - 5);
        assert_eq!(hello[5], 0x01);
        let inner = u32::from_be_bytes([0, hello[6], hello[7], hello[8]]) as usize;
        assert_eq!(inner, hello.len() - 9);
    }
}
