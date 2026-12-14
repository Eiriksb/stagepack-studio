//! A live web page on a slide: what its tag says, which addresses it may show, and the still
//! that stands in its box until, and outside, the show.

use std::sync::Arc;

use toolkit::Theme;

use crate::display::{DisplayItem, Rect};
use crate::placeholder::command_items;
use slides_format::Tag;

use crate::Fonts;

/// The tag of a live web page on a slide.
pub const WEB_TAG: &str = "Web";

/// How long the page is waited for, in seconds, when the tag doesn't say.
pub(crate) const DEFAULT_WAIT: u32 = 90;
const LONGEST_WAIT: u32 = 600;

/// The word above the address on a web page's card.
pub(crate) const WEB_LABEL: &str = "Web page";
/// What's said of a web page with no place on the slide.
pub const WEB_UNPLACED: &str = "A <Web> needs a place on the slide: give it x, y, w and h.";
const WEB_NO_SRC: &str = "A <Web> has no src, so it shows nothing.";
const WEB_RUN_NO_POSTER: &str = "A <Web> with a run needs a poster: it shows until the page answers, and in exports.";

/// Whether `src` is an address a web page may show: `http` or `https`, on this computer, as the
/// host `localhost`, `127.0.0.1` or `[::1]`, with any port, path, query or fragment and no user
/// info. Read by hand and held to what's listed, so that nothing that merely looks like it passes.
pub fn web_address_ok(src: &str) -> bool {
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

/// What a web page's tag says.
pub(crate) struct WebRead {
    /// The address, or empty if it names none or one that's refused.
    pub src: String,
    /// The address as written, which the card shows even if it's refused.
    pub written: String,
    pub run: Option<String>,
    pub stop: Option<String>,
    pub wait_secs: u32,
    pub poster: Option<String>,
    /// What's wrong with what it says.
    pub said: Vec<String>,
}

/// Reads `tag`'s `src`, `run`, `stop`, `wait` and `poster`. The commands are only kept: whether
/// they can be run is for the show to find out.
pub(crate) fn read_web(tag: &Tag) -> WebRead {
    let mut said = Vec::new();
    let written = tag.attr("src").map(str::trim).unwrap_or_default();
    let src = if written.is_empty() {
        said.push(WEB_NO_SRC.to_string());
        String::new()
    } else if web_address_ok(written) {
        written.to_string()
    } else {
        said.push(format!("A web page's src must be an http or https address on this computer (localhost, 127.0.0.1 or [::1]), not {written}."));
        String::new()
    };
    let command = |name: &str| tag.attr(name).map(str::trim).filter(|text| !text.is_empty()).map(str::to_string);
    let wait_secs = match tag.attr("wait") {
        None => DEFAULT_WAIT,
        Some(value) => match value.trim().parse::<u32>() {
            Ok(secs) if (1..=LONGEST_WAIT).contains(&secs) => secs,
            _ => {
                said.push(format!("wait={value} isn't a number of seconds from 1 to 600, so it waits {DEFAULT_WAIT}."));
                DEFAULT_WAIT
            }
        },
    };
    let poster = tag.attr("poster").map(str::trim).filter(|poster| !poster.is_empty()).map(str::to_string);
    let run = command("run");
    if run.is_some() && poster.is_none() {
        said.push(WEB_RUN_NO_POSTER.to_string());
    }
    WebRead { src, written: written.to_string(), run, stop: command("stop"), wait_secs, poster, said }
}

/// Why a web page's `run` or `stop` can't be run, in the terminal's words for its own command,
/// if one can't: `run` first, then `stop`, which is called the stop command. Read, never run.
pub(crate) fn web_command_complaint(run: Option<&str>, stop: Option<&str>) -> Option<String> {
    if let Some(Err(why)) = run.map(slides_terminal::split_command) {
        return Some(why);
    }
    match stop.map(slides_terminal::split_command) {
        Some(Err(why)) => Some(why.replacen("The command to run", "The stop command", 1)),
        _ => None,
    }
}

/// What a web page's box draws: its `poster`, `picture` if it could be read, scaled to fill the
/// box, or else its card, the label above the address `shown`.
pub(crate) fn web_still(picture: Option<(Arc<tiny_skia::Pixmap>, &str)>, shown: &str, size: (f32, f32), theme: &Theme, fonts: &mut Fonts) -> Vec<DisplayItem> {
    let rect = Rect { x: 0.0, y: 0.0, w: size.0, h: size.1 };
    match picture {
        Some((pixmap, path)) => vec![DisplayItem::Picture { pixmap, src: Some(path.to_string()), rect }],
        None => command_items(WEB_LABEL, shown, rect, theme, fonts),
    }
}

/// Why `tag`'s `src` can't be shown, if it can't: it's missing or refused.
pub(crate) fn src_problem(tag: &Tag) -> Option<String> {
    read_web(tag).said.into_iter().find(|said| said.starts_with("A <Web> has no src") || said.starts_with("A web page's src must"))
}

/// What's said of a poster that can't be read.
pub(crate) fn poster_unread(path: &str) -> String {
    format!("The poster {path} can't be read, so the box shows the address.")
}
