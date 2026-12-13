// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable. See LEGAL.md.

use super::{SIM_TICK_MS, load_campaign_stage, record_authored_match, verify_replay};
use crate::map::campaign_manifest::CampaignManifest;
use crate::map::source::test_support::TestDirectory;
use crate::sim::combat::TargetKind;
use crate::sim::command::{ArchiveRecord, CommandEnvelope, CommandRecord, MegaMissionTarget};
use crate::sim::replay::{ReplayLaunchInput, ReplayLog, ReplayNetworkBoundary};
use crate::sim::scenario_bootstrap::{AuthoredCampaignLaunch, AuthoredCampaignStart};
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::{FrameEffects, TickLane};

#[test]
#[ignore = "requires retail campaign maps for independent lockstep replay"]
fn shared_campaign_replays_both_players_orders_on_the_same_object() {
    crate::test_fixture::on_game_stack(|| {
        let (root, assets) =
            crate::rules::retail_ini_fixture::retail_assets().expect("retail RA2_DIR");
        let directory = TestDirectory::new("shared-campaign");
        let manifest = CampaignManifest::read(
            "campaign.ini",
            b"[Stage Opening]\nMap=ALL01UMD.MAP\nMaxPlayers=4\n".as_slice(),
        )
        .unwrap();
        let stage = &manifest.stages[0];
        directory.write(&stage.map, assets.resolve_ref(&stage.map).unwrap().bytes);
        let path = directory.path().join(&stage.map);
        let path = path.to_str().unwrap();
        let start = AuthoredCampaignStart::for_players(stage, 0, 1, Default::default(), 2).unwrap();
        let launch = AuthoredCampaignLaunch {
            start: &start,
            mode: ScenarioGameMode::Lan,
            local_source: Some(1),
        };
        let mut scene = load_campaign_stage(&root, path, 19, launch, None, None, None).unwrap();
        let mut log =
            record_authored_match(&mut scene, ReplayLaunchInput::MapHouses(&start), 1).unwrap();
        let player = scene.sim().session().current_house().unwrap();
        let entities = scene.sim().entities();
        let actor = entities
            .values_sorted()
            .find(|entity| entity.owner() == player && entities.is_object_alive(entity.stable_id()))
            .unwrap()
            .stable_id();
        let mut network = ReplayNetworkBoundary {
            checksum: Default::default(),
            every_frame_network: true,
        };
        for (source, frame, x) in [(0, 1, 40), (1, 2, 41)] {
            let mut record = CommandRecord::encode(0, 0, frame, &[]).unwrap();
            ArchiveRecord {
                house_id: source,
                frame,
                entity_id: i32::try_from(actor).unwrap(),
                target: MegaMissionTarget::Cell { x, y: 40 },
            }
            .write_into(&mut record)
            .unwrap();
            let command = CommandEnvelope::synchronized(record, scene.sim().session().tick());
            let mut output = scene
                .runtime
                .advance_frame(
                    &[command],
                    SIM_TICK_MS,
                    TickLane::Ordinary,
                    &mut FrameEffects::empty().with_network_commands(&mut network),
                )
                .unwrap();
            log.record_tick(
                output.tick.tick,
                output.take_admitted_commands(),
                output.tick.state_hash,
            );
            assert_eq!(
                scene.sim().entities().get(actor).unwrap().archive_target(),
                Some(TargetKind::Cell(x as u16, 40)),
            );
        }
        log.finish(scene.sim());
        let mut bytes = Vec::new();
        log.write_json(&mut bytes).unwrap();
        let decoded = ReplayLog::decode_json(&bytes).unwrap();
        let verified = verify_replay(&root, &decoded, Some(path)).unwrap();
        assert_eq!(verified.checked_hashes, 3);
        assert_eq!(verified.final_state_hash, scene.sim().state_hash());
    });
}
