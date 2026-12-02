//! Trigger actions that read a waypoint token: the camera actions 48 and 112,
//! and 137 and 138, which set and clear a house's alternate base center.

use super::*;

fn run_waypoint_action(
    kind: i32,
    token: Option<&str>,
    trigger_country: &str,
    sim: &mut Simulation,
    waypoints: &HashMap<u32, Waypoint>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Vec<TriggerEffect> {
    // The comma after the token keeps a whitespace-only token from being
    // trimmed with the line; strtok skips the empty field it leaves.
    let token = token.map_or(String::new(), |token| format!(",{token},"));
    let map = trigger_fixture_map(&format!(
        "[Triggers]\nWAYPOINT_ACTION={trigger_country},<none>,Waypoint action,0,1,1,1,0\n\
         [Events]\nWAYPOINT_ACTION=1,47,0,0\n\
         [Actions]\nWAYPOINT_ACTION=1,{kind},0,0,0,0,0,0{token}\n\
         [Tags]\nWAYPOINT_ACTION_TAG=0,Waypoint action,WAYPOINT_ACTION\n"
    ));
    install_map_triggers(sim, &map);
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        rules.unwrap_or(crate::rules::ruleset::RuleSet::empty_for_test()),
    );
    advance_trigger_frame(sim, 0, rules, waypoints)
}

fn waypoint_action_rules() -> crate::rules::ruleset::RuleSet {
    crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nName=United States\n\
         [Russians]\nName=Russian Federation\n",
    ))
    .expect("waypoint-action country registry parses")
}

fn register_waypoint_action_house(
    sim: &mut Simulation,
    name: &str,
    country: Option<&str>,
    alternate_base_center: (u16, u16),
) -> crate::sim::intern::InternedId {
    let owner = sim.interner.intern(name);
    let country = country.map(|country| sim.interner.intern(country));
    let mut house = crate::sim::house_state::HouseState::new(owner, 0, country, false, 0, 10);
    house.set_base_center_for_test(Some((40, 50)));
    house.set_alternate_base_center_for_test(alternate_base_center);
    sim.houses.register(house);
    owner
}

#[test]
fn camera_actions_use_alpha_tokens_and_ctor_zero_not_decimal_indices() {
    for (kind, token, waypoint, immediate) in [(48, "NZ", 389, false), (112, "AA", 26, true)] {
        let mut sim = Simulation::new();
        let waypoints = waypoint_map(waypoint, (9, 10));
        assert_eq!(
            run_waypoint_action(kind, Some(token), "Neutral", &mut sim, &waypoints, None),
            vec![TriggerEffect::CameraAtCoord {
                coord: [2432, 2688, 0],
                velocity: if immediate { None } else { Some(0) }
            }]
        );
    }

    for token in [None, Some("")] {
        let mut sim = Simulation::new();
        assert_eq!(
            run_waypoint_action(112, token, "Neutral", &mut sim, &HashMap::new(), None),
            vec![TriggerEffect::CameraAtCoord {
                coord: [128, 128, 0],
                velocity: None
            }]
        );
    }
    for token in [Some("15"), Some("   ")] {
        let mut sim = Simulation::new();
        assert!(
            run_waypoint_action(112, token, "Neutral", &mut sim, &HashMap::new(), None).is_empty()
        );
    }
}

#[test]
fn action_137_replays_all_three_retail_waypoint_fixtures() {
    for (token, index, cell) in [
        ("P", 15, (93, 106)),
        ("NZ", 389, (122, 135)),
        ("AA", 26, (105, 194)),
    ] {
        let mut sim = Simulation::new();
        let rules = waypoint_action_rules();
        let house = register_waypoint_action_house(&mut sim, "HouseA", Some("Americans"), (0, 0));
        let waypoints = waypoint_map(index, cell);

        assert!(
            run_waypoint_action(
                137,
                Some(token),
                "americans",
                &mut sim,
                &waypoints,
                Some(&rules),
            )
            .is_empty()
        );
        assert_eq!(sim.houses[&house].alternate_base_center(), cell);
        assert_eq!(sim.houses[&house].base_center(), Some((40, 50)));
    }
}

#[test]
fn action_137_uses_first_registration_order_country_match_only() {
    let mut sim = Simulation::new();
    let rules = waypoint_action_rules();
    let first = register_waypoint_action_house(&mut sim, "First", Some("Americans"), (1, 2));
    let second = register_waypoint_action_house(&mut sim, "Second", Some("AMERICANS"), (3, 4));
    let waypoints = waypoint_map(15, (93, 106));

    run_waypoint_action(
        137,
        Some("P"),
        "americans",
        &mut sim,
        &waypoints,
        Some(&rules),
    );

    assert_eq!(sim.houses[&first].alternate_base_center(), (93, 106));
    assert_eq!(sim.houses[&second].alternate_base_center(), (3, 4));
    assert_eq!(sim.houses[&first].base_center(), Some((40, 50)));
    assert_eq!(sim.houses[&second].base_center(), Some((40, 50)));
}

#[test]
fn action_137_canonicalizes_house_type_alias_and_none_owner() {
    let rules = waypoint_action_rules();
    let waypoints = waypoint_map(15, (93, 106));

    let mut alias_sim = Simulation::new();
    let alias_house =
        register_waypoint_action_house(&mut alias_sim, "AliasHouse", Some("Americans"), (0, 0));
    run_waypoint_action(
        137,
        Some("P"),
        "united states",
        &mut alias_sim,
        &waypoints,
        Some(&rules),
    );
    assert_eq!(
        alias_sim.houses[&alias_house].alternate_base_center(),
        (93, 106)
    );

    let mut none_sim = Simulation::new();
    let russian =
        register_waypoint_action_house(&mut none_sim, "RussianHouse", Some("Russians"), (7, 8));
    let first_type =
        register_waypoint_action_house(&mut none_sim, "AmericanHouse", Some("Americans"), (0, 0));
    run_waypoint_action(
        137,
        Some("P"),
        "<none>",
        &mut none_sim,
        &waypoints,
        Some(&rules),
    );
    assert_eq!(none_sim.houses[&russian].alternate_base_center(), (7, 8));
    assert_eq!(
        none_sim.houses[&first_type].alternate_base_center(),
        (93, 106)
    );
}

#[test]
fn action_137_writes_signed_waypoint_halves_as_raw_nonzero_cell() {
    let rules = waypoint_action_rules();
    let mut sim = Simulation::new();
    let house =
        register_waypoint_action_house(&mut sim, "SignedWaypointHouse", Some("Americans"), (9, 9));
    let waypoints = crate::map::waypoints::parse_waypoints(
        &crate::rules::ini_parser::IniFile::from_str("[Waypoints]\n15=-1001\n"),
    );

    run_waypoint_action(
        137,
        Some("P"),
        "Americans",
        &mut sim,
        &waypoints,
        Some(&rules),
    );

    assert_eq!(
        sim.houses[&house].alternate_base_center(),
        (u16::MAX, u16::MAX),
        "signed -1 quotient/remainder halves are nonzero and must be written"
    );
    assert_eq!(sim.houses[&house].base_center(), Some((40, 50)));
}

#[test]
fn action_137_invalid_resolution_and_waypoints_do_not_mutate_either_base_cell() {
    fn assert_no_write(
        trigger_country: &str,
        house_country: Option<&str>,
        token: Option<&str>,
        waypoints: HashMap<u32, Waypoint>,
        register: bool,
        with_rules: bool,
    ) {
        let mut sim = Simulation::new();
        let rules = waypoint_action_rules();
        let house = register
            .then(|| register_waypoint_action_house(&mut sim, "Americans", house_country, (7, 8)));
        run_waypoint_action(
            137,
            token,
            trigger_country,
            &mut sim,
            &waypoints,
            with_rules.then_some(&rules),
        );
        if let Some(house) = house {
            assert_eq!(sim.houses[&house].alternate_base_center(), (7, 8));
            assert_eq!(sim.houses[&house].base_center(), Some((40, 50)));
        }
    }

    let (usa, p) = (Some("Americans"), Some("P"));
    let valid = || waypoint_map(15, (93, 106));
    // (trigger country, House country, token, waypoints, registered, with rules)
    for (trigger, house, token, waypoints, registered, ruled) in [
        // `Neutral` names no country here, so the owner resolves to no House.
        ("Neutral", usa, p, valid(), true, true),
        ("Americans", usa, p, valid(), true, false),
        ("Americans", None, p, valid(), true, true),
        ("Americans", usa, p, valid(), false, true),
        ("Americans", usa, Some("15"), valid(), true, true),
        ("Americans", usa, p, HashMap::new(), true, true),
        ("Americans", usa, p, waypoint_map(15, (0, 0)), true, true),
        // Matching the House name is insufficient: only HouseState.country owns
        // the native Spring/Find_By_Country_Index resolution.
        ("Americans", Some("Russians"), p, valid(), true, true),
    ] {
        assert_no_write(trigger, house, token, waypoints, registered, ruled);
    }
}

#[test]
fn action_138_clears_only_first_country_match_without_token_or_rng_use() {
    let mut sim = Simulation::new();
    let rules = waypoint_action_rules();
    let first = register_waypoint_action_house(&mut sim, "First", Some("Americans"), (93, 106));
    let second = register_waypoint_action_house(&mut sim, "Second", Some("Americans"), (122, 135));
    let rng_before = sim.scenario_rng.state();

    run_waypoint_action(
        138,
        Some("present but ignored"),
        "AMERICANS",
        &mut sim,
        &HashMap::new(),
        Some(&rules),
    );

    assert_eq!(sim.houses[&first].alternate_base_center(), (0, 0));
    assert_eq!(sim.houses[&second].alternate_base_center(), (122, 135));
    assert_eq!(sim.houses[&first].base_center(), Some((40, 50)));
    assert_eq!(sim.houses[&second].base_center(), Some((40, 50)));
    assert_eq!(sim.scenario_rng.state(), rng_before);

    let mut no_match = Simulation::new();
    let house =
        register_waypoint_action_house(&mut no_match, "OnlyHouse", Some("Russians"), (105, 194));
    run_waypoint_action(
        138,
        None,
        "Americans",
        &mut no_match,
        &HashMap::new(),
        Some(&rules),
    );
    assert_eq!(no_match.houses[&house].alternate_base_center(), (105, 194));
}
