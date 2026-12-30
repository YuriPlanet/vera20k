//! The phases of one Techno's ReceiveDamage that read or write only a few
//! owners. `commit_entity` runs them in the receiver's order and keeps every
//! call that can damage, remove or command another object.

use super::*;

/// Remember a selected unit of the human player when its receiver is
/// entered (`HouseClass::IsHumanPlayer @ 0x0050B6F0`, which in a campaign
/// also admits a `PlayerControl=yes` house); every other target leaves the
/// list.
///
/// The category column answers for every non-unit before the record is
/// read.
pub(super) fn remember_selected_unit(
    selected_units: &mut Vec<u64>,
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    target_id: u64,
) {
    if !selected_units.is_empty() {
        selected_units.retain(|&id| id != target_id);
    }
    if entities.category_of(target_id).is_some_and(|c| c.is_unit())
        && entities.is_selected(target_id)
        && entities
            .owner_of(target_id)
            .is_some_and(|owner| house_is_human_player(session, houses, owner))
    {
        selected_units.push(target_id);
    }
}

/// Phobos `FootClass_ReceiveDamage_DyingFix` (`0x004D7431`): the hit found the
/// unit sinking, or crashing outside a Magnetron's hold. Techno's own part of
/// the receiver has run, but the unit was lost before, so nothing after it
/// runs a second time.
pub(super) fn foot_already_lost(entities: &EntityStore, target_id: u64) -> bool {
    !entities
        .category_of(target_id)
        .is_some_and(|category| category.is_structure())
        && (entities.sinking_is_active(target_id)
            || entities
                .get(target_id)
                .is_some_and(|entity| entity.crash.is_crashing() && !entity.lift().swap_active()))
}

/// Record the attacker's house on the house whose building was hit, -1 for an
/// attacker without one.
pub(super) fn note_building_attacker(
    entities: &EntityStore,
    houses: &mut Houses,
    building_id: u64,
    attacker_id: u64,
) {
    let Some(victim_owner) = entities.get(building_id).map(|victim| victim.owner()) else {
        return;
    };
    let attacker_house_index = entities
        .get(attacker_id)
        .and_then(|attacker| {
            houses
                .order()
                .iter()
                .position(|owner| *owner == attacker.owner())
        })
        .map_or(-1, |index| index as i32);
    if let Some(owner) = houses.get_mut(&victim_owner) {
        owner
            .strategy_emergency_mut()
            .note_building_attacker(attacker_house_index);
    }
}

/// Whether the target is a unit still inside its war factory, which takes no
/// damage unless defenses are ignored (with Ares, naval yards do not protect).
pub(super) fn sheltered_in_war_factory(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    event: &EntityDamageEvent,
    rules: &RuleSet,
) -> bool {
    !event.receiver_flags.ignore_defenses
        && entities.category_of(event.target_id).is_some_and(|c| c.is_unit())
        && entities
            .get(event.target_id)
            .is_some_and(|unit| unit.seldom.radio_contacts.slot(0).is_some())
        && unit_war_factory_contact(occupancy, entities, interner, event.target_id, rules)
            .is_some_and(|factory| {
                !rules.ares()
                    || !entities
                        .get(factory)
                        .and_then(|building| interner.object_type(building.type_ref(), rules))
                        .is_some_and(|object| object.naval)
            })
}

/// Whether an active Ares firestorm wall section absorbs the hit, which also
/// shortens the firestorm's charge.
pub(super) fn firestorm_wall_absorbs(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    firestorms: &crate::sim::ares_firestorm::FirestormHouses,
    binary_frame: u32,
    event: &EntityDamageEvent,
    rules: &RuleSet,
) -> bool {
    entities.get(event.target_id).is_some_and(|target| {
        !super::super::receiver_call::building_type_gate_returns_zero(
            interner.object_type(target.type_ref(), rules),
            event.receiver_flags,
        )
    }) && ares_firestorm_absorbs_damage(
        entities,
        interner,
        super_weapons,
        firestorms,
        binary_frame,
        event.target_id,
        event.damage,
        rules,
    )
}

/// Whether the hit's warhead refuses this target under its Phobos trigger
/// conditions.
pub(super) fn receive_trigger_refuses(
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    entities: &EntityStore,
    rules: &RuleSet,
    warhead: &WarheadType,
    target_id: u64,
    attacker_id: u64,
) -> bool {
    entities
        .get_with_core(target_id)
        .is_some_and(|(target, core)| {
            warhead_trigger_refuses(
                interner,
                houses,
                rules,
                warhead,
                target,
                core.health(),
                (attacker_id != 0).then_some(attacker_id),
            )
        })
}

/// The timer change a Psychedelic hit makes, and whether it turns its target
/// berserk.
pub(super) fn psychedelic_onset(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    event: &EntityDamageEvent,
    raw_value: Option<i32>,
) -> (Option<receiver_health::PsychedelicTransition>, bool) {
    let Some(raw_value) = raw_value else {
        return (None, false);
    };
    let target = entities.get(event.target_id);
    let berserk = entities.berserk(event.target_id);
    let transition = receiver_health::psychedelic_transition(
        rules,
        rules.warhead(interner.resolve(event.warhead_ref)),
        berserk.timer(),
        raw_value,
    );
    let starts_berserk =
        transition.activates && target.is_some_and(|_| !berserk.is_active());
    (Some(transition), starts_berserk)
}

/// PostMortem's restore (`0x00701F60`, `0x00701F67`): the target lives on at
/// one health point with its death fuse armed.
///
/// RecordKill already consumed this exact-zero attribution in the shared
/// RecordTheKill receiver before the PostMortem Destroy hook. Native retains
/// no killer on the restored object: a fresh null-source timer expiry must
/// stay uncredited, while a later sourced lethal hit captures anew.
pub(super) fn restore_post_mortem(
    entities: &mut EntityStore,
    target_id: u64,
    current_frame: i32,
    duration_frames: i32,
) {
    let (target, mut hot) = entities
        .hot_slot_mut(target_id)
        .expect("PostMortem exact-zero callbacks retain the represented target");
    target.seldom.kill_record.clear();
    target
        .building
        .pending_c4_detonation
        .arm_post_mortem(current_frame, duration_frames);
    let (status, health) = hot.status_and_health_mut();
    status.lifecycle_mut().restore_alive();
    health.set(1);
    status.death_mut().restore();
}

/// Whether a computer house answers for its `ToProtect=` target.
pub(super) fn protected_techno_responds(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    target_id: u64,
) -> bool {
    entities.get_if_object_alive(target_id).is_some_and(|target| {
        interner
            .object_type(target.type_ref(), rules)
            .is_some_and(|object| object.to_protect)
            && houses.contains_key(&target.owner())
            && !owner_is_human(session, houses, target.owner())
    })
}

/// The type's own `DamageSound=` at the target's Location.
pub(super) fn damage_sound(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    target_id: u64,
) -> Option<SimSoundEvent> {
    let target = entities.get(target_id)?;
    let object = interner.object_type(target.type_ref(), rules)?;
    if rules.phobos() && object.disable_damage_sound() {
        return None;
    }
    Some(SimSoundEvent::VocAtCoord {
        sound_id: rules.sound_name(object.damage_sound()?),
        coordinate: crate::sim::movement::ground_pose::position_world_coord(&target.position),
        flags: 0,
    })
}

/// The global building damage sound, for a building without its own. Phobos
/// `DisableDamageSound` also skips it (`Ext/BuildingType/Hooks.cpp:389-411`,
/// hook `0x4426DB` returns `0x44270B`).
pub(super) fn building_damage_sound(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    target_id: u64,
) -> Option<SimSoundEvent> {
    let target = entities.get(target_id)?;
    let object = interner.object_type(target.type_ref(), rules)?;
    if (rules.phobos() && object.disable_damage_sound()) || object.damage_sound().is_some() {
        return None;
    }
    Some(SimSoundEvent::VocAtCoord {
        sound_id: rules.sound_name(rules.general.building_damage_sound()?),
        coordinate: crate::sim::movement::ground_pose::position_world_coord(&target.position),
        //4426E1 PUSH0 before750E20 at442706 (same executed owner).
        flags: 0,
    })
}

/// A human player's unit turning Yellow speaks on 30 rolls in 100. The roll is
/// spent for every type with `VoiceFeedback=`, and the line is picked by a
/// second draw whether or not sounds are played.
pub(super) fn yellow_voice_feedback(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    main_rng: &mut crate::sim::rng::SimRng,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    target_id: u64,
) -> Option<SimSoundEvent> {
    let (target, status) = entities.get_with_status(target_id)?;
    let object = interner.object_type(target.type_ref(), rules)?;
    if object.voice_feedback.is_empty()
        || main_rng.next_range_i32_inclusive(0, 99) >= 0x1E
        || !house_is_human_player(session, houses, target.owner())
    {
        return None;
    }
    let index = (main_rng.next_u32() % object.voice_feedback.len() as u32) as usize;
    let mut position = target.position;
    position.put_location(crate::sim::movement::ground_pose::object_get_coords(
        target,
        status.on_bridge(),
        terrain,
    ));
    Some(SimSoundEvent::voc_at(
        rules.sound_name(&object.voice_feedback[index]),
        &position,
    ))
}

/// Whether the hit reaches Uncloak in its native slot.
///
/// Phobos `TechnoClass_ReceiveDamage_Decloak @ 0x00702819` replaces the
/// retail call with a per-warhead switch: only an admitting warhead reaches
/// `Uncloak(false)`, and a missing extension skips it. Ares
/// (1004AB68..1004AB88) returns702823 for result0, skipping Uncloak even when
/// no extension effect is configured or admitted.
pub(super) fn uncloaks_when_hit(
    entities: &EntityStore,
    rules: &RuleSet,
    warhead: Option<&WarheadType>,
    state: damage::DamageState,
    target_id: u64,
) -> bool {
    (!rules.ares() || state != damage::DamageState::Unaffected)
        && (!rules.phobos()
            || warhead.is_some_and(|warhead| rules.decloak_damaged_targets_for(warhead)))
        && entities
            .cloak(target_id)
            .is_some_and(|cloak| matches!(cloak.state(), 1 | 2))
}

/// Latch that an enemy has hit this object, writing only on the first hit.
pub(super) fn latch_enemy_hit(entities: &mut EntityStore, target_id: u64) {
    if entities
        .get(target_id)
        .is_some_and(|target| !target.seldom.ai_sell_repair.was_attacked_by_enemy())
        && let Some(target) = entities.get_mut_if_object_alive(target_id)
    {
        target.seldom.ai_sell_repair.hit_by_enemy();
    }
}

/// Whether the surviving target's damage smoke must be started, kept or
/// stopped for the state this hit left it in.
pub(super) fn damage_smoke_is_due(
    substrate: &ObjectSubstrate,
    target_id: u64,
    state: damage::DamageState,
) -> bool {
    matches!(
        state,
        damage::DamageState::Yellow | damage::DamageState::Red
    ) || substrate.entities.get(target_id).is_some_and(|target| {
        target.seldom.damage_smoke_system_id.system().is_some()
            || substrate
                .particle_systems
                .presented_damage_smoke(target_id)
                .is_some()
    })
}

/// Who the target retaliates against. Ares 3.0
/// TechnoClass_ReceiveDamage_OpenTopped (1004AD10, hook 0x702A38): a source
/// riding an open-topped transport (+0x82, +0x11C) hands the whole retaliation
/// decision to that transport.
pub(super) fn retaliation_source(entities: &EntityStore, rules: &RuleSet, attacker_id: u64) -> u64 {
    if !rules.ares() {
        return attacker_id;
    }
    entities
        .get(attacker_id)
        .filter(|source| source.passenger_role().in_open_transport())
        .and_then(|source| source.passenger_role().transporter())
        .unwrap_or(attacker_id)
}

/// Whether the warhead leaves its target in place. Ares
/// TechnoClass_ReceiveDamage_PreventScatter (hook 0x702CFE) replaces the
/// Scatter call itself for a `PreventScatter=yes` warhead.
pub(super) fn prevents_scatter(rules: &RuleSet, warhead: Option<&WarheadType>) -> bool {
    rules.ares()
        && warhead
            .and_then(WarheadType::ares_combat)
            .is_some_and(|combat| combat.prevent_scatter())
}

/// Whether the hit counts as hostile: an Ares `Malicious=no` warhead does not.
pub(super) fn hit_is_malicious(rules: &RuleSet, warhead: Option<&WarheadType>) -> bool {
    !rules.ares()
        || warhead
            .and_then(WarheadType::ares_combat)
            .is_none_or(|combat| combat.malicious())
}

/// The building a dying unit's own bunker link (`+0x2E4`, `0x00737D97`) names.
pub(super) fn dying_unit_bunker(entities: &EntityStore, unit_id: u64) -> Option<u64> {
    let bunker = entities.get(unit_id)?.bunker.link().installed_in()?;
    entities
        .get(bunker)
        .is_some_and(|building| building.category().is_structure())
        .then_some(bunker)
}

/// Whether a killed building outlives the blow. Case 4 UnInits a building, and
/// runs AfterDestruction (`0x0044269A`, `0x004426A2`), only while its death
/// fuse has time left (`0x0044266B..0x00442690`); otherwise it stays alive at
/// Health 0 until its Update retires it (`0x00440072..0x004400F1`).
pub(super) fn building_outlives_blow(
    entities: &EntityStore,
    building_id: u64,
    binary_frame: u32,
) -> bool {
    entities.get(building_id).is_some_and(|building| {
        !building
            .building
            .pending_c4_detonation
            .has_time_left(binary_frame as i32)
    })
}

/// Whether the target is a building that is still an object.
pub(super) fn is_live_building(entities: &EntityStore, target_id: u64) -> bool {
    entities
        .get_with_status(target_id)
        .is_some_and(|(target, status)| {
            target.category().is_structure() && status.is_object_alive()
        })
}

/// Result 2 (NowYellow) enters at 0x004426AC: a live building's set
/// NaturalParticleSystem= link (+0x30C) has its spawn timer (+0xE8)
/// multiplied by 1.5.
pub(super) fn slow_natural_particles(substrate: &mut ObjectSubstrate, target_id: u64) {
    if is_live_building(&substrate.entities, target_id)
        && let Some(system) = substrate
            .entities
            .get(target_id)
            .and_then(|building| building.building.natural_particle_system.system())
        && let Some(system) = substrate.particle_systems.get_mut(system)
    {
        system.slow_spawning_at_yellow();
    }
}

/// Whether a Foot's current mission sends it idle when a source hits it:
/// FootClass (`0x004D746D..0x004D74C7`) does this for a teamless Foot whose
/// MissionControl sets `NoThreat=` and clears `Zombie=` (`0x005B3A00` +4,
/// +5). Retail `[Harmless]` is such a mission.
pub(super) fn idles_when_hit(entities: &EntityStore, rules: &RuleSet, target_id: u64) -> bool {
    entities
        .get_with_hot(target_id)
        .is_some_and(|(target, hot)| {
            matches!(
                target.category(),
                EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
            ) && crate::sim::mission::control::current_control(rules, &hot.mission())
                .is_some_and(|entry| entry.no_threat && !entry.zombie)
        })
}

/// InfantryClass (`0x00518BF2..0x00518C3F`): a computer's `Engineer=` man
/// whose Get_Mission (vt+0x184) is Guard or Area_Guard queues Hunt, with or
/// without a source.
pub(super) fn queue_engineer_hunt(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    target_id: u64,
) {
    let hunts = entities
        .get_with_hot(target_id)
        .is_some_and(|(target, hot)| {
            !owner_is_human(session, houses, target.owner())
                && interner
                    .object_type(target.type_ref(), rules)
                    .is_some_and(|object| object.engineer)
                && matches!(
                    hot.mission().effective().known(),
                    Some(MissionType::Guard | MissionType::AreaGuard)
                )
        });
    if hunts && let Some((target, mission)) = entities.get_mut_with_mission(target_id) {
        queue_entity_mission_deferred(target, mission, MissionId::from_known(MissionType::Hunt));
    }
}

/// The infantry fear ladder, for a man hurt by `damage`.
pub(super) fn frighten_infantry(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    target_id: u64,
    damage: i32,
    has_source: bool,
) {
    if let Some((target, health)) = entities.get_mut_with_health(target_id)
        && let Some(object) = interner.object_type(target.type_ref(), rules)
    {
        let health = *health;
        infantry::apply_fear_from_damage(
            object,
            target,
            health,
            damage,
            has_source,
            rules.general.condition_red,
            rules.general.condition_yellow,
        );
    }
}

/// The warning a damaged ore miner raises for its owner.
pub(super) fn ore_miner_warning(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    target_id: u64,
) -> Option<UnderAttackEvent> {
    let target = entities
        .get_if_object_alive(target_id)
        .filter(|target| target.category().is_unit())?;
    interner
        .object_type(target.type_ref(), rules)?
        .harvester
        .then(|| UnderAttackEvent {
            rx: target.position.rx(),
            ry: target.position.ry(),
            owner: target.owner(),
            victim_type: target.type_ref(),
            own_alert: true,
            line: crate::sim::combat::UnderAttackLine::OreMiner,
        })
}

/// The armor divisors a shielded target's shield takes the hit with; none for
/// a target without a shield.
pub(super) fn shield_divisors(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    target_id: u64,
) -> Option<damage::DefenceDivisors> {
    let target = entities
        .get_if_object_alive(target_id)
        .filter(|target| target.seldom.shield.is_some())?;
    Some(super::super::receiver_divisors(
        target,
        interner.object_type(target.type_ref(), rules),
        rules,
        interner,
        houses,
        target.phobos_armor_multiplier(),
    ))
}

/// The house a hit comes from: the call's own, else its attacker's owner.
pub(super) fn source_house(
    entities: &EntityStore,
    event: &EntityDamageEvent,
) -> Option<InternedId> {
    event.source_house.or_else(|| {
        entities
            .get(event.attacker_id)
            .map(|attacker| attacker.owner())
    })
}

/// The source's Location; none for a source that is no longer an object.
pub(super) fn source_location(entities: &EntityStore, source_id: u64) -> Option<(i32, i32)> {
    if source_id == RAD_NO_ATTACKER {
        return None;
    }
    let source = entities.get_if_object_alive(source_id)?;
    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&source.position);
    Some((x, y))
}
