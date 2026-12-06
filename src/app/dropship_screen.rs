//! TS `Dropship_Screen` (gamemd 0x004B6C30) presentation and local draft.
//!
//! The screen holds the player's picks as a [`LoadoutDraft`] and sends one
//! command on Space, Enter, Continue or the online timeout. The layout
//! is native data ([`DropshipScreenLayout`]); the PILOTLIT/DGREEN light
//! animations and the cross-dissolves are not drawn.

use crate::render::batch::{BatchTexture, SpriteInstance};
use crate::render::chrome_atlas::{
    ChromeAtlasEntry, load_palette, pack_chrome_atlas, shp_file_piece, solid_piece,
};
use crate::render::shell_paint::{push_entry_native, quad};
use crate::sim::command::Command;
use crate::sim::dropship_loadout::{LoadoutDraft, LoadoutType};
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
#[derive(Debug, Clone, Copy)]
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
    pub money: [i32; 2],
    pub info: [i32; 2],
    pub info_line_height: i32,
    pub continue_button: [i32; 4],
    pub hint: [i32; 2],
    pub auto_continue_seconds: u32,
}

impl Default for DropshipScreenLayout {
    fn default() -> Self {
        Self {
            background_fallback: [640, 480],
            cameo_origin: [491, 25],
            cameo_size: [64, 48],
            cameo_step: [68, 50],
            scroll_up: [527, 229],
            scroll_down: [557, 229],
            scroll_size: [28, 24],
            slot_origin_x: 53,
            slot_step_x: 66,
            slot_size: [64, 48],
            money: [500, 385],
            info: [450, 300],
            info_line_height: 15,
            continue_button: [500, 410, 110, 20],
            hint: [450, 435],
            auto_continue_seconds: 60,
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

impl DropshipScreenLayout {
    fn cameo_rect(self, i: usize) -> [i32; 4] {
        [
            self.cameo_origin[0] + self.cameo_step[0] * (i % 2) as i32,
            self.cameo_origin[1] + self.cameo_step[1] * (i / 2) as i32,
            self.cameo_size[0],
            self.cameo_size[1],
        ]
    }

    fn slot_rect(self, dropships: usize, k: usize) -> Option<[i32; 4]> {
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

    fn hit(self, point: [i32; 2], origin: [i32; 2], dropships: usize) -> Option<Hit> {
        let p = [point[0] - origin[0], point[1] - origin[1]];
        for i in 0..8 {
            if contains(self.cameo_rect(i), p) {
                return Some(Hit::Cameo(i));
            }
        }
        for k in 0..dropships.saturating_mul(5) {
            if self.slot_rect(dropships, k).is_some_and(|r| contains(r, p)) {
                return Some(Hit::Slot(k));
            }
        }
        if contains(
            [
                self.scroll_up[0],
                self.scroll_up[1],
                self.scroll_size[0],
                self.scroll_size[1],
            ],
            p,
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
            p,
        ) {
            return Some(Hit::Down);
        }
        contains(self.continue_button, p).then_some(Hit::Continue)
    }
}

fn contains(r: [i32; 4], p: [i32; 2]) -> bool {
    p[0] >= r[0] && p[1] >= r[1] && p[0] < r[0] + r[2] && p[1] < r[1] + r[3]
}

struct Art {
    texture: BatchTexture,
    background: ChromeAtlasEntry,
    up: Option<ChromeAtlasEntry>,
    down: Option<ChromeAtlasEntry>,
    empty: Option<ChromeAtlasEntry>,
}

pub(crate) struct DropshipScreen {
    pub(crate) house: InternedId,
    pub(crate) candidates: Vec<LoadoutType>,
    pub(crate) draft: LoadoutDraft,
    pub(crate) top: usize,
    pub(crate) hovered_cameo: Option<usize>,
    pub(crate) hovered_slot: Option<usize>,
    pressed: Option<Hit>,
    pub(crate) layout: DropshipScreenLayout,
    art: Option<Art>,
    opened_at_ms: u64,
}

impl DropshipScreen {
    pub(crate) fn new(
        runtime: &crate::sim::runtime::SimRuntime,
        house: InternedId,
        renderer: &crate::app::renderer_state::RendererState,
        assets: Option<&crate::assets::asset_manager::AssetManager>,
    ) -> Self {
        let sim = &runtime.simulation;
        let n = sim
            .session()
            .dropship_loadouts()
            .settings(house)
            .starting_dropships();
        let art = assets.and_then(|assets| {
            let palette = load_palette(assets, "DROPSHIP.PAL")?;
            let mut pieces = vec![
                shp_file_piece(
                    assets,
                    &format!("DROP000{n}.SHP"),
                    "background",
                    &palette,
                    0,
                )
                .unwrap_or_else(|| solid_piece("background", 640, 480, [24, 28, 32, 255])),
            ];
            let up = shp_file_piece(assets, "DROPUP.SHP", "up", &palette, 0);
            let down = shp_file_piece(assets, "DROPDOWN.SHP", "down", &palette, 0);
            let empty = load_palette(assets, "CAMEO.PAL")
                .and_then(|cameo| shp_file_piece(assets, "XXICON.SHP", "empty", &cameo, 0));
            let up_idx = up.map(|p| {
                pieces.push(p);
                pieces.len() - 1
            });
            let down_idx = down.map(|p| {
                pieces.push(p);
                pieces.len() - 1
            });
            let empty_idx = empty.map(|p| {
                pieces.push(p);
                pieces.len() - 1
            });
            let (texture, entries) = pack_chrome_atlas(
                &renderer.gpu,
                &renderer.batch_renderer,
                "Dropship screen",
                &pieces,
            )?;
            Some(Art {
                texture,
                background: *entries.first()?,
                up: up_idx.and_then(|i| entries.get(i).copied()),
                down: down_idx.and_then(|i| entries.get(i).copied()),
                empty: empty_idx.and_then(|i| entries.get(i).copied()),
            })
        });
        Self {
            house,
            candidates: sim.dropship_candidates(&runtime.resources.rules, house),
            draft: sim.dropship_draft(house),
            top: 0,
            hovered_cameo: None,
            hovered_slot: None,
            pressed: None,
            layout: DropshipScreenLayout::default(),
            art,
            opened_at_ms: crate::app::match_runtime::frame_pacer::wall_clock_ms(),
        }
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
        [(size[0] - bg[0]) / 2, (size[1] - bg[1]) / 2]
    }

    fn starting_in(&self, now_ms: u64) -> u32 {
        let elapsed = (now_ms as u32).wrapping_sub(self.opened_at_ms as u32) / 1000;
        self.layout.auto_continue_seconds.saturating_sub(elapsed)
    }

    /// The native screen consumes a release on the button that was pressed.
    pub(crate) fn pointer(
        &mut self,
        point: [i32; 2],
        size: [i32; 2],
        down: Option<bool>,
        keys: &crate::sim::dropship_loadout::DropshipLoadouts,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        let hit = self.layout.hit(
            point,
            self.origin(size),
            usize::from(self.draft.dropships()),
        );
        self.hovered_cameo = match hit {
            Some(Hit::Cameo(i)) if self.candidates.get(self.top + i).is_some() => Some(i),
            _ => None,
        };
        self.hovered_slot = match hit {
            Some(Hit::Slot(k)) => Some(k),
            _ => None,
        };
        match down {
            Some(true) => self.pressed = hit,
            Some(false) => {
                let active = self.pressed.take().filter(|pressed| Some(*pressed) == hit);
                match active {
                    Some(Hit::Cameo(i)) => {
                        // Dropship_Screen's purchase guard (money and maximum),
                        // counted once: `LoadoutDraft::add`.
                        if let Some(ty) = self.candidates.get(self.top + i) {
                            self.draft.add(keys, rules, ty);
                        }
                    }
                    Some(Hit::Slot(k)) => {
                        self.draft.remove(keys, rules, k);
                    }
                    Some(Hit::Up) => self.top = self.top.saturating_sub(2),
                    Some(Hit::Down) if self.top + 8 < self.candidates.len() => self.top += 2,
                    Some(Hit::Continue) => return true,
                    _ => {}
                }
            }
            None => {}
        }
        false
    }
}

/// Space/Enter and Continue accept the same picks (`Dropship_Screen` 0x004B6C30).
pub(crate) fn commit(match_state: &mut crate::app::match_runtime::state::MatchState) -> bool {
    let Some(screen) = match_state.match_presentation.dropship_screen.as_ref() else {
        return false;
    };
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return false;
    };
    let owner = runtime
        .simulation
        .interner()
        .resolve(screen.house)
        .to_owned();
    let picks = screen
        .draft
        .picks()
        .iter()
        .filter_map(|pick| {
            screen
                .candidates
                .iter()
                .position(|candidate| candidate == pick)
        })
        .filter_map(|index| u8::try_from(index).ok())
        .collect();
    let issued = match_state
        .try_schedule_command(&owner, Command::DropshipLoadout { picks })
        .is_some();
    if issued {
        match_state.match_presentation.dropship_screen = None;
    }
    issued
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
    filled(out, [r[0], r[1] + r[3] - 1, r[2], 1], tint, 1.0);
    filled(out, [r[0], r[1], 1, r[3]], tint, 1.0);
    filled(out, [r[0] + r[2] - 1, r[1], 1, r[3]], tint, 1.0);
}

fn shifted(r: [i32; 4], origin: [i32; 2]) -> [i32; 4] {
    [r[0] + origin[0], r[1] + origin[1], r[2], r[3]]
}

/// Draws wide Unicode text through the normal BitFont path (Ares's
/// 0x4B99A2 charset fix), with native art wherever it loaded.
pub(crate) fn render(
    state: &mut crate::app::AppState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    use crate::app::frontend::shell_pass::{TexturedDraw, encode_sprite_pass};
    let renderer = &state.renderer;
    let Some(screen) = state
        .match_state
        .match_presentation
        .dropship_screen
        .as_ref()
    else {
        return;
    };
    let size = [
        renderer.render_width(state.frontend.chrome.screen()) as i32,
        renderer.render_height(state.frontend.chrome.screen()) as i32,
    ];
    let origin = screen.origin(size);
    let layout = screen.layout;
    let runtime = state.match_state.sim_runtime.runtime();
    let rules = runtime.map(|r| &r.resources.rules);
    let keys = runtime.map(|r| r.simulation.session().dropship_loadouts());
    let n = usize::from(screen.draft.dropships());
    let mut backdrop = Vec::new();
    let mut art = Vec::new();
    let mut cameos = Vec::new();
    let mut fills = Vec::new();
    let mut texts = Vec::new();
    let background = shifted([0, 0, screen.size()[0], screen.size()[1]], origin);
    if let Some(a) = &screen.art {
        push_entry_native(&mut art, a.background, origin[0], origin[1], 0.0);
        if let Some(up) = a.up {
            push_entry_native(
                &mut art,
                up,
                origin[0] + layout.scroll_up[0],
                origin[1] + layout.scroll_up[1],
                0.0,
            );
        }
        if let Some(down) = a.down {
            push_entry_native(
                &mut art,
                down,
                origin[0] + layout.scroll_down[0],
                origin[1] + layout.scroll_down[1],
                0.0,
            );
        }
    } else {
        filled(&mut backdrop, background, [0.12, 0.14, 0.16], 1.0);
    }
    if screen.art.as_ref().is_none_or(|a| a.up.is_none()) {
        let r = shifted(
            [
                layout.scroll_up[0],
                layout.scroll_up[1],
                layout.scroll_size[0],
                layout.scroll_size[1],
            ],
            origin,
        );
        outline(&mut fills, r, [1.0, 1.0, 0.0]);
        text(
            &mut texts,
            renderer,
            "↑",
            r[0] + 8,
            r[1] + 16,
            [1.0, 1.0, 0.0],
        );
    }
    if screen.art.as_ref().is_none_or(|a| a.down.is_none()) {
        let r = shifted(
            [
                layout.scroll_down[0],
                layout.scroll_down[1],
                layout.scroll_size[0],
                layout.scroll_size[1],
            ],
            origin,
        );
        outline(&mut fills, r, [1.0, 1.0, 0.0]);
        text(
            &mut texts,
            renderer,
            "↓",
            r[0] + 8,
            r[1] + 16,
            [1.0, 1.0, 0.0],
        );
    }
    let cameo_atlas = state
        .match_state
        .match_presentation
        .sidebar_cameo_atlas
        .as_ref();
    for i in 0..8 {
        let cell = shifted(layout.cameo_rect(i), origin);
        let candidate = screen.candidates.get(screen.top + i);
        let entry = candidate.and_then(|ty| cameo_atlas.and_then(|a| a.cameo(&ty.id, false)));
        if let Some(entry) = entry {
            let r = [
                cell[0],
                cell[1],
                entry.pixel_size[0].round() as i32,
                entry.pixel_size[1].round() as i32,
            ];
            let dim = candidate
                .zip(keys)
                .is_some_and(|(ty, keys)| !screen.draft.below_maximum(keys, ty));
            let mut instance = quad(
                [r[0] as f32, r[1] as f32],
                [r[2] as f32, r[3] as f32],
                (entry.uv_origin, entry.uv_size),
                [1.0; 3],
                if dim { 63.0 / 127.0 } else { 1.0 },
                0.0,
            );
            instance.depth = 0.0;
            cameos.push(instance);
        } else if candidate.is_none() {
            if let Some(empty) = screen.art.as_ref().and_then(|a| a.empty) {
                push_entry_native(&mut art, empty, cell[0], cell[1], 0.0);
            } else {
                filled(&mut fills, cell, [0.08, 0.09, 0.10], 1.0);
            }
        } else {
            filled(&mut fills, cell, [0.22, 0.25, 0.28], 1.0);
            if let Some(ty) = candidate {
                text(
                    &mut texts,
                    renderer,
                    &ty.id,
                    cell[0],
                    cell[1] + 16,
                    [1.0, 1.0, 0.0],
                );
            }
        }
    }
    for (k, ty) in screen.draft.picks().iter().enumerate() {
        let Some(rect) = layout.slot_rect(n, k).map(|r| shifted(r, origin)) else {
            continue;
        };
        if let Some(entry) = cameo_atlas.and_then(|a| a.cameo(&ty.id, false)) {
            cameos.push(quad(
                [rect[0] as f32, rect[1] as f32],
                entry.pixel_size,
                (entry.uv_origin, entry.uv_size),
                [1.0; 3],
                1.0,
                0.0,
            ));
        } else {
            filled(&mut fills, rect, [0.22, 0.25, 0.28], 1.0);
            text(
                &mut texts,
                renderer,
                &ty.id,
                rect[0],
                rect[1] + 16,
                [1.0, 1.0, 0.0],
            );
        }
    }
    if let Some(i) = screen.hovered_cameo {
        if let (Some(ty), Some(keys), Some(rules)) =
            (screen.candidates.get(screen.top + i), keys, rules)
        {
            let mut rect = layout.cameo_rect(i);
            if let Some(entry) = cameo_atlas.and_then(|a| a.cameo(&ty.id, false)) {
                rect[2] = entry.pixel_size[0].round() as i32;
                rect[3] = entry.pixel_size[1].round() as i32;
            }
            // Draw_Unit_Info (0x004B9890): green when allowed, red otherwise,
            // 15 px lines at (450,300); VERA prints wide text and the UIName.
            let buyable = screen.draft.can_add(keys, rules, ty);
            let color = if buyable {
                [0.0, 1.0, 0.0]
            } else {
                [1.0, 0.0, 0.0]
            };
            outline(&mut fills, shifted(rect, origin), color);
            if let Some(object) = ty.object(rules) {
                let name = object
                    .ui_name
                    .as_deref()
                    .and_then(|key| state.strings.table().and_then(|table| table.get(key)))
                    .map(str::to_owned)
                    .or_else(|| object.name.clone())
                    .unwrap_or_else(|| object.id.clone());
                let weapon = object
                    .weapon_list
                    .first()
                    .and_then(|w| w.as_deref())
                    .unwrap_or("NONE");
                let cost = screen.draft.price(ty, rules);
                let lines = [
                    format!("Name: {name}"),
                    format!("Armament: {weapon}"),
                    format!("Armor: {}", object.armor),
                    if buyable {
                        format!("Cost: {cost}")
                    } else {
                        "Cost: N/A".to_owned()
                    },
                ];
                for (line, value) in lines.iter().enumerate() {
                    text(
                        &mut texts,
                        renderer,
                        value,
                        origin[0] + layout.info[0],
                        origin[1] + layout.info[1] + line as i32 * layout.info_line_height,
                        color,
                    );
                }
            }
        }
    }
    // Draw_Cost (0x004B96A0): TXT_CREDITS_COLON and the money, Yellow.
    let money_label = state.strings.label("TXT_CREDITS_COLON", "Credits: ");
    let money_label = money_label.trim_end();
    text(
        &mut texts,
        renderer,
        &format!("{money_label} {}", screen.draft.money()),
        origin[0] + layout.money[0],
        origin[1] + layout.money[1],
        [1.0, 1.0, 0.0],
    );
    let continue_rect = shifted(layout.continue_button, origin);
    outline(&mut fills, continue_rect, [1.0, 1.0, 0.0]);
    text(
        &mut texts,
        renderer,
        "Continue",
        continue_rect[0] + 30,
        continue_rect[1] + 4,
        [1.0, 1.0, 0.0],
    );
    text(
        &mut texts,
        renderer,
        "Press Space to continue",
        origin[0] + layout.hint[0],
        origin[1] + layout.hint[1],
        [1.0, 1.0, 0.0],
    );
    let starting_in = state
        .match_state
        .session_mode()
        .is_network()
        .then(|| screen.starting_in(crate::app::match_runtime::frame_pacer::wall_clock_ms()));
    if let Some(seconds) = starting_in {
        text(
            &mut texts,
            renderer,
            &format!("Starting in {seconds}"),
            origin[0] + layout.hint[0] - 140,
            origin[1] + layout.hint[1],
            [1.0, 1.0, 0.0],
        );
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
    if let Some(a) = cameo_atlas {
        draws.push(TexturedDraw {
            texture: &a.texture,
            instances: cameos,
        });
    }
    draws.push(TexturedDraw {
        texture: renderer.status_screen_fill(),
        instances: fills,
    });
    draws.push(TexturedDraw {
        texture: renderer.bit_font.atlas(),
        instances: texts,
    });
    // ShowCursor at the Ares 0x4B769B hook: offer the shell image to the
    // window system, or paint mouse.sha in the frame when it cannot take it.
    if state.platform.owns_pointer()
        && let Some(cursor) = state.match_state.match_presentation.shell_cursor()
        && let Some(sequence) = cursor.get(crate::app::types::CursorId::Default)
    {
        let on_plane = crate::app::input::hardware_cursor::takes_shell_cursor(
            &state.platform,
            renderer,
            state.frontend.chrome.screen(),
            &state.match_state.input,
        );
        if !on_plane
            && let Some(index) = state
                .match_state
                .input
                .software_cursor_frame_index(crate::app::types::CursorId::Default, sequence)
            && let (Some(frame), Some(first)) =
                (sequence.frames.get(index), sequence.frames.first())
        {
            let instance = SpriteInstance {
                position: [
                    state.match_state.input.cursor_x - sequence.hotspot[0],
                    state.match_state.input.cursor_y - sequence.hotspot[1],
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
    if starting_in == Some(0) && commit(&mut state.match_state) {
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

    #[test]
    fn native_hit_regions_track_cameos_and_ship_slots() {
        let l = DropshipScreenLayout::default();
        let o = [80, 50];
        assert_eq!(l.hit([o[0] + 491, o[1] + 25], o, 3), Some(Hit::Cameo(0)));
        assert_eq!(l.hit([o[0] + 559, o[1] + 175], o, 3), Some(Hit::Cameo(7)));
        assert_eq!(l.hit([o[0] + 53, o[1] + 279], o, 3), Some(Hit::Slot(10)));
        assert_eq!(l.hit([o[0] + 53, o[1] + 279], o, 1), None);
    }
}
