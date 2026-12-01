//! Ares 3.0 gameplay bugfixes (`ares-src/src/Misc/Bugfixes.cpp`) through the
//! production owners; each test names its hook. The owners' own test modules
//! hold the fixes that need their private state.

use crate::rules::ruleset::RuleSet;

const RULES: &str = "\
[General]
AnimToInfantry=GI
Engineer=ENGI
[InfantryTypes]
0=GI
1=ENGI
2=CLEG
[VehicleTypes]
0=TANK
1=SIMPLE
[AircraftTypes]
0=JET
[BuildingTypes]
0=SHED
1=COIL
2=CLKB
[Warheads]
0=AP
1=HE
[Animations]
0=EXPA
1=EXPB
[GI]
Strength=100
Speed=4
Deployer=yes
UndeployDelay=0
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[ENGI]
Strength=75
Speed=4
Engineer=yes
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[CLEG]
Strength=125
Speed=4
Teleporter=yes
Locomotor={4A582747-9839-11D1-B709-00A024DDAFD1}
[TANK]
Strength=400
Speed=4
ROT=5
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Primary=Gun
[SIMPLE]
Strength=400
Speed=4
IsSimpleDeployer=yes
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
[JET]
Strength=200
Speed=12
Cloakable=yes
Primary=Gun
[SHED]
Strength=1000
Crewed=yes
Crew.EngineerChance=100
[COIL]
Strength=1000
Overpowerable=yes
[CLKB]
Strength=1000
Cloakable=yes
[Gun]
Damage=30
ROF=50
Range=5
Projectile=Invisible
Warhead=AP
[Invisible]
Inviso=yes
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[HE]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
AnimList=EXPA,EXPB
";

fn rules() -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(RULES)).expect("bugfix rules")
}

/// AbstractClass_Distance2DSquared_1/2 (1005C1A0, hook 0x5F6515; 1005C240,
/// hook 0x5F6560): a squared distance past `i32::MAX` clamps to it instead
/// of wrapping.
#[test]
fn a_far_squared_distance_clamps() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::util::native_coord::squared_xy_distance;
    let ares = rules().ares();
    assert_eq!(squared_xy_distance([0, 0], [3, 4], ares), 25);
    assert_eq!(squared_xy_distance([0, 0], [50_000, 0], ares), i32::MAX);
}
