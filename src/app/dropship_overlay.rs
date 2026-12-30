//! VERA: the dropship loadouts as the players pick them, over the match, for
//! an observer House, a live watcher or a replay.
//!
//! A panel at the battlefield's top left, in the row layout of the observer
//! statistics that VERA once had (#6319, after OpenRA's): one row a player in
//! the player's colour with their state, credits and slots, then a picture
//! and a count for each unit type picked. It reads the loadout phase and the
//! players' picks ([`Simulation::dropship_picks`]) every frame, takes no
//! input, and is gone when the battle begins. The loadout screen's ready list
//! shows the same players ([`players`]).

use crate::app::diagnostics::performance_overlay::PanelPlacement;
use crate::app::match_runtime::session::MatchSession;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::i18n::{tr, tr_fill};
use crate::render::batch::{BatchRenderer, BatchTexture, CameraUniform, SpriteInstance};
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::sidebar_cameo_atlas::{SidebarCameoAtlas, SidebarCameoEntry};
use crate::sim::dropship_loadout::{LoadoutCountdown, LoadoutDraft};
use crate::sim::intern::InternedId;
use crate::sim::runtime::SimRuntime;
use crate::sim::world::Simulation;

const WHITE: [f32; 3] = [1.0; 3];
const YELLOW: [f32; 3] = [1.0, 239.0 / 255.0, 99.0 / 255.0];
const GREEN: [f32; 3] = [0.35, 1.0, 0.35];
/// Panel pixels: the header, a player's row, a picture (11/12 of the
/// sidebar's 60x48) and the gap after it.
const HEADER: f32 = 24.0;
const ROW: f32 = 46.0;
const ICON: [f32; 2] = [55.0, 44.0];
const ICON_STEP: f32 = 56.0;
/// Where the credits and the pictures start.
const CREDITS_X: f32 = 150.0;
const ICONS_X: f32 = 240.0;
/// The panel is at least this many pictures wide, so it does not jump about
/// with the first picks.
const MIN_ICONS: usize = 5;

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

/// The status line for `wait`.
pub(crate) fn wait_text(wait: &Wait) -> Option<String> {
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

/// The match as the players' lines read it.
#[derive(Clone, Copy)]
pub(crate) struct Choosing<'a> {
    pub(crate) runtime: &'a SimRuntime,
    pub(crate) session: &'a MatchSession,
    pub(crate) presentation: &'a MatchPresentationState,
    pub(crate) strings: &'a Strings,
}

/// One player's line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Row {
    name: String,
    rgb: [f32; 3],
    pub(crate) ready: bool,
    credits: i32,
    taken: usize,
    slots: usize,
    /// Each unit type picked, in the order of its first slot, and how many.
    units: Vec<(String, u32)>,
}

impl Row {
    /// The player's line in the loadout screen's ready list.
    pub(crate) fn ready_line(&self) -> String {
        let mark = if self.ready {
            tr("VERA:RoomReady")
        } else {
            " ... ".to_owned()
        };
        format!("[{mark}] {}", self.name)
    }
}

/// Whether this game watches the players choose rather than choosing: a
/// replay, a live watcher or an observer House.
fn watches(sim: &Simulation, replaying: bool) -> bool {
    let session = sim.session();
    replaying
        || session.is_watching()
        || session.replay_observer()
        || sim
            .control_projection()
            .local_command_house()
            .is_some_and(|house| session.is_observer_house(house))
}

/// Each unit type in `draft`, in the order of its first slot, and how many.
fn units(draft: &LoadoutDraft) -> Vec<(String, u32)> {
    let mut units: Vec<(String, u32)> = Vec::new();
    for ty in draft.picks() {
        match units.iter_mut().find(|(id, _)| *id == ty.id) {
            Some((_, count)) => *count += 1,
            None => units.push((ty.id.clone(), 1)),
        }
    }
    units
}

/// The players choosing, in House order.
fn rows(sim: &Simulation, look: impl Fn(InternedId) -> (String, [f32; 3])) -> Vec<Row> {
    let loadouts = sim.session().dropship_loadouts();
    sim.dropship_owners()
        .into_iter()
        .map(|house| {
            let draft = sim.dropship_picks(house);
            let (name, rgb) = look(house);
            Row {
                name,
                rgb,
                ready: loadouts.has_committed(house),
                credits: draft.money(),
                taken: draft.picks().count(),
                slots: draft.slots().len(),
                units: units(&draft),
            }
        })
        .collect()
}

/// The players who share `house` and are still connected, by name; `None` for
/// a House one player has.
fn teammates(session: &MatchSession, sim: &Simulation, house: InternedId) -> Option<String> {
    let sources = session.network_owner_sources(sim.interner().resolve(house));
    if sources.len() < 2 {
        return None;
    }
    let timing = sim.session().network_command_timing()?;
    let names: Vec<_> = sources
        .into_iter()
        .filter(|&index| {
            session
                .network_source_sender(index)
                .is_some_and(|sender| timing.admits_source(sender))
        })
        .map(|index| crate::app::match_runtime::network_match::participant_name(session, index))
        .collect();
    (!names.is_empty()).then(|| names.join(" + "))
}

/// The players choosing, in House order, by the names and colours this match
/// shows them in.
pub(crate) fn players(choosing: Choosing<'_>) -> Vec<Row> {
    let Choosing {
        runtime,
        session,
        presentation,
        strings,
    } = choosing;
    let sim = &runtime.simulation;
    let rules = &runtime.resources.rules;
    let computer = strings.text("TXT_COMPUTER");
    let sources = crate::app::match_protocol::house_ui::HouseUiSources::new(
        presentation.house_color_map(),
        Some(rules),
        strings.table(),
        &computer,
    );
    rows(sim, |house| {
        let country = sim.houses().get(&house).and_then(|state| state.country());
        let name = teammates(session, sim, house).unwrap_or_else(|| {
            sources.ui_name(sim, house, country, |country| {
                crate::app::presentation::house_ui::country_display_name(
                    Some(rules),
                    strings.table(),
                    sim,
                    country,
                )
            })
        });
        let rgb = sources.text_rgb(sim, house).map(|c| f32::from(c) / 255.0);
        (name, rgb)
    })
}

/// The header: where the wait all players share stands.
fn status(wait: &Wait) -> String {
    let stands = match wait {
        Wait::Starting(seconds) => tr_fill("VERA:DropshipStarting", &[("seconds", seconds)]),
        Wait::Choosing(Some(seconds)) => format!("{}: {seconds}", tr("VERA:DropshipChoosing")),
        _ => tr("VERA:DropshipChoosing"),
    };
    format!("{} - {stands}", tr("VERA:DropshipLoadouts"))
}

/// The panel's sprites in window pixels, in the order they paint. `plates`
/// darken a picture's corner under its count.
#[derive(Default)]
struct Panel {
    fills: Vec<SpriteInstance>,
    pictures: Vec<SpriteInstance>,
    plates: Vec<SpriteInstance>,
    texts: Vec<SpriteInstance>,
    size: [f32; 2],
}

struct Painter<'a> {
    font: &'a BitFont,
    origin: [f32; 2],
    scale: f32,
    panel: Panel,
}

impl Painter<'_> {
    fn fill(&mut self, rect: [f32; 4], rgb: [f32; 3], alpha: f32) {
        let fill = self.solid(rect, rgb, alpha);
        self.panel.fills.push(fill);
    }

    fn solid(&self, [x, y, w, h]: [f32; 4], rgb: [f32; 3], alpha: f32) -> SpriteInstance {
        let s = self.scale;
        // Both edges round, so neighbouring fills neither gap nor overlap.
        let edge = |origin: f32, at: f32| (origin + at * s).round();
        let (left, top) = (edge(self.origin[0], x), edge(self.origin[1], y));
        SpriteInstance {
            position: [left, top],
            size: [
                edge(self.origin[0], x + w) - left,
                edge(self.origin[1], y + h) - top,
            ],
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            tint: rgb,
            alpha,
            ..Default::default()
        }
    }

    /// `rgb` across, fading out over the last 200 pixels as OpenRA's rows do.
    fn row_background(&mut self, y: f32, width: f32, height: f32, rgb: [f32; 3], alpha: f32) {
        const STEPS: usize = 20;
        let solid = (width - 200.0).max(0.0);
        self.fill([0.0, y, solid, height], rgb, alpha);
        let step = (width - solid) / STEPS as f32;
        for i in 0..STEPS {
            let fade = 1.0 - (i as f32 + 0.5) / STEPS as f32;
            let x = solid + i as f32 * step;
            self.fill([x, y, step, height], rgb, alpha * fade);
        }
    }

    /// Shadowed text, cut to `width` panel pixels.
    fn text(&mut self, x: f32, y: f32, width: f32, value: &str, rgb: [f32; 3]) {
        let s = self.scale;
        let width = width.max(0.0) as u32;
        let value = if self.font.text_width(value) <= width {
            value.to_owned()
        } else {
            self.font.truncate_with_ellipsis(value, width, "...")
        };
        let at = [
            (self.origin[0] + x * s).round(),
            (self.origin[1] + y * s).round(),
        ];
        for (offset, tint) in [(s, [0.0; 3]), (0.0, rgb)] {
            self.panel.texts.extend(self.font.build_text(
                &value,
                at[0] + offset,
                at[1] + offset,
                s,
                0.0,
                tint,
                [0.0; 2],
            ));
        }
    }

    fn picture(&mut self, x: f32, y: f32, entry: &SidebarCameoEntry) {
        let s = self.scale;
        // The full canvas fits the box; its visible crop lands inside.
        let fit = (ICON[0] / entry.canvas_size[0]).min(ICON[1] / entry.canvas_size[1]);
        let at = |axis: usize, from: f32| {
            let inset = (ICON[axis] - entry.canvas_size[axis] * fit) / 2.0;
            (self.origin[axis] + (from + inset + entry.crop_origin[axis] * fit) * s).round()
        };
        self.panel.pictures.push(SpriteInstance {
            position: [at(0, x), at(1, y)],
            size: entry.pixel_size.map(|side| (side * fit * s).round()),
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            tint: WHITE,
            alpha: 1.0,
            ..Default::default()
        });
    }
}

/// How many of `count` pictures fit in `room` panel pixels: all of them, or
/// as many as leave the last place for "+N".
fn shown_units(count: usize, room: f32) -> usize {
    let places = (room / ICON_STEP).max(0.0) as usize;
    if count <= places {
        count
    } else {
        places.saturating_sub(1)
    }
}

/// Lay the panel out from `origin`, at most `max_width` window pixels wide.
fn layout(
    font: &BitFont,
    atlas: Option<&SidebarCameoAtlas>,
    header: &str,
    rows: &[Row],
    origin: [f32; 2],
    max_width: f32,
    scale: f32,
) -> Panel {
    let most = rows.iter().map(|row| row.units.len()).max().unwrap_or(0);
    let width = (ICONS_X + most.max(MIN_ICONS) as f32 * ICON_STEP).min(max_width / scale);
    let mut p = Painter {
        font,
        origin,
        scale,
        panel: Panel::default(),
    };
    let line = font.cell_height();
    p.row_background(0.0, width, HEADER, [0.0; 3], 0.6);
    p.text(8.0, (HEADER - line) / 2.0, width - 8.0, header, YELLOW);
    for (index, row) in rows.iter().enumerate() {
        let y = HEADER + ROW * index as f32;
        // Two lines, centred in the row.
        let first = y + (ROW - 2.0 * line) / 2.0;
        // Dark under the colour, so a bright map does not wash the text out.
        p.row_background(y, width, ROW, [0.0; 3], 0.45);
        p.row_background(y, width, ROW, row.rgb, 0.45);
        p.text(8.0, first, CREDITS_X - 16.0, &row.name, WHITE);
        let (state, state_rgb) = if row.ready {
            ("VERA:RoomReady", GREEN)
        } else {
            ("VERA:DropshipChoosing", WHITE)
        };
        p.text(8.0, first + line, CREDITS_X - 16.0, &tr(state), state_rgb);
        let credits_width = ICONS_X - CREDITS_X - 8.0;
        p.text(
            CREDITS_X,
            first,
            credits_width,
            &format!("${}", row.credits),
            WHITE,
        );
        p.text(
            CREDITS_X,
            first + line,
            credits_width,
            &format!("{}/{}", row.taken, row.slots),
            WHITE,
        );
        let shown = shown_units(row.units.len(), width - ICONS_X);
        let icon_y = y + (ROW - ICON[1]) / 2.0;
        for (place, (id, count)) in row.units.iter().take(shown).enumerate() {
            let x = ICONS_X + place as f32 * ICON_STEP;
            match atlas.and_then(|atlas| atlas.cameo(id, false)) {
                Some(entry) => p.picture(x, icon_y, entry),
                None => {
                    p.fill([x, icon_y, ICON[0], ICON[1]], [0.22, 0.25, 0.28], 1.0);
                    p.text(x + 2.0, icon_y + ICON[1] - line, ICON[0] - 4.0, id, WHITE);
                }
            }
            if *count > 1 {
                let count = format!("x{count}");
                let plate = [x, icon_y, font.text_width(&count) as f32 + 7.0, line + 2.0];
                let plate = p.solid(plate, [0.0; 3], 0.75);
                p.panel.plates.push(plate);
                p.text(x + 3.0, icon_y + 1.0, ICON[0], &count, WHITE);
            }
        }
        if shown < row.units.len() {
            p.text(
                ICONS_X + shown as f32 * ICON_STEP + 4.0,
                y + (ROW - line) / 2.0,
                ICON[0],
                &format!("+{}", row.units.len() - shown),
                WHITE,
            );
        }
    }
    p.panel.size = [width * scale, (HEADER + ROW * rows.len() as f32) * scale];
    p.panel
}

/// Draw the panel over the finished frame while the players choose and this
/// game watches. Returns how far down the battlefield it reaches, in frame
/// pixels, for the message list to start below it; `None` when not drawn.
pub(crate) fn draw(
    renderer: &RendererState,
    choosing: Choosing<'_>,
    replaying: bool,
    placement: PanelPlacement,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Option<i32> {
    let runtime = choosing.runtime;
    let sim = &runtime.simulation;
    if !sim.dropship_phase_active() || !watches(sim, replaying) {
        return None;
    }
    let rows = players(choosing);
    if rows.is_empty() {
        return None;
    }
    // Whole pixels, x1 up to 1080p, as the observer statistics drew.
    let scale = (destination.height() as f32 / 1080.0).floor().max(1.0);
    let top = placement.top + renderer.performance_overlay.message_top() as f32 * placement.scale;
    let atlas = choosing.presentation.atlases().sidebar_cameo_atlas();
    let panel = layout(
        &renderer.bit_font,
        atlas,
        &status(&phase_wait(sim, &runtime.resources.rules.general, None)),
        &rows,
        [placement.left.round(), top.round()],
        placement.max_width,
        scale,
    );
    let bottom = top.round() + panel.size[1];
    encode(
        &renderer.gpu,
        &renderer.batch_renderer,
        [
            (Some(renderer.status_screen_fill()), &panel.fills),
            (atlas.map(|atlas| &atlas.texture), &panel.pictures),
            (Some(renderer.status_screen_fill()), &panel.plates),
            (Some(renderer.bit_font.atlas()), &panel.texts),
        ],
        encoder,
        destination,
        renderer.depth_target.surface_view(),
    );
    Some(placement.battlefield_rows(bottom).max(0))
}

/// Draw `runs` in order over `destination`; a run without its texture is
/// left out.
fn encode(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    runs: [(Option<&BatchTexture>, &Vec<SpriteInstance>); 4],
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    depth: &wgpu::TextureView,
) {
    // Its own camera: the batch renderer's shared one still belongs to the
    // match frame in this encoder.
    let (camera_buffer, camera_group) = batch.create_ui_camera(gpu.device());
    let camera = CameraUniform {
        screen_size: [destination.width() as f32, destination.height() as f32],
        camera_pos: [0.0; 2],
        zoom: 1.0,
        world_origin_y: 0.0,
        world_height: 1.0,
        _pad: 0.0,
        native_z_origin_y: 0.0,
        native_z_pan: 0.0,
        subpixel_offset: [0.0; 2],
    };
    gpu.queue()
        .write_buffer(&camera_buffer, 0, bytemuck::bytes_of(&camera));
    let buffers = runs.map(|(_, instances)| batch.create_instance_buffer(gpu, instances));
    let view = destination.create_view(&wgpu::TextureViewDescriptor::default());
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Dropship loadout overlay"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        // The passthrough pipeline declares a depth state it never uses.
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    for ((texture, _), buffer) in runs.iter().zip(&buffers) {
        if let (Some(texture), Some((buffer, count))) = (texture, buffer) {
            batch.draw_passthrough_range_bound(
                &mut pass,
                texture,
                buffer,
                &camera_group,
                0,
                *count,
            );
        }
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::map::basic::parse_basic_section;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::object_type::ObjectCategory;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::dropship_loadout::LoadoutType;
    use crate::sim::house_state::HouseState;

    fn world() -> (Simulation, RuleSet, [InternedId; 3]) {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n1=E2\n[E1]\nCost=200\nTechLevel=1\n[E2]\nCost=100\nTechLevel=1\n",
        ))
        .unwrap();
        let basic = parse_basic_section(&IniFile::from_str("[Basic]\nStartingDropships=1\n"));
        let mut sim = Simulation::with_seed(7);
        let ids = ["Ann", "Bob", "Watcher"].map(|name| sim.intern(name));
        for (index, id) in ids.into_iter().enumerate() {
            sim.houses_mut_for_test().register(HouseState::new(
                id,
                index as i32,
                None,
                true,
                1000,
                10,
            ));
        }
        sim.read_map_dropship_loadouts(&basic, &rules);
        sim.session_mut_for_test()
            .install_observer_houses_for_test(vec![ids[2]]);
        (sim, rules, ids)
    }

    #[test]
    fn picks_group_by_type_in_slot_order() {
        let (sim, rules, [ann, _, _]) = world();
        let keys = sim.session().dropship_loadouts();
        let mut draft = sim.dropship_draft(ann);
        for id in ["E2", "E1", "E2"] {
            let ty = LoadoutType {
                category: ObjectCategory::Infantry,
                id: id.to_owned(),
            };
            assert!(draft.add(keys, &rules, &ty));
        }
        assert_eq!(units(&draft), [("E2".to_owned(), 2), ("E1".to_owned(), 1)]);
    }

    #[test]
    fn every_player_has_a_row_and_the_observer_has_none() {
        let (mut sim, rules, [ann, _, _]) = world();
        sim.commit_dropship_loadout(ann, &[], &rules);
        let rows = rows(&sim, |house| {
            (sim.interner().resolve(house).to_owned(), WHITE)
        });
        let names: Vec<_> = rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["Ann", "Bob"]);
        // Bob still chooses: no unit yet, and every credit.
        assert!(!rows[1].ready);
        assert!(rows[1].units.is_empty());
        assert_eq!((rows[1].credits, rows[1].taken), (1000, 0));
        assert_eq!(rows[1].slots, 5);
        assert!(rows[0].ready);
    }

    #[test]
    fn only_a_game_that_watches_shows_the_overlay() {
        let (mut sim, _, [ann, _, watcher]) = world();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(ann));
        assert!(!watches(&sim, false));
        assert!(watches(&sim, true), "a replay");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(watcher));
        assert!(watches(&sim, false), "an observer House");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(ann));
        sim.install_watcher();
        assert!(watches(&sim, false), "a live watcher");
    }

    #[test]
    fn too_many_unit_types_leave_the_last_place_for_the_rest() {
        assert_eq!(shown_units(3, 5.0 * ICON_STEP), 3);
        assert_eq!(shown_units(5, 5.0 * ICON_STEP), 5);
        assert_eq!(shown_units(9, 5.0 * ICON_STEP), 4);
        assert_eq!(shown_units(2, 0.0), 0);
    }

    #[test]
    fn the_header_tells_the_shared_wait() {
        assert_eq!(
            status(&Wait::Choosing(Some(42))),
            "Dropship loadouts - Choosing: 42"
        );
        assert_eq!(
            status(&Wait::Choosing(None)),
            "Dropship loadouts - Choosing"
        );
        assert_eq!(
            status(&Wait::Starting(3)),
            "Dropship loadouts - Starting in 3"
        );
    }

    #[test]
    fn the_overlay_keeps_unit_counts_and_rows_without_a_cameo_atlas() {
        let glyphs: Vec<_> = (0x20u16..=0x7e).map(|ch| (ch, 6)).collect();
        let font = crate::render::bit_font::tests::make_test_font(&glyphs, 4);
        let (sim, _, _) = world();
        let mut rows = rows(&sim, |house| (sim.interner().resolve(house).to_owned(), WHITE));
        rows[0].units.push(("E1".to_owned(), 2));
        rows[0].taken = 2;
        let panel = layout(&font, None, "Loadout", &rows, [0.0; 2], 480.0, 1.0);
        assert_eq!(panel.size, [480.0, HEADER + 2.0 * ROW]);
        assert!(panel.pictures.is_empty());
        assert_eq!(panel.plates.len(), 1, "the pair still has a count label");
        assert!(panel.plates[0].position[1] >= HEADER);
        assert!(panel.plates[0].position[1] < HEADER + ROW);
        assert!(
            panel.fills.iter().all(|fill| fill.position[0] + fill.size[0] <= panel.size[0])
        );
    }

    /// Draws a sample panel with the retail pictures and font into
    /// `VERA20K_LOADOUT_OVERLAY_OUTPUT` (a PNG path), to look at.
    #[test]
    #[ignore = "requires a retail RA2/YR install (RA2_DIR) and a GPU"]
    fn retail_overlay_picture() {
        use crate::app::loading::init_helpers::build_sidebar_cameo_atlas;
        use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};

        const SIZE: [u32; 2] = [1280, 720];
        let retail = std::path::PathBuf::from(std::env::var_os("RA2_DIR").expect("RA2_DIR"));
        let assets = AssetManager::new(&retail, MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let (mut rules, _, art, _) =
            crate::app::loading::init_helpers::load_rules_with_merged_ini(&assets, None, None)
                .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        let gpu = GpuContext::new_offscreen((SIZE[0], SIZE[1]), wgpu::Backends::all()).unwrap();
        let batch = BatchRenderer::new(&gpu);
        let atlas = build_sidebar_cameo_atlas(&gpu, &batch, &assets, Some(&rules));
        assert!(atlas.is_some());
        let fnt = assets.get("GAME.FNT").expect("GAME.FNT");
        let fnt = crate::assets::fnt_file::FntFile::from_bytes(&fnt).unwrap();
        let font = BitFont::from_fnt(gpu.device(), gpu.queue(), &batch, &fnt);
        let fill = batch.create_texture(&gpu, &[255; 4], 1, 1);
        let row = |name: &str, rgb, ready, credits, units: &[(&str, u32)]| Row {
            name: name.to_owned(),
            rgb,
            ready,
            credits,
            taken: units.iter().map(|(_, count)| *count as usize).sum(),
            slots: 10,
            units: units.iter().map(|(id, n)| ((*id).to_owned(), *n)).collect(),
        };
        let rows = [
            row(
                "Player one",
                [0.9, 0.1, 0.1],
                false,
                4300,
                &[("HTNK", 3), ("E2", 4), ("FLAKT", 1)],
            ),
            row(
                "Player two",
                [0.2, 0.4, 1.0],
                true,
                250,
                &[
                    ("MTNK", 2),
                    ("E1", 3),
                    ("GGI", 1),
                    ("SREF", 1),
                    ("ENGINEER", 1),
                    ("FV", 2),
                ],
            ),
            row(
                "A player with a long name",
                [0.6, 0.2, 0.8],
                false,
                10000,
                &[],
            ),
        ];
        let panel = layout(
            &font,
            atlas.as_ref(),
            &status(&Wait::Choosing(Some(42))),
            &rows,
            [4.0, 4.0],
            SIZE[0] as f32 - 180.0,
            1.0,
        );
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("Loadout overlay picture"),
            texture_binding_view_dimension: None,
            size: wgpu::Extent3d {
                width: SIZE[0],
                height: SIZE[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: gpu.surface_format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        let view = texture.create_view(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Ground colour"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.33,
                        g: 0.40,
                        b: 0.24,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }));
        encode(
            &gpu,
            &batch,
            [
                (Some(&fill), &panel.fills),
                (atlas.as_ref().map(|atlas| &atlas.texture), &panel.pictures),
                (Some(&fill), &panel.plates),
                (Some(font.atlas()), &panel.texts),
            ],
            &mut encoder,
            &texture,
            &gpu.create_depth_texture(),
        );
        let read = crate::render::frame_readback::PendingTextureReadback::encode(
            gpu.device(),
            &mut encoder,
            &texture,
            gpu.config().format,
            SIZE[0],
            SIZE[1],
        )
        .unwrap();
        let submission = gpu.queue().submit([encoder.finish()]);
        let mut pixels = read
            .finish(gpu.device(), submission, std::time::Duration::from_secs(20))
            .unwrap();
        if let Some(path) = std::env::var_os("VERA20K_LOADOUT_OVERLAY_OUTPUT") {
            // The readback is BGRA.
            pixels
                .chunks_exact_mut(4)
                .for_each(|pixel| pixel.swap(0, 2));
            let kind = image::ColorType::Rgba8;
            image::save_buffer(path, &pixels, SIZE[0], SIZE[1], kind).unwrap();
        }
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
}
