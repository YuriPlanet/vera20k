use super::*;
use crate::assets::vxl_file::{VxlLimb, VxlVoxel};
use crate::render::picture_atlas::PictureBytes;

const SCALE: u32 = 4;
const CANVAS: u32 = 64;

/// A hull of 28x16x5 voxels with a 10x8x5 block on it, its middle at the
/// draw point.
fn tank() -> VxlFile {
    let mut voxels = Vec::new();
    for z in 0..10u8 {
        for y in 0..16u8 {
            for x in 0..28u8 {
                let block = (8..18).contains(&x) && (4..12).contains(&y);
                if z < 5 || block {
                    voxels.push(VxlVoxel {
                        x,
                        y,
                        z,
                        color_index: 1,
                        normal_index: 0,
                    });
                }
            }
        }
    }
    let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    VxlFile {
        limb_count: 1,
        body_size: 0,
        palette: vec![[0; 3]; 256],
        limbs: vec![VxlLimb {
            native_spans: None,
            name: "body".to_owned(),
            scale: 1.0,
            bounds: [-14.0, -8.0, 0.0, 14.0, 8.0, 10.0],
            transform: identity,
            size_x: 28,
            size_y: 16,
            size_z: 10,
            normals_mode: 4,
            voxels,
        }],
    }
}

/// The paint at a model point, the same from every side.
fn paint(point: Vec3) -> [f32; 3] {
    [
        130.0 + 70.0 * (point.x * 0.5).sin(),
        130.0 + 70.0 * (point.y * 0.6).cos(),
        110.0 + 9.0 * point.z,
    ]
}

/// A band of house colour across the hull.
fn owned(point: Vec3) -> bool {
    (-12.0..-7.0).contains(&point.x)
}

fn whole() -> Area {
    let side = (CANVAS * SCALE) as i32;
    Area {
        left: -side / 2,
        top: -side / 2,
        width: side as usize,
        height: side as usize,
    }
}

/// The tank painted from all 32 headings, moved by `shift` pixels.
fn level_pictures(shape: &Shape, shift: [f32; 2]) -> HdSource {
    let side = CANVAS * SCALE;
    let (mut pictures, mut masks) = (Vec::new(), Vec::new());
    for frame in 0..HEADINGS {
        let seen = raster(
            shape,
            camera(
                TiltOrientation::World(Mat3::IDENTITY),
                TiltedFrames::step(frame),
            ),
            SCALE as f32,
            shift,
            whole(),
        );
        let (mut rgba, mut mask) = (Vec::new(), Vec::new());
        for (&point, &depth) in seen.points.iter().zip(&seen.depth) {
            if depth == NONE {
                rgba.extend([0; 4]);
                mask.extend([0, 0, 0, 255]);
            } else {
                rgba.extend(paint(point).map(|value| value as u8));
                rgba.push(255);
                mask.extend([if owned(point) { 255 } else { 0 }, 0, 0, 255]);
            }
        }
        pictures.push(rgba);
        masks.push(mask);
    }
    let encode = |frames: &[Vec<u8>]| -> crate::assets::mix_archive::SharedBytes {
        Arc::<[u8]>::from(crate::assets::picture_file::encode_frames(side, side, frames).unwrap())
            .into()
    };
    HdSource {
        bytes: PictureBytes {
            picture: encode(&pictures),
            mask: Some(encode(&masks)),
        },
        canvas: [CANVAS; 2],
        scale: SCALE,
    }
}

fn tilted(orientation: TiltOrientation, shift: [f32; 2]) -> TiltedFrames {
    let vxl = tank();
    let shape = Shape::new(&[(&vxl, None, 0)], 0);
    TiltedFrames {
        model: 0,
        source: level_pictures(&shape, shift),
        levels: Arc::default(),
        shapes: Arc::new(vec![shape]),
        orientation,
    }
}

fn slope(kind: u8) -> TiltOrientation {
    TiltOrientation::World(Mat3::from_mat4(
        crate::util::voxel_pose::compute_slope_rotation(kind),
    ))
}

/// How frame `frame` compares with the tilted tank painted directly: the
/// share of both outlines they have in common, the mean colour error and the
/// share of wrong house-colour marks inside them.
fn compare(made: &TiltedFrames, frame: usize, shift: [f32; 2]) -> (f32, f32, f32) {
    let (rgba, mask) = made.make(frame).expect("a picture");
    let side = (made.canvas()[0] * SCALE) as i32;
    let area = Area {
        left: -side / 2,
        top: -side / 2,
        width: side as usize,
        height: side as usize,
    };
    let truth = raster(
        &made.shapes[0],
        camera(made.orientation, TiltedFrames::step(frame)),
        SCALE as f32,
        shift,
        area,
    );
    let clear: Vec<bool> = truth.depth.iter().map(|&depth| depth == NONE).collect();
    let deep = nearest(&clear, area).0;
    let (mut both, mut either, mut error, mut wrong, mut inside) = (0, 0, 0.0, 0, 0);
    for at in 0..area.len() {
        let drawn = rgba[at * 4 + 3] != 0;
        either += i32::from(drawn || !clear[at]);
        both += i32::from(drawn && !clear[at]);
        // Within the dark outline and off the corners between two sides.
        if deep[at] > 36.0 && drawn {
            let paint = paint(truth.points[at]);
            error += (0..3)
                .map(|channel| (f32::from(rgba[at * 4 + channel]) - paint[channel]).abs())
                .sum::<f32>()
                / 3.0;
            wrong += i32::from((mask[at * 4] >= 128) != owned(truth.points[at]));
            inside += 1;
        }
    }
    (
        both as f32 / either as f32,
        error / inside as f32,
        wrong as f32 / inside as f32,
    )
}

/// A tilted picture shows the model where the tilt puts it, painted as the
/// level pictures paint it, the sides only other headings show included.
#[test]
fn a_tilted_picture_is_the_tilted_model_in_its_level_paint() {
    for (kind, frame) in [(1, 0), (2, 13), (3, 22), (4, 5), (6, 18), (7, 9)] {
        let made = tilted(slope(kind), [0.0; 2]);
        let (outline, error, wrong) = compare(&made, frame, [0.0; 2]);
        assert!(outline > 0.93, "slope {kind} frame {frame}: {outline}");
        assert!(error < 12.0, "slope {kind} frame {frame}: colour {error}");
        assert!(wrong < 0.05, "slope {kind} frame {frame}: house {wrong}");
    }
}

/// Pictures painted a little off the model's own middle are read there, and
/// the tilted one stands as far off, so a unit does not jump on a slope.
#[test]
fn a_painting_off_the_model_is_found_and_kept() {
    let shift = [3.0, -2.0];
    let made = tilted(slope(3), shift);
    let (outline, error, _) = compare(&made, 9, shift);
    assert!(outline > 0.93, "{outline}");
    assert!(error < 12.0, "{error}");
}

/// A body-pitched model (as a climbing or diving Rocket) projects its level
/// paint cleanly onto the pitched geometry across climb and dive angles,
/// blending any level painting shift smoothly by `cos(pitch)`.
#[test]
fn a_body_pitched_picture_is_the_pitched_model_in_its_level_paint() {
    for (deg, frame) in [(30.0f32, 4), (45.0, 12), (-30.0, 20), (-45.0, 28)] {
        let made = tilted(TiltOrientation::Body(deg.to_radians()), [0.0; 2]);
        let (outline, error, wrong) = compare(&made, frame, [0.0; 2]);
        assert!(outline > 0.92, "pitch {deg} frame {frame}: {outline}");
        assert!(error < 16.0, "pitch {deg} frame {frame}: colour {error}");
        assert!(wrong < 0.08, "pitch {deg} frame {frame}: house {wrong}");
    }
    let shift = [3.0, -2.0];
    let pitch = 3.0f32.to_radians();
    let expected = [shift[0] * pitch.cos(), shift[1] * pitch.cos()];
    let made = tilted(TiltOrientation::Body(pitch), shift);
    let (outline, error, _) = compare(&made, 9, expected);
    assert!(outline > 0.92, "shifted shallow pitch: {outline}");
    assert!(error < 14.0, "shifted shallow pitch colour: {error}");
}

/// Every frame fits its rectangle: the stream uploads nothing beyond it.
#[test]
fn a_tilted_picture_stays_in_its_rectangle() {
    let made = tilted(slope(2), [0.0; 2]);
    let side = made.canvas()[0] * SCALE;
    for frame in [0, 8, 16, 24] {
        let (origin, size) = made.rect(frame).unwrap();
        let (rgba, _) = made.make(frame).unwrap();
        let mut drawn = 0;
        for y in 0..side {
            for x in 0..side {
                if rgba[((y * side + x) * 4 + 3) as usize] != 0 {
                    drawn += 1;
                    for (at, axis) in [(x, 0), (y, 1)] {
                        let at = at / SCALE;
                        assert!(at >= origin[axis] && at < origin[axis] + size[axis]);
                    }
                }
            }
        }
        assert!(drawn > 1000);
    }
}

#[test]
fn an_oversized_model_keeps_its_level_picture() {
    let mut made = tilted(slope(2), [0.0; 2]);
    for radius in [f32::INFINITY, 1.0e8, super::super::hd_voxel::MAX_SIDE as f32] {
        Arc::get_mut(&mut made.shapes).unwrap()[0].radius = radius;
        assert!(made.rect(0).is_none());
        assert!(made.make(0).is_none());
    }
}

/// The nearest marked pixel, against every pair.
#[test]
fn the_nearest_marked_pixel_is_the_nearest() {
    let area = Area {
        left: 0,
        top: 0,
        width: 13,
        height: 9,
    };
    let marked: Vec<bool> = (0..area.len()).map(|at| at % 29 == 3).collect();
    let (distance, from) = nearest(&marked, area);
    let apart = |a: usize, b: usize| {
        let (dx, dy) = ((a % 13).abs_diff(b % 13), (a / 13).abs_diff(b / 13));
        (dx * dx + dy * dy) as f32
    };
    for at in 0..area.len() {
        let least = (0..area.len())
            .filter(|&other| marked[other])
            .map(|other| apart(at, other))
            .fold(f32::INFINITY, f32::min);
        assert_eq!(distance[at], least);
        assert!(marked[from[at] as usize]);
        assert_eq!(apart(at, from[at] as usize), least);
    }
}

#[test]
fn tilt_storage_counts_the_cropped_color_and_both_depths() {
    let mut used = PICTURE_BYTES_MAX - 9;
    let pixel = [255; 4];
    let frame = LevelFrame::cut(&pixel, None, 1, 1, &mut used).unwrap();
    assert!(frame.is_some());
    assert_eq!(used, PICTURE_BYTES_MAX);
    assert!(LevelFrame::cut(&pixel, None, 1, 1, &mut used).is_err());
    assert!(LevelFrame::cut(&[0; 4], None, 1, 1, &mut used).unwrap().is_none());
    assert!(Shape::animation(&[(&tank(), None, 0)], usize::MAX).is_none());
}

#[test]
fn tilt_cache_drops_the_oldest_model_when_combined_storage_is_full() {
    let cache = LevelCache::default();
    let old = cache.get(1);
    let new = cache.get(2);
    for entry in [&old, &new] {
        entry.get_or_init(|| Some(Level {
            bytes: PICTURE_BYTES_MAX / 2 + 1,
            frames: Vec::new(),
            edge: [1.0; 5],
            scale: SCALE,
        }));
    }
    cache.trim();
    assert!(Arc::ptr_eq(&new, &cache.get(2)));
    assert!(!Arc::ptr_eq(&old, &cache.get(1)));
}
