//! Text layout for Zara: shaping, line breaking, carets and glyph outlines.
//!
//! parley does the layout (HarfRust shaping, so ligatures and kerning come for free, plus
//! bidi and line breaking) and system fonts come from fontique; skrifa turns glyphs into
//! outlines. Nothing here knows about documents: a [`TextStyle`], the text and an optional
//! wrap width go in; outlines, metrics and caret geometry come out.
//!
//! Layout is cached per (text, style, width), so asking again for an unchanged object is cheap.

pub mod edit;

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use kurbo::{Affine, BezPath, Rect};
use parley::fontique::Blob;
use parley::style::{FontFamily, FontStyle, FontWeight, LineHeight, StyleProperty};
use parley::{
    Affinity, Alignment, AlignmentOptions, Cursor, FontContext, Layout, LayoutContext,
    PositionedLayoutItem, Selection,
};
use serde::{Deserialize, Serialize};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::types::F2Dot14;
use skrifa::raw::FontRef;
use skrifa::{GlyphId, MetadataProvider};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    #[default]
    Start,
    Center,
    End,
    Justify,
}

/// How a piece of text looks. One style covers a whole text object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TextStyle {
    /// A font family name ("" = the system's default sans-serif). Names that are not installed
    /// fall back to the default.
    pub family: String,
    /// Font size in document units.
    pub size: f64,
    /// 100 (thin) to 900 (black); 400 is regular, 700 bold.
    pub weight: f32,
    pub italic: bool,
    /// Line height as a multiple of the font size.
    pub line_height: f64,
    /// Extra space after every character, in document units.
    pub letter_spacing: f64,
    pub align: Align,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            family: String::new(),
            size: 24.0,
            weight: 400.0,
            italic: false,
            line_height: 1.2,
            letter_spacing: 0.0,
            align: Align::Start,
        }
    }
}

impl TextStyle {
    fn hash_into<H: Hasher>(&self, h: &mut H) {
        self.family.hash(h);
        self.size.to_bits().hash(h);
        self.weight.to_bits().hash(h);
        self.italic.hash(h);
        self.line_height.to_bits().hash(h);
        self.letter_spacing.to_bits().hash(h);
        self.align.hash_discriminant(h);
    }
}

impl Align {
    fn hash_discriminant<H: Hasher>(self, h: &mut H) {
        (self as u8).hash(h);
    }
}

struct Engine {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    cache: HashMap<u64, Arc<TextLayout>>,
}

thread_local! {
    static ENGINE: RefCell<Engine> = RefCell::new(Engine {
        fonts: FontContext::new(),
        layouts: LayoutContext::new(),
        cache: HashMap::new(),
    });
}

/// Names of the installed font families, sorted.
pub fn font_families() -> Vec<String> {
    ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        let mut names: Vec<String> = e
            .fonts
            .collection
            .family_names()
            .map(str::to_string)
            .collect();
        names.sort_by_key(|n| n.to_lowercase());
        names.dedup();
        names
    })
}

/// A laid-out piece of text.
pub struct TextLayout {
    layout: Layout<()>,
    text: String,
    /// All glyph outlines, in the object's local space (y down, origin at the top-left of the
    /// first line's box).
    pub outline: BezPath,
    /// The size of the laid-out text.
    pub width: f64,
    pub height: f64,
    pub lines: usize,
}

/// Lay out `text`. With `wrap_width` the lines break to fit it (area text); without, only at
/// explicit newlines (point text).
pub fn layout(text: &str, style: &TextStyle, wrap_width: Option<f64>) -> Arc<TextLayout> {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    style.hash_into(&mut hasher);
    wrap_width.map(f64::to_bits).hash(&mut hasher);
    let key = hasher.finish();
    ENGINE.with(|e| {
        let mut e = e.borrow_mut();
        if let Some(hit) = e.cache.get(&key) {
            return hit.clone();
        }
        if e.cache.len() > 2000 {
            e.cache.clear();
        }
        let made = Arc::new(build(&mut e, text, style, wrap_width));
        e.cache.insert(key, made.clone());
        made
    })
}

fn build(e: &mut Engine, text: &str, style: &TextStyle, wrap_width: Option<f64>) -> TextLayout {
    let Engine { fonts, layouts, .. } = e;
    let mut b = layouts.ranged_builder(fonts, text, 1.0, true);
    b.push_default(StyleProperty::FontSize(style.size.max(0.1) as f32));
    b.push_default(StyleProperty::FontWeight(FontWeight::new(style.weight)));
    b.push_default(StyleProperty::FontStyle(if style.italic {
        FontStyle::Italic
    } else {
        FontStyle::Normal
    }));
    b.push_default(StyleProperty::LineHeight(LineHeight::FontSizeRelative(
        style.line_height.max(0.1) as f32,
    )));
    b.push_default(StyleProperty::LetterSpacing(style.letter_spacing as f32));
    if !style.family.is_empty() {
        b.push_default(StyleProperty::FontFamily(FontFamily::named(&style.family)));
    }
    let mut layout: Layout<()> = b.build(text);
    let align = match style.align {
        Align::Start => Alignment::Start,
        Align::Center => Alignment::Center,
        Align::End => Alignment::End,
        Align::Justify => Alignment::Justify,
    };
    // Point text has no box to align in; the widest line stands in for it.
    layout.set_alignment(align, AlignmentOptions::default());
    layout.break_all_lines(wrap_width.map(|w| w.max(1.0) as f32));

    let outline = outline_of(&layout);
    TextLayout {
        width: f64::from(layout.full_width()),
        height: f64::from(layout.height()),
        lines: layout.len(),
        text: text.to_string(),
        outline,
        layout,
    }
}

struct Pen<'a>(&'a mut BezPath);

impl OutlinePen for Pen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to((f64::from(x), f64::from(y)));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to((f64::from(x), f64::from(y)));
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.0.quad_to(
            (f64::from(cx0), f64::from(cy0)),
            (f64::from(x), f64::from(y)),
        );
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.0.curve_to(
            (f64::from(cx0), f64::from(cy0)),
            (f64::from(cx1), f64::from(cy1)),
            (f64::from(x), f64::from(y)),
        );
    }
    fn close(&mut self) {
        self.0.close_path();
    }
}

fn outline_of(layout: &Layout<()>) -> BezPath {
    let mut all = BezPath::new();
    for line in layout.lines() {
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(run) = item else {
                continue;
            };
            let r = run.run();
            let font = r.font();
            let data: &Blob<u8> = &font.data;
            let Ok(font_ref) = FontRef::from_index(data.as_ref(), font.index) else {
                continue;
            };
            let outlines = font_ref.outline_glyphs();
            let coords: Vec<F2Dot14> = r
                .normalized_coords()
                .iter()
                .map(|c| F2Dot14::from_bits(c.to_bits()))
                .collect();
            let location = LocationRef::new(&coords);
            let size = r.font_size();
            for g in run.positioned_glyphs() {
                let Some(glyph) = outlines.get(GlyphId::new(g.id)) else {
                    continue;
                };
                let mut path = BezPath::new();
                let settings = DrawSettings::unhinted(Size::new(size), location);
                if glyph.draw(settings, &mut Pen(&mut path)).is_err() {
                    continue;
                }
                // Font units run y-up; the layout runs y-down, with the baseline at `g.y`.
                let t = Affine::translate((f64::from(g.x), f64::from(g.y)))
                    * Affine::scale_non_uniform(1.0, -1.0);
                all.extend((t * path).elements().iter().copied());
            }
        }
    }
    all
}

/// Where one line of a layout sits.
#[derive(Clone, Debug, PartialEq)]
pub struct LineInfo {
    /// The line's text, without its trailing newline.
    pub text: String,
    /// Left edge of the line's text, after alignment.
    pub x: f64,
    /// The baseline's y.
    pub baseline: f64,
}

impl TextLayout {
    /// The lines with the position each starts at, for writers that emit live text.
    pub fn line_infos(&self) -> Vec<LineInfo> {
        self.layout
            .lines()
            .map(|line| {
                let m = line.metrics();
                let range = line.text_range();
                let text = self.text.get(range).unwrap_or("");
                LineInfo {
                    text: text.trim_end_matches(['\n', '\r']).to_string(),
                    x: f64::from(m.offset),
                    baseline: f64::from(m.baseline),
                }
            })
            .collect()
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The caret at byte offset `index`: a thin box as tall as its line.
    pub fn caret(&self, index: usize) -> Rect {
        let c = Cursor::from_byte_index(
            &self.layout,
            index.min(self.text.len()),
            Affinity::Downstream,
        );
        let b = c.geometry(&self.layout, 1.5);
        Rect::new(b.x0, b.y0, b.x1, b.y1)
    }

    /// The byte offset nearest the point (x, y) in layout space.
    pub fn hit(&self, x: f64, y: f64) -> usize {
        Cursor::from_point(&self.layout, x as f32, y as f32).index()
    }

    /// The boxes covering the text between byte offsets `a` and `b`, one per line.
    pub fn selection_rects(&self, a: usize, b: usize) -> Vec<Rect> {
        let len = self.text.len();
        let anchor = Cursor::from_byte_index(&self.layout, a.min(len), Affinity::Downstream);
        let focus = Cursor::from_byte_index(&self.layout, b.min(len), Affinity::Downstream);
        Selection::new(anchor, focus)
            .geometry(&self.layout)
            .into_iter()
            .map(|(r, _)| Rect::new(r.x0, r.y0, r.x1, r.y1))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kurbo::Shape;

    fn lay(text: &str) -> Arc<TextLayout> {
        layout(text, &TextStyle::default(), None)
    }

    fn contours(p: &BezPath) -> usize {
        p.elements()
            .iter()
            .filter(|e| matches!(e, kurbo::PathEl::MoveTo(_)))
            .count()
    }

    #[test]
    fn text_has_size_and_outlines() {
        let t = lay("Hello");
        assert!(t.width > 30.0 && t.width < 200.0, "{}", t.width);
        assert!(t.height > 20.0 && t.height < 40.0, "{}", t.height);
        assert_eq!(t.lines, 1);
        // H, e, l, l, o: five glyphs, the e and o with holes.
        assert!(contours(&t.outline) >= 7, "{}", contours(&t.outline));
        let b = t.outline.bounding_box();
        assert!(
            b.x0 >= -1.0 && b.y0 >= 0.0 && b.y1 <= t.height + 1.0,
            "{b:?}"
        );
    }

    #[test]
    fn size_scales_the_text() {
        let small = layout(
            "Hello",
            &TextStyle {
                size: 12.0,
                ..Default::default()
            },
            None,
        );
        let big = layout(
            "Hello",
            &TextStyle {
                size: 48.0,
                ..Default::default()
            },
            None,
        );
        assert!(
            (big.width / small.width - 4.0).abs() < 0.05,
            "{} {}",
            big.width,
            small.width
        );
    }

    #[test]
    fn newlines_and_wrapping_make_lines() {
        assert_eq!(lay("one\ntwo\nthree").lines, 3);
        let long = "the quick brown fox jumps over the lazy dog";
        let wide = layout(long, &TextStyle::default(), None);
        assert_eq!(wide.lines, 1);
        let narrow = layout(long, &TextStyle::default(), Some(150.0));
        assert!(narrow.lines >= 3, "{}", narrow.lines);
        assert!(narrow.width <= 150.5, "{}", narrow.width);
        assert!(narrow.height > wide.height * 2.5);
    }

    #[test]
    fn line_height_and_letter_spacing_apply() {
        let base = lay("a\nb");
        let tall = layout(
            "a\nb",
            &TextStyle {
                line_height: 2.4,
                ..Default::default()
            },
            None,
        );
        assert!(
            tall.height > base.height * 1.7,
            "{} {}",
            tall.height,
            base.height
        );
        let plain = lay("iiii");
        let spaced = layout(
            "iiii",
            &TextStyle {
                letter_spacing: 5.0,
                ..Default::default()
            },
            None,
        );
        assert!(
            (spaced.width - plain.width - 20.0).abs() < 1.0,
            "{} {}",
            spaced.width,
            plain.width
        );
    }

    #[test]
    fn kerning_pulls_pairs_together() {
        // With kerning AV is narrower than A and V set separately.
        let (a, v, av) = (lay("A").width, lay("V").width, lay("AV").width);
        assert!(av < a + v - 0.5, "AV {av} vs A+V {}", a + v);
    }

    #[test]
    fn weight_italic_and_family_change_the_glyphs() {
        let plain = lay("Hamburgefonstiv");
        let bold = layout(
            "Hamburgefonstiv",
            &TextStyle {
                weight: 700.0,
                ..Default::default()
            },
            None,
        );
        let italic = layout(
            "Hamburgefonstiv",
            &TextStyle {
                italic: true,
                ..Default::default()
            },
            None,
        );
        assert!(
            bold.width > plain.width + 1.0,
            "bold {} plain {}",
            bold.width,
            plain.width
        );
        assert_ne!(italic.outline.to_svg(), plain.outline.to_svg());
        // A family that does not exist falls back instead of failing.
        let missing = layout(
            "Hamburgefonstiv",
            &TextStyle {
                family: "No Such Font 123".into(),
                ..Default::default()
            },
            None,
        );
        assert!((missing.width - plain.width).abs() < 1.0);
        assert!(contours(&missing.outline) > 5);
    }

    #[test]
    fn installed_families_can_be_listed_and_chosen() {
        let names = font_families();
        if names.is_empty() {
            println!("no fonts installed; skipping");
            return;
        }
        println!(
            "{} families, e.g. {:?}",
            names.len(),
            &names[..names.len().min(5)]
        );
        let other = names
            .iter()
            .find(|n| n.contains("Mono"))
            .or(names.first())
            .unwrap();
        let t = layout(
            "Hamburgefonstiv",
            &TextStyle {
                family: other.clone(),
                ..Default::default()
            },
            None,
        );
        assert!(t.width > 10.0 && contours(&t.outline) > 5);
    }

    #[test]
    fn carets_and_hit_testing_agree() {
        let t = lay("Hello world");
        let start = t.caret(0);
        let end = t.caret(11);
        assert!(start.x0.abs() < 2.0, "{start:?}");
        assert!((end.x0 - t.width).abs() < 2.0, "{end:?} vs {}", t.width);
        assert!(end.height() > 10.0);
        for i in 0..=11 {
            let c = t.caret(i);
            assert_eq!(t.hit(c.x0 + 0.2, c.center().y), i, "caret {i} at {c:?}");
        }
        // Past the right end and below the text clamp to the last position.
        assert_eq!(t.hit(10_000.0, 5.0), 11);
        // Below the text, the position is on the last line, at the clicked x.
        assert_eq!(t.hit(5.0, 10_000.0), 0);
        let two = lay("ab\ncd");
        assert_eq!(two.hit(5.0, 10_000.0), 3, "start of the last line");
        assert_eq!(two.hit(10_000.0, 10_000.0), 5, "end of the last line");
        // Carets on different lines sit at different heights.
        let two = lay("ab\ncd");
        assert!(two.caret(4).y0 > two.caret(0).y0 + 10.0);
    }

    #[test]
    fn selections_cover_the_selected_characters() {
        let t = lay("Hello world");
        let r = t.selection_rects(0, 5);
        assert_eq!(r.len(), 1);
        assert!(
            (r[0].x0 - t.caret(0).x0).abs() < 2.0 && (r[0].x1 - t.caret(5).x0).abs() < 2.0,
            "{r:?}"
        );
        // Backwards gives the same box; empty gives none.
        assert_eq!(t.selection_rects(5, 0), r);
        assert!(t.selection_rects(3, 3).is_empty());
        // Across lines: one box per line.
        let two = layout("one two three four", &TextStyle::default(), Some(70.0));
        assert!(two.selection_rects(0, 18).len() >= 2);
    }

    #[test]
    fn alignment_moves_short_lines_inside_the_box() {
        let text = "long first line\nhi";
        let left = layout(text, &TextStyle::default(), Some(300.0));
        let centre = layout(
            text,
            &TextStyle {
                align: Align::Center,
                ..Default::default()
            },
            Some(300.0),
        );
        let right = layout(
            text,
            &TextStyle {
                align: Align::End,
                ..Default::default()
            },
            Some(300.0),
        );
        let x = |t: &TextLayout| t.caret(17).x0; // after "hi"... position of the short line
        assert!(x(&centre) > x(&left) + 20.0, "{} {}", x(&centre), x(&left));
        assert!(
            x(&right) > x(&centre) + 20.0,
            "{} {}",
            x(&right),
            x(&centre)
        );
    }

    #[test]
    fn empty_text_and_odd_input_are_fine() {
        let e = lay("");
        assert_eq!(e.outline.elements().len(), 0);
        assert!(
            e.height > 0.0,
            "an empty line still has a height for the caret"
        );
        assert!(e.caret(0).height() > 10.0);
        let weird = lay("a\u{0}b\r\n\u{202e}x\u{1F600}\t");
        assert!(weird.lines >= 2);
        assert!(!lay("日本語 text العربية").outline.elements().is_empty());
    }

    #[test]
    fn line_infos_give_text_and_baselines() {
        let t = lay("first\nsecond line");
        let l = t.line_infos();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].text, "first");
        assert_eq!(l[1].text, "second line");
        assert!(l[1].baseline > l[0].baseline + 15.0, "{l:?}");
        assert!(l[0].baseline > 10.0 && l[0].baseline < t.height);
        let centred = layout(
            "long first line\nhi",
            &TextStyle {
                align: Align::Center,
                ..Default::default()
            },
            Some(300.0),
        );
        let c = centred.line_infos();
        assert!(c[1].x > c[0].x + 20.0, "{c:?}");
    }

    #[test]
    fn identical_requests_share_one_layout() {
        let a = lay("cache me");
        let b = lay("cache me");
        assert!(Arc::ptr_eq(&a, &b));
        let c = layout(
            "cache me",
            &TextStyle {
                size: 25.0,
                ..Default::default()
            },
            None,
        );
        assert!(!Arc::ptr_eq(&a, &c));
    }
}
