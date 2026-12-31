//! A player's last sight of each enemy building, including outside the camera.
//! These pictures never enter picking, orders or targeting.

use super::frame::PresentationFrame;
use crate::render::draw_state::DrawState;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_art::BuildingImage;
use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use crate::sim::vision::{FoggedDrawKind, FoggedDrawRecord};
use crate::sim::world::Simulation;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct BuildingMemory {
    viewer: Option<InternedId>,
    generation: Option<u64>,
    frame: u32,
    sites: BTreeMap<u64, Site>,
}

pub(super) struct Site {
    pub owner: InternedId,
    pub kind: InternedId,
    pub location: DriveCoord,
    pub cell: (u16, u16),
    pub body: u16,
    pub construction: bool,
    pub super_frame: Option<FoggedDrawRecord>,
    pub(super) observed: u64,
}

impl BuildingMemory {
    pub(super) fn observe(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        frame: &PresentationFrame,
        enabled: bool,
        generation: u64,
    ) {
        let Some(viewer) = sim
            .session()
            .active_player_view_house()
            .filter(|&house| enabled && sim.effective_fog_of_war(Some(house)))
        else {
            if self.viewer.is_some() {
                *self = Self::default();
            }
            return;
        };
        let tick = sim.session().binary_frame();
        if self.viewer != Some(viewer) || tick < self.frame {
            self.sites.clear();
        } else if self.generation == Some(generation) && self.frame == tick {
            return;
        }
        self.viewer = Some(viewer);
        self.generation = Some(generation);
        self.frame = tick;
        let sight = sim.fog().client_sight(viewer);
        let terrain = sim.resolved_terrain();
        let types = sim.interner();

        for record in frame.structures() {
            if record.owner() == viewer || record.seen.observer.owner_is_allied {
                // A newly allied structure is drawn live even outside sight.
                self.sites.remove(&record.stable_id());
                continue;
            }
            if record.seen.translucent_fog_concealed
                || record.seen.disguised_to_observer
                || record.local_look().hidden
                || DrawState::draws_disguise(record, tick, record.seen.observer)
                || !record.is_object_alive()
                || record.in_limbo()
                || record.is_warped_out()
                || record.dying
                || sight.match_requires_sight(record.owner()) != Some(true)
            {
                continue;
            }
            let Some(art) = record.structure_art() else {
                continue;
            };
            if art.invisible_in_game
                || art.civilian_exterior.is_some()
                || !DrawState::for_entity(record, tick, 0, record.seen.observer).visible
            {
                continue;
            }
            let Some(object) = types.object_type(record.type_ref(), rules) else {
                continue;
            };
            if object.wall
                || object.invisible
                || (object.can_be_occupied && sim.object_tech_level(object) == -1)
            {
                continue;
            }
            let image = art.image[usize::from(rules.has_buildup(&object.id))];
            if image == BuildingImage::Null {
                continue;
            }
            // The missile silo has an empty body. Its visible shape is in
            // one of the four SuperAnim slots. Freeze the frame now so a
            // hidden charge, launch or sale cannot change the picture.
            let super_frame = record.building_art.anim_slots()[14..=17]
                .iter()
                .flatten()
                .filter_map(|&id| sim.anim(id))
                .find(|anim| !anim.hidden_for(Some(viewer)))
                .map(|anim| {
                    let start = rules
                        .art()
                        .anim_runtime_config(types.resolve(anim.type_id()))
                        .map_or(0, |config| config.start);
                    FoggedDrawRecord {
                        kind: FoggedDrawKind::Animation,
                        type_ref: anim.type_id(),
                        frame: anim.runtime().current_frame.wrapping_add(start),
                        no_zshape: false,
                        z_adjust: anim.z_adjust(),
                    }
                });
            self.sites.insert(
                record.stable_id(),
                Site {
                    owner: record.owner(),
                    kind: record.type_ref(),
                    location: record.hud.location,
                    cell: (record.position.rx(), record.position.ry()),
                    body: u16::try_from(art.gate_open_body_frame.unwrap_or(art.current_body_frame))
                        .unwrap_or(0),
                    construction: image == BuildingImage::Buildup,
                    super_frame,
                    observed: generation,
                },
            );
        }
        // A sale or destruction outside vision is not an observation. Check
        // the old footprint even if the original object no longer exists.
        self.sites.retain(|_, site| {
            site.observed == generation
                || types.object_type(site.kind, rules).is_some_and(|kind| {
                    !sight.shows_foundation(site.cell, &kind.foundation, true, terrain)
                })
        });
    }

    pub(super) fn ghosts(&self, viewer: InternedId) -> impl Iterator<Item = (u64, &Site)> {
        self.sites.iter().filter_map(move |(&id, site)| {
            (Some(site.observed) != self.generation && self.viewer == Some(viewer))
                .then_some((id, site))
        })
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::vision::FogState;

    const SITE: (u16, u16) = (32, 32);
    const CORNER: (u16, u16) = (33, 33);

    struct View {
        sim: Simulation,
        viewer: InternedId,
        enemy: InternedId,
        tower: u64,
        memory: BuildingMemory,
        rules: RuleSet,
        generation: u64,
    }

    impl View {
        fn new(mode: ScenarioGameMode) -> Self {
            let art =
                IniFile::from_str("[GAPOWR]\nFoundation=2x2\nSuperAnim=SILO\n[SILO]\nStart=4\n");
            let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
                &IniFile::from_str(
                    "[Clear]\nBuildable=yes\n[BuildingTypes]\n0=GAPOWR\n[GAPOWR]\nStrength=600\n[Animations]\n0=SILO\n",
                ),
                &art,
            )
            .unwrap();
            let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
            registry.bind_anim_frame_count_for_test("SILO", 24);
            rules.install_art_data(registry);
            let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 1, 64);
            let viewer = sim.intern("Americans");
            let enemy = sim.intern("Russians");
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(viewer));
            sim.session_mut_for_test().set_game_mode(mode);
            sim.session_mut_for_test()
                .game_options_mut_for_test()
                .fog_of_war = true;
            let tower = sim
                .spawn_object("GAPOWR", "Russians", SITE.0, SITE.1, 0, &rules)
                .unwrap();
            Self {
                sim,
                viewer,
                enemy,
                tower,
                memory: BuildingMemory::default(),
                rules,
                generation: 0,
            }
        }

        fn capture(&mut self, cell: Option<(u16, u16)>) {
            let mut fog = FogState::new(64, 64);
            for y in 32..=33 {
                for x in 32..=33 {
                    fog.set_ground_bits_for_test(self.viewer, x, y, 0x08);
                    fog.set_cell_object_fogged_for_test(self.viewer, (x, y), true);
                }
            }
            if let Some((x, y)) = cell {
                fog.mark_visible_for_owner(self.viewer, x, y);
                fog.set_cell_object_fogged_for_test(self.viewer, (x, y), false);
            }
            *self.sim.fog_mut_for_test() = fog;
            self.sim.prepare_match_fog_view("Americans", &self.rules);
            let frame = PresentationFrame::of_test(&self.sim, &self.rules);
            self.generation += 1;
            self.memory
                .observe(&self.sim, &self.rules, &frame, true, self.generation);
        }

        fn ghosts(&self) -> Vec<u64> {
            self.memory.ghosts(self.viewer).map(|(id, _)| id).collect()
        }
    }

    #[test]
    fn losing_the_silo_animation_in_fog_does_not_change_its_last_seen_frame() {
        let mut view = View::new(ScenarioGameMode::Skirmish);
        view.sim
            .set_building_anim_slot(view.tower, 14, false, false, 0, &view.rules)
            .unwrap();
        view.capture(Some(SITE));
        let saved = view.memory.sites[&view.tower].super_frame.unwrap();
        assert_eq!(view.sim.interner().resolve(saved.type_ref), "SILO");
        assert_eq!(saved.frame, 4);
        view.sim.clear_building_anim_slot(view.tower, 14);
        view.capture(None);
        assert_eq!(
            view.memory
                .ghosts(view.viewer)
                .next()
                .unwrap()
                .1
                .super_frame,
            Some(saved)
        );
        view.capture(Some(SITE));
        assert!(view.memory.sites[&view.tower].super_frame.is_none());
    }

    #[test]
    fn lost_site_survives_hidden_removal_until_a_scout_sees_a_corner() {
        for mode in [
            ScenarioGameMode::Skirmish,
            ScenarioGameMode::Lan,
            ScenarioGameMode::Wol,
        ] {
            let mut view = View::new(mode);
            view.capture(None);
            assert!(
                view.memory.sites.is_empty(),
                "knowing the map grants no contacts"
            );
            view.capture(Some(CORNER));
            assert!(view.ghosts().is_empty(), "the building is live");
            let before = view.memory.sites[&view.tower].location;
            view.capture(None);
            assert_eq!(view.ghosts(), [view.tower]);
            assert!(view.memory.ghosts(view.enemy).next().is_none());
            // A sale and a destruction both remove the object from the store.
            view.sim.entities_mut_for_test().remove(view.tower);
            view.capture(Some((35, 35)));
            assert_eq!(view.ghosts(), [view.tower]);
            assert_eq!(view.memory.sites[&view.tower].location, before);
            view.capture(Some(CORNER));
            view.capture(None);
            assert!(view.memory.sites.is_empty(), "the site is known empty");
        }
    }

    #[test]
    fn rescouting_replaces_the_picture_and_a_friendly_capture_clears_it() {
        let mut view = View::new(ScenarioGameMode::Skirmish);
        view.capture(Some(SITE));
        view.capture(None);
        assert_eq!(view.ghosts(), [view.tower]);
        view.capture(Some(CORNER));
        assert!(view.ghosts().is_empty());
        view.capture(None);
        assert_eq!(view.ghosts(), [view.tower]);
        view.sim.change_owner(view.tower, view.viewer);
        view.capture(None);
        assert!(view.memory.sites.is_empty());
    }

    #[test]
    fn a_rewind_or_change_of_viewer_must_not_reveal_previous_sightings() {
        let mut view = View::new(ScenarioGameMode::Skirmish);
        view.sim
            .session_mut_for_test()
            .set_binary_frame_for_test(40);
        view.capture(Some(SITE));
        view.capture(None);
        assert_eq!(view.ghosts(), [view.tower]);
        view.sim
            .session_mut_for_test()
            .set_binary_frame_for_test(12);
        view.capture(None);
        assert!(view.ghosts().is_empty());
        view.capture(Some(SITE));
        view.capture(None);
        assert_eq!(view.ghosts(), [view.tower]);
        view.sim
            .session_mut_for_test()
            .set_current_house_for_test(Some(view.enemy));
        view.capture(None);
        assert!(view.memory.sites.is_empty());
        view.sim
            .session_mut_for_test()
            .set_current_house_for_test(Some(view.viewer));
        view.capture(Some(SITE));
        view.capture(None);
        assert_eq!(view.ghosts(), [view.tower]);
        view.sim
            .session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = false;
        view.capture(None);
        assert!(view.memory.sites.is_empty());
    }
}
