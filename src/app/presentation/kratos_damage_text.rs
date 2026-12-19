//! Kratos `DamageText` rolling numbers (`Ext/TechnoType/DamageText.cpp`,
//! `Ext/Common/PrintTextManager.cpp`).
//!
//! The simulation emits a [`DamageTextNotice`] at the damage-end hook; this
//! client owner keeps the per-target aggregation cache, resolves the
//! warhead's `DamageText.*` configuration from the rules, and draws each
//! number as GAME.FNT text or `UseSHP` frames. It never touches simulation
//! state or the simulation RNG.

use std::collections::{BTreeMap, BTreeSet};

use crate::app::presentation::kratos_health_text::{
    font_size, shp_frame_offset, text_step_x, text_tint,
};
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::selection_overlay::SelectionOverlay;
use crate::rules::kratos_damage_text::{DamageTextEntity, PrintTextData, ShpDrawStyle};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::damage_text::DamageTextNotice;
use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use crate::sim::world::ClientWorld;

struct RollingLabel {
    text: String,
    coord: DriveCoord,
    offset: [i32; 2],
    /// `text.size() / 2` (wide characters), subtracted at draw time with
    /// either the SHP cell width or GAME.FNT's digit width.
    half_length: i32,
    roll_speed: i32,
    /// Native frame at which the label's lifetime timer started
    /// (`PrintText`'s `CDTimerClass::Start(Duration)`).
    start_frame: i32,
    duration: i32,
    print: PrintTextData,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
struct DamageTextCacheKey {
    target_id: u64,
    warhead_ref: InternedId,
    is_damage: bool,
}

struct DamageTextCacheEntry {
    value: i32,
    entity: DamageTextEntity,
    /// Admission order, used to keep same-frame flushes deterministic.
    sequence: u64,
}

#[derive(Default)]
pub struct KratosDamageText {
    labels: Vec<RollingLabel>,
    caches: BTreeMap<DamageTextCacheKey, DamageTextCacheEntry>,
    /// `(start_frame + rate, sequence, key)` for every aggregate in `caches`,
    /// so `flush` visits only aggregates whose rate has elapsed.
    cache_due: BTreeSet<(i64, u64, DamageTextCacheKey)>,
    next_cache_sequence: u64,
    /// Presentation-only deterministic stand-in for Kratos `VisualRandomRanged`'s
    /// per-process `std::mt19937` stream; it never draws from the simulation RNG.
    rng: u32,
}

impl KratosDamageText {
    fn next_random(&mut self, min: i32, max: i32) -> i32 {
        let (lo, hi) = if max < min { (max, min) } else { (min, max) };
        if self.rng == 0 {
            self.rng = 0x9E37_79B9;
        }
        // Numerical Recipes LCG; deterministic per client and per process.
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let span = i64::from(hi) - i64::from(lo) + 1;
        let offset = i64::from(self.rng) % span;
        i32::try_from(i64::from(lo) + offset).unwrap_or(lo)
    }

    /// Kratos `DamageText::OnReceiveDamageEnd`, called from the damage-end
    /// notice. `SkipDrawDamageText` already ran in the sim emitter.
    pub fn admit(&mut self, sim: ClientWorld<'_>, rules: &RuleSet, notice: DamageTextNotice) {
        if !rules.kratos() || rules.kratos_damage_text_disabled() || notice.damage == 0 {
            return;
        }
        let Some(warhead) = sim.interner().warhead_type(notice.warhead_ref, rules) else {
            return;
        };
        let data = warhead.kratos_damage_text();
        if data.hidden {
            return;
        }
        let is_damage = notice.damage > 0;
        let amount = if is_damage {
            notice.damage
        } else {
            notice.damage.wrapping_neg()
        };
        let entity = data.entity(is_damage);
        if entity.hidden {
            return;
        }
        if entity.detail || notice.is_now_dead {
            let text = if is_damage {
                format!("-{amount}")
            } else {
                format!("+{amount}")
            };
            self.order_rolling(text, notice.coord, entity, notice.frame);
        } else {
            let key = DamageTextCacheKey {
                target_id: notice.target_id,
                warhead_ref: notice.warhead_ref,
                is_damage,
            };
            if let Some(entry) = self.caches.get_mut(&key) {
                entry.value = entry.value.wrapping_add(amount);
            } else {
                let sequence = self.next_cache_sequence;
                self.next_cache_sequence = self.next_cache_sequence.wrapping_add(1);
                let due_frame = i64::from(notice.frame) + i64::from(entity.rate);
                self.caches.insert(
                    key,
                    DamageTextCacheEntry {
                        value: amount,
                        entity: entity.clone(),
                        sequence,
                    },
                );
                self.cache_due.insert((due_frame, sequence, key));
            }
        }
    }

    fn order_rolling(
        &mut self,
        text: String,
        coord: DriveCoord,
        entity: &DamageTextEntity,
        start_frame: i32,
    ) {
        if entity.duration <= 0 || text.is_empty() {
            return;
        }
        let x = self.next_random(entity.x_offset[0], entity.x_offset[1]);
        let y = self
            .next_random(entity.y_offset[0], entity.y_offset[1])
            .saturating_sub(15);
        let half_length = (text.chars().count() / 2) as i32;
        self.labels.push(RollingLabel {
            text,
            coord,
            offset: [x, y],
            half_length,
            roll_speed: entity.roll_speed,
            start_frame,
            duration: entity.duration,
            print: entity.print.clone(),
        });
    }

    /// Kratos `DamageText::OnUpdate`: flush cached totals once their rate has
    /// elapsed, using the target's coordinates on this frame. The rolling
    /// label starts its lifetime at the flush frame, not at the first hit.
    pub fn flush(&mut self, sim: ClientWorld<'_>, current_frame: i32) {
        let mut due = Vec::new();
        let current_frame_i64 = i64::from(current_frame);
        while let Some(&(due_frame, sequence, key)) = self.cache_due.first() {
            if due_frame > current_frame_i64 {
                break;
            }
            self.cache_due.pop_first();
            if let Some(entry) = self.caches.remove(&key) {
                debug_assert_eq!(entry.sequence, sequence);
                due.push((key, entry));
            }
        }
        if due.is_empty() {
            return;
        }
        due.sort_unstable_by_key(|(_, entry)| entry.sequence);
        for (key, entry) in due {
            let Some((entity, status)) = sim.entities().get_with_status(key.target_id) else {
                continue;
            };
            let coord = crate::sim::movement::ground_pose::object_get_coords(
                entity,
                status.on_bridge(),
                sim.resolved_terrain(),
            );
            let text = if key.is_damage {
                format!("-{}", entry.value)
            } else {
                format!("+{}", entry.value)
            };
            self.order_rolling(text, coord, &entry.entity, current_frame);
        }
    }

    /// One composite's `PrintTextManager::PrintRollingText` visibility check:
    /// `CanPrintAndGetPos` checks lifetime, screen bound and fog, removes the
    /// label on the first failed check, then moves a visible label's offset up
    /// by `RollSpeed` once. Lifetime is measured on the native frame clock,
    /// so extra composites in one frame and paused composites never age a
    /// label early; the roll moves once per composite. Observer views have no
    /// player fog and skip the fog check.
    pub fn step(
        &mut self,
        sim: ClientWorld<'_>,
        current_frame: i32,
        camera: [f32; 2],
        zoom: f32,
        bound: [f32; 4],
    ) {
        if self.labels.is_empty() {
            return;
        }
        let fog = if sim.session().is_observer_view() {
            None
        } else {
            sim.session()
                .active_player_view_house()
                .zip(sim.resolved_terrain())
                .map(|(viewer, terrain)| {
                    (
                        crate::map::resolved_terrain::NativeCellQuery::isolated(terrain),
                        viewer,
                    )
                })
        };
        self.labels.retain_mut(|label| {
            if current_frame.saturating_sub(label.start_frame) >= label.duration {
                return false;
            }
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(
                label.coord.x,
                label.coord.y,
                label.coord.z,
            );
            let (sx, sy) = ((x - camera[0]) * zoom, (y - camera[1]) * zoom);
            if !in_damage_text_bound(sx, sy, bound) {
                return false;
            }
            if let Some((cells, viewer)) = &fog
                && crate::sim::vision::point_is_shrouded(sim.fog(), cells, *viewer, label.coord)
            {
                return false;
            }
            label.offset[1] = label.offset[1].saturating_sub(label.roll_speed);
            true
        });
    }

    pub(crate) fn clear_on_load(&mut self) {
        self.labels.clear();
        self.caches.clear();
        self.cache_due.clear();
        self.next_cache_sequence = 0;
    }

    /// Build map-attached text and SHP instances for the final pass. The
    /// returned SHP groups are keyed by normalised file name and drawn from
    /// their `CenteredShapeStrip`. `upload_camera` is the UI camera offset.
    pub fn build_instances(
        &self,
        font: &BitFont,
        overlay: Option<&SelectionOverlay>,
        camera: [f32; 2],
        zoom: f32,
        bound: [f32; 4],
        upload_camera: [f32; 2],
    ) -> DamageTextInstances {
        let mut out = DamageTextInstances::default();
        let corpus_font = font_size(font);
        for label in &self.labels {
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(
                label.coord.x,
                label.coord.y,
                label.coord.z,
            );
            let (sx, sy) = ((x - camera[0]) * zoom, (y - camera[1]) * zoom);
            if !in_damage_text_bound(sx, sy, bound) {
                continue;
            }
            // Visibility above is in frame pixels, just like the lifetime
            // check. Glyphs and rolling offsets share the map label camera.
            let (sx, sy) = (x - camera[0], y - camera[1]);
            let print = &label.print;
            let uppercase = label.text.to_ascii_uppercase();
            let long_text = long_text_kind(&uppercase);
            let no_numbers = print.no_numbers
                || print.shp_draw_style != ShpDrawStyle::Number
                || long_text.is_some();
            let centering = if print.use_shp {
                // DamageText::OrderDamageText subtracts ImageSize.X * length;
                // the even-width rounding applies only to the per-character
                // advance in PrintTextManager::Print.
                print.image_size[0] as f32 * label.half_length as f32
            } else {
                corpus_font[0] as f32 * label.half_length as f32
            };
            let mut pos = [
                sx + (label.offset[0] as f32) - centering,
                sy + label.offset[1] as f32,
            ];
            if print.use_shp {
                if no_numbers {
                    let Some((file, index)) = long_text_glyph(print, long_text) else {
                        continue;
                    };
                    if let Some(overlay) = overlay
                        && let Some(shape) = overlay_shape(overlay, file)
                        && let Ok(frame) = usize::try_from(index)
                        && let Some(instance) = shape.instance(
                            frame,
                            (pos[0] + upload_camera[0], pos[1] + upload_camera[1]),
                            0.0,
                        )
                    {
                        out.shapes
                            .entry(file.to_owned())
                            .or_default()
                            .push(instance);
                    }
                    continue;
                }
                let Some(shape) = overlay.and_then(|overlay| overlay.damage_text_shape(&print.shp))
                else {
                    continue;
                };
                let image_x = if print.image_size[0] % 2 == 0 {
                    print.image_size[0]
                } else {
                    print.image_size[0] + 1
                };
                let step_y = 0;
                for ch in label.text.chars() {
                    let frame = print.zero_frame_index.wrapping_add(shp_frame_offset(ch));
                    if let Ok(frame) = usize::try_from(frame)
                        && let Some(instance) = shape.instance(
                            frame,
                            (pos[0] + upload_camera[0], pos[1] + upload_camera[1]),
                            0.0,
                        )
                    {
                        out.shapes
                            .entry(print.shp.clone())
                            .or_default()
                            .push(instance);
                    }
                    pos[0] += image_x as f32;
                    pos[1] -= step_y as f32;
                }
            } else {
                if no_numbers && long_text.is_none() {
                    continue;
                }
                let main = text_tint(print.color);
                let shadow = text_tint(print.shadow_color);
                let mut cursor = pos;
                for ch in label.text.chars() {
                    let mut encoded = [0u8; 4];
                    let ch_text = ch.encode_utf8(&mut encoded);
                    if print.shadow_offset != [0, 0] {
                        out.text.extend(font.build_text(
                            ch_text,
                            cursor[0] + print.shadow_offset[0] as f32,
                            cursor[1] + print.shadow_offset[1] as f32,
                            1.0,
                            0.0,
                            shadow,
                            upload_camera,
                        ));
                    }
                    out.text.extend(font.build_text(
                        ch_text,
                        cursor[0],
                        cursor[1],
                        1.0,
                        0.0,
                        main,
                        upload_camera,
                    ));
                    cursor[0] += text_step_x(font, ch) as f32;
                }
            }
        }
        out
    }
}

fn overlay_shape<'a>(
    overlay: &'a SelectionOverlay,
    name: &str,
) -> Option<&'a crate::render::selection_overlay::CenteredShapeStrip> {
    overlay.damage_text_shape(name)
}

#[derive(Debug, Clone, Copy)]
enum LongText {
    Hit,
    Miss,
    Crit,
    Glancing,
    Block,
}

fn long_text_kind(text: &str) -> Option<LongText> {
    match text {
        "HIT" => Some(LongText::Hit),
        "MISS" => Some(LongText::Miss),
        "CRIT" => Some(LongText::Crit),
        "GLANCING" => Some(LongText::Glancing),
        "BLOCK" => Some(LongText::Block),
        _ => None,
    }
}

/// SHP frame used by the `NoNumbers` tree of `PrintTextManager::Print`.
fn long_text_glyph<'a>(
    print: &'a PrintTextData,
    long_text: Option<LongText>,
) -> Option<(&'a str, i32)> {
    if print.shp_draw_style == ShpDrawStyle::Text {
        return Some((print.shp.as_str(), print.zero_frame_index));
    }
    match long_text? {
        LongText::Hit => Some((print.hit_shp.as_str(), print.hit_index)),
        LongText::Miss => Some((print.miss_shp.as_str(), print.miss_index)),
        LongText::Crit => Some((print.crit_shp.as_str(), print.crit_index)),
        LongText::Glancing => Some((print.glancing_shp.as_str(), print.glancing_index)),
        LongText::Block => Some((print.block_shp.as_str(), print.block_index)),
    }
}

/// The last completed native frame observed by the tick's damage hooks. The
/// session advances `binary_frame` at frame commit, so the just-finished tick
/// ran at `binary_frame - 1`; frame 0 before any commit stays 0.
pub(crate) fn last_completed_native_frame(binary_frame: u32) -> i32 {
    binary_frame.saturating_sub(1) as i32
}

/// Native `PrintTextManager::PrintText` bound: the frame in logical pixels
/// with the bottom 34-frame-pixel strip removed. `target_width/height` are
/// the composition's window pixels; divide by `frame_scale` first and subtract
/// the margin in frame pixels.
pub(crate) fn damage_text_bound(
    target_width: u32,
    target_height: u32,
    frame_scale: f32,
) -> [f32; 4] {
    let scale = frame_scale.max(1.0);
    [
        0.0,
        0.0,
        target_width as f32 / scale,
        (target_height as f32 / scale - 34.0).max(0.0),
    ]
}

/// Keep both glyphs and pictures inside the tactical view, above the
/// bottom 34 frame pixels. Visibility and lifetime still use the anchor.
pub(crate) fn damage_text_scissor(
    [x, y, w, h]: [u32; 4],
    target_height: u32,
    frame_scale: f32,
) -> Option<[u32; 4]> {
    let bottom = target_height.saturating_sub((34.0 * frame_scale.max(1.0)).round() as u32);
    let height = h.min(bottom.saturating_sub(y));
    (w > 0 && height > 0).then_some([x, y, w, height])
}

/// Kratos `SurfaceEx::InRect`: both lower and upper edges are inclusive.
fn in_damage_text_bound(x: f32, y: f32, bound: [f32; 4]) -> bool {
    x >= bound[0] && y >= bound[1] && x <= bound[0] + bound[2] && y <= bound[1] + bound[3]
}

#[derive(Default)]
pub struct DamageTextInstances {
    pub text: Vec<SpriteInstance>,
    pub shapes: std::collections::BTreeMap<String, Vec<SpriteInstance>>,
}

impl DamageTextInstances {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.shapes.values().all(Vec::is_empty)
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::arena_fixture::rival_arena;
    use crate::sim::components::DriveCoord;
    use crate::sim::vision::FogState;
    use crate::sim::vision_fixtures::FogStateFixtures;

    fn setup(av: &str, wh: &str) -> (RuleSet, crate::sim::world::Simulation, u64, InternedId) {
        let ini = IniFile::from_str(&format!(
            "[General]\nKratos=yes\n\
             [AudioVisual]\n\
             DamageText.ShadowOffset=0,0\n\
             DamageText.XOffset=0,0\n\
             DamageText.YOffset=0,0\n\
             {av}\n\
             [VehicleTypes]\n0=TANK\n[TANK]\nStrength=200\nSight=0\n\
             [Warheads]\n0=HE\n[HE]\nVerses=100%\n{wh}\n"
        ));
        let rules = RuleSet::from_ini(&ini).expect("rules parse");
        let mut sim = rival_arena(&rules, 7);
        *sim.fog_mut_for_test() = FogState::new(32, 32);
        let actor = sim
            .spawn_object("TANK", "Americans", 16, 16, 64, &rules)
            .expect("tank spawns");
        let viewer = sim.entities().get(actor).expect("actor").owner();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(viewer));
        sim.fog_mut_for_test().reveal_all_for_owner(viewer);
        let warhead = sim.intern("HE");
        (rules, sim, actor, warhead)
    }

    fn notice(
        target_id: u64,
        warhead_ref: InternedId,
        damage: i32,
        frame: i32,
    ) -> DamageTextNotice {
        DamageTextNotice {
            target_id,
            damage,
            warhead_ref,
            is_now_dead: false,
            frame,
            coord: DriveCoord {
                x: 2048,
                y: 2048,
                z: 0,
            },
        }
    }

    #[test]
    fn detail_damage_emits_immediately_with_sign_and_colour() {
        let (rules, sim, actor, warhead) = setup("", "");
        let text = KratosDamageText::default();
        let mut text = text;
        text.admit(sim.client_world(), &rules, notice(actor, warhead, 25, 10));
        assert_eq!(text.labels.len(), 1);
        assert_eq!(text.labels[0].text, "-25");
        assert_eq!(text.labels[0].print.color, [252, 0, 0]);
        assert_eq!(text.labels[0].start_frame, 10);
        assert_eq!(text.labels[0].duration, 75);

        let repair = KratosDamageText::default();
        let mut repair = repair;
        repair.admit(sim.client_world(), &rules, notice(actor, warhead, -7, 10));
        assert_eq!(repair.labels[0].text, "+7");
        assert_eq!(repair.labels[0].print.color, [0, 252, 0]);

        let font = crate::render::bit_font::tests::make_test_font(
            &[
                ('-' as u16, 6),
                ('+' as u16, 6),
                ('2' as u16, 6),
                ('5' as u16, 6),
                ('9' as u16, 6),
            ],
            4,
        );
        let bound = [-10_000.0, -10_000.0, 20_000.0, 20_000.0];
        let built = text.build_instances(&font, None, [0.0, 0.0], 1.0, bound, [0.0, 0.0]);
        assert_eq!(built.text.len(), 3, "minus and two digits with shadow off");
        for zoom in [0.5, 1.25, 1.5, 1.99, 2.25, 4.0] {
            let scaled = text.build_instances(&font, None, [0.0, 0.0], zoom, bound, [0.0, 0.0]);
            assert_eq!(scaled.text.len(), built.text.len());
            for (glyph, native) in scaled.text.iter().zip(&built.text) {
                assert_eq!(glyph.position, native.position);
                assert_eq!(glyph.size, native.size);
            }
        }
    }

    #[test]
    fn detail_false_aggregates_until_rate_elapses_then_flushes() {
        let (rules, sim, actor, warhead) = setup("DamageText.Detail=no\nDamageText.Rate=5", "");
        let mut text = KratosDamageText::default();
        text.admit(sim.client_world(), &rules, notice(actor, warhead, 10, 100));
        text.admit(sim.client_world(), &rules, notice(actor, warhead, 5, 100));
        assert!(text.labels.is_empty());
        assert_eq!(text.caches.len(), 1);
        let cache = text.caches.values().next().expect("cached aggregate");
        assert_eq!(cache.value, 15);

        text.flush(sim.client_world(), 103);
        assert!(text.labels.is_empty());
        assert_eq!(text.caches.len(), 1);

        text.flush(sim.client_world(), 105);
        assert_eq!(text.labels.len(), 1);
        assert_eq!(text.labels[0].text, "-15");
        assert!(text.cache_due.is_empty());
        assert_eq!(
            text.labels[0].start_frame, 105,
            "lifetime starts when the cached total flushes"
        );
        assert!(text.caches.is_empty());
    }

    #[test]
    fn flushed_aggregate_stays_alive_when_rate_exceeds_duration() {
        let (rules, sim, actor, warhead) = setup(
            "DamageText.Detail=no\nDamageText.Rate=10\nDamageText.Duration=5",
            "",
        );
        let mut text = KratosDamageText::default();
        text.admit(sim.client_world(), &rules, notice(actor, warhead, 10, 100));
        text.flush(sim.client_world(), 110);
        assert_eq!(text.labels.len(), 1);
        assert_eq!(text.labels[0].start_frame, 110);
        let bound = [-10_000.0, -10_000.0, 20_000.0, 20_000.0];
        text.step(sim.client_world(), 110, [0.0, 0.0], 1.0, bound);
        assert_eq!(text.labels.len(), 1, "a fresh flush is still visible");
        text.step(sim.client_world(), 115, [0.0, 0.0], 1.0, bound);
        assert!(text.labels.is_empty(), "duration runs from the flush frame");
    }

    #[test]
    fn steps_roll_up_and_expire_on_native_frames_not_composites() {
        let (rules, sim, actor, warhead) =
            setup("DamageText.Duration=2\nDamageText.RollSpeed=3", "");
        let mut text = KratosDamageText::default();
        text.admit(sim.client_world(), &rules, notice(actor, warhead, 9, 0));
        let bound = [-10_000.0, -10_000.0, 20_000.0, 20_000.0];
        let camera = [0.0, 0.0];
        let start_y = text.labels[0].offset[1];
        text.step(sim.client_world(), 0, camera, 1.0, bound);
        assert_eq!(text.labels[0].offset[1], start_y - 3);
        assert_eq!(text.labels.len(), 1);
        // A second composite on the same native frame rolls smoothly but does
        // not consume a lifetime frame.
        text.step(sim.client_world(), 0, camera, 1.0, bound);
        assert_eq!(text.labels[0].offset[1], start_y - 6);
        assert_eq!(text.labels.len(), 1);
        // Paused composites keep the label until the native frame advances.
        for _ in 0..10 {
            text.step(sim.client_world(), 0, camera, 1.0, bound);
        }
        assert_eq!(text.labels.len(), 1, "frame 0 is still alive");
        text.step(sim.client_world(), 1, camera, 1.0, bound);
        assert_eq!(text.labels.len(), 1, "second native frame");
        text.step(sim.client_world(), 2, camera, 1.0, bound);
        assert!(text.labels.is_empty(), "two native frames elapsed");

        text.admit(sim.client_world(), &rules, notice(actor, warhead, 9, 0));
        text.clear_on_load();
        assert!(text.labels.is_empty() && text.caches.is_empty() && text.cache_due.is_empty());
    }

    #[test]
    fn offscreen_and_shrouded_labels_are_deleted_on_visibility_check() {
        let (rules, mut sim, actor, warhead) = setup("", "");
        let mut text = KratosDamageText::default();
        text.admit(sim.client_world(), &rules, notice(actor, warhead, 9, 10));
        let bound = [0.0, 0.0, 1000.0, 1000.0];
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(2048, 2048, 0);
        text.step(sim.client_world(), 10, [x + 1.0, y], 1.0, bound);
        assert!(text.labels.is_empty(), "anchor beyond left edge is removed");

        text.admit(sim.client_world(), &rules, notice(actor, warhead, 9, 10));
        text.step(sim.client_world(), 10, [x, y], 1.0, bound);
        assert_eq!(text.labels.len(), 1);
        *sim.fog_mut_for_test() = FogState::new(32, 32);
        text.step(sim.client_world(), 10, [x, y], 1.0, bound);
        assert!(text.labels.is_empty(), "newly shrouded label is removed");
    }

    #[test]
    fn rolling_damage_stays_clear_of_both_sidebar_placements_and_the_command_bar() {
        for left in [0, 200] {
            assert_eq!(
                damage_text_scissor([left, 24, 1000, 876], 900, 1.5),
                Some([left, 24, 1000, 825])
            );
            let above_bar = [left, 24, 1000, 780];
            assert_eq!(damage_text_scissor(above_bar, 900, 1.5), Some(above_bar));
        }
        assert_eq!(damage_text_scissor([0, 32, 1000, 12], 44, 1.0), None);
        assert_eq!(damage_text_scissor([0, 0, 0, 600], 600, 1.0), None);
    }

    #[test]
    fn inclusive_boundary_and_bottom_strip_scaling() {
        assert_eq!(last_completed_native_frame(0), 0);
        assert_eq!(last_completed_native_frame(1), 0);
        assert_eq!(last_completed_native_frame(2), 1);

        let bound = damage_text_bound(1200, 900, 1.5);
        assert!((bound[2] - 800.0).abs() < 0.01);
        assert!((bound[3] - 566.0).abs() < 0.01, "34 frame px, not 34/scale");
        assert_eq!(
            damage_text_scissor([0, 0, 1200, 900], 900, 1.5),
            Some([0, 0, 1200, 849])
        );

        let (rules, sim, actor, warhead) = setup("", "");
        let mut text = KratosDamageText::default();
        text.admit(sim.client_world(), &rules, notice(actor, warhead, 9, 10));
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(2048, 2048, 0);
        // Kratos InRect includes the right and bottom edges.
        let exact = [x - 1.0, y - 1.0, 1.0, 1.0];
        assert!(in_damage_text_bound(x, y, exact));
        assert!(!in_damage_text_bound(x + 0.01, y, exact));
        // Anchor at height - 34 is inclusive; one pixel lower is inside the
        // bottom 34 px strip and is excluded.
        let frame = damage_text_bound(100, 100, 1.0);
        assert!(in_damage_text_bound(50.0, 66.0, frame));
        assert!(!in_damage_text_bound(50.0, 67.0, frame));

        let font =
            crate::render::bit_font::tests::make_test_font(&[('-' as u16, 6), ('9' as u16, 6)], 4);
        let built = text.build_instances(&font, None, [0.0, 0.0], 1.0, exact, [0.0, 0.0]);
        assert_eq!(built.text.len(), 2, "edge anchor still draws");
        text.step(sim.client_world(), 10, [x - 50.0, y - 67.0], 1.0, frame);
        assert!(text.labels.is_empty(), "bottom strip is culled");
    }

    #[test]
    fn damage_and_repair_hidden_are_independent_and_cache_keys_separate() {
        let (rules, sim, actor, warhead) = setup("DamageText.Damage.Hidden=yes", "");
        let mut hidden = KratosDamageText::default();
        hidden.admit(sim.client_world(), &rules, notice(actor, warhead, 9, 0));
        assert!(hidden.labels.is_empty());
        hidden.admit(sim.client_world(), &rules, notice(actor, warhead, -9, 0));
        assert_eq!(hidden.labels.len(), 1);
        assert_eq!(hidden.labels[0].text, "+9");

        let (rules, mut sim, actor, warhead) = setup(
            "DamageText.Detail=no\nDamageText.Rate=10",
            "DamageText.Damage.Hidden=no",
        );
        let actor2 = sim
            .spawn_object("TANK", "Americans", 18, 16, 64, &rules)
            .expect("second tank");
        let mut text = KratosDamageText::default();
        text.admit(sim.client_world(), &rules, notice(actor, warhead, 10, 100));
        text.admit(sim.client_world(), &rules, notice(actor, warhead, 5, 100));
        text.admit(sim.client_world(), &rules, notice(actor, warhead, -7, 100));
        text.admit(sim.client_world(), &rules, notice(actor2, warhead, 3, 100));
        assert_eq!(text.caches.len(), 3, "damage, repair and second target");
        assert_eq!(text.cache_due.len(), text.caches.len());
        let damage = text
            .caches
            .get(&DamageTextCacheKey {
                target_id: actor,
                warhead_ref: warhead,
                is_damage: true,
            })
            .expect("damage cache entry");
        assert_eq!(damage.value, 15);

        let mut dead = notice(actor, warhead, 9, 100);
        dead.is_now_dead = true;
        text.admit(sim.client_world(), &rules, dead);
        assert_eq!(text.labels.len(), 1, "NowDead bypasses Detail=no cache");
        assert_eq!(text.labels[0].text, "-9");
    }

    #[test]
    fn hidden_warhead_is_respected() {
        let (rules, sim, actor, warhead) = setup("", "DamageText.Hidden=yes\n");
        let mut hidden = KratosDamageText::default();
        hidden.admit(sim.client_world(), &rules, notice(actor, warhead, 9, 0));
        assert!(hidden.labels.is_empty());
        assert!(hidden.caches.is_empty());
    }

    #[test]
    fn long_text_shp_selection_and_no_numbers_modes() {
        assert!(matches!(long_text_kind("HIT"), Some(LongText::Hit)));
        assert!(matches!(long_text_kind("MISS"), Some(LongText::Miss)));
        assert!(matches!(long_text_kind("CRIT"), Some(LongText::Crit)));
        assert!(matches!(
            long_text_kind("GLANCING"),
            Some(LongText::Glancing)
        ));
        assert!(matches!(long_text_kind("BLOCK"), Some(LongText::Block)));
        assert!(long_text_kind("-25").is_none());

        let print = PrintTextData::default();
        assert_eq!(
            long_text_glyph(&print, Some(LongText::Hit)),
            Some(("pipstext.shp", 0))
        );
        assert_eq!(
            long_text_glyph(&print, Some(LongText::Miss)),
            Some(("pipstext.shp", 2))
        );
        assert_eq!(
            long_text_glyph(&print, Some(LongText::Crit)),
            Some(("pipstext.shp", 3))
        );
        assert_eq!(
            long_text_glyph(&print, Some(LongText::Glancing)),
            Some(("pipstext.shp", 4))
        );
        assert_eq!(
            long_text_glyph(&print, Some(LongText::Block)),
            Some(("pipstext.shp", 5))
        );
        assert_eq!(long_text_glyph(&print, None), None);

        let mut fixed = PrintTextData::default();
        fixed.shp_draw_style = ShpDrawStyle::Text;
        fixed.zero_frame_index = 7;
        assert_eq!(
            long_text_glyph(&fixed, None),
            Some(("pipsnum.shp", 7)),
            "fixed-text style draws its own frame even without a long text"
        );

        let (rules, sim, actor, warhead) = setup("DamageText.NoNumbers=yes", "");
        let mut hidden_numbers = KratosDamageText::default();
        hidden_numbers.admit(sim.client_world(), &rules, notice(actor, warhead, 9, 0));
        assert_eq!(hidden_numbers.labels.len(), 1);
        let font = crate::render::bit_font::tests::make_test_font(&[('9' as u16, 6)], 4);
        let built = hidden_numbers.build_instances(
            &font,
            None,
            [0.0, 0.0],
            1.0,
            [-10_000.0, -10_000.0, 20_000.0, 20_000.0],
            [0.0, 0.0],
        );
        assert!(built.is_empty(), "NoNumbers suppresses digit SHP/text");
    }
}
