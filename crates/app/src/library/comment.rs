//! What a component says of itself: the first line of the doc comment above it.

use slides_components::shortened;

/// The most characters a component's comment keeps.
const MAX_COMMENT_CHARS: usize = 120;

/// The first `///` line among the doc lines directly above `#[component]`, other attributes
/// allowed between them, without its `///` and trimmed, held to 120 characters. `None` if
/// there are no such lines.
pub fn component_comment(source: &str) -> Option<String> {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let at = lines.iter().position(|line| *line == "#[component]")?;
    let above = lines[..at].iter().rev().take_while(|line| line.starts_with("///") || line.starts_with("#["));
    let docs: Vec<&str> = above.filter_map(|line| line.strip_prefix("///")).map(str::trim).collect();
    // Read upwards, so the first line is the last found; an empty `///` isn't a line of words.
    docs.into_iter().rev().find(|text| !text.is_empty()).map(|text| shortened(text, MAX_COMMENT_CHARS))
}
