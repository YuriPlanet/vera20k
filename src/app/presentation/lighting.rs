//! Per-match lighting lifetime and ordered publication before drawing.
//! Simulation supplies source/global events; this owner retains cell sampling
//! history and publishes each affected area across install, restore and refresh.
use crate::map::lighting::{
    self, CellLightGrid, CellRelightProfile, LightingConfig, LightingProfileUnits, PointLight,
};
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

/// An ordinary Techno draw's light: the intensity of the cell under it (its
/// `+0x10A` word, the top scalar) plus `extra`, the class's
/// [`body_extra_light`], through a ColorScheme Convert selected
/// independently of the cell scalar: 00705D70 -> 0070720E; Init_Theater
/// 00534D77 gives schemes neutral RGB. Ion propagation 0053C280 -> 0053AD00
/// substitutes global RGB. The grid owns the normal/alternate Convert caches,
/// including trigger-driven retints, independently of the current cell hue.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn body_palette_light(
    grid: &CellLightGrid,
    cell: (u16, u16),
    extra: i32,
) -> crate::render::palette_light::PaletteLight {
    body_palette_light_with_smooth(grid, cell, extra, None)
}

/// [`body_palette_light`], optionally tagged for smooth sub-cell lightmap
/// evaluation using the cell's point-light-free base intensity and `lift_px`.
pub(crate) fn body_palette_light_with_smooth(
    grid: &CellLightGrid,
    cell: (u16, u16),
    extra: i32,
    smooth_lift_px: Option<i32>,
) -> crate::render::palette_light::PaletteLight {
    use crate::render::palette_light::{PaletteLight, SMOOTH_MODE_LIFT};
    let top = body_cell_light(grid, cell, smooth_lift_px.is_some());
    let light = PaletteLight::color_scheme(grid.color_scheme_rgb(), top.wrapping_add(extra));
    match smooth_lift_px {
        Some(lift) => light.with_smooth(lift, SMOOTH_MODE_LIFT),
        None => light,
    }
}

/// With smooth lighting the GPU samples point lights separately.
pub(crate) fn body_cell_light(grid: &CellLightGrid, cell: (u16, u16), smooth: bool) -> i32 {
    grid.cell_light_at(cell).map_or(1000, |light| {
        if smooth {
            light.base_top_no_lights()
        } else {
            light.top_scalar
        }
    })
}

/// The cell a body draw reads its light at: the one under `drawn`, a
/// smoothed body's displayed point, else `own`, the object's own cell. See
/// [`body_extra_light_at`] for why a smoothed body reads where it is drawn.
pub(crate) fn body_light_cell(
    own: (u16, u16),
    drawn: Option<crate::sim::components::DriveCoord>,
) -> (u16, u16) {
    drawn.map_or(own, |at| {
        (
            crate::util::lepton::lepton_to_cell_packed(at.x) as u16,
            crate::util::lepton::lepton_to_cell_packed(at.y) as u16,
        )
    })
}

/// The light a Techno's body draw adds to its cell's intensity:
/// UnitClass::DrawIt's bridge/side-cell arm and ExtraUnitLight=,
/// InfantryClass::DrawIt's side/height arm and ExtraInfantryLight=
/// (`0x00518F90`), [`aircraft_extra_light`]
/// for an aircraft, and none for a building's voxel turret. It reads the
/// map at the object's own points; [`body_extra_light_at`] reads it where a
/// smoothed body is drawn.
///
/// The caller supplies its frame's isolated query; drawing never stamps the
/// simulation's shared fallback Cell. Native controls: tools/unit_light.json.
/// Both the object and the map are from the frame being drawn. A distant
/// object can enter the view on this same frame when the camera jumps.
pub(crate) fn body_extra_light(
    entity: &crate::app::presentation::frame::ObjectRecord,
    rules: &RuleSet,
    sim: &Simulation,
    cells: Option<&NativeCellQuery<'_>>,
) -> i32 {
    body_extra_light_at(entity, None, rules, sim, cells)
}

/// [`body_extra_light`] for a body drawn at `drawn`, a smoothed frame's
/// displayed point (`UnitMotion::world_coord`). gamemd draws a body at its
/// Location and reads the map there: Unit DrawIt takes that Location's cell
/// (vt+0x1B8 at `0x0073CF26`), its height above the ground (GetHeight
/// vt+0x1C8 at `0x0073CF74`) and looks up its world point (`0x0073CFA0`).
/// Smoothing draws a body between its ticks, so every read here takes the
/// drawn point instead, its height too ([`body_light_height`]). `None`
/// reads at the object's own points, as [`body_extra_light`] does.
pub(crate) fn body_extra_light_at(
    entity: &crate::app::presentation::frame::ObjectRecord,
    drawn: Option<crate::sim::components::DriveCoord>,
    rules: &RuleSet,
    sim: &Simulation,
    cells: Option<&NativeCellQuery<'_>>,
) -> i32 {
    use crate::map::entities::EntityCategory;
    let height = body_light_height(entity, drawn, cells);
    match entity.category() {
        EntityCategory::Unit => {
            use crate::map::bridge_facts::{
                BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_EXTRA_SIDE, BRIDGE_FLAG_STRUCTURAL,
            };
            use crate::sim::movement::{air_movement, ground_pose};

            let extra = rules.general.extra_unit_light;
            if rules.phobos() && is_jumpjet_locomotor(entity) {
                // Hooks.Tint.cpp UnitClass_DrawIt_LevelIntensity 0x73CFA7:
                // replace the stock bridge/side/height arm with
                // GetJumpjetIntensity, then resume at 0x73D0C3, where the
                // native draw still adds ExtraUnitLight.
                return phobos_jumpjet_level_intensity(
                    entity,
                    drawn,
                    height,
                    sim,
                    cells,
                    rules.general.jumpjet_level_light_multiplier,
                )
                .wrapping_add(extra);
            }
            let Some(cells) = cells else {
                return extra;
            };
            // Unit73CF1D retains Object41BEA0's packed cell before the
            // GetHeight73CF74 and world-coordinate lookup73CFA0. Keep the
            // two query forms distinct, including their signed narrowing.
            let location = drawn.unwrap_or(entity.hud.location);
            let (x, y) = (location.x, location.y);
            let packed = (
                crate::util::lepton::lepton_to_cell_packed(x),
                crate::util::lepton::lepton_to_cell_packed(y),
            );
            let current = cells.lookup_world(x, y);
            let flags = cells.flags(current);
            // Only a structural bridge cell reads the height.
            let above_deck = || {
                if entity.on_bridge() {
                    height >= 0
                } else if let Some(deck) = ground_pose::corrected_deck_z(cells.terrain(), current) {
                    location.z >= deck
                } else {
                    height >= crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS
                }
            };
            if flags & BRIDGE_FLAG_STRUCTURAL != 0 && above_deck() {
                // Cell481810 chooses just one neighbor: direction0 when
                // bit800 is set, otherwise6. Failure never tries the other.
                let direction = if flags & BRIDGE_FLAG_DIRECTION_ZERO != 0 {
                    0
                } else {
                    6
                };
                let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
                let (cx, cy) = cells.coord(current);
                let neighbor =
                    cells.lookup((cx.wrapping_add(dx as i16), cy.wrapping_add(dy as i16)));
                if cells.flags(neighbor) & BRIDGE_FLAG_STRUCTURAL != 0 {
                    //73D00E..73D076 has the same Ion/Dominator/Nuke/Normal
                    //precedence as cell relighting, including Dominator fade
                    //back. This arm skips the side-cell subtraction entirely.
                    let level = sim
                        .session()
                        .lighting()
                        .profile(sim.lighting_cell_profile())
                        .level_units;
                    return extra.wrapping_add(level.wrapping_mul(4));
                }
            }
            //73D078..73D0BB asks high-flight only on a flagged side cell.
            //Unit's actual vt54/4DE620 forwards to the common Object owner.
            let draw_cell = cells.lookup(packed);
            if cells.flags(draw_cell) & BRIDGE_FLAG_EXTRA_SIDE != 0
                && !air_movement::object_flight_predicate(
                    entity.lifecycle.cell_marked(),
                    || height,
                    true,
                )
            {
                extra.wrapping_sub(500)
            } else {
                extra
            }
        }
        EntityCategory::Infantry => {
            use crate::map::bridge_facts::BRIDGE_FLAG_EXTRA_SIDE;
            use crate::sim::movement::ground_pose;

            let extra = rules.general.extra_infantry_light;
            if rules.phobos() && is_jumpjet_locomotor(entity) {
                // Hooks.Tint.cpp InfantryClass_DrawIt_LevelIntensity 0x51933B:
                // the Jumpjet arm skips the side-cell subtraction and replaces
                // the stock height arm with GetLevelIntensity; 0x51944D still
                // adds ExtraInfantryLight. The cell term is the palette's own
                // top scalar at the physical Location cell.
                return phobos_jumpjet_level_intensity(
                    entity,
                    drawn,
                    height,
                    sim,
                    cells,
                    rules.general.jumpjet_level_light_multiplier,
                )
                .wrapping_add(extra);
            }
            let Some(cells) = cells else {
                return extra;
            };
            // Infantry DrawIt51933B..5193C5: OnBridge bypasses the side
            // test. Map565730 reads the physical world-coordinate Cell,
            // independently of the navigation Cell's top intensity.
            let location = drawn.unwrap_or(entity.hud.location);
            let side = !entity.on_bridge()
                && cells.flags(cells.lookup_world(location.x, location.y)) & BRIDGE_FLAG_EXTRA_SIDE
                    != 0;
            let height_arm = entity.on_bridge()
                || (side
                    && location.z
                        > ground_pose::query_ground_height(cells, location)
                            .unwrap_or(0)
                            .wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS / 2));
            if height_arm {
                //51941A..519457: Object5F5F40 subtracts ground AND the
                //OnBridge deck. Signed height/208 truncates toward zero;
                //an ordinary deck height0 adds no Level. The shared weather
                //owner selects Ion, Dominator, Nuke fade-in, then Normal.
                let level = sim
                    .session()
                    .lighting()
                    .profile(sim.lighting_cell_profile())
                    .level_units;
                extra.wrapping_add(
                    (height / (crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS / 2))
                        .wrapping_mul(level),
                )
            } else if side {
                extra.wrapping_sub(500)
            } else {
                extra
            }
        }
        EntityCategory::Aircraft if rules.phobos() => {
            // Hooks.Tint.cpp AircraftClass_DrawIt_LevelIntensity 0x4148F4:
            // GetLevelIntensity replaces the stock height/(2 * LevelHeight)
            // term with level * height/LevelHeight * AircraftMultiplier,
            // without a bridge bonus. The draw that resumes at 0x414925
            // still adds ExtraAircraftLight.
            let level = phobos_aircraft_level(sim);
            let level_intensity = phobos_level_intensity(
                level,
                height,
                0,
                rules.general.aircraft_level_light_multiplier,
            );
            rules
                .general
                .extra_aircraft_light
                .wrapping_add(level_intensity)
        }
        EntityCategory::Aircraft => aircraft_extra_light(
            rules.general.extra_aircraft_light,
            height,
            crate::sim::superweapon::lightning_storm::raging(sim.lightning_storm()),
            &sim.session().lighting(),
        ),
        _ => 0,
    }
}

/// The height above the ground a body's light reads: GetHeight
/// (`0x005F5F40`, the Location less the ground and an OnBridge deck) at
/// `drawn`, else the object's own. A body its tick has on the ground stays
/// there: its drawn point runs straight between two ticks' points, which
/// across a ramp's edge can sit a few leptons off the ground (the SHP draw's
/// `ShpPlacement` keeps a ground foot on the floor for the same reason).
fn body_light_height(
    entity: &crate::app::presentation::frame::ObjectRecord,
    drawn: Option<crate::sim::components::DriveCoord>,
    cells: Option<&NativeCellQuery<'_>>,
) -> i32 {
    match (drawn, cells) {
        (Some(point), Some(_)) if entity.place.flight_height != 0 => {
            crate::sim::movement::air_movement::object_height_in_query(
                point,
                entity.on_bridge(),
                cells,
            )
        }
        _ => entity.place.flight_height,
    }
}

/// Whether this Techno's current Locomotor is the Jumpjet class, the test
/// Phobos' ordinary and deploying-anim hooks use (`locomotion_cast<
/// JumpjetLocomotionClass*>`). The active kind is the locomotor object's
/// identity, not a movement-mode flag.
fn is_jumpjet_locomotor(entity: &crate::app::presentation::frame::ObjectRecord) -> bool {
    entity.locomotor == Some(crate::rules::locomotor_type::LocomotorKind::Jumpjet)
}

/// Whether the ordinary draw takes Phobos' Jumpjet level-light hook. Used by
/// the SHP draw to choose the physical Location cell for an Infantry Jumpjet,
/// whose `GetLevelIntensity` reads `GetMapCoords`, not the navigation Cell.
pub(crate) fn phobos_jumpjet_level_light(
    entity: &crate::app::presentation::frame::ObjectRecord,
    rules: &RuleSet,
) -> bool {
    rules.phobos() && is_jumpjet_locomotor(entity)
}

/// `GetLevelIntensity` (`Hooks.Tint.cpp` 20-27): the level term truncates
/// `level * currentLevel * multiplier` toward zero. The caller supplies the
/// bridge height in levels and adds the separate cell term.
fn phobos_level_intensity(level: i32, height: i32, bridge_height: i32, multiplier: f64) -> i32 {
    let current_level = f64::from(height)
        / f64::from(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
        - f64::from(bridge_height);
    (f64::from(level) * current_level * multiplier) as i32
}

/// `GetJumpjetIntensity` (`Hooks.Tint.cpp` 29-45): the scenario's active
/// profile level, the bridge test's four-level bonus, and the truncated
/// term of `height`, the height above the ground. The cell term is supplied
/// by the caller's palette top scalar.
fn phobos_jumpjet_level_intensity(
    unit: &crate::app::presentation::frame::ObjectRecord,
    drawn: Option<crate::sim::components::DriveCoord>,
    height: i32,
    sim: &Simulation,
    cells: Option<&NativeCellQuery<'_>>,
    multiplier: f64,
) -> i32 {
    let level = i32::from(
        sim.session()
            .lighting()
            .profile(sim.lighting_cell_profile())
            .level_units,
    );
    let bridge_height = if cells.is_some_and(|cells| phobos_is_on_bridge(unit, drawn, cells)) {
        crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS
    } else {
        0
    };
    let level_intensity = phobos_level_intensity(level, height, bridge_height, multiplier);
    level_intensity.wrapping_add(bridge_height.wrapping_mul(level))
}

/// `AircraftClass_DrawIt_LevelIntensity` (`Hooks.Tint.cpp` 330-350) selects
/// the level after the native Ion/Normal choice: an active Dominator replaces
/// it, otherwise a fading-in Nuke does. This is not the cell profile order.
fn phobos_aircraft_level(sim: &Simulation) -> i32 {
    use crate::sim::scenario_session::ScenarioLightingProfile;
    let level = |profile| i32::from(sim.session().lighting().profile(profile).level_units);
    let mut selected = if crate::sim::superweapon::lightning_storm::raging(sim.lightning_storm()) {
        level(ScenarioLightingProfile::Ion)
    } else {
        level(ScenarioLightingProfile::Normal)
    };
    if sim.psychic_dominator_active() {
        selected = level(ScenarioLightingProfile::Dominator);
    } else if sim.session().lighting().nuke_flash_fading_in() {
        selected = level(ScenarioLightingProfile::Nuke);
    }
    selected
}

/// What AircraftClass::Draw_It (`0x004148D1..0x0041493C`) adds to the
/// intensity of the cell under the aircraft's Location before its voxel
/// draw (FootClass::Draw_A_VXL `0x004DAF10` -> TechnoClass::Draw
/// `0x00706640`): ExtraAircraftLight= (Rules `+0x17DC`) and a Level for each
/// two levels of `height` (GetHeight `0x005F5F40`), the quotient truncated
/// toward zero. The Level is IonLevel= (Scenario `+0x355C`) while a
/// lightning storm rages (`LightningStorm::IsActive @ 0x0053A100`), else
/// Level= (`+0x3544`). The level step (`[0x00889EC8]`) is the 104 its static
/// initializer `0x00413B90` leaves. The sums and the product wrap at 32
/// bits. Executed: `tools/superweapon_oracle.py` `aircraft_light`.
pub(crate) fn aircraft_extra_light(
    extra_aircraft_light: i32,
    height: i32,
    storm: bool,
    scenario: &crate::sim::scenario_session::ScenarioLightingState,
) -> i32 {
    let level = if storm {
        scenario.ion().level_units
    } else {
        scenario.normal().level_units
    };
    let levels = height / (2 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS);
    extra_aircraft_light.wrapping_add(levels.wrapping_mul(level))
}

/// Building DrawBody's body and bib (`0x0043D812..0x0043D85F`), whichever
/// image GetImage returned, Buildup included: the cell's light plus the
/// type's ExtraLight (`+0x1548`, `0x0043D824..0x0043D82D`). The gate branch
/// (`gate_branch`, [`crate::sim::building_art::gate_open_body_frame`]) passes
/// the cell's light alone (`0x0043D644..0x0043D654`). TerrainPalette
/// overrides both scalar and Convert in 00705EC7..00705F52 with those of
/// `coords_cell`, the cell of the building's GetCoords (vt+0x48,
/// `0x00447AC0`: its foundation centre, `0x00705ED5..0x00705F1C`).
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn building_palette_light(
    grid: &CellLightGrid,
    cell: (u16, u16),
    coords_cell: (u16, u16),
    art: Option<&crate::rules::art_data::ArtEntry>,
    gate_branch: bool,
) -> crate::render::palette_light::PaletteLight {
    building_palette_light_with_smooth(grid, cell, coords_cell, art, gate_branch, None)
}

pub(crate) fn building_palette_light_with_smooth(
    grid: &CellLightGrid,
    cell: (u16, u16),
    coords_cell: (u16, u16),
    art: Option<&crate::rules::art_data::ArtEntry>,
    gate_branch: bool,
    smooth_lift_px: Option<i32>,
) -> crate::render::palette_light::PaletteLight {
    use crate::render::palette_light::{PaletteLight, SMOOTH_MODE_LIFT};
    if art.is_some_and(|a| a.terrain_palette) {
        return match smooth_lift_px {
            Some(lift_px) => PaletteLight::cell_smooth(grid, coords_cell, lift_px, SMOOTH_MODE_LIFT),
            None => PaletteLight::cell(grid, coords_cell, false),
        };
    }
    let extra = match art {
        Some(art) if !gate_branch => i32::from(art.extra_light as i16),
        _ => 0,
    };
    match smooth_lift_px {
        Some(lift_px) => {
            let base = grid
                .cell_light_at(cell)
                .map_or(1000, |l| l.base_top_no_lights());
            PaletteLight::color_scheme(grid.color_scheme_rgb(), base.wrapping_add(extra))
                .with_smooth(lift_px, SMOOTH_MODE_LIFT)
        }
        None => {
            let top = grid.cell_light_at(cell).map_or(1000, |l| l.top_scalar);
            PaletteLight::color_scheme(grid.color_scheme_rgb(), top.wrapping_add(extra))
        }
    }
}

/// Both free animations and building slots with `IsVeins=yes` use the local
/// player's 53-row scheme and the common shade at the draw cell. Normal
/// light skips that shade. Tiled animations retain the resulting brightness.
pub(crate) fn anim_veins_light_with_smooth(
    grid: &CellLightGrid,
    cell: (u16, u16),
    config: &crate::rules::art_data::AnimTypeRuntimeConfig,
    smooth_lift_px: Option<i32>,
) -> crate::render::palette_light::PaletteLight {
    use crate::render::palette_light::{PaletteLight, SMOOTH_MODE_LIFT};
    let smooth_lift = smooth_lift_px.filter(|_| !config.use_normal_light);
    let brightness = if config.use_normal_light {
        1000
    } else if smooth_lift.is_some() {
        grid.cell_light_at(cell)
            .map_or(1000, |l| l.base_top_no_lights())
    } else {
        grid.cell_light_at(cell).map_or(1000, |l| l.common_scalar)
    };
    let light = PaletteLight::color_scheme(grid.color_scheme_rgb(), brightness);
    match smooth_lift {
        Some(lift_px) => light.with_smooth(lift_px, SMOOTH_MODE_LIFT),
        None => light,
    }
}

/// `IsVeins` has first priority. Cell palettes use the common shade and an
/// explicit remap keeps its stored intensity. Other animations take the top
/// shade. Stock `AltPalette` has a single row. Phobos uses 53 rows and
/// `AltPalette.ApplyLighting` selects the map colour profile.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn anim_palette_light(
    grid: &CellLightGrid,
    cell: (u16, u16),
    config: Option<&crate::rules::art_data::AnimTypeRuntimeConfig>,
    cell_drawer: bool,
    remap: Option<&crate::sim::anim_class::AnimRemap>,
    retained_intensity: i32,
    phobos: bool,
) -> crate::render::palette_light::PaletteLight {
    anim_palette_light_with_smooth(
        grid,
        cell,
        config,
        cell_drawer,
        remap,
        retained_intensity,
        phobos,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn anim_palette_light_with_smooth(
    grid: &CellLightGrid,
    cell: (u16, u16),
    config: Option<&crate::rules::art_data::AnimTypeRuntimeConfig>,
    cell_drawer: bool,
    remap: Option<&crate::sim::anim_class::AnimRemap>,
    retained_intensity: i32,
    phobos: bool,
    smooth_lift_px: Option<i32>,
) -> crate::render::palette_light::PaletteLight {
    use crate::render::palette_light::{PaletteLight, SMOOTH_MODE_LIFT};
    if let Some(config) = config.filter(|config| config.is_veins) {
        return anim_veins_light_with_smooth(grid, cell, config, smooth_lift_px);
    }
    let use_normal = config.is_some_and(|c| c.use_normal_light);
    let uses_retained = !cell_drawer && remap.is_some();
    let alt_unlit =
        !cell_drawer && !uses_retained && config.is_some_and(|c| c.alt_palette) && !phobos;
    let smooth_lift = smooth_lift_px.filter(|_| !use_normal && !uses_retained && !alt_unlit);
    let brightness = if use_normal {
        1000
    } else if uses_retained {
        // AnimDrawIt4232BF reads the retained signed dword+FC, not the
        // current draw cell. Constructor421F06 starts it at1000.
        retained_intensity
    } else if smooth_lift.is_some() {
        grid.cell_light_at(cell)
            .map_or(1000, |l| l.base_top_no_lights())
    } else {
        grid.cell_light_at(cell).map_or(1000, |l| {
            if cell_drawer {
                l.common_scalar
            } else {
                l.top_scalar
            }
        })
    };
    let base = if cell_drawer {
        PaletteLight::cell(grid, cell, false).with_brightness(brightness)
    } else if remap.is_some() {
        // `0x004232A3..0x004232C9` selects the instance Convert and jumps to the
        // draw, so the `AltPalette` swap at `0x004232E2` never runs for it.
        // `ObjectClass::Paradrop @ 0x005F5940` (`0x005F5AFE..0x005F5B19`) stores
        // the owner's `Techno705D70` scheme there — the same 53-row ColorScheme
        // Convert [`body_palette_light`] gives a body. Named Tiberium colors
        // also select N53: TiberiumReadINI721B35 calls CCINI474A90, whose
        //474AF2..474AF9 skips the same-name N1 scheme. Original instructions.
        // Invalid-name retained fallback and custom-palette load rebinding
        // are separate reader/load residuals, not encoded by ColorScheme.
        PaletteLight::color_scheme(grid.color_scheme_rgb(), brightness)
    } else if config.is_some_and(|c| c.alt_palette) {
        if phobos {
            // Phobos raises the N1 Convert to 53 rows (`0x0068C4C4`) so the
            // AltPalette draw samples cell brightness and shroud. ApplyLighting
            // chooses the N53 parity; both parities are this same 53-row
            // scheme after that hook, so the flag selects the lit RGB profile
            // while the default keeps neutral RGB.
            let rgb = if config.is_some_and(|c| c.phobos_alt_palette_apply_lighting) {
                grid.color_scheme_rgb()
            } else {
                [1000; 3]
            };
            PaletteLight::new(rgb, 53, brightness, true)
        } else {
            // Stock AltPalette uses B054D4[0], the neutral N1 ColorScheme.
            //68C710 supplies RGB1000;53AD4D skips default schemes with N<=1.
            // This differs from the cell Convert cache and N53 house schemes.
            PaletteLight::new([1000; 3], 1, brightness, true)
        }
    } else {
        PaletteLight::plain(53, brightness)
    };
    match smooth_lift {
        Some(lift_px) => base.with_smooth(lift_px, SMOOTH_MODE_LIFT),
        None => base,
    }
}

/// `Drawing::RGB_To_Int` (YRpp `Drawing::Color16bit`): the 16-bit RGB565 word
/// `(B >> 3) | ((G >> 2) << 5) | ((R >> 3) << 11)`.
fn rgb565_word([red, green, blue]: [u8; 3]) -> u16 {
    (u16::from(blue) >> 3) | ((u16::from(green) >> 2) << 5) | ((u16::from(red) >> 3) << 11)
}

/// `TechnoExt::ApplyCustomTintValues`'s viewer bucket: the owner's own draw
/// takes Owner, an ally's Allies and anyone else's Enemies.
fn tint_bucket(
    owner: crate::sim::intern::InternedId,
    viewer: Option<crate::sim::intern::InternedId>,
    allied: impl FnOnce() -> bool,
) -> crate::rules::phobos_shields::AffectedHouse {
    use crate::rules::phobos_shields::AffectedHouse;
    match viewer {
        Some(viewer) if viewer == owner => AffectedHouse::OWNER,
        Some(_) if allied() => AffectedHouse::ALLIES,
        _ => AffectedHouse::ENEMIES,
    }
}

/// Phobos `TechnoExt::ApplyCustomTintValues`
/// (`src/Ext/Techno/Body.Internal.cpp:211..231`) for the shield entry that
/// `UpdateTintValues` adds last (`Body.Update.cpp:1278..1282`): the viewer is
/// the CurrentPlayer, so the owner's shield takes the Owner bucket, an ally's
/// the Allies bucket and anyone else's the Enemies bucket, gated by
/// `Tint.VisibleToHouses`. Returns the OR word and the summed intensity.
///
/// Read only: no simulation state, timer, RNG or detach is written.
pub(crate) fn shield_tint(
    entity: &crate::app::presentation::frame::ObjectRecord,
    simulation: &Simulation,
    rules: &RuleSet,
) -> (u16, i32) {
    let Some((shield, shield_type)) = entity.shield(rules) else {
        return (0, 0);
    };
    if !shield.active || !shield_type.has_tint() {
        return (0, 0);
    }
    let bucket = viewer_bucket(entity, simulation);
    if !shield_type.tint_visible_to_houses().contains(bucket) {
        return (0, 0);
    }
    let word = shield_type
        .tint_color()
        .map_or(0, |(red, green, blue)| rgb565_word([red, green, blue]));
    let intensity = (shield_type.tint_intensity() * 1000.0) as i32;
    (word, intensity)
}

/// `ApplyCustomTintValues`'s viewer bucket: the current player sees its own
/// objects as Owner, an ally's as Allies and anyone else's as Enemies.
fn viewer_bucket(
    entity: &crate::app::presentation::frame::ObjectRecord,
    simulation: &Simulation,
) -> crate::rules::phobos_shields::AffectedHouse {
    let owner = entity.owner();
    tint_bucket(owner, simulation.session().current_house(), || {
        let Some(viewer) = simulation.session().current_house() else {
            return false;
        };
        crate::map::houses::is_allied_with(
            simulation.house_alliances().as_map(),
            simulation.interner().resolve(owner),
            simulation.interner().resolve(viewer),
        )
    })
}

/// Phobos `TechnoExt::UpdateTintValues`'s AttachEffect arm
/// (`src/Ext/Techno/Body.Update.cpp:1332..1399`): every active effect whose
/// type has a tint and whose `Tint.VisibleToHouses` admits the viewer adds its
/// colour and intensity, in attach order.
///
/// A non-cumulative type tints once per instance. A cumulative type tints once
/// per type unless `Tint.Cumulative` is set; with a black colour it still
/// tints once per instance, and with a real colour the instances of one type
/// sum their colour channels and intensities before one tint.
///
/// Read only: no simulation state, timer, RNG or detach is written.
///
/// The Phobos `AnimClass_Draw_TintColor` hook (`0x00423420`) applies custom
/// tint only to a building's slot animation (building custom tint, handled in
/// `shp.rs`) and a Unit's `DeployAnim` (Unit custom tint, handled in
/// `overlays.rs`). Ordinary animations, including AttachEffect and parachute
/// animations, take no owner custom tint in Phobos.
pub(crate) fn attach_effect_tint(
    entity: &crate::app::presentation::frame::ObjectRecord,
    simulation: &Simulation,
    rules: &RuleSet,
) -> (u16, i32) {
    let mut word = 0;
    let mut intensity = 0;
    let list = entity.phobos_attach_effects();
    if list.is_empty() {
        return (word, intensity);
    }
    let bucket = viewer_bucket(entity, simulation);
    let effects = rules.attach_effect_types().types();
    // The native pass applies the per-instance tints inline and folds each
    // cumulative tint type's colours into one entry applied afterwards.
    let mut seen_types: Vec<usize> = Vec::new();
    let mut cumulative_tints: Vec<(usize, [u8; 3], f64)> = Vec::new();
    for instance in list.instances() {
        let Some(effect) = effects.get(instance.type_index()) else {
            continue;
        };
        if !instance.is_active(instance.is_self_owned()) || !effect.has_tint() {
            continue;
        }
        if !effect.tint_visible_to_houses.contains(bucket) {
            continue;
        }
        let instance_intensity = (effect.tint_intensity * 1000.0) as i32;
        if !effect.cumulative {
            word |= effect.tint_color.map_or(0, rgb565_word);
            intensity += instance_intensity;
            continue;
        }
        if !effect.tint_cumulative {
            if seen_types.contains(&instance.type_index()) {
                continue;
            }
            seen_types.push(instance.type_index());
            word |= effect.tint_color.map_or(0, rgb565_word);
            intensity += instance_intensity;
            continue;
        }
        let Some(color) = effect.tint_color.filter(|color| *color != [0, 0, 0]) else {
            // A black colour cannot be summed; the type tints per instance.
            intensity += instance_intensity;
            continue;
        };
        if let Some(entry) = cumulative_tints
            .iter_mut()
            .find(|entry| entry.0 == instance.type_index())
        {
            entry.1 = [
                entry.1[0].saturating_add(color[0]),
                entry.1[1].saturating_add(color[1]),
                entry.1[2].saturating_add(color[2]),
            ];
            entry.2 += effect.tint_intensity;
        } else {
            cumulative_tints.push((instance.type_index(), color, effect.tint_intensity));
        }
    }
    for (_, color, intensity_sum) in cumulative_tints {
        word |= rgb565_word(color);
        intensity += (intensity_sum * 1000.0) as i32;
    }
    (word, intensity)
}

/// Phobos `TechnoTypeExt::Tint`: the type's own tint, applied first by
/// `TechnoExt::UpdateTintValues` (`Body.Update.cpp:1326..1330`) before
/// AttachEffect and shield tints. The values stay read while Phobos is off,
/// so the switch gates them here. Read only: no simulation state is written.
fn techno_type_tint(
    entity: &crate::app::presentation::frame::ObjectRecord,
    simulation: &Simulation,
    rules: &RuleSet,
) -> (u16, i32) {
    if !rules.phobos() {
        return (0, 0);
    }
    let Some(tint) = simulation
        .interner()
        .object_type(entity.type_ref(), rules)
        .map(|object| object.phobos_tint)
    else {
        return (0, 0);
    };
    if !tint.enabled() {
        return (0, 0);
    }
    let bucket = viewer_bucket(entity, simulation);
    if !tint.visible_to_houses.contains(bucket) {
        return (0, 0);
    }
    (rgb565_word(tint.color), (tint.intensity * 1000.0) as i32)
}

/// The custom tint `TechnoExt::UpdateTintValues` aggregates from every owner:
/// the TechnoType's own `Tint.*`, AttachEffects, shields, the simulation
/// module's tint for every viewer, then client decorations on this screen
/// (appendices 7.2 and 7.10). Each owner ORs in its RGB565 word and adds its
/// intensity, as one more AttachEffect would.
pub(crate) fn custom_tint(
    entity: &crate::app::presentation::frame::ObjectRecord,
    simulation: &Simulation,
    rules: &RuleSet,
) -> (u16, i32) {
    let base = techno_type_tint(entity, simulation, rules);
    let base = {
        let (effect_word, effect_intensity) = attach_effect_tint(entity, simulation, rules);
        (base.0 | effect_word, base.1 + effect_intensity)
    };
    let base = {
        let (shield_word, shield_intensity) = shield_tint(entity, simulation, rules);
        (base.0 | shield_word, base.1 + shield_intensity)
    };
    let base = with_module_tint(base, entity.module_tint());
    with_module_tint(base, entity.local_look().tint)
}

/// `tint` with a module's tint folded in: its colour's word ORed (black
/// adds nothing) and its intensity added in thousandths, as Phobos scales
/// `Tint.Intensity`.
fn with_module_tint((word, intensity): (u16, i32), module: Option<([u8; 3], f64)>) -> (u16, i32) {
    match module {
        None => (word, intensity),
        Some((color, extra)) => (
            word | rgb565_word(color),
            intensity + (extra * 1000.0) as i32,
        ),
    }
}

/// Selects the native draw hook that orders custom tint and effect intensity.
#[derive(Clone, Copy)]
pub(crate) enum TechnoDraw {
    Shape,
    Voxel,
}

/// TechnoClass's flash and curtain arms on a draw's intensity. The signed
/// flash countdown's bit 1 selects the flash at vt+0x464: TechnoClass
/// `0x0070D190` chooses 2000/500; BuildingClass `0x00456F80` adds/subtracts
/// 500. Both test the incoming intensity against 1500. Original executed
/// draw controls, including their ordering, are in
/// `tools/superweapon_oracle.json` and its metadata sidecar.
/// While time is left on
/// the curtain (`IsIronCurtained @ 0x0041BF40`, vt+0x160), GetEffectTintIntensity
/// (`0x0070E360`) scales it before the blit picks its LightConvert row.
/// UnitClass::DrawVoxelBody (`0x0073BF9C..0x0073BFB8`), TechnoClass::DrawSHP
/// (`0x0070631F..0x00706389`: building bodies, bibs and buildup, SHP
/// vehicles) and TechnoClass::Draw (`0x0070678D..0x007067E2`: voxel
/// aircraft, and a building's voxel turret and barrel) apply it. A draw
/// reads the frame Main_Tick
/// renders under; its render (`0x0055DBBE`) precedes the logic
/// (`0x0055DC9E`) and the increment (`0x0055DE81`), so that is `sim`'s
/// committed `binary_frame`. VERA's compatibility tint, for translucent and
/// effect draws, is linear in the intensity and takes the same ratio.
///
/// DrawSHP and TechnoClass::Draw also enter this arm for a building with an
/// Airstrike manager that targets it. GetEffectTintIntensity
/// applies Iron then Airstrike stages, each with its own cap.
pub(crate) fn techno_effect_light(
    entity: &crate::app::presentation::frame::ObjectRecord,
    tint: [f32; 3],
    light: crate::render::palette_light::PaletteLight,
    sim: &Simulation,
    rules: Option<&RuleSet>,
    draw: TechnoDraw,
) -> ([f32; 3], crate::render::palette_light::PaletteLight) {
    let custom = rules.map_or(0, |rules| custom_tint(entity, sim, rules).1);
    let curtain_extra = curtain_extra_tint(
        rules,
        entity
            .details()
            .invulnerability
            .as_ref()
            .map(|state| state.kind()),
    );
    techno_effect_light_at(
        entity,
        tint,
        light,
        sim.session().binary_frame(),
        entity.place.airstrike_tint_active,
        custom,
        curtain_extra,
        draw,
    )
}

/// `TechnoClass_DrawShapeTemp::DisableTint` (`0x7060D6`, `0x70632E`,
/// `0x706389`): a disguise's SHP body skips the curtain, airstrike and custom
/// intensity stages; the caller also clears its class and custom word. The
/// native flash stage still runs, so it remains here. Only SHP Units and
/// Aircraft enter this context; voxel and Infantry draws keep their own hooks.
pub(crate) fn techno_effect_light_without_tint(
    entity: &crate::app::presentation::frame::ObjectRecord,
    tint: [f32; 3],
    light: crate::render::palette_light::PaletteLight,
    sim: &Simulation,
) -> ([f32; 3], crate::render::palette_light::PaletteLight) {
    effect_light(
        tint,
        light,
        TintLightState {
            building: false,
            custom_before_effects: false,
            flashed: entity.flashed,
            curtain: None,
            curtain_extra: 0,
            airstrike: &entity.details().airstrike_tint,
            airstrike_active: false,
            frame: sim.session().binary_frame(),
            custom_intensity: 0,
        },
    )
}

/// The Unit whose retained deployment animation is `anim`, when Phobos
/// applies vehicle tinting and deployment lighting to the animation instead
/// of ordinary animation lighting. An ordinary owned animation on the same
/// vehicle does not qualify.
pub(crate) fn phobos_deploying_anim_unit<'a>(
    anim: &crate::sim::anim_class::AnimObject,
    frame: &'a crate::app::presentation::frame::PresentationFrame,
    rules: &RuleSet,
) -> Option<&'a crate::app::presentation::frame::ObjectRecord> {
    if !rules.phobos() {
        return None;
    }
    let unit = frame.object(anim.owner_entity()?)?;
    (unit.category().is_unit()
        && unit.details().deployment == Some(anim.stable_id()))
    .then_some(unit)
}

/// `GetDeployingAnimIntensity` (`Hooks.Tint.cpp`): a deployment animation
/// whose type leaves `UseNormalLight` off takes the deploying Unit's cell
/// light, or a Jumpjet's level-plus-cell light, flash, curtain, airstrike and
/// custom intensity instead of the native Anim light. The caller keeps the
/// current light for `UseNormalLight=yes`, where the hook discards custom
/// intensity.
/// Whether active flash, invulnerability curtain, airstrike tint, or
/// deactivation/EMP dimming applies a non-additive intensity transform on this
/// draw. Such draws fall back to the cell's full classic brightness so the CPU
/// transform scales or replaces point-light intensity identically to retail
/// instead of leaving unscaled GPU point-light deltas on top.
pub(crate) fn has_non_additive_effect_light(
    entity: &crate::app::presentation::frame::ObjectRecord,
    sim: &Simulation,
    rules: Option<&RuleSet>,
    disable_tint: bool,
    voxel: bool,
) -> bool {
    if entity.flashed {
        return true;
    }
    let frame = sim.session().binary_frame();
    if !disable_tint {
        let curtained = crate::sim::superweapon::invulnerability::is_invulnerable(
            entity.details().invulnerability.as_ref(),
            frame,
        );
        if curtained {
            return true;
        }
        if entity.category().is_structure()
            && entity.place.airstrike_tint_active
        {
            return true;
        }
    }
    if voxel {
        let is_unit = entity.category().is_unit();
        if entity.offline
            || (is_unit && rules.is_some_and(|r| r.ares()) && entity.emp_remaining() > 0)
        {
            return true;
        }
    }
    false
}

pub(crate) fn unit_deploy_anim_effect_light(
    unit: &crate::app::presentation::frame::ObjectRecord,
    tint: [f32; 3],
    light: crate::render::palette_light::PaletteLight,
    sim: &Simulation,
    lighting: &CellLightGrid,
    cells: Option<&NativeCellQuery<'_>>,
    rules: &RuleSet,
) -> ([f32; 3], crate::render::palette_light::PaletteLight) {
    if !rules.phobos() {
        return (tint, light);
    }
    let frame = sim.session().binary_frame();
    let non_additive = unit.flashed
        || crate::sim::superweapon::invulnerability::is_invulnerable(
            unit.details().invulnerability.as_ref(),
            frame,
        )
        || unit.place.airstrike_tint_active;
    let light = if non_additive {
        light.without_smooth()
    } else {
        light
    };
    let custom = custom_tint(unit, sim, rules).1;
    let intensity = deploying_anim_intensity(unit, sim, lighting, cells, rules, light.is_smooth());
    effect_light(
        tint,
        light.with_brightness(intensity),
        TintLightState {
            building: false,
            custom_before_effects: false,
            flashed: unit.flashed,
            curtain: unit.details().invulnerability.as_ref(),
            curtain_extra: curtain_extra_tint(
                Some(rules),
                unit.details()
                    .invulnerability
                    .as_ref()
                    .map(|state| state.kind()),
            ),
            airstrike: &unit.details().airstrike_tint,
            // Unlike an ordinary non-building draw, the deployment hook calls
            // GetAirstrikeTintIntensity for a marked Unit.
            airstrike_active: unit.place.airstrike_tint_active,
            frame: sim.session().binary_frame(),
            custom_intensity: custom,
        },
    )
}

/// Phobos `GetDeployingAnimIntensity` (`Hooks.Tint.cpp` 47-65): the Unit
/// branch first chooses a Jumpjet's `GetJumpjetIntensity`, otherwise its
/// cell's `Intensity_Normal`. A Jumpjet's level term uses the scenario's
/// active lighting profile; its bridge test is the hook's cell-flag test,
/// not the object's own `OnBridge` flag.
fn deploying_anim_intensity(
    unit: &crate::app::presentation::frame::ObjectRecord,
    sim: &Simulation,
    lighting: &CellLightGrid,
    cells: Option<&NativeCellQuery<'_>>,
    rules: &RuleSet,
    smooth: bool,
) -> i32 {
    if is_jumpjet_locomotor(unit) {
        phobos_jumpjet_level_intensity(
            unit,
            None,
            unit.place.flight_height,
            sim,
            cells,
            rules.general.jumpjet_level_light_multiplier,
        )
        .saturating_add(unit_cell_intensity(unit, lighting, None, smooth))
    } else {
        // `GetDeployingAnimIntensity`'s non-Jumpjet arm reads
        // `pThis->GetCell()->Intensity_Normal`, the Foot's navigation cell
        // (vt+0x1C4), not `GetCoords`'s physical cell. Jumpjets take
        // `GetMapCoords` inside `GetJumpjetIntensity`, so only this arm passes
        // the navigation cell.
        let navigation_cell = unit
            .radar
            .navigation_cell_words
            .map(|(x, y)| (x as u16, y as u16));
        unit_cell_intensity(unit, lighting, navigation_cell, smooth)
    }
}

/// The top scalar of the deployment light's cell: `GetCell()` (navigation)
/// for a non-Jumpjet Unit, or `GetMapCoords()` (physical) for a Jumpjet. A
/// missing navigation capture falls back to the physical `GetCoords` cell; a
/// draw outside the loaded grid keeps the existing compatibility default.
fn unit_cell_intensity(
    unit: &crate::app::presentation::frame::ObjectRecord,
    lighting: &CellLightGrid,
    navigation_cell: Option<(u16, u16)>,
    smooth: bool,
) -> i32 {
    let location = unit.hud.center();
    let physical_cell = (
        crate::util::lepton::lepton_to_cell_packed(location.x) as u16,
        crate::util::lepton::lepton_to_cell_packed(location.y) as u16,
    );
    lighting
        .cell_light_at(navigation_cell.unwrap_or(physical_cell))
        .map_or(1000, |light| {
            if smooth {
                light.base_top_no_lights()
            } else {
                light.top_scalar
            }
        })
}

/// `Hooks.Tint.cpp` 9-18: `ContainsBridge` is `CellFlags::BridgeHead`
/// (`0x100`), `BridgeDir` is `0x800`; the north neighbour is direction 0 and
/// the west neighbour direction 6.
fn phobos_is_on_bridge(
    unit: &crate::app::presentation::frame::ObjectRecord,
    drawn: Option<crate::sim::components::DriveCoord>,
    cells: &NativeCellQuery<'_>,
) -> bool {
    use crate::map::bridge_facts::{BRIDGE_FLAG_DIRECTION_ZERO, BRIDGE_FLAG_STRUCTURAL};
    let location = drawn.unwrap_or(unit.hud.center());
    let own = cells.lookup_world(location.x, location.y);
    let own_flags = cells.flags(own);
    let contains_bridge = own_flags & BRIDGE_FLAG_STRUCTURAL != 0;
    let contains_bridge_dir = own_flags & BRIDGE_FLAG_DIRECTION_ZERO != 0;
    let north = cells.flags(cells.neighbor(own, 0));
    let west = cells.flags(cells.neighbor(own, 6));
    (contains_bridge || contains_bridge_dir || north & BRIDGE_FLAG_STRUCTURAL != 0)
        && (!contains_bridge || west & BRIDGE_FLAG_STRUCTURAL != 0)
}

/// The light BuildingClass::UpdateAnimation gives a building's slot anims
/// whose type has ShouldUseCellDrawer= (`0x00450A47..0x00450A77`): the cell's
/// intensity through the building's arm (`0x00456FB0`: the flash arm, then
/// [`techno_effect_light`]'s) and cut to 16 bits (`0x00450A69`), which AnimClass::
/// DrawIt then draws them at unless their type has UseNormalLight=
/// (`0x004232A3..0x004232C5`). The update runs in the logic before the draw,
/// at the frame before `sim`'s committed one, and ahead of the frame's
/// UpdateIronTint (BuildingClass::Update `0x0043FE22`, TechnoClass::AI
/// `0x0043FE56`).
///
pub(crate) fn building_anim_light(
    building: &crate::app::presentation::frame::ObjectRecord,
    tint: [f32; 3],
    light: crate::render::palette_light::PaletteLight,
    grid: &CellLightGrid,
    sim: &Simulation,
    rules: Option<&RuleSet>,
) -> ([f32; 3], crate::render::palette_light::PaletteLight) {
    let (frame, flashed, curtain, airstrike, airstrike_active) =
        if let Some(sample) = building.building_art.tint_sample() {
            (
                sample.frame(),
                sample.flashed(),
                sample.invulnerability(),
                sample.airstrike(),
                sample.airstrike_active(),
            )
        } else {
            (
                sim.session().binary_frame().wrapping_sub(1),
                building.flashed,
                building.details().invulnerability.as_ref(),
                &building.details().airstrike_tint,
                building.place.airstrike_tint_active,
            )
        };
    // A flash or tint must transform the lamp contribution too. Use the
    // slot's own saved frame, which can differ from the current body.
    let light = if light.is_smooth()
        && (flashed
            || airstrike_active
            || crate::sim::superweapon::invulnerability::is_invulnerable(curtain, frame))
    {
        let cell = (building.position.rx(), building.position.ry());
        let brightness = grid.cell_light_at(cell).map_or(light.brightness(), |cell| {
            let extra = light.brightness().wrapping_sub(cell.base_top_no_lights());
            cell.top_scalar.wrapping_add(extra)
        });
        light.without_smooth().with_brightness(brightness)
    } else {
        light
    };
    let (tint, light) = effect_light(
        tint,
        light,
        TintLightState {
            building: true,
            custom_before_effects: false,
            flashed,
            curtain,
            curtain_extra: curtain_extra_tint(rules, curtain.map(|state| state.kind())),
            airstrike,
            airstrike_active,
            frame,
            custom_intensity: rules.map_or(0, |rules| custom_tint(building, sim, rules).1),
        },
    );
    if light.is_smooth() {
        (tint, light)
    } else {
        (tint, light.with_brightness(light.brightness() & 0xFFFF))
    }
}

fn techno_effect_light_at(
    entity: &crate::app::presentation::frame::ObjectRecord,
    tint: [f32; 3],
    light: crate::render::palette_light::PaletteLight,
    frame: u32,
    airstrike_active: bool,
    custom_intensity: i32,
    curtain_extra: i32,
    draw: TechnoDraw,
) -> ([f32; 3], crate::render::palette_light::PaletteLight) {
    effect_light(
        tint,
        light,
        TintLightState {
            building: entity.category().is_structure(),
            custom_before_effects: matches!(draw, TechnoDraw::Voxel)
                && !entity.category().is_unit(),
            flashed: entity.flashed,
            curtain: entity.details().invulnerability.as_ref(),
            curtain_extra,
            airstrike: &entity.details().airstrike_tint,
            // Native `UpdateAirstrikeTint` advances only a Structure; a marked
            // non-building target keeps its colour word but no tint stage.
            airstrike_active: airstrike_active
                && entity.category().is_structure(),
            frame,
            custom_intensity,
        },
    )
}

/// Phobos `TechnoClass_InvulnerabilityIntensity_Adjust` (`0x70E475`): after
/// the native clamp, a curtained object adds its curtain kind's configured
/// `ExtraTintIntensity` × 1000 (truncated toward zero).
fn curtain_extra_tint(
    rules: Option<&RuleSet>,
    kind: Option<crate::sim::superweapon::invulnerability::InvulnKind>,
) -> i32 {
    if let (Some(rules), Some(kind)) = (rules, kind) {
        if rules.phobos() {
            let globals = rules.invulnerability_globals();
            let extra = match kind {
                crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain => {
                    globals.iron_curtain_extra_tint
                }
                crate::sim::superweapon::invulnerability::InvulnKind::ForceShield => {
                    globals.force_shield_extra_tint
                }
            };
            return (extra * 1000.0) as i32;
        }
    }
    let _ = (rules, kind);
    0
}

struct TintLightState<'a> {
    building: bool,
    /// TechnoClass_DrawVoxel_TintColor (0x706786) adds custom intensity
    /// before curtain/airstrike for aircraft and building voxel guns. Unit
    /// composites and SHP draws add it after those effects.
    /// https://github.com/Phobos-developers/Phobos/blob/b90ab4bcba3f4b0b8ce74d2119ac0d561eaccc8f/src/Ext/Techno/Hooks.Tint.cpp#L252-L280
    custom_before_effects: bool,
    flashed: bool,
    curtain: Option<&'a crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    /// Phobos `ExtraTintIntensity` × 1000 added to the curtain's clamp.
    curtain_extra: i32,
    airstrike: &'a crate::sim::superweapon::airstrike_tint::AirstrikeTintState,
    airstrike_active: bool,
    frame: u32,
    custom_intensity: i32,
}

fn effect_light(
    tint: [f32; 3],
    light: crate::render::palette_light::PaletteLight,
    state: TintLightState<'_>,
) -> ([f32; 3], crate::render::palette_light::PaletteLight) {
    let intensity = light.brightness();
    let flashed = if !state.flashed {
        intensity
    } else if state.building {
        if intensity <= 1500 {
            intensity.wrapping_add(500)
        } else {
            intensity.wrapping_sub(500)
        }
    } else if intensity <= 1500 {
        2000
    } else {
        500
    };
    let flashed = if state.custom_before_effects {
        flashed.wrapping_add(state.custom_intensity)
    } else {
        flashed
    };
    let curtained =
        crate::sim::superweapon::invulnerability::is_invulnerable(state.curtain, state.frame);
    let tinted = if curtained || state.airstrike_active {
        let curtain_tint = curtained || (state.building && state.airstrike_active);
        let iron = if curtain_tint {
            state.curtain.map_or(flashed, |curtain| {
                curtain
                    .effect_tint_intensity(flashed, state.frame as i32)
                    .wrapping_add(state.curtain_extra)
            })
        } else {
            // A spent curtain keeps its `InvulnerabilityState` only until the
            // next cleanup. A building's draw still reads its curtain phase
            // with an airstrike tint (`draw_curtain_arm`), but a unit's and
            // aircraft's arms do not, so those must not inherit the extra.
            flashed
        };
        state
            .airstrike
            .effect_tint_intensity(iron, state.frame as i32)
    } else {
        flashed
    };
    let tinted = if state.custom_before_effects {
        tinted
    } else {
        tinted.wrapping_add(state.custom_intensity)
    };
    with_intensity(tint, light, tinted)
}

/// UnitClass::DrawVoxelBody73BF9C..73C15F after its shared flash/curtain
/// intensity: OR IronCurtainColor while IsIronCurtained41BF40, then
/// BerserkColor while Techno+298 is active, into the caller's colour word.
/// Composite73C1A5 passes that word to the existing packed blitter owner.
/// A deactivated Unit (+1C8) then halves intensity, signed toward zero.
/// When Ares plays, it replaces that halving (hook73C143 -> UnitClass_DrawVXL_Deactivated
/// 1004CEA0) for Units: under EMP `[AudioVisual]DeactivateDimEMP`, else when
/// deactivated DeactivateDimOperator without its operator, otherwise
/// DeactivateDimPowered; the CRT ftol100772B0 truncates the product.
///
/// Phobos replaces the Unit colour arm through UnitClass_DrawAsVoxel_Tint
/// (73BF95 -> 73C141) with `GetTintColor(pThis, true, true, true)`. The voxel
/// builder also draws Aircraft through Techno::Draw70678D; Phobos
/// TechnoClass_DrawVoxel_TintColor (706786 -> 7067E4) gives that arm the
/// curtain and airstrike words without berserk, while Units return to the
/// earlier hook. Stock retains the Unit-only class arms.
/// Original controls: superweapon_oracle.json::curtain_draw_arm and
/// berserk_color.json::mtnk (physical stock Image-resolved GTNK/DarkRed).
/// No simulation state, timer, RNG or detach is written here.
pub(crate) fn unit_voxel_effect_light(
    entity: &crate::app::presentation::frame::ObjectRecord,
    tint: [f32; 3],
    light: crate::render::palette_light::PaletteLight,
    rules: Option<&RuleSet>,
    sim: &Simulation,
    frame: u32,
) -> ([f32; 3], crate::render::palette_light::PaletteLight) {
    let mut light = light;
    let category = entity.category();
    if category.is_unit()
        || category.is_aircraft()
    {
        // Unit73BF95 and Aircraft706786 OR the custom shield tint into the
        // class word after their curtain/berserk arms. Phobos turns those arms
        // into `GetTintColor`: Unit admits berserk, Aircraft does not; the
        // stock Unit arm keeps the native IronCurtainColor word.
        let word = rules.map_or(0, |rules| {
            let custom = custom_tint(entity, sim, rules).0;
            if rules.phobos() {
                phobos_techno_colour_word(
                    entity,
                    rules,
                    category.is_unit(),
                    false,
                    frame,
                ) | custom
            } else {
                let class = if category.is_unit() {
                    let curtain = if crate::sim::superweapon::invulnerability::is_invulnerable(
                        entity.details().invulnerability.as_ref(),
                        frame,
                    ) {
                        rules
                            .color_add
                            .rgb565_word(rules.general.iron_curtain_color)
                    } else {
                        0
                    };
                    let berserk = if entity.berserk {
                        rules.color_add.rgb565_word(rules.general.berserk_color)
                    } else {
                        0
                    };
                    curtain | berserk
                } else {
                    0
                };
                class | custom | airstrike_colour_word(entity, rules)
            }
        });
        light = light.with_colour_word(light.colour_word() | word);
    }
    if category.is_unit()
        && rules.is_some_and(|rules| rules.ares())
    {
        use crate::rules::ares_cloak_power::DeactivateDim;
        let kind = if entity.emp_remaining() > 0 {
            DeactivateDim::Emp
        } else if !entity.offline {
            return (tint, light);
        } else if rules.is_some() && !entity.place.ares_operated {
            DeactivateDim::Operator
        } else {
            DeactivateDim::Powered
        };
        let factor = rules.map_or_else(
            || {
                crate::rules::ares_cloak_power::CloakPowerGlobalRules::default()
                    .deactivate_dim(kind)
            },
            |rules| rules.ares_cloak_power().deactivate_dim(kind),
        );
        let product = f64::from(light.brightness()) * factor;
        let intensity = if product.is_finite() && product.abs() < 2_147_483_648.0 {
            product.trunc() as i32
        } else {
            i32::MIN
        };
        return with_intensity(tint, light, intensity);
    }
    if entity.offline {
        with_intensity(tint, light, light.brightness() / 2)
    } else {
        (tint, light)
    }
}

/// `light` at `intensity`, with `tint` scaled by the same ratio.
fn with_intensity(
    tint: [f32; 3],
    light: crate::render::palette_light::PaletteLight,
    intensity: i32,
) -> ([f32; 3], crate::render::palette_light::PaletteLight) {
    let current = light.brightness();
    let ratio = if current == 0 {
        1.0
    } else {
        intensity as f32 / current as f32
    };
    (
        tint.map(|channel| channel * ratio),
        light.with_brightness(intensity),
    )
}

/// The curtain state a draw reads at `frame`.
fn active_curtain_at<'a>(
    entity: &'a crate::app::presentation::frame::ObjectRecord,
    frame: u32,
) -> Option<&'a crate::sim::superweapon::invulnerability::InvulnerabilityState> {
    entity.details().invulnerability.as_ref().filter(|curtain| {
        crate::sim::superweapon::invulnerability::is_invulnerable(Some(curtain), frame)
    })
}

/// The curtain state a draw reads at `sim`'s committed frame.
fn active_curtain<'a>(
    entity: &'a crate::app::presentation::frame::ObjectRecord,
    sim: &Simulation,
) -> Option<&'a crate::sim::superweapon::invulnerability::InvulnerabilityState> {
    active_curtain_at(entity, sim.session().binary_frame())
}

/// Phobos `TechnoExt::GetTintColor` for a non-building Techno: the active
/// Force Shield or Iron Curtain word selected by `ForceShielded`, then the
/// strike owner's `TintColorAirstrike`, then the berserk word when the caller
/// admits it. Infantry (`0x518FC8`) and SHP Unit draws (`0x706389`) admit
/// berserk; SHP Aircraft (`0x706389`) does not. The voxel Unit hook
/// (`0x73BF95`) admits it; the voxel Aircraft hook (`0x706786`) does not.
fn phobos_techno_colour_word(
    entity: &crate::app::presentation::frame::ObjectRecord,
    rules: &RuleSet,
    allow_berserk: bool,
    shrouded: bool,
    frame: u32,
) -> u16 {
    if shrouded {
        return 0;
    }
    let use_8bit_rgb = rules.general.color_add_use_8bit_rgb;
    let curtain_word = active_curtain_at(entity, frame).map_or(0, |curtain| {
        use crate::sim::superweapon::invulnerability::InvulnKind;
        let index = match curtain.kind() {
            InvulnKind::ForceShield => rules.general.force_shield_color,
            InvulnKind::IronCurtain => rules.general.iron_curtain_color,
        };
        rules.color_add.phobos_word(index, use_8bit_rgb)
    });
    let berserk_word = if allow_berserk && entity.berserk {
        rules
            .color_add
            .phobos_word(rules.general.berserk_color, use_8bit_rgb)
    } else {
        0
    };
    curtain_word | airstrike_colour_word(entity, rules) | berserk_word
}

/// The caller colour word for SHP bodies and a building's attached draws.
/// Stock InfantryClass::DrawIt (`0x00518FBC..0x005190DE`) selects BerserkColor
/// while Techno+298 is active, packs the retained ColorAdd entry through
/// `0x00519008..0x0051907E`, and clears it when Cell487950 is shrouded.
/// Original raw/RLE GI controls: procedural_drawing_oracle/infantry_berserk_body.json.
/// Stock SHP vehicles pass no word (`0x0073CE3E`, `0x0073CE7D`).
/// With Phobos on, `InfantryClass_Draw_TintColor` (`0x518FC8`) and
/// `TechnoClass_DrawObject_TintColor` (`0x706389`) instead take
/// [`phobos_techno_colour_word`]; Infantry and SHP Units admit berserk, SHP
/// Aircraft do not.
///
/// A building's draws hand their blits the word that
/// BuildingClass_DrawBody (`0x0043D386..0x0043D544`), BuildingClass::Draw
/// (`0x0043DC1C..0x0043DDF1`) and AnimClass::DrawIt for the building at a
/// slot anim's cell (`0x004233EE..0x00423630`) compute it. Without Phobos the
/// native word is the `ForceShieldColor=` `[ColorAdd]` entry while time is
/// left on a Force Shield (`IsIronCurtained`, and IronCurtain's byte `+0x1C4`
/// at 1); an Iron Curtain contributes no colour word. The Phobos hooks
/// (`BuildingClass_Draw_TintColor`, `0x0043D386`;
/// `BuildingClass_Draw2_TintColor`, `0x0043DC1C`; `AnimClass_Draw_TintColor`,
/// `0x00423420`) instead call `TechnoExt::GetTintColor` on the building with
/// `true, true, false`, ORing the Force Shield or Iron Curtain word selected
/// by `ForceShielded`, then the strike owner's `TintColorAirstrike`, then
/// `GetCustomTintColor`. Neither effect colours a
/// shrouded cell the draw tests (`0x00487950`; `shrouded`, asked only of a
/// shielded building). Which blits OR it into their pixels is the blitter's
/// ([`crate::render::tactical_draw_plan::BlitPolicy::ors_colour_word`]).
///
/// Any nonnull Structure Airstrike pointer (`+0x294`) ORs LaserTargetColor too,
/// independently of its manager target and of the Force Shield colour. Phobos
/// extends that word to every marked Techno through `GetTintColor`; a
/// non-building target has no `+0x294` link, so the frame reads its serialized
/// `AirstrikeTargetingMe` owner directly.
/// The active `PaintballState` look of an object, when its host is alive, not
/// berserk and not under an active Iron Curtain/Force Shield.
fn paintball_look<'a>(
    entity: &'a crate::app::presentation::frame::ObjectRecord,
    sim: &Simulation,
) -> Option<&'a crate::sim::kratos_attach_effect::KratosAePaintballLook> {
    let look = entity.details().paintball.as_ref()?;
    if entity.berserk
        || crate::sim::superweapon::invulnerability::is_invulnerable(
            entity.details().invulnerability.as_ref(),
            sim.session().binary_frame(),
        )
    {
        return None;
    }
    Some(look)
}

/// `TechnoStatus::DrawSHP_Paintball`/`DrawVXL_Paintball` colour override:
/// while active and not berserk/iron-curtained, `Paintball` replaces the
/// draw's RGB565 word with `Color2`. `IsHouseColor` resolves `pAEHouse` first
/// and the host owner second through `HouseClass::LaserColor`, the same
/// mapping as `house_laser_rgb` (`House+0x56FC`).
pub(crate) fn paintball_colour_word(
    entity: &crate::app::presentation::frame::ObjectRecord,
    sim: &Simulation,
    rules: &RuleSet,
    house_colors: Option<&crate::map::houses::HouseColorMap>,
) -> Option<u16> {
    let look = paintball_look(entity, sim)?;
    if !look.change_color {
        return None;
    }
    if !look.is_house_color {
        return Some(look.color_rgb565);
    }
    Some(look.house_color_rgb565(Some(entity.owner()), |house| {
        let name = sim.interner().resolve(house);
        if !sim.session().uses_campaign_world()
            && (name.eq_ignore_ascii_case("Neutral") || name.eq_ignore_ascii_case("Special"))
        {
            return [0xFF; 3];
        }
        let index = house_colors
            .and_then(|colors| {
                colors.get(name).copied().or_else(|| {
                    colors
                        .iter()
                        .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
                        .map(|(_, &color)| color)
                })
            })
            .unwrap_or(crate::rules::house_colors::NO_REMAP);
        crate::render::palette_light::house_laser_rgb(&rules.house_color_ramps, index)
    }))
}

/// `GetBright(bright, Multiplier)` (`CastEx.h:131..147`): multiply the
/// drawing's brightness scalar by `Paintball.BrightMultiplier`, clamped to
/// 0..2000 and truncated.
pub(crate) fn paintball_brightness_multiplier(
    entity: &crate::app::presentation::frame::ObjectRecord,
    sim: &Simulation,
) -> Option<f32> {
    let look = paintball_look(entity, sim)?;
    (look.change_bright && look.bright_multiplier != 1.0).then_some(look.bright_multiplier)
}

/// Applies Paintball's colour word override and brightness multiplier to a
/// finished SHP/VXL palette light.
pub(crate) fn apply_paintball_light(
    entity: &crate::app::presentation::frame::ObjectRecord,
    sim: &Simulation,
    rules: &RuleSet,
    house_colors: Option<&crate::map::houses::HouseColorMap>,
    mut light: crate::render::palette_light::PaletteLight,
) -> crate::render::palette_light::PaletteLight {
    if let Some(word) = paintball_colour_word(entity, sim, rules, house_colors) {
        light = light.with_colour_word(word);
    }
    if let Some(multiplier) = paintball_brightness_multiplier(entity, sim) {
        let scaled =
            (f64::from(light.brightness()) * f64::from(multiplier)).clamp(0.0, 2000.0) as i32;
        light = light.with_brightness(scaled);
    }
    light
}

pub(crate) fn shp_colour_word(
    entity: &crate::app::presentation::frame::ObjectRecord,
    sim: &Simulation,
    rules: &RuleSet,
    shrouded: impl FnOnce() -> bool,
) -> u16 {
    // The Phobos hooks return to the native draw before its shroud clear:
    // Building 0x43D539->0x43D542, Infantry 0x5190D1->0x5190DA and SHP
    // Techno 0x7063D7->0x7063E0 each zero the whole colour word afterwards.
    // A shrouded draw therefore keeps neither the class word nor any shield,
    // AttachEffect or module tint the hooks ORed in.
    let shrouded = shrouded();
    if shrouded {
        return 0;
    }
    let custom_word = custom_tint(entity, sim, rules).0;
    let airstrike_word = airstrike_colour_word(entity, rules);
    match entity.category() {
        crate::map::entities::EntityCategory::Infantry => {
            let class_word = if rules.phobos() {
                phobos_techno_colour_word(
                    entity,
                    rules,
                    true,
                    shrouded,
                    sim.session().binary_frame(),
                )
            } else {
                let berserk = if entity.berserk {
                    rules.color_add.rgb565_word(rules.general.berserk_color)
                } else {
                    0
                };
                berserk | airstrike_word
            };
            return class_word | custom_word;
        }
        crate::map::entities::EntityCategory::Structure => {}
        _ => {
            let class_word = if rules.phobos() {
                phobos_techno_colour_word(
                    entity,
                    rules,
                    entity.category().is_unit(),
                    shrouded,
                    sim.session().binary_frame(),
                )
            } else {
                airstrike_word
            };
            return class_word | custom_word;
        }
    }
    let curtain = active_curtain(entity, sim);
    let force_shielded = curtain.is_some_and(|curtain| {
        curtain.kind() == crate::sim::superweapon::invulnerability::InvulnKind::ForceShield
    });
    let marked = entity.place.airstrike_tint_active;
    // Native reads only ForceShieldColor into this word; Phobos's hook also
    // reads IronCurtainColor for an Iron Curtain that is still active.
    let iron_curtained = rules.phobos()
        && curtain.is_some_and(|curtain| {
            curtain.kind() == crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain
        });
    if !(force_shielded || iron_curtained || marked) {
        return custom_word;
    }
    let curtain_word = if rules.phobos() {
        curtain.map_or(0, |curtain| {
            use crate::sim::superweapon::invulnerability::InvulnKind;
            let index = match curtain.kind() {
                InvulnKind::ForceShield => rules.general.force_shield_color,
                InvulnKind::IronCurtain => rules.general.iron_curtain_color,
            };
            rules
                .color_add
                .phobos_word(index, rules.general.color_add_use_8bit_rgb)
        })
    } else {
        if force_shielded {
            rules
                .color_add
                .rgb565_word(rules.general.force_shield_color)
        } else {
            0
        }
    };
    curtain_word | airstrike_word | custom_word
}

/// Phobos `TechnoExt::GetTintColor`'s airstrike colour word for a marked
/// Techno. A Structure reads the native `+0x294` marker; a non-building target
/// takes its single stored `AirstrikeTargetingMe` owner from
/// [`ObjectRecord::place`].
fn airstrike_colour_word(
    entity: &crate::app::presentation::frame::ObjectRecord,
    rules: &RuleSet,
) -> u16 {
    if !entity.place.airstrike_tint_active {
        return 0;
    }
    if rules.phobos() {
        rules.color_add.phobos_word(
            entity.place.airstrike_laser_target_color,
            rules.general.color_add_use_8bit_rgb,
        )
    } else {
        rules
            .color_add
            .rgb565_word(rules.general.laser_target_color)
    }
}

use crate::sim::light_sources::{LightingEvent, PaletteUpdate};
use crate::sim::radiation::RadSiteId;
use crate::sim::scenario_session::ScenarioLightingState;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone)]
pub struct MatchLighting {
    grid: CellLightGrid,
    config: LightingConfig,
    /// Replica of the simulation's building light sources
    /// (`LightingSources::buildings`) as last applied to `grid`. The frame's
    /// lighting events update it in native order ([`Self::apply_events`]);
    /// [`Self::install`] and [`Self::refresh`] re-derive it from the simulation
    /// and relight only what differs.
    buildings: BTreeMap<u64, PointLight>,
    /// Replica of the simulation's radiation light sites, kept like `buildings`
    /// but keyed by site identity: Phobos can hold several sites on one center.
    radiation: BTreeMap<RadSiteId, PointLight>,
    profile: CellRelightProfile,
    /// The scenario lighting state (`ScenarioSession::lighting`) as the last
    /// global relight or [`Self::refresh`] applied it. Writes that refresh no
    /// cell ([`Self::after_pass`]) leave it behind the simulation's.
    scenario: Option<ScenarioLightingState>,
    detail_level: u32,
    /// Free Anim+FC copies, independent of cell refreshes and depth+100.
    /// Sparse: absent means constructor421F06's1000. Building slots retain
    /// their existing BuildingTintSample owner and do not populate this map.
    /// No value is fed back to simulation decisions, Hash or RNG.
    anim_intensities: BTreeMap<u64, i32>,
    /// Cell+11B at its ordered write boundary. A height store alone never
    /// refreshes the retained Cell scalars or an earlier Anim+FC copy.
    heights: BTreeMap<(u16, u16), u8>,
    global_cells: Vec<(u16, u16)>,
    dimensions: [u16; 2],
    /// ColorScheme normal RGB survives a same-theater user load and menu
    /// return; fresh installs and a different Init_Theater recreate it.
    theater: Option<String>,
    /// Monotonic revision bumped whenever active point-light sources or
    /// detail-level visibility change, letting the smooth lightmap skip steady
    /// frames cleanly.
    source_revision: u64,
}

impl Default for MatchLighting {
    fn default() -> Self {
        Self {
            grid: CellLightGrid::new(),
            config: LightingConfig::default(),
            buildings: BTreeMap::new(),
            radiation: BTreeMap::new(),
            profile: lighting::normal_profile_units(&LightingConfig::default()).into(),
            scenario: None,
            detail_level: 2,
            anim_intensities: BTreeMap::new(),
            heights: BTreeMap::new(),
            global_cells: Vec::new(),
            dimensions: [0; 2],
            theater: None,
            source_revision: 0,
        }
    }
}

impl MatchLighting {
    pub fn saved_config(&self) -> &LightingConfig {
        &self.config
    }

    pub fn grid(&self) -> &CellLightGrid {
        &self.grid
    }

    /// Ambient light still uses the world shader on maps without point lights.
    /// A single empty cell is enough until a lamp or radiation site appears.
    pub fn lightmap_dimensions(&self) -> [u16; 2] {
        if self.buildings.is_empty() && self.radiation.is_empty() {
            [1, 1]
        } else {
            self.dimensions
        }
    }

    pub fn source_revision(&self) -> u64 {
        self.source_revision
    }

    /// Active point-light sources matching the current detail level (buildings
    /// when `detail_level >= 2`, plus all active radiation sites).
    pub fn active_point_lights(&self) -> impl Iterator<Item = &PointLight> {
        let include_buildings = self.detail_level >= 2;
        self.buildings
            .values()
            .filter(move |_| include_buildings)
            .chain(self.radiation.values())
    }

    /// Unquantized scenario normal RGB in `1.0 == 1000` scale.
    pub fn scenario_rgb_f32(&self) -> [f32; 3] {
        [
            self.profile.units.red_percent as f32 / 100.0,
            self.profile.units.green_percent as f32 / 100.0,
            self.profile.units.blue_percent as f32 / 100.0,
        ]
    }

    /// Active ColorScheme RGB in `1.0 == 1000` scale.
    pub fn scheme_rgb_f32(&self) -> [f32; 3] {
        let rgb = self.grid.color_scheme_rgb();
        [
            rgb[0] as f32 / 1000.0,
            rgb[1] as f32 / 1000.0,
            rgb[2] as f32 / 1000.0,
        ]
    }

    /// Whether a global alternate palette or global normal retint overrides
    /// per-cell point-light hues.
    pub fn smooth_override_active(&self) -> bool {
        self.grid.smooth_override_active()
    }

    pub fn anim_intensities(&self) -> &BTreeMap<u64, i32> {
        &self.anim_intensities
    }

    pub fn restore_anim_intensities(&mut self, saved: Vec<(u64, i32)>) {
        self.anim_intensities = saved.into_iter().collect();
    }

    /// The actual pre-Logic save boundary can follow ingress producers but
    /// precede ordinary event publication. Replay that pending prefix into a
    /// temporary copy of this owner, leaving live state and the queue alone.
    /// AnimSave4253B0 -> AbstractSave410320 retains FC in the raw object.
    pub fn saved_at(mut self, sim: &Simulation) -> (lighting::SavedCellLighting, Vec<(u64, i32)>) {
        if let Some(terrain) = sim.resolved_terrain() {
            self.apply_events(terrain, sim.lighting_sources().pending());
        }
        let cells = self.grid.saved_local_lighting();
        let anims = self
            .anim_intensities
            .into_iter()
            .filter(|(id, _)| sim.anim(*id).is_some())
            .collect();
        (cells, anims)
    }

    pub fn install(
        &mut self,
        mut grid: CellLightGrid,
        config: LightingConfig,
        detail_level: u32,
        live: Option<(&ResolvedTerrainGrid, &Simulation)>,
        initial_events: Option<&[LightingEvent]>,
    ) {
        let saved = grid.take_saved_local_lighting();
        let next_revision = self.source_revision.wrapping_add(1);
        *self = Self {
            grid,
            config,
            detail_level: detail_level.min(2),
            source_revision: next_revision,
            ..Self::default()
        };
        self.profile = lighting::normal_profile_units(&self.config).into();
        if let Some((terrain, sim)) = live {
            self.theater = Some(sim.session().theater().to_owned());
            let mut view = derive_lighting_view(&self.config, Some(sim), detail_level);
            if initial_events.is_some() {
                // Fresh Fill starts with the installed normal profile before
                // authored overlays and later building source creation. Seed
                // no final sources ahead of their ordered events.
                view.point_lights.clear();
            }
            self.grid = build_lighting_grid_from_view(terrain, &view);
            self.profile = view.profile;
            self.scenario = Some(*sim.session().lighting());
            self.heights = terrain.heights().collect();
            self.dimensions = [terrain.width(), terrain.height()];
            self.global_cells = sim.map_size_diamond().map_or_else(
                || self.heights.keys().copied().collect(),
                |(width, _)| lighting::native_lighting_cells(terrain, width).collect(),
            );
            if let Some(events) = initial_events {
                self.apply_events(terrain, events);
                self.refresh(terrain, sim, detail_level);
            } else {
                (self.buildings, self.radiation) = source_maps(sim);
            }
        }
        if let Some((saved, normal_rgb)) = saved {
            self.grid.apply_saved_local_lighting(&saved);
            self.grid.restore_color_scheme_normal_rgb(normal_rgb);
            // Load685120 ->53AB50 ->53C280 ->4AE4C0 refreshes only the
            // native iterator, using retained104/108. FC has its existing
            // envelope/commit owner; noniterated Cell10A stays saved.
            self.grid.refresh_retained_scalars(
                self.global_cells
                    .iter()
                    .filter_map(|cell| self.heights.get(cell).map(|height| (*cell, *height))),
                self.profile.units,
            );
        }
    }

    /// Light `sim`, another frame of the installed match, from its own state.
    pub fn follow_replaced_world(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        sim: &Simulation,
        detail_level: u32,
    ) {
        let config = self.config.clone();
        let live = Some((terrain, sim));
        self.install(CellLightGrid::new(), config, detail_level, live, None);
    }

    /// Replay native source/global ordering before a draw. Source changes can
    /// coalesce only between global operations or retained Anim reads; their dirty-area union
    /// survives even if the source registry returns to identical final values.
    pub fn apply_events(&mut self, terrain: &ResolvedTerrainGrid, events: &[LightingEvent]) {
        let mut dirty = BTreeSet::new();
        let mut rad_sites: Vec<(RadSiteId, (u16, u16))> = Vec::new();
        for event in events {
            match event {
                LightingEvent::RetainAnimIntensity { anim, cell } => {
                    self.commit_source_cells(terrain, &mut dirty);
                    // Original OverlayMark5FD1ED/Paradrop5F5B29 use MOVSX
                    // word. A dummy/missing cell keeps ctor47BC9F's1000;
                    // its separate unmodeled Recalc history remains open.
                    let intensity = cell
                        .and_then(|cell| self.grid.cell_light_at(cell))
                        .map_or(1000, |light| i32::from(light.top_scalar as i16));
                    self.anim_intensities.insert(*anim, intensity);
                }
                LightingEvent::Building { id, source } => {
                    let old = match source {
                        Some(source) => self.buildings.insert(*id, source.clone()),
                        None => self.buildings.remove(id),
                    };
                    self.source_revision = self.source_revision.wrapping_add(1);
                    self.queue_area(old.as_ref(), self.detail_level, &mut dirty);
                    self.queue_area(source.as_ref(), self.detail_level, &mut dirty);
                }
                LightingEvent::Radiation {
                    site,
                    center,
                    source,
                } => {
                    let old = match source {
                        Some(source) => self.radiation.insert(*site, source.clone()),
                        None => self.radiation.remove(site),
                    };
                    self.source_revision = self.source_revision.wrapping_add(1);
                    self.queue_area(old.as_ref(), 2, &mut dirty);
                    self.queue_area(source.as_ref(), 2, &mut dirty);
                    rad_sites.push((*site, *center));
                }
                LightingEvent::CellLevels { cells } => {
                    self.commit_source_cells(terrain, &mut dirty);
                    for &(cell, level) in cells {
                        if let Some(height) = self.heights.get_mut(&cell) {
                            *height = level;
                        }
                    }
                }
                LightingEvent::Global {
                    state,
                    cell_profile,
                    palette,
                    constructor_rgb,
                } => {
                    self.commit_source_cells(terrain, &mut dirty);
                    self.profile = scenario_profile(state, *cell_profile);
                    match palette {
                        PaletteUpdate::Preserve => {}
                        PaletteUpdate::RestoreNormal => self.grid.set_alternate_rgb(None),
                        PaletteUpdate::Normal(rgb) => self.grid.retint_normal_rgb(*rgb),
                        PaletteUpdate::Alternate(rgb) => self.grid.set_alternate_rgb(Some(*rgb)),
                    }
                    //53AD00 updates Converts before4AE4C0 refreshes Cells.
                    self.grid.refresh_retained_scalars(
                        self.global_cells.iter().filter_map(|cell| {
                            self.heights.get(cell).map(|height| (*cell, *height))
                        }),
                        self.profile.units,
                    );
                    self.grid.set_constructor_alternate_rgb(*constructor_rgb);
                    self.scenario = Some(*state);
                }
                LightingEvent::RelightProfile {
                    cell_profile,
                    constructor_rgb,
                } => {
                    self.commit_source_cells(terrain, &mut dirty);
                    if let Some(state) = &self.scenario {
                        self.profile = scenario_profile(state, *cell_profile);
                    }
                    self.grid.set_constructor_alternate_rgb(*constructor_rgb);
                }
            }
        }
        self.commit_source_cells(terrain, &mut dirty);
        // A radiation site's light is the only app input a mod's type can
        // recolor, so report what the grid actually holds once the frame's
        // area is committed.
        for (site, center) in rad_sites {
            let source = self.radiation.get(&site);
            log::debug!(
                "lighting radiation {:?} at {:?}: source={:?} cell={:?}",
                site,
                center,
                source.map(|source| (source.tint, source.intensity)),
                self.grid.tint_at(center),
            );
        }
    }

    fn commit_source_cells(
        &mut self,
        _terrain: &ResolvedTerrainGrid,
        dirty: &mut BTreeSet<(u16, u16)>,
    ) {
        if dirty.is_empty() {
            return;
        }
        let heights = std::mem::take(dirty)
            .into_iter()
            .filter_map(|cell| self.heights.get(&cell).map(|height| (cell, *height)));
        let sources = self
            .buildings
            .values()
            .filter(|_| self.detail_level >= 2)
            .chain(self.radiation.values())
            .cloned()
            .collect();
        // Active retail wrappers pass mode0 to554AF0. Reuse the sampling
        // primitive, but finish every affected cell now: no app-frame budget.
        let mut update = lighting::DeferredCellLightRefresh::new_with_profile(
            heights,
            self.profile,
            self.detail_level,
            sources,
        );
        update.gather_all();
        assert!(update.commit_into(&mut self.grid));
    }

    /// A pass's work after its frame's ordered events ([`Self::apply_events`]),
    /// which alone relight cells: retire disposed anims' copies and follow
    /// the detail option. A scenario write that refreshes no cell natively
    /// (Execute71/72 at `0x006DF250`/`0x006DF271`, Execute73 at
    /// `0x006DF292`, the nuke flash going off at `0x0053A738`) publishes no
    /// event, so cells keep the scalars their last relight gave them.
    pub(crate) fn after_pass(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        sim: &Simulation,
        detail_level: u32,
    ) {
        self.retire_disposed_anims(sim);
        self.set_detail_level(terrain, sim, detail_level);
    }

    /// Install, load and tool/fixture mutations: re-derive the sources and
    /// the scenario lighting from the simulation, relight what differs, then
    /// follow the detail option. Match frames never call this
    /// ([`Self::after_pass`]).
    pub fn refresh(&mut self, terrain: &ResolvedTerrainGrid, sim: &Simulation, detail_level: u32) {
        self.retire_disposed_anims(sim);
        let (buildings, radiation) = source_maps(sim);
        let mut events = Vec::new();
        for id in self
            .buildings
            .keys()
            .chain(buildings.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            if self.buildings.get(&id) != buildings.get(&id) {
                events.push(LightingEvent::Building {
                    id,
                    source: buildings.get(&id).cloned(),
                });
            }
        }
        for site in self
            .radiation
            .keys()
            .chain(radiation.keys())
            .copied()
            .collect::<BTreeSet<_>>()
        {
            if self.radiation.get(&site) != radiation.get(&site) {
                let center = sim
                    .radiation()
                    .sites()
                    .find(|site_record| site_record.id() == site)
                    .map_or((0, 0), |site_record| site_record.center());
                events.push(LightingEvent::Radiation {
                    site,
                    center,
                    source: radiation.get(&site).cloned(),
                });
            }
        }
        let cell_profile = sim.lighting_cell_profile();
        if self.scenario != Some(*sim.session().lighting()) {
            events.push(LightingEvent::Global {
                state: *sim.session().lighting(),
                cell_profile,
                // Target/timer/normal-ambient writes do not retint palettes.
                // An explicit profile selection's ordered event owns that
                // operation; retain the compatibility fallback for a newly
                // installed or externally supplied profile.
                palette: if self.scenario.as_ref().is_some_and(|previous| {
                    previous.selected_profile() == sim.session().lighting().selected_profile()
                }) {
                    PaletteUpdate::Preserve
                } else {
                    PaletteUpdate::from_scenario(&sim.session().lighting())
                },
                constructor_rgb: sim.palette_constructor_rgb(),
            });
        } else if self.profile != scenario_profile(&sim.session().lighting(), cell_profile)
            || self.grid.constructor_alternate_rgb() != sim.palette_constructor_rgb()
        {
            events.push(LightingEvent::RelightProfile {
                cell_profile,
                constructor_rgb: sim.palette_constructor_rgb(),
            });
        }
        self.apply_events(terrain, &events);
        self.set_detail_level(terrain, sim, detail_level);
    }

    /// Retire an anim's Anim+FC copy only at its physical disposal, never
    /// merely UnInit, detach or loss of Logic/Display membership. Save uses
    /// the same store check.
    fn retire_disposed_anims(&mut self, sim: &Simulation) {
        self.anim_intensities
            .retain(|id, _| sim.anim(*id).is_some());
    }

    /// The detail option: Display4AE450 ->545000 destroys only Cell Converts.
    /// The synchronous native iterator resample preserves ColorSchemes and
    /// every already copied Anim+FC.
    pub fn set_detail_level(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        sim: &Simulation,
        detail_level: u32,
    ) {
        if self.detail_level != detail_level.min(2) {
            self.detail_level = detail_level.min(2);
            self.source_revision = self.source_revision.wrapping_add(1);
            self.grid.reset_cell_converts(sim.palette_constructor_rgb());
            let mut dirty = self.global_cells.iter().copied().collect();
            self.commit_source_cells(terrain, &mut dirty);
        }
    }

    fn queue_area(
        &self,
        source: Option<&PointLight>,
        detail: u32,
        dirty: &mut BTreeSet<(u16, u16)>,
    ) {
        let Some(source) = source.filter(|source| source.active && source.detail && detail >= 2)
        else {
            return;
        };
        dirty.extend(
            lighting::point_light_area_cells(
                source,
                self.dimensions[0],
                self.dimensions[1],
                |x, y| self.heights.get(&(x, y)).copied(),
            )
            .into_iter()
            .map(|(cell, _)| cell),
        );
    }

    /// ClearScene539760 restores normal mode without replacing its RGB.
    /// The process value is projected on a clone, including pending writes;
    /// failed preparation cannot mutate outgoing Cells, events or Converts.
    pub fn normal_scheme_for_user_load(
        &self,
        outgoing: Option<&Simulation>,
        incoming_theater: &str,
    ) -> [i32; 3] {
        if self.theater.as_deref() != Some(incoming_theater) {
            return [1000; 3];
        }
        let mut current = self.clone();
        if let Some(sim) = outgoing
            && let Some(terrain) = sim.resolved_terrain()
        {
            current.apply_events(terrain, sim.lighting_sources().pending());
        }
        current.grid.color_scheme_normal_rgb()
    }
}

/// Only incoming allocated Cell value authority is admitted. Native CellSave
/// retains104/108/10A; pointers and outgoing palette history are separate.
pub fn validate_saved_lighting(
    saved: &lighting::SavedCellLighting,
    sim: &Simulation,
) -> Result<(), crate::sim::snapshot::saved_local_view::SavedLocalViewError> {
    use crate::sim::snapshot::saved_local_view::SavedLocalViewError;
    let invalid = |field| SavedLocalViewError::InvalidLighting { field };
    let terrain = sim.resolved_terrain().ok_or_else(|| invalid("terrain"))?;
    let expected: BTreeSet<_> = terrain.iter().map(|cell| (cell.rx, cell.ry)).collect();
    let mut seen = BTreeSet::new();
    for &(cell, _scale16, additive, top) in &saved.cells {
        if !seen.insert(cell)
            || !(0..=2000).contains(&top)
            || i32::from(additive as i16) != additive
        {
            return Err(invalid("Cell scalar"));
        }
    }
    if seen != expected {
        return Err(invalid("Cell allocation"));
    }
    Ok(())
}

fn source_maps(sim: &Simulation) -> (BTreeMap<u64, PointLight>, BTreeMap<RadSiteId, PointLight>) {
    (
        sim.lighting_sources().buildings().clone(),
        sim.radiation()
            .sites()
            .filter_map(|site| site.light_source().map(|source| (site.id(), source)))
            .collect(),
    )
}

/// The cells' sampling profile: the current ambient, the ordinary RGB, the
/// Ground/Level of `cell_profile`, and the Level a full relight's top scalar
/// reads ([`ScenarioLightingState::relight_top_level`]).
fn scenario_profile(
    state: &ScenarioLightingState,
    cell_profile: crate::sim::scenario_session::ScenarioLightingProfile,
) -> CellRelightProfile {
    let cell = state.profile(cell_profile);
    CellRelightProfile {
        units: LightingProfileUnits {
            ambient_percent: state.current_ambient(),
            red_percent: state.normal().red_percent,
            green_percent: state.normal().green_percent,
            blue_percent: state.normal().blue_percent,
            ground_units: cell.ground_units,
            level_units: cell.level_units,
        },
        top_level_units: state.relight_top_level(cell_profile),
    }
}

/// Fully-derived render-facing lighting view. The simulation owns only the
/// scenario controller and source inputs; the per-cell grid remains app state.
#[derive(Debug, PartialEq)]
pub struct DerivedLightingView {
    pub(crate) profile: CellRelightProfile,
    pub(crate) alternate_rgb: Option<[i32; 3]>,
    pub(crate) constructor_rgb: Option<[i32; 3]>,
    pub point_lights: Vec<PointLight>,
    pub(crate) detail_level: u32,
}

/// Derive the complete visible lighting input from one committed world view.
pub fn derive_lighting_view(
    lighting_config: &LightingConfig,
    simulation: Option<&Simulation>,
    detail_level: u32,
) -> DerivedLightingView {
    let profile = simulation.map_or_else(
        || lighting::normal_profile_units(lighting_config).into(),
        |sim| scenario_profile(&sim.session().lighting(), sim.lighting_cell_profile()),
    );
    let alternate_rgb = simulation.and_then(|sim| sim.session().lighting().alternate_rgb());

    let building_lights = collect_live_building_lights(simulation, detail_level);
    let radiation_lights = simulation
        .map(|sim| {
            sim.radiation()
                .sites()
                .filter_map(|site| site.light_source())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let mut point_lights = Vec::with_capacity(building_lights.len() + radiation_lights.len());
    point_lights.extend(building_lights);
    point_lights.extend(radiation_lights);

    DerivedLightingView {
        alternate_rgb,
        constructor_rgb: simulation.and_then(Simulation::palette_constructor_rgb),
        profile,
        point_lights,
        detail_level: detail_level.min(2),
    }
}

/// Build the cell grid for an already-derived complete view.
pub(crate) fn build_lighting_grid_from_view(
    resolved_terrain: &ResolvedTerrainGrid,
    view: &DerivedLightingView,
) -> CellLightGrid {
    let mut grid = if resolved_terrain.is_picture() {
        CellLightGrid::for_picture(resolved_terrain, view.profile, view.detail_level)
    } else {
        lighting::build_cell_light_grid_from_heights_and_units_with_detail(
            resolved_terrain.heights(),
            view.profile,
            view.detail_level,
        )
    };
    lighting::accumulate_point_lights(&mut grid, &view.point_lights);
    grid.set_alternate_rgb(view.alternate_rgb);
    grid.set_constructor_alternate_rgb(view.constructor_rgb);
    grid
}

/// Rebuild transient app lighting from the selected scenario profile plus the
/// current live building and radiation sources.
pub fn rebuild_lighting_grid_from_sim(
    resolved_terrain: &ResolvedTerrainGrid,
    lighting_config: &LightingConfig,
    simulation: Option<&Simulation>,
    detail_level: u32,
) -> CellLightGrid {
    let view = derive_lighting_view(lighting_config, simulation, detail_level);
    build_lighting_grid_from_view(resolved_terrain, &view)
}

fn collect_live_building_lights(
    simulation: Option<&Simulation>,
    detail_level: u32,
) -> Vec<PointLight> {
    let Some(sim) = simulation else {
        return Vec::new();
    };
    sim.lighting_sources()
        .buildings()
        .values()
        .filter(|source| source.active && source.detail && detail_level >= 2)
        .cloned()
        .collect()
}

#[cfg(all(test, tests_app_presentation))]
#[path = "curtain_tint_tests.rs"]
mod curtain_tint_tests;

#[cfg(all(test, tests_app_presentation))]
#[path = "lighting_tint_tests.rs"]
mod tint_tests;

#[cfg(all(test, tests_app_presentation))]
#[path = "anim_lighting_tests.rs"]
mod anim_lighting_tests;

#[cfg(all(test, tests_app_presentation))]
#[path = "unit_light_tests.rs"]
mod unit_light_tests;

#[cfg(all(test, tests_app_presentation))]
#[path = "infantry_light_tests.rs"]
mod infantry_light_tests;

#[cfg(all(test, tests_app_presentation))]
mod palette_producer_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::scenario_session::ScenarioLightingState;

    #[test]
    fn lightmap_covers_the_field_from_the_first_source_until_the_last_is_gone() {
        let terrain = crate::map::resolved_terrain::test_grid(
            8,
            5,
            crate::map::resolved_terrain::test_flat_cell,
        );
        let mut lighting = MatchLighting {
            dimensions: [terrain.width(), terrain.height()],
            ..Default::default()
        };
        let lamp = PointLight {
            center_x: 6 * 256 + 128,
            center_y: 3 * 256 + 128,
            radius_leptons: 512,
            intensity: 200,
            tint: [50, 50, 10],
            active: true,
            detail: true,
        };
        let building = |source| LightingEvent::Building { id: 1, source };
        let radiation = |source| LightingEvent::Radiation {
            site: RadSiteId::default(),
            center: (6, 3),
            source,
        };
        assert_eq!(lighting.lightmap_dimensions(), [1, 1]);
        lighting.apply_events(&terrain, &[building(Some(lamp.clone()))]);
        assert_eq!(lighting.lightmap_dimensions(), [8, 5]);
        lighting.apply_events(&terrain, &[radiation(Some(lamp)), building(None)]);
        assert_eq!(lighting.lightmap_dimensions(), [8, 5]);
        lighting.apply_events(&terrain, &[radiation(None)]);
        assert_eq!(lighting.lightmap_dimensions(), [1, 1]);
    }

    #[test]
    fn palette_producers_preserve_normalized_common_from_real_map_grid() {
        let profile = lighting::parse_lighting_profiles(&IniFile::from_str(
            "[Lighting]\nAmbient=1\nGround=0\nLevel=0\nRed=.24\nGreen=.48\nBlue=.80\n",
        ))
        .normal;
        let grid = lighting::build_cell_light_grid_from_heights_and_units([((4, 7), 0)], profile);
        let light = grid.cell_light_at((4, 7)).unwrap();
        // Original 4845A2/5558E0/555AC0 fixture for this RGB triple.
        assert_eq!(light.rgb_key, [288, 576, 992]);
        assert_eq!((light.top_scalar, light.common_scalar), (1000, 799));
        let cell = crate::render::palette_light::PaletteLight::cell(&grid, (4, 7), false);
        let unit = body_palette_light(&grid, (4, 7), 200);
        assert_eq!((cell.rows(), cell.brightness()), (27, 799));
        assert_eq!((unit.rows(), unit.brightness()), (53, 1200));
        assert_eq!(unit.0[0] & 0x3ffff, 65535);
    }

    /// Each `aircraft_light` row (AircraftClass::Draw_It `0x004148D1..
    /// 0x0041493E` run natively): the cell's word plus [`aircraft_extra_light`]
    /// of the row's ExtraAircraftLight=, height, storm, Level= and IonLevel=
    /// is the intensity the draw hands its voxel draw. The aircraft unit's
    /// initializers leave the level step at 104 under the startup and the
    /// process control words.
    #[test]
    fn the_aircraft_light_matches_native() {
        let oracle: serde_json::Value =
            serde_json::from_str(crate::test_fixture::text("tools/superweapon_oracle.json"))
                .unwrap();
        let section = &oracle["aircraft_light"];
        let steps = section["level_height"].as_object().unwrap();
        assert_eq!(steps.len(), 2);
        for step in steps.values() {
            assert_eq!(
                step.as_i64(),
                Some(i64::from(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS))
            );
        }
        let rows = section["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 36);
        let int = |value: &serde_json::Value| value.as_i64().unwrap() as i32;
        let mut scenario = ScenarioLightingState::default();
        for row in rows {
            scenario.normal_mut_for_test().level_units = int(&row["level"]);
            scenario.ion_mut_for_test().level_units = int(&row["ion_level"]);
            let extra = aircraft_extra_light(
                int(&row["extra"]),
                int(&row["height"]),
                row["storm"].as_bool().unwrap(),
                &scenario,
            );
            assert_eq!(
                int(&row["word"]).wrapping_add(extra),
                int(&row["light"]),
                "{row}"
            );
        }
    }
}
