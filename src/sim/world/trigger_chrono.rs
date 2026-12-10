//! House50D6D0, called by TAction128/6E1A40: all owned ground Foots to a
//! waypoint's placement sweep. Original Steam gamemd;
//! instruction bodies via tools.native_inspect. Existing cell/entry/sub-cell
//! and Chrono owners retain their arithmetic, RNG, occupancy and cleanup.

use super::{FrameEffects, Simulation};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
use crate::sim::rng::SimRng;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::object_entry::mover_can_enter;

impl Simulation {
    pub(crate) fn chronoshift_house_to(
        &mut self,
        house: InternedId,
        target: (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        if target == (0, 0) {
            return Ok(());
        }
        //50D719..50D9A1 visits the mutable Foot array backwards. One shared
        //cursor advances on blocked cells and successful warps, not refusals.
        //Native ends after offset350, inside the existing R11 table (including
        //its original duplicate). Do not rescan from the centre per member.
        let offsets = &crate::sim::combat::cell_spread::sweep(11)[..=350];
        let mut offset = 0;
        let mut index = self.substrate.entities.foot_registry_len();
        while index != 0 {
            index -= 1;
            let Some(id) = self.substrate.entities.foot_registry_at(index) else {
                continue;
            };
            let Some(actor) = self.substrate.entities.get(id) else {
                continue;
            };
            // 0x50D75D..0x50D78B and 0x50D871..0x50D89D: owner, class, then
            // a NULL Transporter (+0x11C). Garrison occupants and cargo that
            // CargoClass::AddPassenger loaded (a building's, a reinforcement's
            // or a paradrop plane's) are warped in Limbo unless an earlier
            // transport left it set: neither WarpTo body (0x4DF7F0, 0x522FE0)
            // tests InLimbo. A soldier an aircraft unloaded keeps it until
            // that aircraft dies (`PassengerRole::transporter`).
            if actor.owner() != house
                || !matches!(
                    actor.category(),
                    EntityCategory::Unit | EntityCategory::Infantry
                )
                || actor.passenger_role().transporter().is_some()
            {
                continue;
            }
            let infantry = actor.category() == EntityCategory::Infantry;
            let cell = loop {
                let Some(&(dx, dy)) = offsets.get(offset) else {
                    return Ok(());
                };
                let cell = (target.0.wrapping_add(dx), target.1.wrapping_add(dy));
                if mover_can_enter(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities, &self.substrate.slave_managers,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.fog,
                    &self.house_alliances,
                    &*self.team_script_vm,
                    &self.houses,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    id,
                    cell,
                    InfantryEntryArgs::REPAIR,
                    EntryQueryMode::CheckLocomotor,
                    rules,
                )? == 0
                {
                    break cell;
                }
                offset += 1;
            };
            let coord = chrono_warp_coord(
                &self.substrate,
                &self.interner,
                &mut self.scenario_rng,
                &self.map.resolved_terrain,
                cell,
                infantry,
                rules,
            )?;
            if self.foot_chrono_warp_to(id, coord, rules, registry, effects)? {
                offset += 1;
                if offset == offsets.len() {
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

/// The coordinate House50D6D0 hands WarpTo for `cell`; a Wasm module's
/// `Teleport` uses it too.
pub(crate) fn chrono_warp_coord(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    rng: &mut SimRng,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    cell: (i16, i16),
    infantry: bool,
    rules: &RuleSet,
) -> Result<DriveCoord, String> {
    let terrain = resolved_terrain
        .as_ref()
        .ok_or("Chronoshift needs map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let identity = cells.lookup(cell);
    //Cell vt48 returns its own centre at its ground elevation; the
    //class ChronoWarpTo adds the structural bridge height later.
    let [x, y] = crate::sim::cell_kernel::native_cell_own_xy(identity, &cells);
    let mut coord = DriveCoord { x, y, z: 0 };
    coord.z = crate::sim::movement::ground_pose::query_ground_height(&cells, coord)?;
    if infantry {
        //50D93B passes priority0/false/false to original481180.
        //Its existing owner pays any sub-cell RNG, even if WarpTo
        //subsequently refuses. A null result is the zero coordinate.
        coord = crate::sim::movement::bump_crush::place_infantry_spot_in_cell(
            interner,
            &mut *rng,
            substrate,
            resolved_terrain,
            rules,
            identity,
            coord,
        )?
        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
    }
    Ok(coord)
}

impl Simulation {
    /// A module `Teleport` of foot object `id` to `cell`: the coordinate
    /// House50D6D0 hands WarpTo (`chrono_warp_coord`), the warp
    /// (`Self::foot_chrono_warp_to`) and the call follow-ups it leaves; a
    /// module `Push` on the object ends with the warp. Whether it warped.
    pub fn chrono_warp_to_cell(
        &mut self,
        id: u64,
        cell: (i16, i16),
        infantry: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let coord = chrono_warp_coord(
            &self.substrate,
            &self.interner,
            &mut self.scenario_rng,
            &self.map.resolved_terrain,
            cell,
            infantry,
            rules,
        )?;
        let warped = self.foot_chrono_warp_to(id, coord, rules, registry, effects);
        self.apply_call_follow_ups(rules, effects);
        if matches!(warped, Ok(true)) {
            self.ext_modules.motions_mut().end_push(id);
        }
        warped
    }
}
