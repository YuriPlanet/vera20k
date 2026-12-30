use super::*;
use crate::map::basic::parse_basic_section;
use crate::rules::ini_parser::IniFile;
use crate::sim::command::{Command, CommandRefusal};
use crate::sim::house_state::HouseState;
use crate::sim::world::Simulation;
use crate::util::save_codec;

const RULES: &str = "[Countries]\n0=Americans\n1=Russians\n\
    [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
    [InfantryTypes]\n0=E1\n1=CIV1\n\
    [VehicleTypes]\n0=MTNK\n1=HTNK\n2=TNK2\n\
    [E1]\nCost=200\nTechLevel=1\nOwner=Americans\n\
    [CIV1]\nCost=100\nTechLevel=1\nOwner=Americans\nCategory=Civilian\n\
    [MTNK]\nCost=700\nTechLevel=2\nOwner=Americans\n\
    [HTNK]\nCost=1000\nTechLevel=2\nOwner=Russians\n\
    [TNK2]\nCost=500\nTechLevel=1\nOwner=Americans\nRequiredHouses=Russians\n";

fn ty(category: ObjectCategory, id: &str) -> LoadoutType {
    LoadoutType {
        category,
        id: id.to_string(),
    }
}

fn e1() -> LoadoutType {
    ty(ObjectCategory::Infantry, "E1")
}

fn mtnk() -> LoadoutType {
    ty(ObjectCategory::Vehicle, "MTNK")
}

/// A world with one American House holding `credits`, and the map's keys.
fn world(basic: &str, credits: i32) -> (Simulation, RuleSet, InternedId) {
    // The map is a Rules layer: its `[Basic]` Phobos keys reach the rules.
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!("{RULES}[Basic]\n{basic}"))).unwrap();
    let mut sim = Simulation::with_seed(7);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(house, 0, Some(house), true, credits, 10));
    let basic = parse_basic_section(&IniFile::from_str(&format!("[Basic]\n{basic}")));
    sim.read_map_dropship_loadouts(&basic, &rules);
    (sim, rules, house)
}

#[test]
fn keys_clamp_drop_unknown_names_and_pad_every_missing_maximum() {
    let (sim, _, _) = world(
        "StartingDropships=7\nAllowableUnits=E1,NOPE,MTNK,HTNK,CIV1\nAllowableUnitMaximums=2\n",
        0,
    );
    let keys = sim.session.dropship_loadouts();
    assert_eq!(keys.starting_dropships(), 3);
    // gamemd's loop would stop after two -1s and leave CIV1 without one.
    assert_eq!(keys.maximums, [2, -1, -1, -1]);
    assert_eq!(pad_maximums(&[5, 0, 3], 2), [5, 0, 3]);
    // The unknown name takes its own maximum along.
    let (sim, _, _) = world(
        "StartingDropships=1\nAllowableUnits=E1,NOPE,MTNK\nAllowableUnitMaximums=1,2,3\n",
        0,
    );
    let keys = sim.session.dropship_loadouts();
    assert_eq!(keys.allowable, [e1(), mtnk()]);
    assert_eq!(keys.maximums, [1, 3]);
}

/// A record names a unit by its place among the offered ones, below its
/// empty, fixed and initial values, so the list stops there.
#[test]
fn the_screen_offers_no_more_units_than_a_record_can_name() {
    let units: String = (0..230)
        .map(|n| format!("[U{n}]\nCost=100\nTechLevel=1\nOwner=Americans\n"))
        .collect();
    let names: String = (0..230).map(|n| format!("{n}=U{n}\n")).collect();
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[Countries]\n0=Americans\n[Americans]\nSide=GDI\n[InfantryTypes]\n{names}{units}"
    )))
    .unwrap();
    let (mut sim, _, house) = world("StartingDropships=1\n", 1000);
    assert_eq!(sim.dropship_candidates(&rules, house).len(), MAX_CANDIDATES);
    sim.begin_dropship_phase();
    let last = ty(ObjectCategory::Infantry, "U199");
    sim.draft_dropship_slots(house, &[MAX_CANDIDATES as u8 - 1], &rules);
    assert_eq!(sim.dropship_picks(house).slots()[0], Some(last));
}

#[test]
fn candidates_follow_owner_required_houses_tech_level_civilian_and_zero_maximums() {
    let (sim, rules, house) = world("StartingDropships=1\n", 0);
    assert_eq!(sim.dropship_candidates(&rules, house), [e1(), mtnk()]);
    let (sim, rules, house) = world(
        "StartingDropships=1\nAllowableUnits=CIV1,MTNK,HTNK\nAllowableUnitMaximums=0,1\n",
        0,
    );
    assert_eq!(sim.dropship_candidates(&rules, house), [mtnk()]);
}

#[test]
fn units_bought_up_to_their_maximum_all_ride() {
    let (mut sim, rules, house) = world(
        "StartingDropships=1\nAllowableUnits=E1\nAllowableUnitMaximums=2\nDropshipLoadout.Money=6000\n",
        0,
    );
    let keys = sim.session.dropship_loadouts().clone();
    let mut draft = sim.dropship_draft(house);
    assert!(draft.add(&keys, &rules, &e1()));
    assert!(draft.add(&keys, &rules, &e1()));
    assert!(
        !draft.add(&keys, &rules, &e1()),
        "third E1 is over its maximum"
    );
    // gamemd's accept counted both again and dropped them; both ride here.
    assert_eq!(
        sim.commit_dropship_slots(house, &draft.slot_picks(), &rules),
        2
    );
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Cargo(vec![e1(), e1()])
    );
}

#[test]
fn money_never_goes_below_zero_and_remove_refunds() {
    let (sim, rules, house) = world("StartingDropships=1\nDropshipLoadout.Money=1000\n", 0);
    let keys = sim.session.dropship_loadouts().clone();
    let mut draft = sim.dropship_draft(house);
    assert!(draft.add(&keys, &rules, &mtnk()));
    assert!(!draft.add(&keys, &rules, &mtnk()), "300 left");
    assert_eq!(draft.money(), 300);
    assert!(draft.remove(&keys, &rules, 0));
    assert_eq!(draft.money(), 1000);
    assert!(!draft.remove(&keys, &rules, 0));
    // No money at all: nothing is bought and nothing fails.
    let (sim, rules, house) = world("StartingDropships=1\n", 0);
    let mut draft = sim.dropship_draft(house);
    assert!(!draft.add(&keys, &rules, &e1()));
    assert_eq!(draft.money(), 0);
}

#[test]
fn commit_spends_the_house_money_once() {
    let (mut sim, rules, house) = world("StartingDropships=1\n", 1000);
    let picks = [e1(), e1(), mtnk()];
    assert_eq!(
        sim.commit_dropship_loadout(house, &picks, &rules),
        2,
        "MTNK unaffordable"
    );
    assert_eq!(credit_income::available_money(&sim.houses, house), 600);
    assert_eq!(sim.commit_dropship_loadout(house, &picks, &rules), 0);
    assert_eq!(credit_income::available_money(&sim.houses, house), 600);
}

#[test]
fn loadout_record_applies_to_its_issuing_house_once() {
    let (mut sim, rules, house) = world(
        "StartingDropships=1
",
        1000,
    );
    // The record the screen sends, through its wire form and decoder.
    let record = sim
        .encode_dropship_loadout_record(house, &[0, 255, 0], &[])
        .expect("an encodable record");
    let decoded = crate::sim::command::DropshipLoadoutRecord::decode(&record).unwrap();
    let command = Command::DropshipLoadout {
        picks: decoded.picks,
        base: decoded.base,
    };
    let apply = |sim: &mut Simulation| {
        let mut effects = crate::sim::world::FrameEffects::default();
        sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            house,
            &command,
            &rules,
            None,
            &mut effects,
        )
    };
    assert_eq!(
        apply(&mut sim),
        Err(CommandRefusal::Other),
        "picks count only while the players choose"
    );
    sim.begin_dropship_phase();
    assert_eq!(apply(&mut sim), Ok(()));
    // Index 255 names no candidate and drops out.
    assert_eq!(
        sim.session().dropship_loadouts().loadout(house, 0),
        &[e1(), e1()]
    );
    assert_eq!(credit_income::available_money(&sim.houses, house), 600);
    assert_eq!(apply(&mut sim), Err(CommandRefusal::Other));
    assert_eq!(credit_income::available_money(&sim.houses, house), 600);
}

#[test]
fn delivery_takes_each_dropship_once_and_skips_an_empty_one() {
    let (mut sim, rules, house) = world("StartingDropships=3\nDropshipLoadout.Money=99999\n", 0);
    let mut picks = vec![e1(); 6];
    picks.push(mtnk());
    assert_eq!(sim.commit_dropship_loadout(house, &picks, &rules), 7);
    let other = sim.interner.intern("Russians");
    assert_eq!(
        sim.session_dropship_take_next(other),
        DropshipDelivery::Empty
    );
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Cargo(vec![e1(); 5])
    );
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Cargo(vec![e1(), mtnk()])
    );
    // The third dropship is empty: refused, and it stays the next one.
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Empty
    );
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Empty
    );
}

/// A drag can leave a dropship empty before a loaded one.
#[test]
fn an_empty_dropship_misses_its_own_landing_only() {
    let (mut sim, rules, house) = world("StartingDropships=3\n", 1000);
    let mut slots = vec![SlotPick::Empty; SLOTS_PER_DROPSHIP];
    slots.push(SlotPick::Bought(e1()));
    assert_eq!(sim.commit_dropship_slots(house, &slots, &rules), 1);
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Empty
    );
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Cargo(vec![e1()])
    );
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Empty
    );
}

#[test]
fn a_dropship_called_before_the_commit_leaves_the_loadout_open() {
    let (mut sim, rules, house) = world("StartingDropships=1\n", 1000);
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Empty
    );
    assert!(!sim.session().dropship_loadouts().has_committed(house));
    assert_eq!(sim.commit_dropship_loadout(house, &[e1()], &rules), 1);
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Cargo(vec![e1()])
    );
}

#[test]
fn each_house_counts_its_own_picks_against_the_maximums() {
    let (mut sim, rules, house) = world(
        "StartingDropships=1\nAllowableUnits=E1\nAllowableUnitMaximums=1\n",
        1000,
    );
    let second = sim.interner.intern("Second");
    sim.houses
        .register(HouseState::new(second, 1, Some(house), true, 1000, 10));
    assert_eq!(sim.commit_dropship_loadout(house, &[e1()], &rules), 1);
    assert_eq!(sim.commit_dropship_loadout(second, &[e1()], &rules), 1);
    assert_eq!(
        sim.session().dropship_loadouts().loadout(second, 0),
        &[e1()]
    );
}

#[test]
fn drag_and_drop_moves_swaps_shifts_and_sells_as_pr_2270_does() {
    let (sim, rules, house) = world("StartingDropships=2\n", 2000);
    let keys = sim.session().dropship_loadouts();
    let mut draft = sim.dropship_draft(house);
    let slots = |draft: &LoadoutDraft| -> Vec<Option<String>> {
        draft
            .slots()
            .iter()
            .map(|s| s.as_ref().map(|ty| ty.id.clone()))
            .collect()
    };
    let s = |id: &str| Some(id.to_string());
    assert!(draft.add(keys, &rules, &e1()));
    assert!(draft.add(keys, &rules, &mtnk()));
    // Onto an empty slot of the second dropship.
    assert!(draft.drop_from_list(keys, &rules, 7, &e1()));
    // A slot dragged onto a taken slot swaps; the money is unchanged.
    let (lifted, origin) = draft.lift(keys, &rules, 0).unwrap();
    assert!(draft.drop_from_slot(keys, &rules, 0, 1, &lifted, origin));
    assert_eq!(draft.money(), 2000 - 200 - 700 - 200);
    // From the list onto a taken slot: the dropship's units shift down.
    assert!(draft.drop_from_list(keys, &rules, 0, &e1()));
    assert_eq!(slots(&draft)[..3], [s("E1"), s("MTNK"), s("E1")]);
    // A right click sells and closes the gap inside that dropship only.
    assert!(draft.remove(keys, &rules, 0));
    assert_eq!(slots(&draft)[..3], [s("MTNK"), s("E1"), None]);
    assert_eq!(slots(&draft)[7], s("E1"));
    // Right click on a picture sells the last one.
    assert!(draft.sell_last(keys, &rules, &e1()));
    assert_eq!(slots(&draft)[7], None);
    for _ in 0..2 {
        assert!(draft.remove(keys, &rules, 0));
    }
    assert_eq!(draft.money(), 2000);
}

#[test]
fn a_record_keeps_each_pick_in_its_slots_dropship() {
    let (mut sim, rules, house) = world("StartingDropships=2\n", 1000);
    // Slot 6, dropship 2; 255 is an empty slot.
    assert_eq!(
        sim.commit_dropship_slots(
            house,
            &[
                SlotPick::Empty,
                SlotPick::Empty,
                SlotPick::Empty,
                SlotPick::Empty,
                SlotPick::Empty,
                SlotPick::Empty,
                SlotPick::Bought(e1())
            ],
            &rules
        ),
        1
    );
    assert_eq!(sim.session().dropship_loadouts().loadout(house, 0), &[]);
    assert_eq!(sim.session().dropship_loadouts().loadout(house, 1), &[e1()]);
}

#[test]
fn the_wait_keys_default_and_clamp() {
    let read = |general: &str| {
        let rules =
            RuleSet::from_ini(&IniFile::from_str(&format!("{RULES}[General]\n{general}"))).unwrap();
        let g = &rules.general;
        (
            g.dropship_wait_all,
            g.dropship_countdown,
            g.dropship_start_countdown,
            rules.phobos(),
        )
    };
    assert_eq!(read(""), (false, 60, 5, false));
    assert_eq!(
        read("DropshipWait=all\nDropshipCountdown=20\nDropshipStartCountdown=0\n"),
        (true, 20, 0, false)
    );
    assert_eq!(
        read("DropshipCountdown=999\nDropshipStartCountdown=99\n"),
        (false, 300, 10, false)
    );
    assert_eq!(read("DropshipCountdown=1\n"), (false, 5, 5, false));
}

#[test]
fn the_type_key_layers_from_rules_to_mode_to_map() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    let screen = |layers: &RulesLayerStack| {
        let rules = RuleSet::from_rules_layers(layers).unwrap();
        (
            rules.general.dropship_sidebar,
            rules.general.dropship_remastered,
            rules.phobos(),
        )
    };
    let mut layers = RulesLayerStack::new(IniFile::from_str(RULES));
    // Modern is the default, even without DropshipType.
    assert_eq!(screen(&layers), (false, true, false));
    let legacy = RulesLayerStack::new(IniFile::from_str(&format!(
        "{RULES}[General]\nDropshipType=legacy\n"
    )));
    assert_eq!(screen(&legacy), (false, false, false));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[General]\nDropshipType=Sidebar\n"),
    );
    assert_eq!(screen(&layers), (true, false, false));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nDropshipType=Legacy\n"),
    );
    assert_eq!(screen(&layers), (false, false, false));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nDropshipType=Modern\n"),
    );
    assert_eq!(screen(&layers), (false, true, false));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nDropshipType=not-a-type\n"),
    );
    assert_eq!(screen(&layers), (false, true, false));
    // Old names and the old DropshipStyle type key still pick the screen type.
    for (general, want) in [
        ("DropshipType=Classic\n", (false, false, false)),
        ("DropshipType=Remastered\n", (false, true, false)),
        ("DropshipStyle=Sidebar\n", (true, false, false)),
        ("DropshipStyle=Classic\n", (false, false, false)),
        ("DropshipStyle=Legacy\n", (false, false, false)),
        ("DropshipStyle=Remastered\n", (false, true, false)),
    ] {
        let stack =
            RulesLayerStack::new(IniFile::from_str(&format!("{RULES}[General]\n{general}")));
        assert_eq!(screen(&stack), want, "{general}");
    }
    // With an explicit DropshipType, DropshipStyle is only the Modern look.
    for (general, want) in [
        (
            "DropshipType=Legacy\nDropshipStyle=Sidebar\n",
            (false, false, false),
        ),
        (
            "DropshipType=Sidebar\nDropshipStyle=Remastered\n",
            (true, false, false),
        ),
    ] {
        let stack =
            RulesLayerStack::new(IniFile::from_str(&format!("{RULES}[General]\n{general}")));
        assert_eq!(screen(&stack), want, "{general}");
    }
}

#[test]
fn modern_style_key_selects_faction_looks_and_auto_default() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::DropshipRemasteredTheme as Theme;
    use crate::rules::ruleset::SideIdx;
    let theme = |general: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!("{RULES}[General]\n{general}")))
            .unwrap()
            .general
            .dropship_remastered_theme
    };
    // Missing or Auto follows the player's side when the screen opens.
    assert_eq!(theme(""), None);
    assert_eq!(theme("DropshipStyle=Auto\n"), None);
    assert_eq!(theme("DropshipStyle=side default\n"), None);
    assert_eq!(theme("DropshipStyle=\n"), None);
    // Allied looks, including side aliases.
    assert_eq!(
        theme("DropshipType=Modern\nDropshipStyle=flightline\n"),
        Some(Theme::Flightline)
    );
    assert_eq!(theme("DropshipStyle=Allied\n"), Some(Theme::Flightline));
    assert_eq!(
        theme("DropshipStyle=coastal airbase\n"),
        Some(Theme::CoastalAirbase)
    );
    assert_eq!(
        theme("DropshipStyle=Coastal\n"),
        Some(Theme::CoastalAirbase)
    );
    // Soviet looks, including the Red Alert default for Soviet.
    assert_eq!(
        theme("DropshipStyle=Signal Corps\n"),
        Some(Theme::SignalCorps)
    );
    assert_eq!(theme("DropshipStyle=olive\n"), Some(Theme::SignalCorps));
    assert_eq!(theme("DropshipStyle=RED ALERT\n"), Some(Theme::RedAlert));
    assert_eq!(theme("DropshipStyle=red-alert\n"), Some(Theme::RedAlert));
    assert_eq!(theme("DropshipStyle=Soviet\n"), Some(Theme::RedAlert));
    assert_eq!(
        theme("DropshipStyle=winter_depot\n"),
        Some(Theme::WinterDepot)
    );
    // Yuri looks, including the Dominion default for Yuri.
    assert_eq!(theme("DropshipStyle=dominion\n"), Some(Theme::Dominion));
    assert_eq!(theme("DropshipStyle=Yuri\n"), Some(Theme::Dominion));
    assert_eq!(theme("DropshipStyle=psi grid\n"), Some(Theme::PsiGrid));
    assert_eq!(theme("DropshipStyle=PSI-GRID\n"), Some(Theme::PsiGrid));
    assert_eq!(
        theme("DropshipStyle=cliffside dock\n"),
        Some(Theme::CliffsideDock)
    );
    assert_eq!(theme("DropshipStyle=Dock\n"), Some(Theme::CliffsideDock));
    // Amphibious Transport harbour concept scene and the neutral original.
    assert_eq!(
        theme("DropshipStyle=Transport Harbor\n"),
        Some(Theme::TransportHarbor)
    );
    assert_eq!(
        theme("DropshipStyle=amphibious\n"),
        Some(Theme::TransportHarbor)
    );
    assert_eq!(theme("DropshipStyle=Hangar\n"), Some(Theme::Hangar));
    // An unknown value is the neutral original look, never a broken style.
    assert_eq!(theme("DropshipStyle=not-a-look\n"), Some(Theme::Hangar));
    // The older look key still selects the same looks when DropshipStyle is absent.
    assert_eq!(
        theme("DropshipRemasteredTheme=RedAlert\n"),
        Some(Theme::RedAlert)
    );
    // An old-style DropshipStyle type value does not hide the older look key.
    assert_eq!(
        theme("DropshipStyle=Remastered\nDropshipRemasteredTheme=RedAlert\n"),
        Some(Theme::RedAlert)
    );
    // In one section DropshipStyle wins over the older look key.
    assert_eq!(
        theme("DropshipStyle=WinterDepot\nDropshipRemasteredTheme=Hangar\n"),
        Some(Theme::WinterDepot)
    );
    // DropshipTheme is music only: it never picks the look, even when its
    // value is a look name or alias.
    assert_eq!(theme("DropshipTheme=RedAlert\n"), None);
    assert_eq!(theme("DropshipStyle=Auto\nDropshipTheme=RedAlert\n"), None);
    assert_eq!(
        theme("DropshipType=Modern\nDropshipStyle=Auto\nDropshipTheme=Grinder\n"),
        None
    );
    // No music theme set, or Auto: the screen opens with the edition's own
    // LOADING track. Any other value is the opening music, look name or not.
    assert_eq!(Theme::LOADING_MUSIC_THEME, "LOADING");
    for value in [None, Some(""), Some("auto"), Some("Default")] {
        assert_eq!(Theme::screen_music(value), "LOADING", "{value:?}");
    }
    assert_eq!(Theme::screen_music(Some("Grinder")), "Grinder");
    assert_eq!(Theme::screen_music(Some("RedAlert")), "RedAlert");
    // Every look round-trips its display spelling and names its side.
    assert_eq!(Theme::ALL.len(), 10);
    let mut seen = Vec::new();
    for t in Theme::ALL {
        assert!(!seen.contains(&t));
        seen.push(t);
        assert_eq!(Theme::from_ini_value(t.as_str()), t, "{t:?}");
    }
    let count = |side: &str| Theme::ALL.iter().filter(|t| t.side() == Some(side)).count();
    assert_eq!(count("Allied"), 2);
    assert_eq!(count("Soviet"), 3);
    assert_eq!(count("Yuri"), 3);
    assert_eq!(Theme::ALL.iter().filter(|t| t.side().is_none()).count(), 2);
    // Auto's side defaults: [Sides] 0 Allied, 1 Soviet, 2 Yuri.
    assert_eq!(Theme::for_side(Some(SideIdx(0))), Theme::Flightline);
    assert_eq!(Theme::for_side(Some(SideIdx(1))), Theme::RedAlert);
    assert_eq!(Theme::for_side(Some(SideIdx(2))), Theme::Dominion);
    assert_eq!(Theme::for_side(Some(SideIdx(3))), Theme::Flightline);
    assert_eq!(Theme::for_side(None), Theme::Flightline);
    // A mode layer overrides the mod's rules look choice.
    let mut layers = RulesLayerStack::new(IniFile::from_str(&format!(
        "{RULES}[General]\nDropshipType=Modern\nDropshipStyle=Flightline\n"
    )));
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[General]\nDropshipStyle=WinterDepot\n"),
    );
    let merged = RuleSet::from_rules_layers(&layers).unwrap();
    assert_eq!(
        merged.general.dropship_remastered_theme,
        Some(Theme::WinterDepot)
    );
    // Auto in an overriding layer hands the choice back to the side.
    let mut layers = RulesLayerStack::new(IniFile::from_str(&format!(
        "{RULES}[General]\nDropshipStyle=RedAlert\n"
    )));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nDropshipStyle=Auto\n"),
    );
    let merged = RuleSet::from_rules_layers(&layers).unwrap();
    assert_eq!(merged.general.dropship_remastered_theme, None);
    // A map layer can also pick a look over an Auto base.
    let mut layers = RulesLayerStack::new(IniFile::from_str(&format!(
        "{RULES}[General]\nDropshipType=Modern\n"
    )));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[General]\nDropshipStyle=Psi Grid\n"),
    );
    let merged = RuleSet::from_rules_layers(&layers).unwrap();
    assert_eq!(
        merged.general.dropship_remastered_theme,
        Some(Theme::PsiGrid)
    );
}

/// Two human players in a phase, the rules' wait keys from `general`.
fn phase_world(general: &str) -> (Simulation, RuleSet, InternedId, InternedId) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "{RULES}[Basic]\nStartingDropships=1\n[General]\n{general}"
    )))
    .unwrap();
    let mut sim = Simulation::with_seed(7);
    let one = sim.interner.intern("Americans");
    let two = sim.interner.intern("Second");
    for (index, house) in [one, two].into_iter().enumerate() {
        sim.houses.register(HouseState::new(
            house,
            index as i32,
            Some(one),
            true,
            1000,
            10,
        ));
    }
    let basic = parse_basic_section(&IniFile::from_str("[Basic]\nStartingDropships=1\n"));
    sim.read_map_dropship_loadouts(&basic, &rules);
    // Preserve the existing phase tests' 15-frame seconds at stored speed 4.
    sim.session.game_options_mut_for_test().game_speed = 4;
    sim.session.dropship_loadouts_mut().phase = Some(LoadoutPhase::default());
    (sim, rules, one, two)
}

#[test]
fn an_offline_match_runs_the_loadout_phase_too() {
    let (mut sim, _rules, one, two) = phase_world("");
    sim.session.dropship_loadouts_mut().phase = None;
    assert!(!sim.session.execution_topology().is_lockstep());
    assert!(sim.dropship_phase_pending_or_active());
    sim.begin_dropship_phase();
    assert!(sim.dropship_phase_active());
    assert_eq!(sim.dropship_players(), vec![one, two]);
}

/// Steps the phase `frames` times.
fn step(sim: &mut Simulation, rules: &RuleSet, frames: u32) {
    for _ in 0..frames {
        sim.step_dropship_phase(rules);
    }
}

fn choosing(sim: &Simulation, rules: &RuleSet) -> bool {
    matches!(
        sim.dropship_countdown(&rules.general),
        Some(LoadoutCountdown::Choosing(_))
    )
}

#[test]
fn offline_countdown_expires_at_the_stored_game_speed() {
    for (speed, rate) in [(0, 60), (2, 30), (4, 15), (6, 10)] {
        let (mut sim, rules, one, two) =
            phase_world("DropshipCountdown=5\nDropshipStartCountdown=0\n");
        sim.session.game_options_mut_for_test().game_speed = speed;
        assert!(sim.session.network_command_timing().is_none());
        assert_eq!(sim.dropship_frames_per_second(), rate);
        sim.commit_dropship_loadout(one, &[e1()], &rules);
        // Five real seconds of frames, each as long as the pacer makes it.
        let frames = 5000_u32.div_ceil(1000 / rate);
        step(&mut sim, &rules, frames - 1);
        assert!(choosing(&sim, &rules), "speed {speed} expired early");
        assert!(!sim.session.dropship_loadouts().has_committed(two));
        step(&mut sim, &rules, 1);
        assert!(!sim.dropship_phase_active(), "speed {speed} did not expire");
        assert_eq!(sim.session.dropship_loadouts().phase_length(), frames);
        assert!(sim.session.dropship_loadouts().has_committed(two));
    }
}

#[test]
fn cash_and_superweapon_timers_wait_for_the_battle() {
    let (mut sim, rules, one, two) = phase_world("DropshipCountdown=5\nDropshipStartCountdown=0\n");
    // As a derrick owned from the start arms its timer at load; the other
    // building has none.
    let owned = sim
        .spawn_object("E1", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let bare = sim
        .spawn_object("E1", "Americans", 12, 10, 0, &rules)
        .unwrap();
    let entities = &mut sim.substrate.entities;
    entities
        .produce_cash_mut(owned)
        .unwrap()
        .arm_for_test(0, 20);
    let untouched = entities.produce_cash_mut(bare).unwrap().timer();
    let super_type = sim.interner.intern("NukeSpecial");
    sim.super_weapons.ensure_house_instance(one, super_type, 0);
    for house in [one, two] {
        sim.commit_dropship_loadout(house, &[e1()], &rules);
    }
    step(&mut sim, &rules, 1);
    let phase = sim.session.dropship_loadouts().phase_length() as i32;
    assert!(phase > 0 && !sim.dropship_phase_active());
    let entities = &mut sim.substrate.entities;
    let cash = entities.produce_cash_mut(owned).unwrap().timer();
    assert_eq!((cash.start_frame(), cash.duration()), (phase, 20));
    assert_eq!(entities.produce_cash_mut(bare).unwrap().timer(), untouched);
    let charge = sim
        .super_weapons
        .instance_mut(&one, &super_type)
        .unwrap()
        .charge_start_tick();
    assert_eq!(charge, phase);
}

#[test]
fn a_speed_change_keeps_the_countdown_in_real_seconds() {
    let (mut sim, rules, _, _) = phase_world("DropshipCountdown=5\nDropshipStartCountdown=0\n");
    let left = |sim: &Simulation| sim.dropship_countdown(&rules.general);
    sim.session.game_options_mut_for_test().game_speed = 6;
    step(&mut sim, &rules, 25);
    assert_eq!(left(&sim), Some(LoadoutCountdown::Choosing(Some(2500))));
    sim.session.game_options_mut_for_test().game_speed = 0;
    assert_eq!(left(&sim), Some(LoadoutCountdown::Choosing(Some(2500))));
    step(&mut sim, &rules, 2500_u32.div_ceil(16) - 1);
    assert!(sim.dropship_phase_active());
    step(&mut sim, &rules, 1);
    assert!(!sim.dropship_phase_active());
}

#[test]
fn synchronized_network_rate_overrides_stored_game_speed() {
    let (mut sim, rules, one, _) = phase_world("DropshipCountdown=5\nDropshipStartCountdown=2\n");
    sim.session.game_options_mut_for_test().game_speed = 6;
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
    sim.session.install_network_timing(40);
    sim.session
        .install_network_command_timing(0, std::num::NonZeroU8::new(5).unwrap(), [0, 1]);
    sim.session.configure_sequenced_clock(45);
    assert_eq!(sim.dropship_frames_per_second(), 45);
    sim.commit_dropship_loadout(one, &[e1()], &rules);
    // 22 ms a frame: 228 frames of choosing, then 91 to the start.
    step(&mut sim, &rules, 227);
    assert!(choosing(&sim, &rules));
    step(&mut sim, &rules, 1);
    assert!(!choosing(&sim, &rules));
    step(&mut sim, &rules, 90);
    assert!(sim.dropship_phase_active());
    step(&mut sim, &rules, 1);
    assert!(!sim.dropship_phase_active());
    assert_eq!(sim.session.dropship_loadouts().phase_length(), 319);
}

#[test]
fn the_countdown_ends_the_wait_and_the_start_countdown_ends_the_phase() {
    let (mut sim, rules, one, two) =
        phase_world("DropshipCountdown=10\nDropshipStartCountdown=2\n");
    sim.commit_dropship_loadout(one, &[e1()], &rules);
    // A slow player's picks still count when they arrive before the end.
    step(&mut sim, &rules, 100);
    sim.commit_dropship_loadout(two, &[e1(), e1()], &rules);
    assert!(choosing(&sim, &rules));
    step(&mut sim, &rules, 1);
    assert_eq!(
        sim.dropship_countdown(&rules.general),
        Some(LoadoutCountdown::Starting(2000))
    );
    step(&mut sim, &rules, 30);
    assert!(
        sim.dropship_phase_active(),
        "two seconds of start countdown"
    );
    step(&mut sim, &rules, 1);
    assert!(!sim.dropship_phase_active());
    assert_eq!(sim.session.dropship_loadouts().phase_length(), 132);
    assert_eq!(
        sim.session.dropship_loadouts().loadout(two, 0),
        &[e1(), e1()]
    );
}

#[test]
fn the_countdowns_end_accepts_each_players_last_picks() {
    let (mut sim, rules, one, two) = phase_world("DropshipCountdown=5\nDropshipStartCountdown=0\n");
    sim.draft_dropship_slots(one, &[0, 255, 1], &rules);
    step(&mut sim, &rules, 76);
    assert!(!sim.dropship_phase_active());
    // The picks so far are bought; the player who chose nothing has none.
    let loadouts = sim.session.dropship_loadouts();
    assert_eq!(loadouts.loadout(one, 0), &[e1(), mtnk()]);
    assert_eq!(credit_income::available_money(&sim.houses, one), 100);
    assert!(loadouts.has_committed(two) && loadouts.loadout(two, 0).is_empty());
}

#[test]
fn all_waits_for_a_player_alone_and_never_for_an_idle_one_among_several() {
    let all = "DropshipWait=All\nDropshipCountdown=5\nDropshipStartCountdown=0\n";
    // Two players: the second never answers, and the countdown ends the wait.
    let (mut sim, rules, one, two) = phase_world(all);
    sim.commit_dropship_loadout(one, &[e1()], &rules);
    step(&mut sim, &rules, 75);
    assert!(choosing(&sim, &rules));
    step(&mut sim, &rules, 1);
    assert!(!sim.dropship_phase_active(), "an idle player holds no one");
    assert!(sim.session.dropship_loadouts().has_committed(two));

    // Alone, there is no limit.
    let (mut sim, rules, one, two) = phase_world(all);
    sim.houses.get_mut(&two).unwrap().mark_left_game();
    step(&mut sim, &rules, 10_000);
    assert_eq!(
        sim.dropship_countdown(&rules.general),
        Some(LoadoutCountdown::Choosing(None))
    );
    sim.commit_dropship_loadout(one, &[e1()], &rules);
    step(&mut sim, &rules, 1);
    assert!(!sim.dropship_phase_active());

    // A lost connection marks its House to die, which the House update does
    // not see before the battle.
    let (mut sim, rules, one, two) = phase_world("DropshipWait=All\nDropshipStartCountdown=0\n");
    sim.commit_dropship_loadout(one, &[e1()], &rules);
    assert!(sim.flag_house_to_die(two));
    assert_eq!(sim.dropship_players(), [one]);
    step(&mut sim, &rules, 1);
    assert!(
        !sim.dropship_phase_active(),
        "a lost player is not waited for"
    );
}

#[test]
fn a_player_who_leaves_or_loses_the_connection_is_confirmed_at_once() {
    for lost in [false, true] {
        let (mut sim, rules, one, two) =
            phase_world("DropshipCountdown=30\nDropshipStartCountdown=0\n");
        sim.draft_dropship_slots(two, &[0, 255, 1], &rules);
        step(&mut sim, &rules, 1);
        assert!(!sim.session.dropship_loadouts().has_committed(two));
        if lost {
            assert!(sim.flag_house_to_die(two));
        } else {
            sim.houses.get_mut(&two).unwrap().mark_left_game();
        }
        step(&mut sim, &rules, 1);
        // The picks so far are confirmed while the other still chooses.
        let loadouts = sim.session.dropship_loadouts();
        assert!(loadouts.has_committed(two) && !loadouts.has_committed(one));
        assert_eq!(loadouts.loadout(two, 0), &[e1(), mtnk()]);
        assert!(choosing(&sim, &rules));
        // Still listed. Only a House about to die gets no delivery.
        assert_eq!(sim.dropship_owners(), [one, two]);
        assert_eq!(sim.dropship_receivers().contains(&two), !lost);

        sim.commit_dropship_loadout(one, &[e1()], &rules);
        step(&mut sim, &rules, 1);
        assert!(!sim.dropship_phase_active());
        assert_eq!(
            sim.session.dropship_loadouts().loadout(two, 0),
            &[e1(), mtnk()]
        );
    }
}

/// What a game says for a player still choosing: the picks it last sent.
fn say_still_choosing(
    sim: &mut Simulation,
    rules: &RuleSet,
    sender: i8,
    house: InternedId,
    picks: &[u8],
) {
    let before = sim.dropship_picks(house);
    assert_eq!(
        send(sim, rules, sender, house, drafted(picks, picks)),
        Ok(())
    );
    assert_eq!(sim.dropship_picks(house), before, "it changes no pick");
}

/// So many frames of the phase take `seconds`.
fn frames(sim: &Simulation, seconds: u32) -> u32 {
    (seconds * 1000).div_ceil(1000 / sim.dropship_frames_per_second())
}

#[test]
fn a_player_who_dropped_out_does_not_hold_the_others_for_the_whole_countdown() {
    let general = "DropshipCountdown=120\nDropshipStartCountdown=0\n";
    let (mut sim, rules, one, two) = phase_world(general);
    sim.draft_dropship_slots(two, &[0, 255, 1], &rules);
    for _ in 0..4 {
        let wait = frames(&sim, 5);
        step(&mut sim, &rules, wait);
        say_still_choosing(&mut sim, &rules, 0, one, &[]);
        say_still_choosing(&mut sim, &rules, 1, two, &[0, 255, 1]);
    }
    // The second is not heard again, and the first is ready.
    sim.commit_dropship_loadout(one, &[e1()], &rules);
    let wait = frames(&sim, 30) - 1;
    step(&mut sim, &rules, wait);
    assert!(choosing(&sim, &rules));
    assert!(!sim.session.dropship_loadouts().has_committed(two));
    step(&mut sim, &rules, 1);
    assert!(!sim.dropship_phase_active());
    // The picks so far go into battle.
    let loadouts = sim.session.dropship_loadouts();
    assert_eq!(loadouts.loadout(two, 0), &[e1(), mtnk()]);
    assert_eq!(loadouts.choosing, []);
}

#[test]
fn a_player_who_still_chooses_or_is_back_in_time_is_waited_for() {
    let general = "DropshipCountdown=120\nDropshipStartCountdown=0\n";
    let (mut sim, rules, one, two) = phase_world(general);
    sim.commit_dropship_loadout(one, &[e1()], &rules);
    // Heard every five seconds, once only after 29, and then no more.
    for silence in [5, 5, 29, 5, 5] {
        let wait = frames(&sim, silence);
        step(&mut sim, &rules, wait);
        assert!(choosing(&sim, &rules));
        say_still_choosing(&mut sim, &rules, 1, two, &[]);
    }
    let wait = frames(&sim, 30) - 1;
    step(&mut sim, &rules, wait);
    assert!(choosing(&sim, &rules));
    step(&mut sim, &rules, 1);
    assert!(!sim.dropship_phase_active());
}

/// A player whose game has said nothing so far, as one still loading, counts
/// from the start of the phase.
#[test]
fn a_player_nobody_has_heard_yet_is_waited_for_as_long() {
    let general = "DropshipCountdown=120\nDropshipStartCountdown=0\n";
    for ready_at in [10, 50] {
        let (mut sim, rules, one, two) = phase_world(general);
        say_still_choosing(&mut sim, &rules, 0, one, &[]);
        let wait = frames(&sim, ready_at);
        step(&mut sim, &rules, wait);
        sim.commit_dropship_loadout(one, &[e1()], &rules);
        let left = frames(&sim, 30).saturating_sub(wait);
        if left > 0 {
            step(&mut sim, &rules, left - 1);
        }
        assert!(choosing(&sim, &rules), "ready after {ready_at} s");
        step(&mut sim, &rules, 1);
        assert!(!sim.dropship_phase_active(), "ready after {ready_at} s");
        assert_eq!(sim.session.dropship_loadouts().loadout(two, 0), []);
    }
}

/// A recording is refused where its checksums do not match, and one made
/// before games said that their player still chooses says so nowhere.
#[test]
fn the_checksum_is_as_it_was_until_a_game_says_that_its_player_chooses() {
    #[derive(Default)]
    struct Bytes(Vec<u8>);
    impl Hasher for Bytes {
        fn write(&mut self, bytes: &[u8]) {
            self.0.extend(bytes);
        }
        fn finish(&self) -> u64 {
            0
        }
    }
    let hashed = |sim: &Simulation| {
        let mut bytes = Bytes::default();
        sim.session.dropship_loadouts().hash(&mut bytes);
        bytes.0
    };
    let (mut sim, _, one, _) = phase_world("");
    let before = hashed(&sim);
    sim.session.dropship_loadouts_mut().still_choosing(one);
    // One entry and the length of its list, which an empty one leaves out.
    let entry = size_of::<(InternedId, u32)>();
    assert_eq!(hashed(&sim)[..before.len()], before);
    assert_eq!(
        hashed(&sim).len(),
        before.len() + size_of::<usize>() + entry
    );
}

/// Offline, in direct play and in older recordings no game says that its
/// player still chooses, and nobody else's silence means anything there.
#[test]
fn silence_means_nothing_where_no_game_says_that_its_player_chooses() {
    let general = "DropshipCountdown=120\nDropshipStartCountdown=0\n";
    let (mut sim, rules, one, two) = phase_world(general);
    for (base, picks) in [(&[][..], &[0][..]), (&[0], &[0, 1])] {
        assert_eq!(send(&mut sim, &rules, 1, two, drafted(base, picks)), Ok(()));
    }
    sim.commit_dropship_loadout(one, &[e1()], &rules);
    let wait = frames(&sim, 120) - 1;
    step(&mut sim, &rules, wait);
    assert!(choosing(&sim, &rules));
    step(&mut sim, &rules, 1);
    assert!(!sim.dropship_phase_active());

    // Nor does it while everybody still has their choice to make.
    let (mut sim, rules, one, _) = phase_world(general);
    say_still_choosing(&mut sim, &rules, 0, one, &[]);
    let wait = frames(&sim, 60);
    step(&mut sim, &rules, wait);
    assert!(choosing(&sim, &rules));
}

#[test]
fn one_teammate_who_still_chooses_is_enough_for_a_shared_house() {
    let general = "DropshipCountdown=120\nDropshipStartCountdown=0\n";
    let (mut sim, rules, one, two) = shared_world(general);
    assert_eq!(send(&mut sim, &rules, 0, one, drafted(&[], &[0])), Ok(()));
    assert_eq!(send(&mut sim, &rules, 2, two, continued(&[], &[])), Ok(()));
    // Player 0 is gone, player 1 is not.
    for _ in 0..12 {
        let wait = frames(&sim, 5);
        step(&mut sim, &rules, wait);
        say_still_choosing(&mut sim, &rules, 1, one, &[0]);
    }
    assert!(choosing(&sim, &rules));
    let loadouts = sim.session.dropship_loadouts();
    assert_eq!(loadouts.records_heard(0), 1);
    assert_eq!(loadouts.records_heard(1), 0, "such a draft is no change");
    let saved: crate::sim::scenario_session::ScenarioSession =
        save_codec::deserialize(&save_codec::serialize(&sim.session).unwrap()).unwrap();
    assert_eq!(saved.dropship_loadouts(), loadouts);
    let wait = frames(&sim, 30);
    step(&mut sim, &rules, wait);
    assert!(!sim.dropship_phase_active());
}

/// Players 0 and 1 share House one, player 2 has House two.
fn shared_world(general: &str) -> (Simulation, RuleSet, InternedId, InternedId) {
    let (mut sim, rules, one, two) = phase_world(general);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
    sim.session.install_network_timing(40);
    sim.session
        .install_network_command_timing(0, std::num::NonZeroU8::new(5).unwrap(), [0, 1, 2]);
    sim.session
        .install_shared_house_sources_for_test(vec![0, 0, 1], Some(0));
    (sim, rules, one, two)
}

/// `sender`'s command, as its record executes on every peer.
fn send(
    sim: &mut Simulation,
    rules: &RuleSet,
    sender: i8,
    house: InternedId,
    command: Command,
) -> Result<(), CommandRefusal> {
    let mut effects = crate::sim::world::FrameEffects::default();
    sim.apply_command_with_overlays(
        crate::sim::command::CommandSender::Player(Some(sender)),
        house,
        &command,
        rules,
        None,
        &mut effects,
    )
}

fn drafted(base: &[u8], picks: &[u8]) -> Command {
    Command::DropshipDraft {
        picks: picks.to_vec(),
        base: base.to_vec(),
    }
}

fn continued(base: &[u8], picks: &[u8]) -> Command {
    Command::DropshipLoadout {
        picks: picks.to_vec(),
        base: base.to_vec(),
    }
}

#[test]
fn teammates_who_choose_at_once_keep_each_others_units() {
    let (mut sim, rules, one, _) = shared_world("");
    let slots = |sim: &Simulation| {
        let draft = sim.dropship_picks(one);
        let ids: Vec<_> = draft
            .slots()
            .iter()
            .map(|slot| slot.as_ref().map(|ty| ty.id.clone()))
            .collect();
        (ids, draft.money())
    };
    let is = |ids: [Option<&str>; 5], money| (ids.map(|id| id.map(str::to_owned)).to_vec(), money);
    // Both buy into the first slot before they see each other's unit.
    let turn = |sim: &mut Simulation, sender, base: &[u8], picks: &[u8]| {
        assert_eq!(send(sim, &rules, sender, one, drafted(base, picks)), Ok(()));
    };
    turn(&mut sim, 0, &[], &[1]);
    turn(&mut sim, 1, &[], &[0]);
    assert_eq!(
        slots(&sim),
        is([Some("MTNK"), Some("E1"), None, None, None], 100)
    );
    // There is no money for a third; the units already there stay.
    turn(&mut sim, 0, &[1], &[1, 0]);
    assert_eq!(
        slots(&sim),
        is([Some("MTNK"), Some("E1"), None, None, None], 100)
    );
    // One sells the tank, so the rest move up; the other, who has not seen
    // it, moves the infantry to the last slot.
    turn(&mut sim, 1, &[1, 0], &[0]);
    turn(&mut sim, 0, &[1, 0], &[1, 255, 255, 255, 0]);
    assert_eq!(slots(&sim), is([Some("E1"), None, None, None, None], 800));
    // One moves it, the other sells it where they last saw it.
    turn(&mut sim, 0, &[0], &[255, 255, 0]);
    turn(&mut sim, 1, &[0], &[]);
    assert_eq!(slots(&sim), is([None; 5], 1000));
    assert_eq!(sim.session.dropship_loadouts().records_heard(0), 4);
    assert_eq!(sim.session.dropship_loadouts().records_heard(1), 3);
}

#[test]
fn a_change_made_without_seeing_a_teammates_loses_no_unit() {
    let ini = format!(
        "{RULES}[VehicleTypes]\n0=MTNK\n1=HTNK\n2=TNK2\n3=TNKA\n4=TNKB\n5=TNKC\n6=TNKD\n\
         [TNKA]\nCost=100\nTechLevel=1\nOwner=Americans\nSize=6\n\
         [TNKB]\nCost=300\nTechLevel=1\nOwner=Americans\n\
         [TNKC]\nCost=500\nTechLevel=1\nOwner=Americans\n\
         [TNKD]\nCost=900\nTechLevel=1\nOwner=Americans\n"
    );
    let rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
    let mut sim = Simulation::with_seed(7);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(house, 0, Some(house), true, 2000, 10));
    let basic = parse_basic_section(&IniFile::from_str("[Basic]\nStartingDropships=2\n"));
    sim.read_map_dropship_loadouts(&basic, &rules);
    let candidates = sim.dropship_candidates(&rules, house);
    let tank = |id: &str| ty(ObjectCategory::Vehicle, id);
    let pick = |letter: char| match letter {
        '.' => SlotPick::Empty,
        '0'..='9' => SlotPick::Initial(letter as u8 - b'0'),
        'e' => SlotPick::Bought(e1()),
        letter => SlotPick::Bought(tank(&format!("TNK{}", letter.to_ascii_uppercase()))),
    };
    let keys = sim.session.dropship_loadouts();
    // The House's picks after a change from `base` to `picks`, a letter for
    // each slot: `.` is empty, a digit an initial unit. Dropship 1 takes no
    // unit over size 3 when `limited`.
    let changed = |now: &str, base: &str, picks: &str, limited: bool| {
        let list = |text: &str| text.chars().map(pick).collect::<Vec<_>>();
        let mut draft = sim.dropship_draft(house);
        if limited {
            draft.limits[0] = 3;
        }
        for (slot, unit) in list(now).into_iter().enumerate() {
            let (ty, origin) = match unit {
                SlotPick::Bought(ty) => (ty, SlotOrigin::Bought),
                SlotPick::Initial(n) => (e1(), SlotOrigin::Initial(n)),
                _ => continue,
            };
            draft.restore(keys, &rules, slot, &ty, origin);
        }
        draft.apply_change(keys, &rules, &candidates, &list(base), &list(picks));
        let shown: String = draft
            .slot_picks()
            .iter()
            .map(|unit| match unit {
                SlotPick::Bought(ty) if *ty == e1() => 'e',
                SlotPick::Bought(ty) => ty.id.chars().last().unwrap().to_ascii_lowercase(),
                SlotPick::Initial(n) => char::from(b'0' + n),
                _ => '.',
            })
            .collect();
        let worth: i32 = draft.picks().map(|ty| draft.price(ty, &rules)).sum();
        assert_eq!(draft.money(), 2000 - worth, "{now} {base} {picks}");
        shown
    };
    let check = |now: &str, base: &str, picks: &str, result: &str| {
        let limited = now.len() > 5;
        let shown = changed(now, base, picks, limited);
        assert_eq!(shown.trim_end_matches('.'), result, "{now} {base} {picks}");
    };
    // An initial unit both sold is gone once; both swapped two.
    check("1", "01", "1", "1");
    check("10", "01", "10", "10");
    // Dropped on slot 0, a unit shifts the others down, but a teammate took
    // the last slot: the new one goes to dropship 2 and no other is lost.
    check("0123e", "0123", "b0123", "3012eb");
    // With dropship 2 full as well, only the new one is left out.
    check("0123eeeeee", "0123", "b0123", "3012eeeeee");
    // `a` is too big for dropship 1: moved to a slot that a teammate took,
    // it stays in dropship 2. A new one finds no room.
    check(".....a...e", ".....a", ".........a", ".....a...e");
    check(".....eeeee", ".....eeee", ".....eeeea", ".....eeeee");
    // A teammate spent the money: the unit that `d` would replace stays.
    check("ccbbe", "cebbe", "debbe", "ccbbe");
    // So does one that a teammate had shifted down.
    check("eccbb", "ccbb", "dcbb", "eccbb");
    // One unit that both sold is sold once, among others like it too.
    check("ee", "eee", "ee", "ee");
    check("eeb", "eeeeb", "eeb", "eeb");
    check("beee", "eee", "ee", "be.e");
    // `a` finds slot 6 taken, and dropship 1 cannot hold it: it keeps its
    // place, and `e`, moved there, stays in dropship 1.
    check("e....abbbb", "e....a", ".....ea", "e....abbbb");
}

#[test]
fn the_first_continue_locks_a_shared_loadout_with_every_teammates_units() {
    let (mut sim, rules, one, two) = shared_world("DropshipStartCountdown=0\n");
    assert_eq!(sim.house_player_count(one), 2);
    assert_eq!(send(&mut sim, &rules, 0, one, drafted(&[], &[0])), Ok(()));
    assert_eq!(
        send(&mut sim, &rules, 1, one, drafted(&[0], &[0, 1])),
        Ok(())
    );
    // Player 0 has not seen the tank yet, and changed nothing since.
    assert_eq!(
        send(&mut sim, &rules, 0, one, continued(&[0], &[0])),
        Ok(())
    );
    let loadouts = sim.session.dropship_loadouts();
    assert_eq!(loadouts.loadout(one, 0), &[e1(), mtnk()]);
    assert_eq!(loadouts.continued_senders().collect::<Vec<_>>(), [0]);
    assert_eq!(credit_income::available_money(&sim.houses, one), 100);
    for late in [continued(&[0, 1], &[1]), drafted(&[0, 1], &[1])] {
        assert_eq!(
            send(&mut sim, &rules, 1, one, late),
            Err(CommandRefusal::Other)
        );
    }
    assert_eq!(credit_income::available_money(&sim.houses, one), 100);
    step(&mut sim, &rules, 1);
    assert!(sim.dropship_phase_active(), "House two still chooses");
    assert_eq!(send(&mut sim, &rules, 2, two, continued(&[], &[])), Ok(()));
    step(&mut sim, &rules, 1);
    assert!(!sim.dropship_phase_active());
    assert_eq!(sim.session.dropship_loadouts().records_heard(0), 0);
}

#[test]
fn a_teammate_goes_on_choosing_until_the_last_of_them_is_gone() {
    for command in [Command::ExitMatch, Command::RemovePlayer { source: 0 }] {
        let (mut sim, rules, one, two) = shared_world("DropshipWait=All\n");
        assert_eq!(send(&mut sim, &rules, 0, one, drafted(&[], &[0])), Ok(()));
        let sender = if command == Command::ExitMatch { 0 } else { 1 };
        assert_eq!(send(&mut sim, &rules, 0, one, Command::Destruct), Ok(()));
        assert_eq!(send(&mut sim, &rules, sender, one, command), Ok(()));
        step(&mut sim, &rules, 1);
        assert_eq!(sim.dropship_players(), [one, two]);
        assert_eq!(sim.house_player_count(one), 1);
        assert!(!sim.session.dropship_loadouts().has_committed(one));
        assert!(matches!(
            sim.dropship_countdown(&rules.general),
            Some(LoadoutCountdown::Choosing(Some(_)))
        ));
        assert_eq!(
            send(&mut sim, &rules, 1, one, drafted(&[0], &[0, 1])),
            Ok(())
        );
        // The last one is lost too: the picks are confirmed at once.
        let lost = Command::RemovePlayer { source: 1 };
        assert_eq!(send(&mut sim, &rules, 2, two, lost), Ok(()));
        step(&mut sim, &rules, 1);
        let loadouts = sim.session.dropship_loadouts();
        assert_eq!(loadouts.loadout(one, 0), &[e1(), mtnk()]);
        assert!(sim.dropship_receivers() == [two]);
    }
}

#[test]
fn a_house_whose_player_left_dies_as_the_battle_starts() {
    let (mut sim, rules, one, two) = phase_world("DropshipCountdown=5\nDropshipStartCountdown=0\n");
    step(&mut sim, &rules, 60);
    let flag = |sim: &mut Simulation, frame| sim.houses.get_mut(&two).unwrap().flag_to_die(frame);
    assert!(flag(&mut sim, 60));
    sim.commit_dropship_loadout(one, &[], &rules);
    step(&mut sim, &rules, 1);
    assert!(!sim.dropship_phase_active());
    assert!(sim.houses.get_mut(&two).unwrap().take_due_to_die(61));
}

#[test]
fn partners_who_hold_two_starts_get_the_loadout_at_their_base() {
    let (mut sim, rules, one, two) = phase_world("");
    let slots = sim.session.start_slot_houses_mut_for_test();
    slots.extend([(0, one), (1, one), (2, two)]);
    let at = |index: u32, cell: u16| {
        let waypoint = crate::map::waypoints::Waypoint {
            index,
            rx: cell,
            ry: cell,
        };
        (index, waypoint)
    };
    sim.session
        .install_waypoints(&[at(0, 10), at(1, 40), at(2, 70)].into());
    assert_eq!(sim.dropship_start_cell(one), Some((10, 10)));
    let house = sim.houses.get_mut(&one).unwrap();
    house.set_base_center_for_test(Some((40, 40)));
    assert_eq!(sim.dropship_start_slot(one), Some(1));
    assert_eq!(sim.dropship_start_cell(one), Some((40, 40)));
    // Their yard moves the base centre before the later dropships land.
    sim.commit_dropship_loadout(one, &[e1()], &rules);
    let house = sim.houses.get_mut(&one).unwrap();
    house.set_base_center_for_test(None);
    assert_eq!(sim.dropship_start_cell(one), Some((40, 40)));
}

#[test]
fn a_defeated_player_neither_chooses_nor_gets_a_delivery() {
    let (mut sim, _, one, two) = phase_world("");
    assert_eq!(sim.dropship_players(), [one, two]);
    sim.houses
        .get_mut(&two)
        .unwrap()
        .set_is_defeated_for_test(true);
    assert_eq!(sim.dropship_players(), [one]);
}

#[test]
fn observer_houses_do_not_choose_a_loadout_or_hold_the_phase() {
    let (mut sim, rules, one, two) =
        phase_world("DropshipCountdown=10\nDropshipStartCountdown=0\n");
    sim.session.install_observer_houses_for_test(vec![two]);
    assert_eq!(sim.dropship_players(), vec![one]);
    // Only the playing house commits; the observer never gets a record and
    // the phase closes as soon as the playing house is ready.
    sim.commit_dropship_loadout(one, &[e1()], &rules);
    sim.step_dropship_phase(&rules);
    assert!(!sim.dropship_phase_active());
    assert_eq!(sim.session.dropship_loadouts().phase_length(), 1);
    assert_eq!(sim.session.dropship_loadouts().loadout(one, 0), &[e1()]);
    assert!(!sim.session.dropship_loadouts().has_committed(two));

    // A lineup of observer Houses alone has no loadout players.
    let (mut sim, _rules, one, two) =
        phase_world("DropshipCountdown=10\nDropshipStartCountdown=0\n");
    sim.session.install_observer_houses_for_test(vec![one, two]);
    assert!(sim.dropship_players().is_empty());
}

#[test]
fn general_and_country_unit_lists_replace_the_basic_list() {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "{RULES}[General]
DropshipAllowableUnits=MTNK
         [Americans]
DropshipAllowableUnits=E1
DropshipAllowableUnitMaximums=1
"
    )))
    .unwrap();
    assert!(!rules.phobos(), "VERA keys leave Phobos off");
    let mut sim = Simulation::with_seed(7);
    let one = sim.interner.intern("Americans");
    let two = sim.interner.intern("Second");
    for (index, house) in [one, two].into_iter().enumerate() {
        sim.houses.register(HouseState::new(
            house,
            index as i32,
            Some(one),
            true,
            1000,
            10,
        ));
    }
    let basic = parse_basic_section(&IniFile::from_str(
        "[Basic]
StartingDropships=1
AllowableUnits=E1,MTNK
",
    ));
    let keys = DropshipLoadouts::from_basic(&basic, &rules, &[(one, "Americans"), (two, "Other")]);
    sim.session.dropship_loadouts_mut().clone_from(&keys);
    assert_eq!(sim.dropship_candidates(&rules, one), [e1()]);
    assert_eq!(sim.dropship_candidates(&rules, two), [mtnk()]);
    // The country's maximum of one E1 is its own.
    assert_eq!(sim.commit_dropship_loadout(one, &[e1(), e1()], &rules), 1);
}

#[test]
fn side_unit_lists_apply_to_their_sides_and_a_country_can_override() {
    let with_sides = format!(
        "{RULES}[Sides]
GDI=Americans
Nod=Russians
[Allied]
DropshipAllowableUnits=E1,MTNK
DropshipAllowableUnitMaximums=1,2
[Soviet]
DropshipAllowableUnits=HTNK
DropshipAllowableUnitMaximums=1
[General]
DropshipAllowableUnits=MTNK
"
    );
    let rules = RuleSet::from_ini(&IniFile::from_str(&with_sides)).unwrap();
    assert!(!rules.phobos(), "VERA side keys leave Phobos off");
    let mut sim = Simulation::with_seed(7);
    let american = sim.interner.intern("Americans");
    let russian = sim.interner.intern("Russians");
    for (index, house) in [american, russian].into_iter().enumerate() {
        sim.houses.register(HouseState::new(
            house,
            index as i32,
            Some(house),
            true,
            6000,
            10,
        ));
    }
    let basic = parse_basic_section(&IniFile::from_str("[Basic]\nStartingDropships=1\n"));
    let keys = DropshipLoadouts::from_basic(
        &basic,
        &rules,
        &[(american, "Americans"), (russian, "Russians")],
    );
    sim.session.dropship_loadouts_mut().clone_from(&keys);
    let htnk = ty(ObjectCategory::Vehicle, "HTNK");
    // The Allied and Soviet side lists replace [General] for their countries.
    assert_eq!(sim.dropship_candidates(&rules, american), [e1(), mtnk()]);
    assert_eq!(sim.dropship_candidates(&rules, russian), [htnk.clone()]);
    // Side maximums apply too: one E1 and two MTNK at most.
    assert_eq!(
        sim.commit_dropship_loadout(american, &[e1(), e1(), mtnk()], &rules),
        2
    );

    // A country's own list overrides its side's list.
    let with_country = format!(
        "{RULES}[Sides]
GDI=Americans
Nod=Russians
[Allied]
DropshipAllowableUnits=MTNK
[Soviet]
DropshipAllowableUnits=HTNK
[Americans]
DropshipAllowableUnits=E1
"
    );
    let rules = RuleSet::from_ini(&IniFile::from_str(&with_country)).unwrap();
    let keys = DropshipLoadouts::from_basic(
        &basic,
        &rules,
        &[(american, "Americans"), (russian, "Russians")],
    );
    sim.session.dropship_loadouts_mut().clone_from(&keys);
    assert_eq!(sim.dropship_candidates(&rules, american), [e1()]);
    assert_eq!(sim.dropship_candidates(&rules, russian), [htnk]);
}

#[test]
fn fixed_units_stay_and_initial_units_are_free_until_sold() {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "{RULES}[General]\nDropship1FixedUnits=MTNK\nDropship1InitialUnits=E1\n"
    )))
    .unwrap();
    let mut sim = Simulation::with_seed(7);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(house, 0, Some(house), true, 1000, 10));
    let basic = parse_basic_section(&IniFile::from_str("[Basic]\nStartingDropships=1\n"));
    let keys = DropshipLoadouts::from_basic(&basic, &rules, &[(house, "Americans")]);
    sim.session.dropship_loadouts_mut().clone_from(&keys);
    let keys = sim.session().dropship_loadouts();
    let mut draft = sim.dropship_draft(house);
    assert_eq!(draft.picks().cloned().collect::<Vec<_>>(), [mtnk(), e1()]);
    assert_eq!(draft.money(), 1000, "pre-placed units are free");
    assert!(!draft.remove(keys, &rules, 0), "a fixed unit is never sold");
    assert!(draft.lift(keys, &rules, 0).is_none(), "nor moved");
    // Selling the initial E1 pays its price back; buying it again costs it.
    assert!(draft.remove(keys, &rules, 1));
    assert_eq!(draft.money(), 1200);
    assert!(draft.add(keys, &rules, &e1()));
    let picks = draft.slot_picks();
    assert_eq!(picks[0], SlotPick::Fixed);
    assert_eq!(sim.commit_dropship_slots(house, &picks, &rules), 2);
    assert_eq!(
        sim.session().dropship_loadouts().loadout(house, 0),
        &[mtnk(), e1()]
    );
    assert_eq!(credit_income::available_money(&sim.houses, house), 1000);
}

#[test]
fn excess_initial_units_do_not_displace_the_next_ships_cargo() {
    let preset = ["E1"; 54].join(",");
    let (mut sim, rules, house) = world(
        &format!(
            "StartingDropships=2\n[General]\nDropship1InitialUnits={preset}\nDropship2InitialUnits=MTNK\n"
        ),
        0,
    );
    let draft = sim.dropship_draft(house);
    let picks = decode_slot_picks(&[200, 201, 202, 203, 204, 205], &[]);
    assert_eq!(&draft.slot_picks()[..6], picks.as_slice());
    assert_eq!(sim.commit_dropship_slots(house, &picks, &rules), 6);
    assert_eq!(sim.session.dropship_loadouts().loadout(house, 1), &[mtnk()]);
    assert_eq!(credit_income::available_money(&sim.houses, house), 0);
}

#[test]
fn a_record_cannot_pass_a_maximum_and_no_budget_overflows() {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "{RULES}[Basic]\nStartingDropships=1\n[General]\nDropshipMoney=2147483647\n\
         DropshipAllowableUnits=E1\nDropshipAllowableUnitMaximums=2\n\
         Dropship1InitialUnits=E1\n"
    )))
    .unwrap();
    let mut sim = Simulation::with_seed(7);
    let one = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(one, 0, Some(one), true, 1000, 10));
    let basic = parse_basic_section(&IniFile::from_str("[Basic]\nStartingDropships=1\n"));
    sim.read_map_dropship_loadouts(&basic, &rules);
    let candidates = sim.dropship_candidates(&rules, one);
    let bought = || SlotPick::Bought(e1());
    // The initial unit, named after the bought ones, still counts first.
    let slots = [bought(), bought(), SlotPick::Initial(0)];
    let loadouts = sim.session.dropship_loadouts();
    let draft = loadouts.rebuild(&sim.houses, one, &slots, &candidates, &rules);
    assert_eq!(
        draft.slot_picks()[..3],
        [bought(), SlotPick::Empty, SlotPick::Initial(0)]
    );
    // Selling the initial unit of an "unlimited" budget refunds it.
    let sold = loadouts.rebuild(&sim.houses, one, &[], &candidates, &rules);
    assert!(sold.money() > draft.money());
}

#[test]
fn a_carriers_size_limit_keeps_large_units_out_of_its_dropship() {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "{}[AircraftTypes]
0=ORCA
[ORCA]
Cost=1
SizeLimit=2
         [General]
DropshipCarriers=ORCA
DropshipCarrierSizeLimit=0
",
        RULES.replace(
            "[MTNK]
",
            "[MTNK]
Size=6
"
        )
    )))
    .unwrap();
    let mut sim = Simulation::with_seed(7);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(house, 0, Some(house), true, 5000, 10));
    let basic = parse_basic_section(&IniFile::from_str(
        "[Basic]
StartingDropships=2
",
    ));
    let keys = DropshipLoadouts::from_basic(&basic, &rules, &[(house, "Americans")]);
    assert_eq!(keys.carrier(house, 0), Some("ORCA"));
    assert_eq!(keys.carrier(house, 1), None);
    sim.session.dropship_loadouts_mut().clone_from(&keys);
    let keys = sim.session().dropship_loadouts();
    let mut draft = sim.dropship_draft(house);
    // ORCA's SizeLimit=2 (limit 0 takes the carrier's) keeps the tank out of
    // dropship 1; it goes to dropship 2, which has no limit.
    assert!(draft.add(keys, &rules, &mtnk()));
    assert!(draft.slots()[..5].iter().all(Option::is_none));
    assert_eq!(draft.slots()[5].as_ref(), Some(&mtnk()));
    assert!(!draft.drop_from_list(keys, &rules, 0, &mtnk()));
    assert!(draft.drop_from_list(keys, &rules, 0, &e1()));
}

#[test]
fn a_fourth_dropship_is_an_ordinary_team_and_off_maps_never_deliver() {
    let (mut sim, rules, house) = world("StartingDropships=3\nDropshipLoadout.Money=99999\n", 0);
    assert_eq!(
        sim.commit_dropship_loadout(house, &vec![e1(); 15], &rules),
        15
    );
    for _ in 0..3 {
        assert!(matches!(
            sim.session_dropship_take_next(house),
            DropshipDelivery::Cargo(_)
        ));
    }
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Ordinary
    );
    let (mut sim, _, house) = world("", 0);
    assert_eq!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Ordinary
    );
}

#[test]
fn a_save_in_the_middle_of_a_loadout_keeps_it_and_the_hash_sees_it() {
    let (mut sim, rules, house) = world("StartingDropships=2\nDropshipLoadout.Money=5000\n", 0);
    let before = sim.state_hash();
    assert_eq!(
        sim.commit_dropship_loadout(house, &vec![mtnk(); 6], &rules),
        6
    );
    assert_ne!(sim.state_hash(), before);
    assert!(matches!(
        sim.session_dropship_take_next(house),
        DropshipDelivery::Cargo(_)
    ));
    let session: crate::sim::scenario_session::ScenarioSession =
        save_codec::deserialize(&save_codec::serialize(&sim.session).unwrap()).unwrap();
    let mut loaded = session.dropship_loadouts().clone();
    assert_eq!(&loaded, sim.session.dropship_loadouts());
    assert_eq!(
        loaded.take_next(house),
        DropshipDelivery::Cargo(vec![mtnk()])
    );
    // Tiberian Sun tests CurrentDropship < 3, not StartingDropships.
    assert_eq!(loaded.take_next(house), DropshipDelivery::Empty);
}

impl Simulation {
    fn session_dropship_take_next(&mut self, house: InternedId) -> DropshipDelivery {
        self.session.dropship_loadouts_mut().take_next(house)
    }
}

#[test]
fn free_loadouts_keep_zero_prices_through_purchases_refunds_and_saves() {
    for key in ["DropshipLoadout.CostMultiplier", "[General]\nDropshipCostMultiplier"] {
        for value in ["0", "-1"] {
            let (sim, rules, house) = world(&format!("StartingDropships=1\n{key}={value}\n"), 0);
            let keys = sim.session.dropship_loadouts();
            assert_eq!(keys.price(house, &e1(), &rules), 0);
            let saved: DropshipLoadouts =
                save_codec::deserialize(&save_codec::serialize(keys).unwrap()).unwrap();
            assert_eq!(saved.price(house, &e1(), &rules), 0);
            let mut draft = saved.draft(&sim.houses, house);
            assert!(draft.add(&saved, &rules, &e1()));
            assert_eq!(draft.money(), 0);
            assert!(draft.remove(&saved, &rules, 0));
            assert_eq!(draft.money(), 0);
        }
    }
}

#[test]
fn phobos_keys_turn_phobos_on_override_dropships_and_scale_prices() {
    let (sim, rules, house) = world(
        "StartingDropships=1\nDropshipLoadout.StartingDropships=2\nDropshipLoadout.Money=1000\n\
         DropshipLoadout.CostMultiplier=1.25\n",
        0,
    );
    assert!(rules.phobos(), "a DropshipLoadout key turns Phobos on");
    let keys = sim.session.dropship_loadouts().clone();
    assert_eq!(keys.starting_dropships(), 2);
    assert_eq!(keys.price(house, &e1(), &rules), 250);
    let mut draft = sim.dropship_draft(house);
    assert!(draft.add(&keys, &rules, &mtnk()), "875 of 1000");
    assert!(!draft.add(&keys, &rules, &e1()), "125 left, a GI costs 250");
    // Without a Phobos key the native key decides and prices stay raw.
    let (sim, rules, _) = world("StartingDropships=1\n", 0);
    assert!(!rules.phobos());
    assert_eq!(
        sim.session.dropship_loadouts().price(house, &e1(), &rules),
        200
    );
}

/// Two peers fed the same two players' loadout events, in either arrival
/// order of the lockstep batch, hold the same loadouts and state hash.
#[test]
fn two_peers_applying_the_same_events_stay_in_sync() {
    let peer = || {
        let (mut sim, rules, us) = world("StartingDropships=1\nDropshipLoadout.Money=2000\n", 0);
        let them = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(them, 1, Some(them), true, 0, 10));
        (sim, rules, us, them)
    };
    let apply = |sim: &mut Simulation, rules: &RuleSet, house: InternedId, picks: Vec<u8>| {
        let mut effects = crate::sim::world::FrameEffects::default();
        sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            house,
            &Command::DropshipLoadout {
                picks,
                base: Vec::new(),
            },
            rules,
            None,
            &mut effects,
        )
    };
    let (mut a, rules, us, them) = peer();
    let (mut b, _, _, _) = peer();
    a.begin_dropship_phase();
    b.begin_dropship_phase();
    assert_eq!(apply(&mut a, &rules, us, vec![0, 1]), Ok(()));
    assert_eq!(apply(&mut a, &rules, them, vec![0]), Ok(()));
    assert_eq!(apply(&mut b, &rules, them, vec![0]), Ok(()));
    assert_eq!(apply(&mut b, &rules, us, vec![0, 1]), Ok(()));
    assert_eq!(a.session.dropship_loadouts(), b.session.dropship_loadouts());
    assert_eq!(
        a.session.dropship_loadouts().loadout(us, 0),
        &[e1(), mtnk()]
    );
    assert_eq!(
        a.session.dropship_loadouts().loadout(them, 0),
        &[ty(ObjectCategory::Vehicle, "HTNK")]
    );
    assert_eq!(a.state_hash(), b.state_hash());
}

/// Phobos HouseType keys: a country's own budget and multiplier beat
/// `[Basic]`'s, and `AddUnusedMoneyToPlayer` hands the rest of the budget to
/// the House on accept.
#[test]
fn a_countrys_phobos_keys_override_basic_and_unused_budget_is_paid_out() {
    let (mut sim, rules, house) = world(
        "StartingDropships=1\nDropshipLoadout.Money=9000\n\
         [Americans]\nSide=GDI\nDropshipLoadout.Money=1000\n\
         DropshipLoadout.CostMultiplier=0.5\nDropshipLoadout.AddUnusedMoneyToPlayer=yes\n",
        50,
    );
    assert_eq!(
        sim.session.dropship_loadouts().price(house, &e1(), &rules),
        100
    );
    let draft = sim.dropship_draft(house);
    assert_eq!(draft.money(), 1000, "the country's budget, not [Basic]'s");
    assert_eq!(sim.commit_dropship_loadout(house, &[mtnk()], &rules), 1);
    // 1000 - 350 for the half-price Grizzly goes to the House's 50.
    assert_eq!(credit_income::available_money(&sim.houses, house), 700);
}

/// A 0x39 draft keeps a player's picks so far, which observers see: it moves
/// no money and accepts no loadout. Every peer and a save hold it. The
/// accepted picks replace it, and the closing phase drops them all.
#[test]
fn drafts_keep_each_players_picks_until_the_phase_closes() {
    let (mut sim, rules, one, two) =
        phase_world("DropshipCountdown=10\nDropshipStartCountdown=0\n");
    let draft = |sim: &mut Simulation, house: InternedId, picks: &[u8]| {
        let record = sim
            .encode_dropship_draft_record(house, picks, &[])
            .expect("an encodable draft");
        assert_eq!(
            record.opcode(),
            crate::sim::command::VERA_DROPSHIP_DRAFT_OPCODE
        );
        let decoded = crate::sim::command::DropshipLoadoutRecord::decode_draft(&record).unwrap();
        assert!(crate::sim::command::DropshipLoadoutRecord::decode(&record).is_none());
        let mut effects = crate::sim::world::FrameEffects::default();
        sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            house,
            &Command::DropshipDraft {
                picks: decoded.picks,
                base: decoded.base,
            },
            &rules,
            None,
            &mut effects,
        )
    };
    let hash = sim.state_hash();
    assert_eq!(draft(&mut sim, one, &[0, 255, 1]), Ok(()));
    let shown = sim.dropship_picks(one);
    assert_eq!(shown.slots()[..3], [Some(e1()), None, Some(mtnk())]);
    assert_eq!(shown.money(), 100);
    assert_eq!(credit_income::available_money(&sim.houses, one), 1000);
    assert!(!sim.session.dropship_loadouts().has_committed(one));
    assert_ne!(sim.state_hash(), hash, "the countdown's end reads it");
    let saved: crate::sim::scenario_session::ScenarioSession =
        save_codec::deserialize(&save_codec::serialize(&sim.session).unwrap()).unwrap();
    assert_eq!(saved.dropship_loadouts(), sim.session.dropship_loadouts());
    // A player who sent nothing has the fresh draft.
    assert_eq!(sim.dropship_picks(two), sim.dropship_draft(two));

    // The accepted picks replace the draft, with the money left then.
    sim.commit_dropship_loadout(one, &[mtnk()], &rules);
    let shown = sim.dropship_picks(one);
    assert_eq!(shown.slots()[0], Some(mtnk()));
    assert_eq!(shown.money(), 300);
    assert_eq!(
        draft(&mut sim, one, &[0]),
        Err(CommandRefusal::Other),
        "a ready player sends no more drafts"
    );

    sim.commit_dropship_loadout(two, &[], &rules);
    sim.step_dropship_phase(&rules);
    assert!(!sim.dropship_phase_active());
    assert!(sim.session.dropship_loadouts().sent_draft(one).is_none());
    assert_eq!(
        draft(&mut sim, two, &[0]),
        Err(CommandRefusal::Other),
        "no drafts once the phase is over"
    );
}

#[test]
fn the_delivery_key_reads_each_mode_and_unknown_values_as_the_default() {
    use DropshipDeliveryMode as Mode;
    for (value, mode) in [
        ("Default", Mode::Default),
        ("trigger", Mode::Trigger),
        ("Triggers", Mode::Trigger),
        ("Paradrop", Mode::Paradrop),
        ("CHRONO", Mode::Chrono),
        ("Chronosphere", Mode::Chrono),
        ("Train", Mode::Default),
    ] {
        let ini = format!("{RULES}[General]\nDropshipDelivery={value}\n");
        let rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
        assert_eq!(rules.general.dropship_delivery, mode, "{value}");
    }
    let rules = RuleSet::from_ini(&IniFile::from_str(RULES)).unwrap();
    assert_eq!(rules.general.dropship_delivery, Mode::Default);
}

#[test]
fn ships_are_not_offered_when_the_loadout_lands_at_the_start() {
    // `Default` without a dropship team is the engine's own dropship.
    for (delivery, offered) in [
        ("Trigger", true),
        ("Default", false),
        ("Paradrop", false),
        ("Chrono", false),
    ] {
        let ini = format!("{RULES}[General]\nDropshipDelivery={delivery}\n")
            .replace("[MTNK]\n", "[MTNK]\nNaval=yes\n");
        let rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
        let (sim, _, house) = world("StartingDropships=1\n", 1000);
        let candidates = sim.dropship_candidates(&rules, house);
        assert!(candidates.contains(&e1()), "{delivery}");
        assert_eq!(candidates.contains(&mtnk()), offered, "{delivery}");
    }
}

/// Game Options' Dropships box gives two dropships only where a mod, a mode
/// and a map set no count: a map with its own dropship team and triggers must
/// not sell more units than it brings.
#[test]
fn the_dropships_box_yields_to_every_count_a_mod_a_mode_or_a_map_sets() {
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    let count = |on: bool, root: &str, mode: &str, map: &str| {
        let mut personal = crate::rules::personal_rules::PersonalRules::default();
        personal.set_dropship_loadout(on);
        let root = IniFile::from_str(&format!("{RULES}{root}"));
        let mut layers = RulesLayerStack::new(personal.scenario_root(&root).into_owned());
        let map = IniFile::from_str(map);
        layers.push(RulesLayerKind::GameMode, IniFile::from_str(mode));
        layers.push(RulesLayerKind::Scenario, map.clone());
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        DropshipLoadouts::from_basic(&parse_basic_section(&map), &rules, &[]).starting_dropships()
    };
    assert_eq!(count(false, "", "", ""), 0);
    assert_eq!(count(true, "", "", ""), 2);
    assert_eq!(count(true, "", "", "[Basic]\nName=Plain\n"), 2);
    for ships in [0, 1, 3] {
        let general = format!("[General]\nDropshipCount={ships}\n");
        assert_eq!(count(true, &general, "", ""), ships, "a mod's");
        assert_eq!(count(true, "", &general, ""), ships, "a mode's");
        assert_eq!(count(true, "", "", &general), ships, "a map's");
        for key in ["StartingDropships", "DropshipLoadout.StartingDropships"] {
            let basic = format!("[Basic]\n{key}={ships}\n");
            assert_eq!(count(true, "", "", &basic), ships, "a map's {key}");
        }
    }
}
