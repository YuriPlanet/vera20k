//! Ares 3.0 SideExt values through the retained production Rules owner.
//!
//! `SideExt::initialize @ 0x1002E190` defaults and the reader prefix
//! `0x1002E450..0x1002EA4C` are bounded in
//! `tools/rules_oracle/ares_side_sidebar.py`; these tests exercise the same
//! projection the gameplay consumers read.

use super::*;

const TYPES: &str = "\
[InfantryTypes]\n\
0=ACREW\n1=SCREW\n2=TCREW\n3=ENG\n4=TECH\n5=ADIS\n6=SDIS\n7=TDIS\n8=APD\n\
9=CREWX\n10=ENGX\n11=TECHX\n12=DISGX\n\
[VehicleTypes]\n0=UNITX\n\
[AircraftTypes]\n0=PDPLANE\n1=PLANEX\n\
[BuildingTypes]\n0=ABLD\n1=SBLD\n2=TBLD\n3=BLDA\n4=BLDB\n\
[Animations]\n0=ANIMX\n";

const GENERAL: &str = "\
[General]\n\
AlliedCrew=ACREW\nSovietCrew=SCREW\nThirdCrew=TCREW\n\
Engineer=ENG\nTechnician=TECH\n\
AlliedDisguise=ADIS\nSovietDisguise=SDIS\nThirdDisguise=TDIS\n\
AlliedSurvivorDivisor=100\nSovietSurvivorDivisor=200\nThirdSurvivorDivisor=300\n\
AlliedBaseDefenseCounts=1,2,3\nSovietBaseDefenseCounts=4,5,6\nThirdBaseDefenseCounts=7,8,9\n\
AllyParaDropInf=APD\nAllyParaDropNum=3\n\
SovParaDropInf=APD\nSovParaDropNum=2\nYuriParaDropInf=APD\nYuriParaDropNum=1\n";

/// The score shells read SideExt through the live process owner, which holds
/// it once a scenario's Rules passes have run.
fn process_owner(ini: &str) -> crate::rules::process_owner::NativeRulesProcessOwner {
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str(ini),
        None,
        IniFile::empty(),
        Default::default(),
        Default::default(),
    )
    .expect("side score cold start");
    owner
        .load_scenario(
            NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::empty(),
        )
        .expect("side score scenario rules");
    owner
}

#[test]
fn ares_side_score_files_follow_the_side_buffers_the_hooks_copy() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let owner = process_owner(&format!(
        "{TYPES}{GENERAL}\
         [Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourth=x\n\
         [Fourth]\n\
         MultiplayerScore.Bars=MyBars~~.pcx\n\
         MultiplayerScore.Palette=\n"
    ));
    // Side 0 keeps `SideExt::initialize`'s Allied row: the hooks copy these
    // buffers over gamemd's own, so a fourth side takes the Yuri row it is
    // initialized with, not the stock fallback.
    assert_eq!(
        owner.side_score_art(0).campaign_background,
        Some("ASCRBKMD.SHP")
    );
    let fourth = owner.side_score_art(3);
    assert_eq!(fourth.campaign_background, Some("SYCRBKMD.SHP"));
    assert_eq!(fourth.multiplayer_bars, Some("MyBars~~.pcx"));
    // An empty value retains the initialized name (AresFixedString read).
    assert_eq!(fourth.multiplayer_palette, Some("MPYSCRN.PAL"));
    // No SideExt: every name keeps its caller's fixed table.
    assert_eq!(owner.side_score_art(9), Default::default());
    assert_eq!(owner.side_score_art(-1), Default::default());
}
