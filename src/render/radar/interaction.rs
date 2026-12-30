//! Minimap click inverse and camera-window presentation adapters.

use crate::render::batch::SpriteInstance;
use crate::render::snapshot::SnapshotObject;

use super::geometry::NativeRadarSurfaceGeometry;
use super::minimap::MinimapRenderer;
use super::projection::minimap_screen_point_to_camera_top_left;
use super::viewport::{
    NativeRadarScreenGeometry, native_content_boundary_outline_instances,
    native_viewport_outline_instances, native_viewport_rect,
};

/// Exact result of the native radar click's
/// `MapClass::Get_CellClass -> CellClass::Get_Center_Coords` tail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeRadarCameraTarget {
    pub cell: (u16, u16),
    pub world_leptons: (i32, i32, i32),
    pub tracker_hit: Option<u64>,
}

/// `GetObjectAtRadarPixel @ 0x00656750`, before RadarClass applies its
/// viewport-size clamp. Orders use this cell and retained object identity;
/// only camera centering uses `NativeRadarCameraTarget`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeRadarInputTarget {
    pub cell: (u16, u16),
    pub tracker_hit: Option<u64>,
}

/// The signed-word clamp in the live RadarClass input owner
/// `0x00653D7A..0x00653E66`.
///
/// The four corrections deliberately are not collapsed to `clamp`: native
/// adjusts both packed cell words by the complete delta, in this exact order,
/// and each write wraps as i16 before the next signed comparison.
fn clamp_native_radar_click_cell(
    cell: (i16, i16),
    map_size: (i32, i32),
    tactical_size: (i32, i32),
) -> (i16, i16) {
    let horizontal_cells = tactical_size.0 / 60;
    let horizontal_half = horizontal_cells.wrapping_add(2) / 2;
    let difference_limit = map_size.0.wrapping_sub(horizontal_half).wrapping_sub(1);
    let vertical_cells = tactical_size.1 / 60;
    let minimum_sum = vertical_cells.wrapping_add(map_size.0).wrapping_add(1);
    let maximum_sum = map_size
        .1
        .wrapping_mul(2)
        .wrapping_sub(vertical_cells)
        .wrapping_add(map_size.0)
        .wrapping_sub(1);
    let (mut x, mut y) = cell;

    let y_minus_x = i32::from(y).wrapping_sub(i32::from(x));
    if y_minus_x > difference_limit {
        let delta = y_minus_x.wrapping_sub(difference_limit) as i16;
        y = y.wrapping_sub(delta);
        x = x.wrapping_add(delta);
    }

    let x_minus_y = i32::from(x).wrapping_sub(i32::from(y));
    if x_minus_y > difference_limit.wrapping_sub(1) {
        let delta = x_minus_y.wrapping_sub(difference_limit).wrapping_add(1) as i16;
        y = y.wrapping_add(delta);
        x = x.wrapping_sub(delta);
    }

    let sum = i32::from(x).wrapping_add(i32::from(y));
    if sum < minimum_sum {
        let delta = minimum_sum
            .wrapping_sub(i32::from(y))
            .wrapping_sub(i32::from(x)) as i16;
        x = x.wrapping_add(delta);
        y = y.wrapping_add(delta);
    }

    let sum = i32::from(x).wrapping_add(i32::from(y));
    if sum > maximum_sum {
        let delta = sum.wrapping_sub(maximum_sum) as i16;
        x = x.wrapping_sub(delta);
        y = y.wrapping_sub(delta);
    }
    (x, y)
}

fn signed_tracker_or_inverse_cell(
    surface: NativeRadarSurfaceGeometry,
    pixel: (i32, i32),
    tracker_cell: Option<(i16, i16)>,
) -> (i16, i16) {
    tracker_cell.unwrap_or_else(|| surface.surface_pixel_to_signed_cell(pixel))
}

/// The pixels one radar point reads. Native reads one generated pixel for
/// both the object lookup and the empty-click inverse.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RadarPick {
    /// The geometry whose inverse names an empty click's cell.
    inverse: NativeRadarSurfaceGeometry,
    object_pixel: (i32, i32),
    cell_pixel: (i32, i32),
}

impl RadarPick {
    pub const fn native(surface: NativeRadarSurfaceGeometry, pixel: (i32, i32)) -> Self {
        Self {
            inverse: surface,
            object_pixel: pixel,
            cell_pixel: pixel,
        }
    }

    /// The native gate admits `cursor`. The HD radar draws objects on the
    /// native grid and terrain at `hd_scale` times it, so it reads the HD
    /// pixel under the window pixel's `centre`: objects at the native pixel
    /// holding it, and the cell its terrain shows there.
    fn at(
        surface: NativeRadarSurfaceGeometry,
        rect: [f32; 4],
        hd_scale: Option<u32>,
        cursor: (f32, f32),
        centre: (f32, f32),
    ) -> Option<Self> {
        let screen = NativeRadarScreenGeometry::new(surface, rect);
        let pixel = screen.screen_to_surface_pixel(cursor)?;
        let Some(scale) = hd_scale else {
            return Some(Self::native(surface, pixel));
        };
        let fine = screen.fine_surface_pixel(centre, scale);
        let blocks = scale as i32;
        Some(Self {
            inverse: surface.subdivided(scale),
            object_pixel: (fine.0 / blocks, fine.1 / blocks),
            cell_pixel: fine,
        })
    }
}

pub fn native_input_target_at_pixel(
    pick: RadarPick,
    tracker: &super::tracker::RetainedRadarTracker,
    frame: &impl crate::render::snapshot::SnapshotObjects,
) -> NativeRadarInputTarget {
    let hit = tracker_object_signed_cell(tracker, frame, pick.object_pixel);
    let signed =
        signed_tracker_or_inverse_cell(pick.inverse, pick.cell_pixel, hit.map(|(_, cell)| cell));
    NativeRadarInputTarget {
        cell: (signed.0 as u16, signed.1 as u16),
        tracker_hit: hit.map(|(id, _)| id),
    }
}

fn tracker_object_signed_cell(
    tracker: &super::tracker::RetainedRadarTracker,
    frame: &impl crate::render::snapshot::SnapshotObjects,
    pixel: (i32, i32),
) -> Option<(u64, (i16, i16))> {
    let stable_id = tracker.object_at_pixel(pixel.0, pixel.1)?;
    // Original6567EF..656828 dispatches virtual+4C with a null requester,
    // then truncates signed XY toward zero and packs each low word
    // (captured as `RadarFacts::navigation_cell_words`). A moving Foot's navigation
    // head can precede its physical Object+48 cell. Do not perform a Map
    // lookup here: the handler clamps these words first.
    let cell = frame.object(stable_id)?.radar_input_cell()?;
    Some((stable_id, cell))
}

fn native_camera_cell_from_signed(
    signed: (i16, i16),
    map_size: (i32, i32),
    tactical_size: (i32, i32),
) -> (u16, u16) {
    let clamped = clamp_native_radar_click_cell(signed, map_size, tactical_size);
    (clamped.0 as u16, clamped.1 as u16)
}

pub fn native_camera_target_from_signed(
    signed: (i16, i16),
    map_size: (i32, i32),
    tactical_size: (i32, i32),
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
) -> Option<NativeRadarCameraTarget> {
    let (rx, ry) = native_camera_cell_from_signed(signed, map_size, tactical_size);
    let cell = terrain.cell(rx, ry)?;
    // `CellClass::Get_Center_Coords @ 0x00480A30` reads the cell object's
    // signed packed coordinate, forms X/Y at subcell (128,128), and asks
    // `0x0047B3A0` for ground Z. It does not add bridge-deck height.
    let point = crate::sim::cell_rect::CellRef::Real(cell).center_coordinate()?;
    Some(NativeRadarCameraTarget {
        cell: (cell.rx, cell.ry),
        world_leptons: (point.x, point.y, point.z),
        tracker_hit: None,
    })
}

impl MinimapRenderer {
    /// Return true only inside the generated primary when native authority is
    /// installed. Native `0x006539D0` rejects the centered letterbox margins.
    pub fn contains_screen_point_in_rect(
        &self,
        screen_x: f32,
        screen_y: f32,
        rect_x: f32,
        rect_y: f32,
        rect_w: f32,
        rect_h: f32,
    ) -> bool {
        if let Some(surface) = self.native_radar_surface {
            return NativeRadarScreenGeometry::new(surface, [rect_x, rect_y, rect_w, rect_h])
                .screen_to_surface_pixel((screen_x, screen_y))
                .is_some();
        }
        if self.playfield_bounds.is_some() {
            return false;
        }
        screen_x >= rect_x
            && screen_x < rect_x + rect_w
            && screen_y >= rect_y
            && screen_y < rect_y + rect_h
    }

    /// Screen-space generated-primary rectangle. `None` under configured
    /// MapClass authority means fail closed; only mapless fixtures retain the
    /// full-aperture adapter.
    pub fn content_screen_rect_in_rect(
        &self,
        rect_x: f32,
        rect_y: f32,
        rect_w: f32,
        rect_h: f32,
    ) -> Option<[f32; 4]> {
        self.native_radar_surface
            .map(|surface| {
                NativeRadarScreenGeometry::new(surface, [rect_x, rect_y, rect_w, rect_h])
                    .content_rect()
            })
            .or_else(|| {
                self.playfield_bounds
                    .is_none()
                    .then_some([rect_x, rect_y, rect_w, rect_h])
            })
    }

    /// `RadarClass::GetObjectAtRadarPixel @ 0x00656750`: screen to generated
    /// pixel, reverse tracker lookup, then exact x87 cell inverse fallback.
    /// `centre` is the middle of the window pixel under `screen`, in the same
    /// layout space; only the HD radar reads it ([`RadarPick::at`]).
    pub fn native_input_target_in_rect(
        &self,
        screen: (f32, f32),
        centre: (f32, f32),
        rect: [f32; 4],
        frame: &impl crate::render::snapshot::SnapshotObjects,
    ) -> Option<NativeRadarInputTarget> {
        let surface = self.native_radar_surface?;
        let pick = RadarPick::at(surface, rect, self.hd_scale(), screen, centre)?;
        Some(native_input_target_at_pixel(
            pick,
            &self.radar_tracker,
            frame,
        ))
    }

    /// RadarClass camera branch `0x00653D7A..0x00653EA0` applies the
    /// viewport-size clamp after the shared radar pick.
    pub fn native_click_target_in_rect(
        &self,
        screen_x: f32,
        screen_y: f32,
        centre: (f32, f32),
        rect_x: f32,
        rect_y: f32,
        rect_w: f32,
        rect_h: f32,
        frame: &impl crate::render::snapshot::SnapshotObjects,
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
        map_size: (i32, i32),
        tactical_size: (i32, i32),
    ) -> Option<NativeRadarCameraTarget> {
        let input = self.native_input_target_in_rect(
            (screen_x, screen_y),
            centre,
            [rect_x, rect_y, rect_w, rect_h],
            frame,
        )?;
        let signed = (input.cell.0 as i16, input.cell.1 as i16);
        let mut target =
            native_camera_target_from_signed(signed, map_size, tactical_size, terrain)?;
        target.tracker_hit = input.tracker_hit;
        Some(target)
    }

    /// Resolve an ordinary input point from the installed tracker, including
    /// reverse-hit overlap authority. This reads no raw simulation coordinate.
    pub fn native_object_click_point_in_rect(&self, id: u64, rect: [f32; 4]) -> Option<(f32, f32)> {
        let geometry = NativeRadarScreenGeometry::new(self.native_radar_surface?, rect);
        let pixel = self.radar_tracker.clickable_pixel(id, |pixel| {
            geometry.surface_pixel_screen_point(pixel).is_some()
        })?;
        geometry.surface_pixel_screen_point(pixel)
    }

    pub const fn has_playfield_authority(&self) -> bool {
        self.playfield_bounds.is_some()
    }

    /// Mapless/headless adapter retained only when no MapClass authority exists.
    pub fn camera_top_left_for_screen_point_in_rect(
        &self,
        screen_x: f32,
        screen_y: f32,
        screen_w: f32,
        screen_h: f32,
        rect_x: f32,
        rect_y: f32,
        rect_w: f32,
        rect_h: f32,
    ) -> (f32, f32) {
        minimap_screen_point_to_camera_top_left(
            screen_x,
            screen_y,
            screen_w,
            screen_h,
            rect_x,
            rect_y,
            rect_w,
            rect_h,
            self.world_origin_x,
            self.world_origin_y,
            self.world_width,
            self.world_height,
            self.map_offset_x,
            self.map_offset_y,
            self.map_pixel_w,
            self.map_pixel_h,
        )
    }

    /// Build the native camera-window rectangle after the generated content
    /// copy. The active side's exact sidebar text color is supplied by app
    /// composition; each edge is one generated-surface pixel thick and clips
    /// against the complete retained sidebar surface, not the radar aperture.
    /// VERA `MapMarker`s on the radar (`ui_modules::field`): a 2x2 dot
    /// in each marker's tint at its cell's radar pixel (`CellToRadarPixel`),
    /// in the same screen frame as the camera window. A cell off the
    /// generated surface shows none.
    pub fn build_marker_dots_in_rect(
        &self,
        camera_x: f32,
        camera_y: f32,
        rect_x: f32,
        rect_y: f32,
        rect_w: f32,
        rect_h: f32,
        markers: impl IntoIterator<Item = ((u16, u16), [f32; 3])>,
    ) -> Vec<SpriteInstance> {
        let Some(surface) = self.native_radar_surface else {
            return Vec::new();
        };
        let screen = NativeRadarScreenGeometry::new(
            surface,
            [rect_x, rect_y, rect_w, rect_h],
        );
        markers
            .into_iter()
            .filter_map(|(cell, tint)| {
                let (x, y) = screen.surface_pixel_screen_point(surface.cell_to_surface_pixel(cell))?;
                Some(SpriteInstance {
                    position: [camera_x + x - 1.0, camera_y + y - 1.0],
                    size: [2.0, 2.0],
                    uv_origin: [0.0, 0.0],
                    uv_size: [1.0, 1.0],
                    depth: super::helpers::MINIMAP_DEPTH,
                    tint,
                    alpha: 1.0,
                    ..Default::default()
                })
            })
            .collect()
    }

    /// Where the map shows on a minimap picture drawn over `rect`
    /// ([`NativeRadarSurfaceGeometry::projection_over`]).
    pub fn map_projection_over(&self, rect: [f32; 4]) -> Option<([f32; 2], [f32; 2])> {
        let surface = self.native_radar_surface?;
        let (w, h) = surface.generated_size();
        (w > 0 && h > 0 && rect[2] > 0.0 && rect[3] > 0.0).then(|| surface.projection_over(rect))
    }

    pub fn build_viewport_rect_in_rect(
        &mut self,
        camera_x: f32,
        camera_y: f32,
        center_cell: (u16, u16),
        tactical_width: i32,
        tactical_height: i32,
        world_zoom: f32,
        rect_x: f32,
        rect_y: f32,
        rect_w: f32,
        rect_h: f32,
        sidebar_surface: [f32; 4],
        sidebar_color: [f32; 3],
    ) -> Vec<SpriteInstance> {
        let Some(surface) = self.native_radar_surface else {
            // No rectangular fallback is permitted once MapClass authority is
            // configured. Mapless renderer fixtures have no native geometry.
            return Vec::new();
        };
        let rect = native_viewport_rect(
            surface,
            center_cell,
            tactical_width,
            tactical_height,
            world_zoom,
        );
        let transition = self.viewport_state.update(rect);
        self.previous_border_pixels
            .extend(transition.dirty_previous_border);
        native_viewport_outline_instances(
            (camera_x, camera_y),
            NativeRadarScreenGeometry::new(surface, [rect_x, rect_y, rect_w, rect_h]),
            transition.current,
            sidebar_surface,
            sidebar_color,
        )
    }

    /// Build the generated-content boundary that native submits after the
    /// camera window at `RadarClass::Update @ 0x00657669..0x006576A2`.
    /// Absence of the generated MapClass-owned surface fails closed; there is
    /// no legacy rectangular substitute on the parity path.
    pub fn build_content_boundary_in_rect(
        &self,
        camera_x: f32,
        camera_y: f32,
        rect_x: f32,
        rect_y: f32,
        rect_w: f32,
        rect_h: f32,
        sidebar_surface: [f32; 4],
        sidebar_color: [f32; 3],
    ) -> Vec<SpriteInstance> {
        let Some(surface) = self.native_radar_surface else {
            return Vec::new();
        };
        native_content_boundary_outline_instances(
            (camera_x, camera_y),
            NativeRadarScreenGeometry::new(surface, [rect_x, rect_y, rect_w, rect_h]),
            surface,
            sidebar_surface,
            sidebar_color,
        )
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::render::radar::geometry::NativeRadarSurfaceGeometry;
    use crate::render::radar::tracker::{RadarObjectUpdate, RetainedRadarTracker};
    use crate::render::radar::visibility::{
        RadarMobileVisibilityFacts, RadarRegistrationVisibilityFacts,
    };
    use crate::sim::intern::test_intern;

    fn tracker_update(stable_id: u64, foundation: Option<(u32, u32)>) -> RadarObjectUpdate {
        RadarObjectUpdate {
            stable_id,
            owner: test_intern("Enemy"),
            origin: (40, 60),
            event_source_cell: None,
            enemy_sensed_prefilter: true,
            sensor_array_warn: true,
            foundation,
            radar_scale: 1.0,
            discovery_observed: true,
            visibility: RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
                type_invisible: false,
                sinking: false,
                object_alive: true,
                in_limbo: false,
                owner_is_human_player: false,
                fresh_in_playfield: true,
                shrouded: false,
                cloak_state: 0,
                has_sensor: false,
                allied_with_current_player: false,
                height_leptons: 0,
                veteran_radar_invisible: false,
            }),
            local_front: false,
            surface_edge: None,
        }
    }

    #[test]
    fn native_click_clamp_preserves_signed_words_and_strict_branch_equality() {
        let map = (100, 100);
        let tactical = (632, 570);
        assert_eq!(
            clamp_native_radar_click_cell((50, 143), map, tactical),
            (50, 143)
        );
        assert_eq!(
            clamp_native_radar_click_cell((50, 144), map, tactical),
            (51, 143)
        );
        assert_eq!(
            clamp_native_radar_click_cell((142, 50), map, tactical),
            (142, 50)
        );
        assert_eq!(
            clamp_native_radar_click_cell((143, 50), map, tactical),
            (142, 51)
        );
        assert_eq!(
            clamp_native_radar_click_cell((55, 55), map, tactical),
            (55, 55)
        );
        assert_eq!(
            clamp_native_radar_click_cell((54, 55), map, tactical),
            (55, 56)
        );
        assert_eq!(
            clamp_native_radar_click_cell((145, 145), map, tactical),
            (145, 145)
        );
        assert_eq!(
            clamp_native_radar_click_cell((145, 146), map, tactical),
            (144, 145)
        );
    }

    #[test]
    fn hd_radar_click_takes_the_cell_drawn_under_the_window_pixel() {
        let surface = NativeRadarSurfaceGeometry::from_raw_rect(30, 20, 300, 180).unwrap();
        let rect = [100.0, 50.0, 140.0, 108.0];
        let content = NativeRadarScreenGeometry::new(surface, rect).content_rect();
        // A sidebar at 3x: the window pixel on the last third of native pixel
        // (10, 20), which the native gate rounds to the next one over.
        let corner = (content[0] + 10.0 + 2.0 / 3.0, content[1] + 20.0 + 1.0 / 3.0);
        let centre = (corner.0 + 0.5 / 3.0, corner.1 + 0.5 / 3.0);
        assert_eq!(
            RadarPick::at(surface, rect, None, corner, centre),
            Some(RadarPick::native(surface, (11, 20)))
        );
        let pick = RadarPick::at(surface, rect, Some(3), corner, centre).unwrap();
        // Objects: the native pixel drawn there. Terrain: the HD pixel drawn
        // there, and the cell whose shroud and fog the HD radar paints on it.
        assert_eq!((pick.object_pixel, pick.cell_pixel), ((10, 20), (32, 61)));
        let cell = signed_tracker_or_inverse_cell(pick.inverse, pick.cell_pixel, None);
        // The cell the HD radar's composition reads for that pixel.
        assert_eq!(
            (cell.0 as u16, cell.1 as u16),
            surface
                .subdivided(3)
                .surface_pixel_to_visibility_cell(pick.cell_pixel)
        );
    }

    #[test]
    fn large_sidebar_picks_the_centre_of_the_hd_radar_pixel_pair() {
        let surface = NativeRadarSurfaceGeometry::from_raw_rect(30, 20, 300, 180).unwrap();
        let rect = [100.0, 50.0, 140.0, 108.0];
        let content = NativeRadarScreenGeometry::new(surface, rect).content_rect();
        // At 150%, each window pixel covers two texels along each axis
        // of the 3x radar. Pick at the centre of display pixel (16, 31).
        let corner = (content[0] + 16.0 / 1.5, content[1] + 31.0 / 1.5);
        let centre = (content[0] + 16.5 / 1.5, content[1] + 31.5 / 1.5);
        let pick = RadarPick::at(surface, rect, Some(3), corner, centre).unwrap();
        assert_eq!(pick.cell_pixel, (33, 63));
        assert_eq!(pick.object_pixel, (11, 21));
        assert_eq!(pick.inverse, surface.subdivided(3));
    }

    #[test]
    fn native_scaled_screen_adapter_keeps_signed_inverse_until_map_clamp() {
        let surface = NativeRadarSurfaceGeometry::from_raw_rect(30, 20, 300, 180).unwrap();
        let screen = NativeRadarScreenGeometry::new(surface, [100.0, 50.0, 280.0, 216.0]);
        let pixel = screen.screen_to_surface_pixel((100.0, 74.0)).unwrap();
        assert_eq!(pixel, (0, 0));
        let signed = signed_tracker_or_inverse_cell(surface, pixel, None);
        assert_eq!(signed, (-4, 25));
        assert_eq!(
            clamp_native_radar_click_cell(signed, (100, 100), (632, 570)),
            (85, 114)
        );
    }

    #[test]
    fn native_click_wide_and_tall_corners_and_edges_clamp_before_packing() {
        let fixtures = [
            (
                NativeRadarSurfaceGeometry::from_raw_rect(30, 20, 300, 180).unwrap(),
                [
                    (0, 0),
                    (139, 0),
                    (0, 82),
                    (139, 82),
                    (70, 0),
                    (70, 82),
                    (0, 41),
                    (139, 41),
                ],
                [
                    ((-4, 25), (85, 114)),
                    ((144, -123), (58, 141)),
                    ((83, 113), (83, 113)),
                    ((232, -35), (57, 140)),
                    ((70, -49), (132, 67)),
                    ((158, 38), (130, 66)),
                    ((39, 69), (41, 71)),
                    ((188, -79), (14, 97)),
                ],
            ),
            (
                NativeRadarSurfaceGeometry::from_raw_rect(30, 20, 180, 300).unwrap(),
                [
                    (0, 0),
                    (63, 0),
                    (0, 107),
                    (63, 107),
                    (32, 0),
                    (32, 107),
                    (0, 54),
                    (63, 54),
                ],
                [
                    ((-4, 25), (85, 114)),
                    ((83, -62), (119, 80)),
                    ((144, 174), (116, 146)),
                    ((231, 86), (151, 112)),
                    ((39, -18), (128, 71)),
                    ((188, 129), (161, 102)),
                    ((70, 100), (70, 100)),
                    ((158, 12), (104, 66)),
                ],
            ),
        ];
        for (surface, pixels, expected) in fixtures {
            let cells = pixels.map(|pixel| {
                let signed = signed_tracker_or_inverse_cell(surface, pixel, None);
                (
                    signed,
                    clamp_native_radar_click_cell(signed, (100, 100), (632, 570)),
                )
            });
            assert_eq!(cells, expected);
        }
    }

    #[test]
    fn clipped_radar_brush_searches_for_a_represented_reverse_hit() {
        let mut tracker = RetainedRadarTracker::default();
        let mut update = tracker_update(7, Some((3, 3)));
        update.origin = (-1, 0);
        tracker.update_object(update, false);
        let geometry = NativeRadarScreenGeometry::new(
            NativeRadarSurfaceGeometry::from_raw_rect(30, 20, 100, 100).unwrap(),
            [0.0, 0.0, 140.0, 108.0],
        );
        assert_eq!(tracker.clickable_pixel(7, |_| true), Some((-1, 0)));
        let pixel = tracker
            .clickable_pixel(7, |pixel| {
                geometry.surface_pixel_screen_point(pixel).is_some()
            })
            .expect("the clipped building still has an on-surface dot");
        assert_eq!(pixel, (0, 1));
        let point = geometry.surface_pixel_screen_point(pixel).unwrap();
        assert_eq!(geometry.screen_to_surface_pixel(point), Some(pixel));
        assert_eq!(tracker.object_at_pixel(pixel.0, pixel.1), Some(7));
    }
}
