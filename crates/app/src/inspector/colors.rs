//! The colour fields: a colour held while it's picked, and the colours offered.

use super::*;

impl Inspector {
    /// Keeps `color`, dragged in colour field `name`'s picker, for when the picker closes, or
    /// with `None` lets go of what's held. A drag is of the talk as it was when it began.
    pub(super) fn hold_color(&mut self, name: &str, color: Option<String>, cx: &App) {
        let text = self.text_hash(cx);
        if let Some(Field { widget: Widget::Color { held, .. }, .. }) = self.field_mut(name) {
            *held = color.map(|color| Held { text: held.as_ref().map_or(text, |held| held.text), color });
        }
    }

    /// Writes the colour held for colour field `name`, if there is one and nothing has changed
    /// the talk's text since the drag began.
    pub(super) fn give_held_color(&mut self, name: &str, cx: &mut Context<Self>) {
        let held = match self.field_mut(name) {
            Some(Field { widget: Widget::Color { held, .. }, .. }) => held.take(),
            _ => None,
        };
        if let Some(held) = held {
            if self.is_current(held.text, cx) {
                self.write_color(name, &held.color, cx);
            }
            cx.notify();
        }
    }

    /// A hash of the talk's text now. A build of its components or a save to another place
    /// leaves it as it is.
    fn text_hash(&self, cx: &App) -> u64 {
        let mut hasher = std::hash::DefaultHasher::new();
        if let Some(document) = &self.document {
            std::hash::Hash::hash(document.read(cx).source(), &mut hasher);
        }
        std::hash::Hasher::finish(&hasher)
    }

    /// Whether the talk's text is still what hashed to `text`.
    pub(super) fn is_current(&self, text: u64, cx: &App) -> bool {
        self.text_hash(cx) == text
    }

    /// Writes `color`, a swatch's name or `#rrggbb`, to colour field `name`. A name is written
    /// unless it's written already; `#rrggbb` unless it's the colour the talk gives already,
    /// however that's written: a colour named by hand stays as it's written.
    pub(super) fn write_color(&mut self, name: &str, color: &str, cx: &mut Context<Self>) {
        let written = self.talk_attr(name, cx);
        let same = if color.starts_with('#') {
            let theme = self.theme(cx);
            written.as_deref().and_then(|written| picker_color_in(written, &theme)).map(written_color).as_deref() == Some(color)
        } else {
            written.as_deref() == Some(color)
        };
        if !same {
            self.write(name, Some(color), cx).ok();
        }
    }

    /// The talk's look, or the default look when there's no talk.
    pub(super) fn theme(&self, cx: &App) -> toolkit::Theme {
        self.document.as_ref().map(|document| talk_theme(document.read(cx).talk())).unwrap_or_default()
    }

    pub(super) fn featured_colors(&self, cx: &App) -> Vec<Hsla> {
        self.swatches(cx).into_iter().map(|(_, color)| color).collect()
    }

    /// The colours a colour field's picker offers, each with the name its swatch writes: the
    /// talk's text, accent and background, then the colours it names, then the rest of those with
    /// a colour of their own.
    pub fn swatches(&self, cx: &App) -> Vec<(String, Hsla)> {
        self.document.as_ref().map(|document| talk_swatches(document.read(cx).talk())).unwrap_or_default()
    }
}
