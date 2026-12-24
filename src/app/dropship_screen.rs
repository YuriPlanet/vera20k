//! TS `Dropship_Screen` (gamemd 0x004B6C30) presentation and local draft.
//!
//! The screen holds the player's picks as a [`LoadoutDraft`]. Each change
//! goes into the match as a draft record ([`service`]); Space, Enter or a
//! click on the hint send the loadout itself, and when the time runs out the
//! match accepts the last draft. The layout is native data
//! ([`DropshipScreenLayout`]). Input, highlights, the tooltip, the title,
//! pilot and row lights and the text follow FS-21's Phobos PR 2270
//! (`src/Misc/Hooks.DropshipLoadout.cpp` at `1f10a34`) with or without Phobos
//! keys. The cross-dissolves are not drawn.

use crate::render::batch::{BatchTexture, SpriteInstance};
use crate::render::bit_font::TextWeight;
use crate::render::chrome_atlas::{
    ChromeAtlasEntry, ChromePiece, embedded_picture_piece, load_palette, load_shp,
    pack_chrome_atlas, pcx_piece, picture_piece, shp_file_piece, shp_piece, solid_piece,
};
use crate::render::shell_paint::{push_entry_native, quad};
use crate::rules::ruleset::{DropshipRemasteredTheme, SideIdx};
use crate::sim::command::Command;
use crate::sim::dropship_loadout::{
    LoadoutCountdown, LoadoutDraft, LoadoutType, SLOTS_PER_DROPSHIP,
};
use crate::sim::intern::InternedId;

const SLOT_YS: [[[i32; 5]; 3]; 3] = [
    [[69, 69, 119, 119, 119], [0; 5], [0; 5]],
    [[69, 69, 119, 119, 119], [209, 209, 259, 259, 259], [0; 5]],
    [
        [39, 39, 89, 89, 89],
        [159, 159, 209, 209, 209],
        [279, 279, 329, 329, 329],
    ],
];

/// Native coordinates relative to the centred DROP000n background. A later
/// Menu SDK route (veraui.ini / ui.wasm) is meant to replace this data.
#[derive(Debug, Clone)]
pub(crate) struct DropshipScreenLayout {
    pub background_fallback: [i32; 2],
    pub cameo_origin: [i32; 2],
    pub cameo_size: [i32; 2],
    pub cameo_step: [i32; 2],
    pub scroll_up: [i32; 2],
    pub scroll_down: [i32; 2],
    pub scroll_size: [i32; 2],
    pub slot_origin_x: i32,
    pub slot_step_x: i32,
    pub slot_size: [i32; 2],
    /// The "Press SPACE" hint, which a click also accepts.
    pub continue_button: [i32; 4],
    /// PR 2270's `LoadoutLocation`, `PilotLitLocation` and the first
    /// `DGreenLocation`, 50 pixels a row.
    pub title: [i32; 2],
    pub pilot: [i32; 2],
    pub green: [i32; 2],
    pub green_step: i32,
    /// `DropshipListCameoLocationN`, `DropshipRowLightLocationN` and the
    /// slot locations: positions that replace the TS grid's.
    pub list_locations: Vec<Option<[i32; 2]>>,
    pub green_locations: [Option<[i32; 2]>; 4],
    pub slot_locations: [Option<[i32; 2]>; 15],
}

impl Default for DropshipScreenLayout {
    fn default() -> Self {
        Self {
            background_fallback: [640, 400],
            cameo_origin: [491, 25],
            cameo_size: [64, 48],
            cameo_step: [68, 50],
            scroll_up: [527, 229],
            scroll_down: [557, 229],
            scroll_size: [28, 24],
            slot_origin_x: 53,
            slot_step_x: 66,
            slot_size: [64, 48],
            continue_button: [142, 383, 180, 15],
            title: [45, 2],
            pilot: [284, 151],
            green: [371, 10],
            green_step: 50,
            list_locations: vec![None; 8],
            green_locations: [None; 4],
            slot_locations: [None; 15],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hit {
    Cameo(usize),
    Slot(usize),
    Up,
    Down,
    Continue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditPart {
    Slot(usize),
    List(usize),
    Title,
    Pilot,
    RowLight(usize),
    Up,
    Down,
    Continue,
}

impl EditPart {
    /// The part's label: its key's own word, such as `Slot1`.
    fn name(self) -> String {
        match self {
            Self::Slot(k) => format!("Slot{}", k + 1),
            part => part.key().replace("Dropship", "").replace("Location", ""),
        }
    }

    fn key(self) -> String {
        match self {
            // The key of the slot's own dropship, which beats the shared one.
            Self::Slot(k) => format!("Dropship{}SlotLocation{}", k / 5 + 1, k % 5 + 1),
            Self::List(i) => format!("DropshipListCameoLocation{}", i + 1),
            Self::Title => "DropshipTitleLocation".into(),
            Self::Pilot => "DropshipPilotLightLocation".into(),
            Self::RowLight(i) => format!("DropshipRowLightLocation{}", i + 1),
            Self::Up => "DropshipUpArrowLocation".into(),
            Self::Down => "DropshipDownArrowLocation".into(),
            Self::Continue => "DropshipContinueLocation".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditButton {
    Save,
    Reset,
}

#[derive(Debug, Clone, Copy)]
struct EditGrab {
    part: EditPart,
    cursor: [i32; 2],
    position: [i32; 2],
}

#[derive(Debug, Clone)]
struct LayoutEdit {
    before: DropshipScreenLayout,
    grab: Option<EditGrab>,
    button: Option<EditButton>,
}

impl DropshipScreenLayout {
    fn cameo_rect(&self, i: usize) -> [i32; 4] {
        if let Some([x, y]) = self.list_locations.get(i).copied().flatten() {
            return [x, y, self.cameo_size[0], self.cameo_size[1]];
        }
        [
            self.cameo_origin[0] + self.cameo_step[0] * (i % 2) as i32,
            self.cameo_origin[1] + self.cameo_step[1] * (i / 2) as i32,
            self.cameo_size[0],
            self.cameo_size[1],
        ]
    }

    fn slot_rect(&self, dropships: usize, k: usize) -> Option<[i32; 4]> {
        if k < dropships * 5
            && let Some([x, y]) = self.slot_locations.get(k).copied().flatten()
        {
            return Some([x, y, self.slot_size[0], self.slot_size[1]]);
        }
        let ship = k / 5;
        let slot = k % 5;
        let y = *SLOT_YS
            .get(dropships.checked_sub(1)?)?
            .get(ship)?
            .get(slot)?;
        Some([
            self.slot_origin_x + self.slot_step_x * (if slot < 2 { slot } else { slot - 2 }) as i32,
            y,
            self.slot_size[0],
            self.slot_size[1],
        ])
    }

    fn hit(
        &self,
        point: [i32; 2],
        origin: [i32; 2],
        scale: i32,
        sidebar: bool,
        dropships: usize,
    ) -> Option<Hit> {
        // Sidebar cells and controls are already in screen pixels. Legacy
        // keeps its original hangar-relative hit coordinates.
        let column_point = if sidebar {
            point
        } else {
            [point[0] - origin[0], point[1] - origin[1]]
        };
        for i in 0..self.list_locations.len() {
            if contains(self.cameo_rect(i), column_point) {
                return Some(Hit::Cameo(i));
            }
        }
        let column_hit = || {
            if contains(
                [
                    self.scroll_up[0],
                    self.scroll_up[1],
                    self.scroll_size[0],
                    self.scroll_size[1],
                ],
                column_point,
            ) {
                return Some(Hit::Up);
            }
            if contains(
                [
                    self.scroll_down[0],
                    self.scroll_down[1],
                    self.scroll_size[0],
                    self.scroll_size[1],
                ],
                column_point,
            ) {
                return Some(Hit::Down);
            }
            None
        };
        if sidebar && let Some(hit) = column_hit() {
            return Some(hit);
        }
        let p = [
            (point[0] - origin[0]).div_euclid(scale),
            (point[1] - origin[1]).div_euclid(scale),
        ];
        for k in 0..dropships.saturating_mul(5) {
            if self.slot_rect(dropships, k).is_some_and(|r| contains(r, p)) {
                return Some(Hit::Slot(k));
            }
        }
        // The hangar's "Press SPACE" line continues in both styles.
        (!sidebar)
            .then(column_hit)
            .flatten()
            .or_else(|| contains(self.continue_button, p).then_some(Hit::Continue))
    }
}

/// The virtual 1024x768 layout of `DropshipType=Modern`, fitted whole
/// into the window and centered. Coordinates are native pixels so the same
/// rectangles serve drawing and hit testing; the bit font and cameo quads
/// follow `scale`.
#[derive(Debug, Clone)]
struct RemasteredLayout {
    scale: f32,
    header: [i32; 4],
    bottom: [i32; 4],
    groups: Vec<[i32; 4]>,
    slots: Vec<[i32; 4]>,
    slot_images: Vec<[i32; 4]>,
    catalog: [i32; 4],
    catalog_header: [i32; 4],
    catalog_cards: Vec<[i32; 4]>,
    catalog_images: Vec<[i32; 4]>,
    up: [i32; 4],
    down: [i32; 4],
    rail: [i32; 4],
    credits: [i32; 4],
    status: [i32; 4],
    continue_button: [i32; 4],
    continue_hit: [i32; 4],
    hint: [i32; 4],
}

impl RemasteredLayout {
    fn new(size: [i32; 2], dropships: usize) -> Self {
        let scale = (size[0] as f32 / 1024.0)
            .min(size[1] as f32 / 768.0)
            .max(0.25);
        let ox = (size[0] as f32 - 1024.0 * scale) / 2.0;
        let oy = (size[1] as f32 - 768.0 * scale) / 2.0;
        let r = |x: f32, y: f32, w: f32, h: f32| -> [i32; 4] {
            let x0 = (ox + x * scale).round() as i32;
            let y0 = (oy + y * scale).round() as i32;
            let x1 = (ox + (x + w) * scale).round() as i32;
            let y1 = (oy + (y + h) * scale).round() as i32;
            [x0, y0, (x1 - x0).max(1), (y1 - y0).max(1)]
        };
        let n = dropships.min(3);
        let (group_h, group_gap, start_y, card_w, card_h, cameo_w, cameo_h, row_gap): (
            f32,
            f32,
            f32,
            f32,
            f32,
            f32,
            f32,
            f32,
        ) = match n {
            // Retail cameos include their own name band, so each card is a
            // 5:4 cameo tile with a 4 px frame; no separate label is drawn.
            0 | 1 => (236.0, 0.0, 110.0, 126.0, 102.0, 118.0, 94.0, 18.0),
            2 => (236.0, 16.0, 104.0, 126.0, 102.0, 118.0, 94.0, 18.0),
            _ => (174.0, 6.0, 94.0, 88.0, 72.0, 80.0, 64.0, 8.0),
        };
        let mut groups = Vec::with_capacity(n);
        let mut slots = Vec::with_capacity(n * 5);
        let mut slot_images = Vec::with_capacity(n * 5);
        let x = 22.0;
        let y0 = start_y;
        let grid_h = 2.0 * card_h + row_gap;
        let card_top = ((group_h - grid_h) / 2.0).max(0.0);
        for ship in 0..n {
            let group = r(x, y0 + ship as f32 * (group_h + group_gap), 432.0, group_h);
            groups.push(group);
            let gy = y0 + ship as f32 * (group_h + group_gap) + card_top;
            for slot in 0..5 {
                let (col, row) = if slot < 2 {
                    (slot, 0.0)
                } else {
                    (slot - 2, 1.0)
                };
                let gx = x + 17.0 + col as f32 * 136.0;
                let cy = gy + row * (card_h + row_gap);
                // Three-dropship cards are narrower cameo tiles centered in
                // the same three columns, so their icon still fits edge to edge.
                let card_x = gx + (126.0 - card_w) / 2.0;
                let card = r(card_x, cy, card_w, card_h);
                let image = r(card_x + 4.0, cy + 4.0, cameo_w, cameo_h);
                slots.push(card);
                slot_images.push(image);
            }
        }
        let mut catalog_cards = Vec::with_capacity(8);
        let mut catalog_images = Vec::with_capacity(8);
        for i in 0..8 {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            // Tiles fill the tray evenly between the scroll buttons: 12 px
            // side margins around the two columns and 23 px top and bottom.
            let cx = 766.0 + col * 116.0;
            let cy = 111.0 + row * 128.0;
            catalog_cards.push(r(cx, cy, 108.0, 88.0));
            catalog_images.push(r(cx + 4.0, cy + 4.0, 100.0, 80.0));
        }
        Self {
            scale,
            header: r(22.0, 16.0, 688.0, 64.0),
            bottom: r(18.0, 654.0, 988.0, 98.0),
            groups,
            slots,
            slot_images,
            catalog: r(716.0, 16.0, 286.0, 634.0),
            catalog_header: r(730.0, 24.0, 258.0, 28.0),
            catalog_cards,
            catalog_images,
            up: r(728.0, 60.0, 26.0, 28.0),
            down: r(728.0, 606.0, 26.0, 28.0),
            rail: r(739.0, 96.0, 4.0, 500.0),
            credits: r(590.0, 666.0, 204.0, 52.0),
            status: r(36.0, 670.0, 540.0, 62.0),
            continue_button: r(812.0, 664.0, 182.0, 44.0),
            continue_hit: r(804.0, 658.0, 198.0, 72.0),
            hint: r(790.0, 714.0, 226.0, 20.0),
        }
    }

    fn hit(&self, point: [i32; 2], dropships: usize) -> Option<Hit> {
        for (i, card) in self.catalog_cards.iter().enumerate() {
            if contains(*card, point) {
                return Some(Hit::Cameo(i));
            }
        }
        if contains(self.up, point) {
            return Some(Hit::Up);
        }
        if contains(self.down, point) {
            return Some(Hit::Down);
        }
        for k in 0..dropships.min(3) * SLOTS_PER_DROPSHIP {
            if self.slots.get(k).is_some_and(|card| contains(*card, point)) {
                return Some(Hit::Slot(k));
            }
        }
        contains(self.continue_hit, point).then_some(Hit::Continue)
    }

    fn over_list(&self, point: [i32; 2]) -> bool {
        contains(self.catalog, point)
    }
}

fn contains(r: [i32; 4], p: [i32; 2]) -> bool {
    p[0] >= r[0]
        && p[1] >= r[1]
        && p[0] < r[0].saturating_add(r[2])
        && p[1] < r[1].saturating_add(r[3])
}

/// The single right-edge strip from the local side's sidebar art.
pub(crate) struct SidebarColumn {
    art: SidebarPageArt,
    spec: crate::ui::sidebar::SidebarChromeLayoutSpec,
    screen_size: Option<[i32; 2]>,
    width: i32,
    /// Chrome pieces relative to the strip's top-left corner.
    pieces: Vec<(
        crate::ui::sidebar::SidebarPart,
        crate::ui::sidebar::ArtKey,
        [i32; 2],
    )>,
    plate: [i32; 4],
    /// The sidebar's text colour (`SetSidebarTextColor @ 0x0072F440`).
    text_color: [f32; 3],
}

impl SidebarColumn {
    fn new(art: SidebarPageArt, spec: crate::ui::sidebar::SidebarChromeLayoutSpec) -> Self {
        let [r, g, b] = spec.side_text;
        Self {
            art,
            spec,
            screen_size: None,
            width: art.plate[0].max(art.row[0]),
            pieces: Vec::new(),
            plate: [0, 0, art.plate[0], art.plate[1]],
            text_color: [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0],
        }
    }
}

/// The sizes of the sidebar pieces a [`SidebarColumn`] is laid out from, in
/// art pixels.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SidebarPageArt {
    pub plate: [i32; 2],
    pub row: [i32; 2],
    pub end: [i32; 2],
    pub foot: [i32; 2],
    pub scroll: [i32; 2],
}

impl SidebarPageArt {
    fn of(atlas: &crate::render::sidebar_chrome::SidebarChromeAtlas) -> Option<Self> {
        use crate::ui::sidebar::{ArtKey, SidebarPart};
        let size = |entry: Option<crate::render::sidebar_chrome::SidebarChromeEntry>| {
            entry.map(|e| [e.pixel_size[0] as i32, e.pixel_size[1] as i32])
        };
        Some(Self {
            plate: size(atlas.art(SidebarPart::Credits, ArtKey::Art, 0))?,
            row: size(atlas.art(SidebarPart::Cameos, ArtKey::RowArt, 0))?,
            end: size(atlas.art(SidebarPart::Cameos, ArtKey::EndArt, 0)).unwrap_or([0, 0]),
            foot: size(atlas.art(SidebarPart::Cameos, ArtKey::FootArt, 0)).unwrap_or([0, 0]),
            scroll: size(atlas.art(SidebarPart::ScrollUp, ArtKey::Art, 0)).unwrap_or([28, 24]),
        })
    }
}

/// Lays out one sidebar strip and puts its hit regions in screen pixels.
fn sidebar_column(
    art: SidebarPageArt,
    spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
    size: [i32; 2],
    layout: &mut DropshipScreenLayout,
) -> SidebarColumn {
    use crate::ui::sidebar::{ArtKey, SidebarPart};
    let width = art.plate[0].max(art.row[0]);
    let x = size[0] - width;
    let inset = [spec.cameo_inset_x as i32, spec.cameo_inset_y as i32];
    let pitch = spec.cameo_column_pitch as i32;
    let cell = [spec.cameo_width as i32, spec.cameo_height as i32];
    let row_h = art.row[1].max(1);
    let rows = ((size[1] - art.plate[1] - art.end[1] - art.foot[1]) / row_h).max(4) as usize;
    let top = art.plate[1];
    let mut pieces = vec![(SidebarPart::Credits, ArtKey::Art, [0, 0])];
    for row in 0..rows {
        pieces.push((
            SidebarPart::Cameos,
            ArtKey::RowArt,
            [0, top + row as i32 * row_h],
        ));
    }
    let rows_bottom = top + rows as i32 * row_h;
    pieces.push((SidebarPart::Cameos, ArtKey::EndArt, [0, rows_bottom]));
    pieces.push((
        SidebarPart::Cameos,
        ArtKey::FootArt,
        [0, rows_bottom + art.end[1]],
    ));
    layout.list_locations = (0..rows * 2)
        .map(|i| {
            Some([
                x + inset[0] + pitch * (i % 2) as i32,
                top + inset[1] + row_h * (i / 2) as i32,
            ])
        })
        .collect();
    layout.cameo_size = cell;
    // The scroll buttons sit where the sidebar puts them: measured from the
    // strip's left edge at the bottom of its last row.
    let at = |part: SidebarPart| {
        let [x, y] = spec.place(part);
        [x as i32, rows_bottom + y as i32]
    };
    let up = at(SidebarPart::ScrollUp);
    let down = at(SidebarPart::ScrollDown);
    layout.scroll_up = [x + up[0], up[1]];
    layout.scroll_down = [x + down[0], down[1]];
    layout.scroll_size = art.scroll;
    pieces.push((SidebarPart::ScrollUp, ArtKey::Art, up));
    pieces.push((SidebarPart::ScrollDown, ArtKey::Art, down));
    let [r, g, b] = spec.side_text;
    SidebarColumn {
        art,
        spec: *spec,
        screen_size: Some(size),
        width,
        pieces,
        plate: [0, 0, art.plate[0], art.plate[1]],
        text_color: [r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0],
    }
}

struct Art {
    texture: BatchTexture,
    background: ChromeAtlasEntry,
    up: Option<ChromeAtlasEntry>,
    down: Option<ChromeAtlasEntry>,
    /// LOADOUT.SHP's frames: the title typed in (PR 2270 `LoadoutLocation`).
    title: Vec<ChromeAtlasEntry>,
    /// PILOTLIT.SHP's frames.
    pilot: Vec<ChromeAtlasEntry>,
    /// DGREEN1..4.SHP's frames, one row of unit pictures each.
    green: Vec<Vec<ChromeAtlasEntry>>,
}

/// The original hangar aircraft illustration compiled into the program and
/// uploaded once per screen for `DropshipType=Modern`.
struct RemasteredBackdrop {
    texture: BatchTexture,
    image: ChromeAtlasEntry,
}

/// Where a dragged unit came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragSource {
    List,
    Slot(usize),
}

/// A press on a unit picture or a taken slot: it becomes a drag once the
/// pointer moves 15 pixels (Manhattan) before the release, else it is a
/// click (PR 2270 `Run`: `bDragPending`, `bIsDragging`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Drag {
    ty: LoadoutType,
    /// Where a unit lifted out of a slot came from (it keeps it).
    origin: crate::sim::dropship_loadout::SlotOrigin,
    source: DragSource,
    start: [i32; 2],
    active: bool,
}

/// The 4:3 backdrop scene and its debug label for one Remastered look.
/// Generated scene art, like the original neutral hangar illustration. It is
/// compiled into the program, except that the browser build fetches a look's
/// scene when a screen opens in it ([`web_backdrop`]): `$scene` is the
/// embedded bytes or the file.
macro_rules! remastered_backdrops {
    ($theme:expr, $scene:ident) => {
        match $theme {
            DropshipRemasteredTheme::Hangar => (
                $scene!("dropship_remastered_hangar.webp"),
                "remastered hangar",
            ),
            DropshipRemasteredTheme::Flightline => (
                $scene!("dropship_backdrops/allied-flightline.webp"),
                "allied flightline",
            ),
            DropshipRemasteredTheme::CoastalAirbase => (
                $scene!("dropship_backdrops/allied-coastal-airbase.webp"),
                "allied coastal airbase",
            ),
            DropshipRemasteredTheme::SignalCorps => (
                $scene!("dropship_backdrops/soviet-signal-corps.webp"),
                "soviet signal corps",
            ),
            DropshipRemasteredTheme::RedAlert => (
                $scene!("dropship_backdrops/soviet-red-alert.webp"),
                "soviet red alert",
            ),
            DropshipRemasteredTheme::WinterDepot => (
                $scene!("dropship_backdrops/soviet-winter-depot.webp"),
                "soviet winter depot",
            ),
            DropshipRemasteredTheme::Dominion => (
                $scene!("dropship_backdrops/yuri-dominion.webp"),
                "yuri dominion",
            ),
            DropshipRemasteredTheme::PsiGrid => (
                $scene!("dropship_backdrops/yuri-psi-grid.webp"),
                "yuri psi grid",
            ),
            DropshipRemasteredTheme::CliffsideDock => (
                $scene!("dropship_backdrops/yuri-cliffside-dock.webp"),
                "yuri cliffside dock",
            ),
            DropshipRemasteredTheme::TransportHarbor => (
                $scene!("dropship_backdrops/amphibious-transport-harbor.webp"),
                "amphibious transport harbor",
            ),
        }
    };
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn remastered_backdrop_source(theme: DropshipRemasteredTheme) -> (&'static [u8], &'static str) {
    remastered_backdrops!(theme, include_bytes)
}

/// The scene for `theme`, or `None` when it does not load. In the browser,
/// also `None` until its file has arrived.
fn load_remastered_backdrop(
    renderer: &crate::app::renderer_state::RendererState,
    theme: DropshipRemasteredTheme,
) -> Option<RemasteredBackdrop> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let (bytes, label) = remastered_backdrop_source(theme);
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let fetched = web_backdrop::take(theme)?;
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let (bytes, label) = (fetched.0.as_slice(), fetched.1);
    let piece = embedded_picture_piece(bytes, label).ok()?;
    let (texture, entries) = pack_chrome_atlas(
        &renderer.gpu,
        &renderer.batch_renderer,
        "Dropship remastered backdrop",
        &[piece],
    )?;
    Some(RemasteredBackdrop {
        texture,
        image: *entries.first()?,
    })
}

/// The browser build's scenes: ten pictures no visitor needs all of, so each
/// is fetched from the package (`pkg/dropship/`, tools/wasm/build.py) the
/// first time a screen opens in its look. The screen works meanwhile, on the
/// look's plain colour.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
mod web_backdrop {
    use super::DropshipRemasteredTheme;
    use std::cell::RefCell;

    thread_local! {
        /// The scene being fetched, then its bytes once until a screen takes
        /// them. The browser's cache keeps the file for the next match.
        static SCENE: RefCell<Option<(DropshipRemasteredTheme, Option<Vec<u8>>)>> =
            const { RefCell::new(None) };
    }

    /// Ask for `theme`'s scene, in place of any other.
    pub(super) fn fetch(theme: DropshipRemasteredTheme) {
        let (file, _) = remastered_backdrops!(theme, stringify);
        // A literal's `stringify!` keeps its quotes; the package has no folders.
        let file = file.trim_matches('"').rsplit('/').next().unwrap_or(file);
        SCENE.set(Some((theme, None)));
        // Versioned, so a browser keeps it until the next build.
        let request = crate::render::web_host::fetch_package_file(
            &format!("dropship/{file}?v={}", env!("VERA20K_NETWORK_BUILD")),
            false,
        );
        wasm_bindgen_futures::spawn_local(async move {
            match wasm_bindgen_futures::JsFuture::from(request).await {
                Ok(bytes) => {
                    let bytes = js_sys::Uint8Array::new(&bytes).to_vec();
                    SCENE.with_borrow_mut(|scene| {
                        if let Some((_, arrived)) =
                            scene.as_mut().filter(|(asked, _)| *asked == theme)
                        {
                            *arrived = Some(bytes);
                        }
                    });
                }
                Err(error) => log::warn!("Could not fetch the loadout scene {file}: {error:?}"),
            }
        });
    }

    /// `theme`'s scene, once, when it has arrived.
    pub(super) fn take(theme: DropshipRemasteredTheme) -> Option<(Vec<u8>, &'static str)> {
        let (_, label) = remastered_backdrops!(theme, stringify);
        SCENE.with_borrow_mut(|scene| {
            let (_, arrived) = scene.as_mut().filter(|(asked, _)| *asked == theme)?;
            Some((arrived.take()?, label))
        })
    }
}

/// The look a Modern screen opens in: an explicit
/// `[General] DropshipStyle=` choice, else (`Auto`) the default for the
/// player's `[Sides]` index. There is no on-screen style picker.
fn remastered_theme_for(
    configured: Option<DropshipRemasteredTheme>,
    side: Option<SideIdx>,
) -> DropshipRemasteredTheme {
    configured.unwrap_or_else(|| DropshipRemasteredTheme::for_side(side))
}

/// PR 2270's pointer travel before a press becomes a drag.
const DRAG_DISTANCE: i32 = 15;

/// The animation clock: PR 2270's timers count 60 ticks a second.
const TICK_MS: u64 = 1000 / 60;

pub(crate) struct DropshipScreen {
    pub(crate) house: InternedId,
    pub(crate) candidates: Vec<LoadoutType>,
    pub(crate) draft: LoadoutDraft,
    pub(crate) top: usize,
    pub(crate) hovered_cameo: Option<usize>,
    pub(crate) hovered_slot: Option<usize>,
    /// The last unit bought, clicked or dropped (`lastSelected`): its
    /// picture in the list has a yellow frame.
    pub(crate) selected: Option<LoadoutType>,
    /// The pointer in render pixels.
    cursor: [i32; 2],
    pressed: Option<Hit>,
    drag: Option<Drag>,
    /// A sound the last input asks for; the caller plays it.
    pub(crate) sound: Option<crate::app::ui_sound::UiSound>,
    /// A sound by name (`DropshipDragSound`, `DropshipDropSound`).
    pub(crate) named_sound: Option<String>,
    /// The country's look and sound keys.
    pub(crate) look: crate::rules::phobos_dropship_loadout::DropshipLook,
    pub(crate) layout: DropshipScreenLayout,
    /// Positions from the mod/map at screen opening, for Reset and INI diffs.
    opened_layout: DropshipScreenLayout,
    edit: Option<LayoutEdit>,
    save_requested: bool,
    edit_status: Option<String>,
    edit_status_until_ms: u64,
    art: Option<Art>,
    opened_at_ms: u64,
    /// The DGREEN row lit by the last purchase, and when it started.
    green: Option<(usize, u64)>,
    /// The picks were sent: they are locked, and the screen waits for the
    /// other players and the start countdown.
    pub(crate) committed: bool,
    /// `DropshipType=Sidebar`: the side's right-edge column.
    pub(crate) column: Option<SidebarColumn>,
    /// `DropshipType=Modern`: the full-window dark-glass screen.
    remastered: bool,
    /// Modern look chosen at open from `DropshipStyle=` or,
    /// for `Auto`, the player's side: its palette and embedded backdrop.
    theme: DropshipRemasteredTheme,
    /// Backdrop scene for the chosen Remastered look.
    remastered_art: Option<RemasteredBackdrop>,
    /// Whole-pixel hangar scale for the cached sidebar window size.
    hangar_scale: i32,
    /// The draft's record as the match has it or is about to.
    sent: Vec<u8>,
    /// This player's records have arrived once the match has heard this many
    /// of them, or by frame `sent_until` at the latest.
    awaiting: u32,
    sent_until: u64,
    /// The layout editor's buttons are this wide: the longer label fits.
    edit_button_width: i32,
}

impl DropshipScreen {
    /// Opening music theme: an explicit `DropshipTheme` music value, else
    /// the active edition's `LOADING` track. `DropshipTheme` never chooses
    /// the look; that is `DropshipStyle`.
    pub(crate) fn opening_music_theme(&self) -> &str {
        DropshipRemasteredTheme::screen_music(self.look.theme.as_deref())
    }

    pub(crate) fn new(
        runtime: &crate::sim::runtime::SimRuntime,
        house: InternedId,
        renderer: &crate::app::renderer_state::RendererState,
        assets: Option<&crate::assets::asset_manager::AssetManager>,
        sidebar: Option<(
            &crate::render::sidebar_chrome::SidebarChromeAtlas,
            &crate::ui::sidebar::SidebarChromeLayoutSpec,
        )>,
    ) -> Self {
        let sim = &runtime.simulation;
        let n = sim
            .session()
            .dropship_loadouts()
            .settings(house)
            .starting_dropships();
        let remastered = runtime.resources.rules.general.dropship_remastered;
        let side = sim.houses().get(&house).and_then(|state| {
            runtime
                .resources
                .rules
                .country_side_index(sim.interner().resolve(state.house_type_id()))
        });
        let theme = remastered_theme_for(
            runtime.resources.rules.general.dropship_remastered_theme,
            side,
        );
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if remastered {
            web_backdrop::fetch(theme);
        }
        let remastered_art = remastered
            .then(|| load_remastered_backdrop(renderer, theme))
            .flatten();
        // VERA's look keys for the House's country (PR 2270's art keys).
        let look = sim
            .houses()
            .get(&house)
            .map(|state| {
                runtime
                    .resources
                    .rules
                    .dropship_loadout()
                    .look(sim.interner().resolve(state.house_type_id()))
            })
            .unwrap_or_default();
        // Modern draws it only in place of a backdrop that did not load. In
        // the browser the backdrop is still on its way here.
        let fetched = cfg!(all(
            feature = "wasm",
            target_arch = "wasm32",
            target_os = "unknown"
        ));
        let native_art = !remastered || (remastered_art.is_none() && !fetched);
        let art = assets.filter(|_| native_art).and_then(|assets| {
            let palette = load_palette(assets, look.palette.as_deref().unwrap_or("DROPSHIP.PAL"))?;
            let background = look
                .background_pcx
                .as_deref()
                .and_then(|pcx| {
                    let mut piece = pcx_piece(assets, &pcx.replace("%d", &n.to_string()), false)?;
                    piece.label = "background".into();
                    Some(piece)
                })
                .or_else(|| {
                    let file = look.background.as_deref()?.replace("%d", &n.to_string());
                    if file.rsplit_once('.').is_some_and(|(_, ext)| {
                        ext.eq_ignore_ascii_case("png") || ext.eq_ignore_ascii_case("webp")
                    }) {
                        picture_piece(assets, &file, "background")
                    } else {
                        shp_file_piece(assets, &file, "background", &palette, 0)
                    }
                })
                .or_else(|| {
                    shp_file_piece(
                        assets,
                        &format!("DROP000{n}.SHP"),
                        "background",
                        &palette,
                        0,
                    )
                })
                .unwrap_or_else(|| solid_piece("background", 640, 400, [24, 28, 32, 255]));
            let mut pieces = vec![background];
            let mut push = |piece: Option<ChromePiece>| {
                piece.map(|piece| {
                    pieces.push(piece);
                    pieces.len() - 1
                })
            };
            let up_file = look.up_arrow.as_deref().unwrap_or("DROPUP.SHP");
            let down_file = look.down_arrow.as_deref().unwrap_or("DROPDOWN.SHP");
            let up = push(shp_file_piece(assets, up_file, "up", &palette, 0));
            let down = push(shp_file_piece(assets, down_file, "down", &palette, 0));
            let mut frames = |file: &str| -> Vec<usize> {
                let Some(shp) = load_shp(assets, file) else {
                    return Vec::new();
                };
                (0..shp.frames.len())
                    .filter_map(|frame| {
                        push(shp_piece(&shp, &format!("{file}#{frame}"), &palette, frame).ok())
                    })
                    .collect()
            };
            let title = frames(look.title.as_deref().unwrap_or("LOADOUT.SHP"));
            let pilot = frames(look.pilot_light.as_deref().unwrap_or("PILOTLIT.SHP"));
            let green: Vec<_> = match &look.row_lights {
                Some(files) => files.iter().map(|file| frames(file)).collect(),
                None => (1..=4)
                    .map(|row| frames(&format!("DGREEN{row}.SHP")))
                    .collect(),
            };
            let (texture, entries) = pack_chrome_atlas(
                &renderer.gpu,
                &renderer.batch_renderer,
                "Dropship screen",
                &pieces,
            )?;
            let at = |indices: &[usize]| -> Vec<ChromeAtlasEntry> {
                indices
                    .iter()
                    .filter_map(|&i| entries.get(i).copied())
                    .collect()
            };
            Some(Art {
                background: *entries.first()?,
                up: up.and_then(|i| entries.get(i).copied()),
                down: down.and_then(|i| entries.get(i).copied()),
                title: at(&title),
                pilot: at(&pilot),
                green: green.iter().map(|row| at(row)).collect(),
                texture,
            })
        });
        let mut screen = Self {
            house,
            candidates: sim.dropship_candidates(&runtime.resources.rules, house),
            draft: sim.dropship_picks(house),
            top: 0,
            hovered_cameo: None,
            hovered_slot: None,
            selected: None,
            cursor: [0, 0],
            pressed: None,
            drag: None,
            sound: None,
            layout: {
                let mut layout = DropshipScreenLayout::default();
                layout.scroll_up = look.up_arrow_location.unwrap_or(layout.scroll_up);
                layout.scroll_down = look.down_arrow_location.unwrap_or(layout.scroll_down);
                layout.title = look.title_location.unwrap_or(layout.title);
                if let Some([x, y]) = look.continue_location {
                    layout.continue_button[0] = x;
                    layout.continue_button[1] = y;
                }
                layout.pilot = look.pilot_light_location.unwrap_or(layout.pilot);
                layout.list_locations = look.list_cameo_locations.to_vec();
                layout.green_locations = look.row_light_locations;
                layout.slot_locations = look.slot_locations;
                layout
            },
            look,
            named_sound: None,
            art,
            opened_at_ms: crate::app::match_runtime::frame_pacer::wall_clock_ms(),
            green: None,
            committed: false,
            column: None,
            remastered,
            theme,
            remastered_art,
            hangar_scale: 1,
            opened_layout: DropshipScreenLayout::default(),
            edit: None,
            save_requested: false,
            edit_status: None,
            edit_status_until_ms: 0,
            sent: Vec::new(),
            awaiting: 0,
            sent_until: 0,
            edit_button_width: ["VERA:LayoutEditSave", "VERA:LayoutEditReset"]
                .map(|key| renderer.bit_font.text_width(&crate::i18n::tr(key)) as i32 + 10)
                .into_iter()
                .fold(EDIT_BUTTON_WIDTH, i32::max),
        };
        screen.sent = record_picks(&screen.draft, &screen.candidates);
        screen.opened_layout = screen.layout.clone();
        // `DropshipType=Sidebar`, when the side's sidebar art is loaded.
        // Modern draws its own layout and never takes the sidebar column.
        if !remastered
            && runtime.resources.rules.general.dropship_sidebar
            && let Some((atlas, spec)) = sidebar
            && let Some(art) = SidebarPageArt::of(atlas)
        {
            screen.column = Some(SidebarColumn::new(art, *spec));
        }
        screen
    }

    fn size(&self) -> [i32; 2] {
        self.art
            .as_ref()
            .map_or(self.layout.background_fallback, |art| {
                let (w, h) = art.background.native_size();
                [w, h]
            })
    }

    /// The scale `DropshipType=Legacy` uses: the largest uniform factor
    /// that fits the native hangar into the window, so the 640x400 screen
    /// fills the limiting side and stays centred. `Sidebar` keeps its own
    /// whole-pixel hangar factor beside the sidebar column.
    fn legacy_fit(&self, size: [i32; 2]) -> f32 {
        let bg = self.size();
        (size[0] as f32 / bg[0].max(1) as f32)
            .min(size[1] as f32 / bg[1].max(1) as f32)
            .max(0.25)
    }

    fn origin(&self, size: [i32; 2]) -> [i32; 2] {
        let bg = self.size();
        let available_width = size[0] - self.column.as_ref().map_or(0, |column| column.width);
        if self.column.is_some() {
            let width = cut_hangar_width(&self.layout, bg);
            return [
                (available_width - width * self.hangar_scale) / 2,
                (size[1] - bg[1] * self.hangar_scale) / 2,
            ];
        }
        let fit = self.legacy_fit(size);
        [
            ((size[0] as f32 - bg[0] as f32 * fit) / 2.0).round() as i32,
            ((size[1] as f32 - bg[1] as f32 * fit) / 2.0).round() as i32,
        ]
    }

    /// Maps a screen point back into the native hangar pixels of a fitted
    /// `DropshipType=Legacy` canvas.
    fn legacy_native(&self, point: [i32; 2], origin: [i32; 2], size: [i32; 2]) -> [i32; 2] {
        let fit = self.legacy_fit(size);
        [
            ((point[0] - origin[0]) as f32 / fit).floor() as i32,
            ((point[1] - origin[1]) as f32 / fit).floor() as i32,
        ]
    }

    /// Screen-pixel scale for layout-edit rectangles and drag deltas.
    fn edit_scale(&self, size: [i32; 2]) -> f32 {
        if self.column.is_some() {
            self.hangar_scale as f32
        } else {
            self.legacy_fit(size)
        }
    }

    /// Keep the sidebar's render and hit coordinates aligned on resize.
    fn layout_for(&mut self, size: [i32; 2]) {
        if self.remastered {
            return;
        }
        let Some(column) = &self.column else { return };
        if column.screen_size == Some(size) {
            return;
        }
        let art = column.art;
        let spec = column.spec;
        let bg = self.size();
        let width = cut_hangar_width(&self.layout, bg).max(1);
        let available_width = size[0] - column.width;
        let fit = (available_width / width).min(size[1] / bg[1].max(1));
        self.hangar_scale = fit.max(1).min(self.look.hangar_scale.unwrap_or(i32::MAX));
        self.column = Some(sidebar_column(art, &spec, size, &mut self.layout));
    }

    fn visible_count(&self) -> usize {
        self.layout.list_locations.len()
    }

    fn candidate(&self, cameo: usize) -> Option<&LoadoutType> {
        self.candidates.get(self.top + cameo)
    }

    /// The hit region under `point`: Modern uses its own fitted layout,
    /// Legacy/Sidebar use the native hangar rectangles.
    fn hit_at(&self, point: [i32; 2], size: [i32; 2]) -> Option<Hit> {
        let dropships = usize::from(self.draft.dropships());
        if self.remastered {
            RemasteredLayout::new(size, dropships).hit(point, dropships)
        } else if self.column.is_some() {
            self.layout
                .hit(point, self.origin(size), self.hangar_scale, true, dropships)
        } else {
            // Legacy: map the fitted screen point back to native hangar
            // pixels, where the layout's rectangles live.
            let native = self.legacy_native(point, self.origin(size), size);
            self.layout.hit(native, [0, 0], 1, false, dropships)
        }
    }

    /// The sell zone: the whole sidebar column, Remastered's catalog tray, or
    /// the classic list and arrows.
    fn over_list(&self, point: [i32; 2], origin: [i32; 2], size: [i32; 2]) -> bool {
        if self.remastered {
            return RemasteredLayout::new(size, usize::from(self.draft.dropships()))
                .over_list(point);
        }
        if let Some(column) = &self.column
            && let Some(size) = column.screen_size
        {
            let x = size[0] - column.width;
            return point[0] >= x && point[0] < size[0] && point[1] >= 0 && point[1] < size[1];
        }
        let l = &self.layout;
        let p = self.legacy_native(point, origin, size);
        let first = l.cameo_rect(0);
        let last = l.cameo_rect(self.visible_count() - 1);
        let bottom = (last[1] + last[3]).max(l.scroll_up[1] + l.scroll_size[1]);
        p[0] >= first[0] - 10
            && p[0] <= self.size()[0]
            && p[1] >= first[1] - 10
            && p[1] <= bottom + 10
    }

    fn scroll(&mut self, rows: i32) {
        if rows < 0 {
            self.top = self.top.saturating_sub(2);
        } else if rows > 0 && self.top + self.visible_count() < self.candidates.len() {
            self.top += 2;
        }
    }

    fn edit_parts(&self) -> Vec<EditPart> {
        let mut parts = (0..usize::from(self.draft.dropships()) * SLOTS_PER_DROPSHIP)
            .map(EditPart::Slot)
            .collect::<Vec<_>>();
        if self.column.is_none() {
            parts.extend((0..8).map(EditPart::List));
            parts.extend([EditPart::Up, EditPart::Down]);
        }
        parts.extend([EditPart::Title, EditPart::Pilot]);
        parts.extend((0..4).map(EditPart::RowLight));
        parts.push(EditPart::Continue);
        parts
    }

    fn part_position(&self, layout: &DropshipScreenLayout, part: EditPart) -> Option<[i32; 2]> {
        Some(match part {
            EditPart::Slot(k) => {
                let [x, y, ..] = layout.slot_rect(usize::from(self.draft.dropships()), k)?;
                [x, y]
            }
            EditPart::List(i) => {
                let [x, y, ..] = layout.cameo_rect(i);
                [x, y]
            }
            EditPart::Title => layout.title,
            EditPart::Pilot => layout.pilot,
            EditPart::RowLight(i) => layout.green_locations[i].unwrap_or([
                layout.green[0],
                layout.green[1] + i as i32 * layout.green_step,
            ]),
            EditPart::Up => layout.scroll_up,
            EditPart::Down => layout.scroll_down,
            EditPart::Continue => [layout.continue_button[0], layout.continue_button[1]],
        })
    }

    fn set_part_position(&mut self, part: EditPart, at: [i32; 2]) {
        match part {
            EditPart::Slot(k) => self.layout.slot_locations[k] = Some(at),
            EditPart::List(i) => self.layout.list_locations[i] = Some(at),
            EditPart::Title => self.layout.title = at,
            EditPart::Pilot => self.layout.pilot = at,
            EditPart::RowLight(i) => self.layout.green_locations[i] = Some(at),
            EditPart::Up => self.layout.scroll_up = at,
            EditPart::Down => self.layout.scroll_down = at,
            EditPart::Continue => self.layout.continue_button[..2].copy_from_slice(&at),
        }
    }

    fn part_rect(&self, part: EditPart, origin: [i32; 2], size: [i32; 2]) -> Option<[i32; 4]> {
        let [x, y] = self.part_position(&self.layout, part)?;
        let native = match part {
            EditPart::Slot(_) => self.layout.slot_size,
            EditPart::List(_) => self.layout.cameo_size,
            EditPart::Title => [180, 24],
            EditPart::Pilot | EditPart::RowLight(_) => [64, 48],
            EditPart::Up | EditPart::Down => self.layout.scroll_size,
            EditPart::Continue => [
                self.layout.continue_button[2],
                self.layout.continue_button[3],
            ],
        };
        let scale = self.edit_scale(size);
        Some([
            origin[0].saturating_add((x as f32 * scale).round() as i32),
            origin[1].saturating_add((y as f32 * scale).round() as i32),
            ((native[0] as f32 * scale).round() as i32).max(1),
            ((native[1] as f32 * scale).round() as i32).max(1),
        ])
    }

    fn edit_button_rect(&self, button: EditButton, origin: [i32; 2], size: [i32; 2]) -> [i32; 4] {
        let bg = self.size();
        let scale = self.edit_scale(size);
        let width = if self.column.is_some() {
            cut_hangar_width(&self.layout, bg)
        } else {
            bg[0]
        };
        let right = origin[0] + (width as f32 * scale).round() as i32;
        let bottom = origin[1] + (bg[1] as f32 * scale).round() as i32;
        let button_width = self.edit_button_width;
        let from_right = match button {
            EditButton::Save => 2 * button_width + 16,
            EditButton::Reset => button_width + 12,
        };
        [right - from_right, bottom - 40, button_width, 22]
    }

    fn restore_positions(&mut self, source: &DropshipScreenLayout) {
        self.layout.slot_locations = source.slot_locations;
        self.layout.title = source.title;
        self.layout.pilot = source.pilot;
        self.layout.green_locations = source.green_locations;
        self.layout.continue_button = source.continue_button;
        if self.column.is_none() {
            self.layout.list_locations = source.list_locations.clone();
            self.layout.scroll_up = source.scroll_up;
            self.layout.scroll_down = source.scroll_down;
        }
    }

    /// The shared Edit Layout binding enters or cancels this screen's mode.
    pub(crate) fn toggle_layout_edit(&mut self) {
        if self.remastered {
            if !self.committed {
                self.show_edit_status(crate::i18n::tr("VERA:DropshipLayoutStyles"));
            }
            return;
        }
        // A live unit drag has already lifted a unit from the draft. Let its
        // release settle before switching the pointer to layout editing.
        if self.edit.is_none() && self.drag.as_ref().is_some_and(|drag| drag.active) {
            return;
        }
        if let Some(edit) = self.edit.take() {
            self.restore_positions(&edit.before);
        } else if !self.committed {
            self.pressed = None;
            self.drag = None;
            self.hovered_cameo = None;
            self.hovered_slot = None;
            self.edit = Some(LayoutEdit {
                before: self.layout.clone(),
                grab: None,
                button: None,
            });
        }
        self.edit_status = None;
    }

    pub(crate) fn editing_layout(&self) -> bool {
        self.edit.is_some()
    }

    fn show_edit_status(&mut self, message: String) {
        self.edit_status = Some(message);
        self.edit_status_until_ms =
            crate::app::match_runtime::frame_pacer::wall_clock_ms().saturating_add(5_000);
    }

    fn edit_pointer(
        &mut self,
        point: [i32; 2],
        origin: [i32; 2],
        size: [i32; 2],
        down: Option<bool>,
    ) {
        let buttons = [EditButton::Save, EditButton::Reset];
        let hovered_button = buttons
            .into_iter()
            .find(|&button| contains(self.edit_button_rect(button, origin, size), point));
        let hovered_part = self.edit_parts().into_iter().rev().find(|&part| {
            self.part_rect(part, origin, size)
                .is_some_and(|rect| contains(rect, point))
        });
        match down {
            Some(true) => {
                let grab = hovered_part.and_then(|part| {
                    Some(EditGrab {
                        part,
                        cursor: point,
                        position: self.part_position(&self.layout, part)?,
                    })
                });
                if let Some(edit) = self.edit.as_mut() {
                    edit.button = hovered_button;
                    edit.grab = if hovered_button.is_none() { grab } else { None };
                }
            }
            None => {
                if let Some(grab) = self.edit.as_ref().and_then(|edit| edit.grab) {
                    let scale = self.edit_scale(size) as f64;
                    let at = std::array::from_fn(|axis| {
                        grab.position[axis].saturating_add(
                            ((point[axis].saturating_sub(grab.cursor[axis])) as f64 / scale).round()
                                as i32,
                        )
                    });
                    self.set_part_position(grab.part, at);
                }
            }
            Some(false) => {
                if let Some(edit) = self.edit.as_mut() {
                    let button = edit
                        .button
                        .take()
                        .filter(|button| Some(*button) == hovered_button);
                    edit.grab = None;
                    match button {
                        Some(EditButton::Save) => self.save_requested = true,
                        Some(EditButton::Reset) => {
                            let source = self.opened_layout.clone();
                            self.restore_positions(&source);
                        }
                        None => {}
                    }
                }
            }
        }
    }

    fn layout_ini_text(&self) -> String {
        let mut text = String::from("[General]\n");
        for part in self.edit_parts() {
            let now = self.part_position(&self.layout, part);
            if now != self.part_position(&self.opened_layout, part)
                && let Some([x, y]) = now
            {
                text.push_str(&format!("{}={x},{y}\n", part.key()));
            }
        }
        text
    }

    /// Save only positions that differ from the mod/map defaults. An error
    /// stays on the screen so the modder can retry without losing the drag.
    pub(crate) fn save_layout(&mut self, settings_dir: Option<&std::path::Path>) {
        if !std::mem::take(&mut self.save_requested) {
            return;
        }
        let result = settings_dir
            .ok_or_else(|| std::io::Error::other("no settings folder"))
            .and_then(|dir| {
                let path = dir.join("DropshipLayout.ini");
                crate::util::file_system::create_dir_all(dir)?;
                crate::util::file_system::write(&path, self.layout_ini_text().as_bytes())?;
                Ok(path)
            });
        match result {
            Ok(path) => {
                log::info!("Dropship layout saved to {}", path.display());
                self.show_edit_status(crate::i18n::tr_fill(
                    "VERA:DropshipLayoutSaved",
                    &[("path", &path.display())],
                ));
                self.edit = None;
            }
            Err(error) => {
                log::warn!("Dropship layout could not be saved: {error}");
                self.show_edit_status(crate::i18n::tr_fill(
                    "VERA:DropshipLayoutNotSaved",
                    &[("error", &error)],
                ));
            }
        }
    }

    /// One left-button message (`down`: `None` moves) at `point`. Returns
    /// whether it continues to the match.
    pub(crate) fn pointer(
        &mut self,
        point: [i32; 2],
        size: [i32; 2],
        down: Option<bool>,
        keys: &crate::sim::dropship_loadout::DropshipLoadouts,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        use crate::app::ui_sound::UiSound;
        self.layout_for(size);
        let origin = self.origin(size);
        self.cursor = point;
        if self.edit.is_some() {
            self.edit_pointer(point, origin, size, down);
            return false;
        }
        let hit = self.hit_at(point, size);
        if self.committed {
            // Locked: hovering still shows the tooltip.
            self.hovered_cameo = None;
            self.hovered_slot = match hit {
                Some(Hit::Slot(k)) => Some(k),
                _ => None,
            };
            return false;
        }
        self.hovered_cameo = match hit {
            Some(Hit::Cameo(i)) if self.candidate(i).is_some() => Some(i),
            _ => None,
        };
        self.hovered_slot = match hit {
            Some(Hit::Slot(k)) => Some(k),
            _ => None,
        };
        if let Some(drag) = self.drag.as_mut()
            && !drag.active
            && (point[0] - drag.start[0]).abs() + (point[1] - drag.start[1]).abs() >= DRAG_DISTANCE
        {
            // A unit dragged out of a dropship is refunded until it lands.
            drag.active = match drag.source {
                DragSource::List => true,
                DragSource::Slot(slot) => self
                    .draft
                    .lift(keys, rules, slot)
                    .map(|(ty, origin)| {
                        // A right click may have sold the pressed unit and
                        // moved the next one up.
                        drag.ty = ty;
                        drag.origin = origin;
                    })
                    .is_some(),
            };
            if drag.active {
                self.named_sound = self.look.drag_sound.clone();
            } else {
                // A fixed unit never leaves its slot.
                self.drag = None;
            }
        }
        match down {
            Some(true) => {
                // The last press may have ended where no release was seen.
                self.cancel_drag(keys, rules);
                self.pressed = hit;
                let start = |ty: &LoadoutType, source| Drag {
                    ty: ty.clone(),
                    origin: crate::sim::dropship_loadout::SlotOrigin::Bought,
                    source,
                    start: point,
                    active: false,
                };
                self.drag = match hit {
                    Some(Hit::Cameo(i)) => self
                        .candidate(i)
                        .filter(|ty| self.draft.below_maximum(keys, ty))
                        .map(|ty| start(ty, DragSource::List)),
                    Some(Hit::Slot(k)) => self
                        .draft
                        .slots()
                        .get(k)
                        .cloned()
                        .flatten()
                        .map(|ty| start(&ty, DragSource::Slot(k))),
                    _ => None,
                };
            }
            Some(false) => {
                let pressed = self.pressed.take();
                if let Some(drag) = self.drag.take() {
                    self.release(drag, hit, point, size, origin, keys, rules);
                    return false;
                }
                match pressed.filter(|pressed| Some(*pressed) == hit) {
                    Some(Hit::Up) => {
                        self.scroll(-1);
                        self.sound = Some(UiSound::GuiTab);
                    }
                    Some(Hit::Down) => {
                        self.scroll(1);
                        self.sound = Some(UiSound::GuiTab);
                    }
                    Some(Hit::Continue) => return true,
                    _ => {}
                }
            }
            None => {}
        }
        false
    }

    /// The release that ends a press on a unit (PR 2270 `Run`).
    fn release(
        &mut self,
        drag: Drag,
        hit: Option<Hit>,
        point: [i32; 2],
        size: [i32; 2],
        origin: [i32; 2],
        keys: &crate::sim::dropship_loadout::DropshipLoadouts,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        use crate::app::ui_sound::UiSound;
        if !drag.active {
            // A click: a picture buys into the first free slot; a slot is
            // only selected, never sold.
            if drag.source == DragSource::List && self.draft.add(keys, rules, &drag.ty) {
                self.sound = Some(UiSound::GenericClick);
                if let Some(Hit::Cameo(i)) = hit {
                    self.green = Some((
                        i / 2,
                        crate::app::match_runtime::frame_pacer::wall_clock_ms(),
                    ));
                }
            }
            self.selected = Some(drag.ty);
            return;
        }
        let landed = match (hit, drag.source) {
            (Some(Hit::Slot(slot)), DragSource::List) => {
                self.draft.drop_from_list(keys, rules, slot, &drag.ty)
            }
            (Some(Hit::Slot(slot)), DragSource::Slot(from)) => {
                self.draft
                    .drop_from_slot(keys, rules, from, slot, &drag.ty, drag.origin)
            }
            (_, DragSource::Slot(_)) if self.over_list(point, origin, size) => {
                // Dropped back on the list: sold (refunded when lifted).
                self.sound = Some(UiSound::Sell);
                return;
            }
            _ => false,
        };
        if landed {
            self.named_sound = self.look.drop_sound.clone();
            self.selected = Some(drag.ty);
        } else if let DragSource::Slot(from) = drag.source {
            self.draft.restore(keys, rules, from, &drag.ty, drag.origin);
        }
    }

    /// A right click: a slot sells its unit, a picture the last one of its
    /// kind (PR 2270 `HandleInput`, command 2).
    pub(crate) fn right_click(
        &mut self,
        point: [i32; 2],
        size: [i32; 2],
        keys: &crate::sim::dropship_loadout::DropshipLoadouts,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        if self.committed
            || self.edit.is_some()
            || self.drag.as_ref().is_some_and(|drag| drag.active)
        {
            return;
        }
        self.layout_for(size);
        let hit = self.hit_at(point, size);
        let sold = match hit {
            Some(Hit::Slot(k)) => self.draft.remove(keys, rules, k),
            Some(Hit::Cameo(i)) => match self.candidate(i).cloned() {
                Some(ty) => self.draft.sell_last(keys, rules, &ty),
                None => false,
            },
            _ => false,
        };
        if sold {
            self.sound = Some(crate::app::ui_sound::UiSound::Sell);
        }
    }

    /// The wheel or the arrow keys scroll the list a row (two pictures).
    pub(crate) fn wheel(&mut self, lines: f32, size: [i32; 2]) {
        if self.edit.is_some() {
            return;
        }
        self.layout_for(size);
        if lines > 0.0 {
            self.scroll(-1);
        } else if lines < 0.0 {
            self.scroll(1);
        }
    }

    pub(crate) fn arrow(&mut self, up: bool, size: [i32; 2]) {
        if self.edit.is_some() {
            return;
        }
        self.layout_for(size);
        self.scroll(if up { -1 } else { 1 });
        self.sound = Some(crate::app::ui_sound::UiSound::GuiTab);
    }

    /// The picks to send: a unit the pointer holds is still in its slot.
    fn settled(
        &self,
        keys: &crate::sim::dropship_loadout::DropshipLoadouts,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> LoadoutDraft {
        let mut draft = self.draft.clone();
        if let Some(drag) = self.drag.as_ref().filter(|drag| drag.active)
            && let DragSource::Slot(from) = drag.source
        {
            draft.restore(keys, rules, from, &drag.ty, drag.origin);
        }
        draft
    }

    /// The press ends without a release: a unit in the hand goes back to
    /// its slot.
    fn cancel_drag(
        &mut self,
        keys: &crate::sim::dropship_loadout::DropshipLoadouts,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        self.draft = self.settled(keys, rules);
        self.pressed = None;
        self.drag = None;
        if let Some(edit) = self.edit.as_mut() {
            edit.grab = None;
            edit.button = None;
        }
    }

    /// Players who share a House share its loadout: `draft`, the House's
    /// picks as the match has them at frame `tick`, shows here when a
    /// teammate changed them, once the match has `heard` all this player
    /// sent. A press, and a unit in the hand that the change left alone, go
    /// on.
    fn follow_teammates(
        &mut self,
        draft: &LoadoutDraft,
        heard: u32,
        tick: u64,
        keys: &crate::sim::dropship_loadout::DropshipLoadouts,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        if heard < self.awaiting && tick <= self.sent_until {
            return;
        }
        self.awaiting = heard;
        let picks = record_picks(draft, &self.candidates);
        if picks == self.sent {
            return;
        }
        self.sent = picks;
        self.draft = draft.clone();
        let Some(Drag {
            ty,
            origin,
            source: DragSource::Slot(slot),
            active,
            ..
        }) = self.drag.as_ref()
        else {
            return;
        };
        let there = self.draft.slots().get(*slot).and_then(Option::as_ref) == Some(ty);
        let stays = match active {
            true => {
                there
                    && self.draft.origin(*slot) == *origin
                    && self.draft.lift(keys, rules, *slot).is_some()
            }
            false => there,
        };
        if !stays {
            self.drag = None;
            self.pressed = None;
        }
    }

    /// Shows the picks as the match has them; the pointer lets go of a unit.
    fn show(&mut self, draft: LoadoutDraft) {
        self.sent = record_picks(&draft, &self.candidates);
        self.draft = draft;
        self.pressed = None;
        self.drag = None;
    }
}

/// Runs `f` on the open screen with the loadout keys and rules, then plays
/// the sound its input asked for. `None` when no screen is open.
pub(crate) fn with_screen<R>(
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    f: impl FnOnce(
        &mut DropshipScreen,
        &crate::sim::dropship_loadout::DropshipLoadouts,
        &crate::rules::ruleset::RuleSet,
    ) -> R,
) -> Option<R> {
    let runtime = match_state.sim_runtime.runtime()?;
    let screen = match_state.dropship_screen.as_mut()?;
    let rules = &runtime.resources.rules;
    let out = f(
        screen,
        runtime.simulation.session().dropship_loadouts(),
        rules,
    );
    use crate::app::ui_sound::UiSound;
    // A country's `DropshipBuySound`, `DropshipSellSound` and
    // `DropshipArrowSound` replace the defaults (GenericClick, SellSound,
    // GUITabSound); drag and drop sounds play only when named.
    let named = screen.sound.and_then(|sound| match sound {
        UiSound::GenericClick => screen.look.buy_sound.clone(),
        UiSound::Sell => screen.look.sell_sound.clone(),
        UiSound::GuiTab => screen.look.arrow_sound.clone(),
        _ => None,
    });
    let sound = screen.sound.take().filter(|_| named.is_none());
    if let Some(sound) = sound {
        crate::app::ui_sound::play_ui_sounds(
            Some(rules),
            process_assets.audio_catalog(),
            &mut audio.sfx_player,
            sound.into(),
        );
    }
    for name in named.into_iter().chain(screen.named_sound.take()) {
        if let (Some(sfx), Some(catalog)) =
            (audio.sfx_player.as_mut(), process_assets.audio_catalog())
        {
            sfx.play_sound(&name, catalog.sounds());
        }
    }
    Some(out)
}

/// Space, Enter and Continue accept the picks (`Dropship_Screen` 0x004B6C30),
/// though not under the layout editor. The screen stays, locked, until the
/// loadout phase closes ([`service`]).
pub(crate) fn commit(match_state: &mut crate::app::match_runtime::state::MatchState) {
    let editing = match_state
        .dropship_screen
        .as_ref()
        .is_some_and(DropshipScreen::editing_layout);
    if !editing {
        commit_picks_so_far(match_state);
    }
}

/// The pointer left the open screen without a release: the window lost the
/// focus, or a page above took the click.
pub(crate) fn release_pointer(
    screen: Option<&mut DropshipScreen>,
    runtime: Option<&crate::sim::runtime::SimRuntime>,
) {
    if let (Some(screen), Some(runtime)) = (screen, runtime) {
        screen.cancel_drag(
            runtime.simulation.session().dropship_loadouts(),
            &runtime.resources.rules,
        );
    }
}

/// Whether the game still replays a match this player rejoined: their input
/// has no place in it yet, and the picks they made before are on their way.
fn rejoining(match_state: &crate::app::match_runtime::state::MatchState) -> bool {
    match_state
        .live_network
        .as_ref()
        .is_some_and(|live| live.restoring_match())
}

/// Sends the picks so far as the player's loadout and locks the screen: on
/// [`commit`], and when the screen closes before it, so the phase never waits
/// on a screen that is gone.
pub(crate) fn commit_picks_so_far(match_state: &mut crate::app::match_runtime::state::MatchState) {
    let (Some(screen), Some(runtime)) = (
        match_state.dropship_screen.as_ref(),
        match_state.sim_runtime.runtime(),
    ) else {
        return;
    };
    if screen.committed || rejoining(match_state) {
        return;
    }
    let sim = &runtime.simulation;
    let draft = screen.settled(sim.session().dropship_loadouts(), &runtime.resources.rules);
    let picks = record_picks(&draft, &screen.candidates);
    let owner = sim.interner().resolve(screen.house).to_owned();
    let base = screen.sent.clone();
    let issued = match_state.try_schedule_command(&owner, Command::DropshipLoadout { picks, base });
    if issued.is_some()
        && let Some(screen) = match_state.dropship_screen.as_mut()
    {
        screen.show(draft);
        screen.committed = true;
    }
}

/// `draft` as a positional loadout record: 255 empty, 254 fixed, 200 + n the
/// initial unit n, else the candidate's index (below 200). Trailing empty
/// slots are left off.
fn record_picks(draft: &LoadoutDraft, candidates: &[LoadoutType]) -> Vec<u8> {
    use crate::sim::dropship_loadout::SlotPick;
    let mut picks: Vec<u8> = draft
        .slot_picks()
        .iter()
        .map(|pick| match pick {
            SlotPick::Empty => EMPTY_SLOT,
            SlotPick::Fixed => 254,
            SlotPick::Initial(n) => 200u8.saturating_add(*n).min(253),
            SlotPick::Bought(ty) => candidates
                .iter()
                .position(|c| c == ty)
                .and_then(|index| u8::try_from(index).ok())
                .filter(|&index| index < 200)
                .unwrap_or(EMPTY_SLOT),
        })
        .collect();
    while picks.last() == Some(&EMPTY_SLOT) {
        picks.pop();
    }
    picks
}

/// Runs with every pass of the match, drawn or not. A player still choosing
/// sends each changed draft, so observers, live watchers and the replay (a
/// skirmish's too) see every pick as it is made, and the countdown's end
/// accepts the last one. Once the match has accepted a loadout, the screen
/// shows it, locked; while the game rejoins a match, the screen follows the
/// picks made before. Returns whether the battle has begun, which closes it.
pub(crate) fn service(match_state: &mut crate::app::match_runtime::state::MatchState) -> bool {
    let rejoining = rejoining(match_state);
    await_records_after_an_outage(match_state);
    if wait(match_state) == Some(Wait::Over) {
        match_state.dropship_screen = None;
        return true;
    }
    let (Some(screen), Some(runtime)) = (
        match_state.dropship_screen.as_mut(),
        match_state.sim_runtime.runtime(),
    ) else {
        return false;
    };
    let sim = &runtime.simulation;
    let loadouts = sim.session().dropship_loadouts();
    let accepted = loadouts.has_committed(screen.house);
    if accepted || rejoining {
        screen.show(sim.dropship_picks(screen.house));
        screen.committed = accepted;
        return false;
    }
    if screen.committed {
        return false;
    }
    let rules = &runtime.resources.rules;
    let draft = screen.settled(loadouts, rules);
    let picks = record_picks(&draft, &screen.candidates);
    let heard = sim
        .session()
        .local_shared_house_source()
        .map_or(0, |sender| loadouts.records_heard(sender));
    if picks == screen.sent {
        if sim.session().shares_houses()
            && let Some(draft) = loadouts.sent_draft(screen.house)
        {
            screen.follow_teammates(draft, heard, sim.session().tick(), loadouts, rules);
        }
        return false;
    }
    let owner = sim.interner().resolve(screen.house).to_owned();
    let command = Command::DropshipDraft {
        picks: picks.clone(),
        base: screen.sent.clone(),
    };
    if let Some(tick) = match_state.try_schedule_command(&owner, command) {
        let until = crate::app::input::commands::command_executed_by(
            &match_state.sim_runtime,
            match_state.live_network.as_ref(),
            tick,
        );
        if let Some(screen) = match_state.dropship_screen.as_mut() {
            screen.sent = picks;
            screen.awaiting = screen.awaiting.max(heard) + 1;
            screen.sent_until = until;
        }
    }
    false
}

/// While the connection is down or the game catches up, the records this
/// player sent still wait to join the match, past the frame they were due by.
fn await_records_after_an_outage(match_state: &mut crate::app::match_runtime::state::MatchState) {
    let (Some(live), Some(runtime)) = (
        match_state.live_network.as_ref(),
        match_state.sim_runtime.runtime(),
    ) else {
        return;
    };
    let session = runtime.simulation.session();
    let now = crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32;
    if live.recovery_status(now, session.binary_frame()).is_none() {
        return;
    }
    let until = crate::app::input::commands::command_executed_by(
        &match_state.sim_runtime,
        Some(live),
        session.tick(),
    );
    if let Some(screen) = match_state.dropship_screen.as_mut() {
        screen.sent_until = screen.sent_until.max(until);
    }
}

/// Where the players' shared wait stands, in the loadout phase's own time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Wait {
    /// Choosing: seconds left, or none for a player alone with
    /// `DropshipWait=All`.
    Choosing(Option<u32>),
    /// Waiting for this many other players.
    Others {
        pending: usize,
        seconds: Option<u32>,
    },
    /// Everyone is ready: the start countdown's seconds.
    Starting(u32),
    /// The battle has begun.
    Over,
}

/// The wait the open screen shows.
fn wait(match_state: &crate::app::match_runtime::state::MatchState) -> Option<Wait> {
    let screen = match_state.dropship_screen.as_ref()?;
    let runtime = match_state.sim_runtime.runtime()?;
    Some(phase_wait(
        &runtime.simulation,
        &runtime.resources.rules.general,
        screen.committed.then_some(screen.house),
    ))
}

/// The wait as the loadout phase tells it, online, offline and in a replay,
/// to a player who has continued (`ready`) or to anyone else.
pub(crate) fn phase_wait(
    sim: &crate::sim::world::Simulation,
    general: &crate::rules::ruleset::GeneralRules,
    ready: Option<InternedId>,
) -> Wait {
    let loadouts = sim.session().dropship_loadouts();
    let left = match sim.dropship_countdown(general) {
        Some(LoadoutCountdown::Starting(left)) => return Wait::Starting(left.div_ceil(1000)),
        Some(LoadoutCountdown::Choosing(left)) => left,
        // The match's first frame opens the phase.
        None if sim.dropship_phase_pending_or_active() => None,
        None => return Wait::Over,
    };
    let seconds = left.map(|left| left.div_ceil(1000));
    let Some(ready) = ready else {
        return Wait::Choosing(seconds);
    };
    let pending = sim
        .dropship_players()
        .into_iter()
        .filter(|&house| house != ready && !loadouts.has_committed(house))
        .map(|house| sim.house_player_count(house))
        .sum();
    Wait::Others { pending, seconds }
}

/// The screen's status line, and whether the start countdown runs: what the
/// connection is going through, else the wait, after the name of the
/// teammate who confirmed the loadout for this player too.
fn status_line(
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Option<(String, bool)> {
    let connection = match_state
        .messages
        .list()
        .notice(crate::ui::messages::NoticeSlot::Network);
    if let Some(notice) = connection {
        return Some((notice.to_owned(), false));
    }
    let wait = wait(match_state)?;
    let text = wait_text(&wait)?;
    let text = match teammate_who_continued(match_state) {
        Some(name) => {
            let continued =
                crate::i18n::tr_fill("VERA:DropshipTeammateContinued", &[("name", &name)]);
            format!("{continued} {text}")
        }
        None => text,
    };
    Some((text, matches!(wait, Wait::Starting(_))))
}

/// The teammate on this player's House who confirmed its loadout.
fn teammate_who_continued(
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Option<String> {
    let screen = match_state.dropship_screen.as_ref()?;
    let sim = &match_state.sim_runtime.runtime()?.simulation;
    let own = sim.session().local_shared_house_source()?;
    let session = &match_state.session;
    let index = session
        .network_owner_sources(sim.interner().resolve(screen.house))
        .into_iter()
        .find(|&index| {
            session.network_source_sender(index).is_some_and(|sender| {
                sender != own
                    && sim
                        .session()
                        .dropship_loadouts()
                        .continued_senders()
                        .any(|other| other == sender)
            })
        })?;
    Some(crate::app::match_runtime::network_match::participant_name(
        session, index,
    ))
}

/// The status line for `wait`.
fn wait_text(wait: &Wait) -> Option<String> {
    use crate::i18n::tr_fill;
    Some(match wait {
        Wait::Choosing(Some(seconds)) => {
            tr_fill("VERA:DropshipChooseUnits", &[("seconds", seconds)])
        }
        Wait::Others { pending, seconds } if *pending > 0 => {
            let text = tr_fill("VERA:DropshipOthersChoosing", &[("players", pending)]);
            match seconds {
                Some(seconds) => format!("{text} ({seconds})"),
                None => text,
            }
        }
        Wait::Starting(seconds) => tr_fill("VERA:DropshipStarting", &[("seconds", seconds)]),
        _ => return None,
    })
}

/// An empty slot in the positional loadout record.
const EMPTY_SLOT: u8 = u8::MAX;

/// The layout editor's buttons are at least this wide.
const EDIT_BUTTON_WIDTH: i32 = 50;

/// PR 2270's highlight colours (`ColorStruct`, 0-255).
const GREEN: [f32; 3] = [0.0, 1.0, 0.0];
const BLUE: [f32; 3] = [0.0, 0.0, 1.0];
const RED: [f32; 3] = [1.0, 0.0, 0.0];
const YELLOW: [f32; 3] = [1.0, 239.0 / 255.0, 99.0 / 255.0];
const VIOLET: [f32; 3] = [170.0 / 255.0, 0.0, 1.0];

/// The frame behind a unit picture in the list (PR 2270 `Render`): green
/// when a click buys it, blue when it can only replace a unit, red when
/// neither; yellow for the last unit picked while not hovered.
fn cameo_highlight(
    draft: &LoadoutDraft,
    keys: &crate::sim::dropship_loadout::DropshipLoadouts,
    rules: &crate::rules::ruleset::RuleSet,
    ty: &LoadoutType,
    hovered: bool,
    selected: bool,
) -> Option<[f32; 3]> {
    if hovered {
        let below = draft.below_maximum(keys, ty);
        if draft.can_add(keys, rules, ty) {
            return Some(GREEN);
        }
        let replaces = below
            && draft.picks().any(|target| {
                target != ty && draft.price(ty, rules) - draft.price(target, rules) <= draft.money()
            });
        return Some(if replaces { BLUE } else { RED });
    }
    selected.then_some(YELLOW)
}

/// The frame behind dropship slot `k`, and whether it is solid (a taken
/// slot) or faint (an empty one), as PR 2270's `Render` picks it: while
/// dragging, blue where the unit can land, red where it replaces one;
/// otherwise red on a hovered unit (a right click sells it), and, while a
/// list picture is hovered, red on that unit's slots at its maximum and
/// blue on units it could replace when it cannot be bought outright.
fn slot_highlight(
    draft: &LoadoutDraft,
    keys: &crate::sim::dropship_loadout::DropshipLoadouts,
    rules: &crate::rules::ruleset::RuleSet,
    k: usize,
    hovered: bool,
    drag: Option<&Drag>,
    list_hover: Option<&LoadoutType>,
) -> Option<[f32; 3]> {
    let target = draft.slots().get(k)?.as_ref();
    if hovered {
        let Some(drag) = drag.filter(|drag| drag.active) else {
            // A fixed unit is never sold, so no frame invites it.
            return target
                .filter(|_| draft.origin(k) != crate::sim::dropship_loadout::SlotOrigin::Fixed)
                .map(|_| RED);
        };
        // Violet: this dropship's carrier cannot take the unit (PR 2270).
        if !draft.can_hold(k, &drag.ty, rules) {
            return Some(VIOLET);
        }
        let Some(target) = target else {
            return (draft.money() >= draft.price(&drag.ty, rules)).then_some(BLUE);
        };
        return match drag.source {
            DragSource::Slot(_) => (target != &drag.ty).then_some(BLUE),
            DragSource::List => {
                let ship = k / SLOTS_PER_DROPSHIP;
                let free = draft
                    .slots()
                    .iter()
                    .skip(ship * SLOTS_PER_DROPSHIP)
                    .take(SLOTS_PER_DROPSHIP)
                    .any(Option::is_none);
                if free && draft.price(&drag.ty, rules) <= draft.money() {
                    Some(BLUE)
                } else if target != &drag.ty
                    && draft.price(&drag.ty, rules) - draft.price(target, rules) <= draft.money()
                {
                    Some(RED)
                } else {
                    None
                }
            }
        };
    }
    // A hovered picture marks the dropships too small for it in violet.
    if let (Some(ty), None) = (list_hover, drag.filter(|d| d.active))
        && !draft.can_hold(k, ty, rules)
    {
        return Some(VIOLET);
    }
    let (Some(target), Some(ty), None) = (target, list_hover, drag.filter(|d| d.active)) else {
        return None;
    };
    let below = draft.below_maximum(keys, ty);
    if target == ty {
        return (!below).then_some(RED);
    }
    (!draft.can_add(keys, rules, ty)
        && below
        && draft.price(ty, rules) - draft.price(target, rules) <= draft.money())
    .then_some(BLUE)
}

fn filled(out: &mut Vec<SpriteInstance>, r: [i32; 4], tint: [f32; 3], alpha: f32) {
    if r[2] > 0 && r[3] > 0 {
        out.push(quad(
            [r[0] as f32, r[1] as f32],
            [r[2] as f32, r[3] as f32],
            ([0.0; 2], [1.0; 2]),
            tint,
            alpha,
            0.0,
        ));
    }
}

fn outline(out: &mut Vec<SpriteInstance>, r: [i32; 4], tint: [f32; 3]) {
    filled(out, [r[0], r[1], r[2], 1], tint, 1.0);
    filled(
        out,
        [r[0], r[1].saturating_add(r[3].saturating_sub(1)), r[2], 1],
        tint,
        1.0,
    );
    filled(out, [r[0], r[1], 1, r[3]], tint, 1.0);
    filled(
        out,
        [r[0].saturating_add(r[2].saturating_sub(1)), r[1], 1, r[3]],
        tint,
        1.0,
    );
}

fn shifted(r: [i32; 4], origin: [i32; 2]) -> [i32; 4] {
    [r[0] + origin[0], r[1] + origin[1], r[2], r[3]]
}

/// Grow already positioned hangar quads around its screen origin. Atlas UVs
/// remain unchanged, so each source pixel grows to a whole square. Modern
/// style has its own fitted layout; Legacy and Sidebar share this, Legacy
/// with the fractional window fit and Sidebar with whole-pixel steps.
fn scale_hangar(instances: &mut [SpriteInstance], origin: [i32; 2], factor: f32) {
    if (factor - 1.0).abs() <= f32::EPSILON {
        return;
    }
    for instance in instances {
        for axis in 0..2 {
            instance.position[axis] =
                origin[axis] as f32 + (instance.position[axis] - origin[axis] as f32) * factor;
            instance.size[axis] *= factor;
        }
    }
}

/// Draws the screen as Phobos PR 2270's `Render` does, over the native TS
/// art: the list with its frames, the dropship slots, the title, pilot and
/// row lights, the credits and the hint, a dragged unit at the pointer and
/// the hovered unit's tooltip. Wide Unicode text goes through the normal
/// BitFont path (Ares's 0x4B99A2 charset fix).
pub(crate) fn render(
    state: &mut crate::app::AppState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
    let cursor_frame = page_cursor_frame(state);
    let renderer = &state.renderer;
    let size = [
        renderer.render_width(state.frontend.chrome.screen()) as i32,
        renderer.render_height(state.frontend.chrome.screen()) as i32,
    ];
    if state
        .match_state
        .dropship_screen
        .as_ref()
        .is_some_and(|screen| screen.remastered)
    {
        render_remastered(state, encoder, destination, size, cursor_frame);
        return;
    }
    if let Some(screen) = state.match_state.dropship_screen.as_mut() {
        screen.layout_for(size);
    }
    let Some(screen) = state.match_state.dropship_screen.as_ref() else {
        return;
    };
    let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    let origin = screen.origin(size);
    // `DropshipType=Legacy` fits the original 640x400 hangar into the
    // window; `Sidebar` keeps its whole-pixel hangar scale beside the
    // sidebar column.
    let fit = screen.legacy_fit(size);
    let scale = if screen.column.is_some() {
        screen.hangar_scale as f32
    } else {
        fit
    };
    let bg = screen.size();
    let layout = &screen.layout;
    let runtime = state.match_state.sim_runtime.runtime();
    let rules = runtime.map(|r| &r.resources.rules);
    let keys = runtime.map(|r| r.simulation.session().dropship_loadouts());
    let n = usize::from(screen.draft.dropships());
    let drag = screen.drag.as_ref().filter(|drag| drag.active);
    let mut backdrop = Vec::new();
    let mut art = Vec::new();
    let mut frames = Vec::new();
    let mut cameos = Vec::new();
    let mut overlay = Vec::new();
    let mut drag_cameo = Vec::new();
    let mut tip_box = Vec::new();
    let mut texts = Vec::new();
    let mut tip_texts = Vec::new();
    let mut edit_fills = Vec::new();
    let mut edit_texts = Vec::new();
    let background = shifted([0, 0, bg[0], bg[1]], origin);
    // `DropshipType=Sidebar`: one strip beside the cropped hangar.
    let column = screen.column.as_ref();
    let sidebar_art = column.and_then(|_| {
        crate::app::presentation::sidebar_render::current_sidebar_chrome(
            state.match_state.presentation_view(),
            rules,
        )
    });
    let mut chrome = Vec::new();
    if let (Some(column), Some(atlas)) = (column, sidebar_art) {
        use crate::ui::sidebar::SidebarPart;
        let can_scroll = [
            screen.top > 0,
            screen.top + screen.visible_count() < screen.candidates.len(),
        ];
        let column_x = size[0] - column.width;
        for &(part, key, [x, y]) in &column.pieces {
            // The scroll buttons' frames: idle 0, pressed 1, disabled 2.
            let frame = match part {
                SidebarPart::ScrollUp | SidebarPart::ScrollDown => {
                    let (hit, can) = if part == SidebarPart::ScrollUp {
                        (Hit::Up, can_scroll[0])
                    } else {
                        (Hit::Down, can_scroll[1])
                    };
                    if !can {
                        2
                    } else if screen.pressed == Some(hit) {
                        1
                    } else {
                        0
                    }
                }
                _ => 0,
            };
            if let Some(entry) = atlas
                .art(part, key, frame)
                .or_else(|| atlas.art(part, key, 0))
            {
                chrome.push(sidebar_piece(entry, [column_x + x, y]));
            }
        }
    }
    if let Some(a) = &screen.art {
        if column.is_some() {
            // Cut away the hangar's own list frame by narrowing the atlas UV.
            let width = cut_hangar_width(layout, bg);
            let mut entry = a.background;
            let fraction = width as f32 / bg[0].max(1) as f32;
            entry.pixel_size[0] = width as f32;
            entry.uv_size[0] *= fraction;
            push_entry_native(&mut art, entry, origin[0], origin[1], 0.0);
        } else {
            push_entry_native(&mut art, a.background, origin[0], origin[1], 0.0);
            for (entry, at) in [(a.up, layout.scroll_up), (a.down, layout.scroll_down)] {
                if let Some(entry) = entry {
                    push_entry_native(&mut art, entry, origin[0] + at[0], origin[1] + at[1], 0.0);
                }
            }
        }
        // UpdateAnimations: LOADOUT.SHP types the title in, one frame per
        // 11 ticks, then starts again; PILOTLIT.SHP runs one frame per 15
        // ticks with a pause between runs (VERA: a fixed 200 ticks for
        // PR 2270's Random(100,300), which would draw on the game's RNG).
        let ticks = now.saturating_sub(screen.opened_at_ms) / TICK_MS;
        if let Some(entry) = looped(&a.title, ticks, 11, 0) {
            push_entry_native(
                &mut art,
                entry,
                origin[0] + layout.title[0],
                origin[1] + layout.title[1],
                0.0,
            );
        }
        if let Some(entry) = looped(&a.pilot, ticks, 15, 200) {
            push_entry_native(
                &mut art,
                entry,
                origin[0] + layout.pilot[0],
                origin[1] + layout.pilot[1],
                0.0,
            );
        }
        // A purchase lights its list row once, one frame per 5 ticks.
        if column.is_none()
            && let Some((row, since)) = screen.green
            && let Some(row_frames) = a.green.get(row)
        {
            let frame = (now.saturating_sub(since) / TICK_MS / 5) as usize;
            if let Some(&entry) = row_frames.get(frame) {
                push_entry_native(
                    &mut art,
                    entry,
                    origin[0]
                        + layout.green_locations[row.min(3)].map_or(layout.green[0], |p| p[0]),
                    origin[1]
                        + layout.green_locations[row.min(3)]
                            .map_or(layout.green[1] + layout.green_step * row as i32, |p| p[1]),
                    0.0,
                );
            }
        }
    } else {
        let width = if column.is_some() {
            cut_hangar_width(layout, bg)
        } else {
            bg[0]
        };
        filled(
            &mut backdrop,
            [background[0], background[1], width, background[3]],
            [0.12, 0.14, 0.16],
            1.0,
        );
    }
    scale_hangar(&mut art, origin, scale);
    scale_hangar(&mut backdrop, origin, scale);
    let cameo_atlas = state
        .match_state
        .match_presentation
        .atlases()
        .sidebar_cameo_atlas();
    let hovered_list = screen
        .hovered_cameo
        .filter(|_| screen.drag.is_none())
        .and_then(|i| screen.candidate(i));
    for i in 0..screen.visible_count() {
        let cell = if column.is_some() {
            layout.cameo_rect(i)
        } else {
            shifted(layout.cameo_rect(i), origin)
        };
        // An unused cell stays blank: TS's XXICON.SHP is YR's red
        // "MISSING CAMEO" picture, so drawing it would read as an error.
        let Some(ty) = screen.candidate(i) else {
            continue;
        };
        if let (Some(keys), Some(rules)) = (keys, rules)
            && let Some(color) = cameo_highlight(
                &screen.draft,
                keys,
                rules,
                ty,
                hovered_list == Some(ty) && screen.hovered_cameo == Some(i),
                screen.selected.as_ref() == Some(ty),
            )
        {
            filled(
                &mut frames,
                [cell[0] - 2, cell[1], cell[2] + 4, cell[3]],
                color,
                1.0,
            );
        }
        let dim = keys.is_some_and(|keys| !screen.draft.below_maximum(keys, ty));
        picture(
            &mut cameos,
            &mut frames,
            &mut texts,
            renderer,
            cameo_atlas,
            cell,
            ty,
            if dim { 63.0 / 127.0 } else { 1.0 },
        );
    }
    if column.is_none() {
        // Legacy fits the whole native hangar, so its list cells,
        // highlights, pictures and fallback labels scale with the backdrop.
        scale_hangar(&mut frames, origin, fit);
        scale_hangar(&mut cameos, origin, fit);
        scale_hangar(&mut texts, origin, fit);
    }
    let slot_frames_start = frames.len();
    let slot_cameos_start = cameos.len();
    let slot_texts_start = texts.len();
    for k in 0..n * SLOTS_PER_DROPSHIP {
        let Some(rect) = layout.slot_rect(n, k).map(|r| shifted(r, origin)) else {
            continue;
        };
        let ty = screen.draft.slots().get(k).cloned().flatten();
        if let (Some(keys), Some(rules)) = (keys, rules)
            && let Some(color) = slot_highlight(
                &screen.draft,
                keys,
                rules,
                k,
                screen.hovered_slot == Some(k),
                screen.drag.as_ref(),
                hovered_list,
            )
        {
            // FillRectTranslucent: opaque behind a unit, 76/255 on an empty slot.
            let alpha = if ty.is_some() { 1.0 } else { 76.0 / 255.0 };
            filled(
                &mut frames,
                [rect[0] - 2, rect[1], rect[2] + 4, rect[3]],
                color,
                alpha,
            );
        }
        if let Some(ty) = ty {
            // A fixed unit is drawn darkened (PR 2270: bf_400 | Darken).
            let fixed = screen.draft.origin(k) == crate::sim::dropship_loadout::SlotOrigin::Fixed;
            picture(
                &mut cameos,
                &mut frames,
                &mut texts,
                renderer,
                cameo_atlas,
                rect,
                &ty,
                if fixed { 0.5 } else { 1.0 },
            );
        }
    }
    scale_hangar(&mut frames[slot_frames_start..], origin, scale);
    scale_hangar(&mut cameos[slot_cameos_start..], origin, scale);
    scale_hangar(&mut texts[slot_texts_start..], origin, scale);
    // The sidebar plate holds the money; the hangar keeps its original hint.
    let hangar_texts_start;
    if let Some(column) = column {
        let centred = |texts: &mut Vec<SpriteInstance>, words: &str, r: [i32; 4]| {
            let w = renderer.bit_font.text_width(words) as i32;
            let h = renderer.bit_font.cell_height() as i32;
            text(
                texts,
                renderer,
                words,
                r[0] + (r[2] - w) / 2,
                r[1] + (r[3] - h) / 2,
                column.text_color,
            );
        };
        let column_x = size[0] - column.width;
        centred(
            &mut texts,
            &screen.draft.money().to_string(),
            shifted(column.plate, [column_x, 0]),
        );
        // Sidebar money text is native screen pixels; the hangar hint and
        // status below scale with the sidebar hangar.
        hangar_texts_start = texts.len();
    } else {
        // Legacy credits scale with the fitted hangar below the plate.
        hangar_texts_start = texts.len();
        let credits = dropship_text(
            &state.strings,
            "TXT_DROPSHIP_CREDITS",
            "VERA:DropshipCredits",
        )
        .replace("%d", &screen.draft.money().to_string());
        text(
            &mut texts,
            renderer,
            &credits,
            origin[0] + bg[0] - 140,
            origin[1] + bg[1] - 15,
            YELLOW,
        );
    }
    let hint = dropship_text(
        &state.strings,
        "TXT_DROPSHIP_START_MISSION",
        "VERA:DropshipPressSpace",
    );
    let hint_width = renderer.bit_font.text_width(&hint) as i32;
    if !screen.committed {
        let hovered = column.is_some()
            && layout.hit(
                screen.cursor,
                origin,
                screen.hangar_scale,
                true,
                usize::from(screen.draft.dropships()),
            ) == Some(Hit::Continue);
        text(
            &mut texts,
            renderer,
            &hint,
            origin[0]
                .saturating_add(layout.continue_button[0])
                .saturating_add((layout.continue_button[2] - hint_width) / 2),
            origin[1]
                .saturating_add(layout.continue_button[1])
                .saturating_add(2),
            if hovered { YELLOW } else { [1.0; 3] },
        );
    }
    let line = renderer.bit_font.cell_height() as i32 + 2;
    // VERA: the wait, at the bottom left over the hint's line; online, each
    // player's name has a ready mark in the list above it.
    let status_y = origin[1] + bg[1] - 15 - line;
    let status = screen
        .edit_status
        .as_ref()
        .filter(|_| now < screen.edit_status_until_ms)
        .cloned()
        .or_else(|| Some(status_line(&state.match_state)?.0));
    if let Some(mut status) = status {
        let width = (layout.cameo_origin[0] - 16).clamp(0, bg[0]) as u32;
        if renderer.bit_font.text_width(&status) > width {
            status = renderer
                .bit_font
                .truncate_with_ellipsis(&status, width, "...");
        }
        text(
            &mut texts,
            renderer,
            &status,
            origin[0] + 8,
            status_y,
            YELLOW,
        );
    }
    if state.match_state.session_mode().is_network() {
        let players = crate::app::dropship_overlay::players(&state.match_state, &state.strings);
        for (row, player) in players.iter().enumerate() {
            text(
                &mut texts,
                renderer,
                &player.ready_line(),
                origin[0] + 8,
                status_y - line * (players.len() - row) as i32,
                if player.ready { GREEN } else { [1.0; 3] },
            );
        }
    }
    scale_hangar(&mut texts[hangar_texts_start..], origin, scale);
    // A dragged unit follows the pointer, 60x48 centred, darkened, on a
    // blue frame (red over the list: dropping there sells it).
    if let Some(drag) = drag {
        let rect = [screen.cursor[0] - 30, screen.cursor[1] - 24, 60, 48];
        let color = if matches!(drag.source, DragSource::Slot(_))
            && screen.over_list(screen.cursor, origin, size)
        {
            RED
        } else {
            BLUE
        };
        filled(
            &mut overlay,
            [rect[0] - 2, rect[1], rect[2] + 4, rect[3]],
            color,
            1.0,
        );
        picture(
            &mut drag_cameo,
            &mut overlay,
            &mut texts,
            renderer,
            cameo_atlas,
            rect,
            &drag.ty,
            0.5,
        );
    }
    let hovered = hovered_list.cloned().or_else(|| {
        screen
            .hovered_slot
            .and_then(|k| screen.draft.slots().get(k).cloned().flatten())
    });
    if drag.is_none()
        && screen.edit.is_none()
        && let (Some(ty), Some(keys), Some(rules)) = (hovered, keys, rules)
    {
        tooltip(
            &mut tip_box,
            &mut tip_texts,
            renderer,
            &state.strings,
            screen,
            keys,
            rules,
            &ty,
            screen.hovered_slot.is_some(),
            if column.is_some() {
                [0, 0, size[0], size[1]]
            } else {
                [
                    origin[0],
                    origin[1],
                    (bg[0] as f32 * fit).round() as i32,
                    (bg[1] as f32 * fit).round() as i32,
                ]
            },
        );
    }
    if screen.edit.is_some() {
        for part in screen.edit_parts() {
            if let Some(rect) = screen.part_rect(part, origin, size) {
                outline(&mut edit_fills, rect, YELLOW);
                let name = part.name();
                let label_width = renderer.bit_font.text_width(&name) as i32 + 4;
                let label_height = renderer.bit_font.cell_height() as i32 + 2;
                filled(
                    &mut edit_fills,
                    [rect[0], rect[1], label_width, label_height],
                    [0.0; 3],
                    0.85,
                );
                text(
                    &mut edit_texts,
                    renderer,
                    &name,
                    rect[0] + 2,
                    rect[1] + 1,
                    YELLOW,
                );
            }
        }
        for (button, label) in [
            (EditButton::Save, "VERA:LayoutEditSave"),
            (EditButton::Reset, "VERA:LayoutEditReset"),
        ] {
            let label = crate::i18n::tr(label);
            let rect = screen.edit_button_rect(button, origin, size);
            filled(&mut edit_fills, rect, [0.08, 0.12, 0.15], 1.0);
            outline(&mut edit_fills, rect, YELLOW);
            text(
                &mut edit_texts,
                renderer,
                &label,
                rect[0] + 5,
                rect[1] + 4,
                YELLOW,
            );
        }
    }
    let mut draws = Vec::new();
    draws.push(TexturedDraw {
        texture: renderer.status_screen_fill(),
        instances: backdrop,
    });
    if let Some(a) = &screen.art {
        draws.push(TexturedDraw {
            texture: &a.texture,
            instances: art,
        });
    }
    if let Some(atlas) = sidebar_art {
        draws.push(TexturedDraw {
            texture: &atlas.texture,
            instances: chrome,
        });
    }
    draws.push(TexturedDraw {
        texture: renderer.status_screen_fill(),
        instances: frames,
    });
    if let Some(a) = cameo_atlas {
        draws.push(TexturedDraw {
            texture: &a.texture,
            instances: cameos,
        });
    }
    draws.push(TexturedDraw {
        texture: renderer.bit_font.atlas(),
        instances: texts,
    });
    draws.push(TexturedDraw {
        texture: renderer.status_screen_fill(),
        instances: overlay,
    });
    if let Some(a) = cameo_atlas {
        draws.push(TexturedDraw {
            texture: &a.texture,
            instances: drag_cameo,
        });
    }
    draws.push(TexturedDraw {
        texture: renderer.status_screen_fill(),
        instances: tip_box,
    });
    draws.push(TexturedDraw {
        texture: renderer.bit_font.atlas(),
        instances: tip_texts,
    });
    draws.push(TexturedDraw {
        texture: renderer.status_screen_fill(),
        instances: edit_fills,
    });
    draws.push(TexturedDraw {
        texture: renderer.bit_font.atlas(),
        instances: edit_texts,
    });
    // ShowCursor at the Ares 0x4B769B hook: offer the shell image to the
    // window system, or paint mouse.sha in the frame when it cannot take it.
    if let Some(index) = cursor_frame
        && let Some(cursor) = state.match_state.match_presentation.shell_cursor()
        && let Some(sequence) = cursor.get(crate::app::types::CursorId::Default)
    {
        if let (Some(frame), Some(first)) = (sequence.frames.get(index), sequence.frames.first()) {
            let instance = SpriteInstance {
                position: [
                    state.match_state.input.cursor_x() - sequence.hotspot[0],
                    state.match_state.input.cursor_y() - sequence.hotspot[1],
                ],
                size: [frame.width, frame.height],
                uv_origin: [0.0; 2],
                uv_size: [1.0; 2],
                depth: 0.0,
                tint: [1.0; 3],
                alpha: 1.0,
                ..Default::default()
            };
            draws.push(TexturedDraw {
                texture: &first.texture,
                instances: vec![instance],
            });
        }
    }
    let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
    encode_sprite_pass(
        &renderer.gpu,
        &renderer.batch_renderer,
        encoder,
        (&view, renderer.depth_target.view()),
        "Dropship loadout",
        &draws,
    );
}

fn rgb(hex: u32) -> [f32; 3] {
    [
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
    ]
}

fn rgba(hex: u32, alpha: f32) -> [f32; 4] {
    let [r, g, b] = rgb(hex);
    [r, g, b, alpha]
}

/// One Remastered colour theme. Only the presentation changes: the backdrop
/// grade, glass plates, accents, cards, placeholders, buttons and rails.
/// Semantic highlight frames (green, blue, red, yellow, violet) stay fixed.
#[derive(Clone, Copy, PartialEq)]
struct NeoPalette {
    backdrop_tint: [f32; 3],
    wash_top: [f32; 4],
    wash_bottom: [f32; 4],
    deep: [f32; 3],
    shade: [f32; 3],
    panel_edge_top: [f32; 3],
    panel_edge_bottom: [f32; 3],
    panel_top: [f32; 3],
    panel_bottom: [f32; 3],
    panel_outline: [f32; 3],
    card_edge_top: [f32; 3],
    card_edge_bottom: [f32; 3],
    card_top: [f32; 3],
    card_bottom: [f32; 3],
    card_glint: [f32; 3],
    header_edge_top: [f32; 3],
    header_edge_bottom: [f32; 3],
    header_top: [f32; 3],
    header_bottom: [f32; 3],
    header_shine: [f32; 3],
    crest_top: [f32; 3],
    crest_bottom: [f32; 3],
    crest_border: [f32; 3],
    catalog_top: [f32; 3],
    catalog_bottom: [f32; 3],
    catalog_outline: [f32; 3],
    steel_hi: [f32; 3],
    steel: [f32; 3],
    accent: [f32; 3],
    accent_hi: [f32; 3],
    focus: [f32; 3],
    text: [f32; 3],
    muted: [f32; 3],
    empty_top: [f32; 3],
    empty_bottom: [f32; 3],
    empty_ring: [f32; 3],
    empty_plus: [f32; 3],
    missing_art: [f32; 3],
    button_top: [f32; 3],
    button_bottom: [f32; 3],
    button_hover_top: [f32; 3],
    button_hover_bottom: [f32; 3],
    button_press_top: [f32; 3],
    button_press_bottom: [f32; 3],
    button_disabled_top: [f32; 3],
    button_disabled_bottom: [f32; 3],
    button_rim: [f32; 3],
    button_shine: [f32; 3],
    scroll_top: [f32; 3],
    scroll_bottom: [f32; 3],
    scroll_hover_top: [f32; 3],
    scroll_hover_bottom: [f32; 3],
    scroll_press_top: [f32; 3],
    scroll_press_bottom: [f32; 3],
    scroll_disabled: [f32; 3],
    rail_bg: [f32; 3],
    rail_border: [f32; 3],
    thumb_top: [f32; 3],
    thumb_bottom: [f32; 3],
    thumb_outline: [f32; 3],
    rail_static: [f32; 3],
    status_bg: [f32; 3],
    status_outline: [f32; 3],
    pip_off: [f32; 3],
    pip_off_border: [f32; 3],
}

impl NeoPalette {
    /// Navy, steel and gold: the original Remastered hangar look.
    fn hangar() -> Self {
        Self {
            backdrop_tint: [1.0; 3],
            wash_top: [0.0; 4],
            wash_bottom: [0.0; 4],
            deep: rgb(0x03070e),
            shade: rgb(0x020409),
            panel_edge_top: rgb(0x94b0cf),
            panel_edge_bottom: rgb(0x24364f),
            panel_top: rgb(0x162a4a),
            panel_bottom: rgb(0x060d1b),
            panel_outline: rgb(0x33619e),
            card_edge_top: rgb(0x8aa8c9),
            card_edge_bottom: rgb(0x293d57),
            card_top: rgb(0x162842),
            card_bottom: rgb(0x060c17),
            card_glint: rgb(0xd1ebff),
            header_edge_top: rgb(0x9ebad9),
            header_edge_bottom: rgb(0x243852),
            header_top: rgb(0x1c4a94),
            header_bottom: rgb(0x051025),
            header_shine: rgb(0x61ccff),
            crest_top: rgb(0x1a4285),
            crest_bottom: rgb(0x061229),
            crest_border: rgb(0x99d1ff),
            catalog_top: rgb(0x215299),
            catalog_bottom: rgb(0x091a33),
            catalog_outline: rgb(0x427abd),
            steel_hi: rgb(0xc7dbf0),
            steel: rgb(0x617a96),
            accent: rgb(0xeda942),
            accent_hi: rgb(0xffe07a),
            focus: rgb(0x57ccff),
            text: rgb(0xf0f7ff),
            muted: rgb(0x6b8aad),
            empty_top: rgb(0x1d3456),
            empty_bottom: rgb(0x0d182a),
            empty_ring: rgb(0x406ea6),
            empty_plus: rgb(0x548ccc),
            missing_art: rgb(0x5c94d1),
            button_top: rgb(0x1c59c2),
            button_bottom: rgb(0x092566),
            button_hover_top: rgb(0x2e7af0),
            button_hover_bottom: rgb(0x0e368a),
            button_press_top: rgb(0x091f4d),
            button_press_bottom: rgb(0x1c4d9e),
            button_disabled_top: rgb(0x2e4057),
            button_disabled_bottom: rgb(0x0e1622),
            button_rim: rgb(0xfadb7a),
            button_shine: rgb(0x9ee6ff),
            scroll_top: rgb(0x1f385e),
            scroll_bottom: rgb(0x09172b),
            scroll_hover_top: rgb(0x2e63ad),
            scroll_hover_bottom: rgb(0x09172b),
            scroll_press_top: rgb(0x0f2447),
            scroll_press_bottom: rgb(0x061224),
            scroll_disabled: rgb(0x475c75),
            rail_bg: rgb(0x060e1a),
            rail_border: rgb(0x335985),
            thumb_top: rgb(0x61b3fa),
            thumb_bottom: rgb(0x1f5cad),
            thumb_outline: rgb(0xade6ff),
            rail_static: rgb(0x387ac7),
            status_bg: rgb(0x03070d),
            status_outline: rgb(0x2e4d70),
            pip_off: rgb(0x142133),
            pip_off_border: rgb(0x527094),
        }
    }

    fn for_theme(theme: DropshipRemasteredTheme) -> Self {
        let mut p = Self::hangar();
        match theme {
            DropshipRemasteredTheme::Hangar => {}
            // Allied Flightline: navy and steel glass with gold action cues.
            DropshipRemasteredTheme::Flightline => {
                p.backdrop_tint = rgb(0xf0f8ff);
                p.wash_top = rgba(0x9fd0ff, 0.05);
                p.wash_bottom = rgba(0x061426, 0.16);
                p.deep = rgb(0x040b16);
                p.shade = rgb(0x02060d);
                p.panel_edge_top = rgb(0x9cc3ea);
                p.panel_edge_bottom = rgb(0x27405f);
                p.panel_top = rgb(0x213b5c);
                p.panel_bottom = rgb(0x081426);
                p.panel_outline = rgb(0x4f84bd);
                p.card_edge_top = rgb(0x96bde4);
                p.card_edge_bottom = rgb(0x2a405c);
                p.card_top = rgb(0x1d3552);
                p.card_bottom = rgb(0x091423);
                p.card_glint = rgb(0xd8ecff);
                p.header_edge_top = rgb(0xa9cdf0);
                p.header_edge_bottom = rgb(0x263d59);
                p.header_top = rgb(0x275390);
                p.header_bottom = rgb(0x081831);
                p.header_shine = rgb(0x6fd0ff);
                p.crest_top = rgb(0x224a86);
                p.crest_bottom = rgb(0x08162d);
                p.crest_border = rgb(0xa8d8ff);
                p.catalog_top = rgb(0x2b5896);
                p.catalog_bottom = rgb(0x0d203c);
                p.catalog_outline = rgb(0x5688c4);
                p.steel_hi = rgb(0xd6e6f5);
                p.steel = rgb(0x7089a6);
                p.accent = rgb(0xf0b64a);
                p.accent_hi = rgb(0xffe08c);
                p.focus = rgb(0x5cc8ff);
                p.text = rgb(0xf2f7ff);
                p.muted = rgb(0x7d99ba);
                p.empty_top = rgb(0x223d60);
                p.empty_bottom = rgb(0x0e1c31);
                p.empty_ring = rgb(0x4c79ad);
                p.empty_plus = rgb(0x659bd3);
                p.missing_art = rgb(0x6ca6de);
                p.button_top = rgb(0x2e61b7);
                p.button_bottom = rgb(0x12316d);
                p.button_hover_top = rgb(0x3f7ddb);
                p.button_hover_bottom = rgb(0x17428c);
                p.button_press_top = rgb(0x0f2656);
                p.button_press_bottom = rgb(0x2a5aa8);
                p.button_disabled_top = rgb(0x32445b);
                p.button_disabled_bottom = rgb(0x101a29);
                p.button_rim = rgb(0xf5cf6e);
                p.button_shine = rgb(0x9edcff);
                p.scroll_top = rgb(0x25416a);
                p.scroll_bottom = rgb(0x0c1c34);
                p.scroll_hover_top = rgb(0x3461a2);
                p.scroll_hover_bottom = rgb(0x0e2443);
                p.scroll_press_top = rgb(0x132b4e);
                p.scroll_press_bottom = rgb(0x081729);
                p.scroll_disabled = rgb(0x4d627b);
                p.rail_bg = rgb(0x07101d);
                p.rail_border = rgb(0x3d6696);
                p.thumb_top = rgb(0x6cb8ff);
                p.thumb_bottom = rgb(0x285fae);
                p.thumb_outline = rgb(0xb4e4ff);
                p.rail_static = rgb(0x447fc4);
                p.status_bg = rgb(0x040a12);
                p.status_outline = rgb(0x37577a);
                p.pip_off = rgb(0x172538);
                p.pip_off_border = rgb(0x5b7b9f);
            }
            // Allied Coastal Airbase: dusk sea-slate glass with amber lamps.
            DropshipRemasteredTheme::CoastalAirbase => {
                p.backdrop_tint = rgb(0xe6f4ff);
                p.wash_top = rgba(0x3c7fa0, 0.10);
                p.wash_bottom = rgba(0x06131f, 0.22);
                p.deep = rgb(0x05121b);
                p.shade = rgb(0x020a11);
                p.panel_edge_top = rgb(0xa8d2dc);
                p.panel_edge_bottom = rgb(0x2b4a55);
                p.panel_top = rgb(0x1d3c48);
                p.panel_bottom = rgb(0x08171f);
                p.panel_outline = rgb(0x4a8b9c);
                p.card_edge_top = rgb(0xa2ccd6);
                p.card_edge_bottom = rgb(0x2d4b56);
                p.card_top = rgb(0x1b3945);
                p.card_bottom = rgb(0x08151c);
                p.card_glint = rgb(0xdcf6ff);
                p.header_edge_top = rgb(0xb8dde6);
                p.header_edge_bottom = rgb(0x2a4854);
                p.header_top = rgb(0x285c6e);
                p.header_bottom = rgb(0x081c29);
                p.header_shine = rgb(0x8fe2f0);
                p.crest_top = rgb(0x255568);
                p.crest_bottom = rgb(0x081a25);
                p.crest_border = rgb(0xffd58c);
                p.catalog_top = rgb(0x2c6678);
                p.catalog_bottom = rgb(0x0c2430);
                p.catalog_outline = rgb(0x5ca2b5);
                p.steel_hi = rgb(0xdaecf2);
                p.steel = rgb(0x7d99a4);
                p.accent = rgb(0xffb35c);
                p.accent_hi = rgb(0xffe2ad);
                p.focus = rgb(0x86e6f2);
                p.text = rgb(0xf3fbff);
                p.muted = rgb(0x86a6b2);
                p.empty_top = rgb(0x204552);
                p.empty_bottom = rgb(0x0c1e28);
                p.empty_ring = rgb(0x4a7f8f);
                p.empty_plus = rgb(0x7dc0d0);
                p.missing_art = rgb(0x83c9da);
                p.button_top = rgb(0x26708a);
                p.button_bottom = rgb(0x0d3345);
                p.button_hover_top = rgb(0x3593b0);
                p.button_hover_bottom = rgb(0x11445b);
                p.button_press_top = rgb(0x0c2f40);
                p.button_press_bottom = rgb(0x23637b);
                p.button_disabled_top = rgb(0x314854);
                p.button_disabled_bottom = rgb(0x0f1c24);
                p.button_rim = rgb(0xffd58c);
                p.button_shine = rgb(0xa8eff8);
                p.scroll_top = rgb(0x234b59);
                p.scroll_bottom = rgb(0x0b202b);
                p.scroll_hover_top = rgb(0x317285);
                p.scroll_hover_bottom = rgb(0x0d2a39);
                p.scroll_press_top = rgb(0x123340);
                p.scroll_press_bottom = rgb(0x081821);
                p.scroll_disabled = rgb(0x57717d);
                p.rail_bg = rgb(0x06161e);
                p.rail_border = rgb(0x447a8b);
                p.thumb_top = rgb(0x8fe3f0);
                p.thumb_bottom = rgb(0x2f7f99);
                p.thumb_outline = rgb(0xd0f8ff);
                p.rail_static = rgb(0x58a8bc);
                p.status_bg = rgb(0x05131b);
                p.status_outline = rgb(0x426f7e);
                p.pip_off = rgb(0x17303a);
                p.pip_off_border = rgb(0x6a95a1);
            }
            // Soviet Signal Corps: olive field panels with brass trim.
            DropshipRemasteredTheme::SignalCorps => {
                p.backdrop_tint = rgb(0xf0f4e0);
                p.wash_top = rgba(0xb8b47a, 0.08);
                p.wash_bottom = rgba(0x0e1409, 0.24);
                p.deep = rgb(0x0d110a);
                p.shade = rgb(0x070a05);
                p.panel_edge_top = rgb(0xc2bb90);
                p.panel_edge_bottom = rgb(0x4e5438);
                p.panel_top = rgb(0x353e2c);
                p.panel_bottom = rgb(0x11180d);
                p.panel_outline = rgb(0x948b58);
                p.card_edge_top = rgb(0xbab58e);
                p.card_edge_bottom = rgb(0x4c5339);
                p.card_top = rgb(0x38422e);
                p.card_bottom = rgb(0x12180d);
                p.card_glint = rgb(0xf2ecc8);
                p.header_edge_top = rgb(0xcfc8a0);
                p.header_edge_bottom = rgb(0x4e5438);
                p.header_top = rgb(0x4a5637);
                p.header_bottom = rgb(0x18200f);
                p.header_shine = rgb(0xd6c987);
                p.crest_top = rgb(0x445233);
                p.crest_bottom = rgb(0x141b0d);
                p.crest_border = rgb(0xf1d98a);
                p.catalog_top = rgb(0x4c5838);
                p.catalog_bottom = rgb(0x1a220f);
                p.catalog_outline = rgb(0xa2975f);
                p.steel_hi = rgb(0xe9e2c2);
                p.steel = rgb(0xa79e7c);
                p.accent = rgb(0xf1cd78);
                p.accent_hi = rgb(0xffeeb0);
                p.focus = rgb(0xe4d38a);
                p.text = rgb(0xf6efd6);
                p.muted = rgb(0xb0a983);
                p.empty_top = rgb(0x3b4530);
                p.empty_bottom = rgb(0x161d0f);
                p.empty_ring = rgb(0x89825a);
                p.empty_plus = rgb(0xcbc190);
                p.missing_art = rgb(0xd6cd9a);
                p.button_top = rgb(0x7a7038);
                p.button_bottom = rgb(0x3a361a);
                p.button_hover_top = rgb(0xa3944d);
                p.button_hover_bottom = rgb(0x4e4722);
                p.button_press_top = rgb(0x3b361b);
                p.button_press_bottom = rgb(0x726536);
                p.button_disabled_top = rgb(0x454635);
                p.button_disabled_bottom = rgb(0x1b1c13);
                p.button_rim = rgb(0xf1d98a);
                p.button_shine = rgb(0xf3e6a4);
                p.scroll_top = rgb(0x3c452f);
                p.scroll_bottom = rgb(0x161c0f);
                p.scroll_hover_top = rgb(0x5f6a3d);
                p.scroll_hover_bottom = rgb(0x232d16);
                p.scroll_press_top = rgb(0x252d1b);
                p.scroll_press_bottom = rgb(0x11170c);
                p.scroll_disabled = rgb(0x6d6f5e);
                p.rail_bg = rgb(0x0e120b);
                p.rail_border = rgb(0x777049);
                p.thumb_top = rgb(0xe0c878);
                p.thumb_bottom = rgb(0x85743c);
                p.thumb_outline = rgb(0xfff0b8);
                p.rail_static = rgb(0xa3965a);
                p.status_bg = rgb(0x0b0f08);
                p.status_outline = rgb(0x6f6a42);
                p.pip_off = rgb(0x262d1c);
                p.pip_off_border = rgb(0x8a8663);
            }
            // Soviet Red Alert: charcoal steel plates with red action cues.
            DropshipRemasteredTheme::RedAlert => {
                p.backdrop_tint = rgb(0xf5ece8);
                p.wash_top = rgba(0xff5a40, 0.08);
                p.wash_bottom = rgba(0x1e0606, 0.26);
                p.deep = rgb(0x0e0808);
                p.shade = rgb(0x070303);
                p.panel_edge_top = rgb(0xc99b92);
                p.panel_edge_bottom = rgb(0x5b3230);
                p.panel_top = rgb(0x262f33);
                p.panel_bottom = rgb(0x0c1114);
                p.panel_outline = rgb(0xc25448);
                p.card_edge_top = rgb(0xc99890);
                p.card_edge_bottom = rgb(0x5a3330);
                p.card_top = rgb(0x273236);
                p.card_bottom = rgb(0x0c1114);
                p.card_glint = rgb(0xffd6cc);
                p.header_edge_top = rgb(0xd4a39b);
                p.header_edge_bottom = rgb(0x5e3330);
                p.header_top = rgb(0x4c2f2e);
                p.header_bottom = rgb(0x141a1d);
                p.header_shine = rgb(0xff8068);
                p.crest_top = rgb(0x4c2b29);
                p.crest_bottom = rgb(0x15191c);
                p.crest_border = rgb(0xffa38f);
                p.catalog_top = rgb(0x3c4a4d);
                p.catalog_bottom = rgb(0x11191c);
                p.catalog_outline = rgb(0xc85a4c);
                p.steel_hi = rgb(0xe2e4df);
                p.steel = rgb(0x96a1a2);
                p.accent = rgb(0xff765c);
                p.accent_hi = rgb(0xffb59f);
                p.focus = rgb(0xff8e76);
                p.text = rgb(0xf1f4ef);
                p.muted = rgb(0xa5aeae);
                p.empty_top = rgb(0x2f3d40);
                p.empty_bottom = rgb(0x111a1d);
                p.empty_ring = rgb(0x9a4c45);
                p.empty_plus = rgb(0xe0786a);
                p.missing_art = rgb(0xee8672);
                p.button_top = rgb(0xbf463b);
                p.button_bottom = rgb(0x5e1c17);
                p.button_hover_top = rgb(0xe25e4f);
                p.button_hover_bottom = rgb(0x7a261e);
                p.button_press_top = rgb(0x4a1713);
                p.button_press_bottom = rgb(0x9e372d);
                p.button_disabled_top = rgb(0x3f4142);
                p.button_disabled_bottom = rgb(0x171a1b);
                p.button_rim = rgb(0xffb49c);
                p.button_shine = rgb(0xffb39e);
                p.scroll_top = rgb(0x3c4446);
                p.scroll_bottom = rgb(0x141a1c);
                p.scroll_hover_top = rgb(0x7a3b36);
                p.scroll_hover_bottom = rgb(0x2a1c1a);
                p.scroll_press_top = rgb(0x2b2423);
                p.scroll_press_bottom = rgb(0x131819);
                p.scroll_disabled = rgb(0x747c7d);
                p.rail_bg = rgb(0x0f1315);
                p.rail_border = rgb(0x7f3935);
                p.thumb_top = rgb(0xe86e5e);
                p.thumb_bottom = rgb(0x7f3935);
                p.thumb_outline = rgb(0xffb9a9);
                p.rail_static = rgb(0xb45249);
                p.status_bg = rgb(0x0b0b0b);
                p.status_outline = rgb(0x70423e);
                p.pip_off = rgb(0x2c2f2f);
                p.pip_off_border = rgb(0x777f7e);
            }
            // Soviet Winter Depot: icy steel-blue glass with red beacon trim.
            DropshipRemasteredTheme::WinterDepot => {
                p.backdrop_tint = rgb(0xeef6ff);
                p.wash_top = rgba(0x9cc8e8, 0.10);
                p.wash_bottom = rgba(0x071522, 0.24);
                p.deep = rgb(0x07121a);
                p.shade = rgb(0x03090e);
                p.panel_edge_top = rgb(0xbcd3e2);
                p.panel_edge_bottom = rgb(0x3b5668);
                p.panel_top = rgb(0x263c4a);
                p.panel_bottom = rgb(0x0b1822);
                p.panel_outline = rgb(0x6b93ad);
                p.card_edge_top = rgb(0xb6cfdf);
                p.card_edge_bottom = rgb(0x3c5768);
                p.card_top = rgb(0x243946);
                p.card_bottom = rgb(0x0b1720);
                p.card_glint = rgb(0xe8f6ff);
                p.header_edge_top = rgb(0xc8deec);
                p.header_edge_bottom = rgb(0x3d586a);
                p.header_top = rgb(0x33566a);
                p.header_bottom = rgb(0x0c1e2b);
                p.header_shine = rgb(0xd8efff);
                p.crest_top = rgb(0x2e5165);
                p.crest_bottom = rgb(0x0b1c28);
                p.crest_border = rgb(0xd6efff);
                p.catalog_top = rgb(0x365d72);
                p.catalog_bottom = rgb(0x102534);
                p.catalog_outline = rgb(0x7ba6c0);
                p.steel_hi = rgb(0xe6f2f9);
                p.steel = rgb(0x8da8b8);
                p.accent = rgb(0xff6a55);
                p.accent_hi = rgb(0xffb3a3);
                p.focus = rgb(0xbfe6ff);
                p.text = rgb(0xf2f9ff);
                p.muted = rgb(0x93adb9);
                p.empty_top = rgb(0x2a4452);
                p.empty_bottom = rgb(0x10222e);
                p.empty_ring = rgb(0x5c8298);
                p.empty_plus = rgb(0x9fc2d8);
                p.missing_art = rgb(0xa8d2e8);
                p.button_top = rgb(0x346278);
                p.button_bottom = rgb(0x12303f);
                p.button_hover_top = rgb(0x4782a0);
                p.button_hover_bottom = rgb(0x184257);
                p.button_press_top = rgb(0x122f3e);
                p.button_press_bottom = rgb(0x2a5b73);
                p.button_disabled_top = rgb(0x344953);
                p.button_disabled_bottom = rgb(0x101c24);
                p.button_rim = rgb(0xffc0ad);
                p.button_shine = rgb(0xd2efff);
                p.scroll_top = rgb(0x2a4859);
                p.scroll_bottom = rgb(0x0e2230);
                p.scroll_hover_top = rgb(0x3a647c);
                p.scroll_hover_bottom = rgb(0x112c3d);
                p.scroll_press_top = rgb(0x152f3d);
                p.scroll_press_bottom = rgb(0x0b1c26);
                p.scroll_disabled = rgb(0x5c717d);
                p.rail_bg = rgb(0x07131c);
                p.rail_border = rgb(0x4d7189);
                p.thumb_top = rgb(0xa6d8f2);
                p.thumb_bottom = rgb(0x497594);
                p.thumb_outline = rgb(0xe2f6ff);
                p.rail_static = rgb(0x6fa8c8);
                p.status_bg = rgb(0x061017);
                p.status_outline = rgb(0x486a7e);
                p.pip_off = rgb(0x1b3140);
                p.pip_off_border = rgb(0x7092a6);
            }
            // Yuri Dominion: deep violet ceremonial glass with restrained gold.
            DropshipRemasteredTheme::Dominion => {
                p.backdrop_tint = rgb(0xf8f0ff);
                p.wash_top = rgba(0x9a6cff, 0.10);
                p.wash_bottom = rgba(0x160828, 0.26);
                p.deep = rgb(0x100817);
                p.shade = rgb(0x08040c);
                p.panel_edge_top = rgb(0xc2a8dd);
                p.panel_edge_bottom = rgb(0x5a3f6f);
                p.panel_top = rgb(0x44305a);
                p.panel_bottom = rgb(0x1b1129);
                p.panel_outline = rgb(0xb58cc6);
                p.card_edge_top = rgb(0xbfa5d8);
                p.card_edge_bottom = rgb(0x5a406e);
                p.card_top = rgb(0x412e56);
                p.card_bottom = rgb(0x190f26);
                p.card_glint = rgb(0xf3e4ff);
                p.header_edge_top = rgb(0xd2b8ea);
                p.header_edge_bottom = rgb(0x5e4273);
                p.header_top = rgb(0x603d7d);
                p.header_bottom = rgb(0x21132f);
                p.header_shine = rgb(0xe6c5ff);
                p.crest_top = rgb(0x5a3878);
                p.crest_bottom = rgb(0x1e112b);
                p.crest_border = rgb(0xf3d795);
                p.catalog_top = rgb(0x694587);
                p.catalog_bottom = rgb(0x241533);
                p.catalog_outline = rgb(0xc4a36d);
                p.steel_hi = rgb(0xf1e5f8);
                p.steel = rgb(0xb39ac2);
                p.accent = rgb(0xe3bb75);
                p.accent_hi = rgb(0xffe5ad);
                p.focus = rgb(0xd9a8ff);
                p.text = rgb(0xf7edff);
                p.muted = rgb(0xbca8cc);
                p.empty_top = rgb(0x3c2a52);
                p.empty_bottom = rgb(0x1c122b);
                p.empty_ring = rgb(0x8d72ad);
                p.empty_plus = rgb(0xd0b1ee);
                p.missing_art = rgb(0xd2b1f0);
                p.button_top = rgb(0x8c5a9e);
                p.button_bottom = rgb(0x4e2d66);
                p.button_hover_top = rgb(0xa973bd);
                p.button_hover_bottom = rgb(0x5c3778);
                p.button_press_top = rgb(0x3e2454);
                p.button_press_bottom = rgb(0x7c4c91);
                p.button_disabled_top = rgb(0x41364d);
                p.button_disabled_bottom = rgb(0x18121f);
                p.button_rim = rgb(0xf3d795);
                p.button_shine = rgb(0xe9c9ff);
                p.scroll_top = rgb(0x3e2b53);
                p.scroll_bottom = rgb(0x190f26);
                p.scroll_hover_top = rgb(0x6b4a88);
                p.scroll_hover_bottom = rgb(0x2a1c3b);
                p.scroll_press_top = rgb(0x2a1d3a);
                p.scroll_press_bottom = rgb(0x130d1c);
                p.scroll_disabled = rgb(0x746888);
                p.rail_bg = rgb(0x120a1b);
                p.rail_border = rgb(0x745891);
                p.thumb_top = rgb(0xc9a1f2);
                p.thumb_bottom = rgb(0x6f4b9e);
                p.thumb_outline = rgb(0xf0dcff);
                p.rail_static = rgb(0x9673bd);
                p.status_bg = rgb(0x0e0715);
                p.status_outline = rgb(0x745891);
                p.pip_off = rgb(0x2e2042);
                p.pip_off_border = rgb(0x947eb0);
            }
            // Yuri Psi Grid: indigo circuitry glass with psychic-green cues.
            DropshipRemasteredTheme::PsiGrid => {
                p.backdrop_tint = rgb(0xf0ecff);
                p.wash_top = rgba(0x9a78ff, 0.10);
                p.wash_bottom = rgba(0x070818, 0.28);
                p.deep = rgb(0x0c0a1c);
                p.shade = rgb(0x060512);
                p.panel_edge_top = rgb(0xbaa6df);
                p.panel_edge_bottom = rgb(0x4e3d70);
                p.panel_top = rgb(0x2d2445);
                p.panel_bottom = rgb(0x110d20);
                p.panel_outline = rgb(0x8a68b0);
                p.card_edge_top = rgb(0xb5a1d9);
                p.card_edge_bottom = rgb(0x4d3d6d);
                p.card_top = rgb(0x2b2342);
                p.card_bottom = rgb(0x100c1e);
                p.card_glint = rgb(0xf0e6ff);
                p.header_edge_top = rgb(0xc8b4ea);
                p.header_edge_bottom = rgb(0x514074);
                p.header_top = rgb(0x42306a);
                p.header_bottom = rgb(0x17112b);
                p.header_shine = rgb(0xd9c2ff);
                p.crest_top = rgb(0x3f2e66);
                p.crest_bottom = rgb(0x151027);
                p.crest_border = rgb(0xc0a8ee);
                p.catalog_top = rgb(0x4b3878);
                p.catalog_bottom = rgb(0x1a1330);
                p.catalog_outline = rgb(0x9a7cc6);
                p.steel_hi = rgb(0xeee6fb);
                p.steel = rgb(0xa292be);
                p.accent = rgb(0xb8ed97);
                p.accent_hi = rgb(0xe4ffc8);
                p.focus = rgb(0xc79aff);
                p.text = rgb(0xf3edff);
                p.muted = rgb(0xb2a3cb);
                p.empty_top = rgb(0x30264c);
                p.empty_bottom = rgb(0x141024);
                p.empty_ring = rgb(0x7a63a3);
                p.empty_plus = rgb(0xb79ce2);
                p.missing_art = rgb(0xc3a8ee);
                p.button_top = rgb(0x9b6cc4);
                p.button_bottom = rgb(0x4c3074);
                p.button_hover_top = rgb(0xb588de);
                p.button_hover_bottom = rgb(0x5a3b88);
                p.button_press_top = rgb(0x3c275e);
                p.button_press_bottom = rgb(0x8a5cb0);
                p.button_disabled_top = rgb(0x3c354d);
                p.button_disabled_bottom = rgb(0x17141f);
                p.button_rim = rgb(0xd9ffb8);
                p.button_shine = rgb(0xe6ceff);
                p.scroll_top = rgb(0x34294f);
                p.scroll_bottom = rgb(0x131023);
                p.scroll_hover_top = rgb(0x604a8a);
                p.scroll_hover_bottom = rgb(0x261d3d);
                p.scroll_press_top = rgb(0x221a37);
                p.scroll_press_bottom = rgb(0x0e0c1b);
                p.scroll_disabled = rgb(0x6f6587);
                p.rail_bg = rgb(0x0b0916);
                p.rail_border = rgb(0x695291);
                p.thumb_top = rgb(0xd2b2ff);
                p.thumb_bottom = rgb(0x7351a6);
                p.thumb_outline = rgb(0xf0e0ff);
                p.rail_static = rgb(0x9c7bc9);
                p.status_bg = rgb(0x0a0814);
                p.status_outline = rgb(0x66508c);
                p.pip_off = rgb(0x241d3a);
                p.pip_off_border = rgb(0x8578a6);
            }
            // Yuri Cliffside Dock: twilight plum glass with orchid trim and a
            // sea-green focus glow.
            DropshipRemasteredTheme::CliffsideDock => {
                p.backdrop_tint = rgb(0xf0e8ff);
                p.wash_top = rgba(0xd68aff, 0.08);
                p.wash_bottom = rgba(0x0a0a1e, 0.24);
                p.deep = rgb(0x120c20);
                p.shade = rgb(0x090512);
                p.panel_edge_top = rgb(0xc0a9de);
                p.panel_edge_bottom = rgb(0x51406e);
                p.panel_top = rgb(0x3a2c56);
                p.panel_bottom = rgb(0x170f28);
                p.panel_outline = rgb(0x9873cd);
                p.card_edge_top = rgb(0xbaa4d8);
                p.card_edge_bottom = rgb(0x52416d);
                p.card_top = rgb(0x372a52);
                p.card_bottom = rgb(0x150e25);
                p.card_glint = rgb(0xf4e6ff);
                p.header_edge_top = rgb(0xd0b6ec);
                p.header_edge_bottom = rgb(0x564374);
                p.header_top = rgb(0x5a3b86);
                p.header_bottom = rgb(0x1e1335);
                p.header_shine = rgb(0xf0a8e8);
                p.crest_top = rgb(0x553681);
                p.crest_bottom = rgb(0x1b112e);
                p.crest_border = rgb(0xf4c4e8);
                p.catalog_top = rgb(0x5f418e);
                p.catalog_bottom = rgb(0x221738);
                p.catalog_outline = rgb(0xb08ae0);
                p.steel_hi = rgb(0xf2e8fb);
                p.steel = rgb(0xb099c5);
                p.accent = rgb(0xe9a8e6);
                p.accent_hi = rgb(0xffd9f5);
                p.focus = rgb(0xa8f0d2);
                p.text = rgb(0xf8f0ff);
                p.muted = rgb(0xbba8cf);
                p.empty_top = rgb(0x382b56);
                p.empty_bottom = rgb(0x181128);
                p.empty_ring = rgb(0x8166ac);
                p.empty_plus = rgb(0xc1a2e8);
                p.missing_art = rgb(0xcfaef2);
                p.button_top = rgb(0x7647ad);
                p.button_bottom = rgb(0x38205e);
                p.button_hover_top = rgb(0x925fc9);
                p.button_hover_bottom = rgb(0x46297a);
                p.button_press_top = rgb(0x2f1c50);
                p.button_press_bottom = rgb(0x6a3fa1);
                p.button_disabled_top = rgb(0x3f344f);
                p.button_disabled_bottom = rgb(0x171220);
                p.button_rim = rgb(0xf0b8e0);
                p.button_shine = rgb(0xe8d0ff);
                p.scroll_top = rgb(0x3f305c);
                p.scroll_bottom = rgb(0x181127);
                p.scroll_hover_top = rgb(0x6c5090);
                p.scroll_hover_bottom = rgb(0x2c2041);
                p.scroll_press_top = rgb(0x261c3a);
                p.scroll_press_bottom = rgb(0x110c1c);
                p.scroll_disabled = rgb(0x726587);
                p.rail_bg = rgb(0x0e0919);
                p.rail_border = rgb(0x6e5897);
                p.thumb_top = rgb(0xd3a8f2);
                p.thumb_bottom = rgb(0x7450a8);
                p.thumb_outline = rgb(0xf2ddff);
                p.rail_static = rgb(0x9d7bca);
                p.status_bg = rgb(0x0d0818);
                p.status_outline = rgb(0x6b558f);
                p.pip_off = rgb(0x2a1f40);
                p.pip_off_border = rgb(0x8c7ba8);
            }
            // Amphibious Transport harbor concept: teal harbor glass with a
            // sunset-amber accent and sea-teal focus glow.
            DropshipRemasteredTheme::TransportHarbor => {
                p.backdrop_tint = rgb(0xeef6f8);
                p.wash_top = rgba(0xff9a66, 0.06);
                p.wash_bottom = rgba(0x041018, 0.26);
                p.deep = rgb(0x07141b);
                p.shade = rgb(0x030a0f);
                p.panel_edge_top = rgb(0xa9c9cc);
                p.panel_edge_bottom = rgb(0x34545a);
                p.panel_top = rgb(0x1d3a42);
                p.panel_bottom = rgb(0x08161c);
                p.panel_outline = rgb(0x4f8993);
                p.card_edge_top = rgb(0xa4c4c8);
                p.card_edge_bottom = rgb(0x35545a);
                p.card_top = rgb(0x1b3740);
                p.card_bottom = rgb(0x08151b);
                p.card_glint = rgb(0xdcf6f8);
                p.header_edge_top = rgb(0xb8d8db);
                p.header_edge_bottom = rgb(0x36565d);
                p.header_top = rgb(0x2b5a66);
                p.header_bottom = rgb(0x0a1f2a);
                p.header_shine = rgb(0xffd09a);
                p.crest_top = rgb(0x27535f);
                p.crest_bottom = rgb(0x0a1c25);
                p.crest_border = rgb(0xffd09a);
                p.catalog_top = rgb(0x2f6672);
                p.catalog_bottom = rgb(0x0f2630);
                p.catalog_outline = rgb(0x68a5af);
                p.steel_hi = rgb(0xe2f0f0);
                p.steel = rgb(0x8ba8ab);
                p.accent = rgb(0xffa25e);
                p.accent_hi = rgb(0xffd6a0);
                p.focus = rgb(0x86e8e2);
                p.text = rgb(0xf2fbfb);
                p.muted = rgb(0x8eabae);
                p.empty_top = rgb(0x23434b);
                p.empty_bottom = rgb(0x0e222a);
                p.empty_ring = rgb(0x507f88);
                p.empty_plus = rgb(0x87bcc4);
                p.missing_art = rgb(0x8fd0d6);
                p.button_top = rgb(0x237086);
                p.button_bottom = rgb(0x0c3344);
                p.button_hover_top = rgb(0x3293ad);
                p.button_hover_bottom = rgb(0x104559);
                p.button_press_top = rgb(0x0d3040);
                p.button_press_bottom = rgb(0x206278);
                p.button_disabled_top = rgb(0x324b55);
                p.button_disabled_bottom = rgb(0x101c22);
                p.button_rim = rgb(0xffd6a0);
                p.button_shine = rgb(0xb6f2ef);
                p.scroll_top = rgb(0x254b54);
                p.scroll_bottom = rgb(0x0c2028);
                p.scroll_hover_top = rgb(0x347580);
                p.scroll_hover_bottom = rgb(0x0f2c36);
                p.scroll_press_top = rgb(0x143440);
                p.scroll_press_bottom = rgb(0x091a21);
                p.scroll_disabled = rgb(0x5a747b);
                p.rail_bg = rgb(0x07161c);
                p.rail_border = rgb(0x477d86);
                p.thumb_top = rgb(0x9be8e2);
                p.thumb_bottom = rgb(0x368691);
                p.thumb_outline = rgb(0xd8fbf8);
                p.rail_static = rgb(0x63b3b8);
                p.status_bg = rgb(0x061319);
                p.status_outline = rgb(0x45717a);
                p.pip_off = rgb(0x19353d);
                p.pip_off_border = rgb(0x6d99a0);
            }
        }
        p
    }
}

fn neo_gradient(
    out: &mut Vec<SpriteInstance>,
    r: [i32; 4],
    top: [f32; 4],
    bottom: [f32; 4],
    bands: i32,
) {
    if r[2] <= 0 || r[3] <= 0 || bands <= 0 {
        return;
    }
    for band in 0..bands {
        let y0 = r[1] + r[3] * band / bands;
        let y1 = r[1] + r[3] * (band + 1) / bands;
        if y1 <= y0 {
            continue;
        }
        let t = if bands > 1 {
            band as f32 / (bands - 1) as f32
        } else {
            0.0
        };
        let mix = |a: f32, b: f32| a + (b - a) * t;
        filled(
            out,
            [r[0], y0, r[2], y1 - y0],
            [
                mix(top[0], bottom[0]),
                mix(top[1], bottom[1]),
                mix(top[2], bottom[2]),
            ],
            mix(top[3], bottom[3]),
        );
    }
}

fn neo_hgradient(
    out: &mut Vec<SpriteInstance>,
    r: [i32; 4],
    left: [f32; 4],
    right: [f32; 4],
    bands: i32,
) {
    if r[2] <= 0 || r[3] <= 0 || bands <= 0 {
        return;
    }
    for band in 0..bands {
        let x0 = r[0] + r[2] * band / bands;
        let x1 = r[0] + r[2] * (band + 1) / bands;
        if x1 <= x0 {
            continue;
        }
        let t = if bands > 1 {
            band as f32 / (bands - 1) as f32
        } else {
            0.5
        };
        let mix = |a: f32, b: f32| a + (b - a) * t;
        filled(
            out,
            [x0, r[1], x1 - x0, r[3]],
            [
                mix(left[0], right[0]),
                mix(left[1], right[1]),
                mix(left[2], right[2]),
            ],
            mix(left[3], right[3]),
        );
    }
}

fn neo_border(
    out: &mut Vec<SpriteInstance>,
    r: [i32; 4],
    thickness: i32,
    tint: [f32; 3],
    alpha: f32,
) {
    let t = thickness.max(1).min(r[2].max(1)).min(r[3].max(1));
    filled(out, [r[0], r[1], r[2], t], tint, alpha);
    filled(out, [r[0], r[1] + r[3] - t, r[2], t], tint, alpha);
    filled(out, [r[0], r[1], t, r[3]], tint, alpha);
    filled(out, [r[0] + r[2] - t, r[1], t, r[3]], tint, alpha);
}

fn neo_gold_corners(out: &mut Vec<SpriteInstance>, r: [i32; 4], u: f32, pal: &NeoPalette) {
    let arm = ((18.0 * u).round() as i32)
        .max(8)
        .min(r[2] / 3)
        .min(r[3] / 3);
    let thick = ((3.0 * u).round() as i32).max(2).min(arm);
    let pad = ((3.0 * u).round() as i32).max(2);
    let bright = ((u).round() as i32).max(1);
    let mut corner = |x: i32, y: i32, sx: i32, sy: i32| {
        let hx = if sx > 0 { x } else { x - arm };
        let vy = if sy > 0 { y } else { y - arm };
        filled(out, [hx, y, arm, thick], pal.accent, 0.98);
        filled(out, [x, vy, thick, arm], pal.accent, 0.98);
        filled(
            out,
            [
                if sx > 0 { hx } else { hx + arm - bright },
                if sy > 0 { y } else { y + thick - bright },
                arm.min(thick.max(arm / 3)),
                bright,
            ],
            pal.accent_hi,
            0.9,
        );
        filled(
            out,
            [
                if sx > 0 { x } else { x - thick + bright },
                if sy > 0 { vy } else { vy + arm - bright },
                bright,
                arm.min(thick.max(arm / 3)),
            ],
            pal.accent_hi,
            0.9,
        );
    };
    corner(r[0] + pad, r[1] + pad, 1, 1);
    corner(r[0] + r[2] - pad, r[1] + pad, -1, 1);
    corner(r[0] + pad, r[1] + r[3] - pad, 1, -1);
    corner(r[0] + r[2] - pad, r[1] + r[3] - pad, -1, -1);
}

fn neo_panel(out: &mut Vec<SpriteInstance>, r: [i32; 4], u: f32, alpha: f32, pal: &NeoPalette) {
    let p = ((u).round() as i32).max(1);
    let t = ((2.5 * u).round() as i32).max(2);
    let sd = ((3.0 * u).round() as i32).max(2);
    filled(out, [r[0] + sd, r[1] + sd + 1, r[2], r[3]], [0.0; 3], 0.48);
    neo_gradient(
        out,
        r,
        [
            pal.panel_edge_top[0],
            pal.panel_edge_top[1],
            pal.panel_edge_top[2],
            0.99 * alpha,
        ],
        [
            pal.panel_edge_bottom[0],
            pal.panel_edge_bottom[1],
            pal.panel_edge_bottom[2],
            0.99 * alpha,
        ],
        12,
    );
    filled(
        out,
        [r[0] + p, r[1] + p, r[2] - 2 * p, p],
        pal.steel_hi,
        0.82,
    );
    filled(
        out,
        [r[0] + p, r[1] + r[3] - 2 * p, r[2] - 2 * p, p],
        pal.deep,
        0.9,
    );
    let inner = [r[0] + t, r[1] + t, r[2] - 2 * t, r[3] - 2 * t];
    neo_gradient(
        out,
        inner,
        [
            pal.panel_top[0],
            pal.panel_top[1],
            pal.panel_top[2],
            0.95 * alpha,
        ],
        [
            pal.panel_bottom[0],
            pal.panel_bottom[1],
            pal.panel_bottom[2],
            0.95 * alpha,
        ],
        18,
    );
    outline(out, inner, pal.panel_outline);
    neo_gold_corners(out, r, u, pal);
}

fn neo_card(out: &mut Vec<SpriteInstance>, r: [i32; 4], u: f32, pal: &NeoPalette) {
    let p = ((u).round() as i32).max(1);
    let sd = ((2.0 * u).round() as i32).max(1);
    filled(out, [r[0] + sd, r[1] + sd, r[2], r[3]], [0.0; 3], 0.45);
    neo_gradient(
        out,
        r,
        [
            pal.card_edge_top[0],
            pal.card_edge_top[1],
            pal.card_edge_top[2],
            0.99,
        ],
        [
            pal.card_edge_bottom[0],
            pal.card_edge_bottom[1],
            pal.card_edge_bottom[2],
            0.99,
        ],
        6,
    );
    let inner = [r[0] + p, r[1] + p, r[2] - 2 * p, r[3] - 2 * p];
    neo_gradient(
        out,
        inner,
        [pal.card_top[0], pal.card_top[1], pal.card_top[2], 0.98],
        [
            pal.card_bottom[0],
            pal.card_bottom[1],
            pal.card_bottom[2],
            0.98,
        ],
        10,
    );
    filled(
        out,
        [inner[0], inner[1], inner[2], p.max(1)],
        pal.card_glint,
        0.20,
    );
    filled(
        out,
        [inner[0], inner[1], p.max(1), inner[3]],
        pal.card_glint,
        0.12,
    );
}

fn neo_highlight_frame(
    out: &mut Vec<SpriteInstance>,
    r: [i32; 4],
    color: [f32; 3],
    alpha: f32,
    u: f32,
) {
    let thick = ((2.0 * u).round() as i32).max(2);
    let glow = ((4.0 * u).round() as i32).max(2);
    filled(
        out,
        [r[0] - glow, r[1] - glow, r[2] + glow * 2, r[3] + glow * 2],
        color,
        0.20 * alpha,
    );
    let outer = [
        r[0] - thick,
        r[1] - thick,
        r[2] + thick * 2,
        r[3] + thick * 2,
    ];
    neo_border(out, outer, thick, color, alpha);
    filled(
        out,
        [
            r[0] - thick,
            r[1] - thick,
            r[2] + thick * 2,
            1.max((u / 2.0) as i32),
        ],
        [1.0, 1.0, 1.0],
        0.30 * alpha,
    );
}

/// The empty-slot placeholder's ring and plus, sized from the same inset tile
/// a cameo occupies so empty and filled cards read at the same scale.
fn empty_marker_shapes(r: [i32; 4]) -> ([i32; 4], i32, [[i32; 4]; 2]) {
    let cx = r[0] + r[2] / 2;
    let cy = r[1] + r[3] / 2;
    let short = r[2].min(r[3]).max(16);
    let arm = ((short as f32 * 0.30).round() as i32).max(5);
    let thick = ((short as f32 * 0.06).round() as i32).max(2);
    let pad = ((short as f32 * 0.09).round() as i32).max(3);
    let half = arm + pad;
    let ring_thick = ((short as f32 * 0.018).round() as i32).max(1);
    let ring = [cx - half, cy - half, half * 2, half * 2];
    let bars = [
        [cx - arm, cy - thick / 2, arm * 2, thick],
        [cx - thick / 2, cy - arm, thick, arm * 2],
    ];
    (ring, ring_thick, bars)
}

fn neo_empty_marker(out: &mut Vec<SpriteInstance>, r: [i32; 4], pal: &NeoPalette) {
    // The placeholder fills the cameo's tile, then draws an icon-sized ring
    // and plus inside it.
    neo_gradient(
        out,
        r,
        [pal.empty_top[0], pal.empty_top[1], pal.empty_top[2], 0.72],
        [
            pal.empty_bottom[0],
            pal.empty_bottom[1],
            pal.empty_bottom[2],
            0.72,
        ],
        8,
    );
    let (ring, ring_thick, bars) = empty_marker_shapes(r);
    neo_border(out, ring, ring_thick, pal.empty_ring, 0.60);
    for bar in bars {
        filled(out, bar, pal.empty_plus, 0.72);
    }
}

fn neo_chevron(
    out: &mut Vec<SpriteInstance>,
    r: [i32; 4],
    up: bool,
    u: f32,
    color: [f32; 3],
    alpha: f32,
) {
    let cx = r[0] + r[2] / 2;
    let cy = r[1] + r[3] / 2;
    let rows = 6;
    let step = ((u).round() as i32).max(1);
    let thickness = (step * 2).max(2);
    let height = step * rows;
    let start_y = cy - height / 2;
    for i in 0..rows {
        let widen = (i + 1) * ((r[2] as f32 * 0.075).round() as i32).max(1);
        let y = if up {
            start_y + i * step
        } else {
            start_y + (rows - 1 - i) * step
        };
        let half = widen.max(1);
        filled(out, [cx - half, y, half * 2, thickness], color, alpha);
    }
}

fn neo_text_weighted(
    out: &mut Vec<SpriteInstance>,
    renderer: &crate::app::renderer_state::RendererState,
    value: &str,
    x: i32,
    y: i32,
    scale: f32,
    tint: [f32; 3],
    weight: TextWeight,
) {
    out.extend(renderer.bit_font.build_text_weighted(
        value,
        [x as f32, y as f32],
        scale,
        0.0,
        tint,
        [0.0; 2],
        weight,
    ));
}

fn neo_fit_scale(
    renderer: &crate::app::renderer_state::RendererState,
    value: &str,
    base: f32,
    max_width: i32,
    weight: TextWeight,
) -> f32 {
    let natural = renderer.bit_font.text_width_weighted(value, weight) as f32;
    if natural <= 0.0 {
        base
    } else {
        base.min(max_width as f32 / natural).max(0.1)
    }
}

fn neo_text_centered(
    out: &mut Vec<SpriteInstance>,
    renderer: &crate::app::renderer_state::RendererState,
    value: &str,
    center_x: i32,
    y: i32,
    scale: f32,
    tint: [f32; 3],
    weight: TextWeight,
) {
    let width = renderer.bit_font.text_width_weighted(value, weight) as f32 * scale;
    let x = (center_x as f32 - width / 2.0).round() as i32;
    neo_text_weighted(out, renderer, value, x, y, scale, tint, weight);
}

/// Preserve every pixel of the retail cameo, including its built-in name band.
fn cameo_full_uv(
    entry: &crate::render::sidebar_cameo_atlas::SidebarCameoEntry,
) -> Option<([f32; 2], [f32; 2], f32)> {
    let [width, height] = entry.pixel_size;
    if width <= 0.0 || height <= 0.0 {
        return None;
    }
    Some((entry.uv_origin, entry.uv_size, width / height))
}

/// Size the missing-art mark with the cameo image area, including smaller cards.
fn neo_missing_art_bars(r: [i32; 4]) -> [[i32; 4]; 3] {
    let cx = r[0] + r[2] / 2;
    let cy = r[1] + r[3] / 2;
    let width = (r[2] * 3 / 4).max(2);
    let height = (r[3] / 10).max(2);
    let step = (r[3] / 3).max(height + 1);
    std::array::from_fn(|row| {
        let bar_width = width - row as i32 * width / 5;
        [
            cx - bar_width / 2,
            cy + (row as i32 - 1) * step - height / 2,
            bar_width,
            height,
        ]
    })
}

fn neo_missing_art(out: &mut Vec<SpriteInstance>, r: [i32; 4], pal: &NeoPalette) {
    for bar in neo_missing_art_bars(r) {
        filled(out, bar, pal.missing_art, 0.55);
    }
}

#[allow(clippy::too_many_arguments)]
fn neo_picture(
    out: &mut Vec<SpriteInstance>,
    fills: &mut Vec<SpriteInstance>,
    atlas: Option<&crate::render::sidebar_cameo_atlas::SidebarCameoAtlas>,
    rect: [i32; 4],
    ty: &LoadoutType,
    shade: f32,
    pal: &NeoPalette,
) {
    if let Some(entry) = atlas.and_then(|atlas| atlas.cameo(&ty.id, false)) {
        // Keep the whole cameo and its native proportions inside the card.
        if let Some((uv_origin, uv_size, aspect)) = cameo_full_uv(entry) {
            let rect_aspect = rect[2] as f32 / rect[3].max(1) as f32;
            let (w, h) = if aspect > rect_aspect {
                (rect[2] as f32, rect[2] as f32 / aspect)
            } else {
                (rect[3] as f32 * aspect, rect[3] as f32)
            };
            out.push(quad(
                [
                    rect[0] as f32 + (rect[2] as f32 - w) / 2.0,
                    rect[1] as f32 + (rect[3] as f32 - h) / 2.0,
                ],
                [w, h],
                (uv_origin, uv_size),
                [shade; 3],
                1.0,
                0.0,
            ));
        } else {
            out.push(quad(
                [rect[0] as f32, rect[1] as f32],
                [rect[2] as f32, rect[3] as f32],
                (entry.uv_origin, entry.uv_size),
                [shade; 3],
                1.0,
                0.0,
            ));
        }
    } else {
        filled(fills, rect, pal.card_top, 1.0);
        neo_missing_art(fills, rect, pal);
    }
}

/// The sub-rectangle of an image that fills `target` without stretching it,
/// center-cropped (the 4:3 artwork fills 4:3 and trims the edges on 16:9).
fn cover_uv(image: ChromeAtlasEntry, target: [i32; 2]) -> ([f32; 2], [f32; 2]) {
    let (image_w, image_h) = image.native_size();
    let image_w = image_w.max(1) as f32;
    let image_h = image_h.max(1) as f32;
    let image_aspect = image_w / image_h;
    let target_aspect = target[0].max(1) as f32 / target[1].max(1) as f32;
    let (u, v, uw, vh) = if target_aspect > image_aspect {
        let visible_h = image_w / target_aspect;
        (
            0.0,
            (image_h - visible_h) / (2.0 * image_h),
            1.0,
            visible_h / image_h,
        )
    } else {
        let visible_w = image_h * target_aspect;
        (
            (image_w - visible_w) / (2.0 * image_w),
            0.0,
            visible_w / image_w,
            1.0,
        )
    };
    let [ox, oy] = image.uv_origin;
    let [sw, sh] = image.uv_size;
    ([ox + u * sw, oy + v * sh], [uw * sw, vh * sh])
}

/// The hangar's width in Sidebar style, its own list frame cut away.
fn cut_hangar_width(layout: &DropshipScreenLayout, hangar: [i32; 2]) -> i32 {
    (layout.cameo_origin[0] - 12).clamp(0, hangar[0])
}

/// `size` scaled to the largest place inside `rect` that keeps its shape,
/// centred there.
fn fitted(rect: [i32; 4], size: [f32; 2]) -> [i32; 4] {
    let k = (rect[2] as f32 / size[0].max(1.0)).min(rect[3] as f32 / size[1].max(1.0));
    let [w, h] = size.map(|side| ((side * k).round() as i32).max(1));
    [
        rect[0] + (rect[2] - w) / 2,
        rect[1] + (rect[3] - h) / 2,
        w,
        h,
    ]
}

/// `[General] DropshipType=Modern`: the full-window dark-glass hangar,
/// framed fleet bays, large unit catalog and command bar. The same draft,
/// hit testing, drag/drop, tooltip, countdown and online status as the native
/// screen; only the presentation and its fitted layout are different.
fn render_remastered(
    state: &mut crate::app::AppState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    size: [i32; 2],
    cursor_frame: Option<usize>,
) {
    use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
    use crate::app::frontend::skirmish_shell_render::gui_paint;
    use crate::sim::dropship_loadout::SlotOrigin;
    use crate::ui::shell::pause_menu::PauseMenuButtonState;
    let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    let renderer = &state.renderer;
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    if let Some(screen) = state.match_state.dropship_screen.as_mut()
        && screen.remastered_art.is_none()
    {
        screen.remastered_art = load_remastered_backdrop(renderer, screen.theme);
    }
    let Some(screen) = state.match_state.dropship_screen.as_ref() else {
        return;
    };
    let pal = NeoPalette::for_theme(screen.theme);
    let pal = &pal;
    let n = usize::from(screen.draft.dropships());
    let lay = RemasteredLayout::new(size, n);
    let u = lay.scale;
    let runtime = state.match_state.sim_runtime.runtime();
    let rules = runtime.map(|runtime| &runtime.resources.rules);
    let keys = runtime.map(|runtime| runtime.simulation.session().dropship_loadouts());
    let cameo_atlas = state
        .match_state
        .match_presentation
        .atlases()
        .sidebar_cameo_atlas();
    let strings = &state.strings;
    let mut backdrop = Vec::new();
    let mut solids = Vec::new();
    let mut cameos = Vec::new();
    let mut texts = Vec::new();
    let mut overlay = Vec::new();
    let mut drag_cameo = Vec::new();
    let mut tip_box = Vec::new();
    let mut tip_texts = Vec::new();

    // Full-window backdrop scene. Remastered uses the chosen look's original
    // high-resolution 4:3 illustration, fitted without stretching; the native
    // screen art remains the fallback when it cannot load. The browser build
    // shows the look's plain colour instead, as while the file is on its way.
    let mut uses_remastered_backdrop = false;
    if let Some(art) = &screen.remastered_art {
        let (uv_origin, uv_size) = cover_uv(art.image, size);
        backdrop.push(quad(
            [0.0, 0.0],
            [size[0] as f32, size[1] as f32],
            (uv_origin, uv_size),
            pal.backdrop_tint,
            1.0,
            0.0,
        ));
        uses_remastered_backdrop = true;
    } else if let Some(art) = &screen.art {
        let bg = art.background;
        backdrop.push(quad(
            [0.0, 0.0],
            [size[0] as f32, size[1] as f32],
            (bg.uv_origin, bg.uv_size),
            pal.backdrop_tint,
            1.0,
            0.0,
        ));
    } else {
        filled(&mut solids, [0, 0, size[0], size[1]], pal.deep, 1.0);
    }
    if uses_remastered_backdrop {
        // Colour wash over the chosen scene's art; Hangar keeps its original
        // grading (both stops transparent).
        neo_gradient(
            &mut solids,
            [0, 0, size[0], size[1]],
            pal.wash_top,
            pal.wash_bottom,
            24,
        );
    }
    filled(
        &mut solids,
        [0, 0, size[0], size[1]],
        pal.deep,
        if uses_remastered_backdrop { 0.10 } else { 0.24 },
    );
    let top_h = ((150.0 * u).round() as i32).max(1);
    neo_gradient(
        &mut solids,
        [0, 0, size[0], top_h],
        [pal.shade[0], pal.shade[1], pal.shade[2], 0.66],
        [pal.shade[0], pal.shade[1], pal.shade[2], 0.0],
        24,
    );
    let bottom_h = ((190.0 * u).round() as i32).max(1);
    neo_gradient(
        &mut solids,
        [0, size[1] - bottom_h, size[0], bottom_h],
        [pal.shade[0], pal.shade[1], pal.shade[2], 0.0],
        [pal.shade[0], pal.shade[1], pal.shade[2], 0.82],
        24,
    );
    let side_w = ((190.0 * u).round() as i32).max(1);
    neo_hgradient(
        &mut solids,
        [0, 0, side_w, size[1]],
        [pal.shade[0], pal.shade[1], pal.shade[2], 0.46],
        [pal.shade[0], pal.shade[1], pal.shade[2], 0.0],
        20,
    );
    neo_hgradient(
        &mut solids,
        [size[0] - side_w, 0, side_w, size[1]],
        [pal.shade[0], pal.shade[1], pal.shade[2], 0.0],
        [pal.shade[0], pal.shade[1], pal.shade[2], 0.46],
        20,
    );

    // Header: themed beveled plate, accent underline, wing crest and fleet pips.
    let head = lay.header;
    let hp = ((u).round() as i32).max(1);
    let hi = ((2.0 * u).round() as i32).max(2);
    filled(
        &mut solids,
        [
            head[0] + (3.0 * u) as i32,
            head[1] + (4.0 * u) as i32,
            head[2],
            head[3],
        ],
        [0.0; 3],
        0.48,
    );
    neo_gradient(
        &mut solids,
        head,
        [
            pal.header_edge_top[0],
            pal.header_edge_top[1],
            pal.header_edge_top[2],
            1.0,
        ],
        [
            pal.header_edge_bottom[0],
            pal.header_edge_bottom[1],
            pal.header_edge_bottom[2],
            1.0,
        ],
        12,
    );
    let head_inner = [
        head[0] + hi,
        head[1] + hi,
        head[2] - 2 * hi,
        head[3] - 2 * hi,
    ];
    neo_gradient(
        &mut solids,
        head_inner,
        [
            pal.header_top[0],
            pal.header_top[1],
            pal.header_top[2],
            0.98,
        ],
        [
            pal.header_bottom[0],
            pal.header_bottom[1],
            pal.header_bottom[2],
            0.98,
        ],
        18,
    );
    filled(
        &mut solids,
        [head_inner[0], head_inner[1], head_inner[2], hp.max(1)],
        pal.header_shine,
        0.75,
    );
    filled(
        &mut solids,
        [
            head[0],
            head[1] + head[3] - (2.0 * u) as i32,
            head[2],
            ((2.0 * u).round() as i32).max(1),
        ],
        pal.accent,
        0.95,
    );
    // Wing crest tile.
    let tile_s = ((44.0 * u).round() as i32).max(24);
    let tile = [
        head[0] + (14.0 * u).round() as i32,
        head[1] + (10.0 * u).round() as i32,
        tile_s,
        tile_s,
    ];
    filled(
        &mut solids,
        [
            tile[0] - hp,
            tile[1] - hp,
            tile[2] + hp * 2,
            tile[3] + hp * 2,
        ],
        pal.accent,
        0.9,
    );
    neo_gradient(
        &mut solids,
        tile,
        [pal.crest_top[0], pal.crest_top[1], pal.crest_top[2], 1.0],
        [
            pal.crest_bottom[0],
            pal.crest_bottom[1],
            pal.crest_bottom[2],
            1.0,
        ],
        8,
    );
    outline(&mut solids, tile, pal.crest_border);
    let cx = tile[0] + tile[2] / 2;
    let cy = tile[1] + tile[3] / 2;
    let core_w = ((6.0 * u).round() as i32).max(3);
    let core_h = ((25.0 * u).round() as i32).max(10);
    filled(
        &mut solids,
        [cx - core_w / 2, cy - core_h / 2, core_w, core_h],
        pal.steel_hi,
        0.98,
    );
    for row in 0..4 {
        let len = ((20.0 - 3.0 * row as f32) * u).round() as i32;
        let y = cy + ((-12.0 + 6.0 * row as f32) * u).round() as i32;
        let thickness = ((4.0 * u).round() as i32).max(2);
        let alpha = 0.96 - row as f32 * 0.10;
        filled(
            &mut solids,
            [cx - core_w / 2 - 2 - len, y, len, thickness],
            pal.steel_hi,
            alpha,
        );
        filled(
            &mut solids,
            [cx + core_w / 2 + 2, y, len, thickness],
            pal.steel_hi,
            alpha,
        );
    }
    filled(
        &mut solids,
        [
            cx - (3.0 * u) as i32,
            cy - (3.0 * u) as i32,
            (6.0 * u) as i32,
            (6.0 * u) as i32,
        ],
        pal.accent_hi,
        0.95,
    );
    // Gold leaf under the title and fleet strength pips at the right.
    let title = crate::i18n::tr("VERA:DropshipLoadouts").to_uppercase();
    let pip_w = ((20.0 * u).round() as i32).max(10);
    let pip_gap = ((7.0 * u).round() as i32).max(4);
    let pips_total = pip_w * 3 + pip_gap * 2;
    let pip_x = head[0] + head[2] - pips_total - (20.0 * u).round() as i32;
    let title_x = head[0] + (74.0 * u).round() as i32;
    let title_y = head[1] + (14.0 * u).round() as i32;
    let title_scale = neo_fit_scale(
        renderer,
        &title,
        2.0 * u,
        pip_x - title_x - (14.0 * u).round() as i32,
        TextWeight::Bold,
    );
    let title_sh = ((2.0 * u).round() as i32).max(1);
    neo_text_weighted(
        &mut texts,
        renderer,
        &title,
        title_x + title_sh,
        title_y + title_sh,
        title_scale,
        [0.0, 0.02, 0.05],
        TextWeight::Bold,
    );
    neo_text_weighted(
        &mut texts,
        renderer,
        &title,
        title_x,
        title_y,
        title_scale,
        pal.text,
        TextWeight::Bold,
    );
    let title_rule_y =
        title_y + (renderer.bit_font.cell_height() * title_scale).round() as i32 + (3.0 * u) as i32;
    if title_rule_y < head[1] + head[3] - (6.0 * u) as i32 {
        neo_hgradient(
            &mut solids,
            [
                title_x,
                title_rule_y,
                ((270.0 * u).round() as i32).min(head[2] / 2),
                ((u).round() as i32).max(1),
            ],
            [pal.focus[0], pal.focus[1], pal.focus[2], 0.9],
            [
                pal.focus[0] * 0.45,
                pal.focus[1] * 0.45,
                pal.focus[2] * 0.45,
                0.0,
            ],
            12,
        );
    }
    let pip_h = ((5.0 * u).round() as i32).max(3);
    let pip_y = head[1] + head[3] / 2 - pip_h / 2;
    for i in 0..3usize {
        let r = [pip_x + i as i32 * (pip_w + pip_gap), pip_y, pip_w, pip_h];
        if i < n {
            filled(&mut solids, r, pal.accent, 0.98);
            filled(
                &mut solids,
                [r[0] + 1, r[1] + 1, (r[2] - 2).max(1), 1.max(pip_h / 3)],
                pal.accent_hi,
                0.9,
            );
        } else {
            filled(&mut solids, r, pal.pip_off, 0.9);
            neo_border(&mut solids, r, 1, pal.pip_off_border, 0.8);
        }
    }

    // Dropship bays, slot cards and unit labels.
    for group in &lay.groups {
        neo_panel(&mut solids, *group, u, 0.97, pal);
    }
    let hovered_list = screen
        .hovered_cameo
        .filter(|_| screen.drag.is_none())
        .and_then(|i| screen.candidate(i));
    for k in 0..n * SLOTS_PER_DROPSHIP {
        let (Some(card), Some(image)) = (lay.slots.get(k), lay.slot_images.get(k)) else {
            continue;
        };
        let ty = screen.draft.slots().get(k).cloned().flatten();
        neo_card(&mut solids, *card, u, pal);
        let highlight = if let (Some(keys), Some(rules)) = (keys, rules) {
            slot_highlight(
                &screen.draft,
                keys,
                rules,
                k,
                screen.hovered_slot == Some(k),
                screen.drag.as_ref(),
                hovered_list,
            )
        } else {
            None
        };
        if let Some(color) = highlight {
            let alpha = if ty.is_some() { 1.0 } else { 0.46 };
            neo_highlight_frame(&mut solids, *card, color, alpha, u);
        }
        if let Some(ty) = ty {
            let fixed = screen.draft.origin(k) == SlotOrigin::Fixed;
            neo_picture(
                &mut cameos,
                &mut solids,
                cameo_atlas,
                *image,
                &ty,
                if fixed { 0.48 } else { 1.0 },
                pal,
            );
        } else {
            neo_empty_marker(&mut solids, *image, pal);
        }
    }

    // Unit catalog tray.
    let cat = lay.catalog;
    let cp = ((u).round() as i32).max(1);
    neo_panel(&mut solids, cat, u, 0.97, pal);
    // Tech header strip (no locale-dependent caption).
    neo_gradient(
        &mut solids,
        lay.catalog_header,
        [
            pal.catalog_top[0],
            pal.catalog_top[1],
            pal.catalog_top[2],
            0.90,
        ],
        [
            pal.catalog_bottom[0],
            pal.catalog_bottom[1],
            pal.catalog_bottom[2],
            0.90,
        ],
        8,
    );
    outline(&mut solids, lay.catalog_header, pal.catalog_outline);
    let ch_h = lay.catalog_header[3];
    let ch_cx = lay.catalog_header[0] + lay.catalog_header[2] / 2;
    let ch_cy = lay.catalog_header[1] + ch_h / 2;
    filled(
        &mut solids,
        [
            ch_cx - (30.0 * u) as i32,
            ch_cy,
            (60.0 * u) as i32,
            ((u).round() as i32).max(1),
        ],
        pal.focus,
        0.85,
    );
    for side in [-1, 1] {
        for i in 0..3 {
            let w = ((4.0 + i as f32 * 4.0) * u) as i32;
            filled(
                &mut solids,
                [
                    if side < 0 { ch_cx - 38 - w } else { ch_cx + 38 },
                    ch_cy - 5 + i * 4,
                    w,
                    ((2.0 * u).round() as i32).max(1),
                ],
                pal.steel_hi,
                0.85,
            );
        }
    }
    filled(
        &mut solids,
        [
            ch_cx - (3.0 * u) as i32,
            ch_cy - (3.0 * u) as i32,
            (6.0 * u) as i32,
            (6.0 * u) as i32,
        ],
        pal.accent_hi,
        0.95,
    );

    let can_up = screen.top > 0;
    let can_down = screen.top + screen.visible_count() < screen.candidates.len();
    let button_state = |hit: Hit, enabled: bool| -> (bool, bool) {
        let hovered = !screen.committed && contains(lay.up, screen.cursor) && hit == Hit::Up
            || !screen.committed && contains(lay.down, screen.cursor) && hit == Hit::Down;
        (enabled && hovered, enabled && screen.pressed == Some(hit))
    };
    for (r, hit, up, enabled) in [
        (lay.up, Hit::Up, true, can_up),
        (lay.down, Hit::Down, false, can_down),
    ] {
        let (hovered, pressed) = button_state(hit, enabled);
        let (top, bottom) = if pressed {
            (pal.scroll_press_top, pal.scroll_press_bottom)
        } else if hovered {
            (pal.scroll_hover_top, pal.scroll_hover_bottom)
        } else {
            (pal.scroll_top, pal.scroll_bottom)
        };
        neo_gradient(
            &mut solids,
            r,
            [top[0], top[1], top[2], 1.0],
            [bottom[0], bottom[1], bottom[2], 1.0],
            6,
        );
        neo_border(
            &mut solids,
            r,
            cp,
            if hovered { pal.focus } else { pal.steel },
            0.9,
        );
        neo_chevron(
            &mut solids,
            r,
            up,
            u,
            if enabled {
                if hovered { pal.focus } else { pal.steel_hi }
            } else {
                pal.scroll_disabled
            },
            if enabled { 0.95 } else { 0.55 },
        );
    }
    // Rail and proportional thumb.
    filled(&mut solids, lay.rail, pal.rail_bg, 0.95);
    neo_border(&mut solids, lay.rail, 1, pal.rail_border, 0.85);
    let total = screen.candidates.len().max(1);
    if total > screen.visible_count() {
        let max_top = total - screen.visible_count();
        let frac = screen.top.min(max_top) as f32 / max_top as f32;
        let thumb_h = ((lay.rail[3] as f32 * screen.visible_count() as f32 / total as f32)
            .max(44.0 * u))
        .round() as i32;
        let thumb_h = thumb_h.min(lay.rail[3]);
        let travel = (lay.rail[3] - thumb_h).max(0);
        let ty = lay.rail[1] + (travel as f32 * frac).round() as i32;
        let thumb = [
            lay.rail[0] - (2.0 * u) as i32,
            ty,
            lay.rail[2] + (4.0 * u) as i32,
            thumb_h,
        ];
        neo_gradient(
            &mut solids,
            thumb,
            [pal.thumb_top[0], pal.thumb_top[1], pal.thumb_top[2], 0.98],
            [
                pal.thumb_bottom[0],
                pal.thumb_bottom[1],
                pal.thumb_bottom[2],
                0.98,
            ],
            6,
        );
        outline(&mut solids, thumb, pal.thumb_outline);
    } else {
        let thumb = [
            lay.rail[0] - (2.0 * u) as i32,
            lay.rail[1],
            lay.rail[2] + (4.0 * u) as i32,
            lay.rail[3],
        ];
        filled(&mut solids, thumb, pal.rail_static, 0.9);
    }

    for i in 0..8 {
        let (Some(card), Some(image)) = (lay.catalog_cards.get(i), lay.catalog_images.get(i))
        else {
            continue;
        };
        neo_card(&mut solids, *card, u, pal);
        let Some(ty) = screen.candidate(i) else {
            neo_empty_marker(&mut solids, *image, pal);
            continue;
        };
        if let (Some(keys), Some(rules)) = (keys, rules)
            && let Some(color) = cameo_highlight(
                &screen.draft,
                keys,
                rules,
                ty,
                hovered_list == Some(ty) && screen.hovered_cameo == Some(i),
                screen.selected.as_ref() == Some(ty),
            )
        {
            neo_highlight_frame(&mut solids, *card, color, 1.0, u);
        }
        let dim = keys.is_some_and(|keys| !screen.draft.below_maximum(keys, ty));
        neo_picture(
            &mut cameos,
            &mut solids,
            cameo_atlas,
            *image,
            ty,
            if dim { 0.48 } else { 1.0 },
            pal,
        );
    }

    // Command bar: credits, Continue button and status.
    let bar = lay.bottom;
    neo_panel(&mut solids, bar, u, 0.98, pal);
    let separator_x = lay.credits[0] - (14.0 * u).round() as i32;
    filled(
        &mut solids,
        [
            separator_x,
            bar[1] + (16.0 * u) as i32,
            ((u).round() as i32).max(1),
            bar[3] - (32.0 * u) as i32,
        ],
        pal.steel,
        0.45,
    );
    let credits = dropship_text(strings, "TXT_DROPSHIP_CREDITS", "VERA:DropshipCredits")
        .replace("%d", &screen.draft.money().to_string());
    let credit_scale = neo_fit_scale(
        renderer,
        &credits,
        1.6 * u,
        lay.credits[2],
        TextWeight::Bold,
    );
    let credit_w = renderer
        .bit_font
        .text_width_weighted(&credits, TextWeight::Bold) as f32
        * credit_scale;
    let credit_x = (lay.credits[0] as f32 + lay.credits[2] as f32 - credit_w).round() as i32;
    let credit_h = renderer.bit_font.cell_height() * credit_scale;
    let credit_y =
        (lay.credits[1] as f32 + (lay.credits[3] as f32 - credit_h) / 2.0).round() as i32;
    let credit_sh = ((u).round() as i32).max(1);
    neo_text_weighted(
        &mut texts,
        renderer,
        &credits,
        credit_x + credit_sh,
        credit_y + credit_sh,
        credit_scale,
        [0.0, 0.015, 0.03],
        TextWeight::Bold,
    );
    neo_text_weighted(
        &mut texts,
        renderer,
        &credits,
        credit_x,
        credit_y,
        credit_scale,
        pal.accent_hi,
        TextWeight::Bold,
    );

    let cr = lay.continue_button;
    let hovered_continue = !screen.committed && contains(lay.continue_hit, screen.cursor);
    let pressed_continue = screen.pressed == Some(Hit::Continue);
    let disabled_continue = screen.committed;
    // The pause menu's button (SIDEBTTN) in the art of the player's side, as
    // large as the plate allows; the plate itself only stands in for it.
    let side_button = crate::app::presentation::sidebar_render::current_sidebar_chrome_parts(
        &state.match_state.sim_runtime,
        &state.match_state.match_presentation,
        rules,
    )
    .and_then(|atlas| {
        let frame = gui_paint::button_frame(PauseMenuButtonState {
            enabled: !disabled_continue,
            pressed: pressed_continue,
            highlighted: hovered_continue,
        });
        let buttons = &atlas.in_game_shell.buttons;
        Some((atlas, buttons[frame].or(buttons[0])?))
    });
    let cb = ((3.0 * u).round() as i32).max(2);
    let mut cr_inner = [cr[0] + cb, cr[1] + cb, cr[2] - 2 * cb, cr[3] - 2 * cb];
    let mut continue_rgb = if disabled_continue {
        pal.muted
    } else {
        pal.text
    };
    let mut side_buttons = Vec::new();
    if let Some((_, entry)) = side_button {
        let at = fitted(cr, entry.pixel_size);
        side_buttons.push(quad(
            [at[0] as f32, at[1] as f32],
            [at[2] as f32, at[3] as f32],
            (entry.uv_origin, entry.uv_size),
            [1.0; 3],
            1.0,
            0.0,
        ));
        // The caption's native place, moved with a press as the menu does.
        let k = at[2] as f32 / entry.pixel_size[0].max(1.0);
        let press = if pressed_continue { k } else { 0.0 };
        cr_inner = [
            at[0] + (2.0 * press).round() as i32,
            at[1] + (4.0 * press).round() as i32,
            at[2],
            at[3] - (4.0 * press).round() as i32,
        ];
        continue_rgb = gui_paint::button_text_rgb(
            crate::app::presentation::sidebar_render::current_sidebar_theme_parts(
                &state.match_state.sim_runtime,
                &state.match_state.match_presentation,
                rules,
            ),
            !disabled_continue && !hovered_continue,
        );
    } else {
        filled(
            &mut solids,
            [
                cr[0] + (3.0 * u) as i32,
                cr[1] + (4.0 * u) as i32,
                cr[2],
                cr[3],
            ],
            [0.0; 3],
            0.55,
        );
        let outer_top = if hovered_continue && !disabled_continue {
            pal.accent_hi
        } else {
            pal.accent
        };
        let outer_bottom = [
            pal.accent[0] * 0.43,
            pal.accent[1] * 0.38,
            pal.accent[2] * 0.22,
            1.0,
        ];
        neo_gradient(
            &mut solids,
            cr,
            [outer_top[0], outer_top[1], outer_top[2], 1.0],
            outer_bottom,
            8,
        );
        let (blue_top, blue_bottom) = if disabled_continue {
            (
                [
                    pal.button_disabled_top[0],
                    pal.button_disabled_top[1],
                    pal.button_disabled_top[2],
                    0.98,
                ],
                [
                    pal.button_disabled_bottom[0],
                    pal.button_disabled_bottom[1],
                    pal.button_disabled_bottom[2],
                    0.98,
                ],
            )
        } else if pressed_continue {
            (
                [
                    pal.button_press_top[0],
                    pal.button_press_top[1],
                    pal.button_press_top[2],
                    0.98,
                ],
                [
                    pal.button_press_bottom[0],
                    pal.button_press_bottom[1],
                    pal.button_press_bottom[2],
                    0.98,
                ],
            )
        } else if hovered_continue {
            (
                [
                    pal.button_hover_top[0],
                    pal.button_hover_top[1],
                    pal.button_hover_top[2],
                    0.98,
                ],
                [
                    pal.button_hover_bottom[0],
                    pal.button_hover_bottom[1],
                    pal.button_hover_bottom[2],
                    0.98,
                ],
            )
        } else {
            (
                [
                    pal.button_top[0],
                    pal.button_top[1],
                    pal.button_top[2],
                    0.98,
                ],
                [
                    pal.button_bottom[0],
                    pal.button_bottom[1],
                    pal.button_bottom[2],
                    0.98,
                ],
            )
        };
        neo_gradient(&mut solids, cr_inner, blue_top, blue_bottom, 10);
        filled(
            &mut solids,
            [
                cr_inner[0] + cb,
                cr_inner[1] + cb,
                cr_inner[2] - 2 * cb,
                cb.max(1),
            ],
            pal.button_shine,
            if disabled_continue { 0.20 } else { 0.65 },
        );
        neo_border(&mut solids, cr, 1, pal.button_rim, 0.85);
    }
    let continue_label = dropship_text(strings, "TXT_DROPSHIP_CONTINUE", "VERA:DropshipContinue");
    let continue_scale = neo_fit_scale(
        renderer,
        &continue_label,
        1.65 * u,
        cr_inner[2] - (16.0 * u) as i32,
        TextWeight::Bold,
    );
    let continue_h = renderer.bit_font.cell_height() * continue_scale;
    let continue_y = (cr_inner[1] as f32 + (cr_inner[3] as f32 - continue_h) / 2.0).round() as i32;
    let cont_sh = ((2.0 * u).round() as i32).max(1);
    // The dark caption of a lit or locked side button has no shadow, as in the
    // pause menu: it would smear.
    if side_button.is_none() || !(hovered_continue || disabled_continue) {
        neo_text_centered(
            &mut texts,
            renderer,
            &continue_label,
            cr_inner[0] + cr_inner[2] / 2 + cont_sh,
            continue_y + cont_sh,
            continue_scale,
            [0.0, 0.015, 0.04],
            TextWeight::Bold,
        );
    }
    neo_text_centered(
        &mut texts,
        renderer,
        &continue_label,
        cr_inner[0] + cr_inner[2] / 2,
        continue_y,
        continue_scale,
        continue_rgb,
        TextWeight::Bold,
    );

    let hint = dropship_text(
        strings,
        "TXT_DROPSHIP_START_MISSION",
        "VERA:DropshipPressSpace",
    );
    let hint_scale = neo_fit_scale(renderer, &hint, 1.0 * u, lay.hint[2], TextWeight::Regular);
    let hint_y = lay.hint[1]
        + (lay.hint[3] - (renderer.bit_font.cell_height() * hint_scale).round() as i32) / 2;
    if !disabled_continue {
        neo_text_centered(
            &mut texts,
            renderer,
            &hint,
            lay.hint[0] + lay.hint[2] / 2,
            hint_y,
            hint_scale,
            if hovered_continue {
                pal.accent_hi
            } else {
                pal.accent
            },
            TextWeight::Regular,
        );
    }

    let edit_status = screen
        .edit_status
        .as_ref()
        .filter(|_| now < screen.edit_status_until_ms)
        .cloned();
    let status_parts: Option<(String, [f32; 3], bool)> = edit_status
        .map(|text| (text, pal.accent_hi, false))
        .or_else(|| {
            let (text, starting) = status_line(&state.match_state)?;
            let color = if starting { pal.accent_hi } else { pal.focus };
            Some((text, color, starting))
        });
    if let Some((status, color, starting)) = status_parts {
        let sr = lay.status;
        filled(&mut solids, sr, pal.status_bg, 0.55);
        outline(&mut solids, sr, pal.status_outline);
        filled(
            &mut solids,
            [sr[0], sr[1], ((3.0 * u).round() as i32).max(2), sr[3]],
            color,
            0.95,
        );
        let base = if starting { 1.45 * u } else { 1.2 * u };
        let max_w = sr[2] - (20.0 * u) as i32;
        let scale = neo_fit_scale(renderer, &status, base, max_w, TextWeight::Bold);
        let th = renderer.bit_font.cell_height() * scale;
        let ty = (sr[1] as f32 + (sr[3] as f32 - th) / 2.0).round() as i32;
        let tx = sr[0] + (12.0 * u).round() as i32;
        neo_text_weighted(
            &mut texts,
            renderer,
            &status,
            tx + 1,
            ty + 1,
            scale,
            [0.0, 0.01, 0.025],
            TextWeight::Bold,
        );
        neo_text_weighted(
            &mut texts,
            renderer,
            &status,
            tx,
            ty,
            scale,
            color,
            TextWeight::Bold,
        );
    } else {
        // A quiet decorative rule when there is no wait to show.
        let sr = lay.status;
        let mid = sr[1] + sr[3] / 2;
        neo_hgradient(
            &mut solids,
            [
                sr[0],
                mid,
                sr[2] - (220.0 * u) as i32,
                1.max((u / 2.0).round() as i32),
            ],
            [pal.focus[0], pal.focus[1], pal.focus[2], 0.50],
            [
                pal.focus[0] * 0.55,
                pal.focus[1] * 0.55,
                pal.focus[2] * 0.55,
                0.0,
            ],
            14,
        );
        filled(
            &mut solids,
            [
                sr[0],
                mid - (3.0 * u) as i32,
                (6.0 * u) as i32,
                (6.0 * u) as i32,
            ],
            pal.accent,
            0.85,
        );
    }

    if state.match_state.session_mode().is_network() {
        let players = crate::app::dropship_overlay::players(&state.match_state, strings);
        let line_scale = 0.88 * u;
        let line_h = renderer.bit_font.cell_height() * line_scale + (3.0 * u);
        let list_x = lay.bottom[0] + (18.0 * u).round() as i32;
        let first = lay.bottom[1] as f32 - line_h * players.len() as f32 - (5.0 * u);
        let max_w = players
            .iter()
            .map(|player| {
                renderer
                    .bit_font
                    .text_width_weighted(&player.ready_line(), TextWeight::Bold)
                    as f32
                    * line_scale
            })
            .fold(0.0_f32, f32::max) as i32;
        if !players.is_empty() {
            filled(
                &mut solids,
                [
                    list_x - (4.0 * u) as i32,
                    (first - (3.0 * u)).round() as i32,
                    max_w + (12.0 * u) as i32,
                    (line_h * players.len() as f32 + (6.0 * u)).round() as i32,
                ],
                [0.0, 0.0, 0.0],
                0.55,
            );
        }
        for (row, player) in players.iter().enumerate() {
            let y = (first + line_h * row as f32).round() as i32;
            neo_text_weighted(
                &mut texts,
                renderer,
                &player.ready_line(),
                list_x,
                y,
                line_scale,
                if player.ready {
                    [0.40, 0.95, 0.58]
                } else {
                    pal.text
                },
                TextWeight::Bold,
            );
        }
    }

    // Dragged unit follows the cursor on a coloured frame.
    if let Some(drag) = screen.drag.as_ref().filter(|drag| drag.active) {
        let w = ((60.0 * u).round() as i32).max(40);
        let h = ((48.0 * u).round() as i32).max(32);
        let rect = [screen.cursor[0] - w / 2, screen.cursor[1] - h / 2, w, h];
        let color = if matches!(drag.source, DragSource::Slot(_)) && lay.over_list(screen.cursor) {
            RED
        } else {
            BLUE
        };
        neo_highlight_frame(&mut overlay, rect, color, 1.0, u);
        neo_picture(
            &mut drag_cameo,
            &mut overlay,
            cameo_atlas,
            rect,
            &drag.ty,
            0.5,
            pal,
        );
    }
    let hovered = hovered_list.cloned().or_else(|| {
        screen
            .hovered_slot
            .and_then(|k| screen.draft.slots().get(k).cloned().flatten())
    });
    if screen.drag.as_ref().is_none_or(|drag| !drag.active)
        && let (Some(ty), Some(keys), Some(rules)) = (hovered, keys, rules)
    {
        tooltip(
            &mut tip_box,
            &mut tip_texts,
            renderer,
            strings,
            screen,
            keys,
            rules,
            &ty,
            screen.hovered_slot.is_some(),
            [0, 0, size[0], size[1]],
        );
    }

    let mut draws = Vec::new();
    if uses_remastered_backdrop {
        if let Some(art) = &screen.remastered_art {
            draws.push(TexturedDraw {
                texture: &art.texture,
                instances: backdrop,
            });
        }
    } else if let Some(art) = &screen.art {
        draws.push(TexturedDraw {
            texture: &art.texture,
            instances: backdrop,
        });
    }
    draws.push(TexturedDraw {
        texture: renderer.status_screen_fill(),
        instances: solids,
    });
    if let Some((atlas, _)) = side_button {
        draws.push(TexturedDraw {
            texture: &atlas.texture,
            instances: side_buttons,
        });
    }
    if let Some(atlas) = cameo_atlas {
        draws.push(TexturedDraw {
            texture: &atlas.texture,
            instances: cameos,
        });
    }
    draws.push(TexturedDraw {
        texture: renderer.bit_font.atlas(),
        instances: texts,
    });
    draws.push(TexturedDraw {
        texture: renderer.status_screen_fill(),
        instances: overlay,
    });
    if let Some(atlas) = cameo_atlas {
        draws.push(TexturedDraw {
            texture: &atlas.texture,
            instances: drag_cameo,
        });
    }
    draws.push(TexturedDraw {
        texture: renderer.status_screen_fill(),
        instances: tip_box,
    });
    draws.push(TexturedDraw {
        texture: renderer.bit_font.atlas(),
        instances: tip_texts,
    });
    if let Some(index) = cursor_frame
        && let Some(cursor) = state.match_state.match_presentation.shell_cursor()
        && let Some(sequence) = cursor.get(crate::app::types::CursorId::Default)
    {
        if let (Some(frame), Some(first)) = (sequence.frames.get(index), sequence.frames.first()) {
            let instance = SpriteInstance {
                position: [
                    state.match_state.input.cursor_x() - sequence.hotspot[0],
                    state.match_state.input.cursor_y() - sequence.hotspot[1],
                ],
                size: [frame.width, frame.height],
                uv_origin: [0.0; 2],
                uv_size: [1.0; 2],
                depth: 0.0,
                tint: [1.0; 3],
                alpha: 1.0,
                ..Default::default()
            };
            draws.push(TexturedDraw {
                texture: &first.texture,
                instances: vec![instance],
            });
        }
    }
    let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
    encode_sprite_pass(
        &renderer.gpu,
        &renderer.batch_renderer,
        encoder,
        (&view, renderer.depth_target.view()),
        "Dropship loadout",
        &draws,
    );
}

/// The page's cursor frame (ShowCursor at the Ares 0x4B769B hook): `None`
/// when the window system takes the shell image instead.
fn page_cursor_frame(state: &mut crate::app::AppState) -> Option<usize> {
    if !state.platform.owns_pointer() {
        return None;
    }
    let match_state = &mut state.match_state;
    let sequence = match_state
        .match_presentation
        .shell_cursor()?
        .get(crate::app::types::CursorId::Default)?;
    if crate::app::input::hardware_cursor::takes_shell_cursor(
        &state.platform,
        &state.renderer,
        state.frontend.chrome.screen(),
        &match_state.input,
    ) {
        return None;
    }
    match_state
        .input
        .software_cursor_frame_index(crate::app::types::CursorId::Default, sequence)
}

/// One sidebar chrome piece at `at`, at its own size.
fn sidebar_piece(
    entry: crate::render::sidebar_chrome::SidebarChromeEntry,
    at: [i32; 2],
) -> SpriteInstance {
    quad(
        [at[0] as f32, at[1] as f32],
        entry.pixel_size,
        (entry.uv_origin, entry.uv_size),
        [1.0; 3],
        1.0,
        0.0,
    )
}

/// PR 2270's `StringTable::TryFetchString(key, fallback)`: the CSF text when
/// a mod's table has the label, else VERA's own (`fallback`).
fn dropship_text(strings: &crate::app::strings::Strings, key: &str, fallback: &str) -> String {
    strings
        .table()
        .and_then(|table| table.get(key))
        .map_or_else(
            || crate::i18n::tr(fallback),
            |text| text.trim_end().to_owned(),
        )
}

/// One unit picture centred in `rect`, or its ID on a grey cell when it has
/// none. `shade` darkens it (PR 2270's `bf_400 | Darken`): the picture stays
/// opaque, so a highlight behind it shows only around its edges.
#[allow(clippy::too_many_arguments)]
fn picture(
    out: &mut Vec<SpriteInstance>,
    fills: &mut Vec<SpriteInstance>,
    texts: &mut Vec<SpriteInstance>,
    renderer: &crate::app::renderer_state::RendererState,
    atlas: Option<&crate::render::sidebar_cameo_atlas::SidebarCameoAtlas>,
    rect: [i32; 4],
    ty: &LoadoutType,
    shade: f32,
) {
    if let Some(entry) = atlas.and_then(|a| a.cameo(&ty.id, false)) {
        let [w, h] = entry.pixel_size;
        let mut instance = quad(
            [
                rect[0] as f32 + ((rect[2] as f32 - w) / 2.0).round(),
                rect[1] as f32 + ((rect[3] as f32 - h) / 2.0).round(),
            ],
            entry.pixel_size,
            (entry.uv_origin, entry.uv_size),
            [shade; 3],
            1.0,
            0.0,
        );
        instance.depth = 0.0;
        out.push(instance);
    } else {
        filled(fills, rect, [0.22, 0.25, 0.28], 1.0);
        text(texts, renderer, &ty.id, rect[0], rect[1] + 16, YELLOW);
    }
}

/// The frame a looping SHP animation shows `ticks` after the screen
/// opened: one frame per `delay` ticks, then nothing for `pause` ticks.
fn looped(
    frames: &[ChromeAtlasEntry],
    ticks: u64,
    delay: u64,
    pause: u64,
) -> Option<ChromeAtlasEntry> {
    let run = frames.len() as u64 * delay;
    if run == 0 {
        return None;
    }
    let at = ticks % (run + pause.max(delay));
    frames.get((at / delay) as usize).copied()
}

/// PR 2270's `DrawTooltip` for the hovered unit: its name in yellow,
/// "Available: n/max" (only with a maximum; red at none left, yellow at half
/// or less) and "Cost: $n" (from the list: red when unaffordable, yellow
/// below twice the cost), on an opaque black box (PR 2270: 180/255) with a
/// grey frame, 15 pixels below and right of the pointer and kept inside the
/// window.
#[allow(clippy::too_many_arguments)]
fn tooltip(
    boxes: &mut Vec<SpriteInstance>,
    texts: &mut Vec<SpriteInstance>,
    renderer: &crate::app::renderer_state::RendererState,
    strings: &crate::app::strings::Strings,
    screen: &DropshipScreen,
    keys: &crate::sim::dropship_loadout::DropshipLoadouts,
    rules: &crate::rules::ruleset::RuleSet,
    ty: &LoadoutType,
    in_dropship: bool,
    window: [i32; 4],
) {
    let font = &renderer.bit_font;
    let line = font.cell_height() as i32;
    let name = ty
        .object(rules)
        .map(|object| {
            object
                .ui_name
                .as_deref()
                .and_then(|key| strings.table().and_then(|table| table.get(key)))
                .map(str::to_owned)
                .or_else(|| object.name.clone())
                .unwrap_or_else(|| object.id.clone())
        })
        .unwrap_or_else(|| ty.id.clone());
    let maximum = screen.draft.maximum(keys, ty);
    // A fixed unit shows its name only (PR 2270 `isHoveredFixed`).
    let fixed = in_dropship
        && screen.hovered_slot.is_some_and(|k| {
            screen.draft.origin(k) == crate::sim::dropship_loadout::SlotOrigin::Fixed
        });
    let available = (maximum > 0 && !fixed).then(|| {
        let left = maximum - screen.draft.count(keys, ty);
        let color = if left == 0 {
            RED
        } else if left * 2 <= maximum {
            [1.0, 1.0, 0.0]
        } else {
            [1.0; 3]
        };
        (
            dropship_text(strings, "TXT_DROPSHIP_AVAILABLE", "VERA:DropshipAvailable"),
            format!(" {left}/{maximum}"),
            color,
        )
    });
    let cost = screen.draft.price(ty, rules);
    let money = screen.draft.money();
    let cost_color = if in_dropship {
        [1.0; 3]
    } else if money < cost {
        RED
    } else if money < cost * 2 {
        [1.0, 1.0, 0.0]
    } else {
        [1.0; 3]
    };
    let cost_line = (!fixed).then(|| {
        (
            dropship_text(strings, "TXT_DROPSHIP_COST", "VERA:DropshipCost"),
            format!(" ${}", cost.abs()),
            cost_color,
        )
    });
    // Phobos `UIDescription`, light grey under a small gap (the GIF's trait
    // list comes from a mod's descriptions).
    let description: Vec<String> = ty
        .object(rules)
        .and_then(|object| object.ui_description.as_deref())
        .map(|key| {
            strings
                .table()
                .and_then(|table| table.get(key))
                .map_or_else(|| key.to_owned(), str::to_owned)
        })
        .map(|text| text.split('\n').map(str::to_owned).collect())
        .unwrap_or_default();
    let mut width = font.text_width(&name) as i32;
    let mut height = line;
    for text in &description {
        width = width.max(font.text_width(text) as i32);
        height += line;
    }
    if !description.is_empty() {
        height += 4;
    }
    for (label, value, _) in available.iter().chain(cost_line.iter()) {
        width = width.max((font.text_width(label) + font.text_width(value)) as i32);
        height += line + 2;
    }
    let padding = 5;
    let [w, h] = [width + padding * 2, height + padding * 2];
    let mut x = screen.cursor[0] + 15;
    let mut y = screen.cursor[1] + 15;
    if x + w > window[0] + window[2] {
        x = screen.cursor[0] - w - 5;
    }
    if y + h > window[1] + window[3] {
        y = window[1] + window[3] - h - 5;
    }
    x = x.max(window[0]);
    y = y.max(window[1]);
    // VERA: an opaque box, where PR 2270 fills 180/255 (hard to read over
    // the art).
    filled(boxes, [x, y, w, h], [0.0; 3], 1.0);
    outline(boxes, [x, y, w, h], [120.0 / 255.0; 3]);
    let mut cy = y + padding;
    text(texts, renderer, &name, x + padding, cy, YELLOW);
    cy += line + 2;
    for (label, value, color) in available.iter().chain(cost_line.iter()) {
        text(texts, renderer, label, x + padding, cy, [1.0; 3]);
        let label_width = font.text_width(label) as i32;
        text(
            texts,
            renderer,
            value,
            x + padding + label_width,
            cy,
            *color,
        );
        cy += line + 2;
    }
    if !description.is_empty() {
        cy += 2;
    }
    for value in &description {
        text(texts, renderer, value, x + padding, cy, [200.0 / 255.0; 3]);
        cy += line;
    }
}

fn text(
    out: &mut Vec<SpriteInstance>,
    renderer: &crate::app::renderer_state::RendererState,
    value: &str,
    x: i32,
    y: i32,
    tint: [f32; 3],
) {
    out.extend(
        renderer
            .bit_font
            .build_text(value, x as f32, y as f32, 1.0, 0.0, tint, [0.0; 2]),
    );
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::object_type::ObjectCategory;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::dropship_loadout::DropshipLoadouts;

    #[test]
    fn native_hit_regions_track_cameos_and_ship_slots() {
        let l = DropshipScreenLayout::default();
        let o = [80, 50];
        assert_eq!(
            l.hit([o[0] + 491, o[1] + 25], o, 1, false, 3),
            Some(Hit::Cameo(0))
        );
        assert_eq!(
            l.hit([o[0] + 559, o[1] + 175], o, 1, false, 3),
            Some(Hit::Cameo(7))
        );
        assert_eq!(
            l.hit([o[0] + 53, o[1] + 279], o, 1, false, 3),
            Some(Hit::Slot(10))
        );
        assert_eq!(l.hit([o[0] + 53, o[1] + 279], o, 1, false, 1), None);
    }

    /// A two-dropship screen with E1 (200) and MTNK (700), no art, so the
    /// 640x400 fallback fills a 640x400 window at the origin.
    fn screen(credits: i32) -> (DropshipScreen, DropshipLoadouts, RuleSet) {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n\
             [E1]\nCost=200\nTechLevel=1\n[MTNK]\nCost=700\nTechLevel=1\n",
        ))
        .unwrap();
        let basic = crate::map::basic::parse_basic_section(&IniFile::from_str(
            "[Basic]\nStartingDropships=2\n",
        ));
        let keys = DropshipLoadouts::from_basic(&basic, &rules, &[]);
        let house = InternedId::from_index(1);
        let mut houses = crate::sim::houses::Houses::default();
        houses.register(crate::sim::house_state::HouseState::new(
            house,
            0,
            Some(house),
            true,
            credits,
            10,
        ));
        let candidates = vec![
            LoadoutType {
                category: ObjectCategory::Infantry,
                id: "E1".into(),
            },
            LoadoutType {
                category: ObjectCategory::Vehicle,
                id: "MTNK".into(),
            },
        ];
        let screen = DropshipScreen {
            house,
            candidates,
            draft: keys.draft(&houses, house),
            top: 0,
            hovered_cameo: None,
            hovered_slot: None,
            selected: None,
            cursor: [0, 0],
            pressed: None,
            drag: None,
            sound: None,
            layout: DropshipScreenLayout::default(),
            opened_layout: DropshipScreenLayout::default(),
            edit: None,
            save_requested: false,
            edit_status: None,
            edit_status_until_ms: 0,
            look: Default::default(),
            named_sound: None,
            art: None,
            opened_at_ms: 0,
            green: None,
            committed: false,
            column: None,
            remastered: false,
            theme: DropshipRemasteredTheme::default(),
            remastered_art: None,
            hangar_scale: 1,
            sent: Vec::new(),
            awaiting: 0,
            sent_until: 0,
            edit_button_width: EDIT_BUTTON_WIDTH,
        };
        (screen, keys, rules)
    }

    const SIZE: [i32; 2] = [640, 400];
    /// Picture 0 (E1) and picture 1 (MTNK) in the list.
    const E1: [i32; 2] = [500, 30];
    const MTNK: [i32; 2] = [568, 30];
    /// Dropship 2's third slot (slot 7) and dropship 1's first (slot 0).
    const SLOT_7: [i32; 2] = [60, 265];
    const SLOT_0: [i32; 2] = [60, 75];

    fn ids(screen: &DropshipScreen) -> Vec<Option<&str>> {
        screen
            .draft
            .slots()
            .iter()
            .map(|slot| slot.as_ref().map(|ty| ty.id.as_str()))
            .collect()
    }

    fn stock_sidebar_art() -> SidebarPageArt {
        SidebarPageArt {
            plate: [168, 20],
            row: [168, 50],
            end: [168, 10],
            foot: [168, 33],
            scroll: [34, 24],
        }
    }

    #[test]
    fn a_click_buys_a_drag_places_and_a_slot_click_only_selects() {
        let (mut s, keys, rules) = screen(2000);
        let at = |s: &mut DropshipScreen, p, down| s.pointer(p, SIZE, down, &keys, &rules);
        // A click on a picture buys into the first free slot.
        at(&mut s, E1, Some(true));
        at(&mut s, E1, Some(false));
        assert_eq!(ids(&s)[0], Some("E1"));
        // A drag from the list lands on the slot it is released over.
        at(&mut s, MTNK, Some(true));
        at(&mut s, SLOT_7, None);
        at(&mut s, SLOT_7, Some(false));
        assert_eq!(ids(&s)[7], Some("MTNK"));
        assert_eq!(s.draft.money(), 2000 - 200 - 700);
        // A click on a taken slot selects it and sells nothing (PR 2270).
        at(&mut s, SLOT_0, Some(true));
        at(&mut s, SLOT_0, Some(false));
        assert_eq!(ids(&s)[0], Some("E1"));
        assert_eq!(s.selected.as_ref().map(|ty| ty.id.as_str()), Some("E1"));
    }

    #[test]
    fn committed_picks_are_locked() {
        let (mut s, keys, rules) = screen(2000);
        s.committed = true;
        s.pointer(E1, SIZE, Some(true), &keys, &rules);
        s.pointer(E1, SIZE, Some(false), &keys, &rules);
        assert_eq!(ids(&s)[0], None);
        assert_eq!(s.draft.money(), 2000);
    }

    #[test]
    fn a_unit_in_the_hand_is_sent_in_the_slot_it_came_from() {
        let (mut s, keys, rules) = screen(2000);
        s.draft.add(&keys, &rules, &s.candidates[0].clone());
        s.pointer(SLOT_0, SIZE, Some(true), &keys, &rules);
        s.pointer(SLOT_7, SIZE, None, &keys, &rules);
        assert_eq!(ids(&s)[0], None, "lifted, and refunded until it lands");
        let settled = s.settled(&keys, &rules);
        assert_eq!(record_picks(&settled, &s.candidates), [0]);
        assert_eq!(settled.money(), 2000 - 200);
        // The countdown's end shows what the match took, so a unit still in
        // the hand is back in its slot.
        s.show(settled);
        assert_eq!(ids(&s)[0], Some("E1"));
        assert!(s.drag.is_none());
        s.pointer(SLOT_7, SIZE, Some(false), &keys, &rules);
        assert_eq!(ids(&s)[7], None);
    }

    #[test]
    fn a_press_without_a_release_and_the_menu_leave_no_unit_in_the_hand() {
        let lifted = || {
            let (mut s, keys, rules) = screen(2000);
            s.draft.add(&keys, &rules, &s.candidates[0].clone());
            s.pointer(SLOT_0, SIZE, Some(true), &keys, &rules);
            s.pointer(SLOT_7, SIZE, None, &keys, &rules);
            assert_eq!(ids(&s)[0], None);
            (s, keys, rules)
        };
        // The release was lost with the focus: the next press finds the unit
        // back in its slot.
        let (mut s, keys, rules) = lifted();
        s.pointer(MTNK, SIZE, Some(true), &keys, &rules);
        s.pointer(MTNK, SIZE, Some(false), &keys, &rules);
        assert_eq!(ids(&s)[..2], [Some("E1"), Some("MTNK")]);
        assert_eq!(s.draft.money(), 2000 - 200 - 700);
        // The menu opening over the screen puts the unit back, and the
        // release that follows does nothing.
        let (mut s, keys, rules) = lifted();
        s.cancel_drag(&keys, &rules);
        s.pointer(SLOT_7, SIZE, Some(false), &keys, &rules);
        assert_eq!(ids(&s)[0], Some("E1"));
        assert_eq!(s.draft.picks().count(), 1);
        assert_eq!(s.draft.money(), 2000 - 200);
    }

    #[test]
    fn a_right_click_during_a_press_lifts_the_unit_that_moved_up() {
        let (mut s, keys, rules) = screen(2000);
        s.draft.add(&keys, &rules, &s.candidates[0].clone());
        s.draft.add(&keys, &rules, &s.candidates[1].clone());
        s.pointer(SLOT_0, SIZE, Some(true), &keys, &rules);
        s.right_click(SLOT_0, SIZE, &keys, &rules);
        s.pointer(SLOT_7, SIZE, None, &keys, &rules);
        s.pointer(SLOT_7, SIZE, Some(false), &keys, &rules);
        assert_eq!(ids(&s)[7], Some("MTNK"));
        assert_eq!(s.draft.money(), 2000 - 700);
    }

    #[test]
    fn a_teammates_picks_show_once_the_players_own_have_arrived() {
        let (mut s, keys, rules) = screen(2000);
        let fresh = s.draft.clone();
        let mut both = fresh.clone();
        // This player's own pick is on its way, due by frame 90.
        s.draft.add(&keys, &rules, &s.candidates[0].clone());
        s.sent = record_picks(&s.draft, &s.candidates);
        s.awaiting = 1;
        s.sent_until = 90;
        s.follow_teammates(&fresh, 0, 40, &keys, &rules);
        assert_eq!(ids(&s)[0], Some("E1"));
        // It arrives, with a teammate's: both show, long before frame 90.
        both.add(&keys, &rules, &s.candidates[0].clone());
        both.add(&keys, &rules, &s.candidates[1].clone());
        s.follow_teammates(&both, 1, 41, &keys, &rules);
        assert_eq!(ids(&s)[..2], [Some("E1"), Some("MTNK")]);
        assert_eq!(s.sent, record_picks(&both, &s.candidates));
        // One that never arrived is given up at its frame.
        s.awaiting = 2;
        s.follow_teammates(&fresh, 1, 90, &keys, &rules);
        assert_eq!(ids(&s)[0], Some("E1"));
        s.follow_teammates(&fresh, 1, 91, &keys, &rules);
        assert_eq!(ids(&s)[0], None);
    }

    #[test]
    fn a_teammates_change_leaves_the_unit_in_the_hand() {
        // A unit dragged from the list lands beside the teammate's.
        let (mut s, keys, rules) = screen(2000);
        let mut theirs = s.draft.clone();
        theirs.add(&keys, &rules, &s.candidates[0].clone());
        s.pointer(MTNK, SIZE, Some(true), &keys, &rules);
        s.pointer(SLOT_7, SIZE, None, &keys, &rules);
        s.follow_teammates(&theirs, 0, 1, &keys, &rules);
        s.pointer(SLOT_7, SIZE, Some(false), &keys, &rules);
        assert_eq!(ids(&s)[0], Some("E1"));
        assert_eq!(ids(&s)[7], Some("MTNK"));

        // So does one dragged from a slot, unless the teammate sold it.
        for sold in [false, true] {
            let (mut s, keys, rules) = screen(2000);
            s.draft.add(&keys, &rules, &s.candidates[1].clone());
            s.sent = record_picks(&s.draft, &s.candidates);
            let mut theirs = s.draft.clone();
            theirs.add(&keys, &rules, &s.candidates[0].clone());
            if sold {
                theirs.remove(&keys, &rules, 0);
            }
            s.pointer(SLOT_0, SIZE, Some(true), &keys, &rules);
            s.pointer(SLOT_7, SIZE, None, &keys, &rules);
            s.follow_teammates(&theirs, 0, 1, &keys, &rules);
            s.pointer(SLOT_7, SIZE, Some(false), &keys, &rules);
            let expected = if sold {
                (Some("E1"), None, None)
            } else {
                (None, Some("E1"), Some("MTNK"))
            };
            assert_eq!((ids(&s)[0], ids(&s)[1], ids(&s)[7]), expected);
        }

        // A click on Continue survives a change between press and release.
        let (mut s, keys, rules) = screen(2000);
        let mut theirs = s.draft.clone();
        theirs.add(&keys, &rules, &s.candidates[0].clone());
        let button = s.layout.continue_button;
        let at = [button[0] + button[2] / 2, button[1] + button[3] / 2];
        s.pointer(at, SIZE, Some(true), &keys, &rules);
        s.follow_teammates(&theirs, 0, 1, &keys, &rules);
        assert!(s.pointer(at, SIZE, Some(false), &keys, &rules));
    }

    #[test]
    fn the_screen_tells_how_long_the_loadout_still_waits() {
        let text = |wait: Wait| wait_text(&wait);
        assert_eq!(
            text(Wait::Choosing(Some(42))).as_deref(),
            Some("Choose your units: 42")
        );
        assert_eq!(text(Wait::Choosing(None)), None);
        assert_eq!(text(Wait::Starting(3)).as_deref(), Some("Starting in 3"));
        assert_eq!(text(Wait::Over), None);
    }

    #[test]
    fn a_unit_dragged_back_to_the_list_or_right_clicked_is_sold() {
        let (mut s, keys, rules) = screen(2000);
        s.draft.add(&keys, &rules, &s.candidates[1].clone());
        s.draft.add(&keys, &rules, &s.candidates[0].clone());
        s.pointer(SLOT_0, SIZE, Some(true), &keys, &rules);
        s.pointer(MTNK, SIZE, None, &keys, &rules);
        s.pointer(MTNK, SIZE, Some(false), &keys, &rules);
        // The E1 behind it moves up a slot only on a right click; a drag
        // out leaves the slot empty.
        assert_eq!(ids(&s)[..2], [None, Some("E1")]);
        assert_eq!(s.draft.money(), 2000 - 200);
        s.right_click([126, 75], SIZE, &keys, &rules);
        assert_eq!(s.draft.money(), 2000);
        assert_eq!(s.sound, Some(crate::app::ui_sound::UiSound::Sell));
    }

    #[test]
    fn the_sidebar_column_keeps_classic_slots_and_uses_all_visible_rows() {
        let (mut s, keys, rules) = screen(2000);
        // Stock Allied pieces: a 168-wide plate, 50-high SIDE2 rows with
        // their cells 22 in and 63 apart.
        let art = stock_sidebar_art();
        let spec = crate::ui::sidebar::SidebarChromeLayoutSpec::stock();
        s.column = Some(SidebarColumn::new(art, spec));
        let size = [1024, 768];
        let at =
            |s: &mut DropshipScreen, p: [i32; 2], down| s.pointer(p, size, down, &keys, &rules);
        let column_x = size[0] - 168;
        let mtnk = [
            column_x + spec.cameo_inset_x as i32 + spec.cameo_column_pitch as i32 + 10,
            art.plate[1] + spec.cameo_inset_y as i32 + 10,
        ];
        at(&mut s, mtnk, Some(true));
        at(&mut s, mtnk, Some(false));
        assert_eq!(ids(&s)[0], Some("MTNK"));
        let origin = s.origin(size);
        let slot = [origin[0] + SLOT_0[0], origin[1] + SLOT_0[1]];
        assert_eq!(origin[0], (1024 - 168 - 479) / 2);
        assert_eq!(s.layout.hit(slot, origin, 1, true, 2), Some(Hit::Slot(0)));
        let rows = ((768 - 20 - 10 - 33) / 50).max(4);
        assert_eq!(s.visible_count(), 2 * rows as usize);
        at(&mut s, slot, Some(true));
        at(&mut s, [column_x + 5, 500], None);
        at(&mut s, [column_x + 5, 500], Some(false));
        assert_eq!(ids(&s)[0], None);
        assert_eq!(s.draft.money(), 2000);
        let e1 = [column_x + spec.cameo_inset_x as i32 + 10, mtnk[1]];
        let slot_7 = [origin[0] + SLOT_7[0], origin[1] + SLOT_7[1]];
        at(&mut s, e1, Some(true));
        at(&mut s, slot_7, None);
        at(&mut s, slot_7, Some(false));
        assert_eq!(ids(&s)[7], Some("E1"));
        let hint = s.layout.continue_button;
        let press = [origin[0] + hint[0] + 5, origin[1] + hint[1] + 5];
        at(&mut s, press, Some(true));
        assert!(at(&mut s, press, Some(false)));
        s.committed = true;
        at(&mut s, press, Some(true));
        assert!(!at(&mut s, press, Some(false)));
        let resized = [800, 600];
        s.pointer([0, 0], resized, None, &keys, &rules);
        let first = s.layout.cameo_rect(0);
        assert_eq!(first[0], resized[0] - 168 + spec.cameo_inset_x as i32);
        assert_eq!(s.column.as_ref().unwrap().screen_size, Some(resized));
    }

    #[test]
    fn sidebar_hangar_uses_whole_fit_steps_and_the_look_cap() {
        let (mut s, _, _) = screen(2000);
        let art = stock_sidebar_art();
        let spec = crate::ui::sidebar::SidebarChromeLayoutSpec::stock();
        s.column = Some(SidebarColumn::new(art, spec));
        s.layout_for([1024, 768]);
        assert_eq!(s.hangar_scale, 1);
        s.layout_for([1920, 1080]);
        assert_eq!(s.hangar_scale, 2);
        assert_eq!(s.origin([1920, 1080]), [(1920 - 168 - 479 * 2) / 2, 140]);

        let look = crate::rules::phobos_dropship_loadout::DropshipLoadoutRules::from_ini(
            &IniFile::from_str("[General]\nDropshipHangarScale=1\n"),
        )
        .look("Americans");
        assert_eq!(look.hangar_scale, Some(1));
        let (mut capped, _, _) = screen(2000);
        capped.look = look;
        capped.column = Some(SidebarColumn::new(art, spec));
        capped.layout_for([1920, 1080]);
        assert_eq!(capped.hangar_scale, 1);

        for value in ["Auto", "bogus", "0", "5"] {
            let rules = crate::rules::phobos_dropship_loadout::DropshipLoadoutRules::from_ini(
                &IniFile::from_str(&format!("[General]\nDropshipHangarScale={value}\n")),
            );
            assert_eq!(rules.look("Americans").hangar_scale, None);
        }
    }

    #[test]
    fn scaled_sidebar_slot_click_selects_only_inside_its_scaled_rect() {
        let (mut s, keys, rules) = screen(2000);
        let art = stock_sidebar_art();
        let spec = crate::ui::sidebar::SidebarChromeLayoutSpec::stock();
        s.column = Some(SidebarColumn::new(art, spec));
        let size = [1920, 1080];
        let mtnk = [
            size[0] - 168 + spec.cameo_inset_x as i32 + spec.cameo_column_pitch as i32 + 10,
            art.plate[1] + spec.cameo_inset_y as i32 + 10,
        ];
        s.pointer(mtnk, size, Some(true), &keys, &rules);
        s.pointer(mtnk, size, Some(false), &keys, &rules);
        assert_eq!(ids(&s)[0], Some("MTNK"));
        assert_eq!(s.hangar_scale, 2);

        let origin = s.origin(size);
        let rect = s.layout.slot_rect(2, 0).unwrap();
        let centre = [
            origin[0] + 2 * (rect[0] + rect[2] / 2),
            origin[1] + 2 * (rect[1] + rect[3] / 2),
        ];
        let outside = [origin[0] + 2 * rect[0] - 1, centre[1]];
        assert_eq!(s.layout.hit(outside, origin, 2, true, 2), None);
        let hint_rect = s.layout.continue_button;
        let hint = [
            origin[0] + 2 * (hint_rect[0] + 5),
            origin[1] + 2 * (hint_rect[1] + 5),
        ];
        assert_eq!(s.layout.hit(hint, origin, 2, true, 2), Some(Hit::Continue));
        s.selected = None;
        s.pointer(outside, size, Some(true), &keys, &rules);
        s.pointer(outside, size, Some(false), &keys, &rules);
        assert_eq!(s.selected, None);
        assert_eq!(s.layout.hit(centre, origin, 2, true, 2), Some(Hit::Slot(0)));
        s.pointer(centre, size, Some(true), &keys, &rules);
        s.pointer(centre, size, Some(false), &keys, &rules);
        assert_eq!(s.selected.as_ref().map(|ty| ty.id.as_str()), Some("MTNK"));
        assert!(!s.pointer(hint, size, Some(true), &keys, &rules));
        assert!(s.pointer(hint, size, Some(false), &keys, &rules));
    }

    #[test]
    fn legacy_hangar_fits_the_window_for_hits_drags_and_layout_edits() {
        let (mut s, keys, rules) = screen(2000);
        // Native 640x400 hangar fitted to 1024x768: 1.6x, filling the
        // width and centred vertically with letterbox bars.
        let size = [1024, 768];
        assert!((s.legacy_fit(size) - 1.6).abs() < 1e-6);
        assert_eq!(s.origin(size), [0, 64]);
        assert_eq!(s.hit_at([500, 10], size), None);
        assert_eq!(s.hit_at([500, 740], size), None);
        let fitted = |p: [i32; 2]| -> [i32; 2] {
            [
                (p[0] as f32 * 1.6).round() as i32,
                64 + (p[1] as f32 * 1.6).round() as i32,
            ]
        };
        let at =
            |s: &mut DropshipScreen, p: [i32; 2], down| s.pointer(p, size, down, &keys, &rules);
        // Scaled list picture and ship slot: click buys, slot click selects.
        let e1 = fitted([523, 49]);
        assert_eq!(s.hit_at(e1, size), Some(Hit::Cameo(0)));
        at(&mut s, e1, Some(true));
        at(&mut s, e1, Some(false));
        assert_eq!(ids(&s)[0], Some("E1"));
        assert_eq!(s.draft.money(), 1800);
        let slot0 = fitted([85, 93]);
        assert_eq!(s.hit_at(slot0, size), Some(Hit::Slot(0)));
        at(&mut s, slot0, Some(true));
        at(&mut s, slot0, Some(false));
        assert_eq!(s.selected.as_ref().map(|ty| ty.id.as_str()), Some("E1"));
        // Dragging a list picture onto dropship 2's third slot lands there.
        let mtnk = fitted([591, 49]);
        let slot7 = fitted([92, 289]);
        at(&mut s, mtnk, Some(true));
        at(&mut s, [mtnk[0] - 20, mtnk[1]], None);
        at(&mut s, slot7, None);
        at(&mut s, slot7, Some(false));
        assert_eq!(ids(&s)[7], Some("MTNK"));
        assert_eq!(s.draft.money(), 1100);
        // Right-click sells at the scaled slot, and the scaled hint continues.
        s.right_click(slot7, size, &keys, &rules);
        assert_eq!(ids(&s)[7], None);
        assert_eq!(s.draft.money(), 1800);
        let hint = fitted([147, 388]);
        at(&mut s, hint, Some(true));
        assert!(at(&mut s, hint, Some(false)));

        // Wider 16:9 and smaller 4:3 windows centre the fitted hangar the
        // same way (scale by the limiting axis).
        let wide = [1280, 720];
        assert!((s.legacy_fit(wide) - 1.8).abs() < 1e-6);
        assert_eq!(s.origin(wide), [64, 0]);
        assert_eq!(
            s.hit_at(
                [
                    64 + (523.0_f32 * 1.8).round() as i32,
                    (49.0_f32 * 1.8).round() as i32
                ],
                wide
            ),
            Some(Hit::Cameo(0))
        );
        let small = [800, 600];
        assert!((s.legacy_fit(small) - 1.25).abs() < 1e-6);
        assert_eq!(s.origin(small), [0, 50]);
        assert_eq!(
            s.hit_at(
                [
                    (523.0_f32 * 1.25).round() as i32,
                    50 + (49.0_f32 * 1.25).round() as i32
                ],
                small
            ),
            Some(Hit::Cameo(0))
        );

        // Layout editing maps scaled screen drags back to native pixels.
        let (mut e, keys, rules) = screen(2000);
        e.toggle_layout_edit();
        assert_eq!(
            e.part_rect(EditPart::Slot(0), [0, 64], size),
            Some([85, 174, 102, 77])
        );
        assert_eq!(
            e.edit_button_rect(EditButton::Save, [0, 64], size),
            [908, 664, 50, 22]
        );
        let start = [88, 177];
        e.pointer(start, size, Some(true), &keys, &rules);
        let end = [start[0] + 16, start[1] + 8];
        e.pointer(end, size, None, &keys, &rules);
        e.pointer(end, size, Some(false), &keys, &rules);
        assert_eq!(e.layout.slot_locations[0], Some([63, 74]));
    }

    #[test]
    fn layout_drag_uses_hangar_pixels_and_escape_restores_positions() {
        let (mut s, keys, rules) = screen(2000);
        s.column = Some(SidebarColumn::new(
            stock_sidebar_art(),
            crate::ui::sidebar::SidebarChromeLayoutSpec::stock(),
        ));
        let size = [1920, 1080];
        s.layout_for(size);
        assert_eq!(s.hangar_scale, 2);
        let origin = s.origin(size);
        let before = s.layout.slot_rect(2, 0).unwrap();
        let start = [
            origin[0] + 2 * (before[0] + 5),
            origin[1] + 2 * (before[1] + 5),
        ];
        s.toggle_layout_edit();
        let list_cell = [size[0] - 168 + 30, 40];
        s.pointer(list_cell, size, Some(true), &keys, &rules);
        s.pointer(list_cell, size, Some(false), &keys, &rules);
        assert_eq!(ids(&s)[0], None);
        s.pointer(start, size, Some(true), &keys, &rules);
        s.pointer([start[0] + 10, start[1] - 5], size, None, &keys, &rules);
        s.pointer(
            [start[0] + 10, start[1] - 5],
            size,
            Some(false),
            &keys,
            &rules,
        );
        assert_eq!(
            s.layout.slot_locations[0],
            Some([before[0] + 5, before[1] - 3])
        );
        assert_eq!(ids(&s)[0], None);
        s.toggle_layout_edit(); // Esc follows this cancellation path.
        assert_eq!(s.layout.slot_rect(2, 0), Some(before));
    }

    #[test]
    fn saved_layout_round_trips_only_changed_slot_and_continue_hint() {
        let (mut s, keys, rules) = screen(2000);
        s.toggle_layout_edit();
        let start = SLOT_0;
        s.pointer(start, SIZE, Some(true), &keys, &rules);
        s.pointer([start[0] + 10, start[1] - 5], SIZE, None, &keys, &rules);
        s.pointer(
            [start[0] + 10, start[1] - 5],
            SIZE,
            Some(false),
            &keys,
            &rules,
        );
        let hint = [
            s.layout.continue_button[0] + 5,
            s.layout.continue_button[1] + 5,
        ];
        s.pointer(hint, SIZE, Some(true), &keys, &rules);
        s.pointer([hint[0] + 7, hint[1] - 3], SIZE, None, &keys, &rules);
        s.pointer([hint[0] + 7, hint[1] - 3], SIZE, Some(false), &keys, &rules);
        let dir = std::env::temp_dir().join(format!(
            "vera-dropship-layout-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let save = s.edit_button_rect(EditButton::Save, [0, 0], SIZE);
        let click = [save[0] + 4, save[1] + 4];
        s.pointer(click, SIZE, Some(true), &keys, &rules);
        s.pointer(click, SIZE, Some(false), &keys, &rules);
        s.save_layout(Some(&dir));
        let path = dir.join("DropshipLayout.ini");
        let text = crate::util::file_system::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "[General]\nDropship1SlotLocation1=63,64\nDropshipContinueLocation=149,380\n"
        );
        let look = crate::rules::phobos_dropship_loadout::DropshipLoadoutRules::from_ini(
            &IniFile::from_str(&text),
        )
        .look("Americans");
        assert_eq!(look.slot_locations[0], Some([63, 64]));
        assert_eq!(look.continue_location, Some([149, 380]));
        crate::util::file_system::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
    }

    #[test]
    fn reset_restores_opened_positions_without_leaving_edit_mode() {
        let (mut s, keys, rules) = screen(2000);
        s.toggle_layout_edit();
        s.pointer(SLOT_0, SIZE, Some(true), &keys, &rules);
        s.pointer([SLOT_0[0] + 10, SLOT_0[1]], SIZE, None, &keys, &rules);
        s.pointer(
            [SLOT_0[0] + 10, SLOT_0[1]],
            SIZE,
            Some(false),
            &keys,
            &rules,
        );
        assert_eq!(s.layout.slot_locations[0], Some([63, 69]));
        let reset = s.edit_button_rect(EditButton::Reset, [0, 0], SIZE);
        let click = [reset[0] + 4, reset[1] + 4];
        s.pointer(click, SIZE, Some(true), &keys, &rules);
        s.pointer(click, SIZE, Some(false), &keys, &rules);
        assert!(s.editing_layout());
        assert_eq!(s.layout_ini_text(), "[General]\n");
    }

    fn centre(r: [i32; 4]) -> [i32; 2] {
        [r[0] + r[2] / 2, r[1] + r[3] / 2]
    }

    #[test]
    fn remastered_layout_fits_and_maps_every_interaction() {
        let size = [1024, 768];
        let l = RemasteredLayout::new(size, 2);
        assert_eq!(l.scale, 1.0);
        assert_eq!(l.header, [22, 16, 688, 64]);
        assert_eq!(l.groups.len(), 2);
        assert_eq!(l.slots.len(), 10);
        assert_eq!(l.groups[0], [22, 104, 432, 236]);
        assert_eq!(l.groups[1], [22, 356, 432, 236]);
        assert_eq!(l.slots[0], [39, 111, 126, 102]);
        assert_eq!(l.slots[4], [311, 231, 126, 102]);
        assert_eq!(l.slots[9], [311, 483, 126, 102]);
        assert_eq!(l.catalog_cards.len(), 8);
        assert_eq!(l.catalog_cards[0], [766, 111, 108, 88]);
        assert_eq!(l.catalog_cards[7], [882, 495, 108, 88]);
        assert_eq!(l.hit(centre(l.catalog_cards[0]), 2), Some(Hit::Cameo(0)));
        assert_eq!(l.hit(centre(l.catalog_cards[7]), 2), Some(Hit::Cameo(7)));
        assert_eq!(l.hit(centre(l.slots[0]), 2), Some(Hit::Slot(0)));
        assert_eq!(l.hit(centre(l.slots[9]), 2), Some(Hit::Slot(9)));
        assert_eq!(l.hit(centre(l.up), 2), Some(Hit::Up));
        assert_eq!(l.hit(centre(l.down), 2), Some(Hit::Down));
        // The pause menu's button keeps its shape inside the plate.
        let at = fitted([10, 20, 182, 44], [100.0, 25.0]);
        assert_eq!(at, [13, 20, 176, 44]);
        assert_eq!(l.hit(centre(l.continue_button), 2), Some(Hit::Continue));
        assert_eq!(l.hit(centre(l.hint), 2), Some(Hit::Continue));
        assert_eq!(l.hit([500, 200], 2), None);
        // The header has no style picker: clicks there never change a look.
        assert_eq!(l.hit([500, 44], 2), None);
        assert!(l.over_list(centre(l.catalog_cards[3])));
        assert!(!l.over_list(centre(l.slots[0])));
        // A layout with the maximum of three dropships still ends above the
        // command bar and keeps every slot and the tray inside the window.
        let three = RemasteredLayout::new(size, 3);
        assert_eq!(three.groups.len(), 3);
        assert_eq!(three.slots.len(), 15);
        let last = three.groups[2];
        assert!(last[1] + last[3] < three.bottom[1]);
        assert_eq!(three.hit(centre(three.slots[14]), 3), Some(Hit::Slot(14)));
        // Other window sizes fit and stay centered.
        let wide = RemasteredLayout::new([1920, 1080], 2);
        assert!(wide.scale > 1.0);
        assert!(wide.header[0] > 100);
        assert_eq!(
            wide.hit(centre(wide.catalog_cards[0]), 2),
            Some(Hit::Cameo(0))
        );
    }

    #[test]
    fn remastered_pointer_buys_sells_drags_and_continues() {
        let (mut s, keys, rules) = screen(2000);
        s.remastered = true;
        let size = [1024, 768];
        let l = RemasteredLayout::new(size, 2);
        let at = |s: &mut DropshipScreen, p, down| s.pointer(p, size, down, &keys, &rules);
        // Click a catalog picture: it buys into the first free slot.
        let e1 = centre(l.catalog_cards[0]);
        at(&mut s, e1, Some(true));
        at(&mut s, e1, Some(false));
        assert_eq!(ids(&s)[0], Some("E1"));
        assert_eq!(s.draft.money(), 1800);
        // Drag MTNK onto the last slot of dropship 2.
        let mtnk = centre(l.catalog_cards[1]);
        let slot7 = centre(l.slots[7]);
        at(&mut s, mtnk, Some(true));
        at(&mut s, [mtnk[0] - 20, mtnk[1]], None);
        at(&mut s, slot7, None);
        at(&mut s, slot7, Some(false));
        assert_eq!(ids(&s)[7], Some("MTNK"));
        assert_eq!(s.draft.money(), 1100);
        // Right-click a taken slot sells it back.
        s.right_click(slot7, size, &keys, &rules);
        assert_eq!(ids(&s)[7], None);
        assert_eq!(s.draft.money(), 1800);
        // Drag a bought unit out of its slot and drop it over the catalog:
        // the catalog is the sell zone in Remastered.
        let slot0 = centre(l.slots[0]);
        at(&mut s, slot0, Some(true));
        at(&mut s, [slot0[0], slot0[1] - 20], None);
        at(&mut s, e1, None);
        at(&mut s, e1, Some(false));
        assert_eq!(ids(&s)[0], None);
        assert_eq!(s.draft.money(), 2000);
        // A fresh click then Continue accepts the picks; the hint is part of
        // the same hit target.
        at(&mut s, e1, Some(true));
        at(&mut s, e1, Some(false));
        assert!(!at(&mut s, centre(l.continue_button), Some(true)));
        assert!(at(&mut s, centre(l.hint), Some(false)));
    }

    #[test]
    fn remastered_keeps_classic_layout_editing_out_of_its_way() {
        let (mut s, _, _) = screen(2000);
        s.remastered = true;
        s.toggle_layout_edit();
        assert!(!s.editing_layout());
        assert!(
            s.edit_status
                .as_deref()
                .is_some_and(|text| text.contains("Legacy and Sidebar"))
        );
    }

    #[test]
    fn remastered_backdrops_are_original_4x3_scenes_for_every_look() {
        let mut seen: Vec<&[u8]> = Vec::new();
        for theme in DropshipRemasteredTheme::ALL {
            let (bytes, label) = remastered_backdrop_source(theme);
            let piece = embedded_picture_piece(bytes, label)
                .unwrap_or_else(|error| panic!("{} backdrop: {error}", theme.as_str()));
            assert_eq!((piece.width, piece.height), (1448, 1086), "{label}");
            assert!(
                !seen.contains(&bytes),
                "{label} reuses another look's scene"
            );
            seen.push(bytes);
            let entry = ChromeAtlasEntry {
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                pixel_size: [piece.width as f32, piece.height as f32],
            };
            // The 4:3 scene fills a 4:3 window whole, and every other window
            // shape is center-cropped rather than stretched.
            let (origin, size) = cover_uv(entry, [1024, 768]);
            assert_eq!(origin, [0.0, 0.0], "{label}");
            assert!((size[0] - 1.0).abs() < 1e-6, "{label}");
            assert!((size[1] - 1.0).abs() < 1e-6, "{label}");
            let (origin, size) = cover_uv(entry, [1920, 1080]);
            assert_eq!(origin[0], 0.0, "{label}");
            assert!(origin[1] > 0.0 && origin[1] + size[1] < 1.0, "{label}");
            assert!((size[0] - 1.0).abs() < 1e-6, "{label}");
            let (origin, size) = cover_uv(entry, [800, 800]);
            assert_eq!(origin[1], 0.0, "{label}");
            assert!(origin[0] > 0.0 && origin[0] + size[0] < 1.0, "{label}");
            assert!((size[1] - 1.0).abs() < 1e-6, "{label}");
        }
        assert_eq!(seen.len(), DropshipRemasteredTheme::ALL.len());
    }

    #[test]
    fn remastered_looks_cover_the_sides_with_distinct_legible_palettes() {
        use crate::rules::ruleset::SideIdx;
        let sides: Vec<_> = DropshipRemasteredTheme::ALL
            .iter()
            .filter_map(|theme| theme.side())
            .collect();
        assert_eq!(sides.iter().filter(|side| **side == "Allied").count(), 2);
        assert_eq!(sides.iter().filter(|side| **side == "Soviet").count(), 3);
        assert_eq!(sides.iter().filter(|side| **side == "Yuri").count(), 3);
        // Auto picks each side's flagship look.
        assert_eq!(
            DropshipRemasteredTheme::for_side(Some(SideIdx(0))),
            DropshipRemasteredTheme::Flightline
        );
        assert_eq!(
            DropshipRemasteredTheme::for_side(Some(SideIdx(1))),
            DropshipRemasteredTheme::RedAlert
        );
        assert_eq!(
            DropshipRemasteredTheme::for_side(Some(SideIdx(2))),
            DropshipRemasteredTheme::Dominion
        );
        assert_eq!(
            DropshipRemasteredTheme::for_side(None),
            DropshipRemasteredTheme::Flightline
        );
        // An explicit INI look wins over the side; Auto (None) follows it.
        assert_eq!(
            remastered_theme_for(Some(DropshipRemasteredTheme::WinterDepot), Some(SideIdx(2))),
            DropshipRemasteredTheme::WinterDepot
        );
        assert_eq!(
            remastered_theme_for(None, Some(SideIdx(1))),
            DropshipRemasteredTheme::RedAlert
        );
        // Every look has readable text on its panels/cards and a bright accent.
        let luma = |c: [f32; 3]| c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
        for (i, theme) in DropshipRemasteredTheme::ALL.iter().enumerate() {
            let pal = NeoPalette::for_theme(*theme);
            assert!(luma(pal.text) - luma(pal.panel_top) > 0.45, "{theme:?}");
            assert!(luma(pal.text) - luma(pal.card_top) > 0.45, "{theme:?}");
            assert!(luma(pal.accent_hi) > luma(pal.accent), "{theme:?}");
            for other in &DropshipRemasteredTheme::ALL[i + 1..] {
                let o = NeoPalette::for_theme(*other);
                assert!(pal != o, "{theme:?} and {other:?} share a palette");
            }
        }
    }

    #[test]
    fn remastered_cards_show_complete_cameos_inside_their_bounds() {
        use crate::render::sidebar_cameo_atlas::SidebarCameoEntry;
        let entry = SidebarCameoEntry {
            uv_origin: [0.25, 0.5],
            uv_size: [0.25, 0.5],
            pixel_size: [60.0, 48.0],
            canvas_size: [60.0, 48.0],
            crop_origin: [0.0, 0.0],
        };
        let (origin, size, aspect) = cameo_full_uv(&entry).expect("complete cameo");
        assert_eq!(origin, entry.uv_origin);
        assert_eq!(size, entry.uv_size);
        assert!((aspect - 60.0 / 48.0).abs() < 1e-5);
        let l = RemasteredLayout::new([1024, 768], 2);
        assert_eq!(l.catalog_images[0], [770, 115, 100, 80]);
        assert_eq!(l.slot_images[0], [43, 115, 118, 94]);
        let three = RemasteredLayout::new([1024, 768], 3);
        assert_eq!(three.slot_images[0][2..], [80, 64]);
        assert_eq!(three.slots[0], [58, 105, 88, 72]);
        assert_eq!(three.slots[14], [330, 545, 88, 72]);
        for (card, image) in l
            .catalog_cards
            .iter()
            .zip(&l.catalog_images)
            .chain(l.slots.iter().zip(&l.slot_images))
            .chain(three.slots.iter().zip(&three.slot_images))
        {
            // Each cameo tile sits inside its card with an even 4 px frame
            // and is big enough to fill the card.
            assert_eq!(image[0] - card[0], 4);
            assert_eq!(image[1] - card[1], 4);
            assert_eq!(card[0] + card[2] - (image[0] + image[2]), 4);
            assert_eq!(card[1] + card[3] - (image[1] + image[3]), 4);
            assert!(image[2] * 100 >= card[2] * 90);
            assert!(image[3] * 100 >= card[3] * 88);
            // The tile keeps the 5:4 cameo proportions (the 118 px slot
            // width is within half a percent; the renderer aspect-fits it).
            let tile_aspect = image[2] as f32 / image[3] as f32;
            assert!((tile_aspect - 60.0 / 48.0).abs() < 0.01);
        }
        // Catalog tiles are evenly framed inside the tray between the scroll
        // buttons.
        assert_eq!(l.catalog_cards[0][0] - l.up[0] - l.up[2], 12);
        assert_eq!(
            l.catalog[0] + l.catalog[2] - (l.catalog_cards[1][0] + l.catalog_cards[1][2]),
            12
        );
        assert_eq!(l.catalog_cards[0][1] - l.up[1] - l.up[3], 23);
        assert_eq!(
            l.down[1] - (l.catalog_cards[7][1] + l.catalog_cards[7][3]),
            23
        );
    }

    #[test]
    fn remastered_empty_placeholder_fills_the_cameo_tile() {
        let l = RemasteredLayout::new([1024, 768], 2);
        let three = RemasteredLayout::new([1024, 768], 3);
        for image in [l.catalog_images[0], l.slot_images[0], three.slot_images[0]] {
            let (ring, ring_thick, bars) = empty_marker_shapes(image);
            for shape in [ring, bars[0], bars[1]] {
                assert!(shape[0] >= image[0] && shape[0] + shape[2] <= image[0] + image[2]);
                assert!(shape[1] >= image[1] && shape[1] + shape[3] <= image[1] + image[3]);
            }
            // The plus spans at least 60% of the tile's short side, with
            // strokes thicker than a hairline, and stays inside the ring.
            let short = image[2].min(image[3]);
            assert!(bars[0][2] >= short * 60 / 100);
            assert!(bars[1][3] >= short * 60 / 100);
            assert!(bars[0][3] >= short * 5 / 100);
            assert!(ring[0] <= bars[0][0] && ring[0] + ring[2] >= bars[0][0] + bars[0][2]);
            assert!(ring[1] <= bars[1][1] && ring[1] + ring[3] >= bars[1][1] + bars[1][3]);
            assert!(ring_thick >= 1);
            // Drawing the placeholder covers exactly the cameo tile.
            let mut solids = Vec::new();
            neo_empty_marker(&mut solids, image, &NeoPalette::hangar());
            let (mut min_x, mut min_y) = (f32::INFINITY, f32::INFINITY);
            let (mut max_x, mut max_y) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
            for sprite in &solids {
                min_x = min_x.min(sprite.position[0]);
                min_y = min_y.min(sprite.position[1]);
                max_x = max_x.max(sprite.position[0] + sprite.size[0]);
                max_y = max_y.max(sprite.position[1] + sprite.size[1]);
            }
            assert!((min_x - image[0] as f32).abs() < 1e-3);
            assert!((min_y - image[1] as f32).abs() < 1e-3);
            assert!((max_x - (image[0] + image[2]) as f32).abs() < 1e-3);
            assert!((max_y - (image[1] + image[3]) as f32).abs() < 1e-3);
        }
    }

    #[test]
    fn remastered_missing_art_scales_with_cameo_area() {
        let l = RemasteredLayout::new([1024, 768], 2);
        let three = RemasteredLayout::new([1024, 768], 3);
        for image in [l.catalog_images[0], l.slot_images[0], three.slot_images[0]] {
            let bars = neo_missing_art_bars(image);
            assert_eq!(bars[0][2], image[2] * 3 / 4);
            for bar in bars {
                assert!(bar[0] >= image[0] && bar[0] + bar[2] <= image[0] + image[2]);
                assert!(bar[1] >= image[1] && bar[1] + bar[3] <= image[1] + image[3]);
            }
        }
    }
}
