//! Trigger runtime lifecycle: restore validation, definition installation,
//! live Tag/Trigger construction and timer resets, map classification,
//! object/team/cell Tag attachment and deferred deletion.

#[cfg(any(test, feature = "dev-overlays"))]
use super::TriggerTraceEvent;
use super::{
    DefinitionReference, LOGICAL_FRAMES_PER_SECOND, LiveTag, LiveTrigger, RetainedLocalVariables,
    RuntimeDefinitions, TagAttachment, TriggerRuntime, resolve_trigger_house,
    validate_live_registry,
};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_value::crt_atoi;
use crate::sim::anim_class::AnimStore;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::DeferredDeleteQueue;
use crate::sim::world::LogicVector;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::SpotlightStore;
use crate::sim::world::classify_object;
use std::collections::BTreeSet;

/// Validate this owner's retained identities before the restore coordinator
/// publishes a candidate. No map re-read or live constructor runs on load.
/// Destruction may leave orphan Triggers until their shared725C70 tickets
/// are consumed, so that native intermediate state remains admissible.
/// `ares` is the loading game's `RuleSet::ares_form`, which decides the
/// Tag flags a registration is checked against.
pub(crate) fn validate_restored_trigger_runtime(
    logic: &LogicVector,
    entities: &EntityStore,
    anims: &AnimStore,
    voxel_anims: &VoxelAnimStore,
    spotlights: &SpotlightStore,
    particle_systems: &ParticleSystemStore,
    pending_delete: &DeferredDeleteQueue,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    waves: &WaveStore,
    teams: &dyn crate::sim::teams::TeamRoster,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    ares: bool,
) -> Result<(), String> {
    let runtime = triggers;
    let definitions = runtime.tables();
    runtime.module.validate()?;
    if definitions.team_tags.len() != definitions.team_types.len()
        || definitions
            .team_tags
            .iter()
            .flatten()
            .any(|&tag| tag >= definitions.tag_types.len())
    {
        return Err("TeamType has an unresolved retained TagType reference".to_string());
    }
    if runtime.globals_set.iter().any(|&index| index >= 50)
        || runtime.locals_set.iter().any(|&index| index >= 100)
    {
        return Err("Scenario variable index is outside its native owner".to_string());
    }
    for (index, typ) in definitions.trigger_types.iter().enumerate() {
        if typ
            .linked
            .is_some_and(|linked| linked >= definitions.trigger_types.len())
        {
            return Err(format!("TriggerType {index} has an unresolved linked type"));
        }
        if typ.events.iter().any(|event| {
            event
                .retained_house
                .is_some_and(|house| !houses.contains_key(&house))
        }) {
            return Err(format!(
                "TriggerType {index} has an unresolved retained event House"
            ));
        }
        for action in &typ.actions {
            let resolves = match action.reference {
                Some(DefinitionReference::Team(index)) => index < definitions.team_types.len(),
                Some(DefinitionReference::Trigger(index)) => {
                    index < definitions.trigger_types.len()
                }
                Some(DefinitionReference::Tag(index)) => index < definitions.tag_types.len(),
                None => true,
            };
            if !resolves {
                return Err(format!(
                    "TriggerType {index} has an unresolved action reference"
                ));
            }
        }
    }
    for (index, typ) in definitions.tag_types.iter().enumerate() {
        if typ
            .trigger
            .is_some_and(|trigger| trigger >= definitions.trigger_types.len())
        {
            return Err(format!("TagType {index} has an unresolved TriggerType"));
        }
    }
    validate_live_registry("Tag", &runtime.tags, &runtime.tag_order)?;
    validate_live_registry("Trigger", &runtime.triggers, &runtime.trigger_order)?;
    let mut trigger_parents = BTreeSet::new();
    for (index, tag) in runtime
        .tags
        .iter()
        .enumerate()
        .filter_map(|(index, tag)| tag.as_ref().map(|tag| (index, tag)))
    {
        let Some(typ) = definitions.tag_types.get(tag.type_index) else {
            return Err(format!("Tag {index} has an unresolved TagType"));
        };
        let mut chain = Vec::new();
        let mut visited = BTreeSet::new();
        let mut next = typ.trigger;
        while let Some(type_index) = next {
            if !visited.insert(type_index) {
                break;
            }
            chain.push(type_index);
            next = definitions.trigger_types[type_index].linked;
        }
        chain.reverse();
        let mut remaining = chain.as_slice();
        for &trigger in &tag.triggers {
            let Some(live) = runtime.trigger(trigger) else {
                return Err(format!(
                    "Tag {index} has an unresolved live Trigger {trigger}"
                ));
            };
            if !trigger_parents.insert(trigger) {
                return Err(format!("Trigger {trigger} is linked by multiple live Tags"));
            }
            let Some(position) = remaining.iter().position(|&typ| typ == live.type_index) else {
                return Err(format!(
                    "Tag {index} has a Trigger outside its retained linked-type order"
                ));
            };
            remaining = &remaining[position + 1..];
        }
    }
    let queued_triggers: BTreeSet<_> = pending_delete
        .retained_tickets()
        .filter_map(|ticket| match ticket {
            crate::sim::world::DeferredDeleteTicket::Trigger(index) => Some(index),
            _ => None,
        })
        .collect();
    for (index, trigger) in runtime
        .triggers
        .iter()
        .enumerate()
        .filter_map(|(index, trigger)| trigger.as_ref().map(|trigger| (index, trigger)))
    {
        if trigger
            .retained_house
            .is_some_and(|house| !houses.contains_key(&house))
        {
            return Err(format!("Trigger {index} has an unresolved retained House"));
        }
        if trigger.type_index >= definitions.trigger_types.len() {
            return Err(format!("Trigger {index} has an unresolved TriggerType"));
        }
        if !trigger_parents.contains(&index) && !queued_triggers.contains(&index) {
            return Err(format!(
                "Trigger {index} has neither a live Tag nor a deferred destructor"
            ));
        }
    }
    for (name, tags, flag) in [
        ("Logic", &runtime.logic_tags, 16),
        ("Map", &runtime.map_tags, 4),
    ] {
        let mut seen = BTreeSet::new();
        for &index in tags {
            let Some(tag) = runtime.tag(index) else {
                return Err(format!("{name} references unresolved Tag {index}"));
            };
            if !seen.insert(index) || definitions.classification(tag.type_index, ares) & flag == 0 {
                return Err(format!(
                    "{name} has an invalid registration for Tag {index}"
                ));
            }
        }
    }
    for (&house, tags) in &runtime.house_tags {
        if !houses.contains_key(&house) {
            return Err(format!(
                "House Tag list references unresolved House {}",
                house.index()
            ));
        }
        let mut seen = BTreeSet::new();
        for &index in tags {
            let Some(tag) = runtime.tag(index) else {
                return Err(format!("House references unresolved Tag {index}"));
            };
            if !seen.insert(index) || definitions.classification(tag.type_index, ares) & 8 == 0 {
                return Err(format!("House has an invalid registration for Tag {index}"));
            }
        }
    }
    for (&attachment, &index) in &runtime.attachments {
        if runtime.tag(index).is_none() {
            return Err(format!("{attachment:?} references unresolved Tag {index}"));
        }
        let resolves = match attachment {
            TagAttachment::Object(id) => classify_object(
                logic,
                entities,
                anims,
                voxel_anims,
                spotlights,
                particle_systems,
                terrain_objects,
                projectiles,
                waves,
                smudge_grid,
                id,
            )
            .is_some(),
            TagAttachment::Team(id) => teams.team(id).is_some(),
        };
        if !resolves {
            return Err(format!(
                "Tag {index} has an unresolved {attachment:?} attachment"
            ));
        }
    }
    for (&cell, &index) in &runtime.cell_tags {
        if runtime.tag(index).is_none() {
            return Err(format!("Cell {cell:?} references unresolved Tag {index}"));
        }
        let resolves = resolved_terrain.is_some_and(|terrain| match cell {
            NativeCellIdentity::Real(index) => terrain.cells().get(index).is_some_and(|cell| {
                terrain.native_cell_identity((cell.rx as i16, cell.ry as i16))
                    == NativeCellIdentity::Real(index)
            }),
            NativeCellIdentity::Dummy => true,
        });
        if !resolves {
            return Err(format!("Tag {index} has an unresolved {cell:?} attachment"));
        }
    }
    // Original Object5F3B80/Techno6F4500 destructors do not call
    // SetTag5F5B50(nullptr). A native Tag can therefore retain a counter
    // after its last attached object is gone. Keep the saved authority;
    // requiring equality with live indexes rejects valid death snapshots.
    // Executed: tag_lifecycle --damage-events object_destruction_controls.
    Ok(())
}

impl Simulation {
    /// Install fixed AIMD plus scenario AI definitions after RuleSet identities
    /// are interned and before the first gameplay tick. This is data ingress
    /// only: the installed VM contains no live TeamClass instances.
    ///
    /// A definition that names something the RuleSet lacks still installs, from
    /// fixed AIMD as from a scenario, and comes back as a logged diagnostic.
    /// gamemd refuses none of them: TaskForceClass::ReadINI (`0x006E8420`)
    /// keeps a member only when its type resolved; TeamTypeClass::ReadINI
    /// (`0x006F1090`) finds or allocates its Script and TaskForce;
    /// AITriggerTypeClass::ReadINI (`0x0041F580`) keeps a trigger whose owner
    /// (`nOwnerMode` stays 0) or condition object (null) did not resolve.
    pub fn install_team_ai_registry(
        &mut self,
        registry: &crate::rules::team_ai_ini::TeamAiIniRegistry,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Vec<crate::sim::teams::TeamAiInstallDiagnostic> {
        install_team_ai_registry(
            &mut self.interner,
            &mut *self.team_script_vm,
            &mut self.trigger_runtime,
            registry,
            rules,
        )
    }
}

/// Install fixed AIMD plus scenario AI definitions after RuleSet identities
/// are interned and before the first gameplay tick. This is data ingress
/// only: the installed VM contains no live TeamClass instances.
///
/// A definition that names something the RuleSet lacks still installs, from
/// fixed AIMD as from a scenario, and comes back as a logged diagnostic.
/// gamemd refuses none of them: TaskForceClass::ReadINI (`0x006E8420`)
/// keeps a member only when its type resolved; TeamTypeClass::ReadINI
/// (`0x006F1090`) finds or allocates its Script and TaskForce;
/// AITriggerTypeClass::ReadINI (`0x0041F580`) keeps a trigger whose owner
/// (`nOwnerMode` stays 0) or condition object (null) did not resolve.
pub fn install_team_ai_registry(
    interner: &mut StringInterner,
    teams: &mut dyn crate::sim::teams::TeamRoster,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    registry: &crate::rules::team_ai_ini::TeamAiIniRegistry,
    rules: &crate::rules::ruleset::RuleSet,
) -> Vec<crate::sim::teams::TeamAiInstallDiagnostic> {
    // Cold callers stage the same physical Team prefix. Ordinary loaders
    // already prepared the map and its action-created identities; never
    // replay those reads or replace that tail during AI installation.
    let staged = (!triggers.definitions_prepared).then(|| RuntimeDefinitions::read_teams(registry));
    let definitions = staged.as_ref().unwrap_or(triggers.tables());
    let (team_definitions, diagnostics) =
        crate::sim::teams::TeamDefinitions::from_prepared_ini_registry(
            registry,
            definitions,
            &mut *interner,
            rules,
        );
    teams.install_definitions(team_definitions);
    if let Some(definitions) = staged {
        triggers.definitions = definitions.into();
    }
    for diagnostic in &diagnostics {
        log::warn!("Team AI install diagnostic: {diagnostic:?}");
    }
    diagnostics
}

pub(crate) fn trigger_definitions_prepared(
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
) -> bool {
    triggers.definitions_prepared
}

impl Simulation {
    /// Snapshot the values that SetDefaults683610 and ClearScene6851F0 leave
    /// intact. Names come from the incoming map; no live Tag state transfers.
    pub fn retain_local_variables_for_fresh_load(&self) -> RetainedLocalVariables {
        retain_local_variables_for_fresh_load(&self.trigger_runtime)
    }
}

/// Snapshot the values that SetDefaults683610 and ClearScene6851F0 leave
/// intact. Names come from the incoming map; no live Tag state transfers.
pub fn retain_local_variables_for_fresh_load(
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
) -> RetainedLocalVariables {
    triggers.check_attached();
    RetainedLocalVariables {
        set: triggers.locals_set.clone(),
    }
}

impl Simulation {
    /// Install the outgoing values before ReadLocal689B20 and before any new
    /// Tag exists. This is a fresh-load handoff, never a saved-world overlay.
    pub fn inherit_local_variables_for_fresh_load(&mut self, prior: RetainedLocalVariables) {
        inherit_local_variables_for_fresh_load(&mut self.trigger_runtime, prior)
    }
}

/// Install the outgoing values before ReadLocal689B20 and before any new
/// Tag exists. This is a fresh-load handoff, never a saved-world overlay.
pub fn inherit_local_variables_for_fresh_load(
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    prior: RetainedLocalVariables,
) {
    assert!(!triggers.definitions_prepared);
    triggers.locals_set = prior.set;
}

impl Simulation {
    /// Full_Init687984..6879CB registry ingress. No live instance is created
    /// until a Cell/Object attachment or Fill classification requires it.
    pub fn initialize_trigger_definitions(
        &mut self,
        map: &crate::map::map_file::MapFile,
        teams: &crate::rules::team_ai_ini::TeamAiIniRegistry,
        eva: Option<&crate::rules::sound_ini::EvaRegistry>,
        sounds: Option<&crate::rules::sound_ini::SoundRegistry>,
        themes: Option<&crate::rules::theme_ini::ThemeCatalog>,
    ) {
        initialize_trigger_definitions(
            &self.session,
            &mut self.trigger_runtime,
            map,
            teams,
            eva,
            sounds,
            themes,
        )
    }
}

/// Full_Init687984..6879CB registry ingress. No live instance is created
/// until a Cell/Object attachment or Fill classification requires it.
pub fn initialize_trigger_definitions(
    session: &ScenarioSession,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    map: &crate::map::map_file::MapFile,
    teams: &crate::rules::team_ai_ini::TeamAiIniRegistry,
    eva: Option<&crate::rules::sound_ini::EvaRegistry>,
    sounds: Option<&crate::rules::sound_ini::SoundRegistry>,
    themes: Option<&crate::rules::theme_ini::ThemeCatalog>,
) {
    // ReadLocal689B2E clears names only. Missing second tokens and slots
    // absent from the map keep their current value;689C24 writes explicit
    // assignments directly without setter notifications or RNG draws.
    let mut locals_set = std::mem::take(&mut triggers.locals_set);
    for variable in map.local_variables.values() {
        match variable.initially_set {
            Some(true) => {
                locals_set.insert(variable.index);
            }
            Some(false) => {
                locals_set.remove(&variable.index);
            }
            None => {}
        }
    }
    let mut definitions = RuntimeDefinitions::read_map(map, teams, eva, sounds, themes);
    if session.execution_topology().is_lockstep() {
        for trigger in &mut definitions.trigger_types {
            for action in &mut trigger.actions {
                action.retain_network_playback();
            }
        }
    }
    *triggers = TriggerRuntime {
        definitions: definitions.into(),
        definitions_prepared: true,
        locals_set,
        ..TriggerRuntime::default()
    };
}

/// The difficulty triggers admit by: the player's campaign difficulty,
/// Normal (1) outside a campaign.
pub fn trigger_difficulty(
    session: &ScenarioSession,
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
) -> i32 {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = triggers;
    #[cfg(any(test, feature = "test-support"))]
    if let Some(difficulty) = triggers.fixture_difficulty {
        return difficulty;
    }
    session
        .campaign_house_difficulties()
        .map_or(1, |(player, _)| player.table_index() as i32)
}

/// Original Tag6E52A0 includes pending-but-not-yet-destroyed instances.
pub(super) fn shared_trigger_tag(
    session: &ScenarioSession,
    rng: &mut SimRng,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    type_index: usize,
) -> usize {
    if let Some(index) = triggers.tag_order.iter().copied().find(|&i| {
        triggers
            .tag(i)
            .is_some_and(|tag| tag.type_index == type_index)
    }) {
        return index;
    }
    construct_trigger_tag(session, rng, triggers, type_index)
}

pub(super) fn construct_trigger_tag(
    session: &ScenarioSession,
    rng: &mut SimRng,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    type_index: usize,
) -> usize {
    triggers.ensure_indexes();
    //6E4DE0/725FA0 call Abstract410170, whose ID remains-1: no
    // Create_ID410230 call and no Scenario numeric-ID draw occurs here.
    let tag_index = triggers.tags.len();
    triggers.tags.push(Some(LiveTag {
        type_index,
        triggers: Vec::new(),
        refs: 0,
        attached_cell: (0, 0),
        pending: false,
        dispatch_guard: false,
    }));
    triggers.indexes.tag_attachments.push(Vec::new());
    triggers.tag_order.push(tag_index);
    let mut next = triggers.tables().tag_types[type_index].trigger;
    let mut first_visited: Option<usize> = None;
    let mut visited_overflow: Option<BTreeSet<usize>> = None;
    let difficulty = trigger_difficulty(session, &*triggers);
    while let Some(type_index) = next {
        match first_visited {
            None => first_visited = Some(type_index),
            Some(first) if visited_overflow.is_none() => {
                if first == type_index {
                    break;
                }
                let mut set = BTreeSet::new();
                set.insert(first);
                set.insert(type_index);
                visited_overflow = Some(set);
            }
            Some(_) => {
                if !visited_overflow.as_mut().unwrap().insert(type_index) {
                    break;
                }
            }
        }
        let index = triggers.triggers.len();
        triggers.triggers.push(Some(LiveTrigger {
            type_index,
            timer: CdTimer::started(session.binary_frame() as i32, 0),
            completed: 0,
            retained_house: None,
            enabled: true,
            pending: false,
        }));
        triggers.indexes.trigger_parent_tag.push(Some(tag_index));
        triggers.trigger_order.push(index);
        // Reset726400 runs BEFORE enabled/difficulty admission.
        Simulation::reset_trigger_timers(session, &mut *rng, &mut *triggers, index);
        let typ = &triggers.tables().trigger_types[type_index];
        let enabled = typ.enabled && typ.admits_difficulty(difficulty);
        next = typ.linked;
        triggers.triggers[index]
            .as_mut()
            .expect("the Trigger was pushed just above")
            .enabled = enabled;
        triggers.tags[tag_index]
            .as_mut()
            .expect("the Tag was pushed at the top of this build")
            .triggers
            .insert(0, index);
    }
    #[cfg(any(test, feature = "dev-overlays"))]
    if triggers.trace.is_some() {
        let tag = triggers.trace_tag(tag_index);
        Simulation::trace_event(
            &mut *triggers,
            session.binary_frame(),
            |seq, binary_frame, parent| TriggerTraceEvent::TagConstructed {
                seq,
                binary_frame,
                parent,
                tag,
            },
        );
    }
    tag_index
}

impl Simulation {
    pub(super) fn reset_trigger_timers(
        session: &ScenarioSession,
        scenario_rng: &mut SimRng,
        trigger_runtime: &mut TriggerRuntime,
        index: usize,
    ) {
        let Some(trigger) = trigger_runtime.trigger(index) else {
            return;
        };
        let type_index = trigger.type_index;
        let event_count = trigger_runtime.tables().trigger_types[type_index]
            .events
            .len();
        for ordinal in 0..event_count {
            let event = &trigger_runtime
                .definitions
                .event(type_index, ordinal)
                .condition;
            let duration = match event.kind {
                13 => event.value.wrapping_mul(LOGICAL_FRAMES_PER_SECOND),
                51 => {
                    let value = event.value;
                    let drawn = scenario_rng.next_range_i32_inclusive(0, value);
                    (value / 2)
                        .wrapping_add(drawn)
                        .wrapping_mul(LOGICAL_FRAMES_PER_SECOND)
                }
                _ => continue,
            };
            let trigger = trigger_runtime.triggers[index]
                .as_mut()
                .expect("the Trigger was read live at the top of this reset");
            trigger.timer.start(session.binary_frame() as i32, duration);
            trigger.completed &= !(1u32.wrapping_shl(ordinal as u32));
        }
    }
}

/// Native4AD1B3 ordered CellTags reader. Run after Cell storage is installed
/// and before authored Techno attachments/Fill. Reads through shared INI
/// readers; registry/instance order is never taken from a HashMap scan.
pub fn install_authored_cell_trigger_tags(
    session: &ScenarioSession,
    rng: &mut SimRng,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    map: &crate::map::map_file::MapFile,
) {
    let Some(section) = map.ini.section("CellTags") else {
        return;
    };
    // Basic68A13D pushes default0; use the existing production reader.
    let format = map.basic.new_ini_format.unwrap_or(0);
    for key in section.keys() {
        let Some(name) = section.read_name(key, 128) else {
            continue;
        };
        //4AD20C resolves the allocating TagType factory before admission.
        let Some(type_index) = triggers.definitions.change(|tables| tables.tag_type(name)) else {
            continue;
        };
        let packed = crt_atoi(key);
        let stride = if format < 4 { 128 } else { 1000 };
        let cell = ((packed % stride) as i16, (packed / stride) as i16);
        let identity = Simulation::trigger_cell_identity(resolved_terrain, cell);
        if triggers.cell_tags.contains_key(&identity) {
            continue;
        }
        let tag = shared_trigger_tag(session, rng, triggers, type_index);
        triggers.tags[tag]
            .as_mut()
            .expect("`shared_trigger_tag` answers a live Tag")
            .attached_cell = cell;
        //4AD2C9 repeats5657A0 after live construction; a miss stamps the
        // same retained Dummy a second time before CellReplace485250.
        let identity = Simulation::trigger_cell_identity(resolved_terrain, cell);
        triggers.replace_cell_trigger_tag(identity, Some(tag));
    }
}

impl Simulation {
    /// Fill684D47..684EC1 registers in retained TagType order: map, Logic,
    /// then House. Registration does not increase the attachment refcount.
    pub fn classify_map_triggers(&mut self, rules: &crate::rules::ruleset::RuleSet) {
        classify_map_triggers(
            &self.interner,
            &self.session,
            &mut self.scenario_rng,
            &mut self.houses,
            &mut self.trigger_runtime,
            rules,
        )
    }
}

/// Fill684D47..684EC1 registers in retained TagType order: map, Logic,
/// then House. Registration does not increase the attachment refcount.
pub fn classify_map_triggers(
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    houses: &mut Houses,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if triggers.classified {
        return;
    }
    let ares = rules.ares_form();
    for type_index in 0..triggers.tables().tag_types.len() {
        let flags = triggers.tables().classification(type_index, ares);
        if flags & 4 != 0 {
            let tag = shared_trigger_tag(session, rng, triggers, type_index);
            triggers.map_tags.push(tag);
        }
        if flags & 16 != 0 {
            let tag = shared_trigger_tag(session, rng, triggers, type_index);
            triggers.logic_tags.push(tag);
        }
        if flags & 8 != 0 {
            let tag = shared_trigger_tag(session, rng, triggers, type_index);
            let owner = triggers.tables().tag_types[type_index]
                .trigger
                .and_then(|t| triggers.tables().trigger_types[t].owner.as_deref());
            if let Some(house) = resolve_trigger_house(interner, &*houses, owner, rules) {
                triggers.house_tags.entry(house).or_default().push(tag);
            }
        }
    }
    // Fill684EC3 counts each AllowWin TagType after registration, even
    // disabled ones. It counts definition families, not attached refs.
    for type_index in 0..triggers.tables().tag_types.len() {
        if !triggers.tables().has_action(type_index, 15) {
            continue;
        }
        let owner = triggers.tables().tag_types[type_index]
            .trigger
            .and_then(|t| triggers.tables().trigger_types[t].owner.as_deref());
        if let Some(house) = resolve_trigger_house(interner, &*houses, owner, rules)
            && let Some(house) = houses.get_mut(&house)
        {
            house.register_allow_win_tag_type();
        }
    }
    triggers.classified = true;
}

impl Simulation {
    pub(super) fn trigger_cell_identity(
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        cell: (i16, i16),
    ) -> NativeCellIdentity {
        let terrain = resolved_terrain
            .as_ref()
            .expect("live CellTags require installed native map cell storage");
        NativeCellQuery::canonical(terrain).lookup(cell)
    }

    /// Object+34 nonnull gate; dispatch itself owns Tag liveness.
    #[cfg(any(test, feature = "test-support"))]
    pub fn object_has_trigger_tag(&self, object: u64) -> bool {
        object_has_trigger_tag(&self.trigger_runtime, object)
    }
}

/// Object+34 nonnull gate; dispatch itself owns Tag liveness.
#[inline]
pub fn object_has_trigger_tag(
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    object: u64,
) -> bool {
    triggers.object_tag(object).is_some()
}

/// Object5F5B50 attachment funnel. An absent/null authored reference clears
/// the current attachment without destroying a zero-reference Tag.
pub(crate) fn attach_object_trigger_tag(
    session: &ScenarioSession,
    rng: &mut SimRng,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    object: u64,
    name: Option<&str>,
) {
    let type_index = name.and_then(|name| {
        triggers.tables().tag_types.iter().position(|typ| {
            typ.id.eq_ignore_ascii_case(name) || typ.name.eq_ignore_ascii_case(name)
        })
    });
    let tag = type_index.map(|typ| shared_trigger_tag(session, rng, triggers, typ));
    triggers.replace_trigger_tag_attachment(TagAttachment::Object(object), tag);
}

/// Team constructor6E8D76..6E8D99 allocates an independent Tag rather
/// than sharing the map TagType instance. Team+70 itself is uncounted;
/// members enter the ordinary Object5F5B50 reference-count funnel.
pub fn attach_team_trigger_tag(
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    team: u64,
    team_type: crate::sim::intern::InternedId,
) {
    let team_types_len = triggers.tables().team_types.len();
    if triggers.indexes.team_type_tag_cache.0 != team_types_len {
        triggers.indexes.team_type_tag_cache.0 = team_types_len;
        triggers.indexes.team_type_tag_cache.1.clear();
    }
    let type_index = if let Some(&cached) = triggers.indexes.team_type_tag_cache.1.get(&team_type) {
        cached
    } else {
        if triggers.indexes.team_type_tag_by_name.0 != team_types_len {
            let built = {
                // The linear scan took the first ASCII-case-insensitive match;
                // keep that order when building the transient name index.
                let definitions = triggers.tables();
                let mut by_name = crate::util::lookup_hash::LookupMap::default();
                for (index, id) in definitions.team_types.iter().enumerate() {
                    let key = id.to_ascii_lowercase();
                    by_name
                        .entry(key)
                        .or_insert(definitions.team_tags.get(index).copied().flatten());
                }
                by_name
            };
            triggers.indexes.team_type_tag_by_name = (team_types_len, built);
        }
        let name = interner.resolve(team_type);
        let key = name.to_ascii_lowercase();
        let resolved = triggers
            .indexes
            .team_type_tag_by_name
            .1
            .get(&key)
            .copied()
            .flatten();
        triggers
            .indexes
            .team_type_tag_cache
            .1
            .insert(team_type, resolved);
        resolved
    };
    let tag = type_index.map(|typ| construct_trigger_tag(session, rng, triggers, typ));
    triggers.replace_trigger_tag_attachment(TagAttachment::Team(team), tag);
}

impl Simulation {
    /// Destructor6E8E75..6E8EAB follows member removal. Only a zero-reference
    /// Tag is queued, then the direct Team pointer is cleared without a draw.
    pub fn clear_team_trigger_tag(
        substrate: &mut ObjectSubstrate,
        trigger_runtime: &mut TriggerRuntime,
        team: u64,
    ) {
        if let Some(tag) = trigger_runtime.team_tag(team)
            && trigger_runtime.tag(tag).is_some_and(|tag| tag.refs == 0)
        {
            Self::mark_live_tag_for_delete(substrate, trigger_runtime, tag);
        }
        trigger_runtime.replace_trigger_tag_attachment(TagAttachment::Team(team), None);
    }

    pub(super) fn mark_live_trigger_for_delete(
        substrate: &mut ObjectSubstrate,
        trigger_runtime: &mut TriggerRuntime,
        index: usize,
    ) {
        if let Some(trigger) = trigger_runtime
            .triggers
            .get_mut(index)
            .and_then(Option::as_mut)
        {
            trigger.pending = true;
            substrate.pending_delete.queue_trigger(index);
        }
    }
    pub(super) fn mark_live_tag_for_delete(
        substrate: &mut ObjectSubstrate,
        trigger_runtime: &mut TriggerRuntime,
        index: usize,
    ) {
        if let Some(tag) = trigger_runtime.tags.get_mut(index).and_then(Option::as_mut) {
            tag.pending = true;
            substrate.pending_delete.queue_tag(index);
        }
    }

    /// Tag destructor6E4F60 selected by the common725C70 owner. It can
    /// append Trigger tickets; the same global live scan consumes them later.
    pub(crate) fn delete_live_tag(
        &mut self,
        index: usize,
        rules: &crate::rules::ruleset::RuleSet,
        game_state: i32,
        started: bool,
    ) {
        delete_live_tag(
            &mut self.substrate.pending_delete,
            &self.interner,
            &mut self.houses,
            &mut self.trigger_runtime,
            self.session.binary_frame(),
            index,
            rules,
            game_state,
            started,
        )
    }
}

/// Tag destructor6E4F60 selected by the common725C70 owner. It can
/// append Trigger tickets; the same global live scan consumes them later.
pub(crate) fn delete_live_tag(
    pending_delete: &mut DeferredDeleteQueue,
    interner: &StringInterner,
    houses: &mut Houses,
    trigger_runtime: &mut crate::sim::trigger_runtime::TriggerRuntime,
    binary_frame: u32,
    index: usize,
    rules: &crate::rules::ruleset::RuleSet,
    game_state: i32,
    started: bool,
) {
    let Some(tag) = trigger_runtime.tags.get_mut(index).and_then(Option::as_mut) else {
        return;
    };
    let typ = tag.type_index;
    // The Tag is freed below; its chain moves out with nothing left to
    // read it, since detaching a Tag never reads its Triggers.
    let triggers = std::mem::take(&mut tag.triggers);
    trigger_runtime.detach_live_tag(index);
    // Active-start destructor6E4F60 searches AFTER detach:
    // Find=-1 therefore still decrements the signed cursor.
    let flags = trigger_runtime
        .tables()
        .classification(typ, rules.ares_form());
    trigger_runtime.adjust_tag_destructor_cursors(flags, game_state, started);
    if (game_state as u8) != 0 && started && trigger_runtime.tables().has_action(typ, 15) {
        // Destructor uses the live reversed-chain head's owner.
        let owner = triggers
            .first()
            .and_then(|&t| trigger_runtime.trigger(t))
            .and_then(|t| {
                trigger_runtime.tables().trigger_types[t.type_index]
                    .owner
                    .as_deref()
            });
        if let Some(house) = resolve_trigger_house(interner, &*houses, owner, rules)
            && let Some(house) = houses.get_mut(&house)
        {
            house.removed_allow_win_tag(binary_frame as i32);
        }
    }
    for trigger in triggers {
        if trigger_runtime.indexes.ready
            && let Some(slot) = trigger_runtime.indexes.trigger_parent_tag.get_mut(trigger)
        {
            *slot = None;
        }
        pending_delete.queue_trigger(trigger);
    }
    if let Ok(pos) = trigger_runtime.tag_order.binary_search(&index) {
        trigger_runtime.tag_order.remove(pos);
    } else {
        trigger_runtime.tag_order.retain(|&t| t != index);
    }
    trigger_runtime.tags[index] = None;
    #[cfg(any(test, feature = "test-support"))]
    trigger_runtime.freed_trace.push("tag");
}

#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    /// The live Tag of TagType `type_index` the world shares, constructed
    /// on first ask ([`shared_trigger_tag`]).
    pub fn shared_trigger_tag_for_test(&mut self, type_index: usize) -> usize {
        shared_trigger_tag(
            &self.session,
            &mut self.scenario_rng,
            &mut self.trigger_runtime,
            type_index,
        )
    }

    /// A new live Tag of TagType `type_index` ([`construct_trigger_tag`]).
    pub fn construct_trigger_tag_for_test(&mut self, type_index: usize) -> usize {
        construct_trigger_tag(
            &self.session,
            &mut self.scenario_rng,
            &mut self.trigger_runtime,
            type_index,
        )
    }
}
