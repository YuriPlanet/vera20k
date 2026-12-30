//! Common casing, recessed production portraits and switches. The same local
//! rectangles drive input, both at the end of the strip and in a free window.
use super::super::health_templates::HealthBand;
use super::super::radar_coverage::{controls::Readout, steering::MAX_TILT};
use super::super::sidebar_build::place_canvas_crop_in_slot;
use super::selection::{FuelBuilding, Group, Portrait, Selection};
use super::{Command, Face, Hit, KEYS, Key, Mode, Order, Rect, Tint};
use crate::app::input::state::MatchInputState;
use crate::render::batch::SpriteInstance;
use crate::sim::world::{FlightLoad, FuelFlow};

const fn rgb(c: u32) -> Tint {
    [
        ((c >> 16) & 255) as f32 / 255.,
        ((c >> 8) & 255) as f32 / 255.,
        (c & 255) as f32 / 255.,
    ]
}
const FACE: Tint = rgb(0x081325);
const EDGE: Tint = rgb(0x344965);
const HEAD: Tint = rgb(0x0b1530);
const EVEN: Tint = rgb(0x050e21);
const ODD: Tint = rgb(0x08132b);
const RULE: Tint = rgb(0x192743);
const ICE: Tint = rgb(0xd3e5fa);
const YELLOW: Tint = rgb(0xf8fc00);
const MUTE: Tint = rgb(0x869dbb);
const GREEN: Tint = rgb(0x78e897);
const ORANGE: Tint = rgb(0xff9c78);
const ACCENT: Tint = rgb(0x78c8ff);

// Top reflection, shoulders, centre and bottom reflection. These are the
// native Treasury tab colours. Only the active tab has a thin blue foot.
const ACTIVE: [u32; 7] = [
    0x3777ab, 0x1e568e, 0x1b558e, 0x0e4178, 0x0a325e, 0x103a6b, 0x1d5389,
];
const IDLE: [u32; 7] = [
    0x233b54, 0x1a2b43, 0x192b42, 0x142339, 0x101e33, 0x142338, 0x192a42,
];
const HOT: [u32; 7] = [
    0x4098db, 0x2675c1, 0x2575c5, 0x135eb3, 0x0d4f9f, 0x1058ab, 0x277ac7,
];
const PRESS: [u32; 7] = [
    0x09224a, 0x0e3974, 0x0d3774, 0x0a316d, 0x082962, 0x0e3876, 0x143e78,
];
const DISABLED: [u32; 7] = [
    0x223249, 0x203046, 0x1f2e43, 0x1a293d, 0x152338, 0x17253a, 0x1a283c,
];
const ACTION: [u32; 7] = [
    0x4387c4, 0x2361a9, 0x2161ae, 0x144fa0, 0x0b3981, 0x0e448f, 0x1b59a4,
];
const CLOSE: [u32; 7] = [
    0xd76e44, 0xb84a31, 0xb9482e, 0xa43021, 0x78181b, 0xa02e1e, 0xc25030,
];

fn mix(a: Tint, b: Tint, f: f32) -> Tint {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * f)
}

fn box_at(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

impl Face<'_> {
    fn soft_key(
        &mut self,
        rect: Rect,
        hit: Hit,
        hover: Option<Hit>,
        label: &str,
        active: bool,
        enabled: bool,
    ) {
        if enabled && matches!(hit, Hit::Order(_) | Hit::Page(_) | Hit::More(_)) {
            self.slots.push((rect, hit));
        }
        let Rect { x, y, w, h } = rect;
        let hot = enabled && hover == Some(hit);
        let down = hot && self.pressed == Some(hit);
        let primary = matches!(
            hit,
            Hit::Order(Command::Deploy | Command::Pack | Command::Fire | Command::Unload)
                | Hit::Radar(Key::Order(Order::Scan))
        );
        let tones = if !enabled {
            DISABLED
        } else if hot && hit == Hit::Close {
            CLOSE
        } else if down {
            PRESS
        } else if hot {
            HOT
        } else if primary {
            ACTION
        } else if active {
            ACTIVE
        } else {
            IDLE
        };
        let foot = if active && enabled {
            if hot { rgb(0xabecff) } else { rgb(0x58a5eb) }
        } else {
            mix(rgb(tones[6]), EVEN, 0.52)
        };
        for (i, (a, b, cut)) in [
            (1., 2., 2.),
            (2., 3., 1.),
            (3., 5., 0.),
            (5., 8., 0.),
            (8., 13., 0.),
            (13., 17., 0.),
            (17., 19., 1.),
        ]
        .into_iter()
        .enumerate()
        {
            self.fill(x + cut, y + a, w - 2. * cut, b - a, rgb(tones[i]));
        }
        for dx in [0., w - 2.] {
            self.fill(x + dx, y + 3., 2., h - 7., mix(rgb(tones[4]), EVEN, 0.20));
        }
        let cut = if active { 4. } else { 2. };
        self.fill(x + cut, y + h - 2., w - 2. * cut, 1., foot);
        let ink = if !enabled {
            MUTE
        } else if hot {
            rgb(0xffffff)
        } else if hit == Hit::Close {
            rgb(0xe5bcc0)
        } else if active || primary {
            YELLOW
        } else {
            ICE
        };
        let nudge = if down { 1. } else { 0. };
        if !label.is_empty() {
            self.label(box_at(x + 2., y + nudge, w - 4., h), label, ink);
        } else {
            let cx = (x + w * 0.5).floor();
            let up = hit == Hit::Radar(Key::Raise) || (hit == Hit::Toggle && !self.layout.expanded);
            let close = hit == Hit::Close;
            for j in 0..if close { 9 } else { 6 } {
                let row = j as f32;
                let dx = if close {
                    row - 4.
                } else if up {
                    row
                } else {
                    5. - row
                };
                let yy = y + if close { 6. } else { 7. } + row + nudge;
                for xx in [-dx, dx] {
                    self.fill(cx - 1. + xx, yy, 2., 1., ink);
                }
            }
        }
    }

    // The end cap masks only the blank part of the original strip. Keep its
    // native height even when a narrow screen has scaled down the drawer.
    fn end_cap(&mut self, cap: Rect) {
        let scale = self.layout.scale;
        let sx = cap.w / (28. * scale);
        let sy = cap.h / (32. * scale);
        let x0 = (cap.x - self.layout.area.x) / scale;
        let y0 = (cap.y - self.layout.area.y) / scale;
        self.fill(x0, y0, 28. * sx, 32. * sy, rgb(0x050916));
        for (right, y, h, palette) in [
            (
                27.,
                0.,
                32,
                [0x09084d, 0x040307, 0x040307, 0x040307, 0x160c13],
            ),
            (
                26.,
                1.,
                30,
                [0xffffff, 0xa5a0b1, 0x464355, 0x494451, 0x13101c],
            ),
            (
                24.,
                3.,
                26,
                [0x676880, 0x83818f, 0x393441, 0x51485b, 0x11111b],
            ),
            (
                14.,
                8.,
                16,
                [0x161525, 0xffffff, 0xa39cae, 0x564d66, 0x130d20],
            ),
            (
                12.,
                10.,
                13,
                [0xbab4c8, 0x928d9e, 0x565366, 0x38374c, 0x252239],
            ),
        ] {
            let radius = h as f32 * 0.5;
            for line in 0..h {
                let f = line as f32 * 4. / (h - 1) as f32;
                let i = (f as usize).min(3);
                let color = mix(rgb(palette[i]), rgb(palette[i + 1]), f - i as f32);
                let d = line as f32 + 0.5 - radius;
                let width = (right - radius + (radius * radius - d * d).max(0.).sqrt()).round();
                self.fill(x0, y0 + (y + line as f32) * sy, width * sx, sy, color);
            }
        }
    }

    fn frame(&mut self, dragging: bool) {
        let l = self.layout;
        let (w, h) = (l.width(), l.height());
        if let Some(cap) = l.cap() {
            self.end_cap(cap);
        }
        self.fill(0., 0., w, h, rgb(0x030713));
        self.fill(1., 1., w - 2., h - 2., if dragging { ACCENT } else { EDGE });
        self.fill(2., 2., w - 4., h - 4., FACE);
        self.fill(2., 2., w - 4., 1., rgb(0x7d899f));
        self.fill(2., 3., 1., h - 6., rgb(0x586880));
        self.fill(3., h - 3., w - 5., 1., rgb(0x14192a));
        let top = l.grip_y() + 21.;
        self.fill(4., 4., w - 8., top - 4., HEAD);
        for i in 0..9 {
            self.fill(
                4.,
                4. + i as f32,
                w - 8.,
                1.,
                mix(rgb(0x223851), HEAD, i as f32 / 9.),
            );
        }
        self.fill(4., top, w - 8., 1., RULE);
        self.fill(4., top + 1., w - 8., l.footer() - top - 4., EVEN);
        self.fill(4., l.footer() - 3., w - 8., 1., EDGE);
        self.fill(4., l.footer() - 2., w - 8., h - l.footer() - 2., ODD);
        for (x, y) in [(2., 2.), (w - 5., 2.), (2., h - 5.), (w - 5., h - 5.)] {
            self.fill(x, y, 3., 3., rgb(0x324255));
            self.fill(x, y, 2., 1., rgb(0xb1b5bc));
            self.fill(x + 1., y + 1., 1., 1., FACE);
        }
        if l.expanded {
            for k in [4, 8, 12] {
                for i in 0..=k {
                    self.fill(w - 5. - i as f32, h - 5. - (k - i) as f32, 1., 1., MUTE);
                }
            }
        }
        for (rect, hit) in [(l.toggle_rect(), Hit::Toggle), (l.close_rect(), Hit::Close)] {
            self.soft_key(
                rect,
                hit,
                self.hover,
                "",
                false,
                hit != Hit::Toggle || l.can_expand(),
            );
        }
    }

    fn heading(&mut self, name: &str, status: &str, ink: Tint, dragging: bool) {
        let l = self.layout;
        let x = l.inset() + 3.;
        let y = l.grip_y() + 1.;
        let message = match self.hover {
            Some(Hit::Grip) if dragging && l.docked => "Release to dock",
            Some(Hit::Grip) if l.expanded => "Drag to dock",
            Some(Hit::Grip) => "Pull up to float",
            Some(Hit::Resize(..)) => "Resize",
            Some(Hit::Toggle) if l.expanded => "Dock",
            Some(Hit::Toggle) => "Float panel",
            Some(Hit::Close) => "Deselect",
            Some(Hit::Order(order)) => order.tip(),
            Some(Hit::LowFuel) => "Select low fuel",
            Some(Hit::Page(_)) => "More units",
            Some(Hit::More(_)) => "More orders",
            _ => status,
        };
        // Anchor the title on the left and the hint on the right. Either
        // can use the other's spare space before a long name has to be cut.
        let end = l.toggle_rect().x - 7.;
        let title = name.to_uppercase();
        let available = end - x - 18.;
        let title_width = self.font.text_width(&title) as f32;
        let status_width = (self.font.text_width(message) as f32)
            .min((available - title_width).max((available * 0.4).round()));
        let lamp = end - status_width - 10.;
        self.text(
            box_at(x, y, available - status_width, 18.),
            &title,
            YELLOW,
            0.,
        );
        self.fill(lamp, y + 5., 6., 8., rgb(0x010713));
        self.fill(lamp + 1., y + 6., 4., 6., ink);
        self.fill(lamp + 1., y + 6., 4., 1., mix(ink, ICE, 0.65));
        self.text(
            box_at(lamp + 10., y, status_width, 18.),
            message,
            if self.hover.is_some_and(|v| v != Hit::Case) {
                ICE
            } else {
                ink
            },
            1.,
        );
    }

    fn portrait(&mut self, r: Rect, p: &Portrait) {
        let s = self.layout.scale;
        let a = self.layout.area;
        let slot = box_at(a.x + r.x * s, a.y + r.y * s, r.w * s, r.h * s);
        if let Some(entry) = p.cameo
            && let Some(placed) = place_canvas_crop_in_slot(
                slot,
                entry.canvas_size,
                entry.crop_origin,
                entry.pixel_size,
                self.camera,
            )
        {
            self.cameos.push(SpriteInstance {
                position: [placed.x, placed.y],
                size: [placed.w, placed.h],
                uv_origin: entry.uv_origin,
                uv_size: entry.uv_size,
                tint: [1.; 3],
                alpha: 1.,
                depth: 0.00036,
                ..Default::default()
            });
        } else {
            // A mod need not provide production art for scenario-only types.
            self.label(r, &p.name, ICE);
        }
    }

    fn bezel(&mut self, r: Rect, group: &Group, index: Option<usize>) {
        let Rect { x, y, w, h } = r;
        let focused = index.is_some_and(|i| self.hover == Some(Hit::Group(i)));
        if let Some(i) = index {
            self.slots.push((box_at(x, y, w, h + 7.), Hit::Group(i)));
        }
        let rim = if focused { ACCENT } else { rgb(0x77859c) };
        self.fill(x, y, w, h, rgb(0x252f48));
        self.fill(x, y, w - 1., h - 1., rim);
        self.fill(x + 1., y + 1., w - 2., h - 2., rgb(0x141a28));
        self.fill(x + 2., y + 2., w - 4., h - 4., rgb(0x01040b));
        self.fill(x + 3., y + h - 2., w - 6., 1., EDGE);
        for dx in [0., w - 5.] {
            for dy in [0., h - 1.] {
                self.fill(x + dx, y + dy, 5., 1., if focused { YELLOW } else { ICE });
            }
        }
        for dx in [0., w - 1.] {
            self.fill(x + dx, y + 1., 1., 4., rim);
            self.fill(x + dx, y + h - 5., 1., 4., rim);
        }
        let pad = if index.is_some() { 2. } else { 4. };
        self.portrait(
            box_at(x + pad, y + pad, w - 2. * pad, h - 2. * pad),
            &group.portrait,
        );
        if index.is_some() || group.ids.len() > 1 {
            let count = format!("x{}", group.ids.len());
            let width = (self.font.text_width(&count) as f32 + 6.).min(w - 6.);
            let badge = box_at(x + w - width - 3., y + 3., width, 14.);
            self.over.push(self.rectangle(badge, rgb(0x081120)));
            self.label(badge, &count, YELLOW);
        }
        if let Some(g) = group.gauge {
            let tone = if g.level <= 200 {
                ORANGE
            } else {
                rgb(0xffcb67)
            };
            self.fill(x + 2., y + h - 3., w - 4., 2., HEAD);
            self.fill(
                x + 2.,
                y + h - 3.,
                (w - 4.) * f32::from(g.level) / 1000.,
                2.,
                tone,
            );
        }
        self.health(
            x + 2.,
            y + h + if index.is_none() { 1. } else { 0. },
            w - 4.,
            group,
        );
    }

    fn health(&mut self, x: f32, y: f32, w: f32, group: &Group) {
        let ratio = (group.health as f32 / group.strength.max(1) as f32).clamp(0., 1.);
        let segments = ((w - 3.) / 4.).floor() as usize;
        let live = (ratio * segments as f32).ceil() as usize;
        let tone = match group.band {
            HealthBand::Red => rgb(0xef5341),
            HealthBand::Yellow => rgb(0xf0bc35),
            HealthBand::Green => rgb(0x56cc65),
        };
        self.fill(x, y, w, 7., EDGE);
        self.fill(x + 1., y + 1., w - 2., 5., rgb(0x010510));
        let left = x + ((w - 4. * segments as f32 + 1.) * 0.5).floor();
        for i in 0..segments {
            let xx = left + i as f32 * 4.;
            self.fill(
                xx,
                y + 2.,
                3.,
                3.,
                if i < live { tone } else { rgb(0x192d3c) },
            );
            if i < live {
                self.fill(xx, y + 2., 3., 1., mix(tone, ICE, 0.38));
            }
        }
    }

    fn fuel_dial(&mut self, area: Rect, group: &Group) {
        let Some(g) = group.gauge else { return };
        let Rect { x, y, w, h } = area;
        if w <= 8. {
            return;
        }
        let hot = self.hover == Some(Hit::LowFuel);
        if !group.low_fuel.is_empty() {
            self.slots.push((area, Hit::LowFuel));
        }
        let ink = if hot {
            YELLOW
        } else if g.signal == FuelFlow::Offline || (group.flight.is_some() && g.level <= 200) {
            ORANGE
        } else if !matches!(
            g.signal,
            FuelFlow::Idle | FuelFlow::Parked | FuelFlow::Linked
        ) {
            GREEN
        } else if g.level <= 200 {
            ORANGE
        } else {
            rgb(0xffcb67)
        };
        let detail = if group.flight.is_some() {
            format!("{}%", g.level.div_ceil(10))
        } else if g.cargo {
            format!(
                "{}.{}/{} loads",
                g.remaining / 10,
                g.remaining % 10,
                group.max_loads
            )
        } else if g.level == 0 {
            "25% speed".to_string()
        } else {
            format!("{} cells", g.remaining)
        };
        let number = if w > 95. || group.flight.is_some() {
            self.font.text_width(&detail) as f32 + 5.
        } else {
            0.
        };
        let icon = if w - number >= 46. { 16. } else { 0. };
        if icon > 0. {
            let top = y + 4.;
            self.fill(x + 1., top, 8., 12., ink);
            self.fill(x + 2., top + 1., 6., 4., FACE);
            self.fill(x, top + 11., 10., 2., ink);
            self.fill(x + 8., top + 6., 3., 1., ink);
            self.fill(x + 10., top + 6., 1., 4., ink);
            self.fill(x + 10., top + 9., 3., 1., ink);
            self.fill(x + 12., top + 3., 1., 7., ink);
            self.fill(x + 11., top + 2., 1., 2., ink);
        }
        let dx = x + icon;
        let width = (w - icon - number).floor().max(5.);
        let n = ((width - 2.) / 5.).floor().max(1.) as usize;
        self.fill(dx, y + 5., width, 11., EDGE);
        self.fill(dx + 1., y + 6., width - 2., 9., rgb(0x020918));
        let pitch = (width - 3.) / n as f32;
        for k in 0..n {
            let lit = k * 1000 < usize::from(g.level) * n;
            let color = if lit { ink } else { rgb(0x233350) };
            let left = dx + 2. + (pitch * k as f32).floor();
            let len = ((pitch * (k + 1) as f32).floor() - (pitch * k as f32).floor() - 1.).max(1.);
            self.fill(left, y + 7., len, 7., color);
            self.fill(left, y + 7., len, 1., mix(color, ICE, 0.3));
        }
        if number > 0. {
            self.text(box_at(x + w - number, y, number, h), &detail, ink, 1.);
        }
    }

    fn identity(&mut self, group: &Group) {
        let l = self.layout;
        let w: f32 = if l.expanded { 80. } else { 68. };
        let h = ((w - 8.) * 0.8).round() + 8.;
        let y = if l.expanded {
            l.content_y() + ((l.footer() - l.content_y() - h - 8.) / 2.).floor()
        } else {
            l.content_y()
        };
        self.bezel(box_at(l.inset(), y, w, h), group, None);
        let below = if l.expanded { l.footer() } else { y + h + 9. };
        let hp = format!("{} / {}", group.health, group.strength);
        let hp = if self.font.text_width(&hp) as f32 > w {
            format!("{}/{}", group.health, group.strength)
        } else {
            hp
        };
        self.label(
            box_at(l.inset(), below, w, if l.expanded { 21. } else { 15. }),
            &hp,
            ICE,
        );
    }

    /// A single type uses the same page controls as a mixed selection.
    /// Reserve space for counts even in the narrowest floating window.
    fn manifest(&mut self, area: Rect, g: &Group, page: &mut usize) {
        let count = g.passengers.len();
        if count == 0 {
            *page = 0;
            let text = if g.cargo > 0 {
                "Occupied"
            } else {
                "No passengers"
            };
            self.label(area, text, MUTE);
            return;
        }
        let mut width = area.w;
        let mut slots = (width / 46.).floor().max(1.) as usize;
        if count > slots {
            width -= 42.;
            slots = (width / 46.).floor().max(1.) as usize;
            let pages = count.div_ceil(slots);
            *page = (*page).min(pages - 1);
            self.soft_key(
                box_at(
                    area.x + width + 3.,
                    area.y + ((area.h - 21.) * 0.5).floor(),
                    39.,
                    21.,
                ),
                Hit::Page((*page + 1) % pages),
                self.hover,
                &format!("{}/{} >", *page + 1, pages),
                false,
                true,
            );
        } else {
            *page = 0;
        }
        let start = *page * slots;
        let visible = &g.passengers[start..(start + slots).min(count)];
        let step = width / visible.len() as f32;
        for (i, (_, portrait, n)) in visible.iter().enumerate() {
            let x = area.x + i as f32 * step;
            let h = area.h - 2.;
            let pic = (h * 1.25).min(step - 21.);
            self.portrait(box_at(x, area.y, pic, h), portrait);
            let text = if step - pic >= 65. && portrait.cameo.is_some() {
                format!("{} x{}", portrait.name, n)
            } else {
                format!("x{n}")
            };
            self.label(box_at(x + pic, area.y, step - pic, h), &text, ICE);
        }
    }

    /// Keep columns, shortcuts and click targets aligned. On a narrow
    /// drawer only the label that needs the shorter wording changes.
    fn order_row(
        &mut self,
        row: &[Command],
        left: f32,
        right: f32,
        y: f32,
        active: impl Fn(Command) -> bool,
    ) {
        for (i, &command) in row.iter().enumerate() {
            let key = self.layout.key_row(left, right, y, i, row.len());
            let label = if self.font.text_width(command.label()) as f32 + 6. <= key.w {
                command.label()
            } else {
                command.short_label()
            };
            self.soft_key(
                key,
                Hit::Order(command),
                self.hover,
                label,
                active(command),
                true,
            );
        }
    }

    fn fuel_building(&mut self, group: &Group, kind: FuelBuilding, dragging: bool) {
        let reserve = kind == FuelBuilding::Reserve;
        let l = self.layout;
        let x = l.keys_left();
        let width = l.width() - l.inset() - x;
        let signal = group.gauge.map_or(FuelFlow::Idle, |d| d.signal);
        let (label, tone, detail) = match signal {
            FuelFlow::Offline if reserve => ("No link", ORANGE, "Needs powered refinery nearby"),
            FuelFlow::Supplying if reserve => ("Supplying", GREEN, "Feeding refinery pumps"),
            FuelFlow::Filling if reserve => ("Storing", GREEN, "Taking refinery overflow"),
            FuelFlow::Linked if reserve && group.gauge.is_some_and(|d| d.level == 1000) => {
                ("Full", YELLOW, "Ready for deliveries")
            }
            FuelFlow::Linked if reserve => ("Linked", ICE, "Stores excess production"),
            _ if reserve => ("Starting", ICE, "Checking refinery link"),
            FuelFlow::Supplying => ("Storing", GREEN, "Filling nearby fuel storage"),
            FuelFlow::Filling => ("Refining", GREEN, "Oil Derricks boost production"),
            FuelFlow::Loading => ("Loading", GREEN, "Fuel Truck at the pumps"),
            FuelFlow::Docked => ("Docked", GREEN, "Truck full and ready to leave"),
            FuelFlow::OneWell => ("Refining", GREEN, "Oil Derrick bonus  +50%"),
            FuelFlow::TwoWells => ("Refining", GREEN, "Oil Derrick bonus  +100%"),
            FuelFlow::Offline => ("Low power", ORANGE, "Restore power to resume"),
            _ if group.gauge.is_some_and(|d| d.level == 1000) => {
                ("Storage full", YELLOW, "Production resumes on delivery")
            }
            _ => ("Starting", ICE, "Bring the refinery online"),
        };
        self.heading(&group.portrait.name, label, tone, dragging);
        self.fuel_dial(box_at(x, l.content_y(), width, 21.), group);
        self.fill(x, l.content_y() + 23., width, 1., RULE);
        self.text(
            box_at(x, l.order_y(), width, 20.),
            if reserve {
                if signal == FuelFlow::Offline {
                    "Link range is 8 cells"
                } else {
                    "Trucks load at the refinery"
                }
            } else {
                "Dock alongside for priority"
            },
            ICE,
            0.,
        );
        self.text(box_at(x, l.footer(), width, 20.), detail, tone, 0.);
    }

    fn orders(&mut self, selection: &Selection, input: &MatchInputState, page: &mut usize) {
        let g = &selection.groups[0];
        let l = self.layout;
        let left = l.keys_left();
        let right = l.width() - l.inset();
        let y = l.content_y();
        let span = right - left;
        let keys = &selection.orders.keys;
        // The capability list puts its contextual deploy action last.
        let (special, commands) = match keys.split_last() {
            Some((&key, shared))
                if matches!(
                    key,
                    Command::Deploy | Command::Pack | Command::Fire | Command::Unload
                ) =>
            {
                (Some(key), shared)
            }
            _ => (None, keys.as_slice()),
        };
        let until = if let Some(key) = special {
            let w = if key == Command::Pack { 78. } else { 66. };
            self.soft_key(
                box_at(right - w, y, w, 21.),
                Hit::Order(key),
                self.hover,
                key.label(),
                false,
                true,
            );
            right - w - 4.
        } else {
            right
        };
        let mut x = left;
        if g.flight.is_none() && g.ranks != 0 {
            let rank_color = if g.ranks == 4 || g.ranks == 2 {
                rgb(0xffcc71)
            } else {
                ICE
            };
            let bars = match g.ranks {
                2 => 1,
                4 => 2,
                _ => 0,
            };
            for i in 0..bars {
                for dx in -4i32..=4 {
                    self.fill(
                        x + 5. + dx as f32,
                        y + 6. + i as f32 * 4. + (dx.abs() / 2) as f32,
                        1.,
                        2.,
                        rank_color,
                    );
                }
            }
            if bars > 0 {
                x += 14.;
            }
            let name = g.rank_name();
            if !name.is_empty() {
                let text_width = (self.font.text_width(name) as f32 + 3.).min((until - x) * 0.55);
                self.text(box_at(x, y, text_width, 21.), name, rank_color, 0.);
                x += text_width + 3.;
            }
        }
        let summary = if let Some(flight) = g.flight {
            let load = match flight.loaded {
                _ if g.mixed_load => "Mixed",
                FlightLoad::Ground => "A/G",
                FlightLoad::Air => "AA",
                FlightLoad::Bomb => "Bomb",
            };
            format!("{}  {}/{}", load, g.ammo, g.magazine)
        } else if g.room > 0 {
            format!("Load {} / {}", g.cargo, g.room)
        } else if g.magazine > 0 {
            format!("Ammo {} / {}", g.ammo, g.magazine)
        } else if g.storage > 0 {
            format!("Ore {} / {}", g.ore, g.storage)
        } else if !g.ability.is_empty() {
            g.ability.to_owned()
        } else {
            String::new()
        };
        if g.gauge.is_some() {
            let end = if g.room > 0 || g.magazine > 0 {
                until - (self.font.text_width(&summary) as f32 + 8.).min((until - x) * 0.65)
            } else {
                until
            };
            self.fuel_dial(box_at(x, y, end - x - 2., 21.), g);
            x = end;
        }
        if !summary.is_empty() && until - x > 4. {
            self.text(
                box_at(x, y, until - x - 2., 21.),
                &summary,
                if g.cargo > 0 { GREEN } else { ICE },
                if x == left { 0. } else { 1. },
            );
        }
        let split = if g.flight.is_some() || commands.len() > 4 {
            commands.len().min(3)
        } else if commands.len() > 2 {
            2
        } else {
            commands.len()
        };
        let (top_row, bottom) = commands.split_at(split);
        if l.expanded {
            self.fill(left, y + 23., span, 1., RULE);
            let top = y + 25.;
            let h = l.order_y() - top - 1.;
            if let Some(flight) = g.flight {
                let note = if g.mixed_next {
                    "Mixed loadouts"
                } else if g.mixed_load || flight.loaded != flight.next {
                    "Change on landing"
                } else {
                    "Select loadout"
                };
                self.label(box_at(left, top, span, h), note, ICE);
            } else if g.room > 0 {
                self.manifest(box_at(left, top, span, h), g, page);
            } else {
                // Show each binding directly above the key it operates.
                for (i, command) in top_row.iter().enumerate() {
                    if let Some(name) = command.shortcut(input) {
                        let slot = l.key_row(left, right, top, i, top_row.len());
                        let w = (self.font.text_width(&name) as f32 + 12.).min(slot.w);
                        let r = box_at(
                            slot.x + ((slot.w - w) * 0.5).floor(),
                            top + ((h - 17.) * 0.5).floor(),
                            w,
                            17.,
                        );
                        let lit = self.hover == Some(Hit::Order(*command));
                        self.slots.push((r, Hit::Order(*command)));
                        self.fill(r.x, r.y, w, 17., if lit { ACCENT } else { EDGE });
                        self.fill(r.x + 1., r.y + 1., w - 2., 15., FACE);
                        self.label(r, &name, if lit { YELLOW } else { ICE });
                    }
                }
            }
        }
        for (row, y) in [(top_row, l.order_y()), (bottom, l.footer())] {
            self.order_row(row, left, right, y, |command| {
                command.active(input)
                    || g.flight
                        .is_some_and(|f| !g.mixed_next && command == Command::Load(f.next))
                    || (command == Command::Return
                        && g.gauge.is_some_and(|f| f.signal == FuelFlow::Returning))
                    || (command == Command::AutoSupply && g.trucks_held == 0)
                    || (command == Command::HoldSupply && g.trucks_held == g.ids.len())
                    || (command == Command::Guard
                        && !g.mixed
                        && g.mission == Some(crate::sim::mission::MissionType::AreaGuard))
            });
        }
    }

    fn roster(
        &mut self,
        selection: &Selection,
        input: &MatchInputState,
        page: &mut usize,
        orders: &mut usize,
    ) {
        let l = self.layout;
        let margin = l.inset();
        let width = l.width() - 2. * margin;
        let count = selection.groups.len();
        // A 60 by 48 production canvas plus a two-pixel rim on every
        // side. Keep the small lettering at native resolution in the dock.
        let mut slots = ((width / 68.).floor() as usize).max(2);
        let paged = count > slots;
        let side = if paged { 21. } else { 0. };
        if paged {
            slots = (((width - 2. * side) / 68.).floor() as usize).max(2);
        }
        let pages = count.div_ceil(slots);
        *page = (*page).min(pages - 1);
        let y = if l.expanded {
            l.content_y()
        } else {
            l.grip_y() + 22.
        };
        let available = l.footer() - y - 7.;
        if paged {
            for (x, go, label) in [
                (margin, (*page + pages - 1) % pages, "<"),
                (l.width() - margin - 19., (*page + 1) % pages, ">"),
            ] {
                self.soft_key(
                    box_at(x, y + ((available - 21.) * 0.5).floor(), 19., 21.),
                    Hit::Page(go),
                    self.hover,
                    label,
                    false,
                    true,
                );
            }
        }
        let from = *page * slots;
        let n = (count - from).min(slots);
        let across = (width - 2. * side) / n as f32;
        let max_h = available.min(if l.expanded { 84. } else { 52. });
        let w = (((max_h - 4.) * 1.25) + 4.).min(across - 3.).floor();
        let h = ((w - 4.) * 0.8).round() + 4.;
        for i in 0..n {
            let x = margin + side + ((i as f32 + 0.5) * across - w * 0.5).floor();
            let dy = y + ((available - h) * 0.5).floor();
            self.bezel(
                box_at(x, dy, w, h),
                &selection.groups[from + i],
                Some(from + i),
            );
        }
        let keys = &selection.orders.keys;
        let end = l.width() - margin;
        let room = (((end - margin) / 68.).floor() as usize).max(2);
        let more = keys.len() > room;
        let span = if more { room - 1 } else { room };
        let sets = keys.len().div_ceil(span).max(1);
        *orders = (*orders).min(sets - 1);
        let last = if more { end - 40. } else { end };
        if more {
            self.soft_key(
                box_at(last + 2., l.footer(), 38., 21.),
                Hit::More((*orders + 1) % sets),
                self.hover,
                &format!("{}/{}", *orders + 1, sets),
                false,
                true,
            );
        }
        let row = &keys[*orders * span..keys.len().min((*orders + 1) * span)];
        self.order_row(row, margin, last, l.footer(), |command| {
            command.active(input)
        });
        if keys.is_empty() {
            self.label(
                box_at(margin, l.footer(), last - margin, 21.),
                "Select a type for orders",
                MUTE,
            );
        }
    }

    fn radar(&mut self, display: &Readout<'_>) {
        let t = display.tracker;
        let group = &display.group;
        let l = self.layout;
        let left = l.keys_left();
        let right = l.width() - l.inset();
        let span = right - left;
        let pin = l.pin_rect();
        self.soft_key(
            pin,
            Hit::Radar(Key::Pin),
            self.hover,
            if display.pinned { "Pinned" } else { "Pin map" },
            display.pinned,
            true,
        );
        let degrees = ((u32::from(t.bearing) + 8192) * 360 + 32768) / 65536 % 360;
        let x = pin.x + pin.w + 1.;
        self.label(
            box_at(x, l.footer(), right - x, 21.),
            &format!("{degrees:03}°"),
            ACCENT,
        );
        if let Some((range, count)) = display.returns {
            let y = (l.content_y() + l.order_y()) * 0.5;
            self.fill(left, y - 2., span, 1., RULE);
            let distance = if range.fract() == 0. {
                format!("{range}")
            } else {
                format!("{range:.1}")
            };
            self.label(
                box_at(left, y, span * 0.5, 21.),
                &format!("Range {distance} cells"),
                ICE,
            );
            self.label(
                box_at(left + span * 0.5, y, span * 0.5, 21.),
                &format!("Returns {count}"),
                ORANGE,
            );
        }
        if span >= 222. {
            self.label(box_at(left, l.order_y(), 26., 21.), "Arc", ICE);
            self.label(box_at(right - 134., l.order_y(), 32., 21.), "Tilt", ICE);
        }
        let width = match t.width {
            Some(n) => format!("{n}°"),
            None if group.count == 1 => format!("Auto {}°", t.degrees),
            None => "Auto arc".to_owned(),
        };
        let tilt = format!("{}°", t.elevation);
        let labels = [
            "Auto",
            "Spin",
            "Air Track",
            "Hold",
            "Scan once",
            &width,
            "",
            &tilt,
            "",
        ];
        for (i, action) in KEYS.into_iter().enumerate() {
            let active = action == Hit::Radar(Key::Order(Order::Mode(t.mode)))
                || (action == Hit::Radar(Key::Level) && t.tilt.is_some());
            let enabled = match action {
                Hit::Radar(Key::Order(Order::Scan)) => group.ready > 0,
                Hit::Radar(Key::Raise) => t.tilt != Some(MAX_TILT),
                Hit::Radar(Key::Lower) => t.tilt != Some(0),
                _ => true,
            };
            self.soft_key(
                l.action_rect(i),
                action,
                self.hover,
                labels[i],
                active,
                enabled,
            );
        }
    }

    pub(super) fn paint(
        &mut self,
        selection: &Selection,
        input: &MatchInputState,
        readout: Option<Readout<'_>>,
        dragging: bool,
        page: &mut usize,
        order_page: &mut usize,
    ) {
        self.frame(dragging);
        let groups = &selection.groups;
        if groups.len() > 1 {
            let title = format!("Task force  ·  {}", selection.ids.len());
            let low: usize = groups.iter().map(|g| g.low_fuel.len()).sum();
            let count = if low > 0 {
                let l = self.layout;
                let right = l.toggle_rect().x - 7.;
                self.slots
                    .push((box_at(right - 90., l.grip_y() + 1., 90., 18.), Hit::LowFuel));
                format!("{} low fuel", low)
            } else {
                format!("{} types", groups.len())
            };
            let status = match self.hover {
                Some(Hit::Group(i)) if i < groups.len() => groups[i].portrait.name.as_str(),
                _ => &count,
            };
            self.heading(
                &title,
                status,
                if low > 0 { ORANGE } else { ACCENT },
                dragging,
            );
            self.roster(selection, input, page, order_page);
            return;
        }
        let g = &groups[0];
        self.identity(g);
        if let Some(readout) = readout {
            let group = &readout.group;
            let status = match self.hover {
                Some(Hit::Radar(Key::Order(Order::Mode(Mode::Auto)))) => "Auto track",
                Some(Hit::Radar(Key::Order(Order::Mode(Mode::AirTrack)))) => "Track aircraft",
                Some(Hit::Radar(Key::Order(Order::Mode(Mode::Hold)))) => "Drag to aim",
                Some(Hit::Radar(Key::Order(Order::Mode(Mode::Spin)))) => "Keep turning",
                Some(Hit::Radar(Key::Order(Order::Scan))) if group.ready > 0 => "One full turn",
                Some(Hit::Radar(Key::Width)) => "Change arc",
                Some(Hit::Radar(Key::Pin)) if readout.pinned => "Unpin map",
                Some(Hit::Radar(Key::Pin)) => "Pin coverage",
                Some(Hit::Radar(Key::Level)) => "Auto tilt",
                Some(Hit::Radar(Key::Raise)) => "Tilt up",
                Some(Hit::Radar(Key::Lower)) => "Tilt down",
                _ if group.air && group.count == 1 => match readout.tracker.air_track_count() {
                    3 => "Air track 3/3",
                    2 => "Air track 2/3",
                    _ => "Air track 1/3",
                },
                _ if group.air => "Air track",
                _ => group.status(readout.tracker),
            };
            self.heading(
                &g.portrait.name,
                status,
                if group.online < group.count {
                    ORANGE
                } else {
                    GREEN
                },
                dragging,
            );
            self.radar(&readout);
            return;
        }
        if let Some(kind) = g.fuel_building {
            self.fuel_building(g, kind, dragging);
            return;
        }
        let status = if input.ferry().armed() {
            "Pick drop zone"
        } else if input.guard_zone().armed() {
            "Pick guard area"
        } else if input.force_fire_armed() {
            "Pick target"
        } else if input.attack_move_chord() {
            "Pick destination"
        } else if let Some(flight) = g.flight {
            match g.gauge.map(|f| f.signal) {
                Some(FuelFlow::Returning) => "Returning",
                Some(FuelFlow::Holding) => "No free pad",
                Some(FuelFlow::Filling) => "Refueling",
                _ if g.mixed_next => "Mixed loads",
                _ if g.mixed_load || flight.loaded != flight.next => match flight.next {
                    FlightLoad::Air => "Next AA",
                    FlightLoad::Ground => "Next A/G",
                    FlightLoad::Bomb => "Next bomb",
                },
                Some(FuelFlow::Docked) if g.ammo < g.magazine => "Rearming",
                Some(FuelFlow::Docked) => "On pad",
                _ if g.ammo == 0 => "No ammo",
                _ if g.mission == Some(crate::sim::mission::MissionType::Guard) => "Circling",
                _ => g.status(),
            }
        } else if g.trucks_held > 0 && g.trucks_held < g.ids.len() {
            "Mixed modes"
        } else if let Some(f) = g.gauge {
            match (f.cargo, f.signal, f.level) {
                (_, FuelFlow::Filling, _) => "Refueling",
                (true, FuelFlow::Supplying, _) => "Supplying",
                (true, FuelFlow::Outbound, _) => "On delivery",
                (true, FuelFlow::Returning, _) => "Returning",
                (true, FuelFlow::Holding, _) => "Hold position",
                (true, FuelFlow::Loading, _) => "Loading",
                (true, FuelFlow::Docked, _) => "Docked - Full",
                (true, FuelFlow::Offline, _) => "No power",
                (true, _, 0) => "Needs fuel",
                (true, FuelFlow::Parked, _) => "Pump ready",
                (true, _, _) => "Park to supply",
                (_, _, 0) => "Low speed",
                (_, _, 1..=200) => "Low fuel",
                _ => g.status(),
            }
        } else {
            g.status()
        };
        self.heading(
            &g.portrait.name,
            status,
            if g.band == HealthBand::Red || !g.low_fuel.is_empty() {
                ORANGE
            } else {
                GREEN
            },
            dragging,
        );
        self.orders(selection, input, page);
    }
}
