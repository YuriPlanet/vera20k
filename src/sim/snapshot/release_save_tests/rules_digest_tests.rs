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
    ("adaptive-commander", 0x0DA8B5E70B07A5AA),
    ("ai-building-queue", 0x0DA8B5E70B07A5AA),
    ("astar-corridor", 0x0DA8B5E70B07A5AA),
    ("bot-seats-05756bb86", 0x0DA8B5E70B07A5AA),
    ("brutal-queues-a4464d4c8", 0x256E3F3731076435),
    ("brutal-queues-e54fc3786", 0x256E3F3731076435),
    ("classified-cameos", 0x0DA8B5E70B07A5AA),
    ("current-npatch-side", 0x0DA8B5E70B07A5AA),
    ("derelict-manager-stores", 0x0DA8B5E70B07A5AA),
    ("derelicts-d544daedb", 0x0DA8B5E70B07A5AA),
    ("kratos-aircraft-pitch", 0x0DA8B5E70B07A5AA),
    ("kratos-anim-damage", 0x0DA8B5E70B07A5AA),
    ("m2-epoch3-corridor", 0x92C19138561B5488),
    ("m2-epoch3-skirmish", 0x92C19138561B5488),
    ("main-06789b62b", 0x8BA8C53D730868DE),
    ("main-0b918d053", 0x8BA8C53D730868DE),
    ("main-26715e34e", 0x0DA8B5E70B07A5AA),
    ("main-2e39b88dd", 0x8BA8C53D730868DE),
    ("main-2e67ebaa8", 0x8BA8C53D730868DE),
    ("main-2eb13ccd5f", 0x0DA8B5E70B07A5AA),
    ("main-2fa56e65b", 0x0DA8B5E70B07A5AA),
    ("main-30e9a0f38", 0x8BA8C53D730868DE),
    ("main-384dc4046", 0x0DA8B5E70B07A5AA),
    ("main-3d1927ff9", 0x0DA8B5E70B07A5AA),
    ("main-41f140f93", 0x8BA8C53D730868DE),
    ("main-4ffbf189b5", 0x0DA8B5E70B07A5AA),
    ("main-5c39b4800", 0x0DA8B5E70B07A5AA),
    ("main-6d6caa108", 0x8BA8C53D730868DE),
    ("main-8852f7a76", 0x8BA8C53D730868DE),
    ("main-8d55b4a73", 0x8BA8C53D730868DE),
    ("main-91a672bbb", 0x0DA8B5E70B07A5AA),
    ("main-93ab2ce86", 0x8BA8C53D730868DE),
    ("main-9b32d6cbd2", 0x0DA8B5E70B07A5AA),
    ("main-a17a144ca", 0x8919E99EA36FB99E),
    ("main-a33fcac81", 0x8BA8C53D730868DE),
    ("main-a37147b3f", 0x0DA8B5E70B07A5AA),
    ("main-a91ae1cbb3", 0x0DA8B5E70B07A5AA),
    ("main-b268ba798", 0x8BA8C53D730868DE),
    ("main-bc55c35e7", 0x8BA8C53D730868DE),
    ("main-c3609b58a", 0x8BA8C53D730868DE),
    ("main-ccccbcf1d", 0x0DA8B5E70B07A5AA),
    ("main-d17e45e42", 0x8BA8C53D730868DE),
    ("main-eb05f451e", 0x8BA8C53D730868DE),
    ("main-eb05f451e-images", 0x5CCEC3714B6E9AE4),
    ("main-f5624a8ba", 0x0DA8B5E70B07A5AA),
    ("main-fb29ff473", 0x8BA8C53D730868DE),
    ("main-ffe8b25af", 0x8BA8C53D730868DE),
    ("main-manager-stores", 0x0DA8B5E70B07A5AA),
    ("main-sidebar-collapse", 0x6B4A885338C338C7),
    ("module-attach-routines", 0x0DA8B5E70B07A5AA),
    ("module-plan-orders", 0x0DA8B5E70B07A5AA),
    ("move-together", 0x0DA8B5E70B07A5AA),
    ("npatch-1ec2905bba", 0x0DA8B5E70B07A5AA),
    ("per-factory-5b310138a", 0x0DA8B5E70B07A5AA),
    ("phobos-airburst-splits", 0x0DA8B5E70B07A5AA),
    ("phobos-alternate-flh-and-heal-base", 0x0DA8B5E70B07A5AA),
    ("phobos-alternate-flh-ports-5cf991de3", 0x0DA8B5E70B07A5AA),
    ("phobos-anim-crater-detached-report", 0x0DA8B5E70B07A5AA),
    ("phobos-anim-weapon-attach", 0x0DA8B5E70B07A5AA),
    (
        "phobos-anim-weapon-attach-and-crater-detached",
        0x0DA8B5E70B07A5AA,
    ),
    ("phobos-chrono-teleport", 0x0DA8B5E70B07A5AA),
    ("phobos-crate-improvements-b4bac9ef9", 0x0DA8B5E70B07A5AA),
    ("phobos-deploy-direction", 0x0DA8B5E70B07A5AA),
    ("phobos-destroy-anim", 0x0DA8B5E70B07A5AA),
    ("phobos-drop-pod", 0x0DA8B5E70B07A5AA),
    ("phobos-factory-restrictions", 0x0DA8B5E70B07A5AA),
    ("phobos-falling-damage-868d0ea91", 0x0DA8B5E70B07A5AA),
    ("phobos-firing-anim", 0x0DA8B5E70B07A5AA),
    ("phobos-grinder-extras", 0x0DA8B5E70B07A5AA),
    ("phobos-heal-base-no-scatter", 0x0DA8B5E70B07A5AA),
    ("phobos-jumpjet-climb", 0x0DA8B5E70B07A5AA),
    ("phobos-jumpjet-overrides", 0x0DA8B5E70B07A5AA),
    ("phobos-keep-target-on-move", 0x0DA8B5E70B07A5AA),
    ("phobos-mind-control-threat-delay", 0x0DA8B5E70B07A5AA),
    ("phobos-missing-cameo", 0x0DA8B5E70B07A5AA),
    ("phobos-ore-gathering-b60ed8ef4", 0x0DA8B5E70B07A5AA),
    ("phobos-ore-spawners-0e5acfe8e", 0x0DA8B5E70B07A5AA),
    ("phobos-parasite-grapple", 0x0DA8B5E70B07A5AA),
    ("phobos-pip-scale-b6e9c163d", 0x0DA8B5E70B07A5AA),
    ("phobos-prone-speed-and-keep-target", 0x0DA8B5E70B07A5AA),
    ("phobos-prone-speed-land-only", 0x0DA8B5E70B07A5AA),
    ("phobos-shield-transfer-state", 0x0DA8B5E70B07A5AA),
    ("phobos-shields-c6e403ccd", 0x0DA8B5E70B07A5AA),
    ("phobos-team-considered-as", 0x0DA8B5E70B07A5AA),
    ("phobos-terrain-animation", 0x0DA8B5E70B07A5AA),
    ("phobos-terrain-objects", 0x0DA8B5E70B07A5AA),
    ("phobos-terrain-radar-color", 0x0DA8B5E70B07A5AA),
    ("phobos-timer-blink-color", 0x0DA8B5E70B07A5AA),
    ("phobos-veinhole-weeds", 0x0DA8B5E70B07A5AA),
    ("phobos-warhead-anim", 0x0DA8B5E70B07A5AA),
    ("phobos-weapon-firing", 0x0DA8B5E70B07A5AA),
    ("ra2-ai-4a3b3ab31", 0x0DA8B5E70B07A5AA),
    ("ra2-ai-7f10b24a6", 0x0DA8B5E70B07A5AA),
    ("ra2-drop-164fa3ba3", 0x0DA8B5E70B07A5AA),
    ("ra2-drop-640d23603", 0x0DA8B5E70B07A5AA),
    ("sparse-349f00aba", 0x0DA8B5E70B07A5AA),
    ("storms-272bc4f52", 0x0DA8B5E70B07A5AA),
    ("v0.3.8", 0x8BA8C53D730868DE),
    ("v0.3.9", 0x8BA8C53D730868DE),
    ("v0.3.9-tunnel", 0x8BA8C53D730868DE),
    ("v0.4.0", 0x8BA8C53D730868DE),
    ("v0.4.0-alpha", 0xFC9AF15E8166803C),
    ("v0.4.0-sequence", 0x9C56CD6B9424C1E0),
    ("v0.4.3", 0x0DA8B5E70B07A5AA),
    ("v0.4.9-units", 0x8C03C669DC3C3AB3),
    ("vera-ai-96902ab33", 0x0DA8B5E70B07A5AA),
    ("vera-commander-7c6657113", 0x0DA8B5E70B07A5AA),
    ("vera-team-command", 0x0DA8B5E70B07A5AA),
    ("wide-overlay-ids", 0x0DA8B5E70B07A5AA),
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
