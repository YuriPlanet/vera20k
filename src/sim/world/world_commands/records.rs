//! Native command record encoding and decoding for the Simulation: the `encode_*_record`
//! builders, the sender/House lookups they stamp into the header byte, and
//! `decode_native_command_record`, which turns an admitted record back into a typed command.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::command::{
    ArchiveRecord, BUILDING_OFF_LINE_OPCODE, BUILDING_ON_LINE_OPCODE, BuildingOnLineRecord,
    COMMAND_RECORD_LEN, Command, CommandEnvelope, CommandRecord, CycleProducerRecord, DeployRecord,
    ExitRecord, GameSpeedRecord, MegaMissionOrder, MegaMissionRecord, MegaMissionTarget,
    ObjectAction, ObjectActionRecord, PaidSuperAction, PaidSuperRecord, PlaceRecord,
    ProductionEvent, ProductionRecord, RepairRecord, ScatterRecord, SellWallAtCellRecord,
    SpecialPlaceRecord, StopRecord, SuperBuildingPlaceRecord,
};
use crate::sim::control_authority::CommandCapability;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::ground_pose::object_navigation_cell;
use crate::sim::movement::infantry_action::infantry_cheer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::frame_effects::client_world;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::sim_map_services::cell_grid;
use crate::sim::world::sim_state_access::control_scope_for_source;
use crate::sim::world::world_commands::admission::admitted_grant_source_owner;
use crate::sim::world::world_commands::admission::can_issue_local_command;
use crate::sim::world::world_commands::admission::local_grant_source;
use crate::sim::world::world_orders::control_projection;
use crate::sim::world::world_orders::local_techno_controllable;
use crate::sim::world::world_orders::local_techno_is_active;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use crate::sim::{combat, production};
use std::borrow::Cow;

/// HouseClass::Cheer50C8C0, original gamemd. Trigger113 and Event2D
/// share this owner. Capture the initial Techno count; re-read each live
/// ordinal and delegate admission to virtual388/Infantry522C00. There is
/// no House-level selected, alive, limbo, health or local-player test.
/// Building7E3EBC/Unit7F5C70 slot388 targets41BF90 (RET4/no effect).
/// Source: tools/input_oracle/house_cheer.md; existing infantry_cheer.json.
pub(crate) fn house_cheer(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    super_weapons: &SuperWeapons,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    owner: crate::sim::intern::InternedId,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let count = substrate.entities.techno_registry_len();
    for ordinal in 0..count {
        let Some(id) = substrate.entities.techno_registry_at(ordinal) else {
            continue;
        };
        if substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.owner() == owner)
        {
            infantry_cheer(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &mut *substrate,
                &mut *interner,
                terrain_objects,
                session,
                debug_tools,
                &mut *rng,
                fog,
                alliances,
                &mut *lifecycle_test_events,
                &mut *sounds,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                shared_cell_dummy,
                overlays,
                ares_firestorm,
                triggers,
                id,
                false,
                rules,
            );
        }
    }
    // Sim-scale deviation (notes wait for the world caller): what each
    // member's Do_Action (51D6F0) leaves applies after this cue, where
    // gamemd makes it inside that member's callback.
    //50C905/50C90B: centered cue follows every member callback, even
    //when the registry is empty or every infantry refuses the action.
    if let Some(sound_id) = rules.general.cheer_sound() {
        sounds.emit(SimSoundEvent::VocCentered {
            sound_id: rules.sound_name(sound_id),
        });
        effects.flush_sound(
            || {
                client_world(
                    session,
                    &*interner,
                    houses,
                    alliances,
                    fog,
                    resolved_terrain.as_ref(),
                    &substrate.entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
}

impl Simulation {
    /// 730F5C..730F6C -> shared EventCtor4C66C0. The payload is unused.
    /// Stock writes the House index. Scoped matches retain the issuing seat.
    pub fn encode_cheer_record(
        &self,
        owner: crate::sim::intern::InternedId,
    ) -> Option<CommandRecord> {
        encode_cheer_record(&self.session, &self.houses, owner)
    }
}

/// 730F5C..730F6C -> shared EventCtor4C66C0. The payload is unused.
/// Stock writes the House index. Scoped matches retain the issuing seat.
pub fn encode_cheer_record(
    session: &ScenarioSession,
    houses: &Houses,
    owner: crate::sim::intern::InternedId,
) -> Option<CommandRecord> {
    let source = if session.has_custom_control_grants() {
        command_sender(session, houses, owner)?
    } else {
        i8::try_from(houses.index_of(owner)?).ok()?
    };
    encode_source_header_event(
        session.binary_frame(),
        source,
        crate::sim::command::CHEER_OPCODE,
    )
}

impl Simulation {
    /// ScatterSelectedObjects730FE0 admits Techno vt+A0, without Guard's
    /// IsActive test or miner exception. All retained entities are Technos.
    pub fn scatter_key_command(&self, id: u64, rules: &RuleSet) -> Option<Command> {
        scatter_key_command(
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.interner,
            &self.session,
            &self.houses,
            id,
            rules,
        )
    }
}

/// ScatterSelectedObjects730FE0 admits Techno vt+A0, without Guard's
/// IsActive test or miner exception. All retained entities are Technos.
pub fn scatter_key_command(
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> Option<Command> {
    local_techno_controllable(
        entities,
        spawn_managers,
        interner,
        session,
        houses,
        id,
        rules,
    )
    .then_some(Command::Scatter { entity_id: id })
}

impl Simulation {
    /// ClickedEvent6FFE00 ->4C65E0 stores issuer registration and actor UID
    /// independently. Ownership is not rechecked by Event7 at execution.
    pub fn encode_scatter_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
        entity_id: u64,
    ) -> Option<CommandRecord> {
        encode_scatter_record(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            command_owner,
            entity_id,
        )
    }
}

/// ClickedEvent6FFE00 ->4C65E0 stores issuer registration and actor UID
/// independently. Ownership is not rechecked by Event7 at execution.
pub fn encode_scatter_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    entity_id: u64,
) -> Option<CommandRecord> {
    if !houses.contains_key(&command_owner) || entities.get(entity_id).is_none() {
        return None;
    }
    let house_id = command_sender(session, houses, command_owner)?;
    let typed = ScatterRecord {
        house_id,
        frame: session.binary_frame() as i32,
        entity_id: i32::try_from(entity_id).ok()?,
    };
    let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).ok()?;
    typed.write_into(&mut record);
    Some(record)
}

impl Simulation {
    /// `FootClass::ClickedAction_Object`'s Detonate (0x37) arm
    /// (`0x004D75F4..0x004D766F`): the DETONATE event on `carrier`, whose
    /// house byte is its bomb's house (`bomb+0x28`, its ArrayIndex). `None`
    /// without a bomb. Delegated control carries the issuing source.
    pub fn encode_detonate_record(&self, carrier: u64) -> Option<CommandRecord> {
        encode_detonate_record(&self.bombs, &self.session, &self.houses, carrier)
    }
}

/// `FootClass::ClickedAction_Object`'s Detonate (0x37) arm
/// (`0x004D75F4..0x004D766F`): the DETONATE event on `carrier`, whose
/// house byte is its bomb's house (`bomb+0x28`, its ArrayIndex). `None`
/// without a bomb. Delegated control carries the issuing source.
pub fn encode_detonate_record(
    bombs: &crate::sim::bomb::BombList,
    session: &ScenarioSession,
    houses: &Houses,
    carrier: u64,
) -> Option<CommandRecord> {
    let house = bombs.record(carrier)?.house();
    let typed = crate::sim::command::DetonateRecord {
        house_id: subject_command_sender(session, houses, house, CommandCapability::Tactical)?,
        frame: session.binary_frame() as i32,
        entity_id: i32::try_from(carrier).ok()?,
    };
    let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).ok()?;
    typed.write_into(&mut record);
    Some(record)
}

impl Simulation {
    /// StopCommand730EE7 -> ClickedEvent6FFE34 -> EventCtor4C65E0 emits
    /// IDLE6 with the current issuer and the actor's five-byte object token.
    /// Keep the token even if its actor disappears before dispatch: native
    /// Stop4C74CE resolves the identifier only when the event executes.
    /// Source: original gamemd.exe instructions.
    pub fn encode_stop_record(
        &self,
        command_owner: InternedId,
        entity_id: u64,
    ) -> Option<CommandRecord> {
        encode_stop_record(&self.session, &self.houses, command_owner, entity_id)
    }
}

/// StopCommand730EE7 -> ClickedEvent6FFE34 -> EventCtor4C65E0 emits
/// IDLE6 with the current issuer and the actor's five-byte object token.
/// Keep the token even if its actor disappears before dispatch: native
/// Stop4C74CE resolves the identifier only when the event executes.
/// Source: original gamemd.exe instructions.
pub fn encode_stop_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    entity_id: u64,
) -> Option<CommandRecord> {
    let entity_id = i32::try_from(entity_id).ok()?;
    let mut record = encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::IDLE_OPCODE,
    )?;
    StopRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        entity_id,
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {
    /// D-key ClickedEvent6FFE00 -> EventCtor4C65E0. Preserve a stale UID
    /// until the event executes; the native receiver has no actor-owner gate.
    pub fn encode_deploy_record(
        &self,
        command_owner: InternedId,
        entity_id: u64,
    ) -> Option<CommandRecord> {
        encode_deploy_record(&self.session, &self.houses, command_owner, entity_id)
    }
}

/// D-key ClickedEvent6FFE00 -> EventCtor4C65E0. Preserve a stale UID
/// until the event executes; the native receiver has no actor-owner gate.
pub fn encode_deploy_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    entity_id: u64,
) -> Option<CommandRecord> {
    let mut record = encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::DEPLOY_OPCODE,
    )?;
    DeployRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        entity_id: i32::try_from(entity_id).ok()?,
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {
    /// Display4AC0D3..4AC198 constructs REPAIR15 with PlayerPtr+30 and
    /// the picked object's token. Preserve that token until execution;
    /// constructor4C65E0 does not read its owner or repair eligibility.
    /// Source: original gamemd.exe instructions.
    pub fn encode_repair_record(
        &self,
        command_owner: InternedId,
        entity_id: u64,
    ) -> Option<CommandRecord> {
        encode_repair_record(&self.session, &self.houses, command_owner, entity_id)
    }
}

/// Display4AC0D3..4AC198 constructs REPAIR15 with PlayerPtr+30 and
/// the picked object's token. Preserve that token until execution;
/// constructor4C65E0 does not read its owner or repair eligibility.
/// Source: original gamemd.exe instructions.
pub fn encode_repair_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    entity_id: u64,
) -> Option<CommandRecord> {
    let mut record = encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::REPAIR_OPCODE,
    )?;
    RepairRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        entity_id: i32::try_from(entity_id).ok()?,
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {
    /// TargetEvent4C65E0 is used by SELL16 (Execute4C6F12) and
    /// PRIMARY11 (Execute4C718C). Eject is the existing VERA bunker action,
    /// carried explicitly rather than claiming a native self-Unload mapping.
    pub fn encode_object_action_record(
        &self,
        owner: InternedId,
        command: &Command,
    ) -> Option<CommandRecord> {
        encode_object_action_record(&self.session, &self.houses, owner, command)
    }
}

/// TargetEvent4C65E0 is used by SELL16 (Execute4C6F12) and
/// PRIMARY11 (Execute4C718C). Eject is the existing VERA bunker action,
/// carried explicitly rather than claiming a native self-Unload mapping.
pub fn encode_object_action_record(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    command: &Command,
) -> Option<CommandRecord> {
    let (entity, action) = match *command {
        Command::SellBuilding { entity_id } => (entity_id, ObjectAction::Sell),
        Command::TogglePrimaryFactory { entity_id } => (entity_id, ObjectAction::Primary),
        Command::EjectBunker { bunker_id } => (bunker_id, ObjectAction::EjectBunker),
        _ => return None,
    };
    let mut record = encode_header_event(session, houses, owner, action.opcode())?;
    ObjectActionRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        entity_id: i32::try_from(entity).ok()?,
        action,
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {
    /// Event0D4C794B retains its dword GameSpeed payload for the shared receiver.
    pub fn encode_game_speed_record(&self, owner: InternedId, speed: u8) -> Option<CommandRecord> {
        encode_game_speed_record(&self.session, &self.houses, owner, speed)
    }
}

/// Event0D4C794B retains its dword GameSpeed payload for the shared receiver.
pub fn encode_game_speed_record(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    speed: u8,
) -> Option<CommandRecord> {
    let header = encode_header_event(
        session,
        houses,
        owner,
        crate::sim::command::GAME_SPEED_OPCODE,
    )?;
    GameSpeedRecord {
        house_id: header.house_id(),
        frame: header.frame_stamp(),
        speed: i32::from(speed),
    }
    .encode()
    .ok()
}

impl Simulation {
    /// VERA sidebar cycles are ordered commands, because the selected primary
    /// affects delivery. Keep the next-candidate decision in production's
    /// existing cycle_active_producer_for_owner_category execution owner.
    pub fn encode_cycle_producer_record(
        &self,
        owner: InternedId,
        category: production::ProductionCategory,
    ) -> Option<CommandRecord> {
        encode_cycle_producer_record(&self.session, &self.houses, owner, category)
    }
}

/// VERA sidebar cycles are ordered commands, because the selected primary
/// affects delivery. Keep the next-candidate decision in production's
/// existing cycle_active_producer_for_owner_category execution owner.
pub fn encode_cycle_producer_record(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    category: production::ProductionCategory,
) -> Option<CommandRecord> {
    let header = encode_header_event(
        session,
        houses,
        owner,
        crate::sim::command::VERA_CYCLE_PRODUCER_OPCODE,
    )?;
    CycleProducerRecord {
        house_id: header.house_id(),
        frame: header.frame_stamp(),
        category,
    }
    .encode()
    .ok()
}

impl Simulation {
    /// SPECIAL_PLACE4C6B60 carries the rules-owned registry index, not an
    /// InternedId. Paid selections use one VERA record so their existing
    /// saved sequence guard and cancellation execute identically on all peers.
    pub fn encode_superweapon_record(
        &self,
        owner: InternedId,
        command: &Command,
        rules: &RuleSet,
    ) -> Option<CommandRecord> {
        encode_superweapon_record(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.interner,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            owner,
            command,
            rules,
        )
    }

    /// Encode a synchronized per-building superweapon launch (`0x35`) targeting
    /// one ready provider building on a `SuperWeaponPerBuilding=yes` superweapon
    /// without altering the serialized `Command` enum layout.
    pub fn encode_super_building_place_record(
        &self,
        owner: InternedId,
        sw_type_id: InternedId,
        building_id: u64,
        cell: (u16, u16),
        rules: &RuleSet,
    ) -> Option<CommandRecord> {
        let side = cell_grid(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.map.resolved_terrain.as_ref(),
        )
        .side();
        if cell.0 >= side || cell.1 >= side {
            return None;
        }
        let header = encode_header_event(
            &self.session,
            &self.houses,
            owner,
            crate::sim::command::VERA_SILO_SUPER_OPCODE,
        )?;
        let type_index =
            i32::try_from(rules.super_weapon_index(self.interner.resolve(sw_type_id))?).ok()?;
        SuperBuildingPlaceRecord {
            house_id: header.house_id(),
            frame: header.frame_stamp(),
            type_index,
            building_id: i32::try_from(building_id).ok()?,
            cell: (i16::try_from(cell.0).ok()?, i16::try_from(cell.1).ok()?),
        }
        .encode()
        .ok()
    }
}

/// SPECIAL_PLACE4C6B60 carries the rules-owned registry index, not an
/// InternedId. Paid selections use one VERA record so their existing
/// saved sequence guard and cancellation execute identically on all peers.
pub fn encode_superweapon_record(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    owner: InternedId,
    command: &Command,
    rules: &RuleSet,
) -> Option<CommandRecord> {
    let header = encode_header_event(session, houses, owner, SpecialPlaceRecord::OPCODE)?;
    let index = |id| i32::try_from(rules.super_weapon_index(interner.resolve(id))?).ok();
    let (selection, action, cell) = match *command {
        Command::LaunchSuperWeapon {
            sw_type_id,
            target_rx,
            target_ry,
        } => {
            if target_rx >= cell_grid(playfield_bounds, playfield_size_height, terrain).side()
                || target_ry >= cell_grid(playfield_bounds, playfield_size_height, terrain).side()
            {
                return None;
            }
            return SpecialPlaceRecord {
                house_id: header.house_id(),
                frame: header.frame_stamp(),
                type_index: index(sw_type_id)?,
                cell: (
                    i16::try_from(target_rx).ok()?,
                    i16::try_from(target_ry).ok()?,
                ),
            }
            .encode()
            .ok();
        }
        Command::BeginPaidSuperWeapon {
            selection,
            target_rx,
            target_ry,
        } => (selection, PaidSuperAction::Begin, (target_rx, target_ry)),
        Command::CompletePaidSuperWeapon {
            selection,
            target_rx,
            target_ry,
        } => (selection, PaidSuperAction::Complete, (target_rx, target_ry)),
        Command::CancelPaidSuperWeapon { selection } => {
            (selection, PaidSuperAction::Cancel, (0, 0))
        }
        _ => return None,
    };
    // As for SpecialPlace above, a target lies in this map's cell array.
    let side = cell_grid(playfield_bounds, playfield_size_height, terrain).side();
    if action != PaidSuperAction::Cancel && (cell.0 >= side || cell.1 >= side) {
        return None;
    }
    PaidSuperRecord {
        house_id: header.house_id(),
        frame: header.frame_stamp(),
        action,
        source: index(selection.source)?,
        destination: index(selection.destination)?,
        sequence: selection.sequence,
        cell: (i16::try_from(cell.0).ok()?, i16::try_from(cell.1).ok()?),
    }
    .encode()
}

/// The semantic house command a player's production, placement or
/// superweapon record stands for, as a Wasm module's `Commanded`,
/// `OrderRefused` and `CommandAllowed` describe it
/// (`sim::ext_modules::orders`); `None` for other records. It reads the
/// record as [`Self::apply_production_record`] and
/// [`Self::superweapon_command_from_record`] do and decides nothing.
pub(crate) fn house_record_command(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    record: &CommandRecord,
    rules: &RuleSet,
) -> Option<Command> {
    if let Some((_, command, _)) = superweapon_command_from_record(
        playfield_bounds,
        playfield_size_height,
        interner,
        session,
        houses,
        terrain,
        record,
        rules,
    ) {
        return Some(command);
    }
    let (_, record) = house_command_record(session, houses, record)?;
    let record = record.as_ref();
    let type_of = |selection: production::ProductionSelection| {
        interner.get(&selection.object_type(rules)?.id)
    };
    if let Some(event) = ProductionRecord::decode(record) {
        let selection = production::ProductionSelection {
            rtti: event.rtti,
            type_index: event.type_index,
            naval: event.naval != 0,
        };
        let category = selection.category(rules)?;
        // Project the record's exact class for module decisions. Suspend
        // addresses a queue and does not require an object selection.
        if event.event == ProductionEvent::Suspend {
            return Some(Command::SuspendProduction { category });
        }
        return Some(Command::CameoAtFactory {
            type_id: type_of(selection)?,
            category,
            event: event.event,
            scope_buildings: Vec::new(),
            repeat: false,
        });
    }
    let event = PlaceRecord::decode(record)?;
    let selection = production::ProductionSelection {
        rtti: event.rtti,
        type_index: event.type_index,
        naval: event.naval != 0,
    };
    // An empty cell or (-1, -1) takes the producer-exit arm, as
    // `production::place_production_with_overlays` decides.
    Some(if matches!((event.x, event.y), (0, 0) | (-1, -1)) {
        Command::PlaceProducedMobile {
            category: selection.category(rules)?,
        }
    } else {
        Command::PlaceReadyBuilding {
            type_id: type_of(selection)?,
            rx: u16::try_from(event.x).ok()?,
            ry: u16::try_from(event.y).ok()?,
        }
    })
}

pub(in crate::sim::world) fn superweapon_command_from_record(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    record: &CommandRecord,
    rules: &RuleSet,
) -> Option<(InternedId, Command, Option<u64>)> {
    let (owner, record) = house_command_record(session, houses, record)?;
    let record = record.as_ref();
    let type_id = |index| interner.get(rules.super_weapon_order.get(usize::try_from(index).ok()?)?);
    if let Some(event) = SpecialPlaceRecord::decode(record) {
        if !(0..cell_grid(playfield_bounds, playfield_size_height, terrain).side() as i16)
            .contains(&event.cell.0)
            || !(0..cell_grid(playfield_bounds, playfield_size_height, terrain).side() as i16)
                .contains(&event.cell.1)
        {
            return None;
        }
        return Some((
            owner,
            Command::LaunchSuperWeapon {
                sw_type_id: type_id(event.type_index)?,
                target_rx: u16::try_from(event.cell.0).ok()?,
                target_ry: u16::try_from(event.cell.1).ok()?,
            },
            None,
        ));
    }
    if let Some(event) = SuperBuildingPlaceRecord::decode(record) {
        if !(0..cell_grid(playfield_bounds, playfield_size_height, terrain).side() as i16)
            .contains(&event.cell.0)
            || !(0..cell_grid(playfield_bounds, playfield_size_height, terrain).side() as i16)
                .contains(&event.cell.1)
        {
            return None;
        }
        return Some((
            owner,
            Command::LaunchSuperWeapon {
                sw_type_id: type_id(event.type_index)?,
                target_rx: u16::try_from(event.cell.0).ok()?,
                target_ry: u16::try_from(event.cell.1).ok()?,
            },
            Some(u64::try_from(event.building_id).ok()?),
        ));
    }
    let event = PaidSuperRecord::decode(record)?;
    let side = cell_grid(playfield_bounds, playfield_size_height, terrain).side() as i16;
    if event.action != PaidSuperAction::Cancel
        && (!(0..side).contains(&event.cell.0) || !(0..side).contains(&event.cell.1))
    {
        return None;
    }
    let selection = crate::sim::superweapon::PaidSuperWeaponSelection {
        source: type_id(event.source)?,
        destination: type_id(event.destination)?,
        sequence: event.sequence,
    };
    Some((
        owner,
        match event.action {
            PaidSuperAction::Begin => Command::BeginPaidSuperWeapon {
                selection,
                target_rx: event.cell.0 as u16,
                target_ry: event.cell.1 as u16,
            },
            PaidSuperAction::Complete => Command::CompletePaidSuperWeapon {
                selection,
                target_rx: event.cell.0 as u16,
                target_ry: event.cell.1 as u16,
            },
            PaidSuperAction::Cancel => Command::CancelPaidSuperWeapon { selection },
        },
        None,
    ))
}

/// SetRallyPoint4439C5 and object-click44367B ask the actor's vt+38
/// (Techno6F9DB0), not PlayerPtr. Preserve that House and both tokens
/// at issue; send-time retiming remains the packet codec's responsibility.
/// Delegated control carries the issuing source with the same tokens.
/// Source: original gamemd.exe constructor4C6780.
pub(in crate::sim::world) fn encode_archive_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    entity_id: u64,
    target: MegaMissionTarget,
) -> Option<CommandRecord> {
    let actor = entities.get(entity_id)?;
    let sender =
        subject_command_sender(session, houses, actor.owner(), CommandCapability::Tactical)?;
    let mut record = encode_source_header_event(
        session.binary_frame(),
        sender,
        crate::sim::command::ARCHIVE_OPCODE,
    )?;
    ArchiveRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        entity_id: i32::try_from(entity_id).ok()?,
        target,
    }
    .write_into(&mut record)
    .ok()?;
    Some(record)
}

impl Simulation {
    /// Select6AAD00's production events use the clicked type's native array
    /// index, RTTI and Naval flag, captured now rather than when dispatched.
    /// Keep a clicked cameo's class when encoding the production event.
    pub fn encode_cameo_record(
        &self,
        owner: InternedId,
        event: ProductionEvent,
        key: production::BuildTypeId,
        rules: &RuleSet,
    ) -> Option<CommandRecord> {
        let object = self
            .interner
            .object_type_in_category(key.id, key.category, rules)?;
        let selection = production::ProductionSelection::for_type(rules, object)?;
        encode_selected_production_record(&self.session, &self.houses, owner, event, selection)
    }

    pub fn encode_production_record(
        &self,
        command_owner: InternedId,
        event: ProductionEvent,
        type_id: InternedId,
        rules: &RuleSet,
    ) -> Option<CommandRecord> {
        encode_production_record(
            &self.interner,
            &self.session,
            &self.houses,
            command_owner,
            event,
            type_id,
            rules,
        )
    }
}

/// Select6AAD00's production events use the clicked type's native array
/// index, RTTI and Naval flag, captured now rather than when dispatched.
pub fn encode_production_record(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    event: ProductionEvent,
    type_id: InternedId,
    rules: &RuleSet,
) -> Option<CommandRecord> {
    let selection =
        production::ProductionSelection::for_type(rules, interner.object_type(type_id, rules)?)?;
    encode_selected_production_record(session, houses, command_owner, event, selection)
}

/// Typed callers retain Select6AAD00's existing RTTI/index/Naval fields.
/// The name-only encoder above deliberately keeps broad-name semantics.
pub fn encode_selected_production_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    event: ProductionEvent,
    selection: production::ProductionSelection,
) -> Option<CommandRecord> {
    let mut record = encode_header_event(session, houses, command_owner, event.opcode())?;
    ProductionRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        event,
        rtti: selection.rtti,
        type_index: selection.type_index,
        naval: u32::from(selection.naval),
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {
    /// Display4ABB39..4ABB55 uses the selected type's index and the held
    /// building's object RTTI6. Cell words retain their native signed bits.
    pub fn encode_place_building_record(
        &self,
        command_owner: InternedId,
        type_id: InternedId,
        cell: (u16, u16),
        rules: &RuleSet,
    ) -> Option<CommandRecord> {
        encode_place_building_record(
            &self.interner,
            &self.session,
            &self.houses,
            command_owner,
            type_id,
            cell,
            rules,
        )
    }
}

/// Display4ABB39..4ABB55 uses the selected type's index and the held
/// building's object RTTI6. Cell words retain their native signed bits.
pub fn encode_place_building_record(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    type_id: InternedId,
    cell: (u16, u16),
    rules: &RuleSet,
) -> Option<CommandRecord> {
    let object = interner.object_type_in_category(
        type_id,
        crate::rules::object_type::ObjectCategory::Building,
        rules,
    )?;
    let selection = production::ProductionSelection::for_type(rules, object)?;
    encode_place_record(
        session,
        houses,
        command_owner,
        production::ProductionSelection {
            rtti: selection.object_rtti(),
            ..selection
        },
        cell,
    )
}

/// StripAI6A8EE8 snapshots the complete object's RTTI/Naval, but writes
/// index-1 and B07DD8's Cell(0,0), initialized by6A4BC0. The receiver
/// looks up the later held head; (-1,-1) is accepted but not issued here.
pub fn encode_place_mobile_record(
    interner: &StringInterner,
    production_state: &ProductionState,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    category: production::ProductionCategory,
    rules: &RuleSet,
) -> Option<CommandRecord> {
    let held = production_state
        .factories()
        .view(command_owner, category)?
        .complete_object()?;
    let object =
        interner.object_type_in_category(held.type_id, category.object_category(), rules)?;
    if object.category == crate::rules::object_type::ObjectCategory::Building {
        return None;
    }
    let selection = production::ProductionSelection::for_type(rules, object)?;
    encode_place_record(
        session,
        houses,
        command_owner,
        production::ProductionSelection {
            rtti: selection.object_rtti(),
            type_index: -1,
            ..selection
        },
        (0, 0),
    )
}

impl Simulation {
    /// Shared EventCtor4C6AE0. Callers supply their native selector: manual
    /// building placement, completed cameo, or automatic Strip completion.
    pub fn encode_place_record(
        &self,
        command_owner: InternedId,
        selection: production::ProductionSelection,
        cell: (u16, u16),
    ) -> Option<CommandRecord> {
        encode_place_record(&self.session, &self.houses, command_owner, selection, cell)
    }
}

/// Shared EventCtor4C6AE0. Callers supply their native selector: manual
/// building placement, completed cameo, or automatic Strip completion.
pub fn encode_place_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    selection: production::ProductionSelection,
    cell: (u16, u16),
) -> Option<CommandRecord> {
    let mut record = encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::PLACE_OPCODE,
    )?;
    PlaceRecord {
        house_id: record.house_id(),
        frame: record.frame_stamp(),
        rtti: selection.rtti,
        type_index: selection.type_index,
        naval: u32::from(selection.naval),
        x: cell.0 as i16,
        y: cell.1 as i16,
    }
    .write_into(&mut record);
    Some(record)
}

impl Simulation {
    /// G/command-bar Guard730D60 chooses each admitted actor's current
    /// navigation Cell before Player_Send_Command6FFBE0 emits mission11.
    /// It admits an actor both IsControllable700C40 and IsActive7010D0
    /// accept. Unit slave-manager/Harvester fallback bypasses both.
    /// Existing controllability lifecycle residuals remain documented at
    /// that owner. This is an input producer, never an event-execution gate.
    pub fn area_guard_key_command(&self, id: u64, rules: &RuleSet) -> Option<Command> {
        // Fuel trucks guard their supply network, without a fixed post.
        if self.fuel_dispatch_held(id, rules).is_some() {
            let control = self.control_projection();
            let order = Command::Guard {
                entity_id: id,
                target: None,
            };
            return (self.local_techno_controllable_with(&control, id, rules)
                && self.can_issue_local_command_with(&control, &order, rules))
            .then_some(order);
        }
        area_guard_key_command(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.spawn_managers,
            &self.substrate.miners,
            &self.substrate.slave_managers,
            &self.bombs,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            rules,
        )
    }
}

/// G/command-bar Guard730D60 chooses each admitted actor's current
/// navigation Cell before Player_Send_Command6FFBE0 emits mission11.
/// It admits an actor both IsControllable700C40 and IsActive7010D0
/// accept. Unit slave-manager/Harvester fallback bypasses both.
/// Existing controllability lifecycle residuals remain documented at
/// that owner. This is an input producer, never an event-execution gate.
pub fn area_guard_key_command(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    spawn_managers: &crate::sim::spawn_manager::SpawnManagerStore,
    miners: &crate::sim::miner::MinerStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<Command> {
    let actor = entities.get(id)?;
    let control = control_projection(session, houses);
    let player_can_order_actor = control
        .local_command_house()
        .is_some_and(|player| control.can_order_from(actor.owner(), player));
    // Ares 3.0 GuardCommandClass_Execute (1005CAF0, hook 0x730DB0): only
    // the player's own controllable actor, the miner arm included.
    if rules.ares()
        && (!player_can_order_actor
            || !local_techno_controllable(
                entities,
                spawn_managers,
                interner,
                session,
                houses,
                id,
                rules,
            ))
    {
        return None;
    }
    if actor.category().is_structure() {
        return None;
    }
    let ordinary = local_techno_controllable(
        entities,
        spawn_managers,
        interner,
        session,
        houses,
        id,
        rules,
    ) && local_techno_is_active(entities, interner, session, houses, id, rules);
    let mut miner = actor.category().is_unit()
        && (slave_managers.get(id).is_some() || actor.is_harvester(miners.get(id)));
    // NPATCH (NPExt bug-fix changelog item 10, issue #2955): the native
    // Guard730D60 miner fallback carries no ownership test, and the
    // MEGAMISSION executor (Queue 0x004C73B9) rechecks neither owner nor
    // friendship, so a foreign harvester caught in the selection is
    // retasked onto area guard and stalls. Under NPatch the fallback also
    // demands the issuing house's control, like the ordinary arm.
    if rules.guard_key_asks_miner_owner() && miner && !player_can_order_actor {
        miner = false;
    }
    if !ordinary && !miner {
        return None;
    }
    // An actor with no navigation cell (a mod type built without a
    // locomotor) takes no Guard order, as its Move order is refused.
    let (x, y) = object_navigation_cell(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        terrain,
        id,
        rules,
    )
    .map_err(|cause| log::warn!("Area Guard input refused for {id}: {cause}"))
    .ok()?;
    let command = Command::Guard {
        entity_id: id,
        target: Some(combat::TargetKind::Cell(x as u16, y as u16)),
    };
    can_issue_local_command(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        entities,
        bombs,
        interner,
        session,
        houses,
        terrain,
        overlays,
        &command,
        rules,
    )
    .then_some(command)
}

impl Simulation {
    /// Build the native MegaMission record for represented player missions.
    ///
    /// `EventClass__BuildMegaMissionEnvelope` at `gamemd.exe` `0x004C6860`
    /// stores HouseClass registration and Abstract stable identity separately;
    /// the source therefore need not belong to the issuing house.
    pub fn encode_megamission_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
        command: &Command,
    ) -> Option<CommandRecord> {
        encode_megamission_record(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            command_owner,
            command,
        )
    }
}

/// Build the native MegaMission record for represented player missions.
///
/// `EventClass__BuildMegaMissionEnvelope` at `gamemd.exe` `0x004C6860`
/// stores HouseClass registration and Abstract stable identity separately;
/// the source therefore need not belong to the issuing house.
pub fn encode_megamission_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    command: &Command,
) -> Option<CommandRecord> {
    let token = |target: Option<combat::TargetKind>| -> Option<MegaMissionTarget> {
        Some(match target {
            None => MegaMissionTarget::Null,
            Some(combat::TargetKind::Cell(x, y)) => MegaMissionTarget::Cell {
                x: x as i16,
                y: y as i16,
            },
            Some(combat::TargetKind::Entity(id)) => MegaMissionTarget::Object {
                id: i32::try_from(id).ok()?,
            },
        })
    };
    let (source_id, order) = match *command {
        Command::Attack {
            attacker_id,
            target_id,
        } => (
            attacker_id,
            MegaMissionOrder::Attack {
                target: token(Some(combat::TargetKind::Entity(target_id)))?,
            },
        ),
        Command::ForceAttackCell {
            attacker_id,
            target_rx,
            target_ry,
        } => (
            attacker_id,
            MegaMissionOrder::Attack {
                target: token(Some(combat::TargetKind::Cell(target_rx, target_ry)))?,
            },
        ),
        Command::AttackMove {
            entity_id,
            target,
            destination,
        } => (
            entity_id,
            MegaMissionOrder::AttackMove {
                target: token(target)?,
                destination: token(destination)?,
            },
        ),
        Command::Move {
            entity_id,
            target_rx,
            target_ry,
        } => (
            entity_id,
            // The cell words go bit for bit, like the Cell tokens above:
            // the decoder reads them back as the same unsigned cell.
            MegaMissionOrder::Move {
                target_x: target_rx as i16,
                target_y: target_ry as i16,
            },
        ),
        Command::MoveToDeck {
            entity_id,
            target_rx,
            target_ry,
            level: level @ 4..=127,
        } => (
            entity_id,
            MegaMissionOrder::MoveToDeck {
                target_x: target_rx as i16,
                target_y: target_ry as i16,
                level,
            },
        ),
        Command::MoveToObject {
            entity_id,
            target_id,
        } => (
            entity_id,
            MegaMissionOrder::MoveToObject {
                id: i32::try_from(target_id).ok()?,
            },
        ),
        Command::Guard { entity_id, target } => {
            let post = token(target)?;
            (entity_id, MegaMissionOrder::AreaGuard { post })
        }
        Command::PlantC4 {
            attacker_id,
            target_building_id,
        } => (
            attacker_id,
            MegaMissionOrder::Mission {
                target: MegaMissionTarget::Null,
                mission: MissionType::Sabotage,
                destination: token(Some(combat::TargetKind::Entity(target_building_id)))?,
            },
        ),
        Command::CaptureBuilding {
            engineer_id,
            target_building_id,
        } => (
            engineer_id,
            MegaMissionOrder::Mission {
                target: MegaMissionTarget::Null,
                mission: MissionType::Capture,
                destination: token(Some(combat::TargetKind::Entity(target_building_id)))?,
            },
        ),
        Command::UnloadPassengers { transport_id } => (
            transport_id,
            MegaMissionOrder::Mission {
                target: if entities
                    .get(transport_id)
                    .is_some_and(|actor| actor.category().is_structure())
                {
                    MegaMissionTarget::Object {
                        id: i32::try_from(transport_id).ok()?,
                    }
                } else {
                    MegaMissionTarget::Null
                },
                mission: MissionType::Unload,
                destination: MegaMissionTarget::Null,
            },
        ),
        Command::ToggleInfantryDeploy { entity_id } | Command::DeployMcv { entity_id } => (
            entity_id,
            MegaMissionOrder::Mission {
                target: MegaMissionTarget::Null,
                mission: MissionType::Unload,
                destination: MegaMissionTarget::Null,
            },
        ),
        Command::MegaMission {
            entity_id,
            mission,
            target,
            destination,
        } => (
            entity_id,
            MegaMissionOrder::Mission {
                mission,
                target: token(target)?,
                destination: token(destination)?,
            },
        ),
        _ => return None,
    };
    if !houses.contains_key(&command_owner) || entities.get(source_id).is_none() {
        return None;
    }
    let house_id = command_sender(session, houses, command_owner)?;
    let typed = MegaMissionRecord {
        auxiliary: MegaMissionTarget::Null,
        house_id,
        frame: session.binary_frame() as i32,
        source_id: i32::try_from(source_id).ok()?,
        order,
    };
    let mut record = CommandRecord::decode_exact(&[0; COMMAND_RECORD_LEN]).ok()?;
    typed.write_into(&mut record).ok()?;
    Some(record)
}

impl Simulation {
    /// Encode the native synchronized record for one locally issued wall sale.
    /// House bytes are HouseClass registration indices, never interner ids.
    pub fn encode_sell_wall_at_cell_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
        x: i16,
        y: i16,
    ) -> Option<CommandRecord> {
        encode_sell_wall_at_cell_record(&self.session, &self.houses, command_owner, x, y)
    }
}

/// Encode the native synchronized record for one locally issued wall sale.
/// House bytes are HouseClass registration indices, never interner ids.
pub fn encode_sell_wall_at_cell_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    x: i16,
    y: i16,
) -> Option<CommandRecord> {
    if !houses.contains_key(&command_owner) {
        return None;
    }
    let house_id = command_sender(session, houses, command_owner)?;
    SellWallAtCellRecord {
        house_id,
        frame: session.binary_frame(),
        x,
        y,
    }
    .encode()
    .ok()
}

impl Simulation {
    /// Ares 3.0 RaiseTrenchRedirectClick (`1006A170`, from the Enter click
    /// of `10016F60`, hook `0x443414`): the TrenchRedirectClick event (0x60)
    /// naming the clicked building's `cell` and the selected trench
    /// `source_id`, stamped with the source building's House.
    pub fn encode_ares_trench_redirect_record(
        &self,
        source_id: u64,
        (x, y): (u16, u16),
    ) -> Option<CommandRecord> {
        encode_ares_trench_redirect_record(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            source_id,
            (x, y),
        )
    }
}

/// Ares 3.0 RaiseTrenchRedirectClick (`1006A170`, from the Enter click
/// of `10016F60`, hook `0x443414`): the TrenchRedirectClick event (0x60)
/// naming the clicked building's `cell` and the selected trench
/// `source_id`, stamped with the source building's House.
pub fn encode_ares_trench_redirect_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    source_id: u64,
    (x, y): (u16, u16),
) -> Option<CommandRecord> {
    let owner = entities.get(source_id)?.owner();
    let house_id = subject_command_sender(session, houses, owner, CommandCapability::Tactical)?;
    crate::sim::command::AresTrenchRedirectRecord::encode_cell(
        house_id,
        session.binary_frame() as i32,
        (i16::try_from(x).ok()?, i16::try_from(y).ok()?),
        i32::try_from(source_id).ok()?,
    )
    .ok()
}

impl Simulation {
    /// Encode the header-only native EXIT event issued by Abort confirmation.
    /// House bytes are HouseClass registration indices, never interner ids.
    pub fn encode_exit_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
    ) -> Option<CommandRecord> {
        encode_exit_record(&self.session, &self.houses, command_owner)
    }
}

/// Encode the header-only native EXIT event issued by Abort confirmation.
/// House bytes are HouseClass registration indices, never interner ids.
pub fn encode_exit_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
) -> Option<CommandRecord> {
    encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::EXIT_OPCODE,
    )
}

pub fn encode_options_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
) -> Option<CommandRecord> {
    encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::OPTIONS_OPCODE,
    )
}

impl Simulation {
    pub fn encode_latency_fudge_record(
        &self,
        command_owner: InternedId,
        value: i32,
    ) -> Option<CommandRecord> {
        encode_latency_fudge_record(&self.session, &self.houses, command_owner, value)
    }
}

pub fn encode_latency_fudge_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    value: i32,
) -> Option<CommandRecord> {
    encode_int_event(
        session,
        houses,
        command_owner,
        crate::sim::command::LATENCY_FUDGE_OPCODE,
        value,
    )
}

impl Simulation {
    /// EVENT_DESTRUCT's header-only record: `EventClass(index, 8)`
    /// (`0x004C66C0`) writes only the type, House and frame.
    pub fn encode_destruct_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
    ) -> Option<CommandRecord> {
        encode_destruct_record(&self.session, &self.houses, command_owner)
    }
}

/// EVENT_DESTRUCT's header-only record: `EventClass(index, 8)`
/// (`0x004C66C0`) writes only the type, House and frame.
pub fn encode_destruct_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
) -> Option<CommandRecord> {
    encode_header_event(
        session,
        houses,
        command_owner,
        crate::sim::command::DESTRUCT_OPCODE,
    )
}

impl Simulation {
    /// EVENT_REMOVEPLAYER's record: the header House is the sender, the
    /// dword payload the removed sender (`0x004C6720`), its House's index
    /// unless players share Houses.
    pub fn encode_remove_player_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
        source: i32,
    ) -> Option<CommandRecord> {
        encode_remove_player_record(&self.session, &self.houses, command_owner, source)
    }
}

/// EVENT_REMOVEPLAYER's record: the header House is the sender, the
/// dword payload the removed sender (`0x004C6720`), its House's index
/// unless players share Houses.
pub fn encode_remove_player_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    source: i32,
) -> Option<CommandRecord> {
    encode_int_event(
        session,
        houses,
        command_owner,
        crate::sim::command::REMOVE_PLAYER_OPCODE,
        source,
    )
}

impl Simulation {
    /// EVENT_ALLY's record: the header House is the sender, the dword
    /// payload the other House's index (`0x00731877..0x007318C8`).
    pub fn encode_ally_record(
        &self,
        command_owner: crate::sim::intern::InternedId,
        house_index: i32,
    ) -> Option<CommandRecord> {
        encode_ally_record(&self.session, &self.houses, command_owner, house_index)
    }
}

/// EVENT_ALLY's record: the header House is the sender, the dword
/// payload the other House's index (`0x00731877..0x007318C8`).
pub fn encode_ally_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    house_index: i32,
) -> Option<CommandRecord> {
    encode_int_event(
        session,
        houses,
        command_owner,
        crate::sim::command::ALLY_OPCODE,
        house_index,
    )
}

impl Simulation {
    /// VERA extension: a Wasm client module's message (RFC 0001 section
    /// 10) from `command_owner`'s sender, for the simulation module of
    /// `source` (0 mod, 1 map). `None` for a house this process does not
    /// send for, an unknown source or a message over
    /// [`crate::sim::command::MODULE_MESSAGE_BYTES`].
    pub fn encode_module_message_record(
        &self,
        command_owner: InternedId,
        source: u8,
        data: &[u8],
    ) -> Option<CommandRecord> {
        encode_module_message_record(&self.session, &self.houses, command_owner, source, data)
    }

    /// Encode one loadout event with this player's authenticated sender.
    pub fn encode_dropship_loadout_record(
        &self,
        command_owner: InternedId,
        picks: &[u8],
        base: &[u8],
    ) -> Option<CommandRecord> {
        if !self.houses.contains_key(&command_owner) {
            return None;
        }
        crate::sim::command::DropshipLoadoutRecord {
            house_id: command_sender(&self.session, &self.houses, command_owner)?,
            frame: self.session.binary_frame() as i32,
            picks: picks.to_vec(),
            base: base.to_vec(),
        }
        .encode()
    }

    /// VERA extension: the event that hands the House at registration index
    /// `house_index` to `controller` ([`crate::sim::stand_in`]), from
    /// `command_owner`'s sender. `None` for a House this process does not
    /// send for.
    pub fn encode_hand_over_record(
        &self,
        command_owner: InternedId,
        house_index: i32,
        controller: crate::sim::command::HouseController,
    ) -> Option<CommandRecord> {
        if !self.houses.contains_key(&command_owner) {
            return None;
        }
        crate::sim::command::HandOverRecord {
            house_id: command_sender(&self.session, &self.houses, command_owner)?,
            frame: self.session.binary_frame() as i32,
            house_index,
            controller,
        }
        .encode()
    }

    /// VERA extension: the event with which `command_owner`'s player is
    /// `here`, or leaves for now, from a game that has `reached` this frame
    /// ([`crate::sim::stand_in`]). `None` for a House this process does not
    /// send for.
    pub fn encode_presence_record(
        &self,
        command_owner: InternedId,
        here: bool,
        reached: u32,
    ) -> Option<CommandRecord> {
        if !self.houses.contains_key(&command_owner) {
            return None;
        }
        crate::sim::command::PresenceRecord {
            house_id: command_sender(&self.session, &self.houses, command_owner)?,
            frame: self.session.binary_frame() as i32,
            here,
            reached,
        }
        .encode()
    }

    /// Encode one draft preview event (0x39) with this player's sender.
    pub fn encode_dropship_draft_record(
        &self,
        command_owner: InternedId,
        picks: &[u8],
        base: &[u8],
    ) -> Option<CommandRecord> {
        if !self.houses.contains_key(&command_owner) {
            return None;
        }
        crate::sim::command::DropshipLoadoutRecord {
            house_id: command_sender(&self.session, &self.houses, command_owner)?,
            frame: self.session.binary_frame() as i32,
            picks: picks.to_vec(),
            base: base.to_vec(),
        }
        .encode_draft()
    }
}

/// VERA extension: a Wasm client module's message (RFC 0001 section
/// 10) from `command_owner`'s sender, for the simulation module of
/// `source` (0 mod, 1 map). `None` for a house this process does not
/// send for, an unknown source or a message over
/// [`crate::sim::command::MODULE_MESSAGE_BYTES`].
pub fn encode_module_message_record(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
    source: u8,
    data: &[u8],
) -> Option<CommandRecord> {
    if !houses.contains_key(&command_owner) {
        return None;
    }
    crate::sim::command::ModuleMessageRecord {
        house_id: command_sender(session, houses, command_owner)?,
        frame: session.binary_frame() as i32,
        source,
        data: data.to_vec(),
    }
    .encode()
}

/// `EventClass(house, type, value)` (`0x004C6720`): a header event
/// whose payload is one unmodified signed dword.
fn encode_int_event(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    opcode: u8,
    value: i32,
) -> Option<CommandRecord> {
    let mut record = encode_header_event(session, houses, command_owner, opcode)?;
    record.payload_mut()[..4].copy_from_slice(&value.to_le_bytes());
    Some(record)
}

fn encode_header_event(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: crate::sim::intern::InternedId,
    opcode: u8,
) -> Option<CommandRecord> {
    if !houses.contains_key(&command_owner) {
        return None;
    }
    encode_source_header_event(
        session.binary_frame(),
        command_sender(session, houses, command_owner)?,
        opcode,
    )
}

fn encode_source_header_event(binary_frame: u32, source: i8, opcode: u8) -> Option<CommandRecord> {
    CommandRecord::encode(opcode, i32::from(source), binary_frame as i32, &[]).ok()
}

/// For stock ARCHIVE and DETONATE the subject contributes the header.
/// A match with explicit grants binds that header to the local seat.
fn subject_command_sender(
    session: &ScenarioSession,
    houses: &Houses,
    subject: InternedId,
    capability: CommandCapability,
) -> Option<i8> {
    if !session.has_custom_control_grants() {
        return command_sender(session, houses, subject);
    }
    let (source, _) = local_grant_source(session, houses)?;
    control_scope_for_source(session, houses, source, subject)
        .permits(capability)
        .then_some(source)
}

/// The sender byte this process writes for `command_owner`'s commands:
/// its own network source for the House it shares (VERA shared
/// control), otherwise the House's index.
pub(crate) fn command_sender(
    session: &ScenarioSession,
    houses: &Houses,
    command_owner: InternedId,
) -> Option<i8> {
    if session.has_custom_control_grants() {
        let (source, primary) = local_grant_source(session, houses)?;
        return (command_owner == primary).then_some(source);
    }
    if let Some(source) = session.local_shared_house_source()
        && control_projection(session, houses).local_command_house() == Some(command_owner)
    {
        return Some(source);
    }
    houses
        .index_of(command_owner)
        .and_then(|index| i8::try_from(index).ok())
}

/// The registered House a command record's sender byte names, the one
/// sender admission for every record. VERA shared control: the sender
/// is a network source, which is its House index unless players share
/// Houses (`ScenarioSession::network_source_house`).
pub(crate) fn command_sender_owner(
    session: &ScenarioSession,
    houses: &Houses,
    sender: i8,
) -> Option<InternedId> {
    let index = session.network_source_house(sender)?;
    houses.order().get(index).copied()
}

/// Resolve the House that owns a native production, placement or power
/// operation. An explicit target is authorized with the original source
/// before its nested native payload is used. Dispatch separately checks
/// that this record carries its admitted queue source.
pub(in crate::sim::world) fn house_command_record<'a>(
    session: &ScenarioSession,
    houses: &Houses,
    record: &'a CommandRecord,
) -> Option<(InternedId, Cow<'a, CommandRecord>)> {
    if record.opcode() != crate::sim::command::TARGET_HOUSE_OPCODE {
        let owner = command_sender_owner(session, houses, record.house_id())?;
        return Some((owner, Cow::Borrowed(record)));
    }
    let requested = crate::sim::command::TargetHouseRecord::decode(record)?;
    let owner = *houses.order().get(usize::from(requested.target_house))?;
    let source = record.house_id();
    admitted_grant_source_owner(session, houses, source)?;
    control_scope_for_source(session, houses, source, owner)
        .permits(CommandCapability::FullControl)
        .then_some((owner, Cow::Owned(requested.command)))
}

/// VERA shared control: whether House `owner` still has an admitted
/// sender other than `sender`. A House nobody shares has one sender, so
/// its EXIT, DESTRUCT or loss always ends it, as in gamemd.
pub(super) fn house_keeps_other_sender(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    sender: i8,
) -> bool {
    let (Some(timing), Some(house)) = (session.network_command_timing(), houses.index_of(owner))
    else {
        return false;
    };
    session
        .network_sources(houses.order().len())
        .any(|(other, other_house)| {
            other_house == house && other != sender && timing.admits_source(other)
        })
}

impl Simulation {
    /// The players who control `house`, by command source: more than one with
    /// VERA shared control, less those who left; none without network senders.
    pub(crate) fn house_players(&self, house: InternedId) -> impl Iterator<Item = i8> + '_ {
        let timing = self.session.network_command_timing();
        let index = self.houses.index_of(house);
        self.session
            .network_sources(self.houses.order().len())
            .filter(move |&(source, owner)| {
                Some(owner) == index && timing.is_some_and(|timing| timing.admits_source(source))
            })
            .map(|(source, _)| source)
    }

    /// How many players control `house`; one without network senders.
    pub fn house_player_count(&self, house: InternedId) -> usize {
        self.house_players(house).count().max(1)
    }
}

/// The sender of the executing command: its record's header byte, or a
/// semantic envelope's House index (offline, where nobody shares).
pub(super) fn executing_sender(
    session: &ScenarioSession,
    houses: &Houses,
    sender: Option<i8>,
    owner: InternedId,
) -> Option<i8> {
    match (session.execution_topology().is_lockstep(), sender) {
        (true, Some(source)) => Some(source),
        (true, None) if session.shares_houses() => None,
        (false, Some(_) | None) | (true, None) => houses
            .index_of(owner)
            .and_then(|index| i8::try_from(index).ok()),
    }
}

impl Simulation {
    /// VERA shared control: whether another player still controls the local
    /// player's House.
    pub fn local_house_has_teammate(&self) -> bool {
        local_house_has_teammate(&self.session, &self.houses)
    }
}

/// VERA shared control: whether another player still controls the local
/// player's House.
pub fn local_house_has_teammate(session: &ScenarioSession, houses: &Houses) -> bool {
    match (session.local_shared_house_source(), session.current_house()) {
        (Some(sender), Some(owner)) => house_keeps_other_sender(session, houses, owner, sender),
        _ => false,
    }
}

impl Simulation {
    /// Decode one synchronized record after its queue has admitted the stamped
    /// frame. The semantic envelope is only a typed execution view of the raw
    /// bytes; timing/processed-bit ownership remains with the raw queue.
    /// Every typed view below reads its House from this same header byte.
    pub fn decode_native_command_record(
        &self,
        record: &CommandRecord,
        execute_tick: u64,
    ) -> Option<CommandEnvelope> {
        decode_native_command_record(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            record,
            execute_tick,
        )
    }
}

/// Decode one synchronized record after its queue has admitted the stamped
/// frame. The semantic envelope is only a typed execution view of the raw
/// bytes; timing/processed-bit ownership remains with the raw queue.
/// Every typed view below reads its House from this same header byte.
pub fn decode_native_command_record(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    record: &CommandRecord,
    execute_tick: u64,
) -> Option<CommandEnvelope> {
    let owner = command_sender_owner(session, houses, record.house_id())?;
    let envelope = |command| Some(CommandEnvelope::new(owner, execute_tick, command));
    let raw = || {
        envelope(Command::SynchronizedRecord {
            record: record.clone(),
        })
    };
    if let Some(order) = crate::sim::command::MoveTogetherRecord::decode(record) {
        entities.get(u64::from(order.actor))?;
        return raw();
    }
    if let Some(event) = RepairRecord::decode(record) {
        let entity_id = u64::try_from(event.entity_id).ok()?;
        return envelope(Command::ToggleRepair { entity_id });
    }
    if let Some(event) = ArchiveRecord::decode(record) {
        // Preserve late object lookup and NULL. These semantic views do
        // not replace the native record held by queues/replay/snapshots.
        let entity_id = u64::try_from(event.entity_id).ok()?;
        return match event.target {
            // The Cell words are carried as the MegaMission arm's below.
            MegaMissionTarget::Cell { x, y } => envelope(Command::SetRally {
                rx: x as u16,
                ry: y as u16,
                producer_ids: vec![entity_id],
            }),
            MegaMissionTarget::Object { id } if id >= 0 => envelope(Command::ArchiveObject {
                entity_id,
                target_id: id as u64,
            }),
            _ => raw(),
        };
    }
    if let Some(event) = ObjectActionRecord::decode(record) {
        let entity_id = u64::try_from(event.entity_id).ok()?;
        return envelope(match event.action {
            ObjectAction::Sell => Command::SellBuilding { entity_id },
            ObjectAction::Primary => Command::TogglePrimaryFactory { entity_id },
            ObjectAction::EjectBunker => Command::EjectBunker {
                bunker_id: entity_id,
            },
        });
    }
    if let Some(event) = CycleProducerRecord::decode(record) {
        return envelope(Command::CycleProducerFocus {
            category: event.category,
        });
    }
    // Ares 3.0 TrenchRedirectClick (0x60) stays raw until its handler,
    // which answers on the switch; no stock opcode decodes as 0x60, and
    // only a game Ares plays in encodes one.
    if crate::sim::command::AresTrenchRedirectRecord::decode(record).is_some() {
        return raw();
    }
    // DETONATE stays raw until its handler, which resolves the carrier
    // late, as Execute does.
    if crate::sim::command::DetonateRecord::decode(record).is_some() {
        return raw();
    }
    if ProductionRecord::decode(record).is_some()
        || PlaceRecord::decode(record).is_some()
        || SpecialPlaceRecord::decode(record).is_some()
        || SuperBuildingPlaceRecord::decode(record).is_some()
        || PaidSuperRecord::decode(record).is_some()
        || record.opcode() == crate::sim::command::TARGET_HOUSE_OPCODE
    {
        // Keep selectors raw: a category-only semantic view loses Naval,
        // RTTI aliases and the -1 wildcard before the House receiver runs.
        return raw();
    }
    if let Some(typed) = DeployRecord::decode(record) {
        let entity_id = u64::try_from(typed.entity_id).ok()?;
        entities.get(entity_id)?;
        return envelope(Command::DeployMcv { entity_id });
    }
    if record.opcode() == crate::sim::command::OPTIONS_OPCODE {
        return envelope(Command::OpenOptions);
    }
    if record.opcode() == crate::sim::command::LATENCY_FUDGE_OPCODE {
        return envelope(Command::SetLatencyFudge {
            value: i32::from_le_bytes(record.payload_field::<0, 4>()),
        });
    }
    // PlanMgr637E00/638120 owns the payload and validates live actors.
    // Keep its native byte record intact through the scheduled envelope.
    if matches!(record.opcode(), 0x2A..=0x2C)
        || matches!(MegaMissionRecord::planning_flag(record), Some(1 | 2))
    {
        return envelope(Command::PlanningRecord {
            record: record.clone(),
        });
    }
    if let Some(typed) = StopRecord::decode(record) {
        let entity_id = u64::try_from(typed.entity_id).ok()?;
        entities.get(entity_id)?;
        return envelope(Command::Stop { entity_id });
    }
    if let Some(typed) = ScatterRecord::decode(record) {
        let entity_id = u64::try_from(typed.entity_id).ok()?;
        entities.get(entity_id)?;
        return envelope(Command::Scatter { entity_id });
    }
    if let Some(typed) = MegaMissionRecord::decode(record) {
        let entity_id = u64::try_from(typed.source_id).ok()?;
        entities.get(entity_id)?;
        // Keep NavComAux in the native carrier until execution, where
        // the shared MegaMission receiver applies it after the setters.
        if typed.auxiliary != MegaMissionTarget::Null {
            return raw();
        }
        // A Cell word is the native signed short, carried bit for bit
        // in the u16 (-1 is 0xFFFF): every consumer reads it back as i16
        // (`TargetKind::cell_identity`), and a cell off the map, which a
        // peer may name, resolves to the shared fallback CellClass as
        // `MapClass::Get_CellClass` does (`Simulation::resolve_event_token`).
        let target = |token: MegaMissionTarget| -> Option<Option<combat::TargetKind>> {
            Some(match token {
                MegaMissionTarget::Null => None,
                MegaMissionTarget::Cell { x, y } => {
                    Some(combat::TargetKind::Cell(x as u16, y as u16))
                }
                MegaMissionTarget::Object { id } => {
                    Some(combat::TargetKind::Entity(u64::try_from(id).ok()?))
                }
            })
        };
        let command = match typed.order {
            MegaMissionOrder::Attack {
                target: attack_target,
            } => match target(attack_target)? {
                // Ctrl and ordinary Attack encode identical bytes.
                Some(combat::TargetKind::Entity(target_id)) => Command::Attack {
                    attacker_id: entity_id,
                    target_id,
                },
                Some(combat::TargetKind::Cell(target_rx, target_ry)) => Command::ForceAttackCell {
                    attacker_id: entity_id,
                    target_rx,
                    target_ry,
                },
                None => return None,
            },
            MegaMissionOrder::AttackMove {
                target: attack_target,
                destination,
            } => Command::AttackMove {
                entity_id,
                target: target(attack_target)?,
                destination: target(destination)?,
            },
            MegaMissionOrder::Move { target_x, target_y } => Command::Move {
                entity_id,
                target_rx: target_x as u16,
                target_ry: target_y as u16,
            },
            MegaMissionOrder::MoveToDeck {
                target_x,
                target_y,
                level,
            } => Command::MoveToDeck {
                entity_id,
                target_rx: target_x as u16,
                target_ry: target_y as u16,
                level,
            },
            MegaMissionOrder::MoveToObject { id } => Command::MoveToObject {
                entity_id,
                target_id: u64::try_from(id).ok()?,
            },
            MegaMissionOrder::AreaGuard { post } => Command::Guard {
                entity_id,
                target: target(post)?,
            },
            MegaMissionOrder::Mission {
                mission,
                target: order_target,
                destination,
            } => Command::MegaMission {
                entity_id,
                mission,
                target: target(order_target)?,
                destination: target(destination)?,
            },
        };
        return envelope(command);
    }

    // Event2D4C6E2E resolves its House and calls50C8C0 without input
    //lock, cooldown, selection or product admission being repeated.
    if record.opcode() == crate::sim::command::CHEER_OPCODE {
        return envelope(Command::Cheer);
    }

    if ExitRecord::decode(record).is_some() {
        return envelope(Command::ExitMatch);
    }

    let house_index_event: Option<fn(i32) -> Command> = match record.opcode() {
        crate::sim::command::REMOVE_PLAYER_OPCODE => {
            Some(|source| Command::RemovePlayer { source })
        }
        crate::sim::command::ALLY_OPCODE => Some(|house_index| Command::Ally { house_index }),
        _ => None,
    };
    if let Some(command) = house_index_event {
        let other = i32::from_le_bytes(record.payload_field::<0, 4>());
        return envelope(command(other));
    }

    if record.opcode() == crate::sim::command::DESTRUCT_OPCODE {
        return envelope(Command::Destruct);
    }

    // VERA 0x34: a Wasm client module's message; its sender is the
    // header's (RFC 0001 section 10).
    if record.opcode() == crate::sim::command::VERA_MODULE_MESSAGE_OPCODE {
        let typed = crate::sim::command::ModuleMessageRecord::decode(record)?;
        return envelope(Command::ModuleMessage {
            source: typed.source,
            data: typed.data,
        });
    }

    if record.opcode() == crate::sim::command::VERA_DROPSHIP_LOADOUT_OPCODE {
        let typed = crate::sim::command::DropshipLoadoutRecord::decode(record)?;
        return envelope(Command::DropshipLoadout {
            picks: typed.picks,
            base: typed.base,
        });
    }

    if record.opcode() == crate::sim::command::VERA_DROPSHIP_DRAFT_OPCODE {
        let typed = crate::sim::command::DropshipLoadoutRecord::decode_draft(record)?;
        return envelope(Command::DropshipDraft {
            picks: typed.picks,
            base: typed.base,
        });
    }

    if record.opcode() == crate::sim::command::VERA_HAND_OVER_OPCODE {
        let typed = crate::sim::command::HandOverRecord::decode(record)?;
        return envelope(Command::HandOver {
            house_index: typed.house_index,
            controller: typed.controller,
        });
    }

    if record.opcode() == crate::sim::command::VERA_PRESENCE_OPCODE {
        let typed = crate::sim::command::PresenceRecord::decode(record)?;
        return envelope(Command::Presence {
            here: typed.here,
            reached: typed.reached,
        });
    }

    // Native opcode 0x0D (EventClass::Execute type-13 @ 0x004C794B): the
    // payload dword at Event+7 is the new GameSpeed setting; the changer is
    // the header house. It is SetGameSpeed's live-network twin.
    if let Some(typed) = GameSpeedRecord::decode(record) {
        let speed = u8::try_from(typed.speed).ok()?;
        return envelope(Command::LiveGameSpeed { speed });
    }

    // Native opcodes 0x01/0x02 (EventClass::Execute branches 0x004C6CF0 /
    // 0x004C6D4D) drive the Building+660 latch via GoOnline 0x00452260 /
    // GoOffline 0x00452360; the direction is the opcode, the target the
    // Abstract token at payload[0..4] (kind 0x34). No owner check here --
    // input gating is the client's job, as in native.
    if matches!(
        record.opcode(),
        BUILDING_ON_LINE_OPCODE | BUILDING_OFF_LINE_OPCODE
    ) {
        let typed = BuildingOnLineRecord::decode(record)?;
        let entity_id = u64::try_from(typed.entity_id).ok()?;
        entities.get(entity_id)?;
        return envelope(Command::SetBuildingOnLine {
            entity_id,
            on: typed.on,
        });
    }

    let typed = SellWallAtCellRecord::decode(record)?;
    envelope(Command::SellWallAtCell {
        x: typed.x,
        y: typed.y,
    })
}
