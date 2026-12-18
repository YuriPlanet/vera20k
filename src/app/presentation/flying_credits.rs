//! Ares DisplayCredits10044490 and Tactical_Draw_FlyingStrings10064430.
//! The client owns copied text and draw lifetimes; it never changes the wallet
//! or retains live simulation pointers. Glyphs use the existing GAME.FNT atlas.

use crate::{
    app::presentation::ui_overlays::{OVERLAY_EXACT_ZOOM_MIN, zoomed_out_text_scale},
    render::{batch::SpriteInstance, bit_font::BitFont},
    rules::ruleset::RuleSet,
    sim::{
        bounty::BountyText, cloak_disguise::VisualCharacterQuery, components::DriveCoord,
        projectile::ProjectileCoord, world::ClientWorld,
    },
};

struct CreditText {
    coord: ProjectileCoord,
    /// Screen pixels added after the centred anchor.
    pixel_offset: [i32; 2],
    text: String,
    rgb: [u8; 3],
    life: i32,
    /// A composite drew it, so the next one ages it first.
    drawn: bool,
}

#[derive(Default)]
pub struct FlyingCredits {
    live: Vec<CreditText>,
}

impl FlyingCredits {
    ///10044497..1004459D has already consumed the pending sum/deadline.
    /// Test visibility at GetCoords BEFORE adding the text's height lift.
    pub fn admit(&mut self, sim: ClientWorld<'_>, rules: &RuleSet, event: BountyText) {
        let observer_view = sim.session().is_observer_view();
        let viewer = sim.session().active_player_view_house();
        if !observer_view && viewer.is_none() {
            return;
        }
        let Some(terrain) = sim.resolved_terrain() else {
            return;
        };
        if let Some(viewer) = viewer {
            let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
            if crate::sim::vision::point_is_shrouded(
                sim.fog(),
                &cells,
                viewer,
                DriveCoord {
                    x: event.coord.x,
                    y: event.coord.y,
                    z: event.coord.z,
                },
            ) {
                return;
            }
            if let Some(display_to) = event.display_to {
                let source = event
                    .display_owner
                    .or_else(|| sim.entities().get(event.entity_id).map(|actor| actor.owner()));
                let Some(source) = source else {
                    return;
                };
                if !crate::sim::combat::can_target_house(
                    display_to,
                    source,
                    viewer,
                    sim.houses(),
                    sim.house_alliances(),
                    sim.interner(),
                ) {
                    return;
                }
            }
        }
        let Some(actor) = sim.entities().get(event.entity_id) else {
            return;
        };
        let observer = super::instances::observer_draw_context(sim, actor, viewer, rules);
        if actor.visual_character(
            observer.cloaking_stages,
            observer.invisible,
            !observer_view && actor.seldom.discovery.owned_by_current_house(),
            VisualCharacterQuery::screen(
                true,
                observer.observer_present,
                observer.detects_cloak,
                observer.owner_is_mutually_allied,
                observer.is_campaign,
                false,
            ),
        ) == 5
        {
            return;
        }
        //100444ED..10044527: native format is "%c$%d" with wrapping ABS.
        // Keep the i32::MIN representation rather than panicking in debug.
        let positive = event.amount > 0;
        let text = format!(
            "{}${}",
            if positive { '+' } else { '-' },
            event.amount.wrapping_abs()
        );
        let mut coord = event.coord;
        coord.z = coord.z.wrapping_add(event.z_offset);
        self.live.push(CreditText {
            coord,
            pixel_offset: event.pixel_offset,
            text,
            // Native RGB literals1009E814/1009E810, packed by10015830.
            rgb: if positive { [0, 255, 0] } else { [255, 0, 0] },
            // AddFlyingString100643D9 stores70+5; draw decrements after use.
            life: 75,
            drawn: false,
        });
    }

    pub(crate) fn clear_on_load(&mut self) {
        self.live.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    /// One composite's aging. 10064514 ages each record after drawing it;
    /// here a composite first ages the records an earlier one drew, so a draw
    /// between composites shows the same labels. Offscreen records age too.
    pub(crate) fn step(&mut self) {
        for record in &mut self.live {
            if record.drawn {
                record.life -= 1;
            }
            record.drawn = true;
        }
        self.live.retain(|record| record.life >= 0);
    }

    ///10064430..10064514: append order, no fade; only the final70 draws
    /// rise one pixel each.
    pub(crate) fn build_instances(
        &self,
        font: &BitFont,
        camera: [f32; 2],
        zoom: f32,
        // The battlefield in frame pixels: left, top, width, height.
        viewport: [u32; 4],
    ) -> Vec<SpriteInstance> {
        let mut out = Vec::new();
        // The texts' built-in template (`health_templates`) may hide or move them.
        use crate::app::presentation::health_templates::{Mark, family, shifted};
        let Some(offset) = family(Mark::FlyingCredits) else {
            return out;
        };
        for record in &self.live {
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(
                record.coord.x,
                record.coord.y,
                record.coord.z,
            );
            // The world attachment is already composited through wheel zoom
            // before Tactical's text pass. Keep glyph size/rise in frame pixels
            // at or above 100% zoom, and scale them cleanly below 100%.
            let text_scale = zoomed_out_text_scale(zoom);
            let scaled = zoom < OVERLAY_EXACT_ZOOM_MIN;
            let (x, y) = shifted(((x - camera[0]) * zoom, (y - camera[1]) * zoom), offset);
            let (x, y) = if scaled {
                (
                    x + record.pixel_offset[0] as f32 * zoom,
                    y + record.pixel_offset[1] as f32 * zoom,
                )
            } else {
                (
                    x + record.pixel_offset[0] as f32,
                    y + record.pixel_offset[1] as f32,
                )
            };
            let [left, top, width, height] = viewport.map(|side| side as f32);
            if x >= left && y >= top && x < left + width && y < top + height {
                let rise = (record.life - 70).min(0) as f32 * if scaled { zoom } else { 1.0 };
                let half_width = if scaled {
                    font.text_width(&record.text) as f32 * text_scale / 2.0
                } else {
                    (font.text_width(&record.text) / 2) as f32
                };
                let left = x - half_width;
                let rgb = crate::render::native_surface_format::RGB565;
                let tint = rgb
                    .unpack_rgb8(rgb.pack_rgb8(record.rgb))
                    .map(|v| f32::from(v) / 255.0);
                out.extend(font.build_text(
                    &record.text,
                    left,
                    y + rise,
                    text_scale,
                    0.0,
                    tint,
                    camera,
                ));
            }
        }
        out
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn bounty_text_obeys_shroud_and_ages_once_per_composite() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=100\nSight=0\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
        let actor = sim
            .spawn_object("TANK", "Americans", 16, 16, 64, &rules)
            .unwrap();
        let viewer = sim.entities().get(actor).unwrap().owner();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(viewer));
        let event = BountyText {
            entity_id: actor,
            amount: 30,
            coord: ProjectileCoord {
                x: 12 * 256,
                y: 12 * 256,
                z: 0,
            },
            z_offset: 256,
            display_to: None,
            display_owner: None,
            pixel_offset: [0, 0],
        };
        let mut credits = FlyingCredits::default();
        credits.admit(sim.client_world(), &rules, event);
        assert!(credits.live.is_empty(), "unmapped origin refuses a label");
        sim.fog_mut_for_test().reveal_all_for_owner(viewer);
        credits.admit(sim.client_world(), &rules, event);
        assert_eq!(credits.live[0].text, "+$30");
        assert_eq!(credits.live[0].rgb, [0, 255, 0]);
        credits.admit(
            sim.client_world(),
            &rules,
            BountyText {
                amount: -7,
                ..event
            },
        );
        assert_eq!(credits.live[1].text, "-$7");
        assert_eq!(credits.live[1].rgb, [255, 0, 0]);
        let font = crate::render::bit_font::tests::make_test_font(&[], 4);
        let camera = [-200.0, 0.0];
        let composite = |credits: &mut FlyingCredits, camera, view| {
            credits.step();
            credits.build_instances(&font, camera, 1.0, view)
        };
        let first = composite(&mut credits, camera, [0, 0, 2048, 2048]);
        assert!(!first.is_empty());
        for _ in 0..5 {
            assert_eq!(
                composite(&mut credits, camera, [0, 0, 2048, 2048])[0].position,
                first[0].position
            );
        }
        let rising = composite(&mut credits, camera, [0, 0, 2048, 2048]);
        assert_eq!(rising[0].position[1], first[0].position[1] - 1.0);
        assert!(
            rising.iter().all(|glyph| glyph.alpha == 1.0),
            "native labels do not fade"
        );
        assert_eq!(
            credits.build_instances(&font, camera, 1.0, [0, 0, 2048, 2048])[0].position,
            rising[0].position,
            "a draw between composites does not rise"
        );
        for _ in 0..70 {
            assert!(composite(&mut credits, [1e6, 1e6], [0, 0, 1, 1]).is_empty());
        }
        assert!(credits.live.is_empty(), "offscreen labels still expire");
        credits.admit(sim.client_world(), &rules, event);
        credits.clear_on_load();
        assert!(credits.live.is_empty());
    }
}
