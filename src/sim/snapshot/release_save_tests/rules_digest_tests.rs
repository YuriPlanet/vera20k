//! The rules digest of each frozen player save's own rules, bound as a
//! player load binds them. Saves and peers compare this digest, so a refactor
//! of how it folds must leave every value here alone.

use crate::map::source::test_support::TestDirectory;
use crate::rules::asset_binding::{bind_rules_art_metadata, bind_rules_asset_closure};
use crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::snapshot::migration::{CONVERTED_RULES_HASH, migrate_named};

use super::{fixture, fixture_owner, theater_assets};

/// Each frozen save's digest when the pins were taken. A save frozen since
/// then needs no row: the freeze command converts an older frozen save, which
/// keeps that save's rules, so its digest is one pinned here.
const PINNED_DIGESTS: &[(&str, u64)] = &[
    ("adaptive-commander", 0xC03D580357495EDE),
    ("ai-building-queue", 0xC03D580357495EDE),
    ("astar-corridor", 0xC03D580357495EDE),
    ("bot-seats-05756bb86", 0xC03D580357495EDE),
    ("brutal-queues-a4464d4c8", 0xCA69F8DF941E8693),
    ("brutal-queues-e54fc3786", 0xCA69F8DF941E8693),
    ("classified-cameos", 0xC03D580357495EDE),
    ("current-npatch-side", 0xC03D580357495EDE),
    ("derelict-manager-stores", 0xC03D580357495EDE),
    ("derelicts-d544daedb", 0xC03D580357495EDE),
    ("kratos-aircraft-pitch", 0xC03D580357495EDE),
    ("kratos-anim-damage", 0xC03D580357495EDE),
    ("m2-epoch3-corridor", 0x960EB6036BE2B79B),
    ("m2-epoch3-skirmish", 0x960EB6036BE2B79B),
    ("main-06789b62b", 0x35B1D6F008B7054E),
    ("main-0b918d053", 0x35B1D6F008B7054E),
    ("main-26715e34e", 0xC03D580357495EDE),
    ("main-2e39b88dd", 0x35B1D6F008B7054E),
    ("main-2e67ebaa8", 0x35B1D6F008B7054E),
    ("main-2eb13ccd5f", 0xC03D580357495EDE),
    ("main-2fa56e65b", 0xC03D580357495EDE),
    ("main-30e9a0f38", 0x35B1D6F008B7054E),
    ("main-384dc4046", 0xC03D580357495EDE),
    ("main-3d1927ff9", 0xC03D580357495EDE),
    ("main-41f140f93", 0x35B1D6F008B7054E),
    ("main-4ffbf189b5", 0xC03D580357495EDE),
    ("main-5c39b4800", 0xC03D580357495EDE),
    ("main-6d6caa108", 0x35B1D6F008B7054E),
    ("main-8852f7a76", 0x35B1D6F008B7054E),
    ("main-8d55b4a73", 0x35B1D6F008B7054E),
    ("main-91a672bbb", 0xC03D580357495EDE),
    ("main-93ab2ce86", 0x35B1D6F008B7054E),
    ("main-9b32d6cbd2", 0xC03D580357495EDE),
    ("main-a17a144ca", 0x100CB4D4A4FC99CF),
    ("main-a33fcac81", 0x35B1D6F008B7054E),
    ("main-a37147b3f", 0xC03D580357495EDE),
    ("main-a91ae1cbb3", 0xC03D580357495EDE),
    ("main-b268ba798", 0x35B1D6F008B7054E),
    ("main-bc55c35e7", 0x35B1D6F008B7054E),
    ("main-c3609b58a", 0x35B1D6F008B7054E),
    ("main-ccccbcf1d", 0xC03D580357495EDE),
    ("main-d17e45e42", 0x35B1D6F008B7054E),
    ("main-eb05f451e", 0x35B1D6F008B7054E),
    ("main-eb05f451e-images", 0xA7E0EBCEB6CEB089),
    ("main-f5624a8ba", 0xC03D580357495EDE),
    ("main-fb29ff473", 0x35B1D6F008B7054E),
    ("main-ffe8b25af", 0x35B1D6F008B7054E),
    ("main-manager-stores", 0xC03D580357495EDE),
    ("main-sidebar-collapse", 0x2435C7ADED082F09),
    ("module-attach-routines", 0xC03D580357495EDE),
    ("module-plan-orders", 0xC03D580357495EDE),
    ("move-together", 0xC03D580357495EDE),
    ("npatch-1ec2905bba", 0xC03D580357495EDE),
    ("per-factory-5b310138a", 0xC03D580357495EDE),
    ("phobos-airburst-splits", 0xC03D580357495EDE),
    ("phobos-alternate-flh-and-heal-base", 0xC03D580357495EDE),
    ("phobos-alternate-flh-ports-5cf991de3", 0xC03D580357495EDE),
    ("phobos-anim-crater-detached-report", 0xC03D580357495EDE),
    ("phobos-anim-weapon-attach", 0xC03D580357495EDE),
    (
        "phobos-anim-weapon-attach-and-crater-detached",
        0xC03D580357495EDE,
    ),
    ("phobos-chrono-teleport", 0xC03D580357495EDE),
    ("phobos-crate-improvements-b4bac9ef9", 0xC03D580357495EDE),
    ("phobos-deploy-direction", 0xC03D580357495EDE),
    ("phobos-destroy-anim", 0xC03D580357495EDE),
    ("phobos-drop-pod", 0xC03D580357495EDE),
    ("phobos-factory-restrictions", 0xC03D580357495EDE),
    ("phobos-falling-damage-868d0ea91", 0xC03D580357495EDE),
    ("phobos-firing-anim", 0xC03D580357495EDE),
    ("phobos-grinder-extras", 0xC03D580357495EDE),
    ("phobos-heal-base-no-scatter", 0xC03D580357495EDE),
    ("phobos-jumpjet-climb", 0xC03D580357495EDE),
    ("phobos-jumpjet-overrides", 0xC03D580357495EDE),
    ("phobos-keep-target-on-move", 0xC03D580357495EDE),
    ("phobos-mind-control-threat-delay", 0xC03D580357495EDE),
    ("phobos-missing-cameo", 0xC03D580357495EDE),
    ("phobos-ore-gathering-b60ed8ef4", 0xC03D580357495EDE),
    ("phobos-ore-spawners-0e5acfe8e", 0xC03D580357495EDE),
    ("phobos-parasite-grapple", 0xC03D580357495EDE),
    ("phobos-pip-scale-b6e9c163d", 0xC03D580357495EDE),
    ("phobos-prone-speed-and-keep-target", 0xC03D580357495EDE),
    ("phobos-prone-speed-land-only", 0xC03D580357495EDE),
    ("phobos-shield-transfer-state", 0xC03D580357495EDE),
    ("phobos-shields-c6e403ccd", 0xC03D580357495EDE),
    ("phobos-team-considered-as", 0xC03D580357495EDE),
    ("phobos-terrain-animation", 0xC03D580357495EDE),
    ("phobos-terrain-objects", 0xC03D580357495EDE),
    ("phobos-terrain-radar-color", 0xC03D580357495EDE),
    ("phobos-timer-blink-color", 0xC03D580357495EDE),
    ("phobos-veinhole-weeds", 0xC03D580357495EDE),
    ("phobos-warhead-anim", 0xC03D580357495EDE),
    ("phobos-weapon-firing", 0xC03D580357495EDE),
    ("ra2-ai-4a3b3ab31", 0xC03D580357495EDE),
    ("ra2-ai-7f10b24a6", 0xC03D580357495EDE),
    ("ra2-drop-164fa3ba3", 0xC03D580357495EDE),
    ("ra2-drop-640d23603", 0xC03D580357495EDE),
    ("sparse-349f00aba", 0xC03D580357495EDE),
    ("storms-272bc4f52", 0xC03D580357495EDE),
    ("v0.3.8", 0x35B1D6F008B7054E),
    ("v0.3.9", 0x35B1D6F008B7054E),
    ("v0.3.9-tunnel", 0x35B1D6F008B7054E),
    ("v0.4.0", 0x35B1D6F008B7054E),
    ("v0.4.0-alpha", 0x46174C00CBDCDAF2),
    ("v0.4.0-sequence", 0x3366BC34C42ED1C0),
    ("v0.4.3", 0xC03D580357495EDE),
    ("v0.4.9-units", 0xAD9E7AC22B9E50F8),
    ("vera-ai-96902ab33", 0xC03D580357495EDE),
    ("vera-commander-7c6657113", 0xC03D580357495EDE),
    ("vera-team-command", 0xC03D580357495EDE),
    ("wide-overlay-ids", 0xC03D580357495EDE),
];

/// Every frozen save loads with either the converted-save digest or the one
/// its own rules have now, so none needs an older digest recipe; and that
/// digest stays as pinned, or for a save without a row is one pinned.
#[test]
fn frozen_save_rules_keep_their_digest() {
    crate::test_fixture::on_game_stack(|| {
        let directory = TestDirectory::new("frozen-rules-digests");
        let assets = theater_assets(&directory);
        let owner = fixture_owner();
        let mut found = Vec::new();
        for name in crate::sim::snapshot::frozen_saves::names() {
            // Some writers stored their saves compressed.
            let mut bytes = crate::sim::snapshot::storage::decode(&fixture(&name)).unwrap();
            if !GameSnapshot::read_metadata(&bytes).unwrap().is_compatible() {
                bytes = migrate_named(bytes, &name).unwrap();
            }
            let mut snapshot = GameSnapshot::load_with_resources(&bytes)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert!(
                snapshot
                    .session()
                    .theater()
                    .eq_ignore_ascii_case("TEMPERATE"),
                "{name}"
            );
            let saved = snapshot.take_scenario_resources().unwrap();
            let mut rules = owner
                .project_saved_scenario_rules(saved.processed_rules())
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            bind_rules_art_metadata(&mut rules, owner.fixed_art(), &assets, "tem", "TEMPERATE");
            bind_rules_asset_closure(
                &mut rules,
                saved.scheduler_anim_roots(),
                &[],
                &assets,
                "tem",
                "TEMPERATE",
                TerrainAssetLoadPhase::Saved,
            )
            .unwrap();
            let digest = rules.simulation_config_hash();
            assert!(
                snapshot.rules_hash == CONVERTED_RULES_HASH || snapshot.rules_hash == digest,
                "{name} needs an older digest recipe: saved {:#018X}, now {digest:#018X}",
                snapshot.rules_hash
            );
            found.push((name, digest));
        }
        let table = found
            .iter()
            .map(|(name, digest)| format!("    (\"{name}\", {digest:#018X}),\n"))
            .collect::<String>();
        let pinned = |name: &str| {
            PINNED_DIGESTS
                .iter()
                .find(|&&(pinned, _)| pinned == name)
                .map(|&(_, digest)| digest)
        };
        let keeps_its_pin = |(name, digest): &(String, u64)| match pinned(name) {
            Some(pin) => pin == *digest,
            None => PINNED_DIGESTS.iter().any(|&(_, pin)| pin == *digest),
        };
        let every_pin_found = PINNED_DIGESTS
            .iter()
            .all(|&(pinned, _)| found.iter().any(|(name, _)| name == pinned));
        assert!(
            every_pin_found && found.iter().all(keeps_its_pin),
            "a frozen save's rules digest moved; the digests now are:\n{table}"
        );
    });
}

/// Each later digest part names a layout of the save history, and the parts
/// added under the current layout come last: a save of that layout may lack
/// only those, and its check drops only those.
#[test]
fn later_digest_parts_name_saved_layouts_with_the_current_last() {
    use crate::rules::ruleset::RuleSet;
    use crate::sim::snapshot::migration::{CURRENT, lacking};

    let mut current_seen = false;
    for (tag, under) in RuleSet::later_digest_part_layouts() {
        assert!(
            under == CURRENT || lacking(under).is_some(),
            "{tag}: {under:#010X} is no layout of the save history; name the newest one there"
        );
        assert!(
            under == CURRENT || !current_seen,
            "{tag}: added under an older layout than a part before it"
        );
        current_seen |= under == CURRENT;
    }
}
