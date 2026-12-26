//! Height-aware line of sight and the continuous field used for drawing and detection.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::render::radar_coverage::{CoverageField, CoverageSample};
use crate::util::lepton::{GROUND_LEVEL_HEIGHT_LEPTONS, ground_height_leptons};

/// Omnidirectional and wide-arc range, in cells.
pub(super) const REACH: f32 = 30.0;
pub(super) const MAX_REACH: f32 = REACH * 1.5;

/// The array slews three degrees at a time. Ease the range between the
/// operator's stops so a moving edge cannot skip an entire band of targets.
pub(super) fn arc_reach(degrees: u16) -> f32 {
    const MIDDLE: f32 = REACH * 1.2;
    match degrees {
        0..=60 => MAX_REACH,
        61..=89 => MIDDLE + (MAX_REACH - MIDDLE) * f32::from(90 - degrees) / 30.,
        90..=119 => REACH + (MIDDLE - REACH) * f32::from(120 - degrees) / 30.,
        _ => REACH,
    }
}

/// A station can look down from its mast. Ground at or above the mast blocks
/// its signal, including the first row of a higher terrace.
const BEAM_HEIGHT: f32 = 2.0 * GROUND_LEVEL_HEIGHT_LEPTONS as f32;
/// How much of what stands on a cell has to rise into the beam.
const TARGET_HEIGHT: f32 = 0.5 * GROUND_LEVEL_HEIGHT_LEPTONS as f32;
/// Beams along each side of a cell. The share of them that gets there places
/// the edge of the coverage inside the cell.
const BEAMS: usize = 2;
/// Cells past its reach a radar's beams still go, so that the reach alone
/// decides where the coverage ends there: in a circle, not in whole cells.
const MARGIN: f32 = 4.0;
/// Detection and the minimap share the original three-cell signal ramp.
const REACH_EDGE: f32 = 3.0;
/// The ground shader fades inward over 2.82 cells for an array and 2.76 for a fixed station.
/// The wider gradient never changes the receiver's signal.
const GROUND_EDGE: f32 = 6.0;
/// A hole in the coverage, or an island of it, with fewer cells is dropped.
const SPECK: usize = 16;

/// How much radar sees at a corner over or under ground it doesn't see. The
/// edge is at half, so this draws it on the seen side of a cliff.
const CLIFF_CORNER: f32 = 0.4;
/// Corners this close in height, in leptons, are the same ground.
const SAME_GROUND: i32 = 8;
/// A cell's corners, in the order every array of four follows.
const CORNERS: [[isize; 2]; 4] = [[0, 0], [1, 0], [0, 1], [1, 1]];

/// The nine cells around one, itself in the middle: the step to each and how
/// much it weighs when the coverage is softened.
const AROUND: [([isize; 2], f32); 9] = [
    ([-1, -1], 1.0),
    ([0, -1], 2.0),
    ([1, -1], 1.0),
    ([-1, 0], 2.0),
    ([0, 0], 4.0),
    ([1, 0], 2.0),
    ([-1, 1], 1.0),
    ([0, 1], 2.0),
    ([1, 1], 1.0),
];

/// Two ramp tiles that meet at one end of an edge. At the other end
/// the projection borrows the height of the level edge.
struct RampJoin {
    cell: usize,
    corner: usize,
    other: usize,
    opposite: usize,
}

/// The ground as a radar beam meets it.
#[derive(Default)]
pub(super) struct Relief {
    width: usize,
    height: usize,
    /// Each cell's level and slope, none where the map has no ground.
    cells: Vec<Option<(u8, u8)>>,
    /// Each cell's height at its middle, in leptons. Where the map has no
    /// ground, nothing stands in a beam's way.
    middle: Vec<i16>,
    /// Each cell's height at its corners, in leptons.
    corners: Vec<[i16; 4]>,
    /// Highest entry point of an isometric camera ray into a cell.
    highest: i16,
    /// Only maps with mismatched ramps need separate projection heights.
    surface: Option<Vec<[i16; 4]>>,
    ramps: Vec<RampJoin>,
}

impl Relief {
    pub(super) fn new(width: usize, cells: Vec<Option<(u8, u8)>>) -> Self {
        let at = |cell: (u8, u8), x: isize, y: isize| height(cell, x as i32, y as i32);
        let corners: Vec<_> = cells
            .iter()
            .map(|cell| CORNERS.map(|[x, y]| cell.map_or(0, |cell| at(cell, x * 255, y * 255))))
            .collect();
        let mut relief = Self {
            width,
            height: cells.len().checked_div(width).unwrap_or(0),
            middle: cells
                .iter()
                .map(|cell| cell.map_or(i16::MIN, |cell| at(cell, 128, 128)))
                .collect(),
            highest: corners.iter().map(|c| c[0]).max().unwrap_or_default(),
            corners,
            cells,
            ..Default::default()
        };
        relief.join_ramps();
        relief
    }

    /// A straight incline can end at the side of a perpendicular ramp.
    /// Share its level edge at either the top or the foot. Changing the
    /// level edge instead would introduce a two-level fold at the crest.
    fn join_ramps(&mut self) {
        if self.width == 0 {
            return;
        }
        for (cell, &h) in self.corners.iter().enumerate() {
            if h == [h[0]; 4] {
                continue;
            }
            for (step, edge, across) in [
                ([-1, 0], [0, 2], [1, 3]),
                ([1, 0], [1, 3], [0, 2]),
                ([0, -1], [0, 1], [2, 3]),
                ([0, 1], [2, 3], [0, 1]),
            ] {
                let [a, b] = edge.map(|i| i32::from(h[i]));
                if ((a - b).abs() - GROUND_LEVEL_HEIGHT_LEPTONS).abs() > SAME_GROUND {
                    continue;
                }
                let Some(other) = self.beside(cell, step) else {
                    continue;
                };
                let adjacent = self.corners[other];
                let [c, d] = across.map(|i| i32::from(adjacent[i]));
                if adjacent == [adjacent[0]; 4] || (c - d).abs() > SAME_GROUND {
                    continue;
                }
                let end = if (a - c).abs() <= SAME_GROUND {
                    1
                } else if (b - d).abs() <= SAME_GROUND {
                    0
                } else {
                    continue;
                };
                let (corner, opposite) = (edge[end], across[end]);
                let surface = self.surface.get_or_insert_with(|| self.corners.clone());
                surface[cell][corner] = adjacent[opposite];
                self.ramps.push(RampJoin {
                    cell,
                    corner,
                    other,
                    opposite,
                });
            }
        }
    }

    /// Read the ground again. Whether it has changed.
    pub(super) fn read(&mut self, terrain: &ResolvedTerrainGrid) -> bool {
        let width = usize::from(terrain.width());
        let read = || {
            (0..terrain.height())
                .flat_map(|ry| (0..terrain.width()).map(move |rx| terrain.ground_fields_at(rx, ry)))
        };
        if width == self.width && self.cells.iter().copied().eq(read()) {
            return false;
        }
        *self = Self::new(width, read().collect());
        true
    }

    pub(super) fn heights(&self, revision: u64) -> CoverageField<'_, i16> {
        CoverageField {
            origin: [0; 2],
            width: self.width as u32,
            corners: self.surface.as_deref().unwrap_or(&self.corners),
            revision,
        }
    }

    pub(super) fn width(&self) -> usize {
        self.width
    }

    /// Where a cell's column and row are in the arrays, if it has ground.
    fn index(&self, x: usize, y: usize) -> Option<usize> {
        let index = y * self.width + x;
        (x < self.width && self.cells.get(index)?.is_some()).then_some(index)
    }

    /// The cell a step from another, if it has ground.
    fn beside(&self, cell: usize, [dx, dy]: [isize; 2]) -> Option<usize> {
        self.index(
            (cell % self.width).checked_add_signed(dx)?,
            (cell / self.width).checked_add_signed(dy)?,
        )
    }

    fn joined(&self, cell: usize) -> u16 {
        if self.cells[cell].is_none() {
            return 0;
        }
        AROUND
            .iter()
            .enumerate()
            .filter(|&(_, &(step, _))| {
                self.beside(cell, step).is_some_and(|other| {
                    if let (Some((a, 0)), Some((b, 0))) = (self.cells[cell], self.cells[other]) {
                        return a == b;
                    }
                    (0..4).all(|corner| self.meets(cell, corner, step, other) != Some(false))
                })
            })
            .fold(0, |joins, (bit, _)| joins | 1 << bit)
    }

    /// Whether the ground of two neighbours meets at a corner of the first;
    /// none when the second doesn't have that corner.
    fn meets(&self, cell: usize, corner: usize, step: [isize; 2], other: usize) -> Option<bool> {
        let [x, y] = [0, 1].map(|axis| CORNERS[corner][axis] - step[axis]);
        let shared = CORNERS.iter().position(|&own| own == [x, y])?;
        let [here, there] =
            [self.corners[cell][corner], self.corners[other][shared]].map(i32::from);
        Some((here - there).abs() <= SAME_GROUND)
    }

    /// The height at a point of a cell, 0..1 from its first corner.
    fn height_at(&self, cell: usize, at: [f32; 2]) -> f32 {
        between(self.corners[cell].map(f32::from), at)
    }

    fn blocks(&self, cell: usize, mast: f32) -> bool {
        self.corners[cell].iter().all(|&z| f32::from(z) >= mast)
    }

    /// The camera looks along the map diagonal. From the centre of a
    /// cell its ray climbs one level to the next corner, then two levels
    /// per cell. A nearer cliff can hide the end of a visible ramp.
    fn behind_cliff(&self, cell: usize, mast: f32) -> bool {
        let (mut x, mut y) = (cell % self.width, cell / self.width);
        let mut z = self.corners[cell].map(i32::from).into_iter().sum::<i32>() / 4
            + GROUND_LEVEL_HEIGHT_LEPTONS;
        while z <= i32::from(self.highest) {
            x += 1;
            y += 1;
            if x >= self.width || y >= self.height {
                break;
            }
            let near = y * self.width + x;
            if i32::from(self.corners[near][0]) >= z
                && self.cells[near].is_some()
                && self.blocks(near, mast)
            {
                return true;
            }
            z += 2 * GROUND_LEVEL_HEIGHT_LEPTONS;
        }
        false
    }
}

fn height((level, slope): (u8, u8), x: i32, y: i32) -> i16 {
    ground_height_leptons(level, slope, x, y).map_or(0, |height| {
        height.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16
    })
}

/// Interpolate four corners in the same order as the coverage shader.
fn between([a, b, c, d]: [f32; 4], [x, y]: [f32; 2]) -> f32 {
    (a * (1.0 - x) + b * x) * (1.0 - y) + (c * (1.0 - x) + d * x) * y
}

/// The radar's position in cells, including a moving unit's subcell offset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Emitter {
    pub(super) center: [f32; 2],
}

impl Emitter {
    pub(super) fn distance(self, [x, y]: [f32; 2]) -> f32 {
        (x - self.center[0]).hypot(y - self.center[1])
    }

    /// Trace just the tracked aircraft, without expanding the ground field
    /// or building a second coverage texture for every moving radar.
    pub(super) fn clear_to_air(self, relief: &Relief, [x, y, z]: [f32; 3]) -> bool {
        let [cx, cy] = self.center;
        let Some(home) = relief.index(cx as usize, cy as usize) else {
            return false;
        };
        if x < 0. || y < 0. || relief.index(x as usize, y as usize).is_none() {
            return false;
        }
        let mast = f32::from(relief.middle[home]) + BEAM_HEIGHT;
        let steps = (self.distance([x, y]) * 2.).ceil() as u32;
        (1..steps).all(|i| {
            let t = i as f32 / steps as f32;
            let column = (cx + (x - cx) * t) as usize;
            let row = (cy + (y - cy) * t) as usize;
            relief
                .index(column, row)
                .is_none_or(|cell| f32::from(relief.middle[cell]) < mast + (z - mast) * t)
        })
    }

    /// Check the receiving surface as well as the ground on the way there.
    /// A high target must not lift its own ray over the cliff in front of it.
    fn visible_share(self, relief: &Relief, mast: f32, cell: usize) -> f32 {
        let [cx, cy] = self.center;
        let (x, y) = ((cell % relief.width) as f32, (cell / relief.width) as f32);
        let clear = |[fx, fy]: [f32; 2]| {
            let (dx, dy) = (x + fx - cx, y + fy - cy);
            let distance = dx.hypot(dy);
            let floor = relief.height_at(cell, [fx, fy]);
            if floor >= mast {
                return false;
            }
            let rise = (floor + TARGET_HEIGHT - mast).min(0.0);
            let steps = (distance * 2.0).ceil().max(1.0);
            (1..steps as u32).all(|step| {
                let way = step as f32 / steps;
                let at = (cy + dy * way) as usize * relief.width + (cx + dx * way) as usize;
                at == cell
                    || relief
                        .middle
                        .get(at)
                        .is_none_or(|&ground| f32::from(ground) < mast + rise * way)
            })
        };
        let part = |beam: usize| (beam as f32 + 0.5) / BEAMS as f32;
        let reached = (0..BEAMS * BEAMS)
            .filter(|beam| clear([part(beam % BEAMS), part(beam / BEAMS)]))
            .count();
        reached as f32 / (BEAMS * BEAMS) as f32
    }
}

/// A cliff above the antenna is a hard stop. Unlike a partial shadow, it
/// cannot be filled in by smoothing or by removing small holes.
#[derive(Clone, Copy)]
enum Sample {
    Outside,
    Blocked,
    Ground(f32),
}

/// The ground a radar sees, or several together, in the part of the map
/// around them.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Cover {
    left: usize,
    top: usize,
    width: usize,
    /// How much of the ground at each corner of a cell is seen, 255 for all
    /// of it. The edge of the coverage is at half.
    corners: Vec<[CoverageSample; 4]>,
}

impl Cover {
    pub(super) fn of(relief: &Relief, emitter: Emitter) -> Self {
        let mut cover = Self::terrain(relief, emitter, REACH);
        cover.limit_range(emitter, None, None);
        cover
    }

    /// The line of sight extends past maximum range by MARGIN. A truck can
    /// reuse it anywhere inside this cell while its range moves continuously.
    pub(super) fn terrain(relief: &Relief, emitter: Emitter, reach: f32) -> Self {
        let [cx, cy] = emitter.center;
        if !(0.0..relief.width as f32).contains(&cx) || !(0.0..relief.height as f32).contains(&cy) {
            return Self::default();
        }
        let mast = match relief.index(cx as usize, cy as usize) {
            Some(home) => f32::from(relief.middle[home]) + BEAM_HEIGHT,
            None => return Self::default(),
        };
        let span = |middle: f32, count: usize| {
            let end = ((middle + reach + MARGIN).ceil().max(0.0) as usize).min(count);
            ((middle - reach - MARGIN).floor().max(0.0) as usize).min(end)..end
        };
        let (columns, rows) = (span(cx, relief.width), span(cy, relief.height));
        let mut cover = Self {
            left: columns.start,
            top: rows.start,
            width: columns.len(),
            corners: vec![[CoverageSample::default(); 4]; columns.len() * rows.len()],
        };
        // How much of each cell the radar sees, none out of its sight.
        let seen: Vec<_> = rows
            .flat_map(|y| columns.clone().map(move |x| (x, y)))
            .map(|(x, y)| {
                let near = emitter.distance([x as f32 + 0.5, y as f32 + 0.5]) <= reach + MARGIN;
                let Some(cell) = relief.index(x, y).filter(|_| near) else {
                    return Sample::Outside;
                };
                if relief.blocks(cell, mast) {
                    return Sample::Blocked;
                }
                Sample::Ground(emitter.visible_share(relief, mast, cell))
            })
            .collect();
        // Test neighbouring slopes only inside this station's range. Loading a
        // radar on a large map should not walk all eight neighbours of every
        // cell on the other side of the map.
        let joins: Vec<_> = seen
            .iter()
            .enumerate()
            .map(|(own, sample)| match sample {
                Sample::Ground(_) => relief.joined(cover.cell(relief, own)),
                _ => 0,
            })
            .collect();
        let mut seen = cover.soften(&joins, &cover.soften(&joins, &seen));
        cover.drop_specks(&joins, emitter, &mut seen);
        for own in 0..seen.len() {
            let signal = cover.corners_of(relief, &seen, own);
            cover.corners[own] = signal.map(|signal| CoverageSample {
                signal,
                ground: signal,
            });
        }
        if f32::from(relief.highest) >= mast {
            cover.clip_to_ground(relief, mast, &seen);
        }
        cover.join_ramps(relief);
        cover.feather_shadows();
        cover
    }

    /// A distance transform of the shared vertices lets the green ease
    /// towards a blind spot just as it does at the end of the beam. Run
    /// once on the cached terrain, before applying the moving sector.
    fn feather_shadows(&mut self) {
        if self.corners.is_empty() {
            return;
        }
        // One unlit vertex seeds the fade. The padded border contributes
        // no shadows at the limits of the map or the cached window.
        let stride = self.width + 3;
        let rows = self.corners.len() / self.width + 3;
        let mut limit = vec![u8::MAX; rows * stride];
        let width = self.width;
        let vertices = |cell: usize| {
            let p = (1 + cell / width) * stride + 1 + cell % width;
            [p, p + 1, p + stride, p + stride + 1]
        };
        for (cell, samples) in self.corners.iter().enumerate() {
            for (sample, vertex) in samples.iter().zip(vertices(cell)) {
                if sample.ground < 128 {
                    limit[vertex] = 128;
                }
            }
        }
        let step = (255. / GROUND_EDGE).round() as u8;
        let diagonal = (std::f32::consts::SQRT_2 * 255. / GROUND_EDGE).round() as u8;
        // The same four neighbours in reverse order give the other half
        // of the eight-way distance transform.
        for _ in 0..2 {
            for y in 1..rows - 1 {
                for x in 1..stride - 1 {
                    let i = y * stride + x;
                    let above = i - stride;
                    let straight = limit[i - 1].min(limit[above]);
                    let slant = limit[above - 1].min(limit[above + 1]);
                    limit[i] = limit[i]
                        .min(straight.saturating_add(step))
                        .min(slant.saturating_add(diagonal));
                }
            }
            limit.reverse();
        }
        for (cell, samples) in self.corners.iter_mut().enumerate() {
            for (sample, vertex) in samples.iter_mut().zip(vertices(cell)) {
                sample.ground = sample.ground.min(limit[vertex]);
            }
        }
    }

    /// A shared height needs one contour value too. Only the projection
    /// takes the weaker side. Detection still uses the original terrain.
    fn join_ramps(&mut self, relief: &Relief) {
        let first = self.top * relief.width;
        let end = first + self.corners.len() / self.width * relief.width;
        let start = relief.ramps.partition_point(|r| r.cell < first);
        for ramp in relief.ramps[start..].iter().take_while(|r| r.cell < end) {
            let local = |cell: usize| self.index(cell % relief.width, cell / relief.width);
            let (Some(a), Some(b)) = (local(ramp.cell), local(ramp.other)) else {
                continue;
            };
            let low = self.corners[a][ramp.corner]
                .ground
                .min(self.corners[b][ramp.opposite].ground);
            self.corners[a][ramp.corner].ground = low;
            self.corners[b][ramp.opposite].ground = low;
        }
    }

    /// Bend the battlefield contour around the visible foot of a cliff.
    /// Do this when the tower's field changes, independent of zoom and
    /// scrolling. Never move a contact or a minimap boundary for the camera.
    fn clip_to_ground(&mut self, relief: &Relief, mast: f32, seen: &[Sample]) {
        // A cell contributes to the four nearest vertices on either axis.
        // Padding by one vertex on each side keeps map edges in bounds.
        const WEIGHTS: [u8; 4] = [1, 3, 3, 1];
        let stride = self.width + 3;
        let mut hidden = vec![0u8; stride * (seen.len() / self.width + 3)];
        for (own, &sample) in seen.iter().enumerate() {
            match sample {
                Sample::Outside => continue,
                Sample::Ground(_) if !relief.behind_cliff(self.cell(relief, own), mast) => continue,
                _ => {}
            }
            let start = own / self.width * stride + own % self.width;
            for (dy, wy) in WEIGHTS.into_iter().enumerate() {
                for (dx, wx) in WEIGHTS.into_iter().enumerate() {
                    hidden[start + dy * stride + dx] += wy * wx;
                }
            }
        }
        // Weights sum to 64. Leave room for the stroke and its feather on
        // the exposed side. A shared vertex gets the same limit on both tiles.
        for (own, corners) in self.corners.iter_mut().enumerate() {
            let start = (own / self.width + 1) * stride + own % self.width + 1;
            for (corner, offset) in corners.iter_mut().zip([0, 1, stride, stride + 1]) {
                let blocked = f32::from(hidden[start + offset]) / 64.0;
                let limit = (255.0 * (1.0 - 2.25 * blocked)).round().max(0.0) as u8;
                corner.ground = corner.signal.min(limit);
            }
        }
    }

    /// The cell of the map one of this cover's own is.
    fn cell(&self, relief: &Relief, own: usize) -> usize {
        (self.top + own / self.width) * relief.width + self.left + own % self.width
    }

    /// Index of a neighbour in this station's local window.
    fn beside(&self, own: usize, [dx, dy]: [isize; 2]) -> Option<usize> {
        let x = (own % self.width).checked_add_signed(dx)?;
        let y = (own / self.width).checked_add_signed(dy)?;
        let other = y * self.width + x;
        (x < self.width && other < self.corners.len()).then_some(other)
    }

    /// The wall contributes zero on the near side, so the contour turns
    /// along the foot of the cliff before the artwork can obscure it.
    /// No signal is blended back onto the blocked surface.
    fn soften(&self, joins: &[u16], seen: &[Sample]) -> Vec<Sample> {
        (0..seen.len())
            .map(|own| {
                if !matches!(seen[own], Sample::Ground(_)) {
                    return seen[own];
                }
                let connected = joins[own];
                let (mut sum, mut whole) = (0.0, 0.0);
                for (bit, &(step, weight)) in AROUND.iter().enumerate() {
                    let Some(other) = self.beside(own, step) else {
                        continue;
                    };
                    match seen[other] {
                        Sample::Blocked => whole += weight,
                        Sample::Ground(share) if connected & 1 << bit != 0 => {
                            sum += share * weight;
                            whole += weight;
                        }
                        _ => {}
                    }
                }
                Sample::Ground(sum / whole)
            })
            .collect()
    }

    /// Close small holes and drop small islands: a player reads the ground a
    /// radar sees at a glance. The holes go first, so that what lies in one
    /// doesn't count as an island.
    fn drop_specks(&self, joins: &[u16], emitter: Emitter, seen: &mut [Sample]) {
        for island in [false, true] {
            let mut visited = vec![false; seen.len()];
            let mut patch = Vec::new();
            for start in 0..seen.len() {
                let alike = |s| matches!(s, Sample::Ground(it) if (it >= 0.5) == island);
                if visited[start] || !alike(seen[start]) {
                    continue;
                }
                visited[start] = true;
                patch.clear();
                patch.push(start);
                let mut next = 0;
                while let Some(&own) = patch.get(next) {
                    next += 1;
                    let connected = joins[own];
                    for (bit, &([dx, dy], _)) in AROUND.iter().enumerate() {
                        if dx * dy == 0
                            && connected & 1 << bit != 0
                            && let Some(other) = self.beside(own, [dx, dy])
                            && !visited[other]
                            && alike(seen[other])
                        {
                            visited[other] = true;
                            patch.push(other);
                        }
                    }
                }
                // Whatever little it sees, a radar sees where it stands.
                let home = |&own: &usize| {
                    let (x, y) = (self.left + own % self.width, self.top + own / self.width);
                    emitter.distance([x as f32 + 0.5, y as f32 + 0.5]) < 1.0
                };
                if patch.len() < SPECK && !patch.iter().any(home) {
                    for &own in &patch {
                        if let Sample::Ground(it) = &mut seen[own] {
                            *it = if island { it.min(0.3) } else { it.max(0.7) };
                        }
                    }
                }
            }
        }
    }

    /// How much of the ground at each corner of a cell is seen. Only ground
    /// that meets there blends, so the edge runs along the foot of a cliff or
    /// its rim and never wavers over its face.
    fn corners_of(&self, relief: &Relief, seen: &[Sample], own: usize) -> [u8; 4] {
        if !matches!(seen[own], Sample::Ground(_)) {
            return [0; 4];
        }
        let cell = self.cell(relief, own);
        [0, 1, 2, 3].map(|corner| {
            let [right, down] = CORNERS[corner];
            let (mut sum, mut count, mut cut) = (0.0, 0.0, false);
            for step in [
                [right - 1, down - 1],
                [right, down - 1],
                [right - 1, down],
                [right, down],
            ] {
                let Some(other) = self.beside(own, step) else {
                    continue;
                };
                let share = match seen[other] {
                    Sample::Outside => continue,
                    Sample::Blocked => {
                        cut = true;
                        count += 1.0;
                        continue;
                    }
                    Sample::Ground(share) => share,
                };
                let there = self.cell(relief, other);
                if relief.meets(cell, corner, step, there) == Some(true) {
                    sum += share;
                    count += 1.0;
                } else {
                    cut |= share < 0.5;
                }
            }
            let share: f32 = sum / count;
            (share.clamp(0.0, if cut { CLIFF_CORNER } else { 1.0 }) * 255.0).round() as u8
        })
    }

    /// Blend common map vertices before the range mask. The windows move
    /// with the vehicle, so their row offsets need not match. Signal bytes
    /// for the minimap and contact checks are left intact.
    pub(super) fn fade_ground_from(&mut self, past: &Self, phase: f32) {
        let (Some(a), Some(b)) = (self.window(), past.window()) else {
            return;
        };
        let (left, right) = (a[0].max(b[0]), a[2].min(b[2]));
        if left > right {
            return;
        }
        let span = right - left + 1;
        for y in a[1].max(b[1])..=a[3].min(b[3]) {
            let here = (y - self.top) * self.width + left - self.left;
            let there = (y - past.top) * past.width + left - past.left;
            let row = &mut self.corners[here..here + span];
            for (to, from) in row.iter_mut().zip(&past.corners[there..there + span]) {
                for (to, from) in to.iter_mut().zip(from) {
                    if to.ground != from.ground {
                        let start = f32::from(from.ground);
                        to.ground = (start + (f32::from(to.ground) - start) * phase).round() as u8;
                    }
                }
            }
        }
    }

    /// Clip the cached terrain once for both projections. Interpolation
    /// affects only the high byte (ground). The low byte always follows
    /// the receiver's actual bearing for detection and the minimap.
    pub(super) fn limit_range(
        &mut self,
        emitter: Emitter,
        sector: Option<super::Sector>,
        drawn_bearing: Option<u16>,
    ) {
        // A half-plane on each side of the array. Their signed distance
        // crosses zero at the requested angle on any terrain elevation.
        let reach = sector.map_or(REACH, |sector| arc_reach(sector.degrees));
        let edges = sector.map(|sector| (sector.axis(), sector.half_angle().sin_cos()));
        let drawn_axis = drawn_bearing.map(super::steering::bearing_axis);
        for (own, corners) in self.corners.iter_mut().enumerate() {
            let x = (self.left + own % self.width) as f32;
            let y = (self.top + own / self.width) as f32;
            for (sample, [dx, dy]) in corners.iter_mut().zip(CORNERS) {
                let at = [x + dx as f32, y + dy as f32];
                let radius = reach - emitter.distance(at);
                let limit = |inside: f32, span: f32| ((0.5 + inside / span) * 255.0).round() as u8;
                let (signal, ground) = if let Some((axis, (sin, cos))) = edges {
                    let x = at[0] - emitter.center[0];
                    let y = at[1] - emitter.center[1];
                    let clip = |[fx, fy]: [f32; 2]| {
                        let along = x * fx + y * fy;
                        let side = (x * fy - y * fx).abs();
                        radius.min(along * sin - side * cos)
                    };
                    let signal = clip(axis);
                    (signal, drawn_axis.map_or(signal, clip))
                } else {
                    (radius, radius)
                };
                sample.signal = sample.signal.min(limit(signal, REACH_EDGE));
                sample.ground = sample.ground.min(limit(ground, GROUND_EDGE));
            }
        }
    }

    fn index(&self, x: usize, y: usize) -> Option<usize> {
        let x = x.checked_sub(self.left)?;
        let y = y.checked_sub(self.top)?;
        let index = y * self.width + x;
        (x < self.width && index < self.corners.len()).then_some(index)
    }

    fn at(&self, x: usize, y: usize) -> [u8; 4] {
        self.index(x, y)
            .map_or([0; 4], |i| self.corners[i].map(|c| c.signal))
    }

    pub(super) fn field(&self, revision: u64) -> CoverageField<'_> {
        CoverageField {
            origin: [self.left as u32, self.top as u32],
            width: self.width as u32,
            corners: &self.corners,
            revision,
        }
    }

    pub(super) fn empty_field(revision: u64) -> CoverageField<'static> {
        CoverageField {
            origin: [0, 0],
            width: 0,
            corners: &[],
            revision,
        }
    }

    /// Bilinear interpolation uses the exact same four bytes as the GPU.
    pub(super) fn sees(&self, [x, y]: [f32; 2]) -> bool {
        if !(0.0..=u16::MAX as f32).contains(&x) || !(0.0..=u16::MAX as f32).contains(&y) {
            return false;
        }
        let corners = self.at(x as usize, y as usize).map(f32::from);
        between(corners, [x.fract(), y.fract()]) >= 127.5
    }

    /// A contact can drift on its own terrace and up a slope, but never jump
    /// a cliff or wander through a blind spot. A raised unit keeps its lift.
    pub(super) fn estimate(
        &self,
        relief: &Relief,
        origin: [f32; 2],
        height: f32,
        error: [f32; 2],
    ) -> [f32; 3] {
        let floor = |at: [f32; 2]| {
            let [x, y] = at;
            let cell = relief.index(x as usize, y as usize)?;
            Some(relief.height_at(cell, [x.fract(), y.fract()]))
        };
        let [x, y] = origin;
        let Some(base) = floor(origin) else {
            return [x, y, height];
        };
        let limit = GROUND_LEVEL_HEIGHT_LEPTONS as f32;
        let mut out = [x, y, height];
        let mut previous = base;
        let mut good = 0.0;
        let mut bad = 1.0;
        // A measurement error is at most 1.5 cells. Subdivide into short
        // segments, then locate the last usable point if the edge was hit.
        for i in 1..=10 {
            let part = if bad < 1.0 || i > 6 {
                (good + bad) * 0.5
            } else {
                i as f32 / 6.0
            };
            let at = [x + error[0] * part, y + error[1] * part];
            if let Some(level) = floor(at)
                && (level - previous).abs() <= limit
                && self.sees(at)
            {
                good = part;
                previous = level;
                out = [at[0], at[1], height + level - base];
                if good == 1.0 {
                    break;
                }
            } else {
                bad = part;
            }
        }
        out
    }

    /// Inclusive bounds of the whole window, including the blind parts.
    fn window(&self) -> Option<[usize; 4]> {
        (!self.corners.is_empty()).then(|| {
            [
                self.left,
                self.top,
                self.left + self.width - 1,
                self.top + self.corners.len() / self.width - 1,
            ]
        })
    }

    /// Combine the stations in one allocation. Visit each station's own rows
    /// without repeatedly scanning the space between distant bases.
    pub(super) fn joined<'a>(covers: impl IntoIterator<Item = &'a Self>) -> Self {
        let covers: Vec<_> = covers
            .into_iter()
            .filter(|c| !c.corners.is_empty())
            .collect();
        if let [only] = covers.as_slice() {
            return (**only).clone();
        }
        let bounds = covers
            .iter()
            .filter_map(|cover| cover.window())
            .reduce(around_both);
        let Some([left, top, right, bottom]) = bounds else {
            return Self::default();
        };
        let width = right - left + 1;
        let mut corners = vec![[CoverageSample::default(); 4]; width * (bottom - top + 1)];
        for cover in covers {
            let start = (cover.top - top) * width + (cover.left - left);
            for (y, row) in cover.corners.chunks_exact(cover.width).enumerate() {
                let offset = start + y * width;
                for (dst, src) in corners[offset..offset + cover.width].iter_mut().zip(row) {
                    for i in 0..4 {
                        dst[i].signal = dst[i].signal.max(src[i].signal);
                        dst[i].ground = dst[i].ground.max(src[i].ground);
                    }
                }
            }
        }
        Self {
            left,
            top,
            width,
            corners,
        }
    }
}

/// The part of the map around two others, each its left, top, right and bottom.
fn around_both(a: [usize; 4], b: [usize; 4]) -> [usize; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

#[cfg(all(test, tests_app_presentation))]
#[path = "ground_tests.rs"]
mod tests;
