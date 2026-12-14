//! Where a page may go: the same addresses a `<Web>` tag's `src` may name (the engine's
//! `web_address_ok`), checked again here for every top-level navigation the page makes, by a link,
//! a redirect or a script. Nothing else on the internet can be opened in the show.
//!
//! The rule is written out here rather than linked from the engine, so this library stays small;
//! a test holds the two to the same answers.

/// What a page's view asks before each top-level navigation: whether `to` may be opened. The
/// empty page a view starts on may; otherwise only what [`address_ok`] allows. It touches nothing
/// but its argument, so it's safe to run from inside a GTK handler.
pub(crate) fn navigation_handler() -> impl Fn(String) -> bool + 'static {
    |to: String| to == "about:blank" || address_ok(&to)
}

/// Whether `src` is `http` or `https`, on this computer, as the host `localhost`, `127.0.0.1` or
/// `[::1]`, with any port, path, query or fragment and no user info: the engine's
/// `web_address_ok`, word for word.
pub(crate) fn address_ok(src: &str) -> bool {
    if src.chars().any(|c| c.is_control() || c.is_whitespace() || c == '\\') {
        return false;
    }
    let Some((scheme, rest)) = src.split_once("://") else { return false };
    if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https")) {
        return false;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    if authority.contains('@') {
        return false;
    }
    let (host, port) = if authority.starts_with('[') {
        match authority.find(']') {
            Some(close) => (&authority[..=close], &authority[close + 1..]),
            None => return false,
        }
    } else {
        match authority.find(':') {
            Some(colon) => (&authority[..colon], &authority[colon..]),
            None => (authority, ""),
        }
    };
    let host = host.to_ascii_lowercase();
    if !matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") {
        return false;
    }
    match port.strip_prefix(':') {
        None => port.is_empty(),
        Some(digits) => digits.is_empty() || (digits.len() <= 5 && digits.chars().all(|c| c.is_ascii_digit()) && digits.parse::<u32>().is_ok_and(|n| n <= 65535)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every address the engine's tests try, and a few a page might navigate to.
    const ADDRESSES: &[&str] = &[
        "http://localhost:3000/a?b=c#d",
        "https://127.0.0.1/",
        "http://[::1]:8765/studio.html",
        "HTTP://LOCALHOST/",
        "http://localhost/",
        "http://localhost:/",
        "http://127.0.0.1:65535/",
        "http://localhost:abc/",
        "http://localhost:99999/",
        "http://localhost:65536/",
        "http://localhost\\@evil.com/",
        "http://local host/",
        "http://[::2]/",
        "http://[::1/",
        "http://localhost.",
        "localhost:3000",
        "http://localhost.example.com/",
        "http://127.0.0.1.nip.io/",
        "http://localhost@example.com/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "ftp://127.0.0.1/",
        "http://192.168.1.2/",
        "https://example.com/",
        "data:text/html,hi",
        "about:blank",
        "http://localhost/\n",
        "",
    ];

    #[test]
    fn the_rule_is_the_engines() {
        for address in ADDRESSES {
            assert_eq!(address_ok(address), slides_engine::web_address_ok(address), "{address:?}");
        }
    }

    #[test]
    fn a_page_goes_only_to_this_computer() {
        let allowed = navigation_handler();
        for to in ["http://localhost:3000/next", "http://127.0.0.1:8765/?q=1", "https://[::1]/", "about:blank"] {
            assert!(allowed(to.to_string()), "{to}");
        }
        for to in ["https://example.com/", "http://localhost.example.com/", "http://localhost@example.com/", "file:///etc/passwd", "javascript:alert(1)", "data:text/html,hi", "about:srcdoc", ""] {
            assert!(!allowed(to.to_string()), "{to}");
        }
    }
}
