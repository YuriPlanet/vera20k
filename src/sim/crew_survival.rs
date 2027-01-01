//! Crew survival and passenger escape when a building or vehicle dies or is sold.
//!
//! Owner of the three crew producers and the pieces they share:
//! - `BuildingClass::SpawnSurvivors @ 0x00442D90`, called by
//!   `BuildingClass::DestructionEffects` (`0x00441F1B`) while the building is
//!   still on the map: absorbed passengers leave first (Phase A), then each
//!   foundation cell gets one survivor roll followed by that cell's
//!   scorch/crater mark (Phase B). A building that outlives its killing blow
//!   at Health 0 (an `Explodes=` type, or one dying while Selling) takes a
//!   second round from its Update, after its Limbo (`0x004400D4`);
//! - `BuildingClass::Mission_Selling`'s stage 1 (`0x0044A2EE`, driven by
//!   `production::production_sell`): absorbed passengers, then the survivor
//!   count's crew, each on a random foundation cell;
//! - the crew block of `UnitClass::ReceiveDamage` (`0x007381BC..0x0073838A`);
//! - `BuildingClass::How_Many_Survivors @ 0x00451330`, the building crew pick
//!   `0x0044EB10` and `TechnoClass::GetCrew @ 0x00707D20`.
//!
//! Where a producer gives its infantry a human house's mission or the
//! computer's Hunt, a house whose `Forces` a Wasm module claims (RFC 0001
//! 6i) takes the human arm (VERA; `crew_takes_human_mission`).
//!
//! Infantry placement is `CellClass::PlaceInfantryInCell @ 0x00481180` on the
//! cell's ground with the live Gate (`Simulation::place_infantry_in_ground_cell`).
//! Crew and passengers then dispatch `Scatter(&EmptyCoord, 1, 0)` through the
//! shared class-aware owner. Every draw is on the Scenario stream. Aircraft never ask for
//! a crew: `Pilot=` has no gameplay reader and no aircraft caller reaches the
//! crew-type slot `vt+0x30C`.
//!
//! Evidence: `tools/spatial_oracle/building_sale.json` `crew` rows (Sell's
//! stage 1, each crewman's Scatter setter and first Walk Process run
//! natively; `Find_Path` answered with the one-step route), replayed by
//! `building_sale_oracle_tests`.
//!
//! Escapes retain one call-scoped DWORD A8E7AC owner through Unlimbo,
//! Scatter and synchronous Walk: fatal crew443141..443288, absorbed
//! passengers442EDE..442FFC, dying unit passengers738030..7381A8. Sale
//! crew instead lowers it44A74E before Scatter44A768 and raises it only
//! for QueueMove44A76E..44A794. First building placement has explicit
//! priority=false; Unlimbo reads the live counter for its second placement.
//! The shared entry owner preserves the independent raw-owner and earlier
//! Building/wall gates. Original comparisons are in
//! `tools/spatial_oracle/infantry_scatter_entry_priority.json` and the joined
//! fatal `building_death_anims_joined.json`; the latter includes original
//! CRT48E480 initialization of the five89E9F0 subcell offsets.
//!
//! RESIDUALS:
//! - Sale44A6ED's CellPlace481180 overwrites the literal request Z0 with
//!   ground height at the original within-cell(128,164), before44A72D
//!   Unlimbo. VERA's caller uses the coarse cell floor. Flat foundations,
//!   including raised ones, agree. On a sloped foundation where that request
//!   floor exceeds the selected subcell floor, native can retain the higher
//!   Z through the type clamp5247D0; VERA can drop it. No executed slope
//!   control establishes that wider path.
//! - A dying unit's passengers ([`Simulation::release_dying_unit_passengers`]):
//!   - A computer passenger of a unit in a Team joins it (`TeamClass::
//!     Add_Member @ 0x006EA500`) instead of Hunting, and KillPassengers
//!     takes each passenger out of its own Team (`0x006EA870`). VERA skips
//!     the Hunt but makes neither call. Production creates no teams, so
//!     both arms are dormant.
//!   - A reused vehicle's Unlimbo does not apply the exceptional CloakState=2
//!     write (`0x00737BD7..0x00737BEB`) when runtime Cloakable is set and
//!     freshly stored Techno `+0x3D5` playfield membership is clear. Escape
//!     retains the previous cloak state. Ordinary in-playfield MTNK
//!     passengers do not meet this gate; cloakable passengers at the map
//!     edge remain a separate placement limitation.
//!
//!   Each infantry escapee spends Scatter's RandomRanged(0,4). Unit null
//!   Scatter sets a destination without RNG or immediate movement. Its new
//!   NavCom can admit the next vehicle while both still occupy the source
//!   cell; `tools/spatial_oracle/vehicle_passenger_escape.json` executes the
//!   original placement, Scatter and following passenger admission.
//!   Infantry's immediate Walk can place a center request ordinarily; a
//!   raised A8E7AC suppresses that draw.
//!   Initialized48E480 offsets and explicit center/corner controls are
//!   retained in the crew-priority evidence; cold offsets are superseded.
//! - A crewman on a cell the path grid marks unwalkable loses its Scatter
//!   destination in the immediate Process (the movement owner refuses a
//!   blocked start cell); only seen with a building placed partly on such
//!   ground.
//! - Original whole GAPOWR fatal/517A50/51DFF0 controls establish fresh E1
//!   Doing=-1 and Scatter admission at51D1AA. Different preexisting passenger
//!   Doing states remain bounded by their own Scatter controls.
//! - A UnitAbsorb passenger (no stock building) leaves without its Scatter
//!   in Phase A and with it in a sale; VERA scatters neither.
//! - Nominal crew retain Infantry+6D9: death443127 sets it before Unlimbo
//!   when Building+6E9 is set; sale44A747 sets it after successful Unlimbo.
//!   Added_To_Game502C3C skips only the active infantry increment, while
//!   Removed_From_Game still decrements it. The two producer timings differ.
//!   The BuildupAssetCatalog supplies immutable fresh-match Building+6E9;
//!   live art rebinding/reinitialization of existing buildings is not modeled.
//! - The off-map cell a passenger past the occupy list places in keeps the
//!   coordinate its lookup stamps (`MapClass::operator[]`); VERA's absorbed
//!   exit reads the off-map cell's bytes without stamping it.
//! - A cursor past the end of the original's whole occupy table (from the
//!   `0x0` foundation's row), or past an Ares custom foundation's own list,
//!   stops in VERA ([`Foundation::occupy_table_entry`]).

mod ares_survivors;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::foundation::Foundation;
use crate::rules::object_type::FactoryType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::ext_modules::{ExtModules, ModuleEvent, module_claims};
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ScatterFlags;
use crate::sim::occupancy::RawCellKey;
use crate::sim::passenger::clear_all_in_open_transport;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;

use crate::sim::world::infantry_unlimbo_position;
use crate::sim::world::kill_passengers;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::owner_is_human;
use crate::sim::world::techno_select;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::{
    FrameEffects, PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation,
    UninitContext,
};
use crate::util::fixed_math::SimFixed;
use crate::util::native_random::unit_draw_threshold;
use crate::util::native_x87::NativeF64Bits;
pub(crate) use ares_survivors::ares_survivor_spot;

/// Phase B's in-cell request `(cell.x*256+0x80, cell.y*256+0xA4)`: 36 leptons
/// south of the centre, inside the 60-lepton centre radius, so
/// PlaceInfantryInCell takes its centre row draw.
const SURVIVOR_REQUEST_X: i32 = 0x80;
const SURVIVOR_REQUEST_Y: i32 = 0xA4;

/// The building's foundation cells in `vt+0x108(0)` list order (the order
/// Phase B walks), from its origin cell.
pub(crate) use crate::sim::sim_geo::foundation_cells;

/// The map cell of the pair a survivor cursor reads in the building's occupy
/// list (`0x00442E2F..0x00442E47`, `0x00443035..0x0044305D`; 16-bit adds),
/// `None` at a terminator.
fn survivor_cell(origin: (u16, u16), foundation: &Foundation, cursor: usize) -> Option<(u16, u16)> {
    let (dx, dy) = foundation.occupy_table_entry(cursor)?;
    Some((
        origin.0.wrapping_add_signed(dx),
        origin.1.wrapping_add_signed(dy),
    ))
}

/// The unit gate against `CrewEscape=` (`0x00738218..0x0073822D`: FILD,
/// FMUL `0x007E3570`, FCOMP `Rules+0x5C0`, `TEST AH,1`). For the stock 50% it
/// is `r < 0x40000000`.
fn crew_escapes(roll: u32, crew_escape: NativeF64Bits) -> bool {
    roll < unit_draw_threshold(f64::from_bits(crew_escape.bits()))
}

/// Where a crewman or an escaping passenger Unlimboes
/// (`InfantryClass::Unlimbo @ 0x0051DFF0`, `UnitClass::Unlimbo @ 0x00737BA0`).
#[derive(Clone, Copy)]
enum CrewUnlimbo {
    /// An infantryman on the floor: PlaceInfantryInCell on the ground plane at
    /// `request` inside `cell`, then the chosen spot on the cell floor `z`.
    /// A building caller places first with explicit priority=false. Unlimbo
    /// then places the returned coordinate using the live A8E7AC counter;
    /// that second priority placement spends no draw. Vehicle crew and
    /// passengers enter directly through Unlimbo instead.
    Place {
        cell: (u16, u16),
        z: u8,
        raw_z: Option<i32>,
        request: (SimFixed, SimFixed),
        caller_places_first: bool,
    },
    /// A coordinate above the floor (`0x0051E01B`), or any Unit's: no
    /// placement and no draw; the object keeps the exact coordinate and the
    /// given OnBridge.
    Exact {
        rx: u16,
        ry: u16,
        z: u8,
        raw_z: Option<i32>,
        sub_x: SimFixed,
        sub_y: SimFixed,
        on_bridge: bool,
    },
}

impl CrewUnlimbo {
    /// The cell and level the object is revealed at.
    fn cell_level(self) -> (u16, u16, u8) {
        match self {
            Self::Place { cell, z, .. } => (cell.0, cell.1, z),
            Self::Exact { rx, ry, z, .. } => (rx, ry, z),
        }
    }
}

/// What `UnitClass::ReceiveDamage` holds for a dying transport's passenger
/// block: the killing call's attacker (arg4, credited for each passenger that
/// dies) and IgnoreDefenses (arg5), and whether the unit was selected by the
/// human player on entry (`0x00737C98..0x00737CB6`: IsSelected `+0x83` and
/// `HouseClass::IsHumanPlayer @ 0x0050B6F0`), before the kill's Destroy
/// callback (`ObjectClass::Detach_All @ 0x005F5280`) deselected it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DyingTransport {
    pub(crate) attacker: Option<u64>,
    pub(crate) ignore_defenses: bool,
    pub(crate) selected_by_player: bool,
}

impl Simulation {
    /// Building vt+0x30C `0x0044EB10`: an uncaptured building always draws
    /// the Engineer roll, which only a `Factory=BuildingType` yard can win,
    /// then falls to GetCrew. A garrison's IsArmed arm (`0x00458DD0`) is
    /// false here: its occupants were ejected before the death effects.
    fn building_crew_type(
        interner: &StringInterner,
        session: &ScenarioSession,
        scenario_rng: &mut SimRng,
        substrate: &ObjectSubstrate,
        houses: &Houses,
        rules: &RuleSet,
        building_id: u64,
    ) -> Option<String> {
        let entity = substrate.entities.get(building_id)?;
        let object = interner.object_type(entity.type_ref(), rules)?;
        let ares = rules.ares_form();
        if !ares && !object.crewed {
            return None;
        }
        let captured = entity.building.has_been_captured.is_set();
        let yard = object.factory_type() == Some(FactoryType::BuildingType);
        let house = houses.get(&entity.owner())?;
        if ares {
            // Installed Building GetCrew1004C650 replaces44EB10. Its optional
            // Engineer chance is tested before Techno's Crewed gate; unlike
            // retail it draws only with a positive admitted chance.
            let chance = object
                .crew_rules()
                .engineer_chance()
                .unwrap_or(if yard { 25 } else { 0 });
            if !captured
                && chance > 0
                && scenario_rng.next_range_u32_inclusive(0, 99) < chance as u32
            {
                return rules
                    .side_engineer(crew_side(session, interner, rules, house))
                    .map(|value| value.map(str::to_owned))
                    .unwrap_or_else(|| rules.general.engineer_infantry.clone());
            }
            ares_techno_crew_type(
                scenario_rng,
                session,
                rules,
                entity,
                object,
                house,
                interner,
                &substrate.entities,
            )
        } else {
            let armed = crate::sim::combat::combat_weapon::is_armed(
                entity,
                object,
                &substrate.entities,
                rules,
                interner,
            );
            if !captured && scenario_rng.next_range_u32_inclusive(0, 99) < 25 && yard {
                return rules.general.engineer_infantry.clone();
            }
            techno_crew_type(
                scenario_rng,
                rules,
                crew_side(session, interner, rules, house),
                country_side(interner, rules, house),
                armed,
            )
        }
    }

    /// `BuildingClass::How_Many_Survivors @ 0x00451330`: zero when
    /// [`NoSurvivor`](vera20k_sim_world::sim::crew_survival_state::NoSurvivor) (`+0x6E0`), uncrewed or owned by a house outside the
    /// three sides; otherwise the refund over the side's divisor (doubled once
    /// captured), clamped to 1..5.
    pub fn building_survivor_count(&self, rules: &RuleSet, building_id: u64) -> i32 {
        building_survivor_count(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            rules,
            building_id,
        )
    }
}

/// `BuildingClass::How_Many_Survivors @ 0x00451330`: zero when
/// [`NoSurvivor`](vera20k_sim_world::sim::crew_survival_state::NoSurvivor) (`+0x6E0`), uncrewed or owned by a house outside the
/// three sides; otherwise the refund over the side's divisor (doubled once
/// captured), clamped to 1..5.
pub fn building_survivor_count(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    building_id: u64,
) -> i32 {
    let Some(entity) = entities.get(building_id) else {
        return 0;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    if entity.building.no_survivor.is_set() || !object.crewed {
        return 0;
    }
    let Some(house) = houses.get(&entity.owner()) else {
        return 0;
    };
    let side = crew_side(session, interner, rules, house);
    let side_divisor = rules.side_survivor_divisor(side);
    let divisor = match side_divisor {
        Some(divisor) => divisor,
        None => match side {
            0 => rules.general.allied_survivor_divisor,
            1 => rules.general.soviet_survivor_divisor,
            2 => rules.general.third_survivor_divisor,
            _ => return 0,
        },
    };
    // The Ares 3.0 building hook (`0x1004C6E0`) treats every non-positive
    // divisor as no survivors; the stock path keeps its zero-only gate.
    if divisor == 0 || (side_divisor.is_some() && divisor < 0) {
        return 0;
    }
    let divisor = if entity.building.has_been_captured.is_set() {
        divisor.wrapping_add(divisor)
    } else {
        divisor
    };
    let Some(factors) = houses
        .get(&entity.owner())
        .map(|house| house.cost_factors_for(object))
    else {
        return 0;
    };
    let refund = crate::sim::production::type_refund(
        rules,
        object,
        house,
        &factors,
        session.rule_policy(),
        false,
    );
    refund.checked_div(divisor).unwrap_or(0).clamp(1, 5)
}

impl Simulation {
    /// `BuildingClass::SpawnSurvivors @ 0x00442D90`: from DestructionEffects
    /// for a dying building still on the map, and again from Update after
    /// the Limbo of one that outlived its killing blow (`0x004400D4`). Its
    /// [`NoSurvivor`](vera20k_sim_world::sim::crew_survival_state::NoSurvivor) byte holds the killing call's IgnoreDefenses; a C4
    /// expiry passes it set (`0x00440345`). `commit_cell_smudge` places one
    /// foundation cell's scorch/crater mark through the smudge owner, after
    /// that cell's survivor roll.
    pub(crate) fn spawn_building_survivors(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        building_id: u64,
        mut commit_cell_smudge: impl FnMut(&mut Simulation, (u16, u16)),
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(building_id) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let owner = entity.owner();
        let origin = (entity.position.rx(), entity.position.ry());
        let captured = entity.building.has_been_captured.is_set();
        let foundation = &object.foundation;
        // C4AppliedBy (+0x540); the pointer-expiry broadcast clears it when
        // the planter leaves play.
        let c4_source = entity
            .building
            .pending_c4_detonation
            .pending()
            .and_then(|pending| pending.source_entity_id());
        let chance_max = if c4_source.is_some() { 1 } else { 2 } + if captured { 6 } else { 0 };
        let mut count = building_survivor_count(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            rules,
            building_id,
        );

        // Ares 3.0 10017350 (hook 0x442DF2), ahead of Phase A: the last
        // entrance of a tunnel kills its owner's network, credited to the C4
        // planter (`sim::ares_tunnel`).
        if rules.ares_form() {
            self.ares_kill_tunnel_feet_if_last(
                building_id,
                c4_source,
                crate::sim::world::UninitContext::new(rules).with_effects(effects),
            );
        }
        // Phase A (0x00442DF2..0x00443011): every absorbed passenger advances
        // the foundation cursor that Phase B then continues from.
        let mut cursor =
            self.eject_absorbed_passengers(rules, registry, building_id, c4_source, effects);

        // Phase B (0x00443017..0x004433F4): nothing at all, smudges
        // included, when no survivor is owed.
        if count == 0 {
            return;
        }
        // Only the pair under the cursor ends the walk (0x00443021..0x0044302F).
        // Phase A steps over the terminator when more passengers leave than
        // the foundation has cells (five from a 2x2 Bio Reactor), and the walk
        // then runs on through the table to the next row's terminator.
        while let Some(cell) = survivor_cell(origin, foundation, cursor) {
            cursor += 1;
            // Original443070..443080 re-reads owner+1F6 for each cell.
            // Pending House destruction skips crew RNG, but not its smudge.
            if !self
                .houses
                .get(&owner)
                .is_some_and(|house| house.is_to_die())
                && count > 0
                && self.scenario_rng.next_range_u32_inclusive(0, chance_max) == 1
                && let Some(crew) = Self::building_crew_type(
                    &self.interner,
                    &self.session,
                    &mut self.scenario_rng,
                    &self.substrate,
                    &self.houses,
                    rules,
                    building_id,
                )
                && self.spawn_building_survivor(
                    rules,
                    registry,
                    &crew,
                    building_id,
                    cell,
                    c4_source,
                    effects,
                )
            {
                count -= 1;
            }
            commit_cell_smudge(self, cell);
        }
    }

    /// One Phase B survivor: construct (the TechnoClass constructor's draw),
    /// place in the cell, Unlimbo, Health `RandomRanged(5, Strength)`,
    /// Scatter, then Attack an enemy C4 planter, else Move for a human owner
    /// or Hunt for the computer.
    fn spawn_building_survivor(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        crew: &str,
        building_id: u64,
        cell: (u16, u16),
        c4_source: Option<u64>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(building) = self.substrate.entities.get(building_id) else {
            return false;
        };
        let owner = building.owner();
        //443111..443127: the immutable fresh-match Buildup binding is the
        //existing owner of Building+6E9. This is not AI-sellable+6DC.
        let has_buildup = rules.has_buildup(self.interner.resolve(building.type_ref()));
        let unlimbo = survivor_unlimbo(self.map.resolved_terrain.as_ref(), cell);
        let (_, _, z) = unlimbo.cell_level();
        // `new InfantryClass(type, Owner)` (the TechnoClass constructor's Scenario
        // draw): the crewman waits in limbo at the cell until its Unlimbo.
        let Some(id) = self
            .construct_object_limbo_at_height(crew, owner, cell.0, cell.1, 0, z, rules, effects)
        else {
            return false;
        };
        if has_buildup && rules.object(crew).is_some_and(|object| object.nominal()) {
            self.substrate
                .entities
                .get_mut(id)
                .expect("constructed building crew")
                .mark_nominal_survivor();
        }
        //443141 raises A8E7AC after the constructor and before the caller's
        //ordinary481180. It remains raised through Scatter/Walk and the
        //mission queue, and is decremented at443288, including failed exits.
        let bracket = self.object_placement_scope.open();
        let placed = 'placement: {
            // Unlimbo (its test composite is `unlimbo_crew`).
            let revealed = unlimbo_crew_request(
                self.playfield_bounds(),
                &mut self.substrate,
                &self.interner,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &self.map,
                self.session.binary_frame(),
                rules,
                id,
                unlimbo,
                None,
            )
            .is_some_and(|(request, unlimbo_facing)| {
                matches!(
                    self.try_reveal_entity_with_context(
                        id,
                        request,
                        UninitContext::new(rules)
                            .with_effects(effects)
                            .with_unlimbo_facing(unlimbo_facing),
                    ),
                    RevealOutcome::Revealed { .. }
                )
            });
            if !revealed {
                self.discard_constructed_limbo(id, rules, effects);
                break 'placement false;
            }
            let strength = rules.object(crew).map_or(0, |object| object.strength);
            let health = self.scenario_rng.next_range_i32_inclusive(5, strength);
            self.substrate.set_crew_health(id, health);
            log_crew_scatter(
                id,
                self.scatter(id, None, CREW_SCATTER, rules, registry, effects),
            );

            // `HouseClass::IsAlliedWith(object) @ 0x004F9AF0` on the building owner.
            let enemy_planter = c4_source.filter(|&planter| {
                self.substrate.entities.get(planter).is_some_and(|planter| {
                    !self
                        .house_alliances
                        .is_allied(&self.interner, owner, planter.owner())
                })
            });
            let mission = if enemy_planter.is_some() {
                MissionType::Attack
            } else if crew_takes_human_mission(
                &self.session,
                &self.houses,
                &self.ext_modules,
                owner,
            ) {
                MissionType::Move
            } else {
                MissionType::Hunt
            };
            self.substrate.queue_crew_mission(id, mission);
            if let Some(planter) = enemy_planter {
                // Infantry vt+0x3C8 (`0x0051B1F0`) over TechnoClass::Assign_Target.
                let target = Some(crate::sim::combat::TargetKind::Entity(planter));
                let stored = crate::sim::mission::concrete_effects::assign_target_stored(
                    &self.substrate.entities,
                    self.terrain_objects.objects(),
                    id,
                    target,
                    Some((rules, &self.interner)),
                );
                let assigned = if let Some(survivor_mission) = self.substrate.entities.mission(id)
                    && let Some((survivor, attack_target, passive_scan)) = self
                        .substrate
                        .entities
                        .get_mut_with_target_and_passive_scan(id)
                {
                    crate::sim::mission::concrete_effects::represented_assign_target_admitted(
                        survivor,
                        survivor_mission,
                        attack_target,
                        passive_scan,
                        target,
                        stored,
                        rules.ares_form(),
                        rules.keeps_interrupted_burst(),
                    )
                } else {
                    false
                };
                if assigned {
                    crate::sim::combat::gattling::apply_rate_down_target_reset(
                        &mut self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.sound_events,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        &self.super_weapons,
                        &self.terrain_objects,
                        id,
                        rules,
                        effects,
                    );
                }
            }
            true
        };
        self.object_placement_scope.close(bracket);
        // Wasm module `Birth`, the building as `other`, once out of the
        // placement bracket.
        if placed {
            self.raise_module_event(rules, effects, ModuleEvent::birth(id, Some(building_id)));
        }
        placed
    }

    /// The absorbed passengers' exit, shared by SpawnSurvivors' Phase A
    /// (`0x00442DF2..0x00443011`) and Sell's stage 1
    /// (`0x0044A389..0x0044A59E`): an `InfantryAbsorb=`/`UnitAbsorb=`
    /// building's passengers leave in cargo order, each taking the next pair
    /// of its occupy list ([`survivor_cell`]). The cursor is unbounded: the
    /// passenger after the last cell reads the list's `0x7FFF` terminator,
    /// whose cell the Map lookup resolves to MapClass's off-map cell
    /// (`tools/spatial_oracle/building_sale.json` `c_absorbed_five`, a full
    /// Bio Reactor), and any later one the table behind it. Returns the
    /// cursor.
    ///
    /// `killer` is the RecordKill source of a passenger that cannot leave:
    /// SpawnSurvivors' argument, the building's C4AppliedBy (`+0x540`,
    /// pushed at `0x00441F12` and `0x004400CB`; kept only when it is a
    /// Techno, `0x00442FC5..0x00442FDE`), and none for a sale (`0x0044A56F`).
    pub(crate) fn eject_absorbed_passengers(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        building_id: u64,
        killer: Option<u64>,
        effects: &mut FrameEffects<'_>,
    ) -> usize {
        let Some(building) = self.substrate.entities.get(building_id) else {
            return 0;
        };
        // `0x00442F2A`, `0x0044A4CA`.
        let no_survivor = building.building.no_survivor.is_set();
        let origin = (building.position.rx(), building.position.ry());
        let mut cursor = 0;
        let Some(foundation) = self
            .object_type(building.type_ref(), rules)
            .filter(|object| object.absorbs_passengers())
            .map(|object| &object.foundation)
        else {
            return cursor;
        };
        while let Some((passenger, _)) = self
            .substrate
            .entities
            .get_mut(building_id)
            .and_then(|building| building.passenger_role_mut().cargo_mut())
            .and_then(|cargo| cargo.unload_first())
        {
            let cell = survivor_cell(origin, foundation, cursor);
            cursor += 1;
            self.eject_absorbed_passenger(
                rules,
                registry,
                building_id,
                passenger,
                cell,
                no_survivor,
                killer,
                effects,
            );
        }
        cursor
    }

    /// One absorbed passenger. An infantryman spends the PlaceInfantryInCell
    /// draw for its occupy-list cell (`None`: the terminator, the off-map
    /// cell; the result is overwritten), then every passenger Unlimboes at
    /// the building Location in priority mode (no second draw), Scatters, and
    /// Hunts for a computer building owner. NoSurvivor or a refused Unlimbo
    /// records its kill by `killer` (vt+0xE0) and removes it instead:
    /// SpawnSurvivors UnInits it (`0x00442FE5`, vt+0xF8), Mission_Selling
    /// deletes it (`0x0044A573`, vt+0x20, whose destructor also leaves its
    /// team), and VERA UnInits both.
    fn eject_absorbed_passenger(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        building_id: u64,
        passenger: u64,
        cell: Option<(u16, u16)>,
        no_survivor: bool,
        killer: Option<u64>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(infantry) = self
            .substrate
            .entities
            .get(passenger)
            .map(|entity| entity.category().is_infantry())
        else {
            return;
        };
        //SpawnSurvivors442EDE..442FFC/Selling44A47A..44A589: the bracket includes
        //the caller's placement, Unlimbo, Scatter/Walk and failed deletion.
        let bracket = self.object_placement_scope.open();
        let _ = 'placement: {
            if infantry {
                let cell = cell.map_or(RawCellKey::Dummy, |(x, y)| RawCellKey::Real(x, y));
                let _overwritten = Self::place_infantry_in_ground_key(
                    &self.interner,
                    &mut self.scenario_rng,
                    &self.substrate,
                    rules,
                    cell,
                    crate::sim::components::DriveCoord {
                        x: SURVIVOR_REQUEST_X,
                        y: SURVIVOR_REQUEST_Y,
                        z: 0,
                    },
                );
            }
            let Some((building, building_status)) =
                self.substrate.entities.get_with_status(building_id)
            else {
                break 'placement;
            };
            let owner = building.owner();
            let on_bridge = building_status.on_bridge();
            // `0x00442F3C..0x00442F63`: the building's `+0x388` Current() as a
            // rounded DirType is the Unlimbo direction.
            let frame = self.session.binary_frame();
            let Some(facing) = self.substrate.entities.body_facing_dir(building_id, frame) else {
                break 'placement;
            };
            let requested = building.position;
            let positioned = if infantry && !no_survivor {
                self.infantry_unlimbo_position(requested, rules)
            } else {
                Some(requested)
            };
            let spot_offset = infantry.then(|| {
                let position = positioned.unwrap_or(requested);
                (position.sub_x(), position.sub_y())
            });
            // The dying building's expiry broadcast already cleared the
            // passenger's carrier relation; the cargo list still held it.
            if let Some((entity, status)) = self.substrate.entities.get_mut_with_status(passenger) {
                entity.passenger_role_mut().clear_carrier_relation();
                status.on_bridge_mut().store(on_bridge);
                match spot_offset {
                    Some((sub_x, sub_y)) => entity.seldom.sub_cell.hold_offset(sub_x, sub_y),
                    None => entity.seldom.sub_cell.release(),
                }
            }
            let revealed = !no_survivor
                && positioned.is_some_and(|position| {
                    matches!(
                        self.try_reveal_entity_with_context(
                            passenger,
                            RevealRequest {
                                position,
                                placement: PlacementEvidence::MarkSucceeded,
                                logic_eligible: true,
                            },
                            UninitContext::new(rules)
                                .with_effects(effects)
                                .with_unlimbo_facing(Some(facing)),
                        ),
                        RevealOutcome::Revealed { .. }
                    )
                });
            if !revealed {
                self.record_kill_and_uninit(
                    passenger,
                    killer,
                    UninitContext::new(rules).with_effects(effects),
                );
                break 'placement;
            }
            // SpawnSurvivors `0x00442F6D..0x00442FA1` and Mission_Selling
            // `0x0044A510..0x0044A548` both restore the absorbed infantry's
            // House+0x2F4 contribution and clear +0x439 only after Unlimbo
            // succeeds. This is the same HouseTracking owner used by a normal
            // Bio Reactor unload; no Unload-only sound/latch/mission effects
            // belong to these ejection paths.
            Self::restore_absorbed_infantry_tracking(
                &mut self.substrate,
                &mut self.houses,
                passenger,
            );
            if infantry {
                log_crew_scatter(
                    passenger,
                    self.scatter(passenger, None, CREW_SCATTER, rules, registry, effects),
                );
            }
            if !crew_takes_human_mission(&self.session, &self.houses, &self.ext_modules, owner) {
                self.substrate
                    .queue_crew_mission(passenger, MissionType::Hunt);
            }
        };
        self.object_placement_scope.close(bracket);
    }

    /// The crew block of `UnitClass::ReceiveDamage` (`0x007381BC..0x0073838A`),
    /// after the dying unit's Mark(UP). `prevent_escape` is ReceiveDamage's
    /// arg6. A retained captor type (+338 != -1) bypasses arg6, Crewed,
    /// Passengers and CrewEscape (7381BC..738267), and exits as that infantry
    /// type. Other crewed vehicles with no passenger capacity roll CrewEscape; an
    /// escaped crewman leaves from the vehicle's own coordinate with Health
    /// `RandomRanged(5, Strength/2)`, Guards for a human owner or Hunts for
    /// the computer, and is selected if the vehicle was
    /// ([`DyingTransport::selected_by_player`], `0x00738352..0x0073835E`).
    pub(crate) fn spawn_vehicle_crew(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        unit_id: u64,
        prevent_escape: bool,
        selected_by_player: bool,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some((entity, entity_status)) = self.substrate.entities.get_with_status(unit_id) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let captor_type = entity.seldom.capture_infantry_type_index.get();
        if captor_type == -1 && (prevent_escape || !object.crewed || object.passengers != 0) {
            return;
        }
        let owner = entity.owner();
        let armed = crate::sim::combat::combat_weapon::is_armed(
            entity,
            object,
            &self.substrate.entities,
            rules,
            &self.interner,
        );
        let on_bridge = entity_status.on_bridge();
        let position = entity.position;
        let Some((side, country_side)) = self.houses.get(&owner).map(|house| {
            (
                crew_side(&self.session, &self.interner, rules, house),
                country_side(&self.interner, rules, house),
            )
        }) else {
            return;
        };
        // `InfantryClass::Unlimbo @ 0x0051DFF0` places through
        // PlaceInfantryInCell (ground plane, `0x0051E07F`) only when the
        // coordinate's Z is the floor at its XY (`0x0051E01B`): a vehicle on a
        // bridge deck, or lifted off the ground, leaves its crewman at its own
        // coordinate with no placement draw.
        let world_xy = crate::sim::movement::ground_pose::position_world_xy(&position);
        let floor = crate::sim::movement::ground_pose::ground_surface_z_at(
            world_xy,
            false,
            self.map.resolved_terrain.as_ref(),
            self.path_grid(),
        );
        let off_floor = on_bridge
            || position
                .exact_z_leptons()
                .zip(floor)
                .is_some_and(|(z, floor)| z != floor);
        let unlimbo = if off_floor {
            CrewUnlimbo::Exact {
                rx: position.rx(),
                ry: position.ry(),
                z: position.z(),
                raw_z: position.exact_z_leptons(),
                sub_x: position.sub_x(),
                sub_y: position.sub_y(),
                on_bridge,
            }
        } else {
            CrewUnlimbo::Place {
                cell: (position.rx(), position.ry()),
                z: position.z(),
                raw_z: position.exact_z_leptons(),
                request: (position.sub_x(), position.sub_y()),
                caller_places_first: false,
            }
        };

        // UnitClass::ReceiveDamage7381BC..73829C (retail gamemd.exe):
        // the captor arm constructs its retained InfantryType directly,
        // without either CrewEscape's draw or the GetCrew selection draw.
        let crew = if captor_type != -1 {
            rules
                .type_array_at(
                    crate::rules::object_type::ObjectCategory::Infantry,
                    captor_type,
                )
                .map(|object| object.id.clone())
        } else {
            let roll = self.scenario_rng.next_range_u32_inclusive(0, 0x7FFF_FFFE);
            if !crew_escapes(roll, rules.general.crew_escape) {
                return;
            }
            techno_crew_type(&mut self.scenario_rng, rules, side, country_side, armed)
        };
        let Some(crew) = crew else {
            return;
        };
        let Some(id) = self.construct_crew(rules, &crew, owner, unlimbo, effects) else {
            return;
        };
        // Signed Strength/2 (CDQ; SUB; SAR).
        let strength = rules.object(&crew).map_or(0, |object| object.strength);
        let health = self.scenario_rng.next_range_i32_inclusive(5, strength / 2);
        self.substrate.set_crew_health(id, health);
        log_crew_scatter(
            id,
            self.scatter(id, None, CREW_SCATTER, rules, registry, effects),
        );
        let mission =
            if crew_takes_human_mission(&self.session, &self.houses, &self.ext_modules, owner) {
                MissionType::Guard
            } else {
                MissionType::Hunt
            };
        self.substrate.queue_crew_mission(id, mission);
        if selected_by_player {
            // `0x0073835E`: Select (vt+0x14C) inherits the current voice latch.
            techno_select(
                &mut self.substrate.entities,
                &self.substrate.spawn_managers,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_outputs,
                &self.houses,
                id,
                UninitContext::new(rules).with_effects(effects),
            );
            self.apply_call_follow_ups(rules, effects);
        }
        //738364..73837A, after Unlimbo, health, Scatter, mission and Select.
        self.trigger_runtime.transfer_object_tag(unit_id, id);
        // Wasm module `Birth`, the vehicle as `other`, after the Tag moved.
        self.raise_module_event(rules, effects, ModuleEvent::birth(id, Some(unit_id)));
    }

    /// The dying unit's passengers released, `attacker` its killer, the
    /// kill `ignore_defenses`, the unit `selected_by_player` on entry.
    #[cfg(any(test, feature = "test-support"))]
    pub fn release_dying_unit_passengers_for_test(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        unit_id: u64,
        attacker: Option<u64>,
        ignore_defenses: bool,
        selected_by_player: bool,
        effects: &mut FrameEffects<'_>,
    ) {
        let dying = DyingTransport {
            attacker,
            ignore_defenses,
            selected_by_player,
        };
        self.release_dying_unit_passengers(rules, registry, unit_id, dying, effects)
    }

    /// The passenger block of `UnitClass::ReceiveDamage`
    /// (`0x00737F80..0x007381B6`), after the dying unit's Mark(UP) and
    /// before its crew roll. Above 0xD0 leptons (`0x00737F97..0x00737FAB`)
    /// KillPassengers kills them all, crediting the attacker; gamemd stops
    /// every `Crashable=` type (`+0xD95`) there (`0x00737FB0`); NPatch's
    /// fixes and Fix Original Gameplay Bugs only an airborne one, whose Crash
    /// then kills them uncredited (#2958, below).
    /// Every other passenger, in cargo order, steps out onto the unit's cell
    /// or dies, the attacker taking the kill. An `OpenTopped=` unit
    /// first clears each passenger's InOpenTransport (`0x007104C0`, `+0x82`)
    /// before either the height test or the Crashable early exit.
    pub(crate) fn release_dying_unit_passengers(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        unit_id: u64,
        dying: DyingTransport,
        effects: &mut FrameEffects<'_>,
    ) {
        // Phobos `UnitClass_ReceiveDamage_Cargo_SyncOwner` (`0x737F80`,
        // `Ext/Techno/Hooks.Transport.cpp:125-145`) runs before the
        // open-topped clear and the survivor/kill loop below.
        self.revert_sync_owner_passengers(unit_id, rules, registry, effects);
        let Some((unit, unit_status)) = self.substrate.entities.get_with_status(unit_id) else {
            return;
        };
        let (crashable, open_topped) = self
            .object_type(unit.type_ref(), rules)
            .map_or((false, false), |object| {
                (object.crashable, object.open_topped)
            });
        let height = crate::sim::movement::air_movement::current_fly_height(
            unit,
            unit_status.on_bridge(),
            self.map.resolved_terrain.as_ref(),
        );
        // UnitClass::ReceiveDamage737F80..737F92 runs this before any
        // passenger kill/escape callback, even when Crashable exits below.
        if open_topped {
            clear_all_in_open_transport(&mut self.substrate.entities, unit_id);
        }
        if height > 0xD0 {
            kill_passengers(
                &mut self.substrate.call_follow_ups,
                unit_id,
                dying.attacker,
                UninitContext::new(rules).with_effects(effects),
            );
            self.apply_call_follow_ups(rules, effects);
        }
        // NPExt's changelog item 29 (#2958), under NPatch's fixes or Fix
        // Original Gameplay Bugs: gamemd exits here for every `Crashable=` type
        // (`0x00737FB0`) and leaves the passengers to its Crash, but Crash
        // refuses a unit on the ground (`0x004DEBB6`), so ReceiveDamage
        // UnInits it (`0x0073847F`) and UnInit kills the cargo with no kill
        // credit (`KillPassengers(NULL)`, `0x005F660D`): a Night Hawk shot
        // after landing killed everyone aboard. A grounded one here lets them
        // out like any other transport; an airborne one still crashes with
        // them.
        if crashable && (height > 0 || !rules.releases_grounded_crashable_passengers()) {
            return;
        }
        // `FootClass::RemoveFirstPassenger @ 0x004DE710` (`0x00737FD4`) until
        // the cargo is empty.
        while crate::sim::passenger::depart_cargo_head(
            self,
            rules,
            unit_id,
            crate::sim::passenger::DepartureRoute::DeathEscape,
            |sim, passenger, effects| {
                sim.escape_dying_unit(rules, registry, unit_id, passenger, dying, effects);
                Ok(())
            },
            effects,
        )
        .is_ok()
        {}
    }

    /// One passenger of the loop (`0x00737FE3..0x007381A1`), already popped.
    /// It must be able to enter the unit's cell (`Can_Enter_Cell` 0 or 2), and
    /// IgnoreDefenses must be clear; otherwise, or if its Unlimbo fails, it
    /// records its kill and is UnInit. It Unlimboes on the cell's floor at the
    /// unit's XY (on a bridge, at the unit's own coordinate) facing the unit's
    /// body facing, inside the `[0x00A8E7AC]` bracket (`0x00738030`,
    /// `0x007381A1`) that makes an infantryman's placement the priority arm.
    /// It then drops a target an `OpenTopped=` unit of another house gave it,
    /// Scatters, Hunts for a computer house, and is selected if the unit was.
    fn escape_dying_unit(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        unit_id: u64,
        passenger: u64,
        dying: DyingTransport,
        effects: &mut FrameEffects<'_>,
    ) {
        use crate::sim::movement::ground_pose::{ground_surface_z_at, position_world_coord};
        // VERA's carrier relation keeps the passenger off its cell's
        // occupancy, so it goes before the Unlimbo; Transporter (`+0x11C`)
        // is cleared after a successful one (`0x007380FA`).
        let Some(entity) = self.substrate.entities.get_mut(passenger) else {
            return;
        };
        if entity.passenger_role().inside_transport_id() == Some(unit_id) {
            entity.passenger_role_mut().clear_carrier_relation();
        }
        let infantry = entity.category().is_infantry();
        let passenger_owner = entity.owner();
        let Some((unit, unit_status)) = self.substrate.entities.get_with_status(unit_id) else {
            return;
        };
        let frame = self.session.binary_frame();
        let unit_owner = unit.owner();
        let on_bridge = unit_status.on_bridge();
        let dropped_as_bomb = unit.was_dropped_as_bomb();
        let (rx, ry, unit_z) = (unit.position.rx(), unit.position.ry(), unit.position.z());
        let (sub_x, sub_y) = (unit.position.sub_x(), unit.position.sub_y());
        let location = position_world_coord(&unit.position);
        // `0x007380C5..0x007380E6`: FacingClass::Current (`0x004C93D0`) as a
        // rounded DirType.
        let Some(facing) = self.substrate.entities.body_facing_dir(unit_id, frame) else {
            return;
        };
        let open_topped = self
            .object_type(unit.type_ref(), rules)
            .is_some_and(|object| object.open_topped);

        // `0x00737FE3..0x0073802E`: the passenger's Can_Enter_Cell (vtable
        // `+0x1AC`) for the cell under the unit's Location, direction and
        // level -1, no previous cell.
        let code = match self.map.resolved_terrain.as_ref() {
            Some(terrain) => {
                let cell = terrain.native_cell_identity((rx as i16, ry as i16));
                self.entry_reads(rules).foot_can_enter(
                    passenger,
                    cell,
                    crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
                )
            }
            None => Err("no map cells".into()),
        };
        let admitted = match code {
            Ok(code) => matches!(code, 0 | 2),
            Err(cause) => {
                log::debug!("passenger {passenger} of dying unit {unit_id} cannot enter: {cause}");
                false
            }
        };
        // `0x0073803B`: the unit's OnBridge.
        if let Some(status) = self.substrate.entities.status_mut(passenger) {
            status.on_bridge_mut().store(on_bridge);
        }
        // `0x007380A3..0x007380BF`: bomb passengers never escape, even
        // when another hit kills the falling transport without IgnoreDefenses.
        if dying.ignore_defenses || dropped_as_bomb || !admitted {
            self.record_kill_and_uninit(
                passenger,
                dying.attacker,
                UninitContext::new(rules).with_effects(effects),
            );
            return;
        }

        //738030..7381A8: preserve the counter through every successful or
        //failed Unlimbo exit, including Scatter's immediate Walk Process.
        let bracket = self.object_placement_scope.open();
        let _ = 'placement: {
            // `0x00738047..0x0073809F`: the unit's XY at the Z of its cell's
            // CellClass::GetCoords (`0x00486840`, the floor at the cell centre),
            // or on a bridge the unit's own coordinate.
            let terrain = self.map.resolved_terrain.as_ref();
            let path_grid = self.path_grid();
            let level = terrain
                .and_then(|terrain| terrain.cell(rx, ry))
                .map_or(0, |cell| cell.level);
            let coord_z = if on_bridge {
                location.z
            } else {
                let centre = [i32::from(rx) * 256 + 128, i32::from(ry) * 256 + 128];
                ground_surface_z_at(centre, false, terrain, path_grid).unwrap_or(location.z)
            };
            let floor = ground_surface_z_at([location.x, location.y], false, terrain, path_grid);
            let unlimbo = if infantry && floor == Some(coord_z) {
                CrewUnlimbo::Place {
                    cell: (rx, ry),
                    z: level,
                    raw_z: Some(coord_z),
                    request: (sub_x, sub_y),
                    caller_places_first: false,
                }
            } else {
                CrewUnlimbo::Exact {
                    rx,
                    ry,
                    z: if on_bridge { unit_z } else { level },
                    raw_z: Some(coord_z),
                    sub_x,
                    sub_y,
                    on_bridge,
                }
            };
            if let Some(locomotor) = self
                .substrate
                .entities
                .get_mut(passenger)
                .and_then(|entity| entity.locomotor.as_mut())
            {
                locomotor.store_ground_layer(false);
            }
            // Unlimbo (its test composite is `unlimbo_crew`).
            let revealed = unlimbo_crew_request(
                self.playfield_bounds(),
                &mut self.substrate,
                &self.interner,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &self.map,
                self.session.binary_frame(),
                rules,
                passenger,
                unlimbo,
                Some(facing),
            )
            .is_some_and(|(request, unlimbo_facing)| {
                matches!(
                    self.try_reveal_entity_with_context(
                        passenger,
                        request,
                        UninitContext::new(rules)
                            .with_effects(effects)
                            .with_unlimbo_facing(unlimbo_facing),
                    ),
                    RevealOutcome::Revealed { .. }
                )
            });
            // `0x007380EC..0x007380F4`: a refused Unlimbo kills.
            if !revealed {
                self.record_kill_and_uninit(
                    passenger,
                    dying.attacker,
                    UninitContext::new(rules).with_effects(effects),
                );
                break 'placement;
            }
            // `0x007380FA`: Transporter (`+0x11C`) = NULL.
            if let Some(entity) = self.substrate.entities.get_mut(passenger) {
                entity.passenger_role_mut().clear_transporter();
            }

            // `0x00738104..0x0073812A`: Assign_Target(NULL). On a changed
            // target, the Infantry setter head (`0x0051B203..0x0051B24F`)
            // clears the fire latch `+0x68D` and requests the Doing-derived
            // idle pose before the Techno target write.
            if open_topped && passenger_owner != unit_owner {
                let _ = self.assign_target_represented(passenger, None, rules, effects);
            }
            // `0x00738130..0x0073813D`: Scatter(&EmptyCoord, 1, 0).
            // The virtual receiver includes Unit passengers. Its destination
            // can let the following vehicle enter this still-occupied cell.
            log_crew_scatter(
                passenger,
                self.scatter(passenger, None, CREW_SCATTER, rules, registry, effects),
            );
            // `0x00738143..0x0073816E`: a computer passenger joins the unit's Team
            // (`TeamClass::Add_Member @ 0x006EA500`), or Hunts without one.
            if !crew_takes_human_mission(
                &self.session,
                &self.houses,
                &self.ext_modules,
                passenger_owner,
            ) {
                match self.team_script_vm.team_of(unit_id) {
                    Some(team_id) => {
                        let playfield_bounds = self.playfield_bounds();
                        self.team_script_vm.team_add_member(
                            playfield_bounds,
                            &self.substrate.occupancy,
                            &self.substrate.raw_cell_occupation,
                            &mut self.substrate.entities,
                            &mut self.substrate.slave_managers,
                            &mut self.substrate.call_follow_ups,
                            &self.substrate.voxel_anims,
                            &self.interner,
                            &self.type_tech_levels,
                            &self.terrain_objects,
                            &self.session,
                            &self.debug_tools,
                            &self.object_placement_scope,
                            &self.fog,
                            &self.house_alliances,
                            &self.houses,
                            &self.map,
                            &self.ares_firestorm,
                            &mut self.trigger_runtime,
                            team_id,
                            passenger,
                            false,
                            rules,
                        );
                        self.apply_call_follow_ups(rules, effects);
                    }
                    None => self
                        .substrate
                        .queue_crew_mission(passenger, MissionType::Hunt),
                }
            }
            // `0x00738174..0x00738180`: Select (vtable `+0x14C`) inherits the voice latch.
            if dying.selected_by_player {
                techno_select(
                    &mut self.substrate.entities,
                    &self.substrate.spawn_managers,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.session,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &self.houses,
                    passenger,
                    UninitContext::new(rules).with_effects(effects),
                );
                self.apply_call_follow_ups(rules, effects);
            }
        };
        self.object_placement_scope.close(bracket);
    }

    /// `new InfantryClass(type, Owner)` (the TechnoClass constructor's
    /// Scenario draw), then Unlimbo as `unlimbo` says. A refused spot, cell or
    /// Unlimbo deletes the new object (`0x00738381`), with no kill recorded;
    /// its constructor draw stays spent.
    fn construct_crew(
        &mut self,
        rules: &RuleSet,
        crew: &str,
        owner: InternedId,
        unlimbo: CrewUnlimbo,
        effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let (rx, ry, z) = unlimbo.cell_level();
        let id =
            self.construct_object_limbo_at_height(crew, owner, rx, ry, 0, z, rules, effects)?;
        // Unlimbo (its test composite is `unlimbo_crew`).
        let request = unlimbo_crew_request(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.map,
            self.session.binary_frame(),
            rules,
            id,
            unlimbo,
            None,
        )
        // Off the floor, InfantryClass::Unlimbo skips only the spot
        // (`0x0051E021`); every crewman still reaches ObjectClass::Unlimbo,
        // which refuses any nonzero Can_Enter_Cell (vtable `+0x1AC`,
        // direction and level -1) unless `[0x00A8E7AC]` is raised
        // (`0x005F4F1B..0x005F4F44`).
        .filter(|(request, _)| {
            let Some(terrain) = self.map.resolved_terrain.as_ref() else {
                return true;
            };
            if self.object_placement_scope.active() {
                return true;
            }
            let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&request.position);
            let cell = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
                .lookup_world(x, y);
            let code = self.entry_reads(rules).foot_can_enter(
                id,
                cell,
                crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
            );
            if let Err(cause) = &code {
                log::debug!("vehicle crewman {id} cannot enter: {cause}");
            }
            code == Ok(0)
        });
        let revealed = request.is_some_and(|(request, unlimbo_facing)| {
            matches!(
                self.try_reveal_entity_with_context(
                    id,
                    request,
                    UninitContext::new(rules)
                        .with_effects(effects)
                        .with_unlimbo_facing(unlimbo_facing),
                ),
                RevealOutcome::Revealed { .. }
            )
        });
        if !revealed {
            self.discard_constructed_limbo(id, rules, effects);
            return None;
        }
        Some(id)
    }
}

/// Unlimbo a Foot in limbo as `unlimbo` says, up to its Reveal; an
/// infantryman takes the spot it lands on. `facing` is Unlimbo's
/// direction; a new crewman (`None`) keeps its constructed facing.
/// Answers the Reveal request and that direction, or `None`, leaving the
/// object in limbo, when the ordinary PlaceInfantryInCell arm found no
/// spot. The world caller then makes the Reveal
/// (`try_reveal_entity_with_context`) with the direction, which
/// `TechnoClass::Unlimbo` commits to the body facing (`0x006F6DAA`); a
/// refused Reveal leaves the object in limbo too.
#[must_use = "try_reveal_entity_with_context the object with it, facing that direction"]
fn unlimbo_crew_request(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    map: &WorldMap,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
    unlimbo: CrewUnlimbo,
    facing: Option<u8>,
) -> Option<(RevealRequest, Option<u8>)> {
    let infantry = substrate
        .entities
        .get(id)
        .is_some_and(|entity| entity.category().is_infantry());
    let (rx, ry, z) = unlimbo.cell_level();
    let requested_z = match unlimbo {
        CrewUnlimbo::Place { raw_z, .. } | CrewUnlimbo::Exact { raw_z, .. } => raw_z,
    };
    let (holds_spot, sub_x, sub_y, on_bridge) = match unlimbo {
        CrewUnlimbo::Place {
            cell,
            mut request,
            caller_places_first,
            ..
        } => {
            debug_assert!(infantry, "only an infantryman places in a cell");
            if caller_places_first {
                // SpawnSurvivors (`0x00443182`) and Mission_Selling
                // (`0x0044A6ED`): GetCellAt, then PlaceInfantryInCell
                // (0, 0, 0) on that cell's ground.
                let spot = Simulation::place_infantry_in_ground_cell(
                    interner,
                    rng,
                    substrate,
                    &map.resolved_terrain,
                    rules,
                    crate::sim::components::DriveCoord {
                        x: (i32::from(cell.0) << 8).wrapping_add(request.0.to_num::<i32>()),
                        y: (i32::from(cell.1) << 8).wrapping_add(request.1.to_num::<i32>()),
                        z: 0,
                    },
                )?;
                request = crate::util::lepton::subcell_lepton_offset(Some(spot));
            }
            // The distinct caller placement above remains here; the
            // class51DFF0 floor/priority/placement owner is shared with
            // ordinary constructors, factory output and slaves.
            let position = infantry_unlimbo_position(
                playfield_bounds,
                &substrate.occupancy,
                &substrate.raw_cell_occupation,
                &substrate.entities,
                interner,
                object_placement_scope.depth(),
                rng,
                map.path_grid.as_deref(),
                map.resolved_terrain.as_ref(),
                RevealPosition::new(cell.0, cell.1, z, requested_z, request.0, request.1),
                rules,
            )?;
            (true, position.sub_x(), position.sub_y(), false)
        }
        CrewUnlimbo::Exact {
            sub_x,
            sub_y,
            on_bridge,
            ..
        } => (infantry, sub_x, sub_y, on_bridge),
    };
    if let Some((entity, status)) = substrate.entities.get_mut_with_status(id) {
        if holds_spot {
            entity.seldom.sub_cell.hold_offset(sub_x, sub_y);
        } else {
            entity.seldom.sub_cell.release();
        }
        // The OnBridge the native caller copies from the object being left
        // before this Unlimbo: `BuildingClass::SpawnSurvivors`
        // (`0x00442EF7`), `Mission_Selling` (`0x0044A493`) and
        // `UnitClass::ReceiveDamage` (passenger `0x00738041`, crew
        // `0x007382B7`). A floor placement comes only from an object off
        // any deck.
        status.on_bridge_mut().store(on_bridge);
    }
    let facing = facing.or_else(|| substrate.entities.body_facing_dir(id, binary_frame));
    Some((
        RevealRequest {
            position: RevealPosition::new(rx, ry, z, requested_z, sub_x, sub_y),
            placement: PlacementEvidence::MarkSucceeded,
            logic_eligible: true,
        },
        facing,
    ))
}

impl Simulation {
    /// The crew Unlimbo whole, for the tests: [`unlimbo_crew_request`],
    /// then the Reveal, as each production world caller runs them
    /// (`spawn_building_survivor`, `escape_dying_unit`, `construct_crew`,
    /// `spawn_sale_crew` and `ares_survivor_unlimbo`). False leaves the
    /// object in limbo.
    #[cfg(test)]
    fn unlimbo_crew(
        &mut self,
        rules: &RuleSet,
        id: u64,
        unlimbo: CrewUnlimbo,
        facing: Option<u8>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        unlimbo_crew_request(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.map,
            self.session.binary_frame(),
            rules,
            id,
            unlimbo,
            facing,
        )
        .is_some_and(|(request, unlimbo_facing)| {
            matches!(
                self.try_reveal_entity_with_context(
                    id,
                    request,
                    UninitContext::new(rules)
                        .with_effects(effects)
                        .with_unlimbo_facing(unlimbo_facing),
                ),
                RevealOutcome::Revealed { .. }
            )
        })
    }
}

/// A survivor's placement in a foundation cell: its request
/// (`0x80`, `0xA4`) on the cell's floor.
fn survivor_unlimbo(terrain: Option<&ResolvedTerrainGrid>, cell: (u16, u16)) -> CrewUnlimbo {
    let z = terrain_cell_level(terrain, cell.0, cell.1).unwrap_or(0);
    CrewUnlimbo::Place {
        cell,
        z,
        raw_z: None,
        request: (
            SimFixed::from_num(SURVIVOR_REQUEST_X),
            SimFixed::from_num(SURVIVOR_REQUEST_Y),
        ),
        caller_places_first: true,
    }
}

impl Simulation {
    /// Sell's stage-1 crew (`0x0044A5CF..0x0044A7A3`): `count` survivors
    /// (How_Many_Survivors, counted before the passengers left). Each takes
    /// the building's crew type (`vt+0x30C`: the Engineer roll, then
    /// GetCrew), picked again while it names an Engineer once one has been
    /// picked (`0x0044A5F0..0x0044A623`; with Ares at most nine times);
    /// is constructed (the TechnoClass
    /// constructor's draw); picks a cell of the occupy list `cells` with
    /// `RandomRanged(0, n - 1)` (`0x0044A67A`) and places at its request
    /// there (PlaceInfantryInCell's draw); Unlimboes in priority mode
    /// (ScenarioInit raised, no second draw); Scatters; and queues Move for
    /// any owner. A sale's crew keeps full strength. Returns whether one
    /// entered the map.
    pub(crate) fn spawn_sale_crew(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        building_id: u64,
        count: i32,
        cells: &[(u16, u16)],
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(owner) = self
            .substrate
            .entities
            .get(building_id)
            .map(|entity| entity.owner())
        else {
            return false;
        };
        // A crewed type always has cells (a 0x0 foundation would pick from
        // an empty list); no retail type is both.
        let Some(last) = i32::try_from(cells.len())
            .ok()
            .and_then(|count| count.checked_sub(1))
            .filter(|&last| last >= 0)
        else {
            return false;
        };
        let is_engineer = |crew: &str| rules.object(crew).is_some_and(|object| object.engineer);
        let ares = rules.ares_form();
        let mut engineer_picked = false;
        let mut spawned = false;
        for _ in 0..count {
            let Some(crew) = Self::building_crew_type(
                &self.interner,
                &self.session,
                &mut self.scenario_rng,
                &self.substrate,
                &self.houses,
                rules,
                building_id,
            ) else {
                continue;
            };
            // Ares 3.0 BuildingClass_Mi_Selling_EngineerFreeze (1005C550,
            // hook 0x44A5F0): once an Engineer is out, at most nine more
            // picks; a tenth Engineer, or no type, leaves this survivor out.
            let crew = if ares {
                if engineer_picked && is_engineer(&crew) {
                    let mut repick = None;
                    for _ in 0..9 {
                        let Some(next) = Self::building_crew_type(
                            &self.interner,
                            &self.session,
                            &mut self.scenario_rng,
                            &self.substrate,
                            &self.houses,
                            rules,
                            building_id,
                        ) else {
                            break;
                        };
                        if !is_engineer(&next) {
                            repick = Some(next);
                            break;
                        }
                    }
                    let Some(crew) = repick else {
                        continue;
                    };
                    crew
                } else {
                    crew
                }
            } else {
                let mut crew = crew;
                while engineer_picked && is_engineer(&crew) {
                    match Self::building_crew_type(
                        &self.interner,
                        &self.session,
                        &mut self.scenario_rng,
                        &self.substrate,
                        &self.houses,
                        rules,
                        building_id,
                    ) {
                        Some(next) => crew = next,
                        None => break,
                    }
                }
                crew
            };
            if is_engineer(&crew) {
                engineer_picked = true;
            }
            let Some(id) = self.construct_object_limbo_at_height(
                &crew, owner, cells[0].0, cells[0].1, 0, 0, rules, effects,
            ) else {
                continue;
            };
            //44A65E..44A74E: the cell pick, ordinary caller placement and
            //priority Unlimbo run raised. Sale crew Scatter44A768 is outside
            //that bracket; only QueueMove is rebracketed44A76E..44A794.
            let placement_bracket = self.object_placement_scope.open();
            let escaped = 'placement: {
                let pick = self.scenario_rng.next_range_i32_inclusive(0, last);
                let cell = cells[pick as usize];
                let unlimbo = survivor_unlimbo(self.map.resolved_terrain.as_ref(), cell);
                // Unlimbo (its test composite is `unlimbo_crew`).
                let revealed = unlimbo_crew_request(
                    self.playfield_bounds(),
                    &mut self.substrate,
                    &self.interner,
                    &self.object_placement_scope,
                    &mut self.scenario_rng,
                    &self.map,
                    self.session.binary_frame(),
                    rules,
                    id,
                    unlimbo,
                    None,
                )
                .is_some_and(|(request, unlimbo_facing)| {
                    matches!(
                        self.try_reveal_entity_with_context(
                            id,
                            request,
                            UninitContext::new(rules)
                                .with_effects(effects)
                                .with_unlimbo_facing(unlimbo_facing),
                        ),
                        RevealOutcome::Revealed { .. }
                    )
                });
                if !revealed {
                    self.discard_constructed_limbo(id, rules, effects);
                    break 'placement false;
                }
                //44A733..44A747 precedes lowering A8E7AC at44A74E.
                //Unlimbo has already incremented the unmarked crew's count.
                let nominal = self
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|entity| self.object_type(entity.type_ref(), rules))
                    .is_some_and(|object| object.nominal());
                if nominal {
                    self.substrate
                        .entities
                        .get_mut(id)
                        .expect("successfully revealed sale crew")
                        .mark_nominal_survivor();
                }
                true
            };
            self.object_placement_scope.close(placement_bracket);
            if escaped {
                log_crew_scatter(
                    id,
                    self.scatter(id, None, CREW_SCATTER, rules, registry, effects),
                );
                let bracket = self.object_placement_scope.open();
                self.substrate.queue_crew_mission(id, MissionType::Move);
                self.object_placement_scope.close(bracket);
                // Wasm module `Birth`, the sold building as `other`.
                self.raise_module_event(rules, effects, ModuleEvent::birth(id, Some(building_id)));
                spawned = true;
            }
        }
        spawned
    }
}

/// The flags of the class-dispatched `Scatter(&EmptyCoord, 1, 0)` that crew
/// and passengers run ([`Simulation::scatter`] with no coordinate). Unit null
/// Scatter only assigns a destination through the shared owner.
const CREW_SCATTER: ScatterFlags = ScatterFlags::new(true, false);

/// A crew or passenger Scatter's answer ([`CREW_SCATTER`]), which its world
/// caller makes and hands here: a receiver error leaves the escapee where it
/// landed and is only logged. The Infantry immediate Process's bridge-state
/// flag, which the hut caller propagates, is dropped: a crewman's first walk
/// step does not change bridge state.
fn log_crew_scatter(id: u64, scattered: Result<bool, String>) {
    if let Err(cause) = scattered {
        log::debug!("crew {id} did not scatter: {cause}");
    }
}

/// The side a House's crews come from (House `+0x1E8`). The House constructor
/// starts it at -1 (`0x004F6455`) and copies the Country's for the first three
/// sides only (`0x004F645F..0x004F648A`). Outside a campaign, CreateHouses
/// (`0x006882C2`) builds Neutral and Special and nothing reads their side
/// again, so retail's two, of the fourth side and the fifth, have none. Ares'
/// constructor hook there (0x4F645F) gives every other House any side and
/// leaves these two at -1. The House's own `side_index` keeps their Country's
/// side for the callers that ask the HouseType.
fn crew_side(
    session: &ScenarioSession,
    interner: &StringInterner,
    rules: &RuleSet,
    house: &crate::sim::house_state::HouseState,
) -> i32 {
    let side = house.side_index();
    let country = interner.resolve(house.house_type_id());
    let special = session.rule_policy().bootstrap().uses_multiplayer_rules()
        && ["Neutral", "Special"]
            .iter()
            .any(|name| country.eq_ignore_ascii_case(name));
    if special && (rules.ares() || side > 2) {
        -1
    } else {
        side
    }
}

/// The side of a House's Country (HouseType `+0xBC`), or the House's own for a
/// Country the rules do not list.
fn country_side(
    interner: &StringInterner,
    rules: &RuleSet,
    house: &crate::sim::house_state::HouseState,
) -> i32 {
    rules
        .country_side_index_raw(interner.resolve(house.house_type_id()))
        .unwrap_or_else(|| house.side_index())
}

/// `TechnoClass::GetCrew @ 0x00707D20` for a Crewed type owned by a house
/// of `side` ([`crew_side`], House `+0x1E8`): the side's crew, Technician for
/// any other side, and a 15% Technician roll for an armed object. A country
/// with no `Side=` ([`country_side`], HouseType `+0xBC == -1`) returns
/// Technician before the roll at707D81..707D8B; a House without a side whose
/// country has one still rolls. Executed controls: building_sale.py
/// --crew-type.
fn techno_crew_type(
    rng: &mut SimRng,
    rules: &RuleSet,
    side: i32,
    country_side: i32,
    armed: bool,
) -> Option<String> {
    let general = &rules.general;
    let technician = match rules.side_technician(side) {
        Some(value) => value.map(str::to_owned),
        None => general.technician.clone(),
    };
    if country_side == -1 {
        return technician;
    }
    let crew = match rules.side_crew(side) {
        Some(value) => value.map(str::to_owned),
        None => match side {
            0 => general.allied_crew.clone(),
            1 => general.soviet_crew.clone(),
            2 => general.third_crew.clone(),
            _ => general.technician.clone(),
        },
    };
    if armed && rng.next_range_u32_inclusive(0, 99) < 15 {
        return technician;
    }
    crew
}

/// Installed Ares GetCrew707D20 hook1004C780..1004C867. This is the optional
/// replacement of the retail query above, shared by every Ares crew caller.
/// Side readers10021230/10021520 and1002DE60/1002E170 preserve explicit NULL.
fn ares_techno_crew_type(
    rng: &mut SimRng,
    session: &ScenarioSession,
    rules: &RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    house: &crate::sim::house_state::HouseState,
    interner: &StringInterner,
    entities: &crate::sim::entity_store::EntityStore,
) -> Option<String> {
    if !object.crewed {
        return None;
    }
    let side_index = crew_side(session, interner, rules, house);
    let technician = rules
        .side_technician(side_index)
        .map(|value| value.map(str::to_owned))
        .unwrap_or_else(|| rules.general.technician.clone());
    // The HouseType's +BC guard and House's +1E8 selector are distinct reads.
    //1004C7F0 precedes both the chance draw and per-side type override.
    if rules
        .country_side_index_raw(interner.resolve(house.house_type_id()))
        .unwrap_or(-1)
        < 0
    {
        return technician;
    }
    let chance = object.crew_rules().technician_chance().unwrap_or_else(|| {
        if entity.category().is_foot() {
            0
        } else if crate::sim::combat::combat_weapon::is_armed(
            entity, object, entities, rules, interner,
        ) {
            15
        } else {
            0
        }
    });
    if chance > 0 && rng.next_range_u32_inclusive(0, 99) < chance as u32 {
        return technician;
    }
    if let Some(pilot) = object.crew_rules().pilot_for_side(side_index) {
        return Some(pilot.to_owned());
    }
    rules
        .side_crew(side_index)
        .map(|value| value.map(str::to_owned))
        .unwrap_or_else(|| rules.general.technician.clone())
}

/// Whether `owner`'s survivors, crewmen and escaping passengers take a
/// human house's arm (Move, Guard or nothing) instead of the computer's
/// Hunt or Team: its house is a human player's, or a Wasm module claims
/// its `Forces` (RFC 0001 6i). Such a house places its units by order as
/// a player does; sending them hunting is the native AI's decision.
/// Without a claim the gate costs one emptiness check.
fn crew_takes_human_mission(
    session: &ScenarioSession,
    houses: &Houses,
    ext_modules: &ExtModules,
    owner: InternedId,
) -> bool {
    owner_is_human(session, houses, owner)
        || module_claims(
            houses,
            ext_modules,
            owner,
            vera20k_wasm_ext_abi::DOMAIN_FORCES,
        )
}

impl crate::sim::world::ObjectSubstrate {
    /// The survivor's Health: `BuildingClass::SpawnSurvivors` stores it at
    /// `0x00443214`, a dying unit's crew (`UnitClass::ReceiveDamage`) at
    /// `0x0073830F`.
    fn set_crew_health(&mut self, id: u64, health: i32) {
        if let Some(current) = self.entities.health_mut(id) {
            current.set(health);
        }
    }
    fn queue_crew_mission(&mut self, id: u64, mission: MissionType) {
        if let Some((entity, entity_mission)) = self.entities.get_mut_with_mission(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                entity_mission,
                MissionId::from_known(mission),
            );
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "crew_survival_tests.rs"]
mod tests;
