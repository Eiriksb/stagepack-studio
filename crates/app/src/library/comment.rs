//! What a component says of itself in the doc comment above it: its first sentence, which lists
//! show, and the example after `For example:`, which a new one starts as.

use slides_components::shortened;
use slides_format::{Block, parse_talk};

/// The most characters a component's comment keeps.
const MAX_COMMENT_CHARS: usize = 120;
/// The line of a component's comment its example comes after.
const EXAMPLE: &str = "For example:";

/// A component's tag as its comment writes it: its attributes, and what's between its tags if
/// it has a closing one.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Example {
    pub attrs: Vec<(String, String)>,
    pub body: Option<String>,
}

impl Example {
    /// How big its `w` and `h` make it, if it has both and they fit on a slide.
    pub fn size(&self) -> Option<(f32, f32)> {
        let side = |name: &str, most: f32| {
            let (_, value) = self.attrs.iter().find(|(given, _)| given == name)?;
            value.parse::<f32>().ok().filter(|side| (1.0..=most).contains(side))
        };
        Some((side("w", 1920.0)?, side("h", 1080.0)?))
    }
}

/// The `///` lines directly above `#[component]`, other attributes allowed between them, each
/// without its `///` and the space after it.
fn docs(source: &str) -> Vec<&str> {
    let lines: Vec<&str> = source.lines().map(str::trim).collect();
    let Some(at) = lines.iter().position(|line| *line == "#[component]") else { return Vec::new() };
    let above = lines[..at].iter().rev().take_while(|line| line.starts_with("///") || line.starts_with("#["));
    let mut docs: Vec<&str> = above.filter_map(|line| line.strip_prefix("///")).map(|line| line.strip_prefix(' ').unwrap_or(line)).collect();
    docs.reverse();
    docs
}

/// The first sentence of the component's doc comment, held to 120 characters. `None` if it has
/// none.
pub fn component_comment(source: &str) -> Option<String> {
    let docs = docs(source);
    let first = docs.iter().map(|line| line.trim()).skip_while(|line| line.is_empty());
    let said = first.take_while(|line| !line.is_empty() && *line != EXAMPLE).collect::<Vec<_>>().join(" ");
    let sentence = said.find(". ").map_or(said.as_str(), |end| &said[..=end]);
    (!sentence.is_empty()).then(|| shortened(sentence, MAX_COMMENT_CHARS))
}

/// The example of `tag` in its component's doc comment. `None` if it has none that reads as one.
pub fn component_example(source: &str, tag: &str) -> Option<Example> {
    let docs = docs(source);
    let at = docs.iter().position(|line| line.trim() == EXAMPLE)?;
    let written = docs[at + 1..].join("\n");
    let talk = parse_talk(&written);
    let found = talk.slides.first()?.blocks.iter().find_map(|block| match block {
        Block::Tag(found) if found.name == tag => Some(found),
        _ => None,
    })?;
    let inside = written.get(found.open_end..found.range.end)?;
    let body = inside.rfind("</").map(|end| inside[..end].trim_matches('\n').to_string());
    Some(Example { attrs: found.attrs.iter().map(|attr| (attr.name.clone(), attr.value.clone())).collect(), body })
}
