//! Techno identity and component construction, before store/Reveal admission.
//!
//! Map import keeps authored identity/health/placement; live and held runtime
//! callers share one constructor. Child allocation still belongs to the parent
//! store transaction in world_spawn, after these manager descriptors exist.

use super::GeneratedTechnoInitError;
use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::animation::{Animation, SequenceKind};
use crate::sim::ares_veterancy::apply_ares_academy;
use crate::sim::combat::Health;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::{GameEntity, TechnoConstructorInit};
use crate::sim::houses::Houses;
use crate::sim::intern::{InternKey, InternedId, StringInterner};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::vision::sight_radius;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::sim_house_ownership::owner_is_human;

/// Grants the type projection its write to the actor's retained house-count inputs.
pub(in crate::sim) struct TypeProjectionWrite(());

/// Existing initialization differences are explicit here. In particular map
/// import currently omits Ship state and Fly Idle setup.
/// This is a Rust compatibility policy, not a claim of native equivalence.
#[derive(Clone, Copy)]
pub(super) enum ComponentOrigin {
    Authored {
        sub_cell: u8,
        bridge_deck: Option<u8>,
    },
    Runtime,
}

/// Actual receiver's constructor type; unlike the name-only convenience
/// lookup, this preserves GetTechnoType's class registry (Infantry51FAF0).
pub fn entity_object_type<'r>(
    interner: &StringInterner,
    entity: &GameEntity,
    rules: &'r RuleSet,
) -> Option<&'r ObjectType> {
    interner.object_type_in_category(entity.type_ref(), entity.category().into(), rules)
}

/// Eligibility helper FUN_00413CD0: only an actual InfantryType's Civilian+EC1 and
/// the instance's clear nominal-survivor+6D9 qualify. Neither health nor
/// limbo adds a gate. Shared by Fly evacuation and Aircraft DOCK_NOW;
/// source: original gamemd.exe instructions.
pub(crate) fn is_evacuation_civilian(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        entity.category() == EntityCategory::Infantry
            && !entity.is_nominal_survivor()
            && entity_object_type(interner, entity, rules).is_some_and(|object| object.civilian)
    })
}

pub(super) fn construct_runtime_techno<'k>(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope_depth: u32,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &Houses,
    type_id: impl Into<InternKey<'k>>,
    owner: impl Into<InternKey<'k>>,
    rx: u16,
    ry: u16,
    facing: u8,
    z: u8,
    rules: &RuleSet,
    init: TechnoConstructorInit,
) -> Result<Option<(GameEntity, crate::sim::entity_store::HotRow)>, GeneratedTechnoInitError> {
    let type_id = type_id.into();
    let Some(obj) = interner.key_object_type(type_id, rules) else {
        return Ok(None);
    };
    let owner = interner.intern_key(owner.into());
    let type_id = interner.intern_key(type_id);
    construct_resolved_runtime_techno(
        substrate,
        interner,
        session,
        object_placement_scope_depth,
        rng,
        native_unique_ids_slot,
        houses,
        obj,
        type_id,
        owner,
        rx,
        ry,
        facing,
        z,
        rules,
        init,
    )
}

/// Whether Phobos' `BuildingStartFacing` rules a building's start direction:
/// the extension plays and the object is a structure that is not a laser
/// fence. Phobos skips `AbstractFlags::Foot` and a `LaserFence` type and reads
/// the value through `BuildingClass`; these keys describe a building, so only a
/// structure takes them.
pub(crate) fn structure_start_facing_applies(
    obj: &ObjectType,
    category: EntityCategory,
    rules: &RuleSet,
) -> bool {
    rules.phobos() && category == EntityCategory::Structure && !obj.laser_fence
}

/// Phobos `[General] BuildingStartFacing[.Random]` with a BuildingType's
/// `StartFacing[.Random]` override (`src/Ext/Building/Hooks.cpp`,
/// `BuildingStartFacing`). gamemd takes a building's start direction from the
/// caller's `DirType` at `TechnoClass::Unlimbo` (`0x006F6D9A` `mov ah,[esp+0x30]`
/// feeds the `0x006F6DA5` store; Phobos' hook at `0x006F6D9E` replaces AH), and
/// the construction and selling missions
/// reset it from the dormant `BuildingType+0xED8` byte, which retail data
/// leaves at 0; the three Phobos hooks feed this value there instead
/// (`0x449AFE`, `0x449DAA`, `0x449DE9`). `None` leaves the caller's `facing`
/// alone, which is what a stock game and a map-authored object keep
/// (`BuildingExt::IsCreatedFromMapFile`) — map import builds its entities
/// through the authored path, not this constructor.
///
/// The value is decided once here, at construction, and cached in the
/// entity's body facing, as Phobos caches it in `ConstructionStartFacing`:
/// Unlimbo keeps it, the construction mission's ready step writes it back, and
/// a refused placement's retry draws no second time.
fn structure_start_facing(
    obj: &ObjectType,
    category: EntityCategory,
    rules: &RuleSet,
    rng: &mut SimRng,
) -> Option<u8> {
    if !structure_start_facing_applies(obj, category, rules) {
        return None;
    }
    if obj
        .start_facing_random()
        .unwrap_or(rules.general.building_start_facing_random)
    {
        // `ScenarioClass::Instance->Random.RandomRanged(0, 255)`, cached on the
        // instance: one draw per building.
        return Some(rng.next_range_i32_inclusive(0, 255) as u8);
    }
    // `R->CH(static_cast<BYTE>(facing))` truncates, as this cast does.
    Some(
        obj.start_facing()
            .unwrap_or(rules.general.building_start_facing) as u8,
    )
}

/// Type::CreateInstance (FactoryStart4C9C70) consumes the selected typed
/// pointer. Both broad-name and typed callers share this constructor body.
pub(super) fn construct_resolved_runtime_techno(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    object_placement_scope_depth: u32,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    houses: &Houses,
    obj: &ObjectType,
    type_iid: InternedId,
    owner_iid: InternedId,
    rx: u16,
    ry: u16,
    facing: u8,
    z: u8,
    rules: &RuleSet,
    init: TechnoConstructorInit,
) -> Result<Option<(GameEntity, crate::sim::entity_store::HotRow)>, GeneratedTechnoInitError> {
    // Native class constructors copy signed type Strength unchanged.
    // Original copy slices: object_health corpus / constructors.
    let health = Health::new(obj.strength);
    let category = EntityCategory::from(obj.category);
    // A building's constructor direction comes from its rules rather than the
    // caller while Phobos plays; see `structure_start_facing`.
    let facing = structure_start_facing(obj, category, rules, &mut *rng).unwrap_or(facing);
    let uses_voxel = GameEntity::object_uses_voxel(interner.resolve(type_iid), obj, rules);
    let sight_range = sight_radius(obj.sight, rules.ares());
    let stable_id = substrate.allocate_stable_id();
    let techno_ctor_random_word = super::resolve_techno_constructor_word(&mut *rng, init, None)?;
    let native_unique_id = next_native_runtime_id(native_unique_ids_slot);

    let (mut ge, mut hot) = GameEntity::new_at_frame_from_constructor_word(
        stable_id,
        native_unique_id,
        rx,
        ry,
        z,
        facing,
        owner_iid,
        health,
        type_iid,
        category,
        0, // veterancy = rookie for production spawns
        sight_range,
        uses_voxel,
        session.binary_frame(),
        techno_ctor_random_word,
    );

    Simulation::install_techno_components(
        &mut *interner,
        session,
        houses,
        &mut *rng,
        &mut substrate.spawn_managers,
        &mut substrate.capture_managers,
        &mut ge,
        &mut hot,
        Some(obj),
        rules,
        ComponentOrigin::Runtime,
    );
    // Ares ApplyAcademy10020750 closes each class's InitFromType hook,
    // after the spy veterancy above; a map's authored objects are read
    // inside the A8E7AC scope, which skips it.
    if rules.ares() {
        apply_ares_academy(
            &substrate.entities,
            &*interner,
            object_placement_scope_depth,
            houses,
            &mut ge,
            obj,
            rules,
        );
    }
    // Ares TechnoClass_Init_1 (1004A530, hook 0x6F407D): an object
    // constructed inside the A8E7AC scope after frame 0 (a conversion
    // or deploy product) never makes an InitialPayload. A map's authored
    // objects are constructed at frame 0 (`sim::ares_transports`).
    if rules.ares()
        && object_placement_scope_active(object_placement_scope_depth)
        && session.binary_frame() != 0
    {
        ge.seldom.ares.ares_initial_payload.mark_created();
    }
    Ok(Some((ge, hot)))
}

/// Phobos `TechnoClass_Init` (`0x6F42F7`): whether a new techno's first
/// passive scan is spread, and by how many frames.
///
/// The hook arms the object's targeting timer for `45 + RandomFactor` with
/// `RandomFactor = Scenario RandomRanged(0, 15)` when the global switch (or
/// the type's own) applies and the owner is not human, or `DistributeTargeting
/// Frame.AIOnly=` is off (`src/Ext/Techno/Hooks.cpp`). VERA draws the factor
/// only for a techno the feature spreads, so a game that leaves it off keeps
/// the original RNG stream; Phobos draws one for every techno it initializes.
fn distribute_targeting_frame_extra(
    ge: &GameEntity,
    obj: Option<&ObjectType>,
    session: &ScenarioSession,
    houses: &Houses,
    rng: &mut SimRng,
    rules: &RuleSet,
) -> Option<u32> {
    let obj = obj?;
    if !rules.phobos() {
        return None;
    }
    let enabled = obj
        .distribute_targeting_frame()
        .unwrap_or(rules.general.targeting_delays.distribute_targeting_frame);
    if !enabled {
        return None;
    }
    if rules
        .general
        .targeting_delays
        .distribute_targeting_frame_ai_only
        && owner_is_human(session, houses, ge.owner())
    {
        return None;
    }
    Some(rng.next_range_i32_inclusive(0, 15) as u32)
}

impl Simulation {
    pub(super) fn install_techno_components(
        interner: &mut StringInterner,
        session: &ScenarioSession,
        houses: &Houses,
        rng: &mut SimRng,
        spawn_managers: &mut crate::sim::spawn_manager::SpawnManagerStore,
        capture_managers: &mut crate::sim::capture_manager::CaptureManagerStore,
        ge: &mut GameEntity,
        hot: &mut crate::sim::entity_store::HotRow,
        obj: Option<&ObjectType>,
        rules: &RuleSet,
        origin: ComponentOrigin,
    ) {
        let category = ge.category();
        let initial = hot.body_facing().destination();
        let uses_voxel = ge.is_voxel();
        // Phobos attaches the type's AttachEffect.AttachTypes at creation,
        // before the object can be observed or act. The list mutably borrows
        // the entity, so the gate's target facts are read first. The owner
        // country's list attaches in the same step, as
        // `TechnoExt::InitializeAttachEffects` does.
        let mut attached = 0;
        if let Some(obj) = obj {
            let mut initial = crate::sim::attach_effect::AttachEffectList::default();
            let invulnerability = ge.invulnerability().copied();
            let frame = session.binary_frame();
            let incoming = crate::sim::attach_effect::AttachEffectDurationFactors {
                firepower: 1.0,
                armor: f64::from_bits(ge.armor_multiplier().bits()) * ge.phobos_armor_multiplier(),
            };
            attached = crate::sim::attach_effect::attach_initial_effects(
                &mut initial,
                category.into(),
                invulnerability.as_ref(),
                obj,
                rules,
                frame,
                None,
                &[],
                incoming,
            );
            if let Some(country) = houses.get(&ge.owner()).and_then(|house| house.country()) {
                let country = interner.resolve(country).to_owned();
                attached += crate::sim::attach_effect::attach_country_effects(
                    &mut initial,
                    category.into(),
                    invulnerability.as_ref(),
                    obj,
                    rules,
                    frame,
                    &country,
                    &[],
                    incoming,
                );
            }
            ge.set_phobos_attach_effects(initial);
        }
        if attached > 0 {
            ge.recalculate_phobos_stat_multipliers(rules.attach_effect_types().types());
        }
        // InitManagers6F3F40 classifies the owner after construction; it does
        // not manufacture either discovery-history byte. The launch-owned
        // current house is distinct from the notification/viewer binding.
        let owner_is_playing = session.current_house() == Some(ge.owner());
        ge.seldom.discovery.classify_owner(owner_is_playing);

        if rules.ares() {
            ge.initialize_factory_country(houses.get(&ge.owner()).and_then(|house| {
                crate::sim::factory_owners::parent_or_self_country(
                    rules,
                    interner.resolve(house.house_type_id()),
                )
            }));
        }

        // Building InitManagers442C48..442C5C records the owner's Country
        // array index (+0xB8), not its House registration index. Capture and
        // snapshot restoration retain this value; only construction runs here.
        if category == EntityCategory::Structure
            && let Some(country) = houses.get(&ge.owner()).and_then(|house| house.country())
            && let Some(index) = rules.country_index(interner.resolve(country))
        {
            ge.initialize_building_loss_index(i32::from(index.0));
        }

        ge.refresh_type_projection(obj, rules);
        // Phobos `TechnoClass_Init` (`Hooks.cpp:297..301`): allocate the
        // ShieldClass only when the bound type resolves and its `Strength` is
        // above zero; `SetHP(InitialStrength.Get(Strength))` clamps at creation.
        if let Some(object) = obj
            && let Some(name) = object.shield_type()
            && let Some(ty) = rules.shield_type(name)
            && ty.strength() > 0
        {
            let state = crate::sim::shield::ShieldState::new(
                name.to_owned(),
                ty.initial_strength(),
                ty.strength(),
            );
            ge.seldom.shield = Some(Box::new(state));
        }
        // The class constructor's one `+0x388` rate write (`Set_ROT`): `ROT=`
        // for a unit (`0x00735579`), an aircraft (`0x00413FE7`) and a building
        // (`BuildingClass::Init`, `0x00442CA5`, without testing `Turret=`: a
        // turretless building's `+0x388` is the body Mission_Attack aims and
        // ReceiveDamage's retaliation turns); 127 for infantry (`0x00517BC5`).
        if let Some(obj) = obj {
            hot.configure_body_facing_rot(category, obj.turret_rot);
        }
        if let Some(obj) = obj.filter(|obj| GameEntity::type_has_secondary_facing(obj, category)) {
            // Ares 3.0 UnitClass_CTOR_TurretROT (1004BC40, hook 0x735584) and
            // AircraftClass_Init_TurretROT (10048AC0, hook 0x413FFA) give the
            // secondary controller `TurretROT=`, else `ROT=`.
            let rot = if rules.ares()
                && matches!(category, EntityCategory::Unit | EntityCategory::Aircraft)
            {
                obj.secondary_turn_rate()
            } else {
                obj.turret_rot
            };
            let mut secondary = crate::sim::movement::FacingClass::new(initial, rot);
            if category == EntityCategory::Aircraft {
                // Aircraft413FD2..414015 supplies ROT to BOTH controllers;
                // Unlimbo414310 -> Foot4D7170 -> Techno6F6DAA snaps Primary;
                // Aircraft414417 snaps Secondary. Both timers retain this frame.
                let frame = session.binary_frame();
                hot.body_facing_mut().snap(initial, frame);
                secondary.snap(initial, frame);
            }
            ge.barrel_facing = Some(secondary);
        }
        if category == EntityCategory::Infantry {
            match origin {
                ComponentOrigin::Authored { sub_cell, .. } => {
                    ge.seldom.sub_cell.hold(sub_cell);
                    let (lx, ly) = crate::util::lepton::subcell_lepton_offset(ge.sub_cell());
                    ge.position.put_cell_offset(lx, ly);
                }
                ComponentOrigin::Runtime => {
                    // Infantry51DFF0 chooses the spot only at Unlimbo, from
                    // the caller's actual XY/Z and live occupation bytes.
                    // Constructor-held objects reserve no spot and retain
                    // their requested XY until the shared placement boundary.
                    ge.seldom.sub_cell.release();
                }
            }
        }
        // SHP vehicles also need animation for walk/attack frame cycling.
        if !uses_voxel && (category == EntityCategory::Unit || category == EntityCategory::Aircraft)
        {
            ge.animation = Some(Animation::new(SequenceKind::Stand));
        }
        let Some(obj) = obj else {
            install_authored_bridge(ge, hot, origin);
            return;
        };
        if category == EntityCategory::Structure {
            // Building43BCBD..43BCD0 calls Radio65AE60 with the signed
            // NumberOfDocks floored at one. Both authored and runtime objects
            // own their actual slots before any scan or HELLO. Original
            // constructor controls: tools/spatial_oracle/refinery_dock.json.
            *ge.seldom.radio_contacts =
                crate::sim::radio::Contacts::with_capacity(obj.dock_contact_capacity() as usize);
        }
        // Unit constructor735678 and InitFromType74689B initialize the empty
        // Gunner through the shared selector, including its charge-type gate.
        if category == EntityCategory::Unit && obj.gunner {
            ge.set_gunner_weapon(0, obj, rules.ares());
        }
        ge.initialize_voxel_recoil(obj.recoil);
        if category == EntityCategory::Structure && obj.gate {
            ge.building.building_gate = Some(
                crate::sim::game_entity::BuildingGateRuntime::at_frame(session.binary_frame()),
            );
        }
        if category == EntityCategory::Structure && obj.bunker {
            ge.building.bunker_runtime =
                Some(crate::sim::docking::bunker_install::BunkerRuntime::idle());
        }
        // BuildingClass::Init_Managers, from the constructor (`0x0043BB29`):
        // no Buildup SHP clears the AI sale byte (`0x00442CBC`).
        if category == EntityCategory::Structure {
            ge.bind_building_construction_control(rules.buildup_control(&obj.id));
            // Ares' sale rate, which the body folds into its hash once bound.
            if rules.ares_form() {
                ge.bind_building_sell_rate(rules.buildup_sell_rate(&obj.id));
            }
            if matches!(origin, ComponentOrigin::Authored { .. }) {
                let now = session.binary_frame() as i32;
                let mut stage = crate::sim::stage::StageClass::constructed(now);
                ge.initialize_building_idle_body(&mut stage, now);
                debug_assert_eq!(stage, crate::sim::stage::StageClass::constructed(now));
            }
        }
        ge.seldom
            .ai_sell_repair
            .construct(category == EntityCategory::Structure && rules.has_buildup(&obj.id));
        // Every Foot constructor allocates, constructs and links its type's
        // locomotor without a Speed test: InfantryClass's `0x00517A50` at
        // `0x517B44..0x517BBA`, UnitClass's at `0x007354CE..0x00735566`,
        // AircraftClass's at `0x00413DB1..0x00413E2C`. A zero-`Speed=` Jumpjet
        // Unit is a Foot with an instance all the same; Structures own none.
        if category.is_foot() {
            ge.locomotor = Some(LocomotorState::from_object_type(
                obj,
                session.binary_frame(),
            ));
            if matches!(origin, ComponentOrigin::Runtime)
                && ge
                    .locomotor
                    .as_ref()
                    .is_some_and(|locomotor| locomotor.active_kind() == LocomotorKind::Ship)
            {
                ge.locomotor
                    .as_mut()
                    .unwrap()
                    .ensure_installed_track_state();
            }
        }
        // Building InitManagers442C81..442C92 and the concrete Foot
        // constructors select InitialAmmo unless it is
        // exactly -1; otherwise Ammo. Chrono reinforcement65EC30 also reads
        // and decrements this count for ground Units (ammo module evidence).
        if matches!(
            category,
            EntityCategory::Unit
                | EntityCategory::Infantry
                | EntityCategory::Aircraft
                | EntityCategory::Structure
        ) {
            ge.initialize_ammo_from_type(obj);
        }
        // InitManagers6F40FC..6F414E: a weapon-0 Parasite warhead owns its
        // ParasiteClass (Foot+69C) from construction, not from the first shot.
        if crate::sim::combat::parasite::type_allocates_parasite(
            rules,
            obj,
            category,
            ge.veterancy.rank(),
        ) {
            ge.parasite_mut().allocate_class(session.binary_frame());
        }
        install_authored_bridge(ge, hot, origin);

        // Cargo+114 is independent of Building occupants+684 (Ctor43B8DC).
        if obj.passengers > 0 {
            ge.passenger_role_mut()
                .install_hold(obj.passengers as u32, obj.size_limit);
        }

        // TechnoClass::Init_Managers — manager-owned children are committed
        // after this parent enters the limbo store and before its Unlimbo.
        if let Some(manager) = crate::sim::capture_manager::init_capture_manager(obj, rules) {
            capture_managers.install(ge.stable_id(), manager);
        }
        ge.set_temporal(crate::sim::temporal::init_temporal(obj, rules));
        if let Some(manager) = crate::sim::spawn_manager::init_spawn_manager(
            obj,
            rules,
            interner,
            session.binary_frame(),
        ) {
            spawn_managers.install(ge.stable_id(), *manager);
        }
        // 0x006F41FE..0x006F4271: a CanDisguise=/PermaDisguise= type (stock
        // SPY) starts disguised as its owner, wearing the Rules disguise
        // of the owner's side (House+0x1E8: 0, 1, else Third). Native has
        // no owner guard; a Techno without a represented house is a
        // fixture case. Rust never re-runs this InitFromType tail (Unit
        // slot +0x24 can); only retail [SPY], an Infantry, sets the keys.
        // Ares 3.0 Sides_Disguise (1002F9C0, hook 0x6F422F) wears the owner
        // house's GetDisguise instead, which `side_disguise` answers.
        if obj.can_disguise
            && obj.perma_disguise
            && let Some(side) = houses.get(&ge.owner()).map(|h| h.side_index())
        {
            let worn = match rules.side_disguise(side) {
                Some(value) => value.map(|name| interner.intern(name)),
                None => rules.general.infantry_disguises[match side {
                    0 => 0,
                    1 => 1,
                    _ => 2,
                }]
                .as_deref()
                .map(|name| interner.intern(name)),
            };
            let owner = ge.owner();
            let frame = session.binary_frame();
            ge.disguise_mut(frame).wear_from_construction(worn, owner);
        }
        // After the managers, InitFromType makes the object veteran
        // (`SetVeteran(1)`, `0x00750090`) where its house's spies entered a
        // factory (`sim::spy_infiltration`): a `Trainable=` infantryman after
        // a barracks (`+0x2BF`, `0x00517D20..0x00517D51`); after a war
        // factory (`+0x2C0`) a `Trainable=` unit that is not `Naval=` (the
        // constructor `0x0073563D..0x00735678` and InitFromType
        // `0x00746860..0x0074689B` alike) and such a building that undeploys
        // (`BuildingClass::Init_Managers`, `0x00442CD8..0x00442D0F`).
        // Country list membership runs first and has no Trainable/Naval
        // restriction: Infantry517CE7, Unit735604/746827, and the reached
        // Aircraft InitFromType413F98 called by constructor413E2E.
        // Aircraft read VeteranAircraft but neither of the spy flags below.
        // Ares Building Init_Managers442D1B ->100236D0 adds the current
        // Country's retained VeteranBuildings membership, also without a
        // Trainable gate. The shared Rules query owns all four categories.
        // Evidence: tools/rules_oracle/{country_veterancy,ares_country_veterancy}.md.
        let house = houses.get(&ge.owner());
        if let Some(house) = house
            && rules.country_starts_veteran(interner.resolve(house.house_type_id()), obj)
        {
            ge.veterancy.set_veteran();
        }
        let veteran = obj.trainable
            && house.is_some_and(|house| match category {
                EntityCategory::Infantry => house.veteran_infantry(),
                EntityCategory::Unit => house.veteran_units() && !obj.naval,
                EntityCategory::Structure => {
                    house.veteran_units() && !obj.naval && obj.undeploys_into.is_some()
                }
                _ => false,
            });
        // Ares 3.0 100237C0, 10023600 and 100236D0 (hooks 0x00735678 and
        // 0x0074689B, 0x00413FD2, 0x00442D1B): the owner's SpyEffect
        // veterancy (HouseExt +0x48..+0x4A, `sim::spy_infiltration`) makes a
        // `Trainable=` naval unit, aircraft or building veteran too.
        let veteran = if rules.ares() {
            veteran
                || obj.trainable
                    && house.is_some_and(|house| match category {
                        EntityCategory::Unit => obj.naval && house.naval_veterancy(),
                        EntityCategory::Aircraft => house.aircraft_veterancy(),
                        EntityCategory::Structure => house.building_veterancy(),
                        EntityCategory::Infantry => false,
                    })
        } else {
            veteran
        };
        if veteran {
            ge.veterancy.set_veteran();
        }
        // Phobos `TechnoClass_Init` (`0x6F42F7`): a techno the distribution
        // covers starts its first passive scan 45 + 0..=15 frames from now,
        // spreading a mass spawn's scans over 15 frames.
        if let Some(extra) =
            distribute_targeting_frame_extra(ge, Some(obj), session, houses, rng, rules)
        {
            hot.arm_passive_scan_timer(
                session.binary_frame(),
                crate::sim::world::techno_ai::PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES + extra,
            );
        }
    }
}

impl GameEntity {
    pub(in crate::sim) fn refresh_after_type_store(
        &mut self,
        _: crate::sim::game_entity::LiveTypeStore,
        destination: &ObjectType,
        rules: &RuleSet,
    ) {
        self.refresh_type_projection(Some(destination), rules);
    }

    /// Derived reads of the live Type pointer. Construction, native bare type
    /// stores and Ares conversion10043740 share these caches without replaying constructors,
    /// manager allocation, passenger setup or discovery-history writes.
    fn refresh_type_projection(&mut self, object: Option<&ObjectType>, rules: &RuleSet) {
        self.stamp_scoring_flags(TypeProjectionWrite(()), object, rules);
        if let Some(object) = object {
            self.seldom.sight.stamp_type_sight(object.sight);
            self.seldom.crushable_facts = CrushableFacts::stamp(object);
            self.seldom.removal_facts.stamp_occupier(object.occupier);
            stamp_building_cell_profile(self, Some(object));
        }
    }

    /// Whether `barrel_facing` models the `+0x3A0` Secondary: a turreted
    /// unit's turret and every aircraft's Secondary. A building aims its
    /// `+0x388`, and `barrel_facing.is_some()` means "has a turret" to its
    /// readers, so every other object keeps none.
    pub(crate) fn type_has_secondary_facing(object: &ObjectType, category: EntityCategory) -> bool {
        (object.has_turret && category != EntityCategory::Structure)
            || category == EntityCategory::Aircraft
    }
}

fn install_authored_bridge(
    ge: &mut GameEntity,
    hot: &mut crate::sim::entity_store::HotRow,
    origin: ComponentOrigin,
) {
    if let ComponentOrigin::Authored {
        bridge_deck: Some(_),
        ..
    } = origin
    {
        // A map Unit's or Infantry's OnBridge (`UnitClass::Read_INI`
        // `0x007434F3`, `InfantryClass::Read_INI` `0x0051FDB2`).
        if let Some(loco) = &mut ge.locomotor {
            loco.store_ground_layer(true);
        }
        hot.status_mut().on_bridge_mut().store(true);
    }
}

fn stamp_building_cell_profile(
    ge: &mut GameEntity,
    obj: Option<&crate::rules::object_type::ObjectType>,
) {
    let Some(obj) = obj else {
        return;
    };
    // Written only on a change, so a type without a spotlight leaves a unit's
    // building part unwritten.
    if ge.building.building_light.spotlight_capable() != obj.has_spotlight {
        ge.building.building_light.stamp(obj.has_spotlight);
    }
    let category = ge.category();
    ge.seldom.type_facts.stamp(category, obj);
}

/// `Crushable=` and `DeployedCrushable=`, copied when the object is built for
/// the crush passes (natively read through the type pointer). Only the
/// shared type projection writes them.
///
/// Nothing reads the `DeployedCrushable=` copy: the deploy completion
/// re-reads the type's key (`0x00520B3B`, `0x00520B9A`) and stamps the
/// object's crush immunity byte instead. The copy stays because saves carry
/// it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CrushableFacts {
    /// `Crushable=`: a crusher may crush the object.
    crushable: bool,
    /// `DeployedCrushable=`: a deployed infantryman stays crushable by a
    /// regular crusher; `no` (low-silhouette infantry) blocks it. Unread
    /// (see the type doc).
    #[serde(default = "default_true")]
    deployed_crushable: bool,
}

impl Default for CrushableFacts {
    /// The object before the stamp: not crushable, crushable when deployed.
    fn default() -> Self {
        Self {
            crushable: false,
            deployed_crushable: true,
        }
    }
}

impl CrushableFacts {
    /// Copy the type's facts.
    pub(in crate::sim) fn stamp(obj: &ObjectType) -> Self {
        Self {
            crushable: obj.crushable,
            deployed_crushable: obj.deployed_crushable,
        }
    }

    /// `Crushable=`.
    pub(crate) const fn crushable(self) -> bool {
        self.crushable
    }

    /// Install a fixture's `Crushable=`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_crushable_for_test(&mut self, value: bool) {
        self.crushable = value;
    }
}

/// `OmniCrusher=`, `Crusher=`, `Accelerates=`, `OmniCrushResistant=` and
/// `ImmuneToRadiation=`, copied when the object is built for the crush, drive
/// and radiation passes (natively read through the type pointer). Only the
/// construction stamp writes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct MoverFacts {
    /// `OmniCrusher=`: crushes targets that are not `Crushable=` (only the
    /// Battle Fortress in YR).
    omni_crusher: bool,
    /// `Crusher=`: the ordinary crush, kept apart from MovementZone and
    /// `OmniCrusher=`; it acts on the Drive PerCellProcess path.
    #[serde(default)]
    regular_crusher: bool,
    /// `Accelerates=`: Drive/Ship locomotion ramps toward its target speed
    /// fraction.
    #[serde(default = "default_true")]
    drive_accelerates: bool,
    /// `OmniCrushResistant=`: immune to every crush.
    omni_crush_resistant: bool,
    /// `ImmuneToRadiation=`: per-cell radiation does no damage.
    #[serde(default)]
    immune_to_radiation: bool,
}

impl Default for MoverFacts {
    /// The object before the stamp: accelerates, nothing else.
    fn default() -> Self {
        Self {
            omni_crusher: false,
            regular_crusher: false,
            drive_accelerates: true,
            omni_crush_resistant: false,
            immune_to_radiation: false,
        }
    }
}

impl MoverFacts {
    /// Copy the type's facts.
    pub(in crate::sim) fn stamp(obj: &ObjectType) -> Self {
        Self {
            omni_crusher: obj.omni_crusher,
            regular_crusher: obj.crusher,
            drive_accelerates: obj.accelerates,
            omni_crush_resistant: obj.omni_crush_resistant,
            immune_to_radiation: obj.immune_to_radiation,
        }
    }

    /// `OmniCrusher=`.
    pub(crate) const fn omni_crusher(self) -> bool {
        self.omni_crusher
    }

    /// `Crusher=`.
    pub(crate) const fn regular_crusher(self) -> bool {
        self.regular_crusher
    }

    /// `Accelerates=`.
    pub(crate) const fn drive_accelerates(self) -> bool {
        self.drive_accelerates
    }

    /// `OmniCrushResistant=`.
    pub(crate) const fn omni_crush_resistant(self) -> bool {
        self.omni_crush_resistant
    }

    /// `ImmuneToRadiation=`.
    pub(crate) const fn immune_to_radiation(self) -> bool {
        self.immune_to_radiation
    }

    /// Install a fixture's `OmniCrusher=`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_omni_crusher_for_test(&mut self, value: bool) {
        self.omni_crusher = value;
    }

    /// Install a fixture's `Crusher=`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_regular_crusher_for_test(&mut self, value: bool) {
        self.regular_crusher = value;
    }

    /// Install a fixture's `Accelerates=`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_drive_accelerates_for_test(&mut self, value: bool) {
        self.drive_accelerates = value;
    }

    /// Install a fixture's `OmniCrushResistant=`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_omni_crush_resistant_for_test(&mut self, value: bool) {
        self.omni_crush_resistant = value;
    }
}

fn default_true() -> bool {
    true
}

/// Building-only type facts, nested at the old TypeFacts wire position so
/// existing saves keep the same field order and bytes.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
struct BuildingTypeFacts {
    /// A building's hidden-object counter inputs.
    #[serde(default)]
    building_hidden_occupancy:
        Option<Box<crate::rules::object_type::BuildingHiddenOccupancyProfile>>,
    /// `[AI] AIBaseSpacing=` for a building that runs the House base
    /// reservation writer; `None` is the native BuildingType gate.
    #[serde(default)]
    base_reservation_spacing: Option<i32>,
    /// Membership in the resolved `[AI] BuildConst=` vector.
    #[serde(default)]
    build_const_eligible: bool,
    /// The BuildingType registry index ordered House BasePlan nodes use.
    #[serde(default = "default_base_plan_type_index")]
    base_plan_type_index: i32,
    /// `IsBaseDefense=`.
    #[serde(default)]
    base_plan_is_defense: bool,
    /// `UndeploysInto=` resolved to a type.
    #[serde(default)]
    base_plan_has_undeploy_target: bool,
}

impl Default for BuildingTypeFacts {
    fn default() -> Self {
        Self {
            building_hidden_occupancy: None,
            base_reservation_spacing: None,
            build_const_eligible: false,
            base_plan_type_index: default_base_plan_type_index(),
            base_plan_is_defense: false,
            base_plan_has_undeploy_target: false,
        }
    }
}

impl crate::util::sparse::SparseDefault for BuildingTypeFacts {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<BuildingTypeFacts> =
            std::sync::LazyLock::new(BuildingTypeFacts::default);
        &DEFAULT
    }
}

/// Facts the object's type fixes, copied when the object is built. The
/// cell-list exits of UnInit and Limbo, the House base lists, BasePlan and
/// owner transfer read the copies. Natively a building
/// reads each through its type pointer (`BuildingClass+0x520`); the rules
/// reader owns the native reads (the matching `ObjectType` fields). Only the
/// construction stamp writes them.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TypeFacts {
    /// Aircraft `Spawned=yes` and `MissileSpawn=no`, read by Techno6FCE05
    /// before its mid-attack retarget rejection. Independent of SpawnOwner.
    #[serde(default)]
    spawned_non_missile_aircraft: bool,
    /// `Foundation=`, as its rules string: the structure footprint the cell
    /// lists cover; `1x1` for a type without one.
    #[serde(default = "default_foundation")]
    foundation: crate::rules::foundation::Foundation,
    /// The six fields only a Building stamps, absent from nonstructure storage.
    #[serde(default)]
    building: crate::util::sparse::Sparse<BuildingTypeFacts>,
}

fn default_foundation() -> crate::rules::foundation::Foundation {
    crate::rules::foundation::Foundation::default()
}

fn default_base_plan_type_index() -> i32 {
    -1
}

impl TypeFacts {
    /// A new object's facts before the construction stamp: a building's
    /// empty hidden-occupancy profile, no other type's.
    pub fn new(category: EntityCategory) -> Self {
        let mut building = crate::util::sparse::Sparse::default();
        if category == EntityCategory::Structure {
            *building = BuildingTypeFacts {
                building_hidden_occupancy: Some(Box::default()),
                ..BuildingTypeFacts::default()
            };
        }
        Self {
            spawned_non_missile_aircraft: false,
            foundation: default_foundation(),
            building,
        }
    }

    /// Copy the type's facts: the foundation for every object, the rest for
    /// a building.
    fn stamp(&mut self, category: EntityCategory, obj: &ObjectType) {
        self.spawned_non_missile_aircraft =
            category == EntityCategory::Aircraft && obj.spawned && !obj.missile_spawn;
        self.foundation = obj.foundation.clone();
        if category == EntityCategory::Structure {
            let building = &mut *self.building;
            building.building_hidden_occupancy = Some(Box::new(obj.hidden_occupancy));
            building.base_reservation_spacing = obj.base_reservation_spacing;
            building.build_const_eligible = obj.build_const_eligible();
            building.base_plan_type_index = obj.base_plan_type_index;
            building.base_plan_is_defense = obj.is_base_defense;
            building.base_plan_has_undeploy_target = obj.undeploys_into.is_some();
        }
    }

    /// The resolved type foundation, including Ares cells and ordered exits.
    pub fn foundation(&self) -> &crate::rules::foundation::Foundation {
        &self.foundation
    }

    pub(crate) fn spawned_non_missile_aircraft(&self) -> bool {
        self.spawned_non_missile_aircraft
    }

    /// A building's hidden-object counter inputs.
    pub(crate) fn building_hidden_occupancy(
        &self,
    ) -> Option<crate::rules::object_type::BuildingHiddenOccupancyProfile> {
        self.building.building_hidden_occupancy.as_deref().copied()
    }

    /// `[AI] AIBaseSpacing=` for a base-reserving building.
    pub(crate) fn base_reservation_spacing(&self) -> Option<i32> {
        self.building.base_reservation_spacing
    }

    /// In `[AI] BuildConst=`.
    pub(crate) fn build_const_eligible(&self) -> bool {
        self.building.build_const_eligible
    }

    /// The BuildingType registry index, `-1` for any other type.
    pub fn base_plan_type_index(&self) -> i32 {
        self.building.base_plan_type_index
    }

    /// `IsBaseDefense=`.
    pub(crate) fn base_plan_is_defense(&self) -> bool {
        self.building.base_plan_is_defense
    }

    /// `UndeploysInto=` names a type.
    pub(crate) fn base_plan_has_undeploy_target(&self) -> bool {
        self.building.base_plan_has_undeploy_target
    }

    /// Install a fixture's `foundation`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_foundation_for_test(&mut self, value: crate::rules::foundation::Foundation) {
        self.foundation = value;
    }

    /// Install a fixture's `building_hidden_occupancy`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_building_hidden_occupancy_for_test(
        &mut self,
        value: Option<crate::rules::object_type::BuildingHiddenOccupancyProfile>,
    ) {
        self.building.building_hidden_occupancy = value.map(Box::new);
    }

    /// Install a fixture's `base_reservation_spacing`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_reservation_spacing_for_test(&mut self, value: Option<i32>) {
        self.building.base_reservation_spacing = value;
    }

    /// Install a fixture's `build_const_eligible`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_build_const_eligible_for_test(&mut self, value: bool) {
        self.building.build_const_eligible = value;
    }

    /// Install a fixture's `base_plan_type_index`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_plan_type_index_for_test(&mut self, value: i32) {
        self.building.base_plan_type_index = value;
    }

    /// Install a fixture's `base_plan_is_defense`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_plan_is_defense_for_test(&mut self, value: bool) {
        self.building.base_plan_is_defense = value;
    }

    /// Install a fixture's `base_plan_has_undeploy_target`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_base_plan_has_undeploy_target_for_test(&mut self, value: bool) {
        self.building.base_plan_has_undeploy_target = value;
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "perma_disguise_tests.rs"]
mod perma_disguise_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "building_start_facing_tests.rs"]
mod building_start_facing_tests;

#[cfg(tests_sim_world_t_z)]
#[test]
fn sparse_building_facts_keep_the_original_type_facts_wire_layout() {
    #[derive(serde::Serialize, serde::Deserialize)]
    struct LegacyTypeFacts {
        spawned_non_missile_aircraft: bool,
        foundation: crate::rules::foundation::Foundation,
        building_hidden_occupancy:
            Option<Box<crate::rules::object_type::BuildingHiddenOccupancyProfile>>,
        base_reservation_spacing: Option<i32>,
        build_const_eligible: bool,
        base_plan_type_index: i32,
        base_plan_is_defense: bool,
        base_plan_has_undeploy_target: bool,
    }

    let facts = TypeFacts::new(EntityCategory::Unit);
    assert!(!facts.building.is_stored());
    let structure = TypeFacts::new(EntityCategory::Structure);
    assert!(structure.building.is_stored());
    assert!(structure.building_hidden_occupancy().is_some());
    let legacy = LegacyTypeFacts {
        spawned_non_missile_aircraft: false,
        foundation: default_foundation(),
        building_hidden_occupancy: None,
        base_reservation_spacing: None,
        build_const_eligible: false,
        base_plan_type_index: -1,
        base_plan_is_defense: false,
        base_plan_has_undeploy_target: false,
    };
    assert_eq!(
        crate::util::save_codec::serialize(&facts).unwrap(),
        crate::util::save_codec::serialize(&legacy).unwrap()
    );

    let mut facts = facts;
    facts.set_building_hidden_occupancy_for_test(Some(Default::default()));
    facts.set_base_reservation_spacing_for_test(Some(7));
    facts.set_build_const_eligible_for_test(true);
    facts.set_base_plan_type_index_for_test(3);
    facts.set_base_plan_is_defense_for_test(true);
    facts.set_base_plan_has_undeploy_target_for_test(true);
    assert!(facts.building.is_stored());
    let legacy = LegacyTypeFacts {
        building_hidden_occupancy: Some(Box::default()),
        base_reservation_spacing: Some(7),
        build_const_eligible: true,
        base_plan_type_index: 3,
        base_plan_is_defense: true,
        base_plan_has_undeploy_target: true,
        ..legacy
    };
    assert_eq!(
        crate::util::save_codec::serialize(&facts).unwrap(),
        crate::util::save_codec::serialize(&legacy).unwrap()
    );
    assert_eq!(std::mem::size_of::<TypeFacts>(), 32);
}

#[cfg(test)]
#[cfg(tests_sim_world_t_z)]
#[test]
fn zero_speed_infantry_keeps_walk_instance_through_spawn_and_save() {
    use crate::rules::ruleset::RuleSet;
    use crate::sim::movement::locomotor::LocomotorState;

    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n0=STATIC\n\
         [STATIC]\nStrength=100\nSpeed=0\nSpeedType=Foot\nMovementZone=Normal\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 23);
    let actor = sim
        .spawn_object_at_height("STATIC", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    let locomotor = sim
        .substrate
        .entities
        .get_mut(actor)
        .unwrap()
        .locomotor
        .as_mut()
        .expect("Infantry517B44 constructs its locomotor even at Speed0");
    assert_eq!(locomotor.active_kind(), LocomotorKind::Walk);
    locomotor.power_off();
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "stationary-infantry", 0);
    let restored = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    let locomotor: &LocomotorState = restored
        .entities()
        .get(actor)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap();
    assert_eq!(locomotor.active_kind(), LocomotorKind::Walk);
    assert!(
        !locomotor.is_powered(),
        "the actual saved instance survives"
    );
    assert_eq!(rules.object("STATIC").unwrap().speed, 0);
}

/// #4974: a map registered `YANH` as `Image=MTNK` with a Jumpjet locomotor
/// and no `Speed=`, so the type's speed stayed at its default 0. Native's
/// Unit constructor still creates the instance (`0x007354CE..0x00735566`);
/// VERA's old zero-speed gate left it out and a chrono reinforcement then
/// panicked on the missing instance.
#[cfg(test)]
#[cfg(tests_sim_world_t_z)]
#[test]
fn zero_speed_jumpjet_unit_keeps_its_constructed_locomotor() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::rules::ruleset::RuleSet;

    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=YANH\n\
         [YANH]\nStrength=100\nImage=MTNK\nMovementZone=Fly\n\
         Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 23);
    let actor = sim
        .spawn_object_at_height("YANH", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    assert_eq!(rules.object("YANH").unwrap().speed, 0);
    assert_eq!(
        sim.substrate
            .entities
            .get(actor)
            .unwrap()
            .locomotor
            .as_ref()
            .expect("the Unit constructor (0x7354CE) builds its instance without a Speed test")
            .active_kind(),
        LocomotorKind::Jumpjet
    );
}
