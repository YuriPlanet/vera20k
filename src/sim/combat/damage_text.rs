//! Kratos `DamageText` display notices emitted at the damage-end boundary
//! (`Ext/TechnoType/DamageText.cpp`, hook `0x701DFF`).
//!
//! A notice carries only the snapshot a rolling number needs: target id,
//! damage, warhead id, death state, the hook frame and the target's anchor
//! at the hook. All eligibility checks Kratos performs in
//! `SkipDrawDamageText` happen here, before anything crosses the client
//! boundary; no gameplay state is modified.

use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use crate::sim::world::{ClientWorld, FrameEffects};

/// Client-only display request for one successful damage commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DamageTextNotice {
    pub target_id: u64,
    /// `*pRealDamage` as committed at `0x701DFF`: positive damage is red
    /// `-N`, negative healing is green `+N`.
    pub damage: i32,
    pub warhead_ref: InternedId,
    /// Kratos `damageState == DamageState::NowDead`.
    pub is_now_dead: bool,
    /// `Unsorted::CurrentFrame` at the hook.
    pub frame: i32,
    /// `pTechno->GetCoords()` at the hook.
    pub coord: DriveCoord,
}

/// Kratos `TechnoExt::DamageText::OnReceiveDamageEnd` at the damage-end hook.
/// Returns without notifying when `SkipDrawDamageText` skips.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_after_damage(
    world: ClientWorld<'_>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
    target_id: u64,
    damage: i32,
    warhead_ref: InternedId,
    is_now_dead: bool,
    current_frame: i32,
) {
    if !rules.kratos() || rules.kratos_damage_text_disabled() || damage == 0 {
        return;
    }
    let Some(warhead) = world.interner().warhead_type(warhead_ref, rules) else {
        return;
    };
    if warhead.kratos_damage_text().hidden {
        return;
    }
    let Some((entity, status)) = world.entities().get_with_status(target_id) else {
        return;
    };
    if status.in_limbo() {
        return;
    }
    if world
        .entities()
        .cloak(target_id)
        .is_some_and(|cloak| matches!(cloak.state(), 1 | 2))
    {
        return;
    }
    let coord = crate::sim::movement::ground_pose::object_get_coords(
        entity,
        status.on_bridge(),
        world.resolved_terrain(),
    );
    effects.emit_damage_text(
        world,
        rules,
        DamageTextNotice {
            target_id,
            damage,
            warhead_ref,
            is_now_dead,
            frame: current_frame,
            coord,
        },
    );
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::Simulation;

    fn setup(warhead_ini: &str) -> (RuleSet, Simulation, u64, InternedId) {
        let ini = IniFile::from_str(&format!(
            "[General]\nKratos=yes\n\
             [VehicleTypes]\n0=TANK\n[TANK]\nStrength=200\nArmor=none\nSight=0\n\
             [Warheads]\n0=HE\n1=HID\n\
             [HE]\nVerses=100%\n\
             [HID]\nVerses=100%\nDamageText.Hidden=yes\n{warhead_ini}"
        ));
        let rules = RuleSet::from_ini(&ini).expect("rules parse");
        assert!(rules.kratos());
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let actor = sim
            .spawn_object("TANK", "Americans", 16, 16, 64, &rules)
            .expect("tank spawns");
        let he = sim.intern("HE");
        (rules, sim, actor, he)
    }

    #[test]
    fn damage_end_notice_carries_frame_and_filters_zero_or_hidden_warheads() {
        let (rules, mut sim, actor, he) = setup("");
        let hidden = sim.intern("HID");
        let mut seen = Vec::new();
        {
            let mut sink = |_world: crate::sim::world::ClientWorld<'_>,
                            _rules: &RuleSet,
                            notice: DamageTextNotice| seen.push(notice);
            let mut effects = FrameEffects::default().with_damage_text(&mut sink);

            emit_after_damage(
                sim.client_world(),
                &rules,
                &mut effects,
                actor,
                12,
                he,
                false,
                42,
            );
            emit_after_damage(
                sim.client_world(),
                &rules,
                &mut effects,
                actor,
                0,
                he,
                false,
                43,
            );
            emit_after_damage(
                sim.client_world(),
                &rules,
                &mut effects,
                actor,
                12,
                hidden,
                false,
                44,
            );
        }
        assert_eq!(seen.len(), 1, "zero damage and hidden warhead emit nothing");
        assert_eq!(seen[0].target_id, actor);
        assert_eq!(seen[0].damage, 12);
        assert_eq!(seen[0].warhead_ref, he);
        assert_eq!(seen[0].frame, 42);
    }

    #[test]
    fn limbo_cloak_and_repair_filters_match_kratos_skip_check() {
        let (rules, mut sim, actor, he) = setup("");
        let mut seen = Vec::new();
        {
            let mut sink = |_world: crate::sim::world::ClientWorld<'_>,
                            _rules: &RuleSet,
                            notice: DamageTextNotice| seen.push(notice);
            let mut effects = FrameEffects::default().with_damage_text(&mut sink);

            sim.substrate
                .entities
                .status_mut_for_test(actor)
                .expect("status")
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(true);
            emit_after_damage(
                sim.client_world(),
                &rules,
                &mut effects,
                actor,
                12,
                he,
                false,
                1,
            );
            sim.substrate
                .entities
                .status_mut_for_test(actor)
                .expect("status")
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(false);

            {
                let entity = sim.substrate.entities.get_mut(actor).expect("actor");
                entity.set_cloak_for_test(Some(Box::new(
                    crate::sim::cloak_disguise::CloakRuntime::new(0),
                )));
            }
            for state in [1, 2] {
                sim.substrate
                    .entities
                    .get_mut(actor)
                    .expect("actor")
                    .cloak_mut_for_test()
                    .expect("cloak")
                    .set_state_for_test(state);
                emit_after_damage(
                    sim.client_world(),
                    &rules,
                    &mut effects,
                    actor,
                    12,
                    he,
                    false,
                    2,
                );
            }
            sim.substrate
                .entities
                .get_mut(actor)
                .expect("actor")
                .cloak_mut_for_test()
                .expect("cloak")
                .set_state_for_test(0);
            emit_after_damage(
                sim.client_world(),
                &rules,
                &mut effects,
                actor,
                12,
                he,
                true,
                3,
            );
            emit_after_damage(
                sim.client_world(),
                &rules,
                &mut effects,
                actor,
                -5,
                he,
                false,
                4,
            );
        }
        assert_eq!(seen.len(), 2, "limbo and cloak states 1/2 are skipped");
        assert!(seen[0].is_now_dead);
        assert_eq!(seen[0].frame, 3);
        assert_eq!(seen[1].damage, -5);
        assert_eq!(seen[1].frame, 4);
    }

    #[test]
    fn production_receiver_commit_emits_notice_at_pre_commit_native_frame() {
        let (rules, mut sim, actor, he) = setup("");
        let frame: u32 = 37;
        sim.session_mut_for_test().set_binary_frame_for_test(frame);
        let mut seen = Vec::new();
        {
            let mut sink = |_world: crate::sim::world::ClientWorld<'_>,
                            _rules: &RuleSet,
                            notice: DamageTextNotice| seen.push(notice);
            let mut effects = FrameEffects::default().with_damage_text(&mut sink);
            let mut run = crate::sim::combat::world_receiver::ReceiverRun::default()
                .with_effects(&mut effects);
            let mut pings = Vec::new();
            let event = crate::sim::combat::EntityDamageEvent::area(
                actor,
                20,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                he,
            );
            crate::sim::combat::world_receiver::commit_receiver(
                &mut sim,
                &mut run,
                crate::sim::combat::combat_aoe::AreaDamageReceiver::Entity(event),
                &rules,
                None,
                &mut pings,
            );
            run.finish();
        }
        assert_eq!(seen.len(), 1, "one committed damage emits one notice");
        assert_eq!(seen[0].target_id, actor);
        assert!(seen[0].damage > 0);
        assert_eq!(seen[0].warhead_ref, he);
        assert_eq!(
            seen[0].frame, frame as i32,
            "notice uses the hook's pre-commit frame"
        );
        assert!(!seen[0].is_now_dead);
    }

    #[test]
    fn production_receiver_commit_marks_lethal_damage_as_now_dead() {
        let (rules, mut sim, actor, he) = setup("");
        sim.session_mut_for_test().set_binary_frame_for_test(41);
        let mut seen = Vec::new();
        {
            let mut sink = |_world: crate::sim::world::ClientWorld<'_>,
                            _rules: &RuleSet,
                            notice: DamageTextNotice| seen.push(notice);
            let mut effects = FrameEffects::default().with_damage_text(&mut sink);
            let mut run = crate::sim::combat::world_receiver::ReceiverRun::default()
                .with_effects(&mut effects);
            let mut pings = Vec::new();
            let event = crate::sim::combat::EntityDamageEvent::area(
                actor,
                1_000,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                he,
            );
            crate::sim::combat::world_receiver::commit_receiver(
                &mut sim,
                &mut run,
                crate::sim::combat::combat_aoe::AreaDamageReceiver::Entity(event),
                &rules,
                None,
                &mut pings,
            );
            run.finish();
        }
        assert_eq!(seen.len(), 1);
        assert!(seen[0].damage >= 200);
        assert!(
            seen[0].is_now_dead,
            "a committed killing hit passes NowDead to DamageText"
        );
        assert!(
            sim.entities().get(actor).is_none()
                || sim
                    .entities()
                    .health(actor)
                    .is_none_or(|h| h.current() == 0),
            "the receiver commit actually killed the target"
        );
    }
}
