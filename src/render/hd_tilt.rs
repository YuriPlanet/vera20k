//! Pictures of a voxel unit tilted on a slope, made from its level ones.
//!
//! VERA-only presentation extension, part of HD art (docs/en/hd-art.md
//! "Voxel pictures"). A pack draws a unit level, from 32 headings
//! (`render::hd_voxel`). On a slope the unit shows other sides of itself,
//! which no shear of a level picture can. This module knows the unit's shape
//! from its VXL: it stands the shape on the slope, finds the model point
//! every pixel of the tilted unit shows, and takes that point's colour from
//! the level picture of the same heading, or from a neighbouring heading's
//! where the tilt uncovers a side that picture does not show.
//!
//! CPU only and free of shared state: the picture stream's workers run it
//! (`render::picture_stream::MadeFrames`). Nothing reaches `sim/`.

use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use glam::{Mat3, Mat4, Vec3};

use super::picture_atlas::{HdSource, PictureFrameStream};
use super::picture_stream::MadeFrames;
use crate::assets::hva_file::HvaFile;
use crate::assets::picture_file::{PICTURE_BYTES_MAX, PictureError, check_picture_storage};
use crate::assets::vxl_file::VxlFile;

/// Headings of a picture, as `hd_voxel::HEADINGS`.
const HEADINGS: usize = 32;
/// Neighbouring headings looked at on each side for an uncovered surface.
const REACH: usize = 9;
/// Level pictures kept decoded at once, over all models.
const DECODED_MODELS: usize = 8;
/// Farther than any model point: no surface.
const NONE: f32 = -1e9;

/// One outer face of a voxel in model space: a corner, two edges, and the
/// direction it looks.
struct Face {
    at: Vec3,
    edges: [Vec3; 2],
    normal: Vec3,
}

/// A model's surface at rest: the outer faces of all its voxels.
pub struct Shape {
    faces: Vec<Face>,
    /// The farthest a face reaches from the draw point.
    radius: f32,
}

impl Shape {
    /// Animation banks use identical voxel topology. Bound the first
    /// allocation, then check the actual surface capacity across all banks.
    pub(super) fn animation(
        parts: &[(&VxlFile, Option<&HvaFile>, i8)],
        banks: usize,
    ) -> Option<Arc<Vec<Self>>> {
        if banks == 0 {
            return None;
        }
        let voxels = parts
            .iter()
            .flat_map(|(vxl, _, _)| &vxl.limbs)
            .try_fold(0usize, |sum, limb| sum.checked_add(limb.voxels.len()))?;
        let face_bytes = size_of::<Face>() as u64;
        check_picture_storage((voxels as u64).saturating_mul(6 * face_bytes)).ok()?;
        let first = Self::new(parts, 0);
        let bytes = (first.faces.capacity() as u64)
            .saturating_mul(face_bytes)
            .saturating_add(size_of::<Self>() as u64);
        check_picture_storage(bytes.saturating_mul(banks as u64)).ok()?;
        let mut shapes = Vec::with_capacity(banks);
        shapes.push(first);
        shapes.extend((1..banks).map(|frame| Self::new(parts, frame as u32)));
        Some(Arc::new(shapes))
    }

    /// The surface of `parts`, each a VXL, its HVA and the pitch it rests at
    /// (a barrel's, in steps of 11.25 degrees), at animation frame `frame`.
    pub fn new(parts: &[(&VxlFile, Option<&HvaFile>, i8)], frame: u32) -> Self {
        let mut faces = Vec::new();
        for &(vxl, hva, pitch) in parts {
            let rest = super::vxl_raster::voxel_barrel_pitch(Mat4::IDENTITY, pitch);
            for (index, limb) in vxl.limbs.iter().enumerate() {
                let size = [limb.size_x, limb.size_y, limb.size_z].map(usize::from);
                if limb.voxels.is_empty() || size.contains(&0) {
                    continue;
                }
                let matrix = rest * super::vxl_raster::section_transform(limb, hva, frame, index);
                let cell = |x: usize, y: usize, z: usize| (z * size[1] + y) * size[0] + x;
                let mut full = vec![false; size[0] * size[1] * size[2]];
                for voxel in &limb.voxels {
                    let [x, y, z] = [voxel.x, voxel.y, voxel.z].map(usize::from);
                    if x < size[0] && y < size[1] && z < size[2] {
                        full[cell(x, y, z)] = true;
                    }
                }
                let axes = [Vec3::X, Vec3::Y, Vec3::Z];
                for voxel in &limb.voxels {
                    let place = [voxel.x, voxel.y, voxel.z].map(usize::from);
                    if (0..3).any(|axis| place[axis] >= size[axis]) {
                        continue;
                    }
                    for axis in 0..3 {
                        for far in [false, true] {
                            let mut next = place;
                            let inner = if far {
                                next[axis] += 1;
                                next[axis] < size[axis]
                            } else {
                                next[axis] > 0 && {
                                    next[axis] -= 1;
                                    true
                                }
                            };
                            if inner && full[cell(next[0], next[1], next[2])] {
                                continue;
                            }
                            let corner = Vec3::from_array(place.map(|v| v as f32))
                                + if far { axes[axis] } else { Vec3::ZERO };
                            let edges = [axes[(axis + 1) % 3], axes[(axis + 2) % 3]]
                                .map(|edge| matrix.transform_vector3(edge));
                            // Outward whatever the section's handedness: away
                            // from the voxel's own middle.
                            let out = matrix.transform_vector3(if far {
                                axes[axis]
                            } else {
                                -axes[axis]
                            });
                            let normal = edges[0].cross(edges[1]).normalize_or_zero();
                            faces.push(Face {
                                at: matrix.transform_point3(corner),
                                edges,
                                normal: if normal.dot(out) < 0.0 {
                                    -normal
                                } else {
                                    normal
                                },
                            });
                        }
                    }
                }
            }
        }
        let radius = faces
            .iter()
            .flat_map(|face| {
                let [a, b] = face.edges;
                [face.at, face.at + a, face.at + b, face.at + a + b]
            })
            .map(Vec3::length)
            .fold(0.0, f32::max);
        Self { faces, radius }
    }

    /// The rectangle the model covers through `camera`, from the draw point
    /// in game pixels: left, top, right, bottom. None for an empty model.
    fn bounds(&self, camera: Mat3) -> Option<[f32; 4]> {
        let mut out: Option<[f32; 4]> = None;
        for face in &self.faces {
            let [a, b] = face.edges;
            for point in [face.at, face.at + a, face.at + b, face.at + a + b] {
                let p = camera * point;
                let [l, t, r, d] = out.unwrap_or([p.x, -p.y, p.x, -p.y]);
                out = Some([l.min(p.x), t.min(-p.y), r.max(p.x), d.max(-p.y)]);
            }
        }
        out
    }
}

/// A rectangle of picture pixels, its first one `left`, `top` from the draw
/// point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    left: i32,
    top: i32,
    width: usize,
    height: usize,
}

impl Area {
    fn len(self) -> usize {
        self.width * self.height
    }

    /// The pixels at most `reach` columns and rows from pixel `index`.
    fn square(self, index: usize, reach: usize) -> impl Iterator<Item = usize> {
        let (x, y) = (index % self.width, index / self.width);
        let columns = x.saturating_sub(reach)..(x + reach + 1).min(self.width);
        (y.saturating_sub(reach)..(y + reach + 1).min(self.height))
            .flat_map(move |y| columns.clone().map(move |x| y * self.width + x))
    }

    /// Where the middle of pixel `index` is from the draw point.
    fn middle(self, index: usize) -> [f32; 2] {
        [
            (self.left + (index % self.width) as i32) as f32 + 0.5,
            (self.top + (index / self.width) as i32) as f32 + 0.5,
        ]
    }
}

/// What each pixel of an area shows of a model: the model point, and its
/// depth toward the viewer ([`NONE`] where there is none).
struct Seen {
    points: Vec<Vec3>,
    depth: Vec<f32>,
}

/// Draw `shape` through `camera` at `scale` pixels a game pixel, moved by
/// `shift` pixels.
fn raster(shape: &Shape, camera: Mat3, scale: f32, shift: [f32; 2], area: Area) -> Seen {
    let mut seen = Seen {
        points: vec![Vec3::ZERO; area.len()],
        depth: vec![NONE; area.len()],
    };
    for face in &shape.faces {
        if (camera * face.normal).z <= 1e-4 {
            continue;
        }
        let at = camera * face.at;
        let [a, b] = face.edges.map(|edge| camera * edge);
        let (x, y) = (
            at.x * scale + shift[0] - area.left as f32,
            -at.y * scale + shift[1] - area.top as f32,
        );
        let (ax, ay, bx, by) = (a.x * scale, -a.y * scale, b.x * scale, -b.y * scale);
        let turn = ax * by - ay * bx;
        if turn.abs() < 1e-6 {
            continue;
        }
        let span = |from: f32, p: f32, q: f32, side: usize| {
            let low = from + p.min(0.0) + q.min(0.0);
            let high = from + p.max(0.0) + q.max(0.0);
            (
                (low - 0.5).ceil().max(0.0) as usize,
                ((high - 0.5).floor() + 1.0).clamp(0.0, side as f32) as usize,
            )
        };
        let (left, right) = span(x, ax, bx, area.width);
        let (top, bottom) = span(y, ay, by, area.height);
        for row in top..bottom {
            for column in left..right {
                let (dx, dy) = (column as f32 + 0.5 - x, row as f32 + 0.5 - y);
                let u = (dx * by - dy * bx) / turn;
                let v = (ax * dy - ay * dx) / turn;
                if !(-1e-4..=1.0001).contains(&u) || !(-1e-4..=1.0001).contains(&v) {
                    continue;
                }
                let depth = at.z + a.z * u + b.z * v;
                let index = row * area.width + column;
                if depth > seen.depth[index] {
                    seen.depth[index] = depth;
                    seen.points[index] = face.at + face.edges[0] * u + face.edges[1] * v;
                }
            }
        }
    }
    seen
}

/// The voxel steps of `seen` evened out: each point the mean of its
/// neighbours on the same surface, weighed by how near they are on the
/// picture and on the model.
fn even(seen: &Seen, area: Area) -> Vec<Vec3> {
    const RADIUS: i32 = 4;
    let mut taps = Vec::new();
    for dy in -RADIUS..=RADIUS {
        for dx in -RADIUS..=RADIUS {
            let far = dx * dx + dy * dy;
            if far <= RADIUS * RADIUS {
                let far = far as f32;
                // A surface seen aslant runs away with the distance.
                let same = 1.0 / (2.0 * 1.5 * 1.5 * (1.0 + far / 8.0));
                taps.push((dx, dy, (-far / (2.0 * 2.2 * 2.2)).exp(), same));
            }
        }
    }
    let (width, height) = (area.width as i32, area.height as i32);
    let mut out = seen.points.clone();
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as usize;
            if seen.depth[index] == NONE {
                continue;
            }
            let own = seen.points[index];
            let (mut sum, mut weight) = (Vec3::ZERO, 0.0);
            for &(dx, dy, near, same) in &taps {
                let (px, py) = (x + dx, y + dy);
                if px < 0 || py < 0 || px >= width || py >= height {
                    continue;
                }
                let other = (py * width + px) as usize;
                if seen.depth[other] == NONE {
                    continue;
                }
                let point = seen.points[other];
                let apart = point.distance_squared(own) * same;
                // Another surface: less than a thousandth.
                if apart > 7.0 {
                    continue;
                }
                let w = near * (-apart).exp();
                sum += point * w;
                weight += w;
            }
            out[index] = sum / weight.max(1e-9);
        }
    }
    out
}

/// One side of a Gaussian of `sigma` pixels, from its middle to three sigmas.
fn gaussian(sigma: f32) -> Vec<f32> {
    let radius = (sigma * 3.0).ceil() as usize;
    let mut kernel: Vec<f32> = (0..=radius)
        .map(|step| (-((step * step) as f32) / (2.0 * sigma * sigma)).exp())
        .collect();
    let total = kernel[0] + 2.0 * kernel[1..].iter().sum::<f32>();
    kernel.iter_mut().for_each(|weight| *weight /= total);
    kernel
}

/// `values` blurred by a Gaussian of `sigma` pixels, nothing beyond the area.
fn blur(values: &[f32], area: Area, sigma: f32) -> Vec<f32> {
    let kernel = gaussian(sigma);
    let (width, height) = (area.width, area.height);
    let mut across = vec![0.0; values.len()];
    for y in 0..height {
        let row = &values[y * width..(y + 1) * width];
        let out = &mut across[y * width..(y + 1) * width];
        // Whole shifted rows at a time, which the compiler makes SIMD of.
        for (step, &weight) in kernel.iter().enumerate().take(width) {
            for (out, value) in out[step..].iter_mut().zip(row) {
                *out += value * weight;
            }
            if step > 0 {
                for (out, value) in out.iter_mut().zip(&row[step..]) {
                    *out += value * weight;
                }
            }
        }
    }
    let mut out = vec![0.0; values.len()];
    for y in 0..height {
        for (step, &weight) in kernel.iter().enumerate() {
            let mut add = |from: usize| {
                let row = &across[from * width..(from + 1) * width];
                for (out, value) in out[y * width..(y + 1) * width].iter_mut().zip(row) {
                    *out += value * weight;
                }
            };
            if step == 0 {
                add(y);
                continue;
            }
            if y >= step {
                add(y - step);
            }
            if y + step < height {
                add(y + step);
            }
        }
    }
    out
}

/// What [`blur`] by the Gaussian `kernel` makes of pixel `at` of each of
/// `values`.
fn smoothed_at(values: [&[f32]; 3], area: Area, at: usize, kernel: &[f32]) -> [f32; 3] {
    let (x, y) = (at % area.width, at / area.width);
    let reach = kernel.len() - 1;
    let mut out = [0.0; 3];
    for near_y in y.saturating_sub(reach)..(y + reach + 1).min(area.height) {
        let down = kernel[near_y.abs_diff(y)];
        for near_x in x.saturating_sub(reach)..(x + reach + 1).min(area.width) {
            let weight = down * kernel[near_x.abs_diff(x)];
            let near = near_y * area.width + near_x;
            for (out, values) in out.iter_mut().zip(values) {
                *out += values[near] * weight;
            }
        }
    }
    out
}

/// For every pixel the nearest one `inside` holds (exact, Felzenszwalb and
/// Huttenlocher's lower envelope) and the squared distance to it; a huge
/// distance when there is none.
fn nearest(inside: &[bool], area: Area) -> (Vec<f32>, Vec<u32>) {
    const FAR: f32 = 1e12;
    let (width, height) = (area.width, area.height);
    let mut distance: Vec<f32> = inside
        .iter()
        .map(|&it| if it { 0.0 } else { FAR })
        .collect();
    let mut from: Vec<u32> = (0..inside.len() as u32).collect();
    let longest = width.max(height);
    let (mut line, mut label) = (vec![0.0; longest], vec![0u32; longest]);
    let (mut vertex, mut border) = (vec![0usize; longest], vec![0.0f32; longest + 1]);
    let mut pass = |start: usize, step: usize, count: usize| {
        for i in 0..count {
            line[i] = distance[start + i * step];
            label[i] = from[start + i * step];
        }
        let meet = |p: usize, q: usize, line: &[f32]| {
            ((line[q] + (q * q) as f32) - (line[p] + (p * p) as f32)) / (2 * (q - p)) as f32
        };
        let mut top = 0;
        vertex[0] = 0;
        border[0] = f32::NEG_INFINITY;
        border[1] = f32::INFINITY;
        for q in 1..count {
            let mut at = meet(vertex[top], q, &line);
            while at <= border[top] {
                top -= 1;
                at = meet(vertex[top], q, &line);
            }
            top += 1;
            vertex[top] = q;
            border[top] = at;
            border[top + 1] = f32::INFINITY;
        }
        let mut at = 0;
        for i in 0..count {
            while border[at + 1] < i as f32 {
                at += 1;
            }
            let p = vertex[at];
            let off = i as f32 - p as f32;
            distance[start + i * step] = (line[p] + off * off).min(FAR);
            from[start + i * step] = label[p];
        }
    };
    for x in 0..width {
        pass(x, width, height);
    }
    for y in 0..height {
        pass(y * width, 1, width);
    }
    (distance, from)
}

/// The pixels of `new` that a 3x3 cross of them covers.
fn opened(new: &[usize], area: Area) -> Vec<usize> {
    let mut inside = vec![false; area.len()];
    new.iter().for_each(|&at| inside[at] = true);
    let mut out = Vec::with_capacity(new.len());
    let mut kept = vec![false; area.len()];
    for &at in new {
        let (x, y) = (at % area.width, at / area.width);
        if x == 0 || y == 0 || x + 1 == area.width || y + 1 == area.height {
            continue;
        }
        let cross = [at, at - 1, at + 1, at - area.width, at + area.width];
        if cross.iter().all(|&at| inside[at]) {
            for at in cross {
                if !std::mem::replace(&mut kept[at], true) {
                    out.push(at);
                }
            }
        }
    }
    out
}

/// The connected parts of `inside`: each pixel's part (0 outside, else from
/// 1) and the parts' sizes.
fn parts(inside: &[bool], area: Area) -> (Vec<u32>, Vec<usize>) {
    let mut part = vec![0u32; inside.len()];
    let mut sizes = Vec::new();
    let mut open = Vec::new();
    for start in 0..inside.len() {
        if !inside[start] || part[start] != 0 {
            continue;
        }
        let name = sizes.len() as u32 + 1;
        let mut size = 0;
        part[start] = name;
        open.push(start);
        while let Some(index) = open.pop() {
            size += 1;
            let (x, y) = (index % area.width, index / area.width);
            let mut visit = |next: usize| {
                if inside[next] && part[next] == 0 {
                    part[next] = name;
                    open.push(next);
                }
            };
            if x > 0 {
                visit(index - 1);
            }
            if x + 1 < area.width {
                visit(index + 1);
            }
            if y > 0 {
                visit(index - area.width);
            }
            if y + 1 < area.height {
                visit(index + area.width);
            }
        }
        sizes.push(size);
    }
    (part, sizes)
}

/// One level picture, cropped to what it draws.
struct LevelFrame {
    area: Area,
    /// Straight colour, and 255 in the fourth for a house-colour pixel.
    color: Vec<[u8; 4]>,
    /// How far inside the outline each pixel is, in sixteenths of a pixel.
    deep: Vec<u8>,
    /// What the model shows there, made when first needed.
    view: OnceLock<LevelView>,
}

/// The model as a level picture shows it.
struct LevelView {
    /// How far the painted picture stands from the model's own place.
    shift: [f32; 2],
    /// The model's depth at each pixel, the farthest of its 3x3.
    depth: Vec<f32>,
}

/// A model's level pictures, decoded.
struct Level {
    /// Descriptors and cropped frame data, including the lazy depth maps.
    bytes: u64,
    frames: Vec<Option<LevelFrame>>,
    /// How bright the painted outline is against the inside, by its distance
    /// from the edge in whole pixels.
    edge: [f32; 5],
    scale: u32,
}

impl Level {
    fn read(source: &HdSource) -> Option<Self> {
        let mut stream = PictureFrameStream::new(&source.bytes).ok()?;
        let [width, height] = stream.size().map(|side| side as usize);
        let mut bytes = (stream.frame_count() as u64)
            .saturating_mul(size_of::<Option<LevelFrame>>() as u64);
        check_picture_storage(bytes).ok()?;
        let mut frames = Vec::with_capacity(stream.frame_count());
        while let Some(frame) = stream.next_frame() {
            let (rgba, mask) = frame.ok()?;
            frames.push(LevelFrame::cut(rgba, mask, width, height, &mut bytes).ok()?);
        }
        let edge = outline_light(&frames);
        Some(Self {
            bytes,
            frames,
            edge,
            scale: source.scale,
        })
    }
}

impl LevelFrame {
    /// The drawn rectangle of one decoded picture with a clear pixel around.
    fn cut(
        rgba: &[u8],
        mask: Option<&[u8]>,
        width: usize,
        height: usize,
        retained: &mut u64,
    ) -> Result<Option<Self>, PictureError> {
        let solid = |x: usize, y: usize| rgba[(y * width + x) * 4 + 3] >= 128;
        let (mut left, mut top, mut right, mut bottom) = (width, height, 0, 0);
        for y in 0..height {
            for x in 0..width {
                if solid(x, y) {
                    (left, top) = (left.min(x), top.min(y));
                    (right, bottom) = (right.max(x + 1), bottom.max(y + 1));
                }
            }
        }
        if left >= right {
            return Ok(None);
        }
        (left, top) = (left.saturating_sub(1), top.saturating_sub(1));
        (right, bottom) = ((right + 1).min(width), (bottom + 1).min(height));
        let area = Area {
            left: left as i32 - (width / 2) as i32,
            top: top as i32 - (height / 2) as i32,
            width: right - left,
            height: bottom - top,
        };
        // A cropped texel has RGBA, outline depth and a lazily built f32
        // model depth. Reserve all three before growing the retained set.
        let stride = (size_of::<[u8; 4]>() + size_of::<u8>() + size_of::<f32>()) as u64;
        let bytes = retained.saturating_add((area.len() as u64).saturating_mul(stride));
        check_picture_storage(bytes)?;
        *retained = bytes;
        let mut color = Vec::with_capacity(area.len());
        let mut clear = Vec::with_capacity(area.len());
        for y in top..bottom {
            for x in left..right {
                let at = (y * width + x) * 4;
                let house = mask.is_some_and(|mask| mask[at] >= 128);
                color.push([
                    rgba[at],
                    rgba[at + 1],
                    rgba[at + 2],
                    if house { 255 } else { 0 },
                ]);
                clear.push(!solid(x, y));
            }
        }
        let deep = nearest(&clear, area).0;
        let deep = deep
            .into_iter()
            .map(|far| (far.sqrt() * 16.0).round().min(255.0) as u8)
            .collect();
        Ok(Some(Self {
            area,
            color,
            deep,
            view: OnceLock::new(),
        }))
    }

    /// How far inside the outline `pixel` is, in pixels, up to about 16.
    fn deep(&self, pixel: usize) -> f32 {
        f32::from(self.deep[pixel]) / 16.0
    }

    /// The model as this picture shows it, through level camera `camera`.
    fn view(&self, shape: &Shape, camera: Mat3, scale: f32) -> &LevelView {
        self.view.get_or_init(|| {
            let seen = raster(shape, camera, scale, [0.0; 2], self.area);
            let inside: Vec<bool> = seen.depth.iter().map(|&depth| depth != NONE).collect();
            let shift = self.stand(&inside);
            let seen = raster(shape, camera, scale, shift, self.area);
            let (width, height) = (self.area.width, self.area.height);
            let depth = (0..self.area.len())
                .map(|index| {
                    let (x, y) = (index % width, index / width);
                    let mut far = f32::INFINITY;
                    for near_y in y.saturating_sub(1)..(y + 2).min(height) {
                        for near_x in x.saturating_sub(1)..(x + 2).min(width) {
                            let depth = seen.depth[near_y * width + near_x];
                            if depth != NONE {
                                far = far.min(depth);
                            }
                        }
                    }
                    if far.is_finite() { far } else { NONE }
                })
                .collect();
            LevelView { shift, depth }
        })
    }

    /// How far the painting has to be from the model's outline `inside` to
    /// cover it best: the painted cells and the model do not share an exact
    /// middle. Whole pixels first, then between them.
    fn stand(&self, inside: &[bool]) -> [f32; 2] {
        let (width, height) = (self.area.width as i32, self.area.height as i32);
        let cover = |dx: i32, dy: i32, step: usize| -> f32 {
            let mut both = 0;
            for y in (0..height).step_by(step) {
                for x in (0..width).step_by(step) {
                    let (mx, my) = (x - dx, y - dy);
                    both += i32::from(
                        self.deep[(y * width + x) as usize] > 0
                            && mx >= 0
                            && my >= 0
                            && mx < width
                            && my < height
                            && inside[(my * width + mx) as usize],
                    );
                }
            }
            both as f32
        };
        let best = |middle: [i32; 2], reach: i32, by: i32, step: usize| {
            let mut best = (f32::NEG_INFINITY, middle);
            for dy in -reach..=reach {
                for dx in -reach..=reach {
                    let at = [middle[0] + dx * by, middle[1] + dy * by];
                    // The nearest of equals.
                    let score =
                        cover(at[0], at[1], step) - 1e-3 * (at[0] * at[0] + at[1] * at[1]) as f32;
                    if score > best.0 {
                        best = (score, at);
                    }
                }
            }
            best.1
        };
        let [x, y] = best(best([0, 0], 3, 2, 2), 2, 1, 1);
        let between = |low: f32, middle: f32, high: f32| {
            let bend = low - 2.0 * middle + high;
            if bend < -1e-3 {
                (0.5 * (low - high) / bend).clamp(-0.5, 0.5)
            } else {
                0.0
            }
        };
        let middle = cover(x, y, 1);
        [
            x as f32 + between(cover(x - 1, y, 1), middle, cover(x + 1, y, 1)),
            y as f32 + between(cover(x, y - 1, 1), middle, cover(x, y + 1, 1)),
        ]
    }

    /// The colour `x`, `y` from the draw point between pixels (Catmull-Rom),
    /// and how much house colour is there.
    fn sample(&self, x: f32, y: f32) -> ([f32; 3], f32) {
        let (x, y) = (
            x - self.area.left as f32 - 0.5,
            y - self.area.top as f32 - 0.5,
        );
        let (column, row) = (x.floor(), y.floor());
        let weights = |t: f32| {
            let (t2, t3) = (t * t, t * t * t);
            [
                0.5 * (-t3 + 2.0 * t2 - t),
                0.5 * (3.0 * t3 - 5.0 * t2 + 2.0),
                0.5 * (-3.0 * t3 + 4.0 * t2 + t),
                0.5 * (t3 - t2),
            ]
        };
        let (wx, wy) = (weights(x - column), weights(y - row));
        let (mut color, mut house) = ([0.0; 3], 0.0);
        for (dy, wy) in wy.into_iter().enumerate() {
            let py = (row as i32 + dy as i32 - 1).clamp(0, self.area.height as i32 - 1) as usize;
            for (dx, wx) in wx.into_iter().enumerate() {
                let px =
                    (column as i32 + dx as i32 - 1).clamp(0, self.area.width as i32 - 1) as usize;
                let texel = self.color[py * self.area.width + px];
                let weight = wx * wy;
                for channel in 0..3 {
                    color[channel] += f32::from(texel[channel]) * weight;
                }
                house += f32::from(texel[3]) * weight;
            }
        }
        (color.map(|value| value.clamp(0.0, 255.0)), house / 255.0)
    }

    /// The pixel holding the point `x`, `y` from the draw point.
    fn pixel(&self, x: f32, y: f32) -> Option<usize> {
        let (x, y) = (
            x.floor() as i32 - self.area.left,
            y.floor() as i32 - self.area.top,
        );
        (x >= 0 && y >= 0 && x < self.area.width as i32 && y < self.area.height as i32)
            .then(|| y as usize * self.area.width + x as usize)
    }
}

/// How bright the dark line around the painted unit is, pixel by pixel from
/// the edge, against the paint inside it: full from the fifth pixel.
fn outline_light(frames: &[Option<LevelFrame>]) -> [f32; 5] {
    let mut sums = [(0.0f64, 0u32); 7];
    for frame in frames.iter().flatten() {
        for (pixel, texel) in frame.color.iter().enumerate() {
            let deep = frame.deep(pixel);
            if deep > 0.0 {
                let light = texel[0].max(texel[1]).max(texel[2]);
                let sum = &mut sums[((deep - 0.5).floor().max(0.0) as usize).min(6)];
                *sum = (sum.0 + f64::from(light), sum.1 + 1);
            }
        }
    }
    let mean = |range: std::ops::Range<usize>| {
        let (sum, count) = sums[range]
            .iter()
            .fold((0.0, 0), |(sum, count), it| (sum + it.0, count + it.1));
        (sum / f64::from(count.max(1))) as f32
    };
    let inside = mean(3..7).max(1.0);
    let mut light = [1.0f32; 5];
    for (step, light) in light.iter_mut().enumerate().take(3) {
        *light = (mean(step..step + 1) / inside).clamp(0.0, 1.0);
    }
    for step in 1..5 {
        light[step] = light[step].max(light[step - 1]);
    }
    light
}

/// A finished picture of an area: straight RGBA, and where it takes the
/// owner's colour.
struct Drawn {
    color: Vec<[u8; 4]>,
    house: Vec<bool>,
}

/// A level picture as a tilted one takes colours from it.
struct Source<'a> {
    frame: &'a LevelFrame,
    view: &'a LevelView,
    camera: Mat3,
    scale: f32,
}

impl Source<'_> {
    /// Where the model's `point` is on the picture and the pixel there, when
    /// the picture shows it: nothing of the model stands before it.
    fn place(&self, point: Vec3) -> Option<(f32, f32, usize)> {
        let p = self.camera * point;
        let (x, y) = (
            p.x * self.scale + self.view.shift[0],
            -p.y * self.scale + self.view.shift[1],
        );
        let pixel = self.frame.pixel(x, y)?;
        let nearest = self.view.depth[pixel];
        (nearest != NONE && p.z > nearest - 1.5).then_some((x, y, pixel))
    }
}

/// What a level picture offers one pixel of a tilted one.
struct Offered {
    at: usize,
    deep: f32,
    color: [f32; 3],
    house: f32,
}

/// What one level picture offers a tilted one.
struct Offer<'a> {
    rank: u8,
    source: Source<'a>,
    pixels: Vec<Offered>,
}

/// A tilted picture as it fills up.
struct Filling {
    area: Area,
    /// The model point each pixel shows, where `hit` says it shows one.
    points: Vec<Vec3>,
    hit: Vec<bool>,
    color: Vec<[f32; 3]>,
    house: Vec<f32>,
    /// Which offer coloured each pixel, `u8::MAX` for none yet.
    taken: Vec<u8>,
}

/// Draw `shape` through `camera` from the level pictures of animation bank
/// `bank`, as a unit facing step `step`; `level(step)` is the level camera.
/// `reach` is how many neighbouring headings on each side may fill sides that
/// `step` does not show; `shift_weight` scales the level painting's screen
/// shift (`1.0` for ground slopes, `cos(pitch)` for pitched bodies so shallow
/// pitches meet the level picture seamlessly while vertical ones centre).
#[allow(clippy::too_many_arguments)]
fn draw(
    shape: &Shape,
    level: &Level,
    bank: usize,
    step: usize,
    camera: Mat3,
    level_camera: &dyn Fn(usize) -> Mat3,
    reach: usize,
    shift_weight: f32,
    area: Area,
) -> Option<Drawn> {
    let scale = level.scale as f32;
    let frame_of = |step: usize| {
        level
            .frames
            .get(bank * HEADINGS + (step + 4) % HEADINGS)?
            .as_ref()
    };
    let own = frame_of(step)?;
    let shift = if shift_weight > 0.0 {
        let [sx, sy] = own.view(shape, level_camera(step), scale).shift;
        [sx * shift_weight, sy * shift_weight]
    } else {
        [0.0; 2]
    };
    let seen = raster(shape, camera, scale, shift, area);
    let points = even(&seen, area);
    let hit: Vec<bool> = seen.depth.iter().map(|&depth| depth != NONE).collect();
    let count = hit.iter().filter(|&&hit| hit).count();
    if count == 0 {
        return None;
    }
    let of = |inside: &[bool]| -> Vec<f32> {
        inside
            .iter()
            .map(|&it| if it { 1.0 } else { 0.0 })
            .collect()
    };
    let hit_map = of(&hit);
    // The outline is the tilted model's, its steps evened out.
    let solid: Vec<bool> = blur(&hit_map, area, 1.8)
        .into_iter()
        .map(|near| near > 0.32)
        .collect();
    let (part, sizes) = parts(&solid, area);
    let largest = sizes
        .iter()
        .enumerate()
        .max_by_key(|&(_, size)| size)
        .map(|(index, _)| index as u32 + 1)?;
    let solid: Vec<bool> = part.iter().map(|&part| part == largest).collect();
    let around = blur(&hit_map, area, 2.0);
    let close = blur(&hit_map, area, 1.6);

    let mut filling = Filling {
        area,
        points,
        hit,
        color: vec![[0.0; 3]; area.len()],
        house: vec![0.0; area.len()],
        taken: vec![u8::MAX; area.len()],
    };
    let mut offers: Vec<Offer> = Vec::new();
    let half = HEADINGS / 2;
    let pairs = reach.min(half - 1);
    let opposite = (reach >= half).then_some((step + half) % HEADINGS);
    let order = std::iter::once(step)
        .chain((1..=pairs).flat_map(|away| {
            [
                (step + away) % HEADINGS,
                (step + HEADINGS - away) % HEADINGS,
            ]
        }))
        .chain(opposite);
    for (rank, view_step) in order.enumerate() {
        // A hundredth of the unit left over is filled from around it.
        if rank > 0 && filling.left() * 100 < count {
            break;
        }
        let Some(frame) = frame_of(view_step) else {
            continue;
        };
        let camera = level_camera(view_step);
        let mut offer = Offer {
            rank: rank as u8,
            source: Source {
                frame,
                view: frame.view(shape, camera, scale),
                camera,
                scale,
            },
            pixels: Vec::new(),
        };
        offer.pixels = filling.offered(&offer.source, rank == 0, &around, &close);
        filling.take(&offer, 3.0);
        offers.push(offer);
    }
    // What only pixels near a painted outline show.
    for offer in &offers {
        filling.take(offer, 1.8);
    }
    let Filling {
        color,
        house,
        taken,
        ..
    } = filling;
    if taken.iter().all(|&rank| rank == u8::MAX) {
        return None;
    }
    Some(finish(level, color, house, taken, solid, area))
}

impl Filling {
    /// Pixels that show the model and have no colour yet.
    fn left(&self) -> usize {
        let free = |(&hit, &taken): (&bool, &u8)| hit && taken == u8::MAX;
        self.hit
            .iter()
            .zip(&self.taken)
            .filter(|&it| free(it))
            .count()
    }

    /// What `source` offers the pixels with no colour yet. Where it shows a
    /// pixel's model point is smoothed over the pixels around, `around` and
    /// `close` the model's own outline blurred. The tilted unit's own heading
    /// (`own`) colours nearly all of it and is looked up everywhere; another
    /// only near the model points it shows, which are few.
    fn offered(&self, source: &Source, own: bool, around: &[f32], close: &[f32]) -> Vec<Offered> {
        const SMOOTH: f32 = 1.6;
        let area = self.area;
        let mut shown = vec![0.0f32; area.len()];
        let mut moves = [vec![0.0f32; area.len()], vec![0.0f32; area.len()]];
        let mut wanted = Vec::new();
        let mut asked = vec![own; area.len()];
        for at in 0..area.len() {
            if !self.hit[at] {
                continue;
            }
            let Some((x, y, pixel)) = source.place(self.points[at]) else {
                continue;
            };
            let [mx, my] = area.middle(at);
            shown[at] = 1.0;
            (moves[0][at], moves[1][at]) = (x - mx, y - my);
            if !own && self.taken[at] == u8::MAX && source.frame.deep(pixel) > 1.8 {
                wanted.push(at);
            }
        }
        if own {
            wanted.extend(0..area.len());
        } else {
            for at in std::mem::take(&mut wanted) {
                for near in area.square(at, 3) {
                    if self.taken[near] == u8::MAX && !std::mem::replace(&mut asked[near], true) {
                        wanted.push(near);
                    }
                }
            }
        }
        let kernel = gaussian(SMOOTH);
        let smooth = |at: usize| smoothed_at([&shown, &moves[0], &moves[1]], area, at, &kernel);
        let whole =
            own.then(|| [&shown, &moves[0], &moves[1]].map(|values| blur(values, area, SMOOTH)));
        let enough = if own { 0.4 } else { 0.55 };
        let mut offered = Vec::new();
        for at in wanted {
            if around[at] <= 0.25 {
                continue;
            }
            let [weight, move_x, move_y] = match &whole {
                Some(values) => [values[0][at], values[1][at], values[2][at]],
                None => smooth(at),
            };
            if weight / close[at].max(1e-3) <= enough {
                continue;
            }
            let [mx, my] = area.middle(at);
            let (x, y) = (mx + move_x / weight, my + move_y / weight);
            let Some(pixel) = source.frame.pixel(x, y) else {
                continue;
            };
            let deep = source.frame.deep(pixel);
            if deep > 1.8 {
                let (color, house) = source.frame.sample(x, y);
                offered.push(Offered {
                    at,
                    deep,
                    color,
                    house,
                });
            }
        }
        offered
    }

    /// Give the pixels nothing has coloured yet `offer`'s colours from at
    /// least `deep` pixels inside its picture. A neighbouring heading's light
    /// is first brought to what the pixels around already have.
    fn take(&mut self, offer: &Offer, deep: f32) {
        let free = |it: &&Offered| it.deep > deep && self.taken[it.at] == u8::MAX;
        let mut new: Vec<(&Offered, f32)> = offer
            .pixels
            .iter()
            .filter(free)
            .map(|it| (it, 1.0))
            .collect();
        if offer.rank > 0 {
            let at: Vec<usize> = new.iter().map(|(it, _)| it.at).collect();
            let mut kept = vec![false; self.area.len()];
            opened(&at, self.area)
                .into_iter()
                .for_each(|at| kept[at] = true);
            new.retain(|(it, _)| kept[it.at]);
            let mut light = Light::new(self, &offer.source, deep);
            for (it, gain) in &mut new {
                *gain = light.gain(it.at);
            }
        }
        for (it, gain) in new {
            self.color[it.at] = it.color.map(|value| (value * gain).min(255.0));
            self.house[it.at] = it.house;
            self.taken[it.at] = offer.rank;
        }
    }
}

/// How much brighter what a tilted picture has is than what a level picture
/// shows in the same places.
struct Light<'a> {
    filling: &'a Filling,
    source: &'a Source<'a>,
    deep: f32,
    /// Both lights at every third pixel that has them, looked up once.
    both: std::collections::HashMap<usize, Option<[f32; 2]>>,
    /// The gain of each square of pixels, worked out once.
    gains: std::collections::HashMap<[usize; 2], f32>,
}

impl<'a> Light<'a> {
    const STEP: usize = 3;
    const SQUARE: usize = 4;
    const SIGMA: f32 = 7.0;

    fn new(filling: &'a Filling, source: &'a Source<'a>, deep: f32) -> Self {
        Self {
            filling,
            source,
            deep,
            both: Default::default(),
            gains: Default::default(),
        }
    }

    /// The gain at pixel `at`, 1 where the two pictures share nothing near.
    fn gain(&mut self, at: usize) -> f32 {
        let width = self.filling.area.width;
        let square = [at % width / Self::SQUARE, at / width / Self::SQUARE];
        if let Some(&gain) = self.gains.get(&square) {
            return gain;
        }
        let middle = square.map(|side| (side * Self::SQUARE + Self::SQUARE / 2) as i32);
        let reach = (Self::SIGMA * 3.0) as i32;
        let side = |middle: i32, count: usize| {
            let low = (middle - reach).max(0) as usize;
            let high = ((middle + reach + 1).max(0) as usize).min(count);
            (low.next_multiple_of(Self::STEP)..high).step_by(Self::STEP)
        };
        let (mut weight, mut have, mut offered, mut all) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for y in side(middle[1], self.filling.area.height) {
            for x in side(middle[0], width) {
                let (dx, dy) = (x as i32 - middle[0], y as i32 - middle[1]);
                let near =
                    (-((dx * dx + dy * dy) as f32) / (2.0 * Self::SIGMA * Self::SIGMA)).exp();
                all += near;
                if let Some([a, b]) = self.lights(y * width + x) {
                    weight += near;
                    have += a * near;
                    offered += b * near;
                }
            }
        }
        let gain = if weight > 0.01 * all {
            ((have / weight + 4.0) / (offered / weight + 4.0)).clamp(0.75, 1.35)
        } else {
            1.0
        };
        self.gains.insert(square, gain);
        gain
    }

    /// The light pixel `at` has and the one its model point has on the level
    /// picture, when it has both.
    fn lights(&mut self, at: usize) -> Option<[f32; 2]> {
        let (filling, source, deep) = (self.filling, self.source, self.deep);
        *self.both.entry(at).or_insert_with(|| {
            if !filling.hit[at] || filling.taken[at] == u8::MAX {
                return None;
            }
            let (x, y, pixel) = source.place(filling.points[at])?;
            let light = |color: [f32; 3]| (color[0] + color[1] + color[2]) / 3.0;
            (source.frame.deep(pixel) > deep)
                .then(|| [light(filling.color[at]), light(source.frame.sample(x, y).0)])
        })
    }
}

/// Fill what no picture showed from around it, soften the seams between
/// pictures, draw the dark outline and clean the house colour's edges.
fn finish(
    level: &Level,
    mut color: Vec<[f32; 3]>,
    mut house: Vec<f32>,
    mut taken: Vec<u8>,
    solid: Vec<bool>,
    area: Area,
) -> Drawn {
    let have: Vec<bool> = taken.iter().map(|&rank| rank != u8::MAX).collect();
    let (_, from) = nearest(&have, area);
    let channels = |color: &[[f32; 3]], sigma: f32| -> [Vec<f32>; 3] {
        [0, 1, 2].map(|channel| {
            let values: Vec<f32> = color.iter().map(|color| color[channel]).collect();
            blur(&values, area, sigma)
        })
    };
    for at in 0..area.len() {
        if !have[at] {
            let near = from[at] as usize;
            (color[at], house[at], taken[at]) = (color[near], house[near], taken[near]);
        }
    }
    let soft = channels(&color, 2.5);
    for at in 0..area.len() {
        if !have[at] {
            for channel in 0..3 {
                color[at][channel] = color[at][channel] * 0.35 + soft[channel][at] * 0.65;
            }
        }
    }
    let mut seam = vec![false; area.len()];
    for y in 1..area.height.saturating_sub(1) {
        for x in 1..area.width.saturating_sub(1) {
            let at = y * area.width + x;
            let next = [at - 1, at + 1, at - area.width, at + area.width];
            if next.iter().any(|&next| taken[next] != taken[at]) {
                seam[at] = true;
                next.into_iter().for_each(|next| seam[next] = true);
            }
        }
    }
    let soft = channels(&color, 0.9);
    let clear: Vec<bool> = solid.iter().map(|&solid| !solid).collect();
    let solid_count = solid.iter().filter(|&&s| s).count();
    let (filter_reach, filter_need) = if solid_count < 1600 {
        (1usize, 4u32)
    } else {
        (2usize, 12u32)
    };
    let min_house_part = (solid_count / 60).clamp(10, 45);
    let deep: Vec<f32> = nearest(&clear, area).0.into_iter().map(f32::sqrt).collect();
    let marked: Vec<bool> = (0..area.len())
        .map(|at| {
            // Five by five (three by three on slender models like missiles), more than half.
            let (x, y) = (at % area.width, at / area.width);
            let mut count = 0;
            for near_y in y.saturating_sub(filter_reach)..(y + filter_reach + 1).min(area.height) {
                for near_x in x.saturating_sub(filter_reach)..(x + filter_reach + 1).min(area.width)
                {
                    count += u32::from(house[near_y * area.width + near_x] > 0.5);
                }
            }
            count > filter_need
        })
        .collect();
    let (part, sizes) = parts(&marked, area);
    let mut drawn = Drawn {
        color: vec![[0; 4]; area.len()],
        house: vec![false; area.len()],
    };
    for at in 0..area.len() {
        if !solid[at] {
            continue;
        }
        let from_edge = (deep[at] - 0.5).max(0.0);
        let step = (from_edge.floor() as usize).min(level.edge.len() - 1);
        let next = (step + 1).min(level.edge.len() - 1);
        let light = level.edge[step]
            + (level.edge[next] - level.edge[step]) * (from_edge - step as f32).min(1.0);
        let value = if seam[at] {
            [soft[0][at], soft[1][at], soft[2][at]]
        } else {
            color[at]
        };
        let [r, g, b] = value.map(|value| (value * light + 0.5).clamp(0.0, 255.0) as u8);
        drawn.color[at] = [r, g, b, 255];
        drawn.house[at] =
            part[at] != 0 && sizes[part[at] as usize - 1] > min_house_part && deep[at] > 1.5;
    }
    drawn
}

/// The level pictures decoded most recently, shared by every tilt of every
/// model.
#[derive(Default)]
pub struct LevelCache(Mutex<Vec<(u64, Arc<OnceLock<Option<Level>>>)>>);

impl LevelCache {
    fn get(&self, model: u64) -> Arc<OnceLock<Option<Level>>> {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let found = kept.iter().position(|(name, _)| *name == model);
        let entry = match found {
            Some(index) => kept.remove(index),
            None => (model, Arc::default()),
        };
        let level = entry.1.clone();
        kept.push(entry);
        if kept.len() > DECODED_MODELS {
            kept.remove(0);
        }
        level
    }

    /// Drop the oldest decoded models if together they exceed the limit.
    /// In-flight workers keep their own references until drawing finishes.
    fn trim(&self) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut bytes = 0u64;
        let newest_that_fit = kept.iter().rev().position(|(_, entry)| {
            if let Some(Some(level)) = entry.get() {
                bytes = bytes.saturating_add(level.bytes);
            }
            bytes > PICTURE_BYTES_MAX
        });
        if let Some(fit) = newest_that_fit {
            let discard = kept.len() - fit;
            kept.drain(..discard);
        }
    }
}

/// How a model's tilt rotates it relative to its heading.
#[derive(Clone, Copy, Debug)]
pub enum TiltOrientation {
    /// Ground slope in world space, applied before heading (`view * slope * facing`).
    World(Mat3),
    /// Body pitch in radians in model space, applied after heading
    /// (`view * facing * from_rotation_y(-pitch)`, matching
    /// `RocketLocomotionClass::Draw_Matrix`). Positive raises the nose.
    Body(f32),
}

/// One model in one tilt (ground slope or body pitch): its tilted pictures,
/// made a heading at a time in the frame order of its level ones.
pub struct TiltedFrames {
    /// The model's name among the decoded ones, and its level pictures.
    pub model: u64,
    pub source: HdSource,
    pub levels: Arc<LevelCache>,
    /// Its surface at each animation bank.
    pub shapes: Arc<Vec<Shape>>,
    /// The tilt rotation, in world space (slope) or body space (pitch).
    pub orientation: TiltOrientation,
}

/// The camera of a unit at heading step `step` in `orientation`.
fn camera(orientation: TiltOrientation, step: usize) -> Mat3 {
    let view = Mat3::from_mat4(super::vxl_raster::voxel_camera_view());
    let facing = Mat3::from_mat4(crate::util::voxel_pose::voxel_body_facing(step as u8));
    match orientation {
        TiltOrientation::World(slope) => view * slope * facing,
        TiltOrientation::Body(pitch) => view * facing * Mat3::from_rotation_y(-pitch),
    }
}

impl TiltedFrames {
    /// The heading step of picture frame `frame` (`hd_voxel::frame_of_step`).
    fn step(frame: usize) -> usize {
        (frame + HEADINGS - 4) % HEADINGS
    }

    fn shape(&self, frame: usize) -> Option<&Shape> {
        self.shapes
            .get(frame / HEADINGS)
            .or_else(|| self.shapes.first())
    }

    /// The rectangle frame `frame` may draw in, origin and size on
    /// [`Self::canvas`] in game pixels. None when it draws nothing.
    pub fn rect(&self, frame: usize) -> Option<([u32; 2], [u32; 2])> {
        /// The painting's own shift, at most 8.5 pixels of a 4x picture, and
        /// the evened-out outline beyond the model.
        const MARGIN: f32 = 2.5;
        let [left, top, right, bottom] = self
            .shape(frame)?
            .bounds(camera(self.orientation, Self::step(frame)))?;
        let [width, height] = self.canvas().map(|side| side as f32);
        if width == 0.0 || height == 0.0 {
            return None;
        }
        let low = |value: f32, side: f32| (value + side / 2.0 - MARGIN).floor().clamp(0.0, side);
        let high = |value: f32, side: f32| (value + side / 2.0 + MARGIN).ceil().clamp(0.0, side);
        let origin = [low(left, width), low(top, height)];
        let end = [high(right, width), high(bottom, height)];
        Some((
            origin.map(|side| side as u32),
            [0, 1].map(|axis| (end[axis] - origin[axis]) as u32),
        ))
    }
}

impl MadeFrames for TiltedFrames {
    /// Square, the draw point in the middle, large enough for every tilt.
    fn canvas(&self) -> [u32; 2] {
        let radius = self
            .shapes
            .iter()
            .map(|shape| shape.radius)
            .fold(0.0, f32::max);
        // The model transform comes from the art files. If its padded
        // bounds exceed the HD picture limit, keep the level picture.
        let side = 2.0 * (radius.ceil() + 5.0);
        if side.is_finite() && side <= super::hd_voxel::MAX_SIDE as f32 {
            [side as u32; 2]
        } else {
            [0; 2]
        }
    }

    fn scale(&self) -> u32 {
        self.source.scale
    }

    fn make(&self, frame: usize) -> Option<(Vec<u8>, Vec<u8>)> {
        let (origin, size) = self.rect(frame)?;
        let shape = self.shape(frame)?;
        let level = self.levels.get(self.model);
        let cold = level.get().is_none();
        let level = level.get_or_init(|| Level::read(&self.source)).as_ref()?;
        if cold {
            self.levels.trim();
        }
        let scale = level.scale;
        let canvas = self.canvas()[0];
        let area = Area {
            left: ((origin[0] as i32) - (canvas / 2) as i32) * scale as i32,
            top: ((origin[1] as i32) - (canvas / 2) as i32) * scale as i32,
            width: (size[0] * scale) as usize,
            height: (size[1] * scale) as usize,
        };
        let (reach, shift_weight) = match self.orientation {
            TiltOrientation::World(_) => (REACH, 1.0),
            TiltOrientation::Body(pitch) => (HEADINGS / 2, pitch.cos().max(0.0)),
        };
        let drawn = draw(
            shape,
            level,
            frame / HEADINGS,
            Self::step(frame),
            camera(self.orientation, Self::step(frame)),
            &|step| camera(TiltOrientation::World(Mat3::IDENTITY), step),
            reach,
            shift_weight,
            area,
        )?;
        let side = (canvas * scale) as usize;
        let mut rgba = vec![0; side * side * 4];
        let mut mask = vec![0; side * side * 4];
        let (left, top) = ((origin[0] * scale) as usize, (origin[1] * scale) as usize);
        for y in 0..area.height {
            for x in 0..area.width {
                let from = y * area.width + x;
                let to = ((top + y) * side + left + x) * 4;
                rgba[to..to + 4].copy_from_slice(&drawn.color[from]);
                mask[to] = if drawn.house[from] { 255 } else { 0 };
                mask[to + 3] = 255;
            }
        }
        Some((rgba, mask))
    }
}

#[cfg(all(test, tests_render_a_r))]
#[path = "hd_tilt_tests.rs"]
mod tests;
