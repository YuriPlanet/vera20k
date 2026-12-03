//! Ares `Type=EMPulse` through the ordered Rules reader, the launch command
//! and the cannons' Missile mission, and the `Type=DropPod` readers.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::superweapon_type::SuperWeaponKind;

const RULES: &str = "\
[SuperWeaponTypes]
0=Pulse
1=Volley
[Pulse]
Type=EMPulse
RechargeTime=1
IsPowered=no
SW.MaxCount=2
EMPulse.PulseDelay=7
EMPulse.PulseBall=BALL
[Volley]
Type=EMPulse
RechargeTime=1
IsPowered=no
EMPulse.Cannons=GUN,NOSUCHTYPE
[BuildingTypes]
0=CANNON
1=GUN
2=DEPOT
[CANNON]
Strength=500
EMPulseCannon=yes
SuperWeapon=Pulse
Primary=PulseGun
[GUN]
Strength=500
Primary=GunShot
[DEPOT]
Strength=500
SuperWeapon=Pulse
[PulseGun]
Damage=50
Range=10
Speed=40
Projectile=PulseShell
Warhead=PulseWH
Report=PulseSound
[PulseShell]
Arcing=yes
[GunShot]
Damage=50
Range=10
Speed=40
Projectile=GunShell
Warhead=PulseWH
[GunShell]
Speed=40
[Warheads]
0=PulseWH
[PulseWH]
CellSpread=2
PercentAtMax=1
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[Animations]
0=BALL
1=PULSBALL
";
const ART: &str = "[CANNON]\nFoundation=1x1\n[GUN]\nFoundation=1x1\n[DEPOT]\nFoundation=1x1\n\
    [BALL]\n[PULSBALL]\n";

fn rules(extra: &str) -> RuleSet {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(RULES);
    ini.merge(&IniFile::from_str(extra));
    let art = IniFile::from_str(ART);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

/// SW_EMPulse's Initialize (10071440) and LoadFromINI (10071510): MaxCount
/// 1 and ranges (0, -1) until read, PulseDelay 32, Find-only references
/// (an unknown cannon name is skipped), and Action none under TargetSelf.
#[test]
fn ares_emp_pulse_reads_its_handler_keys() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("[Volley]\nEMPulse.TargetSelf=yes\nEMPulse.PulseBall=NOSUCHANIM\n");
    let pulse = rules.super_weapon("Pulse").unwrap();
    assert_eq!(pulse.kind, SuperWeaponKind::EMPulse);
    assert_eq!(pulse.action.as_deref(), Some("Attack"));
    let launch = rules.super_weapon_metadata("Pulse").unwrap().launch();
    let emp = launch.emp_pulse();
    assert_eq!(
        (emp.max_count, emp.pulse_delay, emp.pulse_ball.clone()),
        (2, 7, Some(Some("BALL".to_owned())))
    );
    let volley = rules.super_weapon_metadata("Volley").unwrap();
    let emp = volley.launch().emp_pulse();
    assert_eq!(
        (emp.max_count, emp.pulse_delay, emp.pulse_ball.clone()),
        (1, 32, None)
    );
    assert_eq!(emp.cannons, ["GUN"]);
    assert!(emp.target_self);
    assert_eq!(volley.targeting().range(), (0.0, -1.0));
    assert!(rules.super_weapon("Volley").unwrap().action.is_none());
}
