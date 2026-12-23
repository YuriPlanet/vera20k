//! The current rules digest of rule sets that author the parts a refactor
//! of `RuleSet::simulation_config_hash` may touch, and of the stock rules.

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

/// Rule sets that author each digest part a save fallback once left out,
/// and the stock rules read stock, with every other extension on and with
/// Ares, with the digest each has today. Peers and saves compare this
/// digest, so a refactor of how it folds must leave every value here alone.
const PINNED_DIGESTS: &[(&str, u64)] = &[
    ("corridor", 0x7B30BB07F36050AD),
    ("no-corridor", 0x0EBD94CDF9AAEFBC),
    ("phobos", 0x9AC15FFD3EA9F7AA),
    ("phobos-no-corridor", 0x4DC60A88FF0263C0),
    ("warhead-debris", 0xA5C6D935FBA2CA51),
    ("rocker", 0xEE2E64F43AE244B0),
    ("jumpjet", 0xAB304BAC7545FE9D),
    ("temporal", 0x1798825278722620),
    ("parasite", 0x7E3186CE381F33BF),
    ("parasite-kratos", 0x45F42F36D8EB2906),
    ("affects-neutral", 0x7BC4FAE47CA0309B),
    ("kratos-base-normal", 0x38D2DB1008718DF2),
    ("kratos-unit-base-normal", 0xA66446973F434B5F),
    ("phobos-kratos-base-normal", 0x386CA3E82CA5EC96),
    ("kratos-anim-damage", 0x4967341A473EA971),
    ("phobos-kratos-anim-damage", 0xED3F2448D2D0F83E),
    ("phobos-anim-attach", 0x3AFC01C97B1AF821),
    ("phobos-voxel-debris", 0xD0AA9C5DA2CEE3C2),
    ("ares-scatter", 0x02FC45161A319CA0),
    ("phobos-ares-scatter", 0x8BCA738F0B23DCAD),
    ("stock", 0x84C64BFE025666DC),
    ("stock-extensions-on", 0xF8E4F451A1C96792),
    ("stock-ares", 0xB4A6E2679262F5EC),
];

const VERSES: &str = "Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";

/// The rules (and the fixed ART beside them, if any) of each pinned digest.
fn digest_corpus() -> Vec<(&'static str, String, &'static str)> {
    vec![
        ("corridor", "[General]\n".into(), ""),
        ("no-corridor", "[General]\nAStarCorridor=no\n".into(), ""),
        (
            "phobos",
            "[General]\nPhobos=yes\nAStarCorridor=yes\n".into(),
            "",
        ),
        (
            "phobos-no-corridor",
            "[General]\nPhobos=yes\nAStarCorridor=no\n".into(),
            "",
        ),
        (
            "warhead-debris",
            format!(
                "[General]\nPhobos=yes\nDebris.Conventional=yes\n\
                 [Warheads]\n0=W\n[W]\nDebrisAnims=A\nDebris.Conventional=yes\n\
                 DebrisTypes.Limit=no\nDebrisMinimums=1,2\n{VERSES}[Animations]\n0=A\n"
            ),
            "",
        ),
        (
            "rocker",
            format!(
                "[General]\nPhobos=yes\nAStarCorridor=no\n[Warheads]\n0=W\n[W]\nRocker=yes\n\
                 Rocker.AmplitudeMultiplier=1.5\nRocker.AmplitudeOverride=200\n{VERSES}"
            ),
            "",
        ),
        (
            "jumpjet",
            "[General]\nPhobos=yes\n[CombatDamage]\nParasite.DisableParticleSystem=yes\n\
             [Warheads]\n0=LIFT\n[LIFT]\nIsLocomotor=yes\nLocomotor=Jumpjet\n\
             JumpjetTurnRate=9\nJumpjetSpeed=33\nJumpjetClimb=7.5\n\
             JumpjetCrash=11\nJumpjetHeight=900\nJumpjetAccel=3.5\n\
             JumpjetWobbles=.5\nJumpjetNoWobbles=yes\nJumpjetDeviation=77\n"
                .into(),
            "",
        ),
        (
            "temporal",
            format!(
                "[General]\nPhobos=yes\nAStarCorridor=no\n\
                 [CombatDamage]\nTemporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=yes\n\
                 Psychedelic.StackingMode=add\n\
                 [Warheads]\n0=W\n[W]\nPsychedelic=yes\nTemporal.ApplyVersus=no\n\
                 Temporal.ApplyMultiplier=yes\nPsychedelic.StackingMode=max\n\
                 Damage.Deployed=2.5\n{VERSES}"
            ),
            "",
        ),
        ("parasite", parasite_ini("", "yes"), ""),
        ("parasite-kratos", parasite_ini("Kratos=yes\n", "no"), ""),
        (
            "affects-neutral",
            format!(
                "[General]\nPhobos=yes\nAStarCorridor=no\n[Warheads]\n0=W\n[W]\n\
                 AffectsNeutral=no\n{VERSES}"
            ),
            "",
        ),
        (
            "kratos-base-normal",
            "[General]\nKratos=yes\n[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\n\
             BaseNormal=yes\n"
                .into(),
            "",
        ),
        (
            "kratos-unit-base-normal",
            "[General]\nKratos=yes\n[CombatDamage]\nAllowUnitAsBaseNormal=yes\n\
             [VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nBaseNormal=yes\n"
                .into(),
            "",
        ),
        (
            "phobos-kratos-base-normal",
            "[General]\nKratos=yes\nPhobos=yes\nAStarCorridor=yes\n[VehicleTypes]\n0=TANK\n\
             [TANK]\nStrength=300\nBaseNormal=yes\n"
                .into(),
            "",
        ),
        (
            "kratos-anim-damage",
            "[General]\nKratos=yes\n[Animations]\n0=KRAT\n".into(),
            "[KRAT]\nRate=450\nLoopCount=-1\nDamage=10\nDamage.Delay=2\n",
        ),
        (
            "phobos-kratos-anim-damage",
            "[General]\nKratos=yes\nPhobos=yes\n[Animations]\n0=KRAT\n".into(),
            "[KRAT]\nRate=450\nLoopCount=-1\nDamage=10\nDamage.Delay=3\n",
        ),
        (
            "phobos-anim-attach",
            "[General]\nPhobos=yes\nAnimDamage.DealtByInvoker=yes\n[Animations]\n0=KRAT\n".into(),
            "[KRAT]\nRate=450\nAttachedAnimPosition=ground\nLayer.UseObjectLayer=yes\n\
             Damage.Delay=3\nDamage.ApplyOncePerLoop=yes\nWeapon=WZAP\n",
        ),
        (
            "phobos-voxel-debris",
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\n\
             DebrisTypes=VX\nDebrisMaximums=3\nDebrisMinimums=1\nDebrisTypes.Limit=no\n\
             [VoxelAnims]\n0=VX\n[VX]\nTrailerSeperation=3\nExplodeOnWater=yes\n"
                .into(),
            "",
        ),
    ]
}

fn parasite_ini(kratos: &str, corridor: &str) -> String {
    format!(
        "[General]\nPhobos=yes\n{kratos}AStarCorridor={corridor}\n\
         [CombatDamage]\nDefaultSparkSystem=SPARKS\nParasite.DisableParticleSystem=yes\n\
         [AudioVisual]\nParasite.GrappleAnim=GLOBAL_G\n\
         [ParticleSystems]\n0=SPARKS\n1=CUSTOM\n[SPARKS]\n[CUSTOM]\n\
         [Animations]\n0=SQDG\n1=GLOBAL_G\n2=WH_G\n\
         [Warheads]\n0=W\n[W]\nParasite=yes\nParasite.ParticleSystem=CUSTOM\n\
         Parasite.DisableParticleSystem=no\nParasite.CullingTarget=units\n\
         Parasite.GrappleAnim=WH_G\n{VERSES}"
    )
}

/// The digest of every rule set in [`digest_corpus`], then of the stock rules
/// when the retail INIs are here.
fn current_digests() -> Vec<(String, u64)> {
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::util::extension_setting::ExtensionSetting::On;

    let mut digests = Vec::new();
    for (name, rules, art) in digest_corpus() {
        let rules = IniFile::from_str(&rules);
        let set = if art.is_empty() {
            RuleSet::from_ini(&rules).unwrap()
        } else {
            let art = IniFile::from_str(art);
            let mut set = RuleSet::from_ini_with_fixed_art_for_test(&rules, &art).unwrap();
            let mut registry = ArtRegistry::from_ini(&art);
            registry.bind_anim_frame_count_for_test("KRAT", 8);
            set.install_art_fixture(registry);
            set
        };
        digests.push((name.to_owned(), set.simulation_config_hash()));
    }
    for phobos in [false, true] {
        let general = if phobos {
            "[General]\nPhobos=yes\n"
        } else {
            ""
        };
        let mut layers = RulesLayerStack::new(IniFile::from_str(&format!(
            "{general}[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n\
             [GUN]\nProjectile=SHOT\nRange=4\n\
             [SHOT]\nBallisticScatter.Min=1\nBallisticScatter.Max=2\n"
        )))
        .with_ares_mix(true);
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[SHOT]\nBallisticScatter.Min=<default>\n"),
        );
        let set = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
        let name = if phobos {
            "phobos-ares-scatter"
        } else {
            "ares-scatter"
        };
        digests.push((name.to_owned(), set.simulation_config_hash()));
    }
    if let Some(stock) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() {
        digests.push(("stock".to_owned(), stock.simulation_config_hash()));
        let (rules, art) = crate::rules::retail_ini_fixture::retail_rules_and_art().unwrap();
        for (name, extensions, ares) in [
            ("stock-extensions-on", true, false),
            ("stock-ares", false, true),
        ] {
            let mut layers = RulesLayerStack::new(rules.clone()).with_ares_mix(ares);
            if extensions {
                layers = layers
                    .with_phobos_setting(On)
                    .with_kratos_setting(On)
                    .with_npatch_setting(On);
            }
            let mut set =
                RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap())
                    .unwrap();
            set.install_art_data(crate::rules::retail_ini_fixture::art_registry(&art));
            digests.push((name.to_owned(), set.simulation_config_hash()));
        }
    }
    digests
}

#[test]
fn the_current_digest_of_each_pinned_rule_set_stays_the_same() {
    let found = current_digests();
    let table = found
        .iter()
        .map(|(name, digest)| format!("    (\"{name}\", {digest:#018X}),\n"))
        .collect::<String>();
    let stock_read = found.iter().any(|(name, _)| name == "stock");
    let expected = PINNED_DIGESTS
        .iter()
        .filter(|(name, _)| stock_read || !name.starts_with("stock"))
        .map(|&(name, digest)| (name.to_owned(), digest))
        .collect::<Vec<_>>();
    assert!(
        found == expected,
        "the rules digest moved; the digests now are:\n{table}"
    );
}
