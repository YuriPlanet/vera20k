//! VERA: the engine's own loadout dropship, for a match with a dropship
//! loadout on a map that brings no dropship of its own.
//!
//! The match's rules and teams load as if the map's author had written them
//! ([`added_to`]): the aircraft [`AIRCRAFT`] in the Nighthawk Transport's
//! look, its task force, and for each start a team and a script that lands
//! there and unloads. So they save and compare between peers like a map's.
//! `Simulation::deliver_dropship_loadouts` fires the teams; they stay unused
//! on a map with its own dropship team or another `DropshipDelivery=`.

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::{HOUSE_TYPE_PLAYER_AT_SELECTORS, house_type_player_at_text};

/// The aircraft. A mod or a map may give it keys of its own in this section.
pub const AIRCRAFT: &str = "VERADROP";
const TASK_FORCE: &str = "VERADROPF";
/// The campaign player's home waypoint.
pub const HOME_WAYPOINT: u32 = 98;
/// The starts a match can seat (`skirmish_launch::NETWORK_PLAYER_SLOT_COUNT`).
const STARTS: u32 = 30;

const AIRCRAFT_KEYS: [(&str, &str); 14] = [
    ("Name", "Dropship"),
    ("Image", "SHAD"),
    ("Strength", "600"),
    ("Armor", "heavy"),
    ("Speed", "14"),
    ("Passengers", "5"),
    ("SizeLimit", "20"),
    ("IsDropship", "yes"),
    ("Landable", "yes"),
    ("MovementZone", "Fly"),
    ("Locomotor", "{4A582746-9839-11D1-B709-00A024DDAFD1}"),
    ("PipScale", "Passengers"),
    ("TechLevel", "-1"),
    ("Cost", "0"),
];

/// The team that lands at start `slot`, or at [`HOME_WAYPOINT`] for the
/// campaign player (`None`).
pub fn team_type(slot: Option<u32>) -> String {
    slot.map_or_else(
        || "VERADROPT-H".to_owned(),
        |slot| format!("VERADROPT{slot}"),
    )
}

pub fn is_team_type(id: &str) -> bool {
    id.starts_with("VERADROPT")
}

/// `map` with the dropship and its teams, when the map or the Rules `below` it
/// (the root, the mode's or campaign's INI) give anyone a dropship. A key one
/// of them writes itself stays. Every loader that builds a match's Rules and
/// teams asks this first.
pub fn added_to<'a>(
    map: &'a IniFile,
    below: impl IntoIterator<Item = &'a IniFile>,
) -> Option<IniFile> {
    // The original key, VERA's (Game Options' box writes the default one) and
    // Phobos's, in whichever section reads it: on a map that turns a mod's
    // loadout off, the dropship is only unused.
    const COUNTS: [&str; 4] = [
        "StartingDropships",
        "DropshipCount",
        "DropshipDefaultCount",
        "DropshipLoadout.StartingDropships",
    ];
    let layers: Vec<&IniFile> = below.into_iter().chain([map]).collect();
    let turned_on = layers.iter().any(|layer| {
        layer
            .section_names()
            .into_iter()
            .filter_map(|name| layer.section(name))
            .any(|section| COUNTS.iter().any(|key| section.read_int(key, 0) > 0))
    });
    if !turned_on {
        return None;
    }
    let mut patch = IniFile::empty();
    let mut put = |section: &str, entries: &[(&str, &str)]| {
        let mut added = IniSection::new(section.to_owned());
        for (key, value) in entries {
            let written = |layer: &IniFile| {
                layer
                    .section(section)
                    .is_some_and(|own| own.is_present(key))
            };
            if !layers.iter().copied().any(written) {
                added.set(key, value);
            }
        }
        patch.replace_first_section(added);
    };
    put("AircraftTypes", &[(AIRCRAFT, AIRCRAFT)]);
    put(AIRCRAFT, &AIRCRAFT_KEYS);
    put("TaskForces", &[(TASK_FORCE, TASK_FORCE)]);
    let ship = format!("1,{AIRCRAFT}");
    put(TASK_FORCE, &[("Name", "Dropship"), ("0", &ship)]);

    // A random map's rules load before its starts are placed, so all of
    // [`STARTS`] count; planes bring the units of an offline seat past those.
    let waypoints = map.section("Waypoints");
    let defined = |index: u32| {
        waypoints.map_or(index < STARTS, |waypoints| {
            waypoints.is_present(&index.to_string())
        })
    };
    // (slot, waypoint to land at, the team's House).
    let mut landings: Vec<(Option<u32>, u32, String)> = (0..STARTS)
        .filter(|&slot| defined(slot))
        .filter_map(|slot| {
            let selector = HOUSE_TYPE_PLAYER_AT_SELECTORS.start + slot as i32;
            Some((Some(slot), slot, house_type_player_at_text(selector)?))
        })
        .collect();
    let player = map
        .section("Basic")
        .map(|basic| basic.read_string("Player", "", 32))
        .unwrap_or_default();
    if !player.is_empty() && defined(HOME_WAYPOINT) {
        landings.push((None, HOME_WAYPOINT, player.to_string()));
    }
    let mut teams = Vec::new();
    for (slot, waypoint, house) in landings {
        let team = team_type(slot);
        let script = team.replace("VERADROPT", "VERADROPS");
        // Move to the waypoint, then unload.
        put(
            &script,
            &[
                ("Name", "Dropship landing"),
                ("0", &format!("3,{waypoint}")),
                ("1", "8,0"),
            ],
        );
        put(
            &team,
            &[
                ("Name", "Dropship"),
                ("House", &house),
                ("TaskForce", TASK_FORCE),
                ("Script", &script),
                ("Max", "5"),
                ("Priority", "5"),
                ("TransportsReturnOnUnload", "yes"),
            ],
        );
        teams.push((team, script));
    }
    let scripts: Vec<_> = teams
        .iter()
        .map(|(_, s)| (s.as_str(), s.as_str()))
        .collect();
    let teams: Vec<_> = teams
        .iter()
        .map(|(t, _)| (t.as_str(), t.as_str()))
        .collect();
    put("ScriptTypes", &scripts);
    put("TeamTypes", &teams);
    let mut added = map.clone();
    added.merge_source_sections(&patch, true);
    Some(added)
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn read(ini: &IniFile, section: &str, key: &str) -> String {
        ini.section(section)
            .map(|section| section.read_string(key, "", 64).to_string())
            .unwrap_or_default()
    }

    #[test]
    fn only_a_loadout_map_gets_the_dropship_and_its_own_keys_stay() {
        let plain = IniFile::from_str("[Basic]\nName=Plain\n[Waypoints]\n0=1000\n");
        assert!(added_to(&plain, []).is_none());

        let map = IniFile::from_str(
            "[Basic]\nStartingDropships=1\n[Waypoints]\n0=1000\n1=2000\n8=3000\n\
             [AircraftTypes]\n0=MINE\n[VERADROP]\nImage=BEAG\n",
        );
        let map = added_to(&map, []).expect("the dropship");
        assert_eq!(read(&map, "AircraftTypes", "0"), "MINE");
        assert_eq!(read(&map, "AircraftTypes", AIRCRAFT), AIRCRAFT);
        assert_eq!(read(&map, AIRCRAFT, "Image"), "BEAG", "the map's own look");
        assert_eq!(read(&map, AIRCRAFT, "IsDropship"), "yes");
        assert_eq!(read(&map, "VERADROPT1", "House"), "<Player @ B>");
        assert_eq!(read(&map, "VERADROPS1", "0"), "3,1");
        assert!(map.section("VERADROPT2").is_none(), "no such start");
        assert!(is_team_type(&team_type(Some(1))) && is_team_type(&team_type(None)));
    }

    #[test]
    fn a_mods_or_modes_loadout_brings_it_to_every_map() {
        let map = IniFile::from_str("[Basic]\nName=Plain\n[Waypoints]\n0=1000\n");
        let rules = IniFile::from_str("[VERADROP]\nImage=MODSHIP\n");
        for mode in [
            "[General]\nDropshipCount=2\n",
            "[Americans]\nDropshipCount=1\n",
            "[Basic]\nDropshipLoadout.StartingDropships=1\n",
        ] {
            let mode = IniFile::from_str(mode);
            let added = added_to(&map, [&rules, &mode]).expect("the dropship");
            assert_eq!(read(&added, "VERADROPT0", "TaskForce"), TASK_FORCE);
            assert_eq!(read(&added, AIRCRAFT, "Image"), "", "the mod's look stays");
            assert_eq!(read(&added, AIRCRAFT, "Passengers"), "5");
        }
        assert!(added_to(&map, [&rules]).is_none());
        // A random map has no starts yet.
        let general = IniFile::from_str("[General]\nDropshipCount=2\n");
        let random = added_to(&IniFile::empty(), [&general]).expect("the dropship");
        for slot in 0..STARTS {
            assert!(random.section(&team_type(Some(slot))).is_some(), "{slot}");
        }
        assert!(random.section(&team_type(None)).is_none());
    }

    /// Game Options' Dropships box reaches the scenario root the loaders pass
    /// here, so it brings the dropship to a plain map and to a random one.
    #[test]
    fn the_dropships_box_brings_it_to_a_plain_map() {
        let directory = crate::map::source::test_support::TestDirectory::new("dropships-box");
        directory.write("rulesmd.ini", b"[General]\nBuildSpeed=.7\n");
        directory.write("artmd.ini", b"[TEST]\nImage=TEST\n");
        let assets =
            crate::assets::asset_manager::AssetManager::from_loose_root_for_test(directory.path());
        let mut owner = crate::rules::retail_sources::RetailRulesSources::select(&assets)
            .unwrap()
            .into_owner(Default::default(), Default::default())
            .unwrap();
        let plain = IniFile::from_str("[Basic]\nName=Plain\n[Waypoints]\n0=1000\n");
        for on in [false, true] {
            owner.set_dropship_loadout(on);
            let root = owner.scenario_root();
            for map in [&plain, &IniFile::empty()] {
                let added = added_to(map, [&*root]);
                assert_eq!(
                    added.is_some_and(|map| map.section(&team_type(Some(0))).is_some()),
                    on
                );
            }
        }
    }

    #[test]
    fn a_campaign_player_lands_at_the_home_waypoint() {
        let map = IniFile::from_str(
            "[Basic]\nStartingDropships=1\nPlayer=Americans\n[Waypoints]\n98=1000\n",
        );
        let map = added_to(&map, []).expect("the dropship");
        let team = map.section(&team_type(None)).expect("the player's team");
        assert_eq!(team.read_string("House", "", 32), "Americans");
    }
}
