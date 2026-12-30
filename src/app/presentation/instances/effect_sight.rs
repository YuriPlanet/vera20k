//! Live effects in match fog use the local player's current sight. The
//! simulation continues to advance them, including while they are hidden.

use crate::app::presentation::frame::{ObjectRecord, PresentationFrame};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::components::DriveCoord;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::vision::ObjectSight;
use crate::sim::world::Simulation;

#[derive(Clone, Copy)]
pub(crate) struct MatchEffectSight<'a> {
    sight: ObjectSight<'a>,
    terrain: Option<&'a ResolvedTerrainGrid>,
    current: bool,
}

impl<'a> MatchEffectSight<'a> {
    pub(crate) fn new(sim: &'a Simulation, full_visibility: bool) -> Option<Self> {
        let session = sim.session();
        if full_visibility || !session.uses_match_fog() {
            return None;
        }
        let viewer = session.active_player_view_house()?;
        sim.effective_fog_of_war(Some(viewer)).then(|| Self {
            sight: sim.fog().client_sight(viewer),
            terrain: sim.resolved_terrain(),
            current: sim.requires_local_sight(viewer),
        })
    }

    pub(crate) fn shows(self, x: i32, y: i32) -> bool {
        let (x, y) = super::lepton_cell(x, y);
        self.sight
            .shows_objects_at(x, y, self.current, self.terrain)
    }

    // A complete beam gives away its firing position even when only the
    // impact is in sight. The impact's own animation can still draw.
    pub(crate) fn shows_beam(self, from: ProjectileCoord, to: ProjectileCoord) -> bool {
        self.shows(from.x, from.y) && self.shows(to.x, to.y)
    }

    pub(crate) fn shows_link(self, from: DriveCoord, to: DriveCoord) -> bool {
        self.shows(from.x, from.y) && self.shows(to.x, to.y)
    }

    fn visible_owner(owner: &ObjectRecord) -> bool {
        !owner.seen.translucent_fog_concealed
            && !owner.local_look().hidden
            && !owner.in_limbo()
            && !owner.in_tube
            && !owner.inside_transport
            && !owner.seen.disguised_to_observer
            && owner
                .structure_art()
                .is_none_or(|art| art.civilian_exterior.is_none())
    }

    pub(crate) fn shows_attachment(
        self,
        owner: Option<&ObjectRecord>,
        at: Option<AnimWorldCoord>,
    ) -> bool {
        if let Some(entity) = owner {
            if !Self::visible_owner(entity) {
                return false;
            }
            // Parts of a visible enemy building follow the whole footprint,
            // including when only the far corner is in sight.
            if entity.owner() == self.sight.viewer()
                || entity.seen.observer.owner_is_allied
                || (entity.category().is_structure()
                    && self.sight.match_requires_sight(entity.owner()) == Some(true))
            {
                return true;
            }
        }
        // An orphaned animation has only its own position to go by.
        at.is_some_and(|at| self.shows(at.x, at.y))
    }

    pub(crate) fn shows_particle(
        self,
        frame: &PresentationFrame,
        owner: Option<u64>,
        x: i32,
        y: i32,
    ) -> bool {
        // Detached smoke and sparks can travel into fog even while the
        // emitter is visible. An expired owner supplies no visibility.
        self.shows(x, y)
            && owner
                .and_then(|id| frame.object(id))
                .is_none_or(Self::visible_owner)
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::intern::InternedId;
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::vision::FogState;

    fn match_view(mode: ScenarioGameMode) -> (Simulation, RuleSet, InternedId) {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[Clear]\nBuildable=yes\n[BuildingTypes]\n0=PLANT\n[PLANT]\nStrength=500\n",
            ),
            &IniFile::from_str("[PLANT]\nFoundation=2x2\n"),
        )
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 1, 64);
        let viewer = sim.intern("Americans");
        let session = sim.session_mut_for_test();
        session.set_current_house_for_test(Some(viewer));
        session.set_game_mode(mode);
        session.game_options_mut_for_test().fog_of_war = true;
        let mut fog = FogState::new(64, 64);
        for y in 32..=33 {
            for x in 32..=33 {
                fog.set_ground_bits_for_test(viewer, x, y, 0x08);
                fog.set_cell_object_fogged_for_test(viewer, (x, y), true);
            }
        }
        fog.mark_visible_for_owner(viewer, 24, 24);
        *sim.fog_mut_for_test() = fog;
        (sim, rules, viewer)
    }

    fn at(cell: i32) -> ProjectileCoord {
        ProjectileCoord::new(cell * 256 + 128, cell * 256 + 128, 0)
    }

    #[test]
    fn smoke_and_flashes_need_current_sight_and_a_beam_needs_both_ends() {
        for mode in [
            ScenarioGameMode::Skirmish,
            ScenarioGameMode::Lan,
            ScenarioGameMode::Wol,
        ] {
            let (mut sim, rules, viewer) = match_view(mode);
            sim.prepare_match_fog_view("Americans", &rules);
            let frame = PresentationFrame::of_test(&sim, &rules);
            let sight = MatchEffectSight::new(&sim, false).unwrap();
            let (near, far) = (at(24), at(32));
            assert!(sim.fog().is_cell_revealed(viewer, 32, 32));
            assert!(sight.shows_particle(&frame, None, near.x, near.y));
            assert!(!sight.shows_particle(&frame, None, far.x, far.y));
            assert!(!sight.shows_beam(near, far));
            assert!(!sight.shows_beam(far, near));
            let source = DriveCoord::cell(24, 24, 0);
            let target = DriveCoord::cell(32, 32, 0);
            assert!(!sight.shows_link(source, target));
            assert!(!sight.shows_link(target, source));
            assert!(!sight.shows(far.x, far.y));
            assert!(!sight.shows_attachment(
                None,
                Some(AnimWorldCoord {
                    x: far.x,
                    y: far.y,
                    z: 0
                })
            ));
            sim.fog_mut_for_test()
                .mark_visible_for_owner(viewer, 32, 32);
            let sight = MatchEffectSight::new(&sim, false).unwrap();
            assert!(sight.shows_beam(near, far));
            assert!(sight.shows_link(source, target));
            assert!(sight.shows_particle(&frame, None, far.x, far.y));
        }
    }

    #[test]
    fn hidden_emitter_cannot_leak_but_one_visible_corner_shows_its_parts() {
        let (mut sim, rules, viewer) = match_view(ScenarioGameMode::Skirmish);
        let plant = sim
            .spawn_object("PLANT", "Russians", 32, 32, 0, &rules)
            .unwrap();
        let friendly = sim
            .spawn_object("PLANT", "Americans", 40, 40, 0, &rules)
            .unwrap();
        let near = at(24);
        for visible in [false, true] {
            if visible {
                sim.fog_mut_for_test()
                    .mark_visible_for_owner(viewer, 33, 33);
                sim.fog_mut_for_test()
                    .set_cell_object_fogged_for_test(viewer, (33, 33), false);
            }
            sim.prepare_match_fog_view("Americans", &rules);
            let frame = PresentationFrame::of_test(&sim, &rules);
            let sight = MatchEffectSight::new(&sim, false).unwrap();
            let owner = frame.object(plant).unwrap();
            assert_eq!(
                sight.shows_attachment(Some(owner), Some(owner.hud.location.into())),
                visible
            );
            assert_eq!(
                sight.shows_particle(&frame, Some(plant), near.x, near.y),
                visible
            );
            assert!(sight.shows_attachment(frame.object(friendly), None));
        }
    }

    #[test]
    fn campaign_fog_full_view_and_fog_off_keep_their_own_visibility() {
        let (mut sim, _, viewer) = match_view(ScenarioGameMode::Campaign);
        assert!(MatchEffectSight::new(&sim, false).is_none());
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Skirmish);
        assert!(MatchEffectSight::new(&sim, true).is_none());
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = false;
        assert!(MatchEffectSight::new(&sim, false).is_none());
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = true;
        sim.houses_mut_for_test()
            .get_mut(&viewer)
            .unwrap()
            .set_is_defeated_for_test(true);
        assert!(MatchEffectSight::new(&sim, false).is_none());
        sim.session_mut_for_test().set_current_house_for_test(None);
        assert!(MatchEffectSight::new(&sim, false).is_none());
    }
}
