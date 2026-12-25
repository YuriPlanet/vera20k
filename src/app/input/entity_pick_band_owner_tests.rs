//! The band box's owner gate is the owning House's `IsHumanPlayer`
//! (`0x004AC2BE` in the band callback `0x004AC2B0`), not identity with the
//! local player's House. SOV04's Premier Romanov belongs to the Germans, a
//! `PlayerControl=yes` House in a campaign, and the original game drags a box
//! over him exactly as over a Russian conscript.

use super::*;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::Simulation;

/// The box the retail-coordinate fixtures use: it covers units standing on
/// cells (10,10), (12,10) and (14,10).
const BOX: (f32, f32, f32, f32) = (-40.0, 300.0, 160.0, 400.0);

struct Cast {
    local: InternedId,
    player_controlled: InternedId,
    computer: InternedId,
}

/// The local human House, a second House the player controls and a plain
/// computer House. `second_is_human` makes the second House a human player in
/// its own right, the multiplayer shape.
fn world(campaign: bool, second_is_human: bool) -> (Simulation, Cast) {
    let mut sim = Simulation::new();
    let local = sim.intern("Russians");
    let player_controlled = sim.intern("Germans");
    let computer = sim.intern("YuriCountry");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(local));
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::from_legacy_nonzero(!campaign));
    sim.houses_mut_for_test()
        .register(HouseState::new(local, 0, None, true, 0, 10));
    let mut second = HouseState::new(player_controlled, 1, None, second_is_human, 0, 10);
    second.set_player_control_for_test(true);
    sim.houses_mut_for_test().register(second);
    sim.houses_mut_for_test()
        .register(HouseState::new(computer, 2, None, false, 0, 10));
    spawn_mobile(&mut sim, 1, 10, 10, player_controlled, "RMNV");
    spawn_mobile(&mut sim, 2, 12, 10, local, "E2");
    spawn_mobile(&mut sim, 3, 14, 10, computer, "INIT");
    (
        sim,
        Cast {
            local,
            player_controlled,
            computer,
        },
    )
}

fn spawn_mobile(
    sim: &mut Simulation,
    sid: u64,
    rx: u16,
    ry: u16,
    owner: InternedId,
    type_id: &str,
) {
    let type_ref = sim.intern(type_id);
    let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
        sid,
        rx,
        ry,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        EntityCategory::Unit,
        0,
        5,
        false,
    );
    // Revealed onto the map — the picker refuses limbo objects.
    hot.status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    sim.entities_mut_for_test().insert_pair((entity, hot));
}

fn encounter_order(sim: &Simulation) -> Vec<u64> {
    sim.entities()
        .values()
        .map(|entity| entity.stable_id())
        .collect()
}

fn band(
    source: impl ScreenPickSource,
    sim: &Simulation,
    local_owner: Option<&str>,
) -> SelectionMutation {
    let order = encounter_order(sim);
    compute_box_selection_snapshot_for_source(
        source,
        &order,
        &order,
        &[],
        None,
        local_owner,
        BOX.0,
        BOX.1,
        BOX.2,
        BOX.3,
        false,
        None,
        Some(sim.houses()),
        Some(sim.interner()),
    )
    .expect("the box covers drawn objects")
}

#[test]
fn campaign_band_box_admits_a_player_controlled_house_like_the_players_own() {
    let (sim, houses) = world(true, false);
    assert!(sim.house_is_human_player(houses.local));
    assert!(sim.house_is_human_player(houses.player_controlled));
    assert!(!sim.house_is_human_player(houses.computer));

    let snapshot = band(&sim, &sim, Some("Russians"));
    assert!(snapshot.clear);
    assert_eq!(
        snapshot.select,
        vec![1, 2],
        "Romanov joins the conscript; the computer unit stays out"
    );
}

#[test]
fn multiplayer_band_box_keeps_to_the_saved_current_house() {
    // Nonzero game mode: `0x50B6F0` compares the House with `A83D4C` alone,
    // so another human's House is refused even with PlayerControl set.
    let (sim, houses) = world(false, true);
    assert!(!sim.house_is_human_player(houses.player_controlled));

    let snapshot = band(&sim, &sim, Some("Russians"));
    assert_eq!(snapshot.select, vec![2]);
}

#[test]
fn band_box_projects_its_source_once_for_all_granted_houses() {
    use crate::sim::control_authority::{ControlGrant, ControlGrantLevel};
    use std::cell::Cell;

    #[derive(Clone, Copy)]
    struct CountedSource<'a>(&'a Simulation, &'a Cell<usize>);

    impl PickSource for CountedSource<'_> {
        fn entities(&self) -> &EntityStore {
            self.0.entities()
        }

        fn selection_control(&self) -> Option<ControlProjection<'_>> {
            self.1.set(self.1.get() + 1);
            Some(self.0.control_projection())
        }
    }

    impl ScreenPickSource for CountedSource<'_> {
        fn screen_position(&self, entity: &GameEntity) -> (f32, f32) {
            crate::render::locomotor_visual::screen_position(entity, HighTerrainLift::Native)
        }
    }

    let (mut sim, _) = world(false, false);
    sim.session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Lan);
    sim.install_control_grants(vec![ControlGrant {
        source: 0,
        house: 2,
        level: ControlGrantLevel::UnitsOnly,
    }])
    .unwrap();

    let resolutions = Cell::new(0);
    let snapshot = band(CountedSource(&sim, &resolutions), &sim, Some("Russians"));
    assert_eq!(snapshot.select, vec![2, 3]);
    assert_eq!(resolutions.get(), 1);
}

#[test]
fn band_box_without_a_local_player_stays_open_to_every_owner() {
    let (sim, _) = world(true, false);
    let snapshot = band(&sim, &sim, None);
    assert_eq!(snapshot.select, vec![1, 2, 3]);
}

#[test]
fn bare_store_band_box_keeps_exact_local_owner_identity() {
    // A source without a house table answers no `IsHumanPlayer`; the headless
    // fixtures keep collecting the local owner's objects and nothing else.
    let (sim, _) = world(true, false);
    let snapshot = band(sim.entities(), &sim, Some("Russians"));
    assert_eq!(snapshot.select, vec![2]);
}

/// One T tap over the fixture world with `selected` already selected.
fn type_select_tap(sim: &Simulation, selected: &[u64]) -> TypeSelectTapResult {
    let order = encounter_order(sim);
    compute_type_select_tap(
        sim,
        &order,
        &order,
        selected,
        None,
        Some("Russians"),
        None,
        Some(sim.interner()),
        false,
        false,
    )
}

#[test]
fn campaign_type_select_keeps_a_lone_player_controlled_selection() {
    // `Tactical::Unselect_If_Not_Owned @ 0x006DA770` reads only the House's
    // PlayerControl byte (+0x1ED) in campaign: a lone Romanov stays selected.
    let (sim, _) = world(true, false);
    assert!(type_select_tap(&sim, &[1]).mutation.deselect.is_empty());

    // With a nonzero game mode the same House is another player's.
    let (sim, _) = world(false, true);
    assert_eq!(type_select_tap(&sim, &[1]).mutation.deselect, vec![1]);
}

#[test]
fn campaign_type_select_gathers_a_player_controlled_houses_units() {
    // `TypeSelect__AliveLocalOwnerPredicate @ 0x00732580`: a German
    // conscript beside the player's own joins the on-screen pass, which
    // Selects the already selected one again.
    let (mut sim, houses) = world(true, false);
    spawn_mobile(&mut sim, 4, 16, 10, houses.player_controlled, "E2");
    let tap = type_select_tap(&sim, &[2]);
    assert_eq!(tap.outcome, crate::app::types::TypeSelectOutcome::Screen);
    assert_eq!(tap.mutation.select, vec![2, 4]);
}

#[test]
fn directional_radar_yields_to_troops_but_a_radar_only_box_keeps_both_trucks() {
    use crate::rules::ini_parser::IniFile;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=ARRAY\n1=E2\n2=SECOND\n3=RADIO\n\
         [ARRAY]\nStrength=230\nSpeed=7\nRadar=yes\nRadar.Arc=120\nTurret=yes\n\
         [E2]\nStrength=100\nSpeed=4\nIsSelectableCombatant=yes\n\
         [SECOND]\nStrength=300\nSpeed=5\n\
         [RADIO]\nStrength=250\nSpeed=4\nRadar=yes\nRadar.Arc=400\nTurret=yes\n",
    ))
    .unwrap();
    assert!(rules.object("ARRAY").unwrap().is_directional_radar());
    assert!(!rules.object("RADIO").unwrap().is_directional_radar());
    let (mut sim, houses) = world(false, true);
    spawn_mobile(&mut sim, 4, 10, 10, houses.local, "ARRAY");
    spawn_mobile(&mut sim, 5, 14, 10, houses.local, "ARRAY");
    spawn_mobile(&mut sim, 6, 11, 10, houses.local, "SECOND");
    spawn_mobile(&mut sim, 7, 12, 10, houses.local, "RADIO");
    let drag = |ids: &[u64], selected: &[u64]| {
        compute_box_selection_snapshot_for_source(
            &sim,
            ids,
            ids,
            selected,
            None,
            Some("Russians"),
            BOX.0,
            BOX.1,
            BOX.2,
            BOX.3,
            !selected.is_empty(),
            Some(&rules),
            Some(sim.houses()),
            Some(sim.interner()),
        )
    };
    // A computer soldier is ineligible and must not suppress the array pair.
    assert_eq!(drag(&[5, 3, 4], &[]).unwrap().select, [5, 4]);
    assert_eq!(drag(&[5, 2, 4, 6], &[]).unwrap().select, [2, 6]);
    assert_eq!(drag(&[5, 7, 4], &[]).unwrap().select, [7]);
    assert!(drag(&[5, 2, 4], &[2]).is_none());
    let ids = [4, 2, 5, 6];
    let by_type = compute_type_select_box_mutation(
        &sim,
        &ids,
        &ids,
        &[],
        None,
        Some("Russians"),
        BOX.0,
        BOX.1,
        BOX.2,
        BOX.3,
        false,
        Some(&rules),
        Some(sim.interner()),
        false,
    );
    assert_eq!(by_type.select, [2, 6]);
    assert!(matches!(by_type.kind,SelectionKind::TypeBand { starts } if starts == [1]));
}
