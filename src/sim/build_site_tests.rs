//! `sim::build_site` on the flat test arena. The rules text is this fixture's
//! own; the arms it exercises are the ones placement, Deploy and TryToDeploy
//! reach in a skirmish.

use super::*;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::overlay_grid::OverlayGrid;

const RULES: &str = "[InfantryTypes]\n0=E1\n\
     [VehicleTypes]\n0=MTNK\n\
     [AircraftTypes]\n\
     [BuildingTypes]\n0=GAPOWR\n1=GAGATE\n2=GAWALL\n3=GAFENCE\n4=NAYARD\n5=GAPAVE\n6=GAPLUG\n\
     7=NAGATE\n8=YAGATE\n9=FGATE\n10=XGATE\n\
     [OverlayTypes]\n0=GASAND\n1=CYCL\n2=GAWALL\n3=TIB01\n4=YAWALL\n5=FWALL\n6=XWALL\n\
     [General]\nGDIGateOne=GAGATE\nSideGateOne=,,YAGATE,FGATE\n\
     OverlayWalls=2,26,4,5\n\
     [E1]\nStrength=125\nSpeed=4\n\
     [MTNK]\nStrength=400\nSpeed=6\n\
     [GAPOWR]\nStrength=750\n\
     [GAGATE]\nStrength=1000\nGate=yes\n\
     [NAGATE]\nStrength=1000\nGate=yes\n\
     [YAGATE]\nStrength=1000\nGate=yes\n\
     [FGATE]\nStrength=1000\nGate=yes\n\
     [XGATE]\nStrength=1000\nGate=yes\n\
     [GAWALL]\nStrength=300\nWall=yes\n\
     [GAFENCE]\nStrength=300\nLaserFence=yes\n\
     [NAYARD]\nStrength=1500\nWaterBound=yes\nNaval=yes\n\
     [GAPAVE]\nStrength=100\nPlaceAnywhere=yes\n\
     [GAPLUG]\nStrength=100\n\
     [GASAND]\nWall=yes\n[CYCL]\n[GAWALL]\nWall=yes\n[TIB01]\nTiberium=yes\n\
     [YAWALL]\nWall=yes\n[FWALL]\nWall=yes\n[XWALL]\nWall=yes\n";

const ART: &str = "[GAPOWR]\nFoundation=2x2\n[GAGATE]\nFoundation=1x1\n\
    [GAWALL]\nFoundation=1x1\nToOverlay=GAWALL\n[GAFENCE]\nFoundation=1x1\n\
    [NAYARD]\nFoundation=2x2\n[GAPAVE]\nFoundation=1x1\n[GAPLUG]\nFoundation=1x1\n";

const CLEAR_BUILDABLE: &str = "[Clear]\nBuildable=yes\nFloat=0%\n";

struct Arena {
    sim: Simulation,
    rules: RuleSet,
    registry: OverlayTypeRegistry,
}

fn arena(land: &str) -> Arena {
    let ini = IniFile::from_str(&format!("{RULES}{land}"));
    let ini = if ini.section("Tiberiums").is_some() {
        crate::rules::tiberium_type::with_tiberium_image_slots(&ini)
    } else {
        ini
    };
    let art = IniFile::from_str(ART);
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("build-site rules");
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let registry = OverlayTypeRegistry::from_ini(&ini, None);
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    sim.map.overlay_grid = Some(OverlayGrid::new(32, 32));
    Arena {
        sim,
        rules,
        registry,
    }
}

impl Arena {
    fn ty(&self, name: &str) -> &ObjectType {
        self.rules.object(name).expect("fixture type")
    }

    fn house(&mut self, name: &str) -> InternedId {
        self.sim.interner.intern(name)
    }

    /// Register a House at a specific Side so the NPatch side-indexed wall
    /// arms can see which side owns the wall.
    fn house_on(&mut self, name: &str, side: i32) -> InternedId {
        let id = self.house(name);
        if self.sim.houses.get(&id).is_none() {
            self.sim
                .houses
                .register(HouseState::new(id, side, None, false, 0, 1));
        }
        id
    }

    fn cell_clear(&self, cell: (i16, i16), ty: &str, house: Option<InternedId>) -> bool {
        let terrain = self
            .sim
            .map
            .resolved_terrain
            .as_ref()
            .expect("arena terrain");
        let ty = self.ty(ty);
        is_clear_to_build(
            self.sim.playfield_bounds(),
            self.sim.object_placement_scope_depth(),
            &self.sim.substrate.occupancy,
            &self.sim.substrate.raw_cell_occupation,
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.session,
            &self.sim.debug_tools,
            &self.sim.houses,
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            &self.rules,
            Some(&self.registry),
            terrain.native_cell_identity(cell),
            building_speed_type(ty),
            Some(ty),
            house,
            None,
            None,
        )
    }

    fn can_place(&self, ty: &str, origin: (i16, i16), house: Option<InternedId>) -> bool {
        can_place_building_at(
            self.sim.playfield_bounds(),
            self.sim.object_placement_scope_depth(),
            &self.sim.substrate.occupancy,
            &self.sim.substrate.raw_cell_occupation,
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.session,
            &self.sim.debug_tools,
            &self.sim.houses,
            self.sim.map.resolved_terrain.as_ref(),
            self.sim.map.overlay_grid.as_ref(),
            &self.rules,
            Some(&self.registry),
            self.ty(ty),
            origin,
            house,
            None,
            None,
        )
    }

    fn spawn(&mut self, ty: &str, owner: &str, cell: (u16, u16)) {
        self.sim
            .spawn_object(ty, owner, cell.0, cell.1, 0, &self.rules)
            .expect("fixture object spawns");
    }

    fn overlay(&mut self, cell: (u16, u16), name: &str, data: u8, owner: Option<InternedId>) {
        let id = self.registry.id_for_name(name).expect("fixture overlay");
        let grid = self.sim.map.overlay_grid.as_mut().expect("overlay grid");
        grid.place_overlay(cell.0, cell.1, id, data);
        grid.cell_mut_for_test(cell.0, cell.1).wall_owner = owner;
    }
}

#[test]
fn ground_must_be_buildable_for_a_plain_building() {
    assert!(arena(CLEAR_BUILDABLE).can_place("GAPOWR", (10, 10), None));
    // A LandType section no rules layer defines leaves its row unset.
    assert!(!arena("").can_place("GAPOWR", (10, 10), None));
    assert!(!arena("[Clear]\nBuildable=no\n").can_place("GAPOWR", (10, 10), None));
}

#[test]
fn every_foundation_cell_must_be_clear() {
    let mut a = arena(CLEAR_BUILDABLE);
    a.spawn("MTNK", "Americans", (11, 11));
    assert!(a.cell_clear((10, 10), "GAPOWR", None));
    assert!(!a.cell_clear((11, 11), "GAPOWR", None));
    assert!(!a.can_place("GAPOWR", (10, 10), None));
    assert!(a.can_place("GAPOWR", (12, 12), None));
    // Infantry blocks through the list as well as its sub-cell bit.
    a.spawn("E1", "Americans", (14, 14));
    assert!(!a.can_place("GAPOWR", (13, 13), None));
}

#[test]
fn the_empty_cell_and_cells_outside_the_playfield_refuse_but_place_anywhere_does_not() {
    let mut a = arena(CLEAR_BUILDABLE);
    assert!(!a.can_place("GAPLUG", (0, 0), None));
    assert!(a.can_place("GAPAVE", (0, 0), None));
    // Narrow the playfield's right edge to `x - y < 2`.
    a.sim
        .set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
            off_104: 139,
            ..crate::sim::arena_fixture::OPEN_PLAYFIELD
        }));
    assert!(a.can_place("GAPLUG", (11, 10), None));
    assert!(!a.can_place("GAPLUG", (12, 10), None));
    assert!(a.can_place("GAPOWR", (10, 10), None));
    assert!(!a.can_place("GAPOWR", (11, 10), None));
    assert!(a.can_place("GAPAVE", (12, 10), None));
}

#[test]
fn a_water_bound_type_reads_its_float_speed_not_buildable() {
    let a = arena(CLEAR_BUILDABLE);
    assert_eq!(building_speed_type(a.ty("NAYARD")), Some(SpeedType::Float));
    assert_eq!(building_speed_type(a.ty("GAPOWR")), None);
    assert!(!a.can_place("NAYARD", (10, 10), None));
    let floats = arena("[Clear]\nBuildable=no\nFloat=100%\n");
    assert!(floats.can_place("NAYARD", (10, 10), None));
    assert!(!floats.can_place("GAPOWR", (10, 10), None));
}

#[test]
fn a_gate_stands_on_its_own_house_wall() {
    let mut a = arena(CLEAR_BUILDABLE);
    let americans = a.house("Americans");
    let soviets = a.house("Soviets");
    a.overlay((10, 10), "GAWALL", 0, Some(americans));
    assert!(a.cell_clear((10, 10), "GAGATE", Some(americans)));
    assert!(!a.cell_clear((10, 10), "GAGATE", Some(soviets)));
    assert!(!a.cell_clear((10, 10), "GAPLUG", Some(americans)));
    // Any other overlay refuses every type.
    a.overlay((11, 10), "CYCL", 0, Some(americans));
    assert!(!a.cell_clear((11, 10), "GAGATE", Some(americans)));
}

/// Ares 10015780 (hook 0x47C8AB): any `Gate=` type stands on its own
/// house's `Wall=yes` overlay; the stock arms admit only the `[General]`
/// gates (NAGATE is none of them).
#[test]
fn a_gate_outside_the_general_list_stands_on_a_wall_only_under_ares() {
    let mut a = arena(CLEAR_BUILDABLE);
    let americans = a.house("Americans");
    let soviets = a.house("Soviets");
    a.overlay((10, 10), "GASAND", 0, Some(americans));
    assert_eq!(
        a.cell_clear((10, 10), "NAGATE", Some(americans)),
        a.rules.ares_form()
    );
    assert!(!a.cell_clear((10, 10), "NAGATE", Some(soviets)));
    // CYCL is no wall.
    a.overlay((11, 10), "CYCL", 0, Some(americans));
    assert!(!a.cell_clear((11, 10), "NAGATE", Some(americans)));
}

#[test]
fn npatch_side_gate_stands_on_its_own_wall_without_ares() {
    let mut a = arena(CLEAR_BUILDABLE);
    a.rules.set_npatch_for_test(true);
    let americans = a.house_on("Americans", 0);
    let yuri = a.house_on("Yuri", 2);
    let fourth = a.house_on("Fourth", 3);
    assert!(!a.rules.ares_form());
    a.overlay((10, 10), "FWALL", 0, Some(fourth));
    a.overlay((11, 10), "YAWALL", 0, Some(yuri));
    assert!(a.cell_clear((10, 10), "FGATE", Some(fourth)));
    assert!(!a.cell_clear((10, 10), "YAGATE", Some(fourth)));
    assert!(!a.cell_clear((10, 10), "FGATE", Some(americans)));
    assert!(a.cell_clear((11, 10), "YAGATE", Some(yuri)));
    assert!(!a.cell_clear((11, 10), "FGATE", Some(yuri)));
}

#[test]
fn npatch_side_gate_reaches_a_fifth_side_wall() {
    let mut a = arena(CLEAR_BUILDABLE);
    a.rules.set_npatch_for_test(true);
    a.rules.general.building_types.overlay_walls = vec![2, 26, 4, 5, 6];
    a.rules.general.building_types.side_gate_one = vec![
        None,
        None,
        Some("YAGATE".to_owned()),
        Some("FGATE".to_owned()),
        Some("XGATE".to_owned()),
    ];
    let fifth = a.house_on("Fifth", 4);
    let americans = a.house_on("Americans", 0);
    a.overlay((12, 10), "XWALL", 0, Some(fifth));
    assert!(a.cell_clear((12, 10), "XGATE", Some(fifth)));
    assert!(!a.cell_clear((12, 10), "XGATE", Some(americans)));
    assert!(!a.cell_clear((12, 10), "FGATE", Some(fifth)));
}

#[test]
fn a_wall_rebuilds_only_over_its_own_damaged_wall() {
    let mut a = arena(CLEAR_BUILDABLE);
    let americans = a.house("Americans");
    a.overlay((10, 10), "GAWALL", 0x10, Some(americans));
    a.overlay((11, 10), "GAWALL", 0x0F, Some(americans));
    assert!(a.cell_clear((10, 10), "GAWALL", Some(americans)));
    assert!(!a.cell_clear((11, 10), "GAWALL", Some(americans)));
    assert!(!a.cell_clear((10, 10), "GAWALL", None));
}

#[test]
fn phobos_can_be_built_on_ignores_the_terrain_object_and_its_occupy_bits() {
    use crate::sim::terrain_object::{TerrainObjectState, mark_terrain_raw_occupation};

    let land = "[TerrainTypes]\n0=TREE01\n\
                [TREE01]\nStrength=100\nCanBeBuiltOn=yes\n[Clear]\nBuildable=yes\nFloat=0%\n";
    let mut a = arena(land);
    assert!(a.rules.phobos());
    let cell = (10i16, 10i16);
    let state_cell = (cell.0 as u16, cell.1 as u16);
    let type_ref = a.sim.interner.intern("TREE01");
    let ty = a
        .rules
        .terrain_object_type_case_insensitive("TREE01")
        .expect("fixture terrain type");
    let state = TerrainObjectState::new(900, type_ref, state_cell, ty, false, None);
    a.sim.terrain_objects.insert_constructed(state, false);
    a.sim.terrain_objects.add_to_cell(900, state_cell);
    mark_terrain_raw_occupation(&mut a.sim.substrate.raw_cell_occupation, state_cell, 7);
    let americans = a.house("Americans");
    assert!(a.cell_clear(cell, "GAPOWR", Some(americans)));

    // A passable buildable Terrain has no occupy bits left; `Some(0)` must
    // still admit it rather than looking like "no buildable Terrain".
    let passable_land = "[TerrainTypes]\n0=TREE01\n\
                         [TREE01]\nStrength=100\nIsPassable=yes\nCanBeBuiltOn=yes\n\
                         [Clear]\nBuildable=yes\nFloat=0%\n";
    let mut passable = arena(passable_land);
    let passable_type = passable
        .rules
        .terrain_object_type_case_insensitive("TREE01")
        .expect("passable fixture terrain type");
    let passable_ref = passable.sim.interner.intern("TREE01");
    let mut passable_state =
        TerrainObjectState::new(902, passable_ref, state_cell, passable_type, false, None);
    passable_state.set_passable();
    passable
        .sim
        .terrain_objects
        .insert_constructed(passable_state, false);
    passable.sim.terrain_objects.add_to_cell(902, state_cell);
    mark_terrain_raw_occupation(
        &mut passable.sim.substrate.raw_cell_occupation,
        state_cell,
        0,
    );
    let passable_house = passable.house("Americans");
    assert!(passable.cell_clear(cell, "GAPOWR", Some(passable_house)));

    // Same object and bits without `CanBeBuiltOn`: a stock Terrain still
    // blocks the foundation cell.
    let mut stock = arena(CLEAR_BUILDABLE);
    let type_ref = stock.sim.interner.intern("TREE01_STOCK");
    let stock_state = TerrainObjectState::for_test(901, type_ref, state_cell.0, state_cell.1);
    stock
        .sim
        .terrain_objects
        .insert_constructed(stock_state, false);
    stock.sim.terrain_objects.add_to_cell(901, state_cell);
    mark_terrain_raw_occupation(&mut stock.sim.substrate.raw_cell_occupation, state_cell, 7);
    let stock_house = stock.house("Americans");
    assert!(!stock.cell_clear(cell, "GAPOWR", Some(stock_house)));
}

#[test]
fn phobos_can_be_built_on_requires_every_terrain_in_the_cell() {
    use crate::sim::terrain_object::{TerrainObjectState, mark_terrain_raw_occupation};

    let land = "[TerrainTypes]\n0=TREE01\n1=ROCK01\n\
                [TREE01]\nStrength=100\nCanBeBuiltOn=yes\n\
                [ROCK01]\nStrength=100\n[Clear]\nBuildable=yes\nFloat=0%\n";
    let mut a = arena(land);
    let cell = (12i16, 12i16);
    let state_cell = (cell.0 as u16, cell.1 as u16);
    let tree_ref = a.sim.interner.intern("TREE01");
    let tree_type = a
        .rules
        .terrain_object_type_case_insensitive("TREE01")
        .expect("fixture buildable terrain type");
    let rock_ref = a.sim.interner.intern("ROCK01");
    let rock_type = a
        .rules
        .terrain_object_type_case_insensitive("ROCK01")
        .expect("fixture blocking terrain type");
    // CellAddContent prepends: add ROCK01 first so TREE01 becomes the head.
    let rock = TerrainObjectState::new(910, rock_ref, state_cell, rock_type, false, None);
    a.sim.terrain_objects.insert_constructed(rock, false);
    a.sim.terrain_objects.add_to_cell(910, state_cell);
    let tree = TerrainObjectState::new(911, tree_ref, state_cell, tree_type, false, None);
    a.sim.terrain_objects.insert_constructed(tree, false);
    a.sim.terrain_objects.add_to_cell(911, state_cell);
    mark_terrain_raw_occupation(&mut a.sim.substrate.raw_cell_occupation, state_cell, 7);

    let americans = a.house("Americans");
    assert!(
        !a.cell_clear(cell, "GAPOWR", Some(americans)),
        "a non-buildable Terrain anywhere in the cell must still refuse placement"
    );
}
