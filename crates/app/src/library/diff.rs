//! The lines that differ between two sources, for *Show changes*.

/// One line of two texts compared: in both, only in the first, or only in the second.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LineChange {
    Same(String),
    Gone(String),
    Added(String),
}

/// The most lines either text can have to be compared.
pub const MAX_LINES: usize = 4000;

/// The lines of `old` and `new`, each marked as kept, gone or added, by the longest run of
/// lines they have in common, in order; a line gone comes before one added in its place.
/// `None` when either has more than [`MAX_LINES`] lines.
pub fn line_changes(old: &str, new: &str) -> Option<Vec<LineChange>> {
    let old: Vec<&str> = old.lines().collect();
    let new: Vec<&str> = new.lines().collect();
    if old.len() > MAX_LINES || new.len() > MAX_LINES {
        return None;
    }
    // What they start and end with alike needs no table.
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    // `longest[i * width + j]`: the most lines `a[i..]` and `b[j..]` have in common, in order.
    let width = b.len() + 1;
    let mut longest = vec![0u16; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            longest[i * width + j] = if a[i] == b[j] {
                longest[(i + 1) * width + j + 1] + 1
            } else {
                longest[(i + 1) * width + j].max(longest[i * width + j + 1])
            };
        }
    }
    let mut changes: Vec<LineChange> = old[..start].iter().map(|line| LineChange::Same(line.to_string())).collect();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            changes.push(LineChange::Same(a[i].to_string()));
            (i, j) = (i + 1, j + 1);
        } else if j == b.len() || (i < a.len() && longest[(i + 1) * width + j] >= longest[i * width + j + 1]) {
            changes.push(LineChange::Gone(a[i].to_string()));
            i += 1;
        } else {
            changes.push(LineChange::Added(b[j].to_string()));
            j += 1;
        }
    }
    changes.extend(old[old.len() - end..].iter().map(|line| LineChange::Same(line.to_string())));
    Some(changes)
}
