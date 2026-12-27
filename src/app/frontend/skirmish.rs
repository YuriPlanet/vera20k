//! Launch house colours, deployable building detection, and overlay atlas construction.
//!
//! Split from `loading::init_helpers` for file-size limits.

use std::collections::BTreeMap;

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::map::houses::{HouseColorMap, HouseRoster};
#[cfg(test)]
use crate::map::map_file::MapFile;
use crate::map::overlay::{OverlayEntry, TerrainObject};
use crate::render::batch::BatchRenderer;
use crate::render::bridge_atlas::{self, BridgeAtlas};
use crate::render::gpu::GpuContext;
use crate::render::overlay_assets::render_overlay_names;
use crate::render::overlay_atlas::{self, OverlayAtlas, OverlayRadarColors};
use crate::rules::color_scheme::{ColorSchemeEntry, scheme_entry_by_name};
use crate::rules::house_colors::{DEFAULT_SCHEME_ENTRY, HouseColorIndex};
use crate::rules::ruleset::RuleSet;
use crate::rules::skirmish_colors::SkirmishColorMode;
use crate::sim::scenario_bootstrap::normalized_launch_slots;
use crate::skirmish_launch::SkirmishLaunchSession;

pub fn house_color_map_for_launch_session(
    session: &SkirmishLaunchSession,
    house_roster: &HouseRoster,
    schemes: &[ColorSchemeEntry],
    skirmish_colors: SkirmishColorMode,
) -> HouseColorMap {
    // Active-retail CreateHouses @ 0x6882D1..0x68837D constructs Neutral and
    // Special even without [Houses]. Each looks up literal "LightGrey" with
    // 53 rows (0x688309/0x68835C -> 0x68CAB0), then calls InitColor (0x50B840).
    // A failed lookup falls back to runtime scheme 5, logical entry 2.
    let neutral_color = HouseColorIndex(
        scheme_entry_by_name(schemes, "LightGrey")
            .and_then(|entry| u8::try_from(entry).ok())
            .filter(|&entry| entry != crate::rules::house_colors::NO_REMAP.0)
            .unwrap_or(DEFAULT_SCHEME_ENTRY as u8),
    );
    let mut colors = HouseColorMap::new();
    colors.insert("Neutral".to_string(), neutral_color);
    colors.insert("Special".to_string(), neutral_color);
    // CreateHouses builds only the participants and these two literal Houses,
    // which take the roster's spelling when it defines them
    // (`populate_special_houses`). No other roster House exists in a launched
    // game, so none other gets a color. The two keep CreateHouses' explicit
    // color rather than campaign Color=.
    for house in &house_roster.houses {
        if house.name.eq_ignore_ascii_case("Neutral") || house.name.eq_ignore_ascii_case("Special")
        {
            colors.insert(house.name.clone(), neutral_color);
        }
    }
    for slot in normalized_launch_slots(session) {
        // `slot.color_index` is the colour priority gamemd hands
        // `Game_GetLinkedColor` (0x69A310); resolve it to a `[Colors]` entry
        // index. The vanilla priorities divide the table's odd index by two,
        // and VERA's extra lobby colours name their entry.
        let entry = skirmish_colors.entry_for_priority(slot.color_index as i32) as u8;
        colors.insert(slot.owner_name, HouseColorIndex(entry));
    }
    colors
}

/// Resident overlay, bridge and radar presentation derived from already-bound
/// registries and explicit display descriptors. It owns no gameplay frames.
pub struct OverlayPresentationAssets {
    pub overlay_atlas: Option<OverlayAtlas>,
    pub bridge_atlas: Option<BridgeAtlas>,
    pub overlay_names: BTreeMap<crate::rules::overlay_types::OverlayId, String>,
    pub overlay_radar_colors: OverlayRadarColors,
}

/// Build resident images from the current world descriptors. Fresh loading
/// supplies its connected authored overlays; saved loading supplies restored
/// damage/connectivity bytes unchanged. Neither registry readers nor wall
/// topology writers run at this asset-only boundary.
pub fn build_overlay_presentation(
    bridge_tiles: bool,
    overlays: &[OverlayEntry],
    terrain_objects: &[TerrainObject],
    asset_manager: &AssetManager,
    gpu: &GpuContext,
    batch: &BatchRenderer,
    theater_ext: &str,
    theater_name: &str,
    rules: &RuleSet,
    house_color_map: &HouseColorMap,
    theater_iso_palette: Option<&Palette>,
    theater_unit_palette: Option<&Palette>,
    theater_tiberium_palette: Option<&Palette>,
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    match_types: Option<&std::collections::HashSet<String>>,
) -> OverlayPresentationAssets {
    let overlay_registry = rules.overlay_registry();
    let art_registry = rules.art();
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let rubble_arts: Vec<_> = rules.building_rubble_arts().cloned().collect();
    // The browser build's: every SHP rubble, as on the desktop, and the
    // picture rubble of the building types this match fields alone
    // (`sprite_atlas_demand::match_object_types`: the map's, and every type
    // a playing country owns or those deploy into). The overlay and bridge
    // atlases decode and keep each picture one, whole building shadows
    // among them, and every civilian and tech building of the rules and the
    // other sides' bases is most of them. Neither atlas grows, so another
    // type's rubble would draw nothing; no match makes one (a building is
    // on the map or a playing house builds it).
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let rubble_arts: Vec<_> = rules
        .building_rubble_arts_by_type()
        .filter(|(id, art)| crate::render::sprite_atlas_demand::keeps_rubble(id, art, match_types))
        .map(|(_, art)| art.clone())
        .collect();

    // Every registered type is named: a cell draws whichever identity it holds,
    // whether the map authored it or the simulation wrote it after load.
    let overlay_names: BTreeMap<crate::rules::overlay_types::OverlayId, String> =
        render_overlay_names(overlay_registry);
    let mut unmapped_ids: Vec<crate::rules::overlay_types::OverlayId> = overlays
        .iter()
        .map(|entry| entry.overlay_id)
        .filter(|overlay_id| !overlay_names.contains_key(overlay_id))
        .collect();
    if !unmapped_ids.is_empty() {
        let unmapped_entries = unmapped_ids.len();
        unmapped_ids.sort_unstable();
        unmapped_ids.dedup();
        log::warn!(
            "Unmapped overlay IDs (not in registry): {unmapped_ids:?} ({unmapped_entries} entries)"
        );
    }

    // Use theater-provided palettes if available, otherwise fall back to search.
    let first_palette = |names: &[&str]| {
        (names.iter()).find_map(|name| Palette::from_bytes(asset_manager.get_ref(name)?).ok())
    };
    let theater_palette = theater_iso_palette
        .cloned()
        .or_else(|| first_palette(&["isotem.pal", "isosno.pal", "isourb.pal", "temperat.pal"]));
    let unit_palette = theater_unit_palette
        .cloned()
        .or_else(|| first_palette(&["unittem.pal", "unitsno.pal", "uniturb.pal", "unit.pal"]));
    // Tiberium palette: the original engine uses a dedicated palette (e.g., temperat.pal) for
    // ore/gem overlays, distinct from both the iso palette and the unit palette.
    let tiberium_palette = theater_tiberium_palette
        .cloned()
        .or_else(|| first_palette(&["temperat.pal", "snow.pal", "urban.pal"]));

    let overlay_radar_colors = overlay_atlas::compute_overlay_radar_colors(
        asset_manager,
        overlay_registry,
        overlay_atlas::OverlayRadarColorSource::Cell,
        &overlay_names,
        theater_ext,
        theater_name,
        art_registry,
        rules.ares(),
    );

    // The browser build's rubble shadow stencils, read by the overlay atlas
    // beside its rubble frames for the bridge atlas, so each rubble picture
    // is decoded once.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let mut rubble_shadows = Vec::new();
    let wall_house_colors = wall_remap_colors_for_match(house_color_map, rules);
    let atlas: Option<OverlayAtlas> = theater_palette.as_ref().and_then(|theater_pal| {
        // If no unit palette, fall back to theater palette for everything.
        let unit_pal: &Palette = unit_palette.as_ref().unwrap_or(theater_pal);
        let tib_pal: &Palette = tiberium_palette.as_ref().unwrap_or(theater_pal);
        overlay_atlas::build_overlay_atlas(
            gpu,
            batch,
            overlays,
            terrain_objects,
            &rules.general.default_mirage_disguises,
            asset_manager,
            theater_pal,
            unit_pal,
            tib_pal,
            theater_ext,
            theater_name,
            overlay_registry,
            rules,
            Some(&rules.smudge_types),
            &rubble_arts,
            &wall_house_colors,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            &mut rubble_shadows,
        )
    });

    let bridge_atlas: Option<BridgeAtlas> = theater_palette.as_ref().and_then(|theater_pal| {
        let unit_pal: &Palette = unit_palette.as_ref().unwrap_or(theater_pal);
        bridge_atlas::build_bridge_atlas(
            gpu.device(),
            gpu.queue(),
            batch,
            &overlay_names,
            asset_manager,
            theater_pal,
            unit_pal,
            theater_ext,
            theater_name,
            overlay_registry,
            rules.art(),
            &rubble_arts,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            std::mem::take(&mut rubble_shadows),
        )
    });

    // A repair or a crate can introduce the first high bridge after load.
    // Warm any such map before its first frame, independent of the camera.
    let is_high = |id| {
        overlay_names.get(&id).is_some_and(|name| {
            bridge_atlas::is_high_bridge_body_identity(id, name)
        })
    };
    let crates = &rules.crate_rules;
    let crate_can_draw_bridge = [
        crates.wood_crate_img.as_deref(),
        crates.crate_img.as_deref(),
        crates.water_crate_img.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter_map(|name| overlay_registry.id_for_name(name))
    .any(is_high);
    if let Some(atlas) = &bridge_atlas
        && (bridge_tiles
            || crate_can_draw_bridge
            || overlays.iter().any(|entry| is_high(entry.overlay_id)))
    {
        atlas.texture.for_draw();
    }

    OverlayPresentationAssets {
        overlay_atlas: atlas,
        bridge_atlas,
        overlay_names,
        overlay_radar_colors,
    }
}

/// Deduplicated house colours pre-baked for wall overlays that carry remap
/// pixels (`16..32`). Includes every match house colour and the three relation
/// colour bands, plus the enemy team-colour palette when Ares is active (under
/// stock rules walls always use the local player's colour, which team-colour
/// view maps to `RELATION_SELF`).
fn wall_remap_colors_for_match(
    house_color_map: &HouseColorMap,
    rules: &RuleSet,
) -> Vec<HouseColorIndex> {
    let mut colors: Vec<HouseColorIndex> = house_color_map
        .values()
        .copied()
        .chain([
            crate::rules::house_colors::RELATION_SELF,
            crate::rules::house_colors::RELATION_ALLY,
            crate::rules::house_colors::RELATION_ENEMY,
        ])
        .filter(|&color| color != crate::rules::house_colors::NO_REMAP)
        .collect();
    if rules.ares() {
        colors.extend(
            rules
                .enemy_team_palette
                .entries()
                .iter()
                .copied()
                .filter(|&color| color != crate::rules::house_colors::NO_REMAP),
        );
    }
    colors.sort_unstable_by_key(|color| color.0);
    colors.dedup();
    colors
}

#[cfg(all(test, tests_app_frontend_render))]
mod tests {
    use super::*;
    use crate::map::houses::HouseDefinition;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
    use crate::map::waypoints::Waypoint;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::terrain_rules::SpeedCostProfile;
    use crate::sim::rng::SimRng;
    use crate::sim::scenario_bootstrap::*;
    use crate::sim::world::Simulation;
    use crate::skirmish_launch::{
        LaunchCountry, LaunchStartPosition, LaunchTeam, SkirmishAiSlot, SkirmishLaunchMode,
        SkirmishLaunchOptions, SkirmishLocalSlot,
    };

    fn launch_descriptor(session: &SkirmishLaunchSession) -> MatchLaunchDescriptor {
        MatchLaunchDescriptor::from_resolved(session.clone())
            .expect("test fixture session is fully resolved")
    }

    fn test_session() -> SkirmishLaunchSession {
        SkirmishLaunchSession::from_rows(
            test_battle_mode(),
            Some("test.mmx".to_string()),
            vec![crate::skirmish_launch::SkirmishHumanSlot {
                raw_slot_index: Some(0),
                name: "Player".to_string(),
                slot: SkirmishLocalSlot {
                    country: LaunchCountry::America,
                    country_random: false,
                    color_index: 1,
                    color_random: false,
                    start_position: LaunchStartPosition::Position(3),
                    team: LaunchTeam::None,
                },
                role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
            }],
            0,
            vec![SkirmishAiSlot {
                raw_slot_index: 1,
                country: LaunchCountry::Russia,
                country_random: false,
                color_index: 2,
                color_random: false,
                start_position: LaunchStartPosition::Auto,
                team: LaunchTeam::None,
                difficulty: Default::default(),
            }],
            SkirmishLaunchOptions::default(),
        )
    }

    fn test_battle_mode() -> SkirmishLaunchMode {
        SkirmishLaunchMode {
            class: crate::skirmish_modes::MpModeClass::Battle,
            id: 1,
            ui_name_key: "GUI:Battle".to_string(),
            tooltip_key: "STT:ModeBattle".to_string(),
            override_file: "MPBattleMD.ini".to_string(),
            map_filter: "standard".to_string(),
            random_maps_allowed: true,
            allies_allowed: true,
            must_ally: false,
        }
    }

    fn test_rules_with_base_units(
        base_units: &str,
        objects: &[(&str, &str, Option<&str>, Option<&str>)],
    ) -> RuleSet {
        let mut text = format!("[General]\nBaseUnit={base_units}\n\n[VehicleTypes]\n");
        for (idx, (id, _, _, _)) in objects.iter().enumerate() {
            text.push_str(&format!("{}={id}\n", idx + 1));
        }
        for (id, owner, required, forbidden) in objects {
            text.push_str(&format!("\n[{id}]\nOwner={owner}\n"));
            if let Some(required) = required {
                text.push_str(&format!("RequiredHouses={required}\n"));
            }
            if let Some(forbidden) = forbidden {
                text.push_str(&format!("ForbiddenHouses={forbidden}\n"));
            }
        }
        let ini = launch_fixture_ini(&text);
        RuleSet::from_ini(&ini).expect("test rules parse")
    }

    fn test_standard_launch_rules() -> RuleSet {
        test_rules_with_base_units(
            "AMCV,SMCV,PCV",
            &[
                (
                    "AMCV",
                    "British,French,Germans,Americans,Alliance",
                    None,
                    None,
                ),
                ("SMCV", "Russians,Confederation,Africans,Arabs", None, None),
                ("PCV", "YuriCountry", None, None),
            ],
        )
    }

    // A registered Country without a read section keeps the constructor's empty
    // ParentCountry, which matches no Owner (`RuleSet::country_owner_mask`). A
    // section whose values are all empty is skipped like a missing one
    // (tools/rules_oracle/session_country_parent.json), so each Country here
    // names itself as its parent.
    const ORDERED_COUNTRY_SIDE_INI: &str = "[Countries]\n\
             0=Americans\n1=Alliance\n2=French\n3=Germans\n4=British\n\
             5=Africans\n6=Arabs\n7=Confederation\n8=Russians\n9=YuriCountry\n\
             10=GDI\n11=Nod\n12=Neutral\n13=Special\n\
             [Americans]\nParentCountry=Americans\n[Alliance]\nParentCountry=Alliance\n\
             [French]\nParentCountry=French\n[Germans]\nParentCountry=Germans\n\
             [British]\nParentCountry=British\n[Africans]\nParentCountry=Africans\n\
             [Arabs]\nParentCountry=Arabs\n[Confederation]\nParentCountry=Confederation\n\
             [Russians]\nParentCountry=Russians\n[YuriCountry]\nParentCountry=YuriCountry\n\
             [GDI]\nParentCountry=GDI\n[Nod]\nParentCountry=Nod\n\
             [Neutral]\nParentCountry=Neutral\n[Special]\nParentCountry=Special\n\
             [Sides]\n\
             GDI=British,French,Germans,Americans,Alliance\n\
             Nod=Russians,Africans,Confederation,Arabs\n\
             ThirdSide=YuriCountry\nCivilian=Neutral\nMutant=Special\n";

    fn launch_fixture_ini(source: &str) -> IniFile {
        IniFile::from_str(&format!("{ORDERED_COUNTRY_SIDE_INI}{source}"))
    }

    fn test_map_with_starts(starts: &[Waypoint]) -> MapFile {
        let waypoints = starts
            .iter()
            .map(|waypoint| (waypoint.index, *waypoint))
            .collect();
        MapFile {
            header: crate::map::map_file::MapHeader {
                theater: "TEMPERATE".to_string(),
                fill: "Clear".to_string(),
                level: 0,
                width: 64,
                height: 64,
                local_left: 0,
                local_top: 0,
                local_width: 64,
                local_height: 64,
            },
            basic: crate::map::basic::BasicSection::default(),
            ranking: crate::map::ranking::RankingSection::default(),
            preview: crate::map::preview::PreviewSection::default(),
            cells: Vec::new(),
            iso_map_pack_lookups: Vec::new(),
            entities: Vec::new(),
            overlays: Vec::new(),
            authored_overlay_packs: crate::map::map_file::AuthoredOverlayPackSlot::empty(),
            smudges: Vec::new(),
            terrain_objects: Vec::new(),
            waypoints,
            tags: std::collections::HashMap::new(),
            triggers: std::collections::HashMap::new(),
            events: std::collections::HashMap::new(),
            actions: std::collections::HashMap::new(),
            local_variables: std::collections::HashMap::new(),
            special_flags: crate::map::basic::SpecialFlagsSection::default(),
            ini: IniFile::from_str(""),
        }
    }

    fn test_launch_starts() -> [Waypoint; 4] {
        [
            Waypoint {
                index: 0,
                rx: 10,
                ry: 10,
            },
            Waypoint {
                index: 1,
                rx: 30,
                ry: 10,
            },
            Waypoint {
                index: 2,
                rx: 10,
                ry: 30,
            },
            Waypoint {
                index: 3,
                rx: 30,
                ry: 30,
            },
        ]
    }

    /// The land rows a scenario load binds: the start footprint's off-map
    /// cells read the shared Dummy's Clear row.
    fn test_terrain(width: u16, height: u16) -> ResolvedTerrainGrid {
        let mut terrain = crate::map::resolved_terrain::test_grid(width, height, |rx, ry| {
            test_terrain_cell(rx, ry, Some(crate::util::native_x87::NativeF32Bits::ONE))
        });
        terrain.set_land_speed_rules_for_test(
            &crate::map::resolved_terrain::test_retail_clear_rules(),
        );
        terrain
    }

    fn test_terrain_cell(
        rx: u16,
        ry: u16,
        track_cost: Option<crate::util::native_x87::NativeF32Bits>,
    ) -> ResolvedTerrainCell {
        ResolvedTerrainCell {
            speed_costs: SpeedCostProfile {
                track: track_cost,
                winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
                ..Default::default()
            },
            zone_type: zone_class::GROUND,
            base_speed_costs: SpeedCostProfile {
                track: track_cost,
                winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
                ..Default::default()
            },
            ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
        }
    }

    fn roster_with_neutral_and_playable() -> HouseRoster {
        HouseRoster {
            houses: vec![
                HouseDefinition {
                    name: "Neutral".to_string(),
                    color: HouseColorIndex(8),
                    country: None,
                    side: None,
                    player_control: None,
                    iq: 0,
                    ui_name: None,
                    allies: 0,
                    base_plan: Default::default(),
                },
                HouseDefinition {
                    name: "Americans".to_string(),
                    color: HouseColorIndex(4),
                    country: Some("Americans".to_string()),
                    side: Some("Allies".to_string()),
                    player_control: Some(true),
                    iq: 0,
                    ui_name: None,
                    allies: 0,
                    base_plan: Default::default(),
                },
            ],
        }
    }

    #[test]
    fn a_seat_with_its_own_credits_builds_its_house_with_them() {
        let mut session = test_session();
        session
            .options
            .set_seat_credits(vec![
                crate::skirmish_launch::SeatCredits {
                    row: 1,
                    player: None,
                    credits: 30_000,
                },
                crate::skirmish_launch::SeatCredits {
                    row: 0,
                    player: Some("Player".into()),
                    credits: 9050,
                },
            ])
            .unwrap();
        let credits = |session: &SkirmishLaunchSession| {
            normalized_launch_slots(session)
                .iter()
                .map(|slot| (slot.owner_name.clone(), slot.starting_credits))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            credits(&session),
            [("Player".into(), 9050), ("Computer1".into(), 30_000)]
        );
        // Credits a Cooperative room was left with go unplayed: a mission
        // plays its campaign's money.
        let mut cooperative = session.clone();
        cooperative.mode.class = crate::skirmish_modes::MpModeClass::Cooperative;
        assert_eq!(
            credits(&cooperative),
            [("Player".into(), 10_000), ("Computer1".into(), 10_000)]
        );
        // Another person in the seat, or one watching, starts with the
        // room's credits.
        session.humans[0].name = "Late".into();
        assert_eq!(
            credits(&session),
            [("Late".into(), 10_000), ("Computer1".into(), 30_000)]
        );
        session.humans[0].name = "Player".into();
        session.options.seat_credits = vec![crate::skirmish_launch::SeatCredits {
            row: 0,
            player: Some("Player".into()),
            credits: 9050,
        }];
        session.humans[0].set_observer(true);
        assert_eq!(
            credits(&session),
            [("Player".into(), 10_000), ("Computer1".into(), 10_000)]
        );
    }

    #[test]
    fn skirmish_launch_same_explicit_team_creates_mutual_alliance() {
        let mut session = test_session();
        session.local_slot_mut().team = LaunchTeam::Team(0);
        session.opponents[0].team = LaunchTeam::Team(0);
        session.opponents.push(SkirmishAiSlot {
            raw_slot_index: (session.opponents.len() + 1) as u8,
            country: LaunchCountry::Cuba,
            country_random: false,
            color_index: 3,
            color_random: false,
            start_position: LaunchStartPosition::Auto,
            team: LaunchTeam::Team(1),
            difficulty: Default::default(),
        });
        let slots = normalized_launch_slots(&session);
        let policy = crate::sim::scenario_session::ScenarioGameMode::Skirmish
            .stock_rule_policy(Some(session.mode.class));
        let alliances = launch_alliance_map(&slots, policy);

        assert!(
            alliances
                .get("PLAYER")
                .is_some_and(|allies| allies.contains("COMPUTER1"))
        );
        assert!(
            alliances
                .get("COMPUTER1")
                .is_some_and(|allies| allies.contains("PLAYER"))
        );
        assert!(
            !alliances
                .get("PLAYER")
                .is_some_and(|allies| allies.contains("COMPUTER2"))
        );
    }

    #[test]
    fn automatic_start_distance_uses_the_retail_lut_tie() {
        let starts = [
            Waypoint {
                index: 0,
                rx: 100,
                ry: 100,
            },
            Waypoint {
                index: 1,
                rx: 100,
                ry: 229,
            },
            Waypoint {
                index: 2,
                rx: 228,
                ry: 100,
            },
        ];
        assert_eq!(native_start_distance(starts[1], starts[0]), 128);
        assert_eq!(native_start_distance(starts[2], starts[0]), 128);

        let mut rng = SimRng::new(7);
        assert_eq!(
            choose_battle_automatic_start(&starts, &[true, false, false], &mut rng),
            1
        );
    }

    #[test]
    fn gsi_04_16_standard_duplicate_explicit_start_is_last_writer_wins() {
        let mut session = test_session();
        session.local_slot_mut().start_position = LaunchStartPosition::Position(0);
        session.opponents[0].start_position = LaunchStartPosition::Position(0);
        let all_starts = test_launch_starts();
        let starts = &all_starts[..3];
        let mut rng = SimRng::new(8);
        let before = rng.logical_state();

        let assignment = native_assign_launch_starts(&session, starts, &mut rng);

        assert_eq!(assignment.placements, vec![(0, starts[1]), (1, starts[0])]);
        assert_eq!(assignment.start_table, vec![Some(1), Some(0), None]);
        assert_eq!(rng.logical_state(), before);
    }

    #[test]
    fn explicit_launch_context_drives_production_sidebar_side() {
        use crate::render::sidebar_chrome::SidebarTheme;

        let terrain = test_terrain(64, 64);
        let starts = test_launch_starts();
        let map = test_map_with_starts(&starts);
        let rules = test_standard_launch_rules();
        let ares = rules.ares();
        let roster = roster_with_neutral_and_playable();

        for (country, expected_theme) in [
            (LaunchCountry::America, SidebarTheme::Allied),
            (LaunchCountry::Russia, SidebarTheme::Soviet),
            (LaunchCountry::Yuri, SidebarTheme::Yuri),
        ] {
            let mut sim = Simulation::new();
            let mut session = test_session();
            session.local_player_mut().name = "Commander".to_string();
            session.local_slot_mut().country = country;
            session.options.bases = false;
            session.options.unit_count = 0;

            apply_explicit_skirmish_launch_session(
                &mut sim,
                &map,
                &roster,
                &rules,
                &terrain,
                &launch_descriptor(&session),
            );
            let owner = sim
                .session()
                .current_house()
                .map(|house| sim.interner().resolve(house).to_owned())
                .expect("explicit launch must pin its local owner");
            let owner = owner.as_str();
            assert_eq!(owner, "Commander");

            let side = crate::app::presentation::sidebar_render::project_sidebar_side(
                Some(&sim),
                Some(owner),
                ares,
            );
            let actual = crate::render::sidebar_chrome::sidebar_theme_for_side(side, ares);
            assert_eq!(
                actual, expected_theme,
                "{country:?} launch owner must reach its live side theme"
            );
            let expected_side = match expected_theme {
                SidebarTheme::Allied => 0,
                SidebarTheme::Soviet => 1,
                SidebarTheme::Yuri => 2,
            };
            assert_eq!(side, expected_side);

            // This is the actual side-index boundary used by chrome and radar,
            // not a test-only copy of the previous House/theme projection.
            // A fourth installed side must survive even when the pinned House
            // still names a stock side; the non-Ares sandbox keeps that House.
            sim.session_mut_for_test().set_scenario_side_for_test(3);
            let selected = crate::app::presentation::sidebar_render::project_sidebar_side(
                Some(&sim),
                Some(owner),
                ares,
            );
            assert_eq!(
                selected,
                if ares { 3 } else { expected_side },
                "actual Scenario.Side and development owner have separate authority"
            );
        }
    }

    /// F09: the descriptor supersedes the old "explicit application bypasses
    /// the legacy resolver even with a poison random flag" guarantee — an
    /// unresolved random flag can no longer cross into sim at all, so the
    /// legacy resolver has nothing to bypass.
    #[test]
    fn unresolved_shell_random_flag_cannot_cross_into_sim() {
        let mut poisoned = test_session();
        poisoned.local_slot_mut().country_random = true;
        assert_eq!(
            MatchLaunchDescriptor::from_resolved(poisoned),
            Err(UnresolvedShellChoice {
                ai_slot: None,
                choice: "country",
            })
        );

        let mut poisoned_ai = test_session();
        poisoned_ai.opponents[0].color_random = true;
        assert_eq!(
            MatchLaunchDescriptor::from_resolved(poisoned_ai),
            Err(UnresolvedShellChoice {
                ai_slot: Some(0),
                choice: "color",
            })
        );
    }

    #[test]
    fn skirmish_start_unit_vehicle_phase_preserves_native_third_rounding() {
        assert!(starting_unit_prefers_vehicle(0, 4));
        assert!(
            starting_unit_prefers_vehicle(2, 4),
            "remaining 2 is still greater than trunc(4 / 3)"
        );
        assert!(!starting_unit_prefers_vehicle(3, 4));
    }

    #[test]
    fn missing_owner_compatible_baseunit_skips_constructor_rng_like_native() {
        let corpus: serde_json::Value =
            crate::test_fixture::json("tools/storage_oracle/lan_lobby.json").clone();
        for row in corpus["starting_mcv_no_match"].as_array().unwrap() {
            let mut ini = String::from("[General]\nBaseUnit=");
            let masks = row["owner_masks"].as_array().unwrap();
            ini.push_str(
                &(0..masks.len())
                    .map(|i| format!("MCV{i}"))
                    .collect::<Vec<_>>()
                    .join(","),
            );
            ini.push_str("\n[VehicleTypes]\n");
            for i in 0..masks.len() {
                ini.push_str(&format!("{i}=MCV{i}\n"));
            }
            for (i, mask) in masks.iter().enumerate() {
                let owner = match mask.as_u64().unwrap() {
                    0 => "",
                    2 => "Alliance",
                    4 => "French",
                    _ => panic!("native control mask"),
                };
                ini.push_str(&format!("[MCV{i}]\nOwner={owner}\nStrength=100\n"));
            }
            let rules = RuleSet::from_ini(&launch_fixture_ini(&ini)).unwrap();
            assert_eq!(
                launch_mcv_type_for_country(LaunchCountry::America, &rules),
                None
            );
            assert_eq!(row["callback_result"], 0);
            assert_eq!(row["initial_rng_hex"], row["callback_rng_hex"]);
            assert!(row["callback_draws"].as_array().unwrap().is_empty());
            let mut session = test_session();
            session.opponents.clear();
            session.ai_player_count = 0;
            session.local_slot_mut().start_position = LaunchStartPosition::Position(0);
            session.options.bases = true;
            session.options.unit_count = 0;
            let mut sim = Simulation::new();
            *sim.scenario_rng_mut_for_test() =
                crate::sim::rng::SimRng::from_native_state_hex_for_test(
                    row["initial_rng_hex"].as_str().unwrap(),
                );
            let terrain = test_terrain(64, 64);
            let map = test_map_with_starts(&test_launch_starts());
            let result = apply_explicit_skirmish_launch_session(
                &mut sim,
                &map,
                &roster_with_neutral_and_playable(),
                &rules,
                &terrain,
                &launch_descriptor(&session),
            );
            assert_eq!(result.spawned_mcvs, 0);
            assert!(sim.entities().is_empty());
            assert_eq!(
                sim.session()
                    .current_house()
                    .map(|house| sim.interner().resolve(house)),
                Some("Player")
            );
            assert_eq!(
                sim.scenario_rng().native_state_hex(),
                row["force_tail_rng_hex"].as_str().unwrap()
            );
        }
    }

    #[test]
    fn wall_remap_colors_include_enemy_team_palette_only_under_ares() {
        use crate::rules::house_colors::{
            HouseColorIndex, NO_REMAP, RELATION_ALLY, RELATION_ENEMY, RELATION_SELF,
        };
        use crate::rules::ini_parser::IniFile;
        use crate::rules::team_colors::EnemyTeamPalette;

        let house_colors = HouseColorMap::from([
            ("Player".to_string(), HouseColorIndex(2)),
            ("Neutral".to_string(), NO_REMAP),
        ]);
        let mut stock_rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
        stock_rules.enemy_team_palette =
            EnemyTeamPalette::with_entries(&[HouseColorIndex(7), HouseColorIndex(9)]);

        let stock = wall_remap_colors_for_match(&house_colors, &stock_rules);
        assert_eq!(
            stock,
            vec![
                HouseColorIndex(2),
                RELATION_SELF,
                RELATION_ALLY,
                RELATION_ENEMY,
            ],
            "stock rules skip enemy team palette entries because walls always use the local player's colour"
        );

        let mut ares_rules = RuleSet::from_ini(&IniFile::from_str("[General]\nAres=yes\n")).unwrap();
        ares_rules.enemy_team_palette =
            EnemyTeamPalette::with_entries(&[HouseColorIndex(7), HouseColorIndex(9)]);
        let ares = wall_remap_colors_for_match(&house_colors, &ares_rules);
        assert_eq!(
            ares,
            vec![
                HouseColorIndex(2),
                HouseColorIndex(7),
                HouseColorIndex(9),
                RELATION_SELF,
                RELATION_ALLY,
                RELATION_ENEMY,
            ],
            "Ares includes enemy team palette entries so enemy walls follow Alt+T team colours"
        );
    }
}
