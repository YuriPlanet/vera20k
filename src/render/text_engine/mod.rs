//! VERA's interface text engine beneath [`crate::render::bit_font::BitFont`].
//!
//! Text is shaped, bidi-ordered, line-broken and given fallback fonts by
//! `parley`, in native (800x600) pixels; each glyph is then rasterised for
//! the scale it draws at and placed one texel to one window pixel from a
//! shared atlas. Layout does not depend on the draw scale, so one cached
//! layout serves every scale.
//!
//! Classic uses GAME.FNT before the bundled fallback fonts:
//! - GAME.FNT itself, as an outline font of pixel squares ([`fnt_font`]),
//!   with its missing letters drawn in its style ([`fnt_fill`]); without the
//!   game's files, those drawn letters alone.
//! - Behind it, the bundled Noto fonts ([`fonts`]) for what it lacks, such as
//!   Arabic and Thai: shaped as vector fonts, so letters join and marks
//!   stack. The browser build fetches them: Noto Sans before the game
//!   starts, the others the first time text needs one ([`web_fonts`]). An
//!   installer's build reads those others from the languages folder.
//!
//! In Classic, every glyph draws as hard pixels on the line's native
//! grid ([`pixels`]), so a glyph off that grid, squeezed narrower or shrunk
//! still lights whole pixels.
//! Noto prefers the bundled faces and rasterizes their coverage at display size.
//! While VERA's HD art draws the interface ([`crate::render::hd_switch::interface`])
//! Classic text drawn larger than native has smooth outlines instead ([`smooth`]):
//! the same letters in the same places.
//!
//! Presentation only: nothing here reaches the simulation.

mod atlas;
mod fnt_fill;
pub mod fnt_font;
pub mod fonts;
mod letters;
mod pixels;
mod smooth;
pub mod web_fonts;

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use parley::fontique::Blob;
use parley::{
    Alignment, AlignmentOptions, BreakReason, FontContext, FontFamily, FontFamilyName, FontWeight,
    FontWidth, Layout, LayoutContext, OverflowWrap, PositionedLayoutItem, StyleProperty,
};

use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};

pub use atlas::SUBPIXEL_STEPS;
use atlas::{GlyphAtlas, GlyphKey, SIZE_STEPS};
use fonts::{BASELINE, CJK_WEIGHT, LATIN_WEIGHT, LATIN_WIDTH_PERCENT, OTHER_WEIGHT, TextClass};

/// How far a text is squeezed to fit the box it draws in: narrower letters,
/// along the bundled fonts' width axis, at their own height. VERA's own:
/// gamemd cuts off what does not fit, and translations run longer than the
/// English the boxes were drawn for. What the narrowest letters still do not
/// fit is cut off as gamemd cuts it: smaller letters would read worse, since
/// GAME.FNT's whole-pixel strokes run together when shrunk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Fit(u8);

/// Each step's width as a share of the text's own. Noto Sans's width axis
/// ends at 62.5, a quarter narrower than Latin text's 82.
const FIT_STEPS: [f32; 3] = [1.0, 72.0 / LATIN_WIDTH_PERCENT, 62.5 / LATIN_WIDTH_PERCENT];

impl Fit {
    /// The text as designed.
    pub const NONE: Self = Self(0);
    /// The narrowest letters: the last step, where a word too long for a
    /// line splits.
    pub const TIGHTEST: Self = Self(FIT_STEPS.len() as u8 - 1);

    /// The next step, or `None` past the tightest.
    pub fn tighter(self) -> Option<Self> {
        (self < Self::TIGHTEST).then_some(Self(self.0 + 1))
    }

    fn width(self) -> f32 {
        FIT_STEPS[usize::from(self.0)]
    }
}

/// One positioned glyph of a shaped line, in native pixels.
#[derive(Clone, Copy, Debug)]
pub struct ShapedGlyph {
    font: u16,
    coords: u16,
    pub id: u16,
    /// Pen position from the line's left edge.
    pub x: f32,
    /// Offset from the baseline, y down.
    pub y: f32,
    pub size: f32,
    /// Byte offset of the glyph's cluster in the shaped text.
    pub cluster: u32,
    /// GAME.FNT's missing-glyph stand-in: no font has the character.
    pub missing: bool,
}

/// One line of shaped text.
#[derive(Clone, Debug, Default)]
pub struct ShapedLine {
    /// Byte range in the shaped text, without the trailing whitespace a wrap
    /// broke after.
    pub start: usize,
    pub end: usize,
    /// Advance without trailing whitespace, native pixels.
    pub width: f32,
    /// The paragraph runs right to left.
    pub rtl: bool,
    /// A word too long for the line was split at its end.
    pub split: bool,
    pub glyphs: Vec<ShapedGlyph>,
}

#[derive(Debug, Default)]
pub struct ShapedText {
    pub lines: Vec<ShapedLine>,
}

impl ShapedText {
    pub fn width(&self) -> f32 {
        self.lines.iter().map(|line| line.width).fold(0.0, f32::max)
    }
}

/// A registered font: its bytes and how its glyphs are placed and drawn.
struct FontSlot {
    data: Blob<u8>,
    index: u32,
    baseline_shift: f32,
    /// The GAME.FNT font, whose outlines are already pixel squares on the
    /// native grid: glyph 0 is native's missing-glyph stand-in. The bundled
    /// fonts' glyphs draw through [`pixels`] instead.
    original: bool,
    /// Narrow faces have a compact shaping table. The actual glyph comes
    /// from these pixel rectangles on its first atlas miss.
    narrow: Option<(Arc<fnt_font::FaceSource>, f32)>,
}

/// The engine: fonts, cached layouts and the glyph atlas.
pub struct TextEngine {
    fonts: FontContext,
    layout_cx: LayoutContext<()>,
    scale_cx: swash::scale::ScaleContext,
    slots: Vec<FontSlot>,
    /// Blob id and face index to slot.
    slot_of: HashMap<(u64, u32), u16>,
    coords: Vec<Vec<i16>>,
    /// Family names in the bundled fallback order, each with its font's
    /// place in [`fonts::bundled`].
    bundled_stack: Vec<(usize, String)>,
    /// The bundled fonts this build fetches that are not registered yet
    /// ([`web_fonts`]): place and baseline shift.
    unfetched: Vec<(usize, f32)>,
    /// [`web_fonts::arrivals`] when the engine last registered what arrived.
    arrivals_seen: usize,
    /// The folder a waiting font is read from, where an installer made one.
    font_folder: Option<std::path::PathBuf>,
    /// GAME.FNT's family at each width a [`Fit`] narrows to, as designed
    /// first ([`fnt_font`]).
    original_families: Vec<(f32, String)>,
    original_source: Option<Arc<fnt_font::FaceSource>>,
    /// GAME.FNT's slot and the glyph each of its code points draws with.
    original_slot: Option<u16>,
    noto: bool,
    /// Whether the last frame's text had smooth outlines for VERA's HD art.
    hd: bool,
    layouts: HashMap<(u32, Fit, bool), HashMap<String, Arc<ShapedText>>>,
    cached_layouts: usize,
    atlas: GlyphAtlas,
    /// The interface language, so CJK text takes its region's glyph forms
    /// (Noto Sans CJK carries Japanese, Korean and Traditional variants).
    locale: Option<String>,
    /// The interface language reads right to left.
    right_to_left: bool,
    /// The `i18n::catalog_revision` `locale` and `right_to_left` were read
    /// at ([`Self::follow_interface_language`]); none before the first.
    language_revision: Option<u64>,
}

/// Cached layouts kept before the cache starts over.
const LAYOUT_CACHE_LIMIT: usize = 8192;

/// How many fonts the browser build has fetched ([`web_fonts`]): text drawn
/// before one arrived may draw differently after.
pub fn fetched_fonts() -> usize {
    web_fonts::arrivals()
}

/// GAME.FNT's family for `fit` among [`TextEngine::original_families`]: the
/// face narrowed to its width.
fn original_family(families: &[(f32, String)], fit: Fit) -> Option<&str> {
    let width = fit.width();
    families
        .iter()
        .min_by(|(a, _), (b, _)| (a - width).abs().total_cmp(&(b - width).abs()))
        .map(|(_, family)| family.as_str())
}

impl TextEngine {
    pub fn new(gpu: Option<(&wgpu::Device, &wgpu::Queue, &BatchRenderer)>) -> Self {
        #[cfg(target_os = "android")]
        if fonts::map_picture() {
            return Self::with_fonts(gpu, [], None);
        }
        Self::with_fonts(gpu, fonts::bundled(), crate::i18n::installed_language_dir())
    }

    /// The engine with `bundled`'s fonts in their fallback order; one without
    /// bytes is registered once [`web_fonts`] has fetched it, from
    /// `font_folder` outside the browser.
    fn with_fonts(
        gpu: Option<(&wgpu::Device, &wgpu::Queue, &BatchRenderer)>,
        bundled: impl IntoIterator<Item = fonts::BundledFont>,
        font_folder: Option<std::path::PathBuf>,
    ) -> Self {
        let mut engine = Self {
            fonts: FontContext {
                collection: parley::fontique::Collection::new(
                    parley::fontique::CollectionOptions {
                        shared: false,
                        system_fonts: false,
                    },
                ),
                source_cache: Default::default(),
            },
            layout_cx: LayoutContext::new(),
            scale_cx: swash::scale::ScaleContext::new(),
            slots: Vec::new(),
            slot_of: HashMap::new(),
            coords: vec![Vec::new()],
            bundled_stack: Vec::new(),
            unfetched: Vec::new(),
            arrivals_seen: 0,
            font_folder,
            original_families: Vec::new(),
            original_source: None,
            original_slot: None,
            noto: false,
            hd: false,
            layouts: HashMap::new(),
            cached_layouts: 0,
            atlas: GlyphAtlas::new(gpu),
            locale: None,
            right_to_left: false,
            language_revision: None,
        };
        for (place, font) in bundled.into_iter().enumerate() {
            match font.data {
                Some(data) => {
                    engine.add_bundled(place, Blob::new(Arc::new(data)), font.baseline_shift);
                }
                None => engine.unfetched.push((place, font.baseline_shift)),
            }
        }
        engine.add_fetched_fonts();
        engine
    }

    /// Register bundled font `place` behind the bundled fonts before it.
    fn add_bundled(&mut self, place: usize, blob: Blob<u8>, baseline_shift: f32) {
        for family in self.register(blob, baseline_shift, false) {
            if !self.bundled_stack.iter().any(|(_, known)| *known == family) {
                let at = self
                    .bundled_stack
                    .partition_point(|&(before, _)| before <= place);
                self.bundled_stack.insert(at, (place, family));
            }
        }
    }

    /// Register the waiting fonts [`web_fonts`] has fetched since the engine
    /// last looked, and lay text out again with them.
    fn add_fetched_fonts(&mut self) {
        let arrivals = web_fonts::arrivals();
        if arrivals == self.arrivals_seen {
            return;
        }
        self.arrivals_seen = arrivals;
        let waiting = self.unfetched.len();
        for (place, baseline_shift) in std::mem::take(&mut self.unfetched) {
            match web_fonts::fetched(place) {
                Some(blob) => self.add_bundled(place, blob, baseline_shift),
                None => self.unfetched.push((place, baseline_shift)),
            }
        }
        if self.unfetched.len() != waiting {
            self.clear_layouts();
        }
    }

    /// Fetch the waiting fonts `text` draws from: for each character GAME.FNT
    /// lacks, the first bundled font that maps it.
    fn fetch_fonts_for(&self, text: &str) {
        for c in text.chars() {
            if let Some(place) = web_fonts::owner(c)
                && self.unfetched.iter().any(|&(waiting, _)| waiting == place)
                && (self.noto || !self.original_draws(c))
            {
                web_fonts::fetch(place, self.font_folder.as_deref());
            }
        }
    }

    /// Whether GAME.FNT, first in the fallback order, draws `c`.
    fn original_draws(&self, c: char) -> bool {
        self.original_slot.is_some_and(|slot| {
            let slot = &self.slots[usize::from(slot)];
            swash::FontRef::from_index(slot.data.as_ref(), slot.index as usize)
                .is_some_and(|font| font.charmap().map(c) != 0)
        })
    }

    /// The engine without GAME.FNT (no game files yet, or a damaged
    /// archive): the letters it lacks, drawn in its style ([`fnt_fill`]),
    /// stand in for all of its own.
    pub fn without_fnt(gpu: Option<(&wgpu::Device, &wgpu::Queue, &BatchRenderer)>) -> Self {
        use crate::render::bit_font::{BITMAP_ROWS, CELL_HEIGHT};
        let mut engine = Self::new(gpu);
        engine.set_original_font(fnt_font::FntFont::build(
            &crate::assets::fnt_file::FntFile::blank(CELL_HEIGHT, BITMAP_ROWS),
            BASELINE as u32,
            None,
        ));
        engine
    }

    /// Register a font's faces; returns their family names.
    fn register(&mut self, blob: Blob<u8>, baseline_shift: f32, original: bool) -> Vec<String> {
        let registered = self.fonts.collection.register_fonts(blob.clone(), None);
        let mut families = Vec::new();
        for (family, faces) in registered {
            if let Some(name) = self.fonts.collection.family_name(family) {
                families.push(name.to_owned());
            }
            for face in faces {
                let index = face.index();
                let slot = self.slots.len() as u16;
                self.slots.push(FontSlot {
                    data: blob.clone(),
                    index,
                    baseline_shift,
                    original,
                    narrow: None,
                });
                self.slot_of.insert((blob.id(), index), slot);
            }
        }
        families
    }

    /// Put GAME.FNT ahead of the bundled fonts.
    pub fn set_original_font(&mut self, font: fnt_font::FntFont) {
        let first_slot = self.slots.len() as u16;
        self.original_families.clear();
        self.original_source = Some(Arc::new(font.source));
        self.ensure_original_width(Fit::NONE);
        self.original_slot = (usize::from(first_slot) < self.slots.len()).then_some(first_slot);
        self.clear_layouts();
    }

    /// The full-width face owns the original slot. Narrow faces use the
    /// same glyph order and rounding, and only occupy slots once requested.
    fn ensure_original_width(&mut self, fit: Fit) {
        let Some(source) = &self.original_source else {
            return;
        };
        let width = fit.width();
        if self.original_families.iter().any(|&(w, _)| w == width) {
            return;
        }
        let narrow = (fit != Fit::NONE).then(|| (Arc::clone(source), width));
        let data = source.face(width, narrow.is_some());
        let first = self.slots.len();
        let families = self.register(Blob::new(Arc::new(data)), 0.0, true);
        for slot in &mut self.slots[first..] {
            slot.narrow = narrow.clone();
        }
        if let Some(family) = families.into_iter().next() {
            self.original_families.push((width, family));
            if self.original_families.len() == FIT_STEPS.len() {
                self.original_source = None;
            }
        }
    }

    /// Read the interface language (`i18n::interface_language`) again when
    /// the catalog changed since this engine last did: at its first text,
    /// after a pick in the Language list and after the language files
    /// reloaded. Every font follows it, a scenario's GAME.FNT font included.
    fn follow_interface_language(&mut self) {
        if self.language_revision == Some(crate::i18n::catalog_revision()) {
            return;
        }
        let (revision, tag, right_to_left) = crate::i18n::interface_language();
        self.language_revision = Some(revision);
        self.set_locale(Some(&tag), right_to_left);
    }

    /// The interface language and whether it reads right to left.
    fn set_locale(&mut self, locale: Option<&str>, right_to_left: bool) {
        let locale = locale.map(str::to_owned);
        if self.locale != locale || self.right_to_left != right_to_left {
            self.locale = locale;
            self.right_to_left = right_to_left;
            self.clear_layouts();
        }
    }

    fn clear_layouts(&mut self) {
        self.layouts.clear();
        self.cached_layouts = 0;
    }

    pub fn set_noto(&mut self, enabled: bool) {
        if self.noto != enabled {
            self.noto = enabled;
            self.clear_layouts();
        }
    }

    pub fn uses_noto(&self) -> bool {
        self.noto
    }

    pub fn atlas_texture(&self) -> Option<&BatchTexture> {
        self.atlas.texture()
    }

    pub fn atlas_epoch(&self) -> std::sync::Weak<()> {
        self.atlas.epoch()
    }

    pub fn begin_frame(&mut self, gpu: Option<(&wgpu::Device, &BatchRenderer)>) {
        // Batches kept from the frames before hold the other glyphs.
        let hd = crate::render::hd_switch::interface();
        if std::mem::replace(&mut self.hd, hd) != hd {
            self.atlas.renew_epoch();
        }
        self.atlas.begin_frame(gpu);
    }

    /// Shape `text` at `fit`, wrapping at `max_width` native pixels (0: one
    /// line per paragraph). Cached.
    #[cfg(test)]
    pub fn shape(&mut self, text: &str, max_width: u32, fit: Fit) -> Arc<ShapedText> {
        self.shape_weighted(text, max_width, fit, false)
    }

    pub fn shape_weighted(
        &mut self,
        text: &str,
        max_width: u32,
        fit: Fit,
        bold: bool,
    ) -> Arc<ShapedText> {
        let bold = self.noto && bold;
        self.follow_interface_language();
        if !self.unfetched.is_empty() {
            self.add_fetched_fonts();
        }
        if let Some(shaped) = self
            .layouts
            .get(&(max_width, fit, bold))
            .and_then(|layouts| layouts.get(text))
        {
            return Arc::clone(shaped);
        }
        if !self.unfetched.is_empty() {
            self.fetch_fonts_for(text);
            // A font read from the languages folder has already come.
            self.add_fetched_fonts();
        }
        if !text.is_empty() && fit != Fit::NONE {
            self.ensure_original_width(fit);
        }
        crate::render::text_audit::laid_out(text);
        let shaped = Arc::new(self.shape_uncached(text, max_width, fit, bold));
        if self.cached_layouts >= LAYOUT_CACHE_LIMIT {
            self.clear_layouts();
        }
        self.cached_layouts += 1;
        self.layouts
            .entry((max_width, fit, bold))
            .or_default()
            .insert(text.to_owned(), Arc::clone(&shaped));
        shaped
    }

    fn shape_uncached(&mut self, text: &str, max_width: u32, fit: Fit, bold: bool) -> ShapedText {
        let mut lines = Vec::new();
        for (start, end) in paragraphs(text) {
            let paragraph = &text[start..end];
            if paragraph.is_empty() {
                lines.push(ShapedLine {
                    start,
                    end,
                    ..Default::default()
                });
                continue;
            }
            if max_width == 0 && paragraph.contains('\t') {
                lines.push(self.shape_tabbed(paragraph, start, fit, bold));
            } else {
                let paragraph = paragraph.replace('\t', " ");
                self.shape_paragraph(&paragraph, start, max_width, fit, bold, &mut lines);
            }
        }
        ShapedText { lines }
    }

    /// GAME.FNT's tab stops: every [`crate::render::bit_font::TAB_WIDTH`]
    /// pixels from the line start.
    fn shape_tabbed(&mut self, paragraph: &str, start: usize, fit: Fit, bold: bool) -> ShapedLine {
        let tab = crate::render::bit_font::TAB_WIDTH as f32;
        let mut line = ShapedLine {
            start,
            end: start + paragraph.len(),
            ..Default::default()
        };
        let mut x = 0.0;
        let mut offset = start;
        for (index, segment) in paragraph.split('\t').enumerate() {
            if index > 0 {
                x = ((x / tab).floor() + 1.0) * tab;
            }
            // Before a leading tab, after a trailing one and between two in a
            // row there is nothing to draw. parley lays out empty text as a
            // space, whose line range then runs past the empty segment.
            if segment.is_empty() {
                offset += 1;
                continue;
            }
            let mut segment_lines = Vec::new();
            self.shape_paragraph(segment, offset, 0, fit, bold, &mut segment_lines);
            for segment_line in segment_lines {
                line.rtl |= segment_line.rtl;
                line.glyphs
                    .extend(segment_line.glyphs.into_iter().map(|mut glyph| {
                        glyph.x += x;
                        glyph
                    }));
                x += segment_line.width;
            }
            offset += segment.len() + 1;
        }
        line.width = x;
        line
    }

    /// Shape one paragraph (no hard breaks) into lines appended to `lines`.
    /// `base` is the paragraph's byte offset in the caller's text.
    fn shape_paragraph(
        &mut self,
        paragraph: &str,
        base: usize,
        max_width: u32,
        fit: Fit,
        bold: bool,
        lines: &mut Vec<ShapedLine>,
    ) {
        let mut stack: Vec<FontFamilyName<'_>> = Vec::with_capacity(self.bundled_stack.len() + 1);
        let original = original_family(&self.original_families, fit)
            .map(|family| FontFamilyName::Named(Cow::Borrowed(family)));
        if !self.noto {
            stack.extend(original.clone());
        }
        stack.extend(
            self.bundled_stack
                .iter()
                .map(|(_, family)| FontFamilyName::Named(Cow::Borrowed(family.as_str()))),
        );
        if self.noto {
            stack.extend(original);
        }
        let locale = self
            .locale
            .as_deref()
            .and_then(|tag| parley::Language::parse(tag).ok());
        let mut builder = self
            .layout_cx
            .ranged_builder(&mut self.fonts, paragraph, 1.0, false);
        // In a right-to-left language a paragraph with a right-to-left letter
        // reads from the right, though it may start with a name or a number;
        // others take the direction of their first letter that has one.
        if self.right_to_left && paragraph.chars().any(crate::i18n::is_right_to_left_letter) {
            builder.set_base_direction(parley::BaseDirection::Rtl);
        }
        builder.push_default(StyleProperty::FontFamily(FontFamily::List(Cow::Borrowed(
            &stack,
        ))));
        builder.push_default(StyleProperty::FontSize(TextClass::Latin.size()));
        // Noto Sans has a real 700 weight. CJK continues to use its regular
        // face below so dense ideographs keep their open counters.
        let (weight, width) = if self.noto {
            (if bold { 700.0 } else { 400.0 }, 100.0)
        } else {
            (LATIN_WEIGHT, LATIN_WIDTH_PERCENT)
        };
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(weight)));
        builder.push_default(StyleProperty::FontWidth(FontWidth::from_percentage(
            width * fit.width(),
        )));
        builder.push_default(StyleProperty::OverflowWrap(OverflowWrap::Anywhere));
        builder.push_default(StyleProperty::Locale(locale));
        // Runs of one size class: CJK at GAME.FNT's full cell, other scripts at
        // their reading size, both at their own weight and normal width, each
        // narrowed and shrunk as `fit` asks.
        let mut run: Option<(usize, TextClass)> = None;
        let push_run = |builder: &mut parley::RangedBuilder<'_, ()>,
                        start: usize,
                        end: usize,
                        class: TextClass| {
            let weight = match class {
                TextClass::Latin => return,
                TextClass::Cjk => CJK_WEIGHT,
                TextClass::Other(_) => OTHER_WEIGHT,
            };
            builder.push(StyleProperty::FontSize(class.size()), start..end);
            builder.push(
                StyleProperty::FontWeight(FontWeight::new(weight)),
                start..end,
            );
            builder.push(
                StyleProperty::FontWidth(FontWidth::from_percentage(100.0 * fit.width())),
                start..end,
            );
        };
        for (at, c) in paragraph.char_indices() {
            let class = TextClass::of(c);
            match run {
                Some((_, current)) if current == class => {}
                Some((run_start, current)) => {
                    push_run(&mut builder, run_start, at, current);
                    run = Some((at, class));
                }
                None => run = Some((at, class)),
            }
        }
        if let Some((run_start, current)) = run {
            push_run(&mut builder, run_start, paragraph.len(), current);
        }
        let mut layout: Layout<()> = builder.build(paragraph);
        layout.break_all_lines((max_width > 0).then_some(max_width as f32));
        layout.align(Alignment::Left, AlignmentOptions::default());
        let rtl = layout.is_rtl();

        for line in layout.lines() {
            let metrics = line.metrics();
            let range = line.text_range();
            let trimmed_end = range.start + paragraph[range.clone()].trim_end().len();
            let mut shaped = ShapedLine {
                start: base + range.start,
                end: base + trimmed_end,
                width: (metrics.advance - metrics.hanging_advance).max(0.0),
                rtl,
                split: line.break_reason() == BreakReason::Emergency,
                glyphs: Vec::new(),
            };
            // A right-to-left line hangs its trailing whitespace at the left.
            let left = if rtl { metrics.hanging_advance } else { 0.0 } + metrics.offset;
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let run = glyph_run.run();
                let font = run.font();
                let Some(&slot) = self.slot_of.get(&(font.data.id(), font.index)) else {
                    continue;
                };
                let coords = intern_coords(
                    &mut self.coords,
                    run.normalized_coords().iter().map(|coord| coord.to_bits()),
                );
                let size = run.font_size();
                let original = self.slots[usize::from(slot)].original;
                let mut x = glyph_run.offset() - left;
                for cluster in run.visual_clusters() {
                    let cluster_start = (base + cluster.text_range().start) as u32;
                    for glyph in cluster.glyphs() {
                        shaped.glyphs.push(ShapedGlyph {
                            font: slot,
                            coords,
                            id: glyph.id as u16,
                            x: x + glyph.x,
                            y: glyph.y,
                            size,
                            cluster: cluster_start,
                            missing: original && glyph.id == 0,
                        });
                        x += glyph.advance;
                    }
                }
            }
            lines.push(shaped);
        }
    }

    /// Emit `line`'s glyphs with its left edge at `origin` (device pixels,
    /// the top of the line) and every native pixel `scale` device pixels.
    /// `tint` picks each glyph's colour, or `None` to leave it out.
    pub fn emit_line(
        &mut self,
        line: &ShapedLine,
        origin: [f32; 2],
        scale: f32,
        depth: f32,
        mut tint: impl FnMut(&ShapedGlyph) -> Option<[f32; 3]>,
        out: &mut Vec<SpriteInstance>,
    ) {
        for glyph in &line.glyphs {
            let Some(color) = tint(glyph) else { continue };
            let slot = &self.slots[usize::from(glyph.font)];
            // A glyph draws on the line's native pixel grid: its pen's whole
            // native pixel places it, and the rest of the pen position goes
            // into which pixels it lights.
            let baseline = BASELINE + slot.baseline_shift + glyph.y;
            let (x, y, phase) = if self.noto && !slot.original {
                (glyph.x, baseline, 0)
            } else {
                let (x, phase_x) = split_phase(glyph.x);
                let (y, phase_y) = split_phase(baseline);
                (x, y, phase_x | phase_y << 4)
            };
            if let Some(instance) = self.place_glyph(
                glyph.font,
                glyph.coords,
                glyph.id,
                glyph.size * scale,
                (glyph.size, phase),
                [origin[0] + x * scale, origin[1] + y * scale],
                depth,
                color,
            ) {
                out.push(instance);
            }
        }
    }

    /// One glyph drawn `pixel_size` pixels tall, `native` its native size and
    /// pen phase ([`split_phase`]), with `pen` (device pixels, on the
    /// baseline) at the corner of the native pixel the pen lies in.
    fn place_glyph(
        &mut self,
        font: u16,
        coords: u16,
        id: u16,
        pixel_size: f32,
        (native_size, phase): (f32, u8),
        pen: [f32; 2],
        depth: f32,
        tint: [f32; 3],
    ) -> Option<SpriteInstance> {
        let (whole_x, subpixel) = split_subpixel(pen[0]);
        let smooth = self.noto && !self.slots[usize::from(font)].original;
        let key = GlyphKey {
            font,
            coords,
            glyph: id,
            smooth,
            hd: !smooth && pixel_size > native_size * 1.01 && crate::render::hd_switch::interface(),
            size: (pixel_size * SIZE_STEPS).round() as u32,
            subpixel,
            native: (native_size * SIZE_STEPS).round() as u32,
            phase,
        };
        let placed = match self.atlas.get(&key) {
            Some(placed) => placed,
            None => self.rasterize(key)?,
        }?;
        Some(SpriteInstance {
            position: [
                whole_x + placed.offset[0],
                pen[1].round() + placed.offset[1],
            ],
            size: placed.size,
            uv_origin: placed.uv_origin,
            uv_size: placed.uv_size,
            depth,
            tint,
            alpha: 1.0,
            ..Default::default()
        })
    }

    /// Rasterise `key` into the atlas. `None` when the atlas is full this
    /// frame; `Some(None)` for a glyph with no pixels.
    fn rasterize(&mut self, key: GlyphKey) -> Option<Option<atlas::AtlasGlyph>> {
        match self.render_glyph(key) {
            Some(glyph) => self
                .atlas
                .insert(key, glyph.size, glyph.offset, &glyph.alpha),
            None => self.atlas.insert(key, [0, 0], [0, 0], &[]),
        }
    }

    /// `key`'s native pixels scaled to its size ([`pixels`]) and where they
    /// hang from the pen, or `None` for a glyph with no pixels.
    fn render_glyph(&mut self, key: GlyphKey) -> Option<RasterGlyph> {
        // GAME.FNT's faces hold the same glyphs, each narrowed to a width: a
        // smooth one is the glyph as designed, squeezed.
        let slot = &self.slots[usize::from(key.font)];
        let designed = self
            .original_slot
            .zip(slot.narrow.as_ref().map(|&(_, width)| width))
            .filter(|_| key.hd);
        let (font_slot, width) = designed.unwrap_or((key.font, 1.0));
        let slot = &self.slots[usize::from(font_slot)];
        let narrow;
        let (font, glyph) = if let Some((source, width)) = &slot.narrow {
            narrow = source.raster_face(*width, key.glyph)?;
            (swash::FontRef::from_index(&narrow, 0)?, 0)
        } else {
            (
                swash::FontRef::from_index(slot.data.as_ref(), slot.index as usize)?,
                key.glyph,
            )
        };
        let subpixel = f32::from(key.subpixel) / f32::from(SUBPIXEL_STEPS);
        if key.smooth {
            use swash::scale::{Render, Source};
            let mut scaler = self
                .scale_cx
                .builder(font)
                .size(key.size as f32 / SIZE_STEPS)
                .normalized_coords(self.coords[usize::from(key.coords)].iter())
                .build();
            let image = Render::new(&[Source::Outline])
                .offset(swash::zeno::Vector::new(subpixel, 0.0))
                .render(&mut scaler, glyph)?;
            return Some(RasterGlyph {
                size: [image.placement.width, image.placement.height],
                offset: [image.placement.left, -image.placement.top],
                alpha: image.data,
            });
        }
        let mut scaler = self
            .scale_cx
            .builder(font)
            .size(key.native as f32 / SIZE_STEPS)
            .normalized_coords(self.coords[usize::from(key.coords)].iter())
            .build();
        let phase = [key.phase & 0xF, key.phase >> 4].map(|p| f32::from(p) / PHASE_STEPS);
        let outline = scaler.scale_outline(glyph)?;
        let scale = key.size as f32 / key.native as f32;
        if key.hd {
            let letter = if slot.original {
                let mut letter = smooth::letter(&pixels::of_outline(&outline, [0.0; 2]));
                if key.native == (fonts::LATIN_SIZE * SIZE_STEPS).round() as u32 {
                    smooth::sharpen_tops(&mut letter, scale);
                }
                letter
            } else {
                pixels::segments(&outline)
            };
            return smooth::filled(&smooth::scaled(letter, width, phase, scale, subpixel));
        }
        pixels::scaled(&pixels::of_outline(&outline, phase), scale, subpixel)
    }

    /// GAME.FNT's outline font's slot.
    #[cfg(test)]
    pub fn original_slot(&self) -> Option<u16> {
        self.original_slot
    }

    /// Draw GAME.FNT glyph `id` with its pen at `pen` (device pixels: left
    /// edge, top of the line), every font pixel `scale` device pixels.
    /// Rasterize a single line of localized text directly to an RGBA8 pixel
    /// buffer on the CPU (with optional drop shadow) for Horizon's early
    /// cold-startup progress screen before `BatchRenderer` finishes compiling.
    #[cfg(target_os = "horizon")]
    pub fn rasterize_rgba_line(
        &mut self,
        text: &str,
        scale: f32,
        color: [u8; 3],
        shadow_offset: u32,
    ) -> (u32, u32, Vec<u8>) {
        self.atlas.begin_frame(None);
        let shaped = self.shape_weighted(text, 0, Fit::NONE, false);
        let mut quads = Vec::new();
        let pad_x = 4.0f32;
        let pad_y = 4.0f32;
        for line in &shaped.lines {
            self.emit_line(line, [pad_x, pad_y], scale, 0.0, |_| Some([1.0; 3]), &mut quads);
        }
        let mut max_x = 1usize;
        let mut max_y = 1usize;
        for quad in &quads {
            let rx = (quad.position[0].max(0.0) + quad.size[0]).ceil() as usize;
            let ry = (quad.position[1].max(0.0) + quad.size[1]).ceil() as usize;
            max_x = max_x.max(rx);
            max_y = max_y.max(ry);
        }
        let shadow = shadow_offset as usize;
        let w = (max_x + shadow + 4).clamp(1, 2048);
        let h = (max_y + shadow + 4).clamp(1, 256);
        let [atlas_w, atlas_h] = self.atlas.size();
        let atlas_wf = atlas_w as f32;
        let atlas_hf = atlas_h as f32;
        let mut alpha_buf = vec![0u8; w * h];
        for quad in &quads {
            let tex_x = (quad.uv_origin[0] * atlas_wf).round() as u32;
            let tex_y = (quad.uv_origin[1] * atlas_hf).round() as u32;
            let qw = quad.size[0].round().max(0.0) as usize;
            let qh = quad.size[1].round().max(0.0) as usize;
            let dst_x0 = quad.position[0].round() as isize;
            let dst_y0 = quad.position[1].round() as isize;
            for row in 0..qh {
                let sy = tex_y + row as u32;
                let dy = dst_y0 + row as isize;
                if sy >= atlas_h || dy < 0 || dy as usize >= h {
                    continue;
                }
                for col in 0..qw {
                    let sx = tex_x + col as u32;
                    let dx = dst_x0 + col as isize;
                    if sx >= atlas_w || dx < 0 || dx as usize >= w {
                        continue;
                    }
                    let a = self.atlas.alpha_at(sx, sy);
                    if a == 0 {
                        continue;
                    }
                    let dst = &mut alpha_buf[dy as usize * w + dx as usize];
                    *dst = (u32::from(a) + u32::from(*dst) * (255 - u32::from(a)) / 255) as u8;
                }
            }
        }
        let mut rgba = vec![0u8; w * h * 4];
        if shadow > 0 {
            for y in 0..h.saturating_sub(shadow) {
                for x in 0..w.saturating_sub(shadow) {
                    let a = alpha_buf[y * w + x];
                    if a == 0 {
                        continue;
                    }
                    let idx = ((y + shadow) * w + (x + shadow)) * 4;
                    rgba[idx + 3] = ((u32::from(a) * 210) / 255) as u8;
                }
            }
        }
        for y in 0..h {
            for x in 0..w {
                let fg_a = u32::from(alpha_buf[y * w + x]);
                if fg_a == 0 {
                    continue;
                }
                let idx = (y * w + x) * 4;
                let bg_a = u32::from(rgba[idx + 3]);
                let out_a = fg_a + bg_a * (255 - fg_a) / 255;
                if out_a > 0 {
                    rgba[idx] = ((u32::from(color[0]) * fg_a) / out_a) as u8;
                    rgba[idx + 1] = ((u32::from(color[1]) * fg_a) / out_a) as u8;
                    rgba[idx + 2] = ((u32::from(color[2]) * fg_a) / out_a) as u8;
                    rgba[idx + 3] = out_a as u8;
                }
            }
        }
        (w as u32, h as u32, rgba)
    }

    pub fn place_original_glyph(
        &mut self,
        id: u16,
        cjk: bool,
        pen: [f32; 2],
        scale: f32,
        depth: f32,
        tint: [f32; 3],
    ) -> Option<SpriteInstance> {
        let slot = self.original_slot?;
        let size = if cjk {
            fonts::CJK_SIZE
        } else {
            fonts::LATIN_SIZE
        };
        self.place_glyph(
            slot,
            0,
            id,
            size * scale,
            (size, 0),
            [pen[0], pen[1] + BASELINE * scale],
            depth,
            tint,
        )
    }
}

/// A rasterised glyph: `size[0] * size[1]` coverage bytes whose top-left
/// sits `offset` pixels from the pen (y down).
struct RasterGlyph {
    size: [u32; 2],
    offset: [i32; 2],
    alpha: Vec<u8>,
}

/// Pen phase steps per native pixel, each way.
const PHASE_STEPS: f32 = 8.0;

/// A native coordinate split into its whole pixel and the nearest
/// [`PHASE_STEPS`] step past it.
fn split_phase(at: f32) -> (f32, u8) {
    let whole = at.floor();
    let step = ((at - whole) * PHASE_STEPS).round();
    if step == PHASE_STEPS {
        (whole + 1.0, 0)
    } else {
        (whole, step as u8)
    }
}

/// A device x split into its whole pixel and the nearest sub-pixel step.
fn split_subpixel(x: f32) -> (f32, u8) {
    let whole = x.floor();
    let step = ((x - whole) * f32::from(SUBPIXEL_STEPS)).round() as u8;
    if step == SUBPIXEL_STEPS {
        (whole + 1.0, 0)
    } else {
        (whole, step)
    }
}

fn intern_coords(table: &mut Vec<Vec<i16>>, coords: impl Iterator<Item = i16>) -> u16 {
    let coords: Vec<i16> = coords.collect();
    if let Some(index) = table.iter().position(|known| *known == coords) {
        return index as u16;
    }
    table.push(coords);
    (table.len() - 1) as u16
}

/// Paragraph byte ranges, split at `\r\n`, `\r` and `\n`.
fn paragraphs(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let (mut start, mut at) = (0, 0);
    while at < bytes.len() {
        match bytes[at] {
            b'\r' => {
                out.push((start, at));
                at += if bytes.get(at + 1) == Some(&b'\n') {
                    2
                } else {
                    1
                };
                start = at;
            }
            b'\n' => {
                out.push((start, at));
                at += 1;
                start = at;
            }
            _ => at += 1,
        }
    }
    out.push((start, text.len()));
    out
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    /// Alpha of an `w` x `h` canvas after drawing `text` at (2, 0): the
    /// glyph quads the engine emits, filled from its atlas texel for pixel.
    fn draw(engine: &mut TextEngine, text: &str, scale: f32, w: usize, h: usize) -> Vec<u8> {
        draw_fit(engine, text, Fit::NONE, scale, w, h)
    }

    /// [`draw`] squeezed to `fit`.
    fn draw_fit(
        engine: &mut TextEngine,
        text: &str,
        fit: Fit,
        scale: f32,
        w: usize,
        h: usize,
    ) -> Vec<u8> {
        let shaped = engine.shape(text, 0, fit);
        let mut quads = Vec::new();
        for line in &shaped.lines {
            engine.emit_line(line, [2.0, 0.0], scale, 0.0, |_| Some([1.0; 3]), &mut quads);
        }
        let [atlas_w, atlas_h] = engine.atlas.size().map(|d| d as f32);
        let mut canvas = vec![0u8; w * h];
        for quad in &quads {
            let texel = [
                (quad.uv_origin[0] * atlas_w).round() as u32,
                (quad.uv_origin[1] * atlas_h).round() as u32,
            ];
            for row in 0..quad.size[1] as usize {
                for col in 0..quad.size[0] as usize {
                    let x = quad.position[0] as usize + col;
                    let y = quad.position[1] as usize + row;
                    let a = engine
                        .atlas
                        .alpha_at(texel[0] + col as u32, texel[1] + row as u32);
                    let dst = &mut canvas[y * w + x];
                    *dst = (u32::from(a) + u32::from(*dst) * (255 - u32::from(a)) / 255) as u8;
                }
            }
        }
        canvas
    }

    /// Without the game's files, text still draws in GAME.FNT's style: every
    /// letter as [`fnt_fill`] draws the ones it lacks, in whole pixels.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn without_game_fnt_text_draws_in_its_style() {
        let mut engine = TextEngine::without_fnt(None);
        let text = "Import the game files: 1.001";
        let original = engine.original_slot().expect("drawn letters registered");
        let shaped = engine.shape(text, 0, Fit::NONE);
        let glyphs = &shaped.lines[0].glyphs;
        assert!(glyphs.iter().all(|g| g.font == original && g.id != 0));
        let alpha = draw(&mut engine, text, 1.0, 200, 24);
        assert!(alpha.contains(&255) && alpha.iter().all(|&a| a == 0 || a == 255));
    }

    #[test]
    fn original_font_builds_each_width_on_demand_in_any_order() {
        let mut engine = TextEngine::without_fnt(None);
        let original = engine.original_slot();
        assert_eq!(engine.original_families.len(), 1);
        let label = "Units ready";
        let plain = engine.shape(label, 0, Fit::NONE);
        let tight = engine.shape(label, 0, Fit::TIGHTEST);
        assert_eq!(engine.original_families.len(), 2);
        assert!(engine.original_source.is_some());
        let again = engine.shape(label, 0, Fit::TIGHTEST);
        assert!(Arc::ptr_eq(&tight, &again));
        let middle = engine.shape(label, 0, Fit::NONE.tighter().unwrap());
        assert!(tight.width() < middle.width() && middle.width() < plain.width());
        assert_eq!(engine.original_slot(), original);
        assert_eq!(engine.original_families.len(), FIT_STEPS.len());
        assert!(engine.original_source.is_none());
    }

    #[test]
    fn narrow_faces_match_complete_contours_for_layout_and_raster() {
        let mut compact = TextEngine::without_fnt(None);
        let mut reference = TextEngine::without_fnt(None);
        let source = reference.original_source.take().unwrap();
        for fit in [Fit::NONE.tighter().unwrap(), Fit::TIGHTEST] {
            let width = fit.width();
            let data = source.face(width, false);
            let families = reference.register(Blob::new(Arc::new(data)), 0.0, true);
            reference
                .original_families
                .push((width, families[0].clone()));
            for text in ["Ready 12 / West", "Ünità 1: ÁÉ Ç", "ABC 12 研究"] {
                let a = compact.shape(text, 58, fit);
                let b = reference.shape(text, 58, fit);
                assert_eq!(a.width(), b.width());
                assert_eq!(a.lines.len(), b.lines.len());
                for (left, right) in a.lines.iter().zip(&b.lines) {
                    assert_eq!((left.start, left.end), (right.start, right.end));
                    let positions = |line: &ShapedLine| {
                        line.glyphs
                            .iter()
                            .map(|g| (g.id, g.x, g.y))
                            .collect::<Vec<_>>()
                    };
                    assert_eq!(positions(left), positions(right));
                }
                for scale in [1.0, 1.25, 2.0] {
                    assert_eq!(
                        draw_fit(&mut compact, text, fit, scale, 420, 60),
                        draw_fit(&mut reference, text, fit, scale, 420, 60)
                    );
                }
            }
        }
    }

    #[test]
    fn hd_narrow_face_smooths_from_the_designed_glyph() {
        let mut engine = TextEngine::without_fnt(None);
        // Request the tightest face before the middle one so slot order does
        // not match FIT_STEPS.
        let tight = engine.shape("R", 0, Fit::TIGHTEST);
        let plain = engine.shape("R", 0, Fit::NONE);
        let key = |glyph: &ShapedGlyph| GlyphKey {
            font: glyph.font,
            coords: glyph.coords,
            glyph: glyph.id,
            smooth: false,
            hd: true,
            size: (glyph.size * 2.0 * SIZE_STEPS).round() as u32,
            subpixel: 0,
            native: (glyph.size * SIZE_STEPS).round() as u32,
            phase: 0,
        };
        let tight_glyph = engine
            .render_glyph(key(&tight.lines[0].glyphs[0]))
            .expect("smooth narrow glyph");
        let plain_glyph = engine
            .render_glyph(key(&plain.lines[0].glyphs[0]))
            .expect("smooth full-width glyph");
        assert!(tight_glyph.size[0] < plain_glyph.size[0]);
        assert!(tight_glyph.alpha.iter().any(|&a| (1..255).contains(&a)));
    }

    #[test]
    fn noto_bold_uses_a_real_latin_weight_and_keeps_cjk_regular() {
        let mut engine = TextEngine::new(None);
        engine.set_noto(true);
        let label = "Save 鍵盤";
        let regular = engine.shape_weighted(label, 0, Fit::NONE, false);
        let bold = engine.shape_weighted(label, 0, Fit::NONE, true);
        let signature = |shaped: &ShapedText, cjk| {
            shaped.lines[0]
                .glyphs
                .iter()
                .filter(|glyph| (glyph.cluster >= 5) == cjk)
                .map(|glyph| (glyph.font, glyph.id, glyph.coords))
                .collect::<Vec<_>>()
        };
        assert!(!signature(&regular, true).is_empty());
        assert_eq!(signature(&regular, true), signature(&bold, true));
        assert_ne!(signature(&regular, false), signature(&bold, false));
    }

    #[test]
    fn arabic_runs_right_to_left() {
        let mut engine = TextEngine::new(None);
        let shaped = engine.shape("مرحبا 42", 0, Fit::NONE);
        let line = &shaped.lines[0];
        assert!(line.rtl);
        let first = line
            .glyphs
            .iter()
            .find(|g| g.cluster == 0)
            .expect("first letter");
        let last_letter = line
            .glyphs
            .iter()
            .filter(|g| (g.cluster as usize) < "مرحبا".len())
            .min_by(|a, b| a.x.total_cmp(&b.x))
            .expect("letters");
        assert!(
            first.x > last_letter.x,
            "the first letter is drawn rightmost"
        );
        // The number keeps its own left-to-right order, left of the word.
        let four = line
            .glyphs
            .iter()
            .find(|g| g.cluster as usize == "مرحبا ".len())
            .unwrap();
        let two = line
            .glyphs
            .iter()
            .find(|g| g.cluster as usize == "مرحبا 4".len())
            .unwrap();
        assert!(four.x < two.x && two.x < last_letter.x);
    }

    /// In a right-to-left language a sentence that starts with a name still
    /// reads from the right; text without a right-to-left letter keeps the
    /// order of its first letter.
    #[test]
    fn a_right_to_left_language_reads_a_sentence_from_the_right() {
        let mut engine = TextEngine::new(None);
        let name_on_the_right = |engine: &mut TextEngine, text: &str| {
            let shaped = engine.shape(text, 0, Fit::NONE);
            let line = &shaped.lines[0];
            let x = |at: usize| {
                line.glyphs
                    .iter()
                    .find(|g| g.cluster as usize == at)
                    .unwrap()
                    .x
            };
            let last = text.char_indices().last().unwrap().0;
            (line.rtl, x(0) > x(last))
        };
        let sentence = "Tanya انضم";
        assert_eq!(name_on_the_right(&mut engine, sentence), (false, false));
        engine.set_locale(Some("ar"), true);
        assert_eq!(name_on_the_right(&mut engine, sentence), (true, true));
        assert_eq!(name_on_the_right(&mut engine, "Abort?"), (false, false));
    }

    /// A language file rewritten while the game runs turns the fonts'
    /// reading direction, as a pick in the Language list does. The probe
    /// changes the process's interface language, so it runs in a process of
    /// its own.
    #[test]
    fn a_reloaded_language_file_turns_the_reading_direction() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "render::text_engine::tests::reloaded_language_probe",
                "--nocapture",
                "--test-threads=1",
            ])
            .env("VERA20K_LANGUAGE_RELOAD_PROBE", "1")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("VERA20K_LANGUAGE_RELOAD_PROBE=done"),
            "{output:?}"
        );
    }

    /// [`a_reloaded_language_file_turns_the_reading_direction`]'s process.
    #[test]
    fn reloaded_language_probe() {
        if std::env::var_os("VERA20K_LANGUAGE_RELOAD_PROBE").is_none() {
            return;
        }
        let dir =
            std::env::temp_dir().join(format!("vera20k-language-reload-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("vera20k.xx.ini");
        std::fs::write(&file, "[Strings]\nVERA:Unlimited=Unlimited\n").unwrap();
        assert_eq!(crate::i18n::init(Some(&dir), Some("xx")), "xx");
        let mut engine = TextEngine::new(None);
        let mut reads_from_the_right = || engine.shape("Tanya انضم", 0, Fit::NONE).lines[0].rtl;
        assert!(!reads_from_the_right());
        std::fs::write(&file, "[Strings]\nVERA:Unlimited=غير محدود\n").unwrap();
        assert!(crate::i18n::LanguageFileWatch::default().poll(Some(&dir)));
        let turned = reads_from_the_right();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(turned, "the rewritten file reads right to left");
        println!("VERA20K_LANGUAGE_RELOAD_PROBE=done");
    }

    #[test]
    fn text_without_spaces_breaks_between_its_words() {
        let mut engine = TextEngine::new(None);
        // Chinese breaks between any two ideographs.
        let text = "这是一个没有空格的很长的句子";
        let shaped = engine.shape(text, 5 * 15, Fit::NONE);
        assert!(shaped.lines.len() >= 3);
        for line in &shaped.lines {
            assert!(line.width <= 75.0, "{line:?}");
            assert!(text.is_char_boundary(line.start) && line.end > line.start);
        }
        // Thai has no word dictionary (Cargo.toml's parley): a run breaks
        // where its line runs out, never before a combining vowel or tone
        // mark.
        let text = "ภาษาไทยไม่มีช่องว่างระหว่างคำ";
        let shaped = engine.shape(text, 60, Fit::NONE);
        assert!(shaped.lines.len() >= 2);
        for line in &shaped.lines {
            assert!(line.width <= 60.0, "{line:?}");
        }
        for line in &shaped.lines[1..] {
            let first = text[line.start..].chars().next().unwrap() as u32;
            assert!(
                !matches!(first, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E),
                "line starts with mark U+{first:04X}"
            );
        }
    }

    #[test]
    fn wrapped_lines_report_their_text_without_the_break_space() {
        let mut engine = TextEngine::new(None);
        let text = "Pause requested - waiting for the relay";
        let shaped = engine.shape(text, 120, Fit::NONE);
        assert!(shaped.lines.len() >= 2);
        for pair in shaped.lines.windows(2) {
            assert_eq!(&text[pair[0].end..pair[1].start], " ");
        }
        assert_eq!(shaped.lines.last().unwrap().end, text.len());
    }
}
