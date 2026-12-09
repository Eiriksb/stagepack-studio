//! The layouts a slide can name, and the regions each one has.

use slides_format::LAYOUT_NAMES;

use crate::{Align, Rect};

/// A named place on the slide, and how text in it looks.
#[derive(Clone, Copy)]
pub struct RegionDef {
    pub name: &'static str,
    pub rect: Rect,
    pub size: f32,
    /// How much bigger than the layout's own size a slide's `size=` has made the region's text, which its headings follow; 1 when it hasn't.
    pub scale: f32,
    pub bold: bool,
    pub align: Align,
}

pub struct LayoutDef {
    pub name: &'static str,
    pub regions: &'static [RegionDef],
    /// The region for content that nothing sends elsewhere.
    pub main: &'static str,
}

const fn title(x: f32, y: f32, w: f32, h: f32) -> RegionDef {
    RegionDef { name: "title", rect: Rect { x, y, w, h }, size: 64.0, bold: true, align: Align::Left, scale: 1.0 }
}

const fn body(name: &'static str, x: f32, y: f32, w: f32, h: f32) -> RegionDef {
    RegionDef { name, rect: Rect { x, y, w, h }, size: 40.0, bold: false, align: Align::Left, scale: 1.0 }
}

const fn big_title(x: f32, y: f32, w: f32, h: f32) -> RegionDef {
    RegionDef { name: "title", rect: Rect { x, y, w, h }, size: 96.0, bold: true, align: Align::Center, scale: 1.0 }
}

const fn subtitle(x: f32, y: f32, w: f32, h: f32) -> RegionDef {
    RegionDef { name: "body", rect: Rect { x, y, w, h }, size: 44.0, bold: false, align: Align::Center, scale: 1.0 }
}

/// In the order `layouts` gives them. Their names, and the names of their regions, are the
/// format crate's list; a test holds the two together.
static LAYOUTS: [LayoutDef; 5] = [
    LayoutDef {
        name: LAYOUT_NAMES[0].name,
        regions: &[big_title(160.0, 340.0, 1600.0, 220.0), subtitle(160.0, 580.0, 1600.0, 180.0)],
        main: LAYOUT_NAMES[0].main,
    },
    LayoutDef {
        name: LAYOUT_NAMES[1].name,
        regions: &[title(100.0, 60.0, 1720.0, 140.0), body("body", 100.0, 220.0, 1720.0, 780.0)],
        main: LAYOUT_NAMES[1].main,
    },
    LayoutDef {
        name: LAYOUT_NAMES[2].name,
        regions: &[
            title(100.0, 60.0, 1720.0, 140.0),
            body("left", 100.0, 220.0, 840.0, 780.0),
            body("right", 980.0, 220.0, 840.0, 780.0),
        ],
        main: LAYOUT_NAMES[2].main,
    },
    LayoutDef {
        name: LAYOUT_NAMES[3].name,
        regions: &[big_title(160.0, 420.0, 1600.0, 240.0), subtitle(160.0, 680.0, 1600.0, 200.0)],
        main: LAYOUT_NAMES[3].main,
    },
    LayoutDef {
        name: LAYOUT_NAMES[4].name,
        regions: &[body("body", 0.0, 0.0, 1920.0, 1080.0)],
        main: LAYOUT_NAMES[4].main,
    },
];

/// Every layout, in the order a picker offers them: title, content, two-columns, section, blank.
pub fn layouts() -> &'static [LayoutDef] {
    &LAYOUTS
}

pub fn layout_by_name(name: &str) -> Option<&'static LayoutDef> {
    LAYOUTS.iter().find(|layout| layout.name == name)
}
