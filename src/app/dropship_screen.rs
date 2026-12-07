//! TS `Dropship_Screen` (gamemd 0x004B6C30) presentation and local draft.
//!
//! The screen holds the player's picks as a [`LoadoutDraft`] and sends one
//! command on Space, Enter, a click on the hint or the online timeout. The
//! layout is native data ([`DropshipScreenLayout`]). Input, highlights, the
//! tooltip, the title, pilot and row lights and the text follow FS-21's
//! Phobos PR 2270 (`src/Misc/Hooks.DropshipLoadout.cpp` at `1f10a34`) with
//! or without Phobos keys: they change only the local draft, never the
//! synchronized record. The cross-dissolves are not drawn.

use crate::render::batch::{BatchTexture, SpriteInstance};
use crate::render::chrome_atlas::{
    ChromeAtlasEntry, ChromePiece, load_palette, load_shp, pack_chrome_atlas, pcx_piece,
    picture_piece, shp_file_piece, shp_piece, solid_piece,
};
use crate::render::shell_paint::{push_entry_native, quad};
use crate::sim::command::Command;
use crate::sim::dropship_loadout::{LoadoutDraft, LoadoutType, SLOTS_PER_DROPSHIP};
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
    fn name(self) -> String {
        match self {
            Self::Slot(k) => format!("Slot {}.{}", k / 5 + 1, k % 5 + 1),
            Self::List(i) => format!("List {}", i + 1),
            Self::Title => "Title".into(),
            Self::Pilot => "Pilot".into(),
            Self::RowLight(i) => format!("Row light {}", i + 1),
            Self::Up => "Up".into(),
            Self::Down => "Down".into(),
            Self::Continue => "Press SPACE".into(),
        }
    }

    fn key(self) -> String {
        match self {
            Self::Slot(k) => format!("DropshipSlotLocation{}", k + 1),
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
        // Sidebar cells and controls are already in screen pixels. Classic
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
    /// other players (online) or its start countdown (offline).
    pub(crate) committed: bool,
    /// Offline: when Space started the start countdown.
    committed_at_ms: u64,
    /// `DropshipStyle=Sidebar`: the side's right-edge column.
    pub(crate) column: Option<SidebarColumn>,
    /// Whole-pixel hangar scale for the cached sidebar window size.
    hangar_scale: i32,
}

impl DropshipScreen {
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
        let art = assets.and_then(|assets| {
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
            draft: sim.dropship_draft(house),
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
            committed_at_ms: 0,
            column: None,
            hangar_scale: 1,
            opened_layout: DropshipScreenLayout::default(),
            edit: None,
            save_requested: false,
            edit_status: None,
            edit_status_until_ms: 0,
        };
        screen.opened_layout = screen.layout.clone();
        // `DropshipStyle=Sidebar`, when the side's sidebar art is loaded.
        if runtime.resources.rules.general.dropship_sidebar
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

    fn origin(&self, size: [i32; 2]) -> [i32; 2] {
        let bg = self.size();
        let available_width = size[0] - self.column.as_ref().map_or(0, |column| column.width);
        if self.column.is_some() {
            let width = (self.layout.cameo_origin[0] - 12).clamp(0, bg[0]);
            return [
                (available_width - width * self.hangar_scale) / 2,
                (size[1] - bg[1] * self.hangar_scale) / 2,
            ];
        }
        [(available_width - bg[0]) / 2, (size[1] - bg[1]) / 2]
    }

    /// Keep the sidebar's render and hit coordinates aligned on resize.
    fn layout_for(&mut self, size: [i32; 2]) {
        let Some(column) = &self.column else { return };
        if column.screen_size == Some(size) {
            return;
        }
        let art = column.art;
        let spec = column.spec;
        let bg = self.size();
        let width = (self.layout.cameo_origin[0] - 12).clamp(0, bg[0]).max(1);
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

    /// The sell zone: the whole sidebar column or the classic list and arrows.
    fn over_list(&self, point: [i32; 2], origin: [i32; 2]) -> bool {
        if let Some(column) = &self.column
            && let Some(size) = column.screen_size
        {
            let x = size[0] - column.width;
            return point[0] >= x && point[0] < size[0] && point[1] >= 0 && point[1] < size[1];
        }
        let l = &self.layout;
        let p = [point[0] - origin[0], point[1] - origin[1]];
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

    fn part_rect(&self, part: EditPart, origin: [i32; 2]) -> Option<[i32; 4]> {
        let [x, y] = self.part_position(&self.layout, part)?;
        let size = match part {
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
        let scale = self.hangar_scale;
        Some([
            origin[0].saturating_add(x.saturating_mul(scale)),
            origin[1].saturating_add(y.saturating_mul(scale)),
            size[0].saturating_mul(scale),
            size[1].saturating_mul(scale),
        ])
    }

    fn edit_button_rect(&self, button: EditButton, origin: [i32; 2]) -> [i32; 4] {
        let bg = self.size();
        let width = if self.column.is_some() {
            (self.layout.cameo_origin[0] - 12).clamp(0, bg[0])
        } else {
            bg[0]
        };
        let right = origin[0] + width * self.hangar_scale;
        let bottom = origin[1] + bg[1] * self.hangar_scale;
        [
            right - if button == EditButton::Save { 116 } else { 62 },
            bottom - 40,
            50,
            22,
        ]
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

    fn edit_pointer(&mut self, point: [i32; 2], origin: [i32; 2], down: Option<bool>) {
        let buttons = [EditButton::Save, EditButton::Reset];
        let hovered_button = buttons
            .into_iter()
            .find(|&button| contains(self.edit_button_rect(button, origin), point));
        let hovered_part = self.edit_parts().into_iter().rev().find(|&part| {
            self.part_rect(part, origin)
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
                    let scale = self.hangar_scale.max(1) as f64;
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
                            self.show_edit_status("Layout reset to map/mod positions".into());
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
        let Some(dir) = settings_dir else {
            self.show_edit_status("Could not save layout: settings folder unavailable".into());
            log::warn!("Dropship layout could not be saved: settings folder unavailable");
            return;
        };
        let path = dir.join("DropshipLayout.ini");
        let result = crate::util::file_system::create_dir_all(dir).and_then(|()| {
            crate::util::file_system::write(&path, self.layout_ini_text().as_bytes())
        });
        match result {
            Ok(()) => {
                self.show_edit_status(format!("Layout saved: {}", path.display()));
                log::info!("Dropship layout saved to {}", path.display());
                self.edit = None;
            }
            Err(error) => {
                self.show_edit_status(format!("Could not save {}: {error}", path.display()));
                log::warn!(
                    "Dropship layout could not be saved to {}: {error}",
                    path.display()
                );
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
            self.edit_pointer(point, origin, down);
            return false;
        }
        let hit = self.layout.hit(
            point,
            origin,
            self.hangar_scale,
            self.column.is_some(),
            usize::from(self.draft.dropships()),
        );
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
            drag.active = true;
            self.named_sound = self.look.drag_sound.clone();
            if let DragSource::Slot(slot) = drag.source {
                match self.draft.lift(keys, rules, slot) {
                    Some((_, origin)) => drag.origin = origin,
                    // A fixed unit never leaves its slot.
                    None => drag.active = false,
                }
            }
        }
        match down {
            Some(true) => {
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
                    self.release(drag, hit, point, origin, keys, rules);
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
            (_, DragSource::Slot(_)) if self.over_list(point, origin) => {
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
        let hit = self.layout.hit(
            point,
            self.origin(size),
            self.hangar_scale,
            self.column.is_some(),
            usize::from(self.draft.dropships()),
        );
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

    /// Esc sells everything (PR 2270 `HandleInput`, `VK_ESCAPE`).
    pub(crate) fn sell_all(
        &mut self,
        keys: &crate::sim::dropship_loadout::DropshipLoadouts,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        if self.committed || self.edit.is_some() {
            return;
        }
        self.selected = None;
        if self.draft.sell_all(keys, rules) {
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

/// Space/Enter and Continue accept the same picks (`Dropship_Screen` 0x004B6C30).
/// The record is positional: entry `k` is slot `k`, 255 an empty slot.
/// Returns whether the screen closes now: offline without a start
/// countdown. Otherwise it stays, locked, until [`advance`] closes it.
pub(crate) fn commit(match_state: &mut crate::app::match_runtime::state::MatchState) -> bool {
    let Some(screen) = match_state.dropship_screen.as_ref() else {
        return false;
    };
    if screen.committed || screen.editing_layout() {
        return false;
    }
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return false;
    };
    let owner = runtime
        .simulation
        .interner()
        .resolve(screen.house)
        .to_owned();
    use crate::sim::dropship_loadout::SlotPick;
    // 255 empty, 254 fixed, 200 + n the initial unit n, else the
    // candidate's index (below 200).
    let mut picks: Vec<u8> = screen
        .draft
        .slot_picks()
        .iter()
        .map(|pick| match pick {
            SlotPick::Empty => EMPTY_SLOT,
            SlotPick::Fixed => 254,
            SlotPick::Initial(n) => 200u8.saturating_add(*n).min(253),
            SlotPick::Bought(ty) => screen
                .candidates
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
    let issued = match_state
        .try_schedule_command(&owner, Command::DropshipLoadout { picks })
        .is_some();
    if !issued {
        return false;
    }
    let waits = match_state.session_mode().is_network()
        || match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.resources.rules.general.dropship_start_countdown > 0);
    if !waits {
        match_state.dropship_screen = None;
        return true;
    }
    if let Some(screen) = match_state.dropship_screen.as_mut() {
        screen.committed = true;
        screen.committed_at_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    }
    false
}

/// What the screen shows of the wait, from the synchronized loadout phase
/// online, or from the start countdown offline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Wait {
    /// Choosing: seconds left (`DropshipWait=Countdown`) or none (`All`).
    Choosing(Option<u32>),
    /// Waiting for this many players.
    Others {
        pending: usize,
        seconds: Option<u32>,
    },
    /// Everyone is ready: the start countdown's seconds.
    Starting(u32),
    /// The battle has begun.
    Over,
}

/// Where the wait stands now. Online every player reads the same frames.
pub(crate) fn wait(
    match_state: &crate::app::match_runtime::state::MatchState,
    now_ms: u64,
) -> Option<Wait> {
    let screen = match_state.dropship_screen.as_ref()?;
    let runtime = match_state.sim_runtime.runtime()?;
    let general = &runtime.resources.rules.general;
    if !match_state.session_mode().is_network() {
        if !screen.committed {
            return Some(Wait::Choosing(None));
        }
        let elapsed = now_ms.saturating_sub(screen.committed_at_ms) / 1000;
        let total = general.dropship_start_countdown.max(0) as u64;
        return Some(if elapsed >= total {
            Wait::Over
        } else {
            Wait::Starting((total - elapsed) as u32)
        });
    }
    let sim = &runtime.simulation;
    let second = sim.dropship_frames_per_second();
    let seconds_left = |frames: u32| frames.div_ceil(second);
    let loadouts = sim.session().dropship_loadouts();
    let Some(phase) = loadouts.phase() else {
        return Some(if loadouts.phase_length() > 0 || sim.session().tick() > 0 {
            Wait::Over
        } else {
            Wait::Choosing(None)
        });
    };
    if let Some(ready) = phase.ready_at {
        let end = ready + general.dropship_start_countdown.max(0) as u32 * second;
        return Some(Wait::Starting(seconds_left(
            end.saturating_sub(phase.frames),
        )));
    }
    let deadline = (!general.dropship_wait_all).then(|| {
        seconds_left(
            (general.dropship_countdown.max(0) as u32 * second).saturating_sub(phase.frames),
        )
    });
    let pending = sim
        .dropship_players()
        .into_iter()
        .filter(|&house| !loadouts.has_committed(house))
        .count();
    Some(if screen.committed {
        Wait::Others {
            pending,
            seconds: deadline,
        }
    } else {
        Wait::Choosing(deadline)
    })
}

/// Each frame of the open screen: online, a player still choosing when the
/// countdown is a second from its end sends the picks so far, so they reach
/// every peer before the phase closes; the screen closes once the battle
/// begins. Returns whether it closed.
pub(crate) fn advance(
    match_state: &mut crate::app::match_runtime::state::MatchState,
    now_ms: u64,
) -> bool {
    match wait(match_state, now_ms) {
        Some(Wait::Choosing(Some(seconds)))
            if seconds <= 1
                && match_state
                    .dropship_screen
                    .as_ref()
                    .is_some_and(|screen| !screen.committed) =>
        {
            commit(match_state)
        }
        Some(Wait::Over) => {
            match_state.dropship_screen = None;
            true
        }
        _ => false,
    }
}

/// An empty slot in the positional loadout record.
const EMPTY_SLOT: u8 = u8::MAX;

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
/// remain unchanged, so each source pixel grows to a whole square.
fn scale_hangar(instances: &mut [SpriteInstance], origin: [i32; 2], scale: i32) {
    if scale == 1 {
        return;
    }
    let factor = scale as f32;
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
    if let Some(screen) = state
        .match_state
        .match_presentation
        .dropship_screen
        .as_mut()
    {
        screen.layout_for(size);
    }
    let Some(screen) = state
        .match_state
        .dropship_screen
        .as_ref()
    else {
        return;
    };
    let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    let origin = screen.origin(size);
    let scale = screen.hangar_scale;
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
    // `DropshipStyle=Sidebar`: one strip beside the cropped hangar.
    let column = screen.column.as_ref();
    let sidebar_art = column.and_then(|_| {
        crate::app::presentation::sidebar_render::current_sidebar_chrome(&state.match_state, rules)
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
            let width = (layout.cameo_origin[0] - 12).clamp(0, bg[0]);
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
            (layout.cameo_origin[0] - 12).clamp(0, bg[0])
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
    } else {
        let credits = dropship_text(&state.strings, "TXT_DROPSHIP_CREDITS", "Credits: %d");
        let credits = credits.replace("%d", &screen.draft.money().to_string());
        text(
            &mut texts,
            renderer,
            &credits,
            origin[0] + bg[0] - 140,
            origin[1] + bg[1] - 15,
            YELLOW,
        );
    }
    let hangar_texts_start = texts.len();
    let hint = dropship_text(
        &state.strings,
        "TXT_DROPSHIP_START_MISSION",
        "Press SPACE to continue",
    );
    let hint_width = renderer.bit_font.text_width(&hint) as i32;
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
        if column.is_some()
            && !screen.committed
            && layout.hit(
                screen.cursor,
                origin,
                scale,
                true,
                usize::from(screen.draft.dropships()),
            ) == Some(Hit::Continue)
        {
            YELLOW
        } else {
            [1.0; 3]
        },
    );
    let line = renderer.bit_font.cell_height() as i32 + 2;
    // VERA: the wait, read from the synchronized loadout phase online. The
    // status sits at the bottom left; online, each player's name has a
    // ready mark in the list above it.
    let status = screen
        .edit_status
        .as_ref()
        .filter(|_| now < screen.edit_status_until_ms)
        .cloned()
        .or_else(|| match wait(&state.match_state, now) {
            Some(Wait::Choosing(Some(seconds))) => Some(format!("Choose your units: {seconds}")),
            Some(Wait::Others { pending, seconds }) => Some(match seconds {
                Some(seconds) => format!("Ready, waiting for {pending} players: {seconds}"),
                None => format!("Ready, waiting for {pending} players"),
            }),
            Some(Wait::Starting(seconds)) => Some(format!("Starting in {seconds}")),
            _ => None,
        });
    if let Some(status) = status {
        text(
            &mut texts,
            renderer,
            &status,
            origin[0] + 8,
            origin[1] + bg[1] - 15,
            YELLOW,
        );
    }
    if state.match_state.session_mode().is_network()
        && let Some(runtime) = runtime
    {
        let sim = &runtime.simulation;
        let loadouts = sim.session().dropship_loadouts();
        let players = sim.dropship_players();
        for (row, house) in players.iter().enumerate() {
            let ready = loadouts.has_committed(*house);
            text(
                &mut texts,
                renderer,
                &format!(
                    "{} {}",
                    if ready { "[Ready]" } else { "[ ... ]" },
                    sim.interner().resolve(*house)
                ),
                origin[0] + 8,
                origin[1] + bg[1] - 15 - line * (players.len() - row) as i32,
                if ready { [0.0, 1.0, 0.0] } else { [1.0; 3] },
            );
        }
    }
    scale_hangar(&mut texts[hangar_texts_start..], origin, scale);
    // A dragged unit follows the pointer, 60x48 centred, darkened, on a
    // blue frame (red over the list: dropping there sells it).
    if let Some(drag) = drag {
        let rect = [screen.cursor[0] - 30, screen.cursor[1] - 24, 60, 48];
        let color = if matches!(drag.source, DragSource::Slot(_))
            && screen.over_list(screen.cursor, origin)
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
                [origin[0], origin[1], bg[0], bg[1]]
            },
        );
    }
    if screen.edit.is_some() {
        for part in screen.edit_parts() {
            if let Some(rect) = screen.part_rect(part, origin) {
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
        for (button, label) in [(EditButton::Save, "Save"), (EditButton::Reset, "Reset")] {
            let rect = screen.edit_button_rect(button, origin);
            filled(&mut edit_fills, rect, [0.08, 0.12, 0.15], 1.0);
            outline(&mut edit_fills, rect, YELLOW);
            text(
                &mut edit_texts,
                renderer,
                label,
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
    if advance(&mut state.match_state, now) {
        let source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        crate::app::App::enter_in_game_menu_state(
            &mut state.platform,
            &state.config,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.dialogs,
            &state.shell_layout,
            &mut state.match_state,
            source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.persistence,
            &mut state.settings,
            crate::ui::pause_menu::InGameMenuState::Closed,
        );
    }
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
/// the table has the label, else the English fallback (no `MISSING:` text).
fn dropship_text(strings: &crate::app::strings::Strings, key: &str, fallback: &str) -> String {
    strings
        .table()
        .and_then(|table| table.get(key))
        .map_or_else(|| fallback.to_owned(), str::to_owned)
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
            dropship_text(strings, "TXT_DROPSHIP_AVAILABLE", "Available: "),
            format!("{left}/{maximum}"),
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
            dropship_text(strings, "TXT_DROPSHIP_COST", "Cost: "),
            format!("${}", cost.abs()),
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
            committed_at_ms: 0,
            column: None,
            hangar_scale: 1,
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
        let mut at = |s: &mut DropshipScreen, p, down| s.pointer(p, SIZE, down, &keys, &rules);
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
        s.sell_all(&keys, &rules);
        assert_eq!(ids(&s)[0], None);
        assert_eq!(s.draft.money(), 2000);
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
        let save = s.edit_button_rect(EditButton::Save, [0, 0]);
        let click = [save[0] + 4, save[1] + 4];
        s.pointer(click, SIZE, Some(true), &keys, &rules);
        s.pointer(click, SIZE, Some(false), &keys, &rules);
        s.save_layout(Some(&dir));
        let path = dir.join("DropshipLayout.ini");
        let text = crate::util::file_system::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "[General]\nDropshipSlotLocation1=63,64\nDropshipContinueLocation=149,380\n"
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
        let reset = s.edit_button_rect(EditButton::Reset, [0, 0]);
        let click = [reset[0] + 4, reset[1] + 4];
        s.pointer(click, SIZE, Some(true), &keys, &rules);
        s.pointer(click, SIZE, Some(false), &keys, &rules);
        assert!(s.editing_layout());
        assert_eq!(s.layout_ini_text(), "[General]\n");
    }
}
