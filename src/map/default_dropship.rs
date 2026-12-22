//! VERA: the engine's own loadout dropship, for a map that turns the dropship
//! loadout on (`StartingDropships=`) and brings no dropship of its own.
//!
//! The map is read as if its author had written them ([`add`]): the aircraft
//! [`AIRCRAFT`] in the Nighthawk Transport's look, its task force, and for
//! each start a team and a script that lands there and unloads. So the type,
//! its art and the teams load, save and compare between peers like a map's.
//! `Simulation::deliver_dropship_loadouts` fires the teams; they stay unused
//! on a map with its own dropship team or another `DropshipDelivery=`.

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::{HOUSE_TYPE_PLAYER_AT_SELECTORS, house_type_player_at_text};

/// The aircraft. A map may give it keys of its own in this section.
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
    slot.map_or_else(|| "VERADROPT-H".to_owned(), |slot| format!("VERADROPT{slot}"))
}

pub fn is_team_type(id: &str) -> bool {
    id.starts_with("VERADROPT")
}

/// Whether the map turns the loadout on, by the original key or Phobos's.
fn turns_loadout_on(ini: &IniFile) -> bool {
    ini.section("Basic").is_some_and(|basic| {
        basic.read_int("StartingDropships", 0) > 0
            || basic.read_int("DropshipLoadout.StartingDropships", 0) > 0
    })
}

/// Add the dropship and its teams to a map that turns the loadout on. A key
/// the map writes itself stays, so adding them twice changes nothing.
pub fn add(ini: &mut IniFile) {
    if !turns_loadout_on(ini) {
        return;
    }
    let mut patch = IniFile::empty();
    let mut put = |section: &str, entries: &[(&str, &str)]| {
        let mut added = IniSection::new(section.to_owned());
        for (key, value) in entries {
            if ini.section(section).is_none_or(|own| !own.is_present(key)) {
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

    // (slot, waypoint to land at, the team's House).
    let defined = |index: u32| {
        ini.section("Waypoints")
            .is_some_and(|waypoints| waypoints.is_present(&index.to_string()))
    };
    let mut landings: Vec<(Option<u32>, u32, String)> = (0..STARTS)
        .filter(|&slot| defined(slot))
        .filter_map(|slot| {
            let selector = HOUSE_TYPE_PLAYER_AT_SELECTORS.start + slot as i32;
            Some((Some(slot), slot, house_type_player_at_text(selector)?))
        })
        .collect();
    let player = ini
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
    let scripts: Vec<_> = teams.iter().map(|(_, s)| (s.as_str(), s.as_str())).collect();
    let teams: Vec<_> = teams.iter().map(|(t, _)| (t.as_str(), t.as_str())).collect();
    put("ScriptTypes", &scripts);
    put("TeamTypes", &teams);
    ini.merge_source_sections(&patch, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_loadout_map_gets_the_dropship_and_its_own_keys_stay() {
        let mut plain = IniFile::from_str("[Basic]\nName=Plain\n[Waypoints]\n0=1000\n");
        let before = plain.content_hash();
        add(&mut plain);
        assert_eq!(plain.content_hash(), before);

        let mut map = IniFile::from_str(
            "[Basic]\nStartingDropships=1\n[Waypoints]\n0=1000\n1=2000\n8=3000\n\
             [AircraftTypes]\n0=MINE\n[VERADROP]\nImage=BEAG\n",
        );
        add(&mut map);
        let read = |section: &str, key: &str| {
            map.section(section)
                .map(|section| section.read_string(key, "", 64).to_string())
                .unwrap_or_default()
        };
        assert_eq!(read("AircraftTypes", "0"), "MINE");
        assert_eq!(read("AircraftTypes", AIRCRAFT), AIRCRAFT);
        assert_eq!(read(AIRCRAFT, "Image"), "BEAG", "the map's own look");
        assert_eq!(read(AIRCRAFT, "IsDropship"), "yes");
        assert_eq!(read("VERADROPT1", "House"), "<Player @ B>");
        assert_eq!(read("VERADROPS1", "0"), "3,1");
        assert!(map.section("VERADROPT2").is_none(), "no such start");
        assert!(is_team_type(&team_type(Some(1))) && is_team_type(&team_type(None)));
        // A mod's additions read the map again.
        let once = map.content_hash();
        add(&mut map);
        assert_eq!(map.content_hash(), once);
    }

    /// A network start compares the map as admitted with the map as loaded.
    #[test]
    fn a_loaded_map_keeps_its_network_digest() {
        let raw = IniFile::from_str(
            "[Map]\nTheater=TEMPERATE\nSize=0,0,40,40\nLocalSize=2,4,36,32\n\
             [Basic]\nStartingDropships=1\n[Waypoints]\n0=1000\n",
        );
        let digest =
            |ini: &IniFile| crate::map::source::effective_network_map_digest(ini, false, false);
        let mut loaded = raw.clone();
        add(&mut loaded);
        assert_ne!(raw.multiplayer_digest(), loaded.multiplayer_digest());
        assert_eq!(digest(&raw), digest(&loaded));
    }

    #[test]
    fn a_campaign_player_lands_at_the_home_waypoint() {
        let mut map = IniFile::from_str(
            "[Basic]\nStartingDropships=1\nPlayer=Americans\n[Waypoints]\n98=1000\n",
        );
        add(&mut map);
        let team = map.section(&team_type(None)).expect("the player's team");
        assert_eq!(team.read_string("House", "", 32), "Americans");
    }
}
