//! Team-script tests moved from `sim/snapshot/tests/references_tests.rs`.

use crate::sim::snapshot::GameSnapshot;
use crate::sim::snapshot::PlayerSaveCells;
use crate::sim::snapshot::SavedIdError;
use crate::sim::snapshot::SnapshotRestoreError;
use crate::sim::team_script_vm::passes::TeamRosterVm;
use crate::sim::world::Simulation;

/// The Team VM's saved ids (here a ScriptType's) are resolved by name when
/// Teams are made and traced, so one past the saved interner refuses the load.
/// No list names the field: the walk over the saved state finds it.
#[test]
fn script_type_id_past_the_saved_interner_refuses_the_load() {
    use crate::sim::team_script_vm::TeamScriptDefinition;

    let mut sim = Simulation::new();
    crate::sim::team_script_vm::attach(&mut sim);
    let unknown = crate::sim::intern::InternedId::from_index(9_999);
    sim.team_script_vm_mut()
        .vm_mut()
        .register_script(TeamScriptDefinition {
            id: unknown,
            actions: Vec::new(),
            source: crate::rules::team_ai_ini::TeamAiDefinitionSource::FixedAimd,
        });
    let bytes = GameSnapshot::save(&sim, 0, 0, "unknown-script", 0);
    let Err(error) = GameSnapshot::load(&bytes).unwrap().restore_player_world(
        crate::sim::world::SnapshotProcessState::Live(&Simulation::new()),
        crate::rules::ruleset::RuleSet::empty_for_test(),
        flat_terrain(8, 8),
        Default::default(),
        PlayerSaveCells::FixtureBaseline,
    ) else {
        panic!("a ScriptType id past the saved interner must refuse the load");
    };
    assert_eq!(
        error,
        SnapshotRestoreError::UnknownSavedId(SavedIdError::Unknown {
            owner: "TeamScriptVm",
            field: "scripts",
            id: unknown.index(),
        }),
    );
}

fn flat_terrain(width: u16, height: u16) -> crate::map::resolved_terrain::ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(
        width,
        height,
        crate::map::resolved_terrain::test_clear_cell,
    )
}
