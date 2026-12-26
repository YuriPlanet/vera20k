//! The match's selection drawer. Placement and pointer capture live here, not
//! in the simulation. A specialist instrument can replace the order grid.
mod docking;
mod instrument;
mod selection;

use super::radar_coverage::{
    RadarCoverage,
    controls::Key,
    steering::{Mode, Order, direction},
};
use super::render::GameRenderCtx;
use crate::app::input::state::MatchInputState;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::ui::sidebar::{Rect, SidebarFrame};
pub use selection::Command;
use selection::Selection;

type Tint = [f32; 3];

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Dismiss,
    Issue(Command),
    Isolate(Vec<u64>),
}

#[derive(Default)]
pub struct UnitPanel {
    selection: Selection,
    captured_world: Option<(u64, u64)>,
    layout: Option<Layout>,
    placement: docking::Placement,
    captured: [bool; 3],
    pressed: Option<Press>,
    pending: Option<Action>,
    radio: bool,
    page: usize,
    order_page: usize,
    slots: Vec<(Rect, Hit)>,
    fills: Vec<SpriteInstance>,
    cameos: Vec<SpriteInstance>,
    over: Vec<SpriteInstance>,
    labels: Vec<SpriteInstance>,
}

#[derive(Clone, Copy)]
struct Press {
    hit: Hit,
    at: (f32, f32),
    aim: Option<u16>,
}

impl Press {
    /// The drag starts at the pointer, even if Hold was pressed off-centre.
    /// Keep a small dead zone so a slightly unsteady click still just locks.
    fn aim_at(&mut self, cursor: (f32, f32), scale: f32) -> Option<u16> {
        let dx = cursor.0 - self.at.0;
        let dy = cursor.1 - self.at.1;
        if dx.hypot(dy) < 6. * scale {
            return None;
        }
        // A cell projects to 30 pixels across and 15 down. Undo that
        // foreshortening before converting the drag to a map bearing.
        let bearing = direction([dx + 2. * dy, 2. * dy - dx]);
        (self.aim.replace(bearing) != Some(bearing)).then_some(bearing)
    }
}

impl UnitPanel {
    /// Reserve exactly the drawn slots and the thumb, including a collapsed
    /// bar's thumb on the right. A mod can leave gaps or add more orders.
    pub(super) fn reserve_strip(
        &mut self,
        frame: SidebarFrame,
        bar: Option<&(
            crate::ui::sidebar::command_bar::CommandBarLayout,
            Vec<Option<usize>>,
        )>,
    ) {
        self.placement.commands_end = bar.map(|(layout, slots)| {
            let last = slots
                .iter()
                .take(layout.tile_count)
                .rposition(Option::is_some)
                .and_then(|slot| layout.slot(slot))
                .unwrap_or(layout.left_cap);
            let [x, _, w, _] = frame.bar_rect_to_frame_px(last);
            (x + w) as f32
        });
    }

    pub(super) fn reserve_panels(&mut self, panels: impl Iterator<Item = Rect>) {
        self.placement.reserved.clear();
        self.placement.reserved.extend(panels);
    }

    fn holding(&self) -> bool {
        self.pressed.is_some_and(|press| press.hit == HOLD)
    }

    /// A grab is tied to one frame's pixel coordinates. If the sidebar
    /// moves, release the grab but still swallow the original button-up.
    fn place(&mut self, frame: SidebarFrame) -> Option<Layout> {
        if self.layout.is_some_and(|l| l.frame != frame) {
            self.placement.cancel();
            self.pressed = None;
        }
        let next = self.placement.layout(frame);
        if !self.placement.held() && self.layout.map(|l| l.area) != next.map(|l| l.area) {
            // A control moved while the button was held. Consume the release
            // without giving a different key or a map target the click.
            self.pressed = None;
        }
        self.layout = next;
        if self.layout.is_none() {
            self.placement.cancel();
            self.pressed = None;
        }
        self.layout
    }

    pub fn escape_closes(&self) -> bool {
        self.radio && self.visible()
    }

    pub fn visible(&self) -> bool {
        self.layout.is_some()
    }

    pub(super) fn take_action(&mut self) -> Option<Action> {
        self.pending.take()
    }

    pub fn selection_matches(&self, ids: &[u64]) -> bool {
        self.selection.ids == ids
    }

    fn hit(&self, cursor: (f32, f32)) -> Option<Hit> {
        let layout = self.layout?;
        let [x, y] = layout.local(cursor);
        let chrome = layout.hit(cursor, self.radio)?;
        Some(if chrome == Hit::Case || chrome == Hit::Grip {
            let hit = self
                .slots
                .iter()
                .find(|(r, h)| r.contains(x, y) && (chrome == Hit::Case || *h == Hit::LowFuel));
            hit.map_or(chrome, |(_, hit)| *hit)
        } else {
            chrome
        })
    }

    fn reset_keys(&mut self) {
        self.page = 0;
        self.order_page = 0;
        self.slots.clear();
        if !self.placement.held() {
            // Swallow the original release without aiming at or ordering a new unit.
            self.pressed = None;
        }
    }

    fn change_selection(&mut self, next: Selection) {
        if self.selection.ids != next.ids {
            self.reset_keys();
        }
        self.selection = next;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Case,
    Grip,
    Resize(i8, i8),
    Toggle,
    Close,
    Radar(Key),
    Order(Command),
    Group(usize),
    LowFuel,
    Page(usize),
    More(usize),
}

const HOLD: Hit = Hit::Radar(Key::Order(Order::Mode(Mode::Hold)));
const KEYS: [Hit; 9] = [
    Hit::Radar(Key::Order(Order::Mode(Mode::Auto))),
    Hit::Radar(Key::Order(Order::Mode(Mode::Spin))),
    Hit::Radar(Key::Order(Order::Mode(Mode::AirTrack))),
    HOLD,
    Hit::Radar(Key::Order(Order::Scan)),
    Hit::Radar(Key::Width),
    Hit::Radar(Key::Raise),
    Hit::Radar(Key::Level),
    Hit::Radar(Key::Lower),
];

#[derive(Clone, Copy)]
struct Layout {
    area: Rect,
    scale: f32,
    frame: SidebarFrame,
    docked: bool,
    expanded: bool,
}

impl Layout {
    fn local(self, (x, y): (f32, f32)) -> [f32; 2] {
        [
            (x - self.area.x) / self.scale,
            (y - self.area.y) / self.scale,
        ]
    }

    fn hit(self, at: (f32, f32), radio: bool) -> Option<Hit> {
        if !self.area.contains(at.0, at.1) {
            return None;
        }
        let [x, y] = self.local(at);
        if let Some(edge) = self.resize_hit(x, y) {
            return Some(edge);
        }
        if self.toggle_rect().contains(x, y) {
            return Some(if self.can_expand() {
                Hit::Toggle
            } else {
                Hit::Case
            });
        }
        if self.close_rect().contains(x, y) {
            return Some(Hit::Close);
        }
        if radio {
            if self.pin_rect().contains(x, y) {
                return Some(Hit::Radar(Key::Pin));
            }
            for (i, action) in KEYS.into_iter().enumerate() {
                if self.action_rect(i).contains(x, y) {
                    return Some(action);
                }
            }
        }
        if y <= self.grip_y() + 20. {
            return Some(Hit::Grip);
        }
        Some(Hit::Case)
    }
}

impl UnitPanel {
    pub fn over_controls(&self, x: f32, y: f32) -> bool {
        self.control_grabbed() || self.layout.is_some_and(|layout| layout.area.contains(x, y))
    }

    /// Pointer ownership while the input dispatcher waits for a release.
    pub fn button_captured(&self, right: bool) -> bool {
        self.captured[usize::from(right)]
    }

    /// A drag from the grip or Hold owns motion outside the panel too.
    pub fn control_grabbed(&self) -> bool {
        self.placement.held() || self.holding()
    }

    pub fn control_dragging(&self) -> bool {
        self.placement.dragging() || self.pressed.is_some_and(|p| p.aim.is_some())
    }

    fn refresh_control_placement(&mut self) {
        if let Some(layout) = self.layout {
            self.layout = self.placement.layout(layout.frame);
        }
        self.slots.clear();
    }

    pub(super) fn cancel_control_gesture(&mut self) {
        self.captured.fill(false);
        self.pressed = None;
        self.pending = None;
        if self.control_grabbed() {
            self.placement.cancel();
            self.refresh_control_placement();
        }
    }

    pub(super) fn control_motion(&mut self, cursor: (f32, f32), radar: &mut RadarCoverage) -> bool {
        let Some(layout) = self.layout else {
            return false;
        };
        if self.placement.held() {
            self.placement.motion(layout.frame, cursor);
            self.refresh_control_placement();
            return true;
        }
        let Some(press) = self.pressed.as_mut().filter(|p| p.hit == HOLD) else {
            return false;
        };
        if let Some(bearing) = press.aim_at(cursor, layout.scale) {
            radar.operate(Key::Order(Order::Point(bearing)));
        }
        true
    }

    pub(super) fn control_button(
        &mut self,
        cursor: (f32, f32),
        button: usize,
        pressed: bool,
        radar: &mut RadarCoverage,
    ) -> bool {
        let grabbed = self.control_grabbed();
        if button >= self.captured.len() {
            return false;
        };
        if !pressed {
            let owned = std::mem::take(&mut self.captured[button]);
            if button == 0 && owned && self.holding() {
                self.control_motion(cursor, radar);
            }
            let down = if button == 0 {
                self.pressed.take().map(|p| p.hit)
            } else {
                None
            };
            if owned && button == 0 && self.placement.held() {
                if let Some(layout) = self.layout {
                    self.placement.motion(layout.frame, cursor);
                    self.placement.release();
                    self.refresh_control_placement();
                } else {
                    self.placement.cancel();
                }
            } else if owned
                && let Some(hit) = down
                && let Some(layout) = self.layout
                && self.hit(cursor) == Some(hit)
            {
                match hit {
                    Hit::Close => self.pending = Some(Action::Dismiss),
                    Hit::Order(order) if self.selection.orders.keys.contains(&order) => {
                        self.pending = Some(Action::Issue(order));
                    }
                    Hit::LowFuel => {
                        let ids: Vec<_> = self
                            .selection
                            .groups
                            .iter()
                            .flat_map(|g| g.low_fuel.iter().copied())
                            .collect();
                        if !ids.is_empty() {
                            self.pending = Some(Action::Isolate(ids));
                        }
                    }
                    Hit::Group(index) => {
                        if let Some(group) = self.selection.groups.get(index) {
                            self.pending = Some(Action::Isolate(group.ids.clone()));
                        }
                    }
                    Hit::Page(page) => {
                        self.page = page;
                        self.slots.clear();
                    }
                    Hit::More(page) => {
                        self.order_page = page;
                        self.slots.clear();
                    }
                    Hit::Toggle => {
                        self.placement.toggle(layout);
                        self.refresh_control_placement();
                    }
                    _ => {}
                }
            }
            return owned;
        }
        if grabbed {
            self.captured[button] = true;
            return true;
        }
        let Some((layout, hit)) = self
            .layout
            .and_then(|l| self.hit(cursor).map(|hit| (l, hit)))
        else {
            self.captured[button] = false;
            return false;
        };
        self.captured[button] = true;
        if button == 0 {
            self.pressed = Some(Press {
                hit,
                at: cursor,
                aim: None,
            });
            match hit {
                Hit::Grip | Hit::Resize(..) => self.placement.begin(layout, cursor, hit),
                Hit::Radar(key) => radar.operate(key),
                _ => {}
            }
        }
        true
    }

    pub(super) fn bounds(&self) -> Option<crate::ui::shell::geom::RectPx> {
        let Rect { x, y, w, h } = self.layout?.area;
        Some(crate::ui::shell::geom::RectPx::new(
            x as i32, y as i32, w as i32, h as i32,
        ))
    }

    pub(super) fn layers(&self) -> [(&'static str, &[SpriteInstance]); 4] {
        [
            ("unit_panel", &self.fills),
            ("unit_cameos", &self.cameos),
            ("unit_badges", &self.over),
            ("unit_labels", &self.labels),
        ]
    }

    pub(super) fn draw(
        &mut self,
        frame: SidebarFrame,
        input: &MatchInputState,
        font: &BitFont,
        coverage: &RadarCoverage,
    ) {
        self.fills.clear();
        self.labels.clear();
        self.over.clear();
        self.cameos.clear();
        if self.selection.groups.is_empty() || input.building_placement_issuer().is_some() {
            self.radio = false;
            self.layout = None;
            self.placement.cancel();
            self.pressed = None;
            return;
        }
        let selection = &self.selection;
        let radio = selection.groups.len() == 1
            && coverage.controls.current.is_some()
            && selection.ids.len() == coverage.controls.selection.len()
            && selection
                .ids
                .iter()
                .all(|id| coverage.controls.selection.binary_search(id).is_ok());
        if self.radio != radio {
            self.reset_keys();
            self.radio = radio;
        }
        let Some(layout) = self.place(frame) else {
            return;
        };
        let cursor = (input.cursor_x(), input.cursor_y());
        let hover = if self.placement.held() || self.holding() {
            self.pressed.map(|p| p.hit)
        } else {
            self.hit(cursor)
        };
        self.slots.clear();
        let mut face = Face {
            fills: &mut self.fills,
            labels: &mut self.labels,
            slots: &mut self.slots,
            cameos: &mut self.cameos,
            over: &mut self.over,
            font,
            layout,
            hover,
            pressed: self.pressed.map(|p| p.hit),
            camera: [input.camera_x().round(), input.camera_y().round()],
        };
        let readout = radio.then(|| coverage.readout(layout.expanded)).flatten();
        face.paint(
            &self.selection,
            input,
            readout,
            self.placement.dragging(),
            &mut self.page,
            &mut self.order_page,
        );
    }
}

impl super::state::MatchPresentationState {
    /// Keep the same unit facts for every draw of a published frame. A run of
    /// threaded ticks refreshes them before each handoff, even if no draw got
    /// to see the live world. The pointer and layout stay interactive.
    pub fn capture_unit_selection(
        &mut self,
        host: &crate::app::match_runtime::sim_host::SimHost,
        strings: &crate::app::strings::Strings,
        selected: &[u64],
    ) {
        if host.is_lent() {
            return;
        }
        // A paused world or a fast display can draw a single tick repeatedly.
        // An input-side selection change must still take effect immediately.
        let generation = (host.scenario_generation(), host.world_generation());
        let panel = self.unit_panel();
        if panel.captured_world == Some(generation) && panel.selection_matches(selected) {
            return;
        }
        let selection = Selection::read(self, host, strings, selected).unwrap_or_default();
        let panel = self.unit_panel_mut();
        panel.change_selection(selection);
        panel.captured_world = Some(generation);
    }
}

pub(super) fn present(state: &mut GameRenderCtx<'_>, selected: &[u64]) {
    if !state.config.unit_command_panel_enabled() {
        return;
    }
    state.match_state.match_presentation.capture_unit_selection(
        state.match_state.sim_runtime,
        state.strings,
        selected,
    );
    let world = &mut state.match_state;
    let panel = world.match_presentation.unit_panel();
    if panel.selection.ids.is_empty() && !panel.visible() {
        return;
    }
    let frame = super::sidebar_surface::sidebar_frame(
        state.platform,
        state.settings,
        state.renderer,
        state.frontend.screen,
        world.match_presentation.sidebar_layout_spec(),
    );
    world.match_presentation.draw_unit_panel(
        frame,
        world.input,
        &state.renderer.bit_font,
        world.ui_modules.as_ref(),
    );
}

struct Face<'a> {
    slots: &'a mut Vec<(Rect, Hit)>,
    cameos: &'a mut Vec<SpriteInstance>,
    over: &'a mut Vec<SpriteInstance>,
    hover: Option<Hit>,
    fills: &'a mut Vec<SpriteInstance>,
    labels: &'a mut Vec<SpriteInstance>,
    font: &'a BitFont,
    layout: Layout,
    pressed: Option<Hit>,
    camera: [f32; 2],
}

impl Face<'_> {
    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, tint: Tint) {
        self.fills.push(self.rectangle(Rect { x, y, w, h }, tint));
    }

    fn rectangle(&self, Rect { x, y, w, h }: Rect, tint: Tint) -> SpriteInstance {
        let s = self.layout.scale;
        let a = self.layout.area;
        let left = (x * s).round();
        let top = (y * s).round();
        SpriteInstance {
            position: [a.x + left + self.camera[0], a.y + top + self.camera[1]],
            size: [((x + w) * s).round() - left, ((y + h) * s).round() - top],
            uv_size: [1.; 2],
            tint,
            alpha: 1.,
            depth: 0.00038,
            ..Default::default()
        }
    }

    fn label(&mut self, r: Rect, text: &str, ink: Tint) {
        self.text(r, text, ink, 0.5);
    }

    fn text(&mut self, r: Rect, text: &str, ink: Tint, align: f32) {
        if text.is_empty() || r.w <= 0. {
            return;
        }
        let s = self.layout.scale;
        let width = r.w.max(1.) as u32;
        let fit = self.font.first_fit(|font| font.text_width(text) <= width);
        let shortened;
        let (fit, text) = match fit {
            Ok(fit) => (fit, text),
            Err(tightest) => {
                shortened = self.font.fitted(tightest, |font| {
                    font.truncate_with_ellipsis(text, width, "...")
                });
                (tightest, shortened.as_str())
            }
        };
        let a = self.layout.area;
        let camera = self.camera;
        let glyphs = self.font.fitted(fit, |font| {
            let x = r.x + (r.w - font.text_width(text) as f32) * align;
            let y = r.y + (r.h - font.cell_height()) * 0.5;
            font.build_text(
                text,
                a.x + (x * s).round(),
                a.y + (y * s).round(),
                s,
                0.00031,
                ink,
                camera,
            )
        });
        self.labels.extend(glyphs);
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests;

#[cfg(all(test, tests_app_presentation))]
mod selection_tests;
