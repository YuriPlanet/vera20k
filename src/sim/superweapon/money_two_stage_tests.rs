use super::*;
use crate::sim::superweapon::two_stage::next_paid_super_weapon_selection;
use superweapon::PaidSuperWeaponSelection;

fn complete(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    selection: PaidSuperWeaponSelection,
    cell: (u16, u16),
) -> bool {
    let name = sim.interner.resolve(owner).to_owned();
    (sim.apply_command_with_overlays(
        crate::sim::command::CommandSender::Player(None),
        &name,
        &Command::CompletePaidSuperWeapon {
            selection,
            target_rx: cell.0,
            target_ry: cell.1,
        },
        rules,
        None,
        &mut FrameEffects::default(),
    ))
    .is_ok()
}

fn cancel(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    selection: PaidSuperWeaponSelection,
) -> bool {
    let name = sim.interner.resolve(owner).to_owned();
    (sim.apply_command_with_overlays(
        crate::sim::command::CommandSender::Player(None),
        &name,
        &Command::CancelPaidSuperWeapon { selection },
        rules,
        None,
        &mut FrameEffects::default(),
    ))
    .is_ok()
}

fn restore(sim: &Simulation, rules: &RuleSet) -> Simulation {
    use crate::sim::snapshot::GameSnapshot;
    let bytes =
        GameSnapshot::save_validated(sim, 0, rules.simulation_config_hash(), "two-stage", 0);
    let saved: GameSnapshot = save_codec::deserialize(&bytes).unwrap();
    let mut restored = saved.sim;
    crate::sim::arena_fixture::flat_ground(&mut restored, rules);
    restored.resolve_type_handles(rules);
    restored.restore_after_snapshot_load().unwrap();
    restored
}

#[test]
fn superweapon_money_two_stage_save_pending_consumed_and_cancelled_keep_identity() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for amount in [-500, 500] {
        let rules = rules(&format!("[Sphere]\nMoney.Amount={amount}\n"));
        let (mut sim, owner) = world(&rules, 1000, true);
        let source = ready(&mut sim, &rules, owner, "Sphere", true);
        assert!(fire(&mut sim, &rules, owner, source, (10, 10)));
        let ticket = sim.paid_super_weapon_selection(owner).unwrap();
        let mut loaded = restore(&sim, &rules);
        // Native load intentionally rebuilds navigation history (world_hash.rs)
        // so compare the complete financial/Super authority, not a whole-world
        // hash that also covers that unrelated load-time navigation history.
        assert_eq!(
            save_codec::serialize(&loaded.super_weapons).unwrap(),
            save_codec::serialize(&sim.super_weapons).unwrap()
        );
        assert_eq!(
            save_codec::serialize(&loaded.houses[&owner].economy()).unwrap(),
            save_codec::serialize(&sim.houses[&owner].economy()).unwrap()
        );
        assert_eq!(loaded.paid_super_weapon_selection(owner), Some(ticket));
        assert!(complete(&mut loaded, &rules, owner, ticket, (15, 15)));
        let mut consumed = restore(&loaded, &rules);
        assert_eq!(
            save_codec::serialize(&consumed.super_weapons).unwrap(),
            save_codec::serialize(&loaded.super_weapons).unwrap()
        );
        assert_eq!(
            save_codec::serialize(&consumed.houses[&owner].economy()).unwrap(),
            save_codec::serialize(&loaded.houses[&owner].economy()).unwrap()
        );
        assert!(!complete(&mut consumed, &rules, owner, ticket, (15, 15)));
        assert_eq!(consumed.houses[&owner].economy().credits(), 1000 + amount);
        assert!(cancel(&mut sim, &rules, owner, ticket));
        let mut cancelled = restore(&sim, &rules);
        assert!(!complete(&mut cancelled, &rules, owner, ticket, (15, 15)));
        assert!(fire(&mut cancelled, &rules, owner, source, (11, 11)));
        assert!(
            cancelled
                .paid_super_weapon_selection(owner)
                .unwrap()
                .sequence
                > ticket.sequence
        );
    }
}

#[test]
fn superweapon_money_two_stage_begin_cancel_reselect_in_one_saved_command_batch() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::sim::command::CommandEnvelope;
    let rules = rules("[Sphere]\nMoney.Amount=500\n");
    let (mut sim, owner) = world(&rules, 1000, true);
    let source = ready(&mut sim, &rules, owner, "Sphere", false);
    let first =
        next_paid_super_weapon_selection(&sim.interner, &sim.super_weapons, &rules, owner, source)
            .unwrap();
    let second = PaidSuperWeaponSelection {
        sequence: first.sequence + 1,
        ..first
    };
    let commands = [
        Command::BeginPaidSuperWeapon {
            selection: first,
            target_rx: 10,
            target_ry: 10,
        },
        Command::CancelPaidSuperWeapon { selection: first },
        Command::BeginPaidSuperWeapon {
            selection: second,
            target_rx: 11,
            target_ry: 11,
        },
        Command::CancelPaidSuperWeapon { selection: second },
        Command::CompletePaidSuperWeapon {
            selection: second,
            target_rx: 15,
            target_ry: 15,
        },
    ];
    for command in &commands {
        sim.queue_command(CommandEnvelope::new(owner, 0, command.clone()));
    }
    assert!(
        sim.projected_paid_super_weapon_selection(owner, &rules)
            .is_none()
    );
    let mut loaded = restore(&sim, &rules);
    let commands = loaded.take_frame_commands_for_test();
    assert_eq!(commands.len(), 5);
    for (index, command) in commands.iter().enumerate() {
        assert_eq!(
            loaded
                .apply_command_with_overlays(
                    crate::sim::command::CommandSender::Player(None),
                    "Americans",
                    &command.payload,
                    &rules,
                    None,
                    &mut FrameEffects::default()
                )
                .is_ok(),
            index != 4
        );
    }
    assert_eq!(loaded.houses[&owner].economy().credits(), 1000);
    assert!(!complete(&mut loaded, &rules, owner, first, (15, 15)));
    assert!(!complete(&mut loaded, &rules, owner, second, (15, 15)));
    let hash = loaded.state_hash();
    assert!(
        (loaded.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &commands[0].payload,
            &rules,
            None,
            &mut FrameEffects::default()
        ))
        .is_err()
    );
    assert_eq!(loaded.state_hash(), hash);
}

#[test]
fn superweapon_money_two_stage_restore_rejects_corrupt_lifecycle_records() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::sim::snapshot::{GameSnapshot, SnapshotRestoreError};
    for corruption in 0..5 {
        let rules = rules("[Sphere]\nMoney.Amount=500\n");
        let (mut sim, owner) = world(&rules, 1000, true);
        let source = ready(&mut sim, &rules, owner, "Sphere", false);
        assert!(fire(&mut sim, &rules, owner, source, (10, 10)));
        let ticket = sim.paid_super_weapon_selection(owner).unwrap();
        let other = sim.interner.get("Reveal").unwrap();
        let missing = sim.interner.intern("NotARetainedSuper");
        match corruption {
            0 => {
                sim.super_weapons
                    .instance_mut(&owner, &source)
                    .unwrap()
                    .paid_sequence = 0
            }
            1 => {
                sim.super_weapons
                    .instance_mut(&owner, &source)
                    .unwrap()
                    .paid_selection = Some(PaidSuperWeaponSelection {
                    source: other,
                    ..ticket
                })
            }
            2 => {
                sim.super_weapons
                    .instance_mut(&owner, &source)
                    .unwrap()
                    .paid_selection = Some(PaidSuperWeaponSelection {
                    destination: missing,
                    ..ticket
                })
            }
            3 => {
                let instance = sim.super_weapons.instance_mut(&owner, &other).unwrap();
                instance.paid_sequence = 1;
                instance.paid_selection = Some(PaidSuperWeaponSelection {
                    source: other,
                    ..ticket
                });
            }
            4 => {
                sim.houses.remove_for_test(&owner);
            }
            _ => unreachable!(),
        }
        let bytes =
            GameSnapshot::save_validated(&sim, 0, rules.simulation_config_hash(), "corrupt", 0);
        let mut saved: GameSnapshot = save_codec::deserialize(&bytes).unwrap();
        assert!(
            matches!(
                saved.sim.restore_after_snapshot_load(),
                Err(SnapshotRestoreError::InvalidPaidSuperWeaponSelection(_))
            ),
            "corruption {corruption}"
        );
    }
}
