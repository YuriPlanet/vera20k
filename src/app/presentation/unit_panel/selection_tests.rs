//! The unit drawer must work with and without a live simulation behind the frame.
use super::*;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::presentation::state::{MatchPresentationInit, MatchPresentationState};
use crate::app::strings::Strings;
use crate::render::sidebar_cameo_atlas::SidebarCameoEntry;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, rival_arena};
use crate::sim::runtime::{SimResources, SimRuntime};
use std::sync::Arc;

struct Fixture {
    view: MatchPresentationState,
    host: SimHost,
    strings: Strings,
    input: MatchInputState,
    font: BitFont,
    tanks: [u64; 2],
    soldier: u64,
    ferry: u64,
    enemy: u64,
}

fn fixture() -> Fixture {
    let rules = RuleSet::from_ini(&clear_ground_ini(
        "[VehicleTypes]\n0=ARMOUR\n1=LANDING\n[InfantryTypes]\n0=GUARD\n\
         [ARMOUR]\nUIName=Name:Armour\nStrength=300\nSpeed=5\nPrimary=Cannon\n\
         [Cannon]\nDamage=20\nRange=4\nROF=8\n\
         [LANDING]\nName=Landing craft\nStrength=160\nSpeed=6\nPassengers=5\nSizeLimit=2\n\
         [GUARD]\nName=Outpost guard\nSpeed=4\nStrength=90\nDeployer=yes\nDeployFire=yes\n\
         [BuildingTypes]\n0=FORT\n[FORT]\nStrength=400\nCanBeOccupied=yes\nMaxNumberOccupants=5\n\
         [AircraftTypes]\n0=JET\n1=PATROL\n\
         [JET]\nStrength=100\nSpeed=8\nPrimary=Cannon\n\
         [PATROL]\nStrength=100\nSpeed=8\nPrimary=Cannon\nExtendedAircraftMissions=yes\n",
    ))
    .unwrap();
    let mut sim = rival_arena(&rules, 1);
    let owner = sim.intern("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    let mut spawn = |ty, house, x| sim.spawn_object(ty, house, x, 16, 0, &rules).unwrap();
    let tanks = [
        spawn("ARMOUR", "Americans", 12),
        spawn("ARMOUR", "Americans", 14),
    ];
    let soldier = spawn("GUARD", "Americans", 16);
    let ferry = spawn("LANDING", "Americans", 18);
    let enemy = spawn("ARMOUR", "Russians", 20);
    for id in tanks {
        sim.entities_mut_for_test().set_selected_for_test(id, true);
    }
    let mut host = SimHost::without_drivers_for_test();
    host.install(Some(SimRuntime {
        simulation: sim,
        resources: Arc::new(SimResources::new(rules)),
    }));
    let view = MatchPresentationState::new(MatchPresentationInit {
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
    let widths: Vec<_> = (32u16..128).map(|c| (c, 6)).collect();
    Fixture {
        view,
        host,
        strings: Strings::new(Some(crate::assets::csf_file::test_csf(&[(
            "Name:Armour",
            "Desert tank",
        )]))),
        input: MatchInputState::new(Default::default()),
        font: crate::render::bit_font::tests::make_test_font(&widths, 4),
        tanks,
        soldier,
        ferry,
        enemy,
    }
}

impl Fixture {
    fn show(&mut self, ids: &[u64]) {
        self.view
            .capture_unit_selection(&self.host, &self.strings, ids);
        self.paint();
    }

    fn paint(&mut self) {
        self.view.draw_unit_panel(
            SidebarFrame::new(1024, 768, 100),
            &self.input,
            &self.font,
            None,
        );
    }

    fn at(&self, hit: Hit) -> (f32, f32) {
        let panel = self.view.unit_panel();
        let slot = panel
            .slots
            .iter()
            .find(|(_, h)| *h == hit)
            .unwrap_or_else(|| panic!("{hit:?}"));
        let l = panel.layout.unwrap();
        let p = (
            l.area.x + (slot.0.x + slot.0.w * 0.5) * l.scale,
            l.area.y + (slot.0.y + slot.0.h * 0.5) * l.scale,
        );
        assert_eq!(panel.hit(p), Some(hit));
        p
    }

    fn click(&mut self, hit: Hit) -> Option<Action> {
        let p = self.at(hit);
        assert!(self.view.unit_panel_button(p, 0, true));
        assert!(self.view.unit_panel_button(p, 0, false));
        self.view.take_unit_panel_action()
    }
}

#[test]
fn panel_and_pressed_order_survive_every_draw_beside_a_threaded_tick() {
    let mut f = fixture();
    let ids = f.tanks;
    f.show(&ids);
    let button = f.at(Hit::Order(Command::Stop));
    assert_eq!(
        f.view.unit_panel().selection.groups[0].portrait.name,
        "Desert tank"
    );
    let count = f.view.unit_panel().fills.len();
    assert!(count > 0);
    for _ in 0..6 {
        // A handoff already has a published world copy, even before lend.
        let prep = f.view.prepare_lend(&mut f.host);
        f.view.capture_unit_selection(&f.host, &f.strings, &ids);
        assert!(f.view.unit_panel_button(button, 0, true));
        assert!(f.host.lend_prepared(Box::new(|_| Box::new(())), prep));
        assert!(f.host.is_lent());
        for _ in 0..4 {
            f.show(&[]);
            assert!(f.view.unit_panel().visible());
            assert!(f.view.unit_panel().selection_matches(&ids));
            assert_eq!(f.view.unit_panel().fills.len(), count);
            assert_eq!(f.at(Hit::Order(Command::Stop)), button);
        }
        assert!(f.host.take_job_result().is_some());
        assert!(f.view.unit_panel_button(button, 0, false));
        assert_eq!(
            f.view.take_unit_panel_action(),
            Some(Action::Issue(Command::Stop))
        );
    }
    f.show(&[]);
    assert!(!f.view.unit_panel().visible());
    assert!(
        f.view
            .unit_panel()
            .layers()
            .iter()
            .all(|(_, layer)| layer.is_empty())
    );
}

#[test]
fn first_draw_can_be_lent_and_a_new_selection_replaces_the_kept_picture() {
    let mut f = fixture();
    let prep = f.view.prepare_lend(&mut f.host);
    f.view
        .capture_unit_selection(&f.host, &f.strings, &[f.soldier]);
    assert!(f.host.lend_prepared(Box::new(|_| Box::new(())), prep));
    f.show(&[]);
    assert!(f.view.unit_panel().selection_matches(&[f.soldier]));
    assert!(f.view.unit_panel().visible());
    assert!(f.host.take_job_result().is_some());
    f.show(&[f.ferry]);
    let selection = &f.view.unit_panel().selection;
    assert_eq!(selection.groups[0].room, 5);
    assert!(selection.orders.keys.contains(&Command::Ferry));
    assert!(!selection.orders.keys.contains(&Command::Unload));
    assert!(!selection.orders.keys.contains(&Command::Advance));
    f.show(&[f.enemy]);
    assert!(!f.view.unit_panel().visible());
    f.show(&[f.tanks[0]]);
    f.view.reset_for_world_load(None);
    assert!(!f.view.unit_panel().visible());
    assert!(f.view.unit_panel().selection.ids.is_empty());
}

#[test]
fn roster_uses_selection_order_shared_commands_and_native_cameo_dimensions() {
    let mut f = fixture();
    let [a, b] = f.tanks;
    f.show(&[f.soldier, b, f.ferry, a]);
    let view = &mut f.view.unit_panel_mut().selection;
    assert_eq!(view.groups.len(), 3);
    assert_eq!(view.groups[1].ids, [b, a]);
    assert_eq!((view.groups[1].health, view.groups[1].strength), (600, 600));
    assert!(view.orders.keys.contains(&Command::Stop));
    for command in [Command::Deploy, Command::Ferry, Command::Advance] {
        assert!(!view.orders.keys.contains(&command));
    }
    view.groups[1].portrait.cameo = Some(SidebarCameoEntry {
        uv_origin: [0.25, 0.5],
        uv_size: [0.5, 0.25],
        pixel_size: [60., 48.],
        canvas_size: [60., 48.],
        crop_origin: [0., 0.],
    });
    f.paint();
    let picture = &f.view.unit_panel().cameos[0];
    assert_eq!(picture.uv_origin, [0.25, 0.5]);
    assert_eq!(picture.size, [60., 48.]);
    assert_eq!(f.click(Hit::Group(1)), Some(Action::Isolate(vec![b, a])));
    assert_eq!(
        f.click(Hit::Order(Command::Stop)),
        Some(Action::Issue(Command::Stop))
    );
}

#[test]
fn aircraft_share_attack_move_only_when_the_command_accepts_them() {
    let mut f = fixture();
    let mut runtime = f.host.take_runtime().unwrap();
    // The campaign arena rejects a local aircraft on shrouded ground.
    runtime
        .simulation
        .session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let [jet, patrol] = [("JET", 22), ("PATROL", 24)].map(|(ty, x)| {
        runtime
            .simulation
            .spawn_object(ty, "Americans", x, 16, 0, &runtime.resources.rules)
            .unwrap()
    });
    f.host.install(Some(runtime));
    for (plane, available) in [(jet, false), (patrol, true)] {
        f.show(&[plane, f.tanks[0]]);
        assert_eq!(f.view.unit_panel().selection.groups.len(), 2);
        assert_eq!(
            f.view
                .unit_panel()
                .selection
                .orders
                .keys
                .contains(&Command::Advance),
            available
        );
    }
}

#[test]
fn a_garrison_lists_the_same_soldiers_that_occupy_its_fire_ports() {
    let mut f = fixture();
    let mut runtime = f.host.take_runtime().unwrap();
    let sim = &mut runtime.simulation;
    let fort = sim
        .spawn_object("FORT", "Americans", 12, 22, 0, &runtime.resources.rules)
        .unwrap();
    sim.entity_mut_for_test(fort)
        .unwrap()
        .passenger_role_mut_for_test()
        .set_occupants_for_test(vec![f.soldier], 0);
    f.host.install(Some(runtime));
    f.show(&[fort]);
    let group = &f.view.unit_panel().selection.groups[0];
    assert_eq!((group.cargo, group.room), (1, 5));
    assert_eq!(group.passengers.len(), 1);
    assert_eq!(group.passengers[0].1.name, "Outpost guard");
    assert_eq!(group.passengers[0].2, 1);
}

#[test]
fn matching_transports_sum_capacity_and_group_their_passengers_once() {
    let mut f = fixture();
    let mut runtime = f.host.take_runtime().unwrap();
    let sim = &mut runtime.simulation;
    let rules = &runtime.resources.rules;
    let other = sim
        .spawn_object("LANDING", "Americans", 10, 22, 0, rules)
        .unwrap();
    let second = sim
        .spawn_object("GUARD", "Americans", 12, 22, 0, rules)
        .unwrap();
    for (vehicle, soldier) in [(f.ferry, f.soldier), (other, second)] {
        sim.entity_mut_for_test(vehicle)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap()
            .set_passengers_for_test(vec![soldier]);
    }
    f.host.install(Some(runtime));
    f.show(&[f.ferry, other]);
    let selection = &f.view.unit_panel().selection;
    assert_eq!(selection.groups.len(), 1);
    let group = &selection.groups[0];
    assert_eq!((group.cargo, group.room), (2, 10));
    assert_eq!(group.passengers.len(), 1);
    assert_eq!(group.passengers[0].2, 2);
    assert!(selection.orders.keys.contains(&Command::Unload));
}

#[test]
fn a_manifest_can_reach_the_last_type_and_resets_after_unloading() {
    let mut f = fixture();
    f.show(&[f.ferry]);
    let panel = f.view.unit_panel_mut();
    panel.placement.toggle(panel.layout.unwrap());
    let group = &mut panel.selection.groups[0];
    // Six types fit in the default floating panel. Eight require a second page.
    group.cargo = 8;
    group.room = 12;
    let mut names = crate::sim::intern::StringInterner::new();
    for i in 0..8 {
        let name = format!("Unit {i}");
        let cameo = Some(SidebarCameoEntry {
            uv_origin: [i as f32 / 8., 0.],
            uv_size: [0.125, 0.125],
            pixel_size: [60., 48.],
            canvas_size: [60., 48.],
            crop_origin: [0., 0.],
        });
        group
            .passengers
            .push((names.intern(&name), selection::Portrait { name, cameo }, 1));
    }
    f.paint();
    let last = |panel: &UnitPanel| panel.cameos.iter().any(|c| c.uv_origin == [7. / 8., 0.]);
    assert!(!last(f.view.unit_panel()));
    assert_eq!(f.click(Hit::Page(1)), None);
    f.paint();
    assert!(last(f.view.unit_panel()));
    assert_eq!(f.view.unit_panel().selection.ids, [f.ferry]);
    let group = &mut f.view.unit_panel_mut().selection.groups[0];
    group.cargo = 0;
    group.passengers.clear();
    f.paint();
    assert_eq!(f.view.unit_panel().page, 0);
    assert!(!last(f.view.unit_panel()));
    assert!(
        !f.view
            .unit_panel()
            .slots
            .iter()
            .any(|(_, hit)| matches!(hit, Hit::Page(_)))
    );
}

#[test]
fn health_colours_follow_the_matches_thresholds_at_and_between_boundaries() {
    use super::super::health_templates::HealthBand::{Green, Red, Yellow};
    use selection::health_band;
    assert_eq!(health_band(143, 300, 0.25, 0.5), Yellow);
    assert_eq!(health_band(143, 300, 0.6, 0.8), Red);
    assert_eq!(health_band(180, 300, 0.6, 0.8), Red);
    assert_eq!(health_band(181, 300, 0.6, 0.8), Yellow);
    assert_eq!(health_band(240, 300, 0.6, 0.8), Yellow);
    assert_eq!(health_band(241, 300, 0.6, 0.8), Green);
    assert_eq!(health_band(3_000_000_000, 4_000_000_000, 0.6, 0.8), Yellow);
}

#[test]
fn an_outside_release_or_unit_change_never_retargets_an_order() {
    let mut f = fixture();
    f.show(&[f.tanks[0]]);
    let p = f.at(Hit::Order(Command::Stop));
    assert!(f.view.unit_panel_button(p, 0, true));
    assert!(f.view.unit_panel_button((120., 180.), 0, false));
    assert_eq!(f.view.take_unit_panel_action(), None);
    assert!(f.view.unit_panel_button(p, 0, true));
    f.show(&[f.tanks[1]]);
    assert!(f.view.unit_panel_button(p, 0, false));
    assert!(!f.view.unit_panel().button_captured(false));
    assert_eq!(f.view.take_unit_panel_action(), None);
}

#[test]
fn six_orders_share_three_full_columns_below_the_title_buttons() {
    use Command::{Advance, ForceFire, Guard, Scatter, Stop, Zone};
    let mut f = fixture();
    f.show(&[f.tanks[0]]);
    let commands = [Stop, Guard, Scatter, Advance, Zone, ForceFire];
    f.view.unit_panel_mut().selection.orders.keys = commands.to_vec();
    for (w, h, scale) in [
        (640, 480, 100),
        (1024, 768, 100),
        (1280, 800, 150),
        (1920, 1080, 200),
    ] {
        let frame = SidebarFrame::new(w, h, scale);
        f.view.unit_panel_mut().placement.commands_end = Some(340. * frame.scale());
        f.view.draw_unit_panel(frame, &f.input, &f.font, None);
        let panel = f.view.unit_panel();
        let l = panel.layout.unwrap();
        let keys = commands.map(|command| {
            panel
                .slots
                .iter()
                .find(|(_, hit)| *hit == Hit::Order(command))
                .unwrap()
                .0
        });
        for (top, bottom) in keys[..3].iter().zip(&keys[3..]) {
            assert_eq!((top.x, top.w), (bottom.x, bottom.w));
            assert!(top.y + top.h <= bottom.y);
        }
        assert_eq!(keys[3].x, l.keys_left());
        assert!((keys[5].x + keys[5].w - (l.width() - l.inset())).abs() < 0.51);
        for command in commands {
            assert_eq!(f.click(Hit::Order(command)), Some(Action::Issue(command)));
        }
    }
}

#[test]
fn a_narrow_dock_shortens_attack_move_without_changing_the_order() {
    use Command::{Advance, ForceFire, Guard, Scatter, Stop, Zone};
    let mut f = fixture();
    f.show(&[f.tanks[0]]);
    let panel = f.view.unit_panel_mut();
    panel.placement.commands_end = Some(340.);
    panel.selection.orders.keys = vec![Stop, Guard, Scatter, Advance, Zone, ForceFire];
    f.paint();

    let hit = Hit::Order(Advance);
    for (width, label) in [(384., "Attack move"), (334., "Atk move")] {
        let l = f.view.unit_panel().layout.unwrap();
        if l.width() > width {
            let grip = (l.area.x + 2., l.area.y + 36.);
            let end = (grip.0 + l.width() - width, grip.1);
            assert!(f.view.unit_panel_button(grip, 0, true));
            assert!(f.view.unit_panel_button(end, 0, false));
            f.paint();
        }
        let panel = f.view.unit_panel();
        let l = panel.layout.unwrap();
        assert!(l.docked && l.width() == width);
        let key = panel.slots.iter().find(|(_, h)| *h == hit).unwrap().0;
        let letters = panel.labels.iter().filter(|glyph| {
            let [x, y] = l.local(glyph.position.into());
            key.contains(x, y)
        });
        // The fixture font emits a single sprite per non-space character.
        assert_eq!(letters.count(), label.replace(' ', "").len());
        assert_eq!(f.click(hit), Some(Action::Issue(Advance)));
    }
}

#[test]
fn no_icon_or_order_can_cover_the_native_strip_or_a_neighbouring_key() {
    let mut f = fixture();
    let [a, b] = f.tanks;
    for ids in [
        vec![a],
        vec![f.ferry],
        vec![f.soldier],
        vec![a, b, f.ferry, f.soldier],
    ] {
        f.show(&ids);
        for (w, h, scale) in [
            (640, 480, 100),
            (800, 600, 150),
            (1024, 768, 100),
            (1280, 800, 200),
            (1920, 1080, 150),
        ] {
            let frame = SidebarFrame::new(w, h, scale);
            f.view.unit_panel_mut().placement.commands_end = Some(340. * frame.scale());
            f.view.draw_unit_panel(frame, &f.input, &f.font, None);
            let panel = f.view.unit_panel();
            let l = panel.layout.unwrap();
            if l.docked {
                let cap = l.cap().unwrap();
                assert!(cap.x >= frame.strip().0 as f32 + 340. * frame.scale());
            }
            for (i, (r, _)) in panel.slots.iter().enumerate() {
                assert!(
                    r.w > 0.
                        && r.h > 0.
                        && r.x >= 0.
                        && r.y >= 0.
                        && r.x + r.w <= l.width() + 0.01
                        && r.y + r.h <= l.height() + 0.01
                );
                for (next, _) in &panel.slots[i + 1..] {
                    assert!(
                        r.x + r.w <= next.x
                            || next.x + next.w <= r.x
                            || r.y + r.h <= next.y
                            || next.y + next.h <= r.y
                    );
                }
            }
        }
    }
}

#[test]
fn vehicles_keep_veterancy_without_a_written_rank() {
    let mut f = fixture();
    let ids = f.tanks;
    f.show(&ids);
    let group = &mut f.view.unit_panel_mut().selection.groups[0];
    for ranks in [0, 1, 2, 4, 7] {
        group.ranks = ranks;
        assert_eq!(group.rank_name(), "");
    }
    f.show(&[f.soldier]);
    let infantry = &mut f.view.unit_panel_mut().selection.groups[0];
    infantry.ranks = 2;
    assert!(!infantry.rank_name().is_empty());
}

#[test]
fn fuel_controls_isolate_only_low_vehicles_and_keep_the_regular_orders() {
    use crate::sim::world::{FuelFlow, FuelGauge};
    let mut f = fixture();
    let [a, b] = f.tanks;
    for ids in [vec![a, b], vec![a, b, f.soldier]] {
        f.show(&ids);
        let group = &mut f.view.unit_panel_mut().selection.groups[0];
        group.gauge = Some(FuelGauge {
            level: 110,
            remaining: 22,
            cargo: false,
            signal: FuelFlow::Idle,
        });
        group.low_fuel.push(b);
        f.paint();
        assert_eq!(f.click(Hit::LowFuel), Some(Action::Isolate(vec![b])));
        assert_eq!(
            f.click(Hit::Order(Command::Stop)),
            Some(Action::Issue(Command::Stop))
        );
    }
}

#[test]
fn fuel_truck_mode_keys_work_while_the_pump_is_busy() {
    use crate::app::input::hotkeys::HotkeyCommand;
    use crate::sim::world::{FuelFlow, FuelGauge};
    use Command::{AutoSupply, HoldSupply, Scatter};
    let mut f = fixture();
    let ids = f.tanks;
    f.show(&ids);
    let commands = [AutoSupply, HoldSupply, Scatter];
    f.view.unit_panel_mut().selection.orders.keys = commands.to_vec();
    for held in 0..=2 {
        let group = &mut f.view.unit_panel_mut().selection.groups[0];
        group.trucks_held = held;
        group.gauge = Some(FuelGauge {
            level: 500,
            remaining: 30,
            cargo: true,
            signal: FuelFlow::Supplying,
        });
        f.paint();
        for cmd in commands {
            assert_eq!(f.click(Hit::Order(cmd)), Some(Action::Issue(cmd)));
        }
    }
    assert_eq!(AutoSupply.hotkey(), Some(HotkeyCommand::GuardObject));
    assert_eq!(HoldSupply.hotkey(), Some(HotkeyCommand::StopObject));
}

#[test]
fn fuel_buildings_have_no_mobile_orders_or_empty_tank_action() {
    use super::selection::FuelBuilding;
    use crate::sim::world::{FuelFlow, FuelGauge};
    let mut f = fixture();
    f.show(&[f.tanks[0]]);
    for kind in [FuelBuilding::Refinery, FuelBuilding::Reserve] {
        for signal in [
            FuelFlow::Idle,
            FuelFlow::Offline,
            FuelFlow::Filling,
            FuelFlow::OneWell,
            FuelFlow::TwoWells,
            FuelFlow::Linked,
            FuelFlow::Supplying,
        ] {
            let g = &mut f.view.unit_panel_mut().selection.groups[0];
            g.fuel_building = Some(kind);
            g.max_loads = 6;
            g.gauge = Some(FuelGauge {
                level: 0,
                remaining: 0,
                cargo: true,
                signal,
            });
            f.paint();
            assert!(
                !f.view
                    .unit_panel()
                    .slots
                    .iter()
                    .any(|(_, hit)| matches!(hit, Hit::LowFuel | Hit::Order(_)))
            );
        }
    }
}

#[test]
fn loadout_keys_and_return_work_in_both_jet_panel_sizes() {
    use crate::sim::world::{FlightLoad, FlightPanel, FuelFlow, FuelGauge};
    use Command::{ForceFire, Load, Return, Stop};
    let mut f = fixture();
    let ids = f.tanks;
    f.show(&ids);
    let commands = [
        Load(FlightLoad::Air),
        Load(FlightLoad::Ground),
        Load(FlightLoad::Bomb),
        Stop,
        ForceFire,
        Return,
    ];
    f.view.unit_panel_mut().selection.orders.keys = commands.to_vec();
    let g = &mut f.view.unit_panel_mut().selection.groups[0];
    g.flight = Some(FlightPanel {
        loaded: FlightLoad::Ground,
        next: FlightLoad::Bomb,
    });
    g.gauge = Some(FuelGauge {
        level: 410,
        remaining: 222,
        cargo: false,
        signal: FuelFlow::Idle,
    });
    g.ammo = 1;
    g.magazine = 2;
    for expanded in [false, true] {
        if expanded {
            let panel = f.view.unit_panel_mut();
            panel.placement.toggle(panel.layout.unwrap());
        }
        f.paint();
        assert_eq!(f.view.unit_panel().layout.unwrap().expanded, expanded);
        for cmd in commands {
            assert_eq!(f.click(Hit::Order(cmd)), Some(Action::Issue(cmd)));
        }
    }
}
