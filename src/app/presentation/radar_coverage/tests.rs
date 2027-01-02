//! What the coverage shows of a match as time goes by.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::vision::FogState;

const SIZE: u16 = 64;

/// A match of the Americans against the Russians on flat ground that the
/// Americans know and have nothing in sight of.
struct Match {
    sim: Simulation,
    rules: RuleSet,
    viewer: InternedId,
    clock_ms: u64,
    placing: Option<[f32; 2]>,
    hovered: Option<u64>,
    coverage: RadarCoverage,
}

impl Match {
    fn new() -> Self {
        let mut ini = IniFile::from_str("[Clear]\nBuildable=yes\n");
        ini.merge(&IniFile::from_str(
            "[VehicleTypes]\n0=HTNK\n1=SNEAK\n2=RELAY\n3=ARRAY\n\
             [AircraftTypes]\n0=JET\n[JET]\nStrength=200\nSpeed=9\nAirportBound=no\n\
             [BuildingTypes]\n0=GAAIRC\n\
             [HTNK]\nStrength=400\nSpeed=5\n\
             [RELAY]\nStrength=230\nSpeed=7\nRadar=yes\n[ARRAY]\nStrength=230\nSpeed=7\nTurret=yes\nRadar=yes\nRadar.Arc=120\n\
             [SNEAK]\nStrength=400\nSpeed=5\nRadarInvisible=yes\n\
             [GAAIRC]\nStrength=600\nFoundation=2x2\nRadar=yes\n",
        ));
        Self::with_rules(RuleSet::from_ini(&ini).unwrap())
    }

    fn with_rules(rules: RuleSet) -> Self {
        let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, 1, SIZE);
        let viewer = sim.intern("Americans");
        let session = sim.session_mut_for_test();
        session.set_current_house_for_test(Some(viewer));
        session.game_options_mut_for_test().fog_of_war = true;
        *sim.fog_mut_for_test() = FogState::new(SIZE, SIZE);
        let mut game = Self {
            sim,
            rules,
            viewer,
            clock_ms: 1_000,
            placing: None,
            hovered: None,
            coverage: RadarCoverage::default(),
        };
        for y in 0..SIZE {
            for x in 0..SIZE {
                game.sim
                    .fog_mut_for_test()
                    .set_ground_bits_for_test(viewer, x, y, 0x08);
                game.sim
                    .fog_mut_for_test()
                    .set_cell_object_fogged_for_test(viewer, (x, y), true);
            }
        }
        game
    }

    /// One with a working radar on the cell at (11, 31).
    fn with_radar() -> (Self, u64) {
        let mut game = Self::new();
        let radar = game.spawn("GAAIRC", "Americans", [11, 31]);
        game.power(true);
        (game, radar)
    }

    fn spawn(&mut self, kind: &str, owner: &str, [x, y]: [u16; 2]) -> u64 {
        self.sim
            .spawn_object(kind, owner, x, y, 0, &self.rules)
            .unwrap_or_else(|| panic!("{kind} at {x},{y}"))
    }

    /// Whether the Americans have a cell in sight.
    fn show(&mut self, cell: [u16; 2], shown: bool) {
        // The building fog bit is separate from moving units' current sight.
        if shown {
            self.sim
                .fog_mut_for_test()
                .mark_visible_for_owner(self.viewer, cell[0], cell[1]);
        } else {
            self.sim
                .fog_mut_for_test()
                .by_owner_mut_for_test()
                .get_mut(&self.viewer)
                .unwrap()
                .clear_all_visible();
        }
        self.sim.fog_mut_for_test().set_cell_object_fogged_for_test(
            self.viewer,
            cell.into(),
            !shown,
        );
    }

    /// Whether the Americans' radars have power.
    fn power(&mut self, on: bool) {
        let mut state = crate::sim::power_system::PowerState::default();
        if on {
            state.set_tactical_map_available();
        }
        self.sim
            .power_states_mut_for_test()
            .insert(self.viewer, state);
    }

    /// The units stay still. The simulation and the wall clock advance together.
    fn run(&mut self, seconds: f32) {
        let frame = PresentationFrame::of_test(&self.sim, &self.rules);
        for _ in 0..(seconds * 50.0).round() as usize {
            self.tick(&frame, 20);
        }
    }

    fn tick(&mut self, frame: &PresentationFrame, millis: u64) {
        let next = self.sim.session().binary_frame() + 1;
        self.sim
            .session_mut_for_test()
            .set_binary_frame_for_test(next);
        self.redraw(frame, millis);
    }

    fn redraw(&mut self, frame: &PresentationFrame, millis: u64) {
        self.clock_ms += millis;
        self.coverage.update(&Inputs {
            frame,
            selection_order: &[],
            sim: &self.sim,
            rules: &self.rules,
            colors: &HouseColorMap::default(),
            viewer: self.viewer,
            placing: self.placing,
            hovered: self.hovered,
            motion_fraction: None,
            clock_ms: self.clock_ms,
        });
    }

    /// The enemies radar reports and what it knows each to be.
    fn reports(&self) -> Vec<(u64, ContactIcon)> {
        self.coverage
            .contacts
            .iter()
            .filter(|(_, contact)| contact.goes.is_none())
            .map(|(&id, contact)| (id, contact.icon))
            .collect()
    }

    fn covers(&self, at: [f32; 2]) -> bool {
        self.coverage.all.is.sees(at)
    }
}

#[test]
fn a_lent_world_keeps_the_committed_course_contacts_and_passenger_orders() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::passenger::PassengerRole;
    use steering::Order;

    let (mut game, _) = Match::with_radar();
    let truck = game.spawn("ARRAY", "Americans", [25, 32]);
    let carrier = game.spawn("HTNK", "Americans", [25, 33]);
    let enemy = game.spawn("HTNK", "Russians", [29, 32]);
    game.show([29, 32], true);
    game.sim
        .entities_mut_for_test()
        .get_mut_for_test(truck)
        .unwrap()
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(45, 32)));

    // Use the same object-free simulation as a draw beside a lent tick.
    let draw = |game: &mut Match, tick| {
        game.sim
            .session_mut_for_test()
            .set_binary_frame_for_test(tick);
        let frame = PresentationFrame::of_test(&game.sim, &game.rules);
        let copy = game.sim.presentation_copy(Some(game.viewer), None);
        let live = std::mem::replace(&mut game.sim, copy);
        game.redraw(&frame, 20);
        game.sim = live;
    };
    draw(&mut game, 1);
    let east = crate::util::direction_tables::facing16_from_delta(1, 0);
    assert_eq!(game.coverage.arrays[&truck].bearing, east);
    assert!(game.coverage.sightings[&enemy].direct.is_some());

    let tracker = game.coverage.arrays.get_mut(&truck).unwrap();
    tracker.order(Order::Point(8192));
    tracker.order(Order::Width(Some(60)));
    for (tick, role, linked) in [
        (2, PassengerRole::inside_for_test(carrier, false), false),
        (3, PassengerRole::default(), true),
    ] {
        game.sim
            .entities_mut_for_test()
            .get_mut_for_test(truck)
            .unwrap()
            .set_passenger_role_for_test(role);
        draw(&mut game, tick);
        let tracker = &game.coverage.arrays[&truck];
        assert_eq!(tracker.linked(), linked);
        assert_eq!(tracker.width, Some(60));
        assert_eq!(tracker.steering_order(), Order::Point(8192));
    }
}

#[test]
fn an_unseen_garrison_without_a_frozen_picture_cannot_reveal_its_owner() {
    use crate::sim::house_state::HouseState;
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[Clear]\nBuildable=yes\n[Sides]\nGDI=Americans\nNod=Russians\nCivilian=Neutral\n\
             [Countries]\n0=Americans\n1=Russians\n2=Neutral\n[Neutral]\nSide=Civilian\nMultiplayPassive=yes\n\
             [BuildingTypes]\n0=GAAIRC\n1=HOUSE\n[GAAIRC]\nStrength=600\nRadar=yes\n\
             [HOUSE]\nStrength=600\nTechLevel=-1\nCanBeOccupied=yes\nMaxNumberOccupants=5\n",
        ),
        &IniFile::from_str("[GAAIRC]\nFoundation=2x2\n[HOUSE]\nFoundation=2x2\n"),
    ).unwrap();
    let mut game = Match::with_rules(rules);
    game.sim
        .session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    let neutral = game.sim.intern("Neutral");
    let enemy = game.sim.intern("Russians");
    let mut house = HouseState::new(neutral, 2, Some(neutral), false, 0, 10);
    house.make_multiplay_passive();
    game.sim.houses_mut_for_test().register(house);
    game.spawn("GAAIRC", "Americans", [11, 31]);
    game.power(true);
    let id = game.spawn("HOUSE", "Neutral", [20, 32]);
    game.sim.change_owner(id, enemy);
    game.sim
        .fog_mut_for_test()
        .set_object_fogged_for_test(game.viewer, id, false);
    game.sim.prepare_match_fog_view("Americans", &game.rules);
    let frame = PresentationFrame::of_test(&game.sim, &game.rules);
    let building = frame.object(id).unwrap();
    assert_eq!(building.owner(), enemy);
    assert_eq!(
        building.structure_art().unwrap().civilian_exterior,
        Some(neutral)
    );
    assert!(!game.sim.fog().is_object_fogged(game.viewer, id));
    game.run(4.2);
    assert!(game.covers([20.5, 32.5]));
    assert!(!game.coverage.contacts.contains_key(&id));
    assert!(!game.coverage.sightings.contains_key(&id));
}

#[test]
fn detection_covers_the_entire_field_as_soon_as_power_is_available() {
    let (mut game, _) = Match::with_radar();
    let near = game.spawn("HTNK", "Russians", [20, 32]);
    let far = game.spawn("HTNK", "Russians", [37, 32]);
    game.spawn("HTNK", "Russians", [50, 32]);
    game.spawn("HTNK", "Americans", [22, 32]);
    game.spawn("SNEAK", "Russians", [24, 32]);

    let unknown = ContactIcon::Unknown;
    game.run(0.02);
    assert_eq!(game.reports(), [(near, unknown), (far, unknown)]);
    game.run(3.0);
    assert_eq!(game.reports(), [(near, unknown), (far, unknown)]);
}

#[test]
fn a_contact_is_known_from_when_it_was_in_sight_until_it_is_lost() {
    let (mut game, _) = Match::with_radar();
    let cell = [20, 32];
    let tank = game.spawn("HTNK", "Russians", cell);
    game.run(1.0);
    assert_eq!(game.reports(), [(tank, ContactIcon::Unknown)]);
    assert!(game.coverage.echoes(game.viewer).next().is_none());

    game.show(cell, true);
    game.run(0.1);
    assert_eq!(game.reports(), []);
    assert!(game.coverage.echoes(game.viewer).next().is_none());
    assert!(game.coverage.contacts.contains_key(&tank), "it fades");
    game.run(1.0);
    assert!(game.coverage.contacts.is_empty());

    game.show(cell, false);
    game.run(0.1);
    assert_eq!(game.reports(), [(tank, ContactIcon::Vehicle)]);
    let (id, at, shape) = game.coverage.echoes(game.viewer).next().unwrap();
    assert_eq!(id, tank);
    assert_eq!(at, game.coverage.contacts[&tank].at);
    assert_eq!(game.sim.interner().resolve(shape.kind), "HTNK");
    assert!(
        game.coverage
            .echoes(game.sim.intern("Russians"))
            .next()
            .is_none()
    );

    // Without eyes and radar on it, nobody knows any longer what it was.
    game.power(false);
    game.run(0.02);
    assert!(game.coverage.echoes(game.viewer).next().is_none());
    game.run(0.98);
    assert!(game.coverage.contacts.is_empty());
    game.power(true);
    game.run(1.0);
    assert_eq!(game.reports(), [(tank, ContactIcon::Unknown)]);
    assert!(game.coverage.echoes(game.viewer).next().is_none());
}

#[test]
fn a_disguise_as_a_third_house_never_gives_radar_the_real_unit_or_colour() {
    let (mut game, _) = Match::with_radar();
    let cell = [20, 32];
    let tank = game.spawn("HTNK", "Russians", cell);
    let worn = game.sim.intern("RELAY");
    let third = game.sim.intern("French");
    game.sim
        .houses_mut_for_test()
        .get_or_register_for_test(third, || {
            crate::sim::house_state::HouseState::new(third, 0, None, false, 0, 10)
        });
    let mut disguise = crate::sim::cloak_disguise::DisguiseRuntime::new(0);
    disguise.acquire(0, Some(worn), Some(third));
    *game
        .sim
        .entities_mut_for_test()
        .get_mut_for_test(tank)
        .unwrap()
        .disguise_mut_for_test() = disguise;
    game.show(cell, true);
    let frame = PresentationFrame::of_test(&game.sim, &game.rules);
    let target = frame.object(tank).unwrap();
    assert!(!target.seen.disguised_to_observer);
    assert!(DrawState::draws_disguise(target, 0, target.seen.observer));
    game.tick(&frame, 20);
    assert!(!game.coverage.sightings.contains_key(&tank));
    game.show(cell, false);
    game.run(1.0);
    assert!(game.reports().is_empty());
    assert!(game.coverage.echoes(game.viewer).next().is_none());
}

#[test]
fn radar_ghost_follows_estimates_and_a_broken_track_never_reuses_the_model() {
    let (mut game, _) = Match::with_radar();
    let tank = game.spawn("HTNK", "Russians", [20, 32]);
    game.show([20, 32], true);
    game.run(0.1);
    game.show([20, 32], false);
    game.run(2.);
    let (id, at, shape) = game.coverage.echoes(game.viewer).next().unwrap();
    assert_eq!(id, tank);
    assert_eq!(at, game.coverage.contacts[&tank].at);
    assert_ne!(at[..2], [20.5, 32.5], "the model must inherit radar error");
    game.run(3.);
    assert_eq!(
        game.coverage.echoes(game.viewer).next().unwrap().2.heading,
        shape.heading,
        "stationary radar noise should not turn the model"
    );
    game.power(false);
    game.run(0.02);
    assert!(game.coverage.contacts[&tank].goes.is_some());
    assert!(game.coverage.echoes(game.viewer).next().is_none());
    game.power(true);
    game.run(0.02);
    assert_eq!(game.reports(), [(tank, ContactIcon::Unknown)]);
    assert!(game.coverage.echoes(game.viewer).next().is_none());
    game.show([20, 32], true);
    game.run(0.02);
    game.show([20, 32], false);
    game.run(0.02);
    assert_eq!(game.coverage.echoes(game.viewer).count(), 1);
    game.show([20, 32], true);
    game.run(0.02);
    assert_eq!(game.coverage.echoes(game.viewer).count(), 0);
}

#[test]
fn radar_ghost_turns_on_the_short_arc_once_per_tick_and_holds_between_sweeps() {
    let (mut game, _) = Match::with_radar();
    let tank = game.spawn("HTNK", "Russians", [20, 32]);
    game.show([20, 32], true);
    game.run(0.02);
    let seen = game.coverage.sightings.get_mut(&tank).unwrap();
    seen.shape.heading = 64000;
    seen.course = 4096;
    let at = seen.direct.unwrap().at;
    let tick = seen.frame;
    seen.follow_mark(at, tick + 1);
    assert_eq!(seen.shape.heading, 512);
    seen.follow_mark(at, tick + 1);
    assert_eq!(seen.shape.heading, 512, "redrawing cannot turn a model");
    seen.follow_mark(at, tick + 4);
    assert_eq!(seen.shape.heading, 4096);
    seen.follow_mark([at[0] + 2., at[1], at[2]], tick + 8);
    let course = crate::util::direction_tables::facing16_from_delta(512, 0);
    assert_eq!(seen.course, course);
    seen.follow_mark([at[0] + 2., at[1], at[2]], tick + 24);
    assert_eq!(seen.shape.heading, course);
}

#[test]
fn a_radar_without_power_goes_dark() {
    let (mut game, radar) = Match::with_radar();
    game.run(3.0);
    assert!(game.covers([30.0, 32.0]));
    game.power(false);
    game.run(1.0);
    assert!(!game.covers([30.0, 32.0]));
    assert!(!game.coverage.in_motion());

    // Selected, it still shows what it would see.
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(radar, true);
    game.run(1.0);
    let moment = game.coverage.moment();
    assert_eq!((moment.focus_strength, moment.focus_idle), (1.0, 1.0));
    assert!(
        game.coverage
            .focus
            .as_ref()
            .unwrap()
            .radar
            .cover
            .sees([30.0, 32.0])
    );
    assert!(!game.coverage.in_motion());
}

#[test]
fn deselection_restores_the_same_network_without_rebuilding_or_animating_it() {
    let (mut game, radar) = Match::with_radar();
    game.run(0.4);
    let network = game.coverage.network_revision;
    assert!(game.covers([30., 32.]));
    for selected in [true, false] {
        game.sim
            .entities_mut_for_test()
            .set_selected_for_test(radar, selected);
        game.run(0.04);
        let strength = game.coverage.moment().focus_strength;
        assert!(strength > 0. && strength < 1.);
        game.run(0.3);
        assert_eq!(game.coverage.focus.is_some(), selected);
        assert_eq!(game.coverage.network_revision, network);
        assert!(game.covers([30., 32.]));
        assert_eq!(game.coverage.in_motion(), selected);
        assert_eq!(game.coverage.moment().selection.is_some(), selected);
        assert!(!game.coverage.map_changing(), "the minimap stays cached");
    }
    game.power(false);
    game.run(0.4);
    assert!(game.coverage.all.was.field(0).corners.is_empty());
    assert!(game.coverage.all.is.field(0).corners.is_empty());
}

#[test]
fn a_blackout_during_a_fade_drops_the_target_immediately() {
    let (mut game, _) = Match::with_radar();
    game.spawn("HTNK", "Russians", [20, 32]);
    game.run(0.04);
    assert_eq!(game.coverage.anchors().count(), 1);
    game.power(false);
    game.run(0.02);
    assert_eq!(game.coverage.anchors().count(), 0);
    assert!(!game.covers([20.5, 32.5]));
    // The fading marker is presentation-only.
    assert_eq!(game.coverage.instances().len(), 1);
    game.run(0.7);
    assert!(game.coverage.instances().is_empty());
    assert!(!game.coverage.in_motion());
}

#[test]
fn a_second_station_keeps_its_own_contacts_when_the_first_retires() {
    let mut coverage = RadarCoverage {
        relief: Relief::new(96, vec![Some((0, 0)); 96 * 96]),
        ..Default::default()
    };
    let a = (
        1,
        Provider {
            emitter: Emitter { center: [22., 46.] },
            mobile: false,
            drawn_bearing: None,
            sector: None,
        },
    );
    let b = (
        2,
        Provider {
            emitter: Emitter { center: [68., 46.] },
            mobile: false,
            drawn_bearing: None,
            sector: None,
        },
    );
    assert!(coverage.follow_radars(&BTreeMap::from([a]), false));
    assert!(coverage.follow_radars(&BTreeMap::from([a, b]), false));
    assert!(coverage.all.is.sees([20., 46.]));
    assert!(coverage.all.is.sees([45., 46.]));
    assert!(coverage.all.is.sees([70., 46.]));
    assert!(coverage.follow_radars(&BTreeMap::from([b]), false));
    assert!(!coverage.all.is.sees([20., 46.]));
    assert!(coverage.all.is.sees([45., 46.]));
    assert!(coverage.all.is.sees([70., 46.]));
}

/// The sheet follows a radar building on the cursor to the cell it is over
/// and shows what it would see there.
#[test]
fn placing_a_radar_shows_what_it_would_see() {
    let mut game = Match::new();
    game.placing = Some([30.0, 30.0]);
    game.run(0.4);
    let moment = game.coverage.moment();
    assert_eq!((moment.focus_strength, moment.focus_idle), (1.0, 0.0));
    assert!(
        game.coverage
            .focus
            .as_ref()
            .unwrap()
            .radar
            .cover
            .sees([10.0, 30.0])
    );
    assert!(moment.selection.is_none(), "placement has no active sweep");
    assert!(!game.covers([10.0, 30.0]), "it isn't built yet");
    let network = game.coverage.network_revision;
    let station = game.coverage.focus_revision;
    game.placing = Some([50.0, 30.0]);
    game.run(0.02);
    let focus = game.coverage.focus.as_ref().unwrap();
    assert!(!focus.radar.cover.sees([10.0, 30.0]));
    assert_eq!(focus.radar.source.emitter.center, [50.0, 30.0]);
    assert_eq!(game.coverage.network_revision, network);
    assert_ne!(game.coverage.focus_revision, station);
    assert!(!game.coverage.in_motion());

    game.placing = None;
    game.run(0.4);
    assert_eq!(game.coverage.moment().focus_strength, 0.0);
    assert!(!game.coverage.in_motion());
}

/// The game draws a new picture only for what moves, so the coverage has to
/// come to rest once its radars have started and nothing is reported.
#[test]
fn the_picture_rests_once_all_is_shown() {
    let (mut game, _) = Match::with_radar();
    game.run(0.06);
    assert!(game.coverage.in_motion());
    game.run(FADE_SECONDS);
    assert!(!game.coverage.in_motion());
    let (picture, sheet) = (game.coverage.picture(), game.coverage.network_revision);
    game.run(1.0);
    assert_eq!(game.coverage.picture(), picture);
    assert_eq!(game.coverage.network_revision, sheet);

    game.spawn("HTNK", "Russians", [20, 32]);
    game.run(0.1);
    assert!(game.coverage.in_motion());
    assert_ne!(game.coverage.picture(), picture);
}

/// Returning from a long pause cannot skip an entire fade.
#[test]
fn time_that_nobody_saw_does_not_pass() {
    let (mut game, _) = Match::with_radar();
    game.run(0.1);
    let before = game.coverage.now;
    game.clock_ms += 60_000;
    game.run(0.02);
    assert!(game.coverage.now - before < 0.2);
}

#[test]
fn the_pointer_lights_a_contact_up() {
    let (mut game, _) = Match::with_radar();
    let tank = game.spawn("HTNK", "Russians", [20, 32]);
    game.run(1.0);
    assert_eq!(game.coverage.instances()[0].hover, 0.0);
    game.hovered = Some(tank);
    game.run(0.2);
    assert_eq!(game.coverage.instances()[0].hover, 1.0);
    let anchors: Vec<_> = game.coverage.anchors().map(|(id, ..)| id).collect();
    assert_eq!(anchors, [tank]);
}

/// A contact stays within its reach of the enemy and never jumps.
#[test]
fn a_contact_drifts_slowly_around_the_enemy() {
    for id in [3, 77, 4_096] {
        let mut last = drift(id, 0);
        for frame in 1..2_000 {
            let [x, y] = drift(id, frame);
            assert!(x.hypot(y) <= DRIFT_REACH);
            let step = (x - last[0]).hypot(y - last[1]);
            assert!(step < 8.0, "contact {id} jumps {step} leptons");
            last = [x, y];
        }
    }
}

/// Dark house colours still stand out from fogged ground.
#[test]
fn contacts_are_never_dark() {
    for rgb in [[0, 0, 0], [20, 20, 160], [90, 0, 0], [255, 25, 25]] {
        let [r, g, b] = contact_color(rgb);
        let light = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        assert!(light > 0.19, "{rgb:?} shows at {light}");
    }
    let [r, g, b] = contact_color([255, 25, 25]);
    assert!(r > 0.95 && g < 0.1 && b < 0.1, "red stays red");
}

#[test]
fn switching_the_viewer_cannot_reuse_previous_coverage_or_contacts() {
    let (mut game, _) = Match::with_radar();
    game.spawn("HTNK", "Russians", [20, 32]);
    game.run(0.3);
    let revision = game.coverage.network_revision;
    assert_eq!(game.coverage.anchors().count(), 1);
    game.viewer = game.sim.intern("Russians");
    // Rebuild the observation facts from the new house as a real switch does.
    game.sim
        .session_mut_for_test()
        .set_current_house_for_test(Some(game.viewer));
    game.run(0.02);
    assert!(!game.covers([20.5, 32.5]));
    assert!(game.coverage.instances().is_empty());
    assert_ne!(game.coverage.network_revision, revision);
}

#[test]
fn only_continuous_observation_preserves_the_recognized_symbol() {
    let (mut game, _) = Match::with_radar();
    let cell = [20, 32];
    let tank = game.spawn("HTNK", "Russians", cell);
    game.spawn("HTNK", "Russians", [61, 32]);
    game.run(0.10);
    assert!(game.coverage.sightings.is_empty());

    // A unit entering fog while in range keeps its class.
    game.show(cell, true);
    game.run(0.04);
    game.show(cell, false);
    game.run(0.06);
    assert_eq!(game.reports(), [(tank, ContactIcon::Vehicle)]);

    // One lost report suffices, even if the same icon has not yet faded.
    game.power(false);
    game.run(0.02);
    assert!(game.coverage.sightings.is_empty());
    assert_eq!(game.coverage.anchors().count(), 0);
    game.power(true);
    game.run(0.02);
    assert_eq!(game.reports(), [(tank, ContactIcon::Unknown)]);
}

#[test]
fn a_relay_tracks_subcell_motion_and_drops_contacts_when_it_returns() {
    let (mut game, _) = Match::with_radar();
    let truck = game.spawn("RELAY", "Americans", [19, 32]);
    let enemy = game.spawn("HTNK", "Russians", [49, 32]);
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(truck, true);
    let drive = |game: &mut Match, x: i32| {
        game.sim
            .entities_mut_for_test()
            .get_mut_for_test(truck)
            .unwrap()
            .position
            .put_world_xy([x, 32 * 256 + 128]);
        game.run(0.02);
        let focus = game.coverage.focus.as_ref().unwrap();
        assert_eq!(focus.radar.source.emitter.center, [x as f32 / 256.0, 32.5]);
        let edge = x as f32 / 256.0 + ground::REACH;
        for (offset, expected) in [(-0.1, true), (0.1, false)] {
            let point = [edge + offset, 32.5];
            assert_eq!(focus.radar.cover.sees(point), expected);
            assert_eq!(game.covers(point), expected);
        }
    };
    drive(&mut game, 19 * 256 + 64);
    assert!(game.reports().is_empty());
    let revision = game.coverage.network_revision;
    drive(&mut game, 19 * 256 + 192);
    assert!(game.coverage.network_revision > revision);
    assert_eq!(game.coverage.all.way(game.coverage.now), 1.);
    assert_eq!(game.reports(), [(enemy, ContactIcon::Unknown)]);
    drive(&mut game, 23 * 256 + 128);
    drive(&mut game, 17 * 256 + 128);
    assert!(game.reports().is_empty());
    assert!(game.covers([4.5, 32.5]));
    game.run(0.4);
    assert_eq!(game.coverage.anchors().count(), 0);
}

#[test]
fn a_relay_requires_a_live_link_and_does_not_lend_coverage_to_enemies() {
    let (mut game, _) = Match::with_radar();
    let truck = game.spawn("RELAY", "Americans", [25, 32]);
    game.spawn("RELAY", "Russians", [55, 32]);
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(truck, true);
    game.run(0.4);
    assert!(game.covers([50.5, 32.5]));
    assert!(!game.covers([60.5, 32.5]));
    game.power(false);
    game.run(0.4);
    assert!(game.coverage.radars.is_empty());
    assert_eq!(game.coverage.moment().focus_idle, 1.);
    game.power(true);
    game.run(0.4);
    assert!(game.covers([50.5, 32.5]));
    game.sim.entities_mut_for_test().remove(truck);
    game.run(0.4);
    assert!(!game.covers([50.5, 32.5]));
    assert!(game.coverage.focus.is_none());
}

#[test]
fn an_offline_relay_and_the_restored_network_agree_at_a_cliff() {
    let mut cells = vec![Some((0, 0)); 80 * 80];
    for y in 34..45 {
        cells[y * 80 + 45] = Some((4, 0));
    }
    let mut coverage = RadarCoverage {
        relief: Relief::new(80, cells),
        ..Default::default()
    };
    let source = Provider {
        emitter: Emitter {
            center: [40.125, 40.875],
        },
        mobile: true,
        drawn_bearing: None,
        sector: None,
    };
    let focus = |idle| {
        Some(Aim {
            selected_id: Some(7),
            source,
            idle,
        })
    };
    coverage.follow_focus(focus(true), 0.5, false);
    let expected = &coverage.focus.as_ref().unwrap().radar.cover;
    assert!(!expected.sees([50.5, 40.5]));
    assert_ne!(*expected, Cover::of(&coverage.relief, source.emitter));
    coverage.follow_radars(&BTreeMap::from([(7, source)]), false);
    coverage.follow_focus(focus(false), 0.5, false);
    assert_eq!(coverage.moment().focus_idle, 0.);
    assert!(coverage.focus.as_ref().unwrap().radar.cover == coverage.all.is);
}

#[test]
fn a_relay_in_a_road_tunnel_or_transport_stops_reporting() {
    use crate::map::tube_facts::TubeId;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
    use crate::sim::passenger::PassengerRole;
    let (mut game, _) = Match::with_radar();
    let truck = game.spawn("RELAY", "Americans", [25, 32]);
    let carrier = game.spawn("HTNK", "Americans", [25, 33]);
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(truck, true);
    game.run(0.02);
    assert!(game.covers([50.5, 32.5]));
    let tube = LowBridgeTubeMovementState::for_test(TubeId(0), 1, DriveCoord::cell(26, 32, 0));
    game.sim
        .entities_mut_for_test()
        .set_low_bridge_tube_state(truck, Some(tube));
    game.run(0.4);
    assert!(!game.covers([50.5, 32.5]));
    assert!(game.coverage.focus.is_none());
    game.sim
        .entities_mut_for_test()
        .set_low_bridge_tube_state(truck, None);
    game.run(0.02);
    assert!(game.covers([50.5, 32.5]));
    game.sim
        .entities_mut_for_test()
        .get_mut_for_test(truck)
        .unwrap()
        .set_passenger_role_for_test(PassengerRole::inside_for_test(carrier, false));
    game.run(0.4);
    assert!(!game.covers([50.5, 32.5]));
}

#[test]
fn mobile_fog_sight_replaces_pings_and_pick_concealment_only_on_known_ground() {
    use crate::app::match_runtime::tactical_queries::translucent_fog_conceals_entity;
    use crate::sim::vision::SightAdmission;

    let (mut game, station) = Match::with_radar();
    game.sim
        .session_mut_for_test()
        .set_game_mode(ScenarioGameMode::Skirmish);
    let viewer = game.viewer;
    let scout = game.spawn("HTNK", "Americans", [20, 32]);
    let near = game.spawn("HTNK", "Russians", [29, 32]);
    let far = game.spawn("HTNK", "Russians", [33, 32]);
    let building = game.spawn("GAAIRC", "Russians", [18, 41]);
    let hidden = |game: &Match, id| {
        translucent_fog_conceals_entity(&game.sim, viewer, game.sim.entities().get(id).unwrap())
    };
    // An eight-cell scout and a station with the same sight. Each holding
    // supplies just its own cell so only the additional view can see here.
    let fog = game.sim.fog_mut_for_test();
    for (id, x, y) in [(scout, 20, 32), (station, 11, 31)] {
        fog.take_sight_admission(id, viewer, false);
        fog.retain_sight_admission(
            id,
            viewer,
            SightAdmission {
                latched: true,
                owner: viewer,
                origin: (x, y, 0),
                radius: 8,
                cells: vec![(x, y)],
            },
            false,
        );
    }
    fog.set_object_fogged_for_test(viewer, building, true);
    assert!(hidden(&game, near) && hidden(&game, building));
    game.run(0.5);
    assert!(game.reports().contains(&(near, ContactIcon::Unknown)));

    game.sim.prepare_match_fog_view("Americans", &game.rules);
    let fog = game.sim.fog();
    assert!(fog.is_cell_visible(viewer, 32, 32));
    assert!(!fog.is_cell_visible(viewer, 33, 32));
    assert!(
        !fog.is_cell_visible(viewer, 2, 31),
        "a station gains no range"
    );
    assert!(!hidden(&game, near) && hidden(&game, far));
    assert!(!hidden(&game, building) && !fog.is_object_fogged(viewer, building));
    game.run(0.5);
    assert_eq!(game.reports(), [(far, ContactIcon::Unknown)]);

    let fog = game.sim.fog_mut_for_test();
    fog.set_ground_bits_for_test(viewer, 29, 32, 0);
    assert!(hidden(&game, near));
    assert!(!game.sim.fog().is_cell_revealed(viewer, 29, 32));
    let fog = game.sim.fog_mut_for_test();
    fog.set_ground_bits_for_test(viewer, 29, 32, 0x08);
    fog.take_sight_admission(scout, viewer, false);
    game.sim.prepare_match_fog_view("Americans", &game.rules);
    assert!(hidden(&game, near) && hidden(&game, building));
    assert!(game.sim.fog().is_object_fogged(viewer, building));
    game.run(0.5);
    assert!(game.reports().contains(&(near, ContactIcon::Vehicle)));
}

#[test]
fn a_crest_softens_only_the_picture_and_never_delays_contact_admission() {
    let side = 80;
    let cells = (0..side * side)
        .map(|i| Some((if i % side >= 41 { 4 } else { 0 }, 0)))
        .collect();
    let ground = Relief::new(side, cells);
    let source = |x| Provider {
        emitter: Emitter { center: [x, 40.5] },
        mobile: true,
        drawn_bearing: None,
        sector: Some(Sector {
            bearing: 16384,
            degrees: 120,
        }),
    };
    let mut radar = Radar::new(&ground, source(40.95));
    let point = [49.5, 40.5];
    let brightness = |radar: &Radar| {
        let f = radar.cover.field(1);
        let offset = (40 - f.origin[1]) * f.width + 49 - f.origin[0];
        f.corners[offset as usize][0].ground
    };
    assert!(!radar.cover.sees(point));
    radar.relocate(&ground, source(41.05), false, Some(1.));
    assert!(radar.cover.sees(point));
    assert_eq!(brightness(&radar), 0);
    radar.relocate(&ground, source(41.25), false, Some(1.1));
    assert!((126..=129).contains(&brightness(&radar)));
    radar.relocate(&ground, source(41.25), false, Some(1.25));
    assert_eq!(brightness(&radar), 255);
    assert!(radar.previous_terrain.is_none());
    radar.relocate(&ground, source(40.95), false, Some(1.3));
    assert!(!radar.cover.sees(point));
    assert_eq!(brightness(&radar), 255);
}

#[test]
fn directional_relays_apply_the_sector_to_detection_and_full_network_sharing() {
    let ground = Relief::new(96, vec![Some((0, 0)); 96 * 96]);
    let point = [42.5, 42.5];
    let radar = |bearing, degrees| {
        Radar::new(
            &ground,
            Provider {
                emitter: Emitter { center: point },
                mobile: true,
                drawn_bearing: None,
                sector: Some(Sector { bearing, degrees }),
            },
        )
    };
    let north = radar(0, 120);
    let east = radar(16384, 60);
    let both = Cover::joined([&north.cover, &east.cover]);
    for (at, n, e) in [
        ([42.5, 20.5], true, false),
        ([63., 42.5], false, true),
        ([59., 26.], true, false),
        ([42.5, 65.], false, false),
        ([75., 42.5], false, true),
        ([87.4, 42.5], false, true),
        ([87.6, 42.5], false, false),
    ] {
        assert_eq!(north.cover.sees(at), n, "north {at:?}");
        assert_eq!(east.cover.sees(at), e, "east {at:?}");
        assert_eq!(both.sees(at), n || e, "network {at:?}");
    }
}

#[test]
fn narrowing_the_array_extends_real_contacts_and_the_minimap_front() {
    use steering::Order;
    for (width, reach, expected) in [(120, 30, 1), (90, 36, 2), (60, 45, 3)] {
        let (mut game, _) = Match::with_radar();
        let truck = game.spawn("ARRAY", "Americans", [15, 32]);
        let enemies =
            [28, 34, 42, 46].map(|distance| game.spawn("HTNK", "Russians", [15 + distance, 32]));
        game.sim
            .entities_mut_for_test()
            .set_selected_for_test(truck, true);
        game.run(0.02);
        let tracker = game.coverage.arrays.get_mut(&truck).unwrap();
        tracker.order(Order::Point(16384));
        tracker.order(Order::Width(Some(width)));

        game.run(2.2);
        assert!(game.reports().is_empty(), "no real pass yet at {width}°");
        game.run(0.3);
        let selected = game.coverage.moment().selection.unwrap();
        assert!((selected.sweep_radius - reach as f32 * 2. / 3.).abs() < 0.001);
        // By 2.5 seconds two decorative waves have passed for every width.
        // Only the narrow beam's 30-cell front has crossed the first tank.
        assert_eq!(game.reports().len(), usize::from(width == 60));
        let cover = &game.coverage.radars[&truck].cover;
        let end = 15.5 + reach as f32;
        assert!(cover.sees([end - 0.1, 32.5]));
        assert!(!cover.sees([end + 0.1, 32.5]));
        game.run(1.4);
        let ids: Vec<_> = game.reports().into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, &enemies[..expected], "width {width}");
        let speed = f64::from(reach) * 8. / 30.;
        for (&id, distance) in ids.iter().zip([28., 34., 42.]) {
            let hit = game.coverage.contacts[&id].echo.unwrap();
            assert!(
                (hit - distance / speed).abs() <= 0.0201,
                "{width}° at {distance}: {hit}"
            );
        }
        assert_eq!(
            game.coverage.readout(true).unwrap().returns,
            Some((reach as f32, expected))
        );

        game.coverage
            .arrays
            .get_mut(&truck)
            .unwrap()
            .order(Order::Width(Some(120)));
        game.run(0.5);
        assert_eq!(game.reports(), [(enemies[0], ContactIcon::Unknown)]);
        assert!(!game.covers([49.5, 32.5]));
    }
}

#[test]
fn unattended_array_discovers_and_reacquires_a_group_beyond_the_wide_arc() {
    let (mut game, _) = Match::with_radar();
    let truck = game.spawn("ARRAY", "Americans", [16, 32]);
    let contacts =
        [[44, 32], [50, 29], [56, 35], [59, 32]].map(|at| game.spawn("HTNK", "Russians", at));
    game.spawn("SNEAK", "Russians", [57, 33]);
    game.spawn("HTNK", "Russians", [62, 32]);
    // No selection, special order or initial visibility. A concealed group
    // cannot affect steering before a genuine sweep reports it.
    game.run(3.4);
    assert!(game.reports().is_empty());
    assert_eq!(game.coverage.arrays[&truck].degrees, 120);
    assert!(!game.covers([59.5, 32.5]));
    game.run(12.6);
    let t = &game.coverage.arrays[&truck];
    assert_eq!(t.mode, Mode::Auto);
    assert_eq!(t.width, None);
    assert_eq!(t.degrees, 60);
    assert_eq!(t.status(), "TRACKING");
    assert!(game.coverage.moment().selection.is_none());
    let reports: Vec<_> = game.reports().into_iter().map(|(id, _)| id).collect();
    assert_eq!(reports, contacts);
    for id in contacts {
        assert!(game.coverage.contacts[&id].echo.is_some());
        game.sim.entities_mut_for_test().remove(id);
    }
    game.run(1.);
    assert!(game.reports().is_empty());
    assert_eq!(game.coverage.arrays[&truck].degrees, 120);
}

#[test]
fn station_rings_wrap_without_rebuilding_masks_or_advancing_the_minimap() {
    let (mut game, station) = Match::with_radar();
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(station, true);
    game.run(0.52);
    let phase = |game: &Match| {
        let radar = game.coverage.moment().selection.unwrap();
        assert_eq!(radar.center, [11.5, 31.5]);
        assert_eq!(radar.half_angle, 0.);
        radar.pulse_phase
    };
    let initial = phase(&game);
    let revisions = (
        game.coverage.picture(),
        game.coverage.focus_revision,
        game.coverage.network_revision,
    );
    game.run(1.0);
    assert!((phase(&game) - initial - 0.4).abs() < 0.001);
    game.run(1.5);
    assert!((phase(&game) - initial).abs() < 0.001);
    assert_eq!(
        revisions,
        (
            game.coverage.picture(),
            game.coverage.focus_revision,
            game.coverage.network_revision
        )
    );
}

#[test]
fn narrow_scans_do_not_bypass_a_crest_or_see_to_the_side() {
    let side = 104;
    let ridge = Relief::new(
        side,
        (0..side * side)
            .map(|i| Some((if i % side == 58 { 4 } else { 0 }, 0)))
            .collect(),
    );
    let radar = Radar::new(
        &ridge,
        Provider {
            emitter: Emitter {
                center: [20.5, 52.5],
            },
            mobile: true,
            drawn_bearing: None,
            sector: Some(Sector {
                bearing: 16384,
                degrees: 60,
            }),
        },
    );
    assert!(radar.cover.sees([55.5, 52.5]));
    assert!(!radar.cover.sees([62.5, 52.5]));
    assert!(!radar.cover.sees([45.5, 77.5]));
}

#[test]
fn only_a_pure_friendly_array_selection_opens_the_console() {
    let (mut game, _) = Match::with_radar();
    let first = game.spawn("ARRAY", "Americans", [19, 32]);
    let second = game.spawn("ARRAY", "Americans", [21, 32]);
    let tank = game.spawn("HTNK", "Americans", [23, 32]);
    let enemy = game.spawn("ARRAY", "Russians", [24, 32]);
    let select = |game: &mut Match, id, value| {
        game.sim
            .entities_mut_for_test()
            .set_selected_for_test(id, value)
    };
    select(&mut game, first, true);
    select(&mut game, second, true);
    game.run(0.20);
    assert_eq!(game.coverage.controls.selection, vec![first, second]);
    assert!(!game.coverage.arrays.contains_key(&enemy));
    assert!(game.coverage.moment().selection.is_some());
    select(&mut game, tank, true);
    game.run(0.22);
    assert!(game.coverage.controls.current.is_none());
    assert!(game.coverage.moment().selection.is_none());
    assert_eq!(game.coverage.arrays.len(), 2);
    select(&mut game, tank, false);
    select(&mut game, first, false);
    game.run(0.22);
    assert_eq!(game.coverage.controls.current, Some(second));
}

#[test]
fn ground_lighting_uses_the_drawn_bearing_while_the_minimap_keeps_the_scan() {
    let (mut game, _) = Match::with_radar();
    let truck = game.spawn("ARRAY", "Americans", [32, 32]);
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(truck, true);
    game.run(0.6);
    let settled = game.coverage.moment().selection.unwrap();
    assert_eq!(settled.ground_axis, settled.axis);

    // Halfway through a turn the terrain mask can trail the scan by half a tick.
    let source = &mut game.coverage.focus.as_mut().unwrap().radar.source;
    let drawn = source.sector.unwrap().bearing.wrapping_sub(256);
    source.drawn_bearing = Some(drawn);
    let turning = game.coverage.moment().selection.unwrap();
    assert_eq!(turning.axis, settled.axis);
    assert_eq!(turning.ground_axis, steering::bearing_axis(drawn));
    assert_ne!(turning.axis, turning.ground_axis);
}

#[test]
fn only_ground_arrays_keep_phase_across_slow_shimmer_cycles() {
    let (mut game, _) = Match::with_radar();
    let truck = game.spawn("ARRAY", "Americans", [32, 32]);
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(truck, true);
    game.run(0.6);
    let phase = |game: &Match| game.coverage.moment().selection.unwrap().pulse_phase;
    game.coverage.now = 3.75;
    assert_eq!(phase(&game), 1.5);
    game.coverage.now += 240.;
    assert_eq!(phase(&game), 1.5);
    game.coverage
        .arrays
        .get_mut(&truck)
        .unwrap()
        .order(steering::Order::Mode(Mode::AirTrack));
    assert_eq!(phase(&game), 0.5);
}

#[test]
fn selected_fixed_array_redraws_both_views_without_rebuilding_coverage() {
    let (mut game, _) = Match::with_radar();
    let truck = game.spawn("ARRAY", "Americans", [32, 32]);
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(truck, true);
    game.run(0.6);
    let before = game.coverage.picture();
    let masks = (game.coverage.network_revision, game.coverage.focus_revision);
    let front = game.coverage.moment().selection.unwrap().sweep_radius;
    assert!(game.reports().is_empty());
    assert!(game.coverage.in_motion());
    game.run(0.5);
    assert!(game.coverage.picture() > before);
    assert!((game.coverage.moment().selection.unwrap().sweep_radius - front - 4.).abs() < 0.001);
    assert_eq!(
        masks,
        (game.coverage.network_revision, game.coverage.focus_revision)
    );
    game.power(false);
    game.run(0.5);
    assert_eq!(game.coverage.moment().focus_idle, 1.);
    // The map stays quiet after the aerial has lowered.
    assert!(!game.coverage.map_changing());
    let stopped = game.coverage.picture();
    game.run(1.2);
    assert_eq!(game.coverage.array_pose(truck).unwrap().1, 0);
    assert_eq!(game.coverage.picture(), stopped);
    assert!(!game.coverage.in_motion());
}

fn airborne_target(game: &mut Match, cell: [u16; 2]) -> u64 {
    let id = game.spawn("JET", "Russians", cell);
    game.sim
        .entities_mut_for_test()
        .get_mut_for_test(id)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(800));
    id
}

#[test]
fn opposite_aircraft_keep_two_visible_beams_when_the_panel_settles() {
    let (mut game, _) = Match::with_radar();
    let truck = game.spawn("ARRAY", "Americans", [32, 32]);
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(truck, true);
    for cell in [[12, 32], [52, 32]] {
        airborne_target(&mut game, cell);
        game.show(cell, true);
    }
    game.run(2.);
    let radar = game.coverage.moment().selection.unwrap();
    assert!(radar.air_only);
    assert_eq!(radar.air_beams.iter().flatten().count(), 2);
    let [Some(a), Some(b), None] = radar.air_beams else {
        unreachable!()
    };
    assert!(a.strength > 0. && b.strength > 0.);
    assert!(a.contact[0].min(b.contact[0]) < radar.center[0]);
    assert!(a.contact[0].max(b.contact[0]) > radar.center[0]);
}

#[test]
fn a_held_mark_after_landing_cannot_keep_an_air_beam_alive() {
    let (mut game, _) = Match::with_radar();
    let truck = game.spawn("ARRAY", "Americans", [32, 32]);
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(truck, true);
    let plane = airborne_target(&mut game, [48, 32]);
    game.run(2.3);
    assert!(game.coverage.moment().selection.unwrap().air_beams[0].is_some());
    game.sim
        .entities_mut_for_test()
        .get_mut_for_test(plane)
        .unwrap()
        .position
        .set_exact_z_leptons_for_test(Some(0));
    game.run(0.02);
    assert!(
        game.coverage
            .moment()
            .selection
            .unwrap()
            .air_beams
            .iter()
            .all(Option::is_none)
    );
    assert!(game.coverage.air.is_empty());
    assert!(game.coverage.contacts[&plane].goes.is_none());
    game.run(0.02);
    assert!(!game.coverage.moment().selection.unwrap().air_only);
}

#[test]
fn directional_reports_move_only_on_the_wave_even_when_the_truck_is_deselected() {
    let (mut game, _) = Match::with_radar();
    let truck = game.spawn("ARRAY", "Americans", [32, 32]);
    let enemy = game.spawn("HTNK", "Russians", [48, 32]);
    game.spawn("SNEAK", "Russians", [47, 32]);
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(truck, true);
    game.run(1.94);
    // Keep this a fixed-sector test after the automatic survey becomes due.
    game.coverage
        .arrays
        .get_mut(&truck)
        .unwrap()
        .order(steering::Order::Mode(Mode::Hold));
    assert!(game.covers([48.5, 32.5]));
    assert!(game.coverage.anchors().next().is_none());
    game.run(0.14);
    assert_eq!(game.reports(), [(enemy, ContactIcon::Unknown)]);
    let initial = game.coverage.contacts[&enemy].at;
    assert!(game.coverage.instances()[0].echo > 0.75);
    game.sim
        .entities_mut_for_test()
        .set_selected_for_test(truck, false);
    game.sim
        .entities_mut_for_test()
        .get_mut_for_test(enemy)
        .unwrap()
        .position
        .put_world_xy([54 * 256 + 128, 32 * 256 + 128]);
    game.run(4.5);
    assert!(game.coverage.moment().selection.is_none());
    assert_eq!(game.coverage.contacts[&enemy].at, initial);
    let mark = game.coverage.instances()[0];
    assert_eq!(mark.echo, 0.);
    assert_eq!(
        game.coverage.anchors().next().unwrap().2,
        [mark.at[0], mark.at[1]]
    );
    game.run(0.26);
    let spot = game.coverage.contacts[&enemy].at;
    assert!(spot[0] > initial[0] + 2.5);
    assert!(game.coverage.instances()[0].echo > 0.65);
    // Direct vision takes over immediately. There is no sampling delay in
    // the other direction either when a known unit moves back into fog.
    game.show([54, 32], true);
    game.run(0.02);
    assert!(game.reports().is_empty());
    let visible = game.coverage.sightings[&enemy].direct.unwrap().at;
    let sample_frame = game.coverage.sightings[&enemy].sample_frame;
    game.show([54, 32], false);
    game.sim
        .entities_mut_for_test()
        .get_mut_for_test(enemy)
        .unwrap()
        .position
        .put_world_xy([57 * 256 + 128, 32 * 256 + 128]);
    game.run(0.02);
    assert_eq!(game.reports(), [(enemy, ContactIcon::Vehicle)]);
    assert_eq!(game.coverage.contacts[&enemy].at, visible);
    assert_eq!(game.coverage.echoes(game.viewer).next().unwrap().1, visible);
    // The new point is 25 cells away. At eight cells per second the
    // current front reaches it at 7.125 seconds on the presentation clock.
    game.run(0.20);
    assert!(game.coverage.sweep.radius < 25.);
    assert_eq!(game.coverage.contacts[&enemy].at, visible);
    assert_eq!(game.coverage.echoes(game.viewer).next().unwrap().1, visible);
    assert_eq!(game.coverage.sightings[&enemy].sample_frame, sample_frame);
    game.run(0.16);
    assert!(game.coverage.sweep.radius >= 25.);
    let current = game.coverage.contacts[&enemy];
    assert!(current.echo.is_some());
    // At most 19 ticks of drift since direct vision ended.
    assert!((current.at[0] - 57.5).abs() <= 1.5 * 19. / DRIFT_ONSET);
    game.power(false);
    game.run(0.02);
    assert!(game.coverage.anchors().next().is_none());
    assert!(game.coverage.sightings.is_empty());
}

#[test]
fn overlapping_mobile_scans_share_the_first_return_and_forget_lost_targets() {
    let relief = Relief::new(80, vec![Some((0, 0)); 80 * 80]);
    let radar = |x| {
        Radar::new(
            &relief,
            Provider {
                emitter: Emitter { center: [x, 40.5] },
                mobile: true,
                drawn_bearing: None,
                sector: Some(Sector {
                    bearing: 16384,
                    degrees: 120,
                }),
            },
        )
    };
    let near = radar(20.5);
    let far = radar(12.5);
    let base = Radar::new(
        &relief,
        Provider {
            emitter: Emitter { center: [9., 40.5] },
            mobile: false,
            drawn_bearing: None,
            sector: None,
        },
    );
    let receivers = [
        Receiver {
            id: 1,
            radar: &far,
            swept: 0,
        },
        Receiver {
            id: 2,
            radar: &near,
            swept: 0,
        },
        Receiver {
            id: 3,
            radar: &base,
            swept: 0,
        },
    ];
    let mut sweep = Sweep::default();
    let mut read = |id, when, update, at, covered| {
        sweep.advance(when);
        let result = if covered {
            sweep
                .read(id, at, &receivers, update)
                .map(|(reading, _)| reading)
        } else {
            None
        };
        sweep.end_frame(update);
        result
    };
    let at = [28.5, 40.5];
    assert_eq!(read(1, 0.88, 1, at, true), Some(Reading::Wait));
    assert_eq!(read(1, 1.01, 2, at, true), Some(Reading::Sample));
    assert_eq!(read(1, 2.01, 3, at, true), Some(Reading::Wait));
    assert_eq!(read(1, 2.02, 4, at, false), None);
    assert_eq!(read(1, 2.03, 5, at, true), Some(Reading::Wait));
    assert_eq!(read(1, 4.97, 6, at, true), Some(Reading::Wait));
    // A fast approach can cross the front between two draws.
    assert_eq!(read(1, 5.02, 7, [26.5, 40.5], true), Some(Reading::Sample));
    assert_eq!(read(1, 5.03, 8, [10.5, 40.5], true), Some(Reading::Live));
}

#[test]
fn elevation_uses_the_entire_animation_and_handles_missing_frames() {
    for (angle, expected) in [(0, 0), (12, 4), (30, 10), (60, 20), (255, 20)] {
        assert_eq!(elevation_frame(angle, 21), expected);
        assert_eq!(elevation_frame(angle, 0), 0);
        assert_eq!(elevation_frame(angle, 1), 0);
    }
}

// Two opposed sector edges can tint the same tile even when neither covers its centre.
#[test]
fn merged_corners_cannot_report_a_target_in_the_gap() {
    use steering::Order;
    let (mut game, _) = Match::with_radar();
    let a = game.spawn("ARRAY", "Americans", [48, 45]);
    let b = game.spawn("ARRAY", "Americans", [48, 19]);
    let tank = game.spawn("HTNK", "Russians", [48, 32]);
    game.run(0.02);
    for (id, subcell, y, bearing) in [(a, 192, 45, 8192), (b, 64, 19, 40960)] {
        game.sim
            .entities_mut_for_test()
            .get_mut_for_test(id)
            .unwrap()
            .position
            .put_world_xy([48 * 256 + subcell, y * 256 + 128]);
        let truck = game.coverage.arrays.get_mut(&id).unwrap();
        truck.order(Order::Point(bearing));
        truck.order(Order::Width(Some(90)));
    }
    game.sim
        .session_mut_for_test()
        .set_binary_frame_for_test(80);
    game.run(0.04);
    let at = [48.5, 32.5];
    assert!(game.coverage.radars.values().all(|r| !r.cover.sees(at)));
    assert!(
        game.coverage.all.is.sees(at),
        "exercise a mixed texture cell"
    );
    assert!(game.reports().is_empty());
    assert!(game.coverage.anchors().next().is_none());
    assert!(!game.coverage.sightings.contains_key(&tank));
    game.run(4.1);
    assert!(game.reports().is_empty());
}

#[test]
fn joining_a_target_behind_the_pulse_waits_for_a_real_crossing() {
    let relief = Relief::new(80, vec![Some((0, 0)); 80 * 80]);
    let mount = |x| {
        Radar::new(
            &relief,
            Provider {
                emitter: Emitter { center: [x, 40.5] },
                mobile: true,
                drawn_bearing: None,
                sector: Some(Sector {
                    bearing: 16384,
                    degrees: 120,
                }),
            },
        )
    };
    let near = mount(30.5);
    let far = mount(16.5);
    let receivers = [
        Receiver {
            id: 1,
            radar: &far,
            swept: 0,
        },
        Receiver {
            id: 2,
            radar: &near,
            swept: 0,
        },
    ];
    let target = [38.5, 40.5];
    let mut sweep = Sweep::default();
    let mut step = |when, update, n| {
        sweep.advance(when);
        let result = sweep
            .read(1, target, &receivers[..n], update)
            .map(|(reading, _)| reading);
        sweep.end_frame(update);
        result
    };
    // At 12 cells the near beam (8) has passed and the far one (22) has not.
    assert_eq!(step(1.50, 1, 1), Some(Reading::Wait));
    assert_eq!(step(1.52, 2, 2), Some(Reading::Wait));
    assert_eq!(step(2.76, 3, 2), Some(Reading::Sample));
    assert_eq!(step(2.78, 4, 2), Some(Reading::Wait));
    assert_eq!(step(2.80, 5, 0), None);
}

#[test]
fn surveys_catch_a_stationary_target_on_the_first_turn_at_both_speeds() {
    use steering::Order;
    for (order, start, ms, turn, crossing) in [
        (Order::Scan, 49152, 32, 256, 128),
        (Order::Mode(Mode::Spin), 40960, 16, 384, 240),
        (Order::Mode(Mode::Spin), 40960, 32, 384, 240),
    ] {
        let (mut game, _) = Match::with_radar();
        let id = game.spawn("ARRAY", "Americans", [32, 32]);
        game.run(0.02);
        let truck = game.coverage.arrays.get_mut(&id).unwrap();
        truck.order(Order::Point(start));
        truck.order(Order::Width(Some(90)));
        game.sim
            .session_mut_for_test()
            .set_binary_frame_for_test(100);
        game.run(0.02);
        assert_eq!(game.coverage.arrays[&id].bearing, start);
        let target = game.spawn("HTNK", "Russians", [48, 32]);
        game.coverage.arrays.get_mut(&id).unwrap().order(order);
        let frame = PresentationFrame::of_test(&game.sim, &game.rules);
        let mut first = None;
        for tick in 1..=turn {
            game.tick(&frame, ms);
            if let Some(contact) = game
                .coverage
                .contacts
                .get(&target)
                .filter(|c| c.goes.is_none())
            {
                assert!(game.coverage.radars[&id].cover.sees([48.5, 32.5]));
                let (_, echo) = *first.get_or_insert((tick, contact.echo.unwrap()));
                assert_eq!(contact.echo, Some(echo), "duplicate hit during one pass");
            }
        }
        assert_eq!(game.coverage.arrays[&id].bearing, start);
        let (tick, _) = first.expect("a complete turn must sample an unobstructed tank");
        assert_eq!(
            tick, crossing,
            "{order:?} at {ms}ms should sample on the first crossing"
        );
    }
}

#[test]
fn frozen_redraws_cannot_advance_the_wave_or_collect_contacts() {
    let (mut game, _) = Match::with_radar();
    game.spawn("ARRAY", "Americans", [32, 32]);
    game.spawn("HTNK", "Russians", [48, 32]);
    let frame = PresentationFrame::of_test(&game.sim, &game.rules);
    game.tick(&frame, 20);
    let before = game.coverage.sweep.radius;
    for _ in 0..110 {
        game.redraw(&frame, 20);
    }
    assert_eq!(game.coverage.sweep.radius, before);
    assert!(game.reports().is_empty());
    game.tick(&frame, 20);
    assert!(game.reports().is_empty());
    game.run(2.1);
    assert_eq!(game.reports().len(), 1);
}

#[test]
fn temporary_unavailability_preserves_operators_settings_but_removal_clears_them() {
    use crate::map::tube_facts::TubeId;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
    use crate::sim::passenger::PassengerRole;
    use steering::Order;
    let (mut game, _) = Match::with_radar();
    let id = game.spawn("ARRAY", "Americans", [25, 32]);
    let carrier = game.spawn("HTNK", "Americans", [25, 33]);
    game.run(0.02);
    let t = game.coverage.arrays.get_mut(&id).unwrap();
    t.order(Order::Point(16384));
    t.order(Order::Width(Some(60)));
    t.order(Order::Tilt(Some(36)));
    game.coverage.controls.pinned = true;
    game.sim
        .session_mut_for_test()
        .set_binary_frame_for_test(80);
    game.run(0.02);
    let check = |g: &Match, enabled| {
        let t = &g.coverage.arrays[&id];
        assert_eq!(t.linked(), enabled);
        assert_eq!(g.covers([50.5, 32.5]), enabled);
        assert_eq!(t.steering_order(), Order::Point(16384));
        assert_eq!((t.width, t.tilt), (Some(60), Some(36)));
        assert!(g.coverage.controls.pinned);
    };
    check(&game, true);
    for power in [false, true] {
        game.power(power);
        game.run(0.04);
        check(&game, power);
    }
    let tube = LowBridgeTubeMovementState::for_test(TubeId(0), 1, DriveCoord::cell(26, 32, 0));
    for state in [Some(tube), None] {
        let enabled = state.is_none();
        game.sim
            .entities_mut_for_test()
            .set_low_bridge_tube_state(id, state);
        game.run(0.04);
        check(&game, enabled);
    }
    for role in [
        PassengerRole::inside_for_test(carrier, false),
        PassengerRole::default(),
    ] {
        let enabled = role.is_none();
        game.sim
            .entities_mut_for_test()
            .get_mut_for_test(id)
            .unwrap()
            .set_passenger_role_for_test(role);
        game.run(0.04);
        check(&game, enabled);
    }
    game.sim.entities_mut_for_test().remove(id);
    game.run(0.02);
    assert!(!game.coverage.controls.pinned && !game.coverage.arrays.contains_key(&id));
}

#[test]
fn hostile_vehicle_cannot_be_tracked_in_a_road_tube() {
    use crate::map::tube_facts::TubeId;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
    let (mut game, _) = Match::with_radar();
    let id = game.spawn("HTNK", "Russians", [25, 32]);
    let tube = LowBridgeTubeMovementState::for_test(TubeId(0), 1, DriveCoord::cell(26, 32, 0));
    game.run(0.02);
    assert_eq!(game.reports().len(), 1);
    game.sim
        .entities_mut_for_test()
        .set_low_bridge_tube_state(id, Some(tube));
    game.run(0.02);
    assert!(game.reports().is_empty() && game.coverage.anchors().next().is_none());
    game.sim
        .entities_mut_for_test()
        .set_low_bridge_tube_state(id, None);
    game.run(0.02);
    assert_eq!(game.reports(), [(id, ContactIcon::Unknown)]);
}

#[test]
fn saved_world_reset_drops_previous_contacts_identity_and_orders_even_at_a_later_tick() {
    use crate::app::presentation::state::{MatchPresentationInit, MatchPresentationState};
    let mut view = MatchPresentationState::new(MatchPresentationInit {
        high_terrain_lift: crate::render::locomotor_visual::HighTerrainLift::Native,
        sidebar_layout_spec: Default::default(),
        tooltips: Default::default(),
        in_game_options: Default::default(),
        target_lines: Default::default(),
        digital_display_enabled: false,
        show_placement_preview: false,
        #[cfg(feature = "phobos")]
        show_flash_on_selecting: false,
        show_power_plant_enhancer_range: false,
        show_weeds_counter: false,
        type_select_use_ifv_mode: false,
        superweapon_sidebar_required_significance: 0,
        software_cursor: None,
        ra2_shell_cursor: None,
        hide_laser_trail_effects: false,
        priority_deploy_filtering: false,
    });
    let (mut old, _) = Match::with_radar();
    let id = old.spawn("ARRAY", "Americans", [32, 32]);
    let seen = old.spawn("HTNK", "Russians", [20, 32]);
    let hidden = old.spawn("HTNK", "Russians", [48, 32]);
    old.show([20, 32], true);
    // Point away from the visible tank so Auto cannot turn off the hidden one.
    old.run(0.02);
    old.coverage
        .arrays
        .get_mut(&id)
        .unwrap()
        .order(steering::Order::Point(16384));
    old.run(2.25);
    assert!(old.coverage.sightings.contains_key(&seen));
    assert_eq!(old.reports(), [(hidden, ContactIcon::Unknown)]);
    old.coverage
        .arrays
        .get_mut(&id)
        .unwrap()
        .order(steering::Order::Mode(Mode::Spin));
    old.coverage.controls.pinned = true;
    *view.radar_coverage_mut() = old.coverage;
    view.reset_for_world_load(None);
    assert!(view.radar_coverage().contacts.is_empty());
    let (mut next, _) = Match::with_radar();
    assert_eq!(next.spawn("ARRAY", "Americans", [32, 32]), id);
    assert_eq!(next.spawn("HTNK", "Russians", [24, 32]), seen);
    next.sim
        .session_mut_for_test()
        .set_binary_frame_for_test(1200);
    next.coverage = std::mem::take(view.radar_coverage_mut());
    next.run(0.04);
    assert_eq!(next.coverage.arrays[&id].mode, Mode::Auto);
    assert!(!next.coverage.controls.pinned);
    assert_eq!(next.reports(), [(seen, ContactIcon::Unknown)]);
    assert_eq!(next.coverage.instances().len(), 1);
}
