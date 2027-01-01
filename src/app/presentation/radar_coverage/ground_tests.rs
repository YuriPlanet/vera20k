//! What a radar sees of made-up ground.

use super::*;

/// A square map of flat cells, each at its level.
fn relief(side: usize, level: impl Fn(usize, usize) -> u8) -> Relief {
    Relief::new(
        side,
        (0..side * side)
            .map(|cell| Some((level(cell % side, cell / side), 0)))
            .collect(),
    )
}

/// A ridge four levels high across the map, ten cells right of the middle.
fn ridge(x: usize, _: usize) -> u8 {
    if (50..53).contains(&x) { 4 } else { 0 }
}

const MIDDLE: Emitter = Emitter {
    center: [40.0, 40.0],
};

#[test]
fn flat_ground_is_seen_in_a_circle() {
    let cover = Cover::of(&relief(80, |_, _| 0), MIDDLE);
    for turn in 0..48 {
        let turn = turn as f32 / 48.0 * std::f32::consts::TAU;
        let at = |cells: f32| [40.0 + turn.cos() * cells, 40.0 + turn.sin() * cells];
        for cells in [0.0, 5.0, 15.0, REACH - 0.1] {
            assert!(cover.sees(at(cells)), "{cells} cells away at {turn}");
        }
        for cells in [REACH + 0.1, REACH + 3.0] {
            assert!(!cover.sees(at(cells)), "{cells} cells away at {turn}");
        }
    }
}

#[test]
fn ground_fades_inward_without_moving_the_detection_limit() {
    let flat = relief(100, |_, _| 0);
    let cover = Cover::of(&flat, MIDDLE);
    let edge = |x| cover.corners[cover.index(x, 40).unwrap()][0];
    // At the east edge each step inwards is exactly one cell.
    let row = [70, 69, 68, 67, 66, 65].map(edge);
    assert_eq!(row.map(|s| s.signal), [128, 213, 255, 255, 255, 255]);
    assert_eq!(row.map(|s| s.ground), [128, 170, 213, 255, 255, 255]);
    assert!(cover.sees([69.9, 40.]));
    assert!(!cover.sees([70.1, 40.]));

    let shadowed = Cover::of(&relief(80, ridge), MIDDLE);
    let corner = |x| shadowed.corners[shadowed.index(x, 40).unwrap()][0];
    assert!(corner(44).ground > corner(46).ground);
    assert!(corner(46).ground > corner(47).ground);
    assert!(corner(47).ground > 127);
    assert!(corner(50).ground < 128);
    assert!(shadowed.sees([48.5, 40.5]));
    assert!(!shadowed.sees([54., 40.]));
}

#[test]
fn drawing_an_intermediate_sector_changes_only_the_ground_projection() {
    let flat = relief(96, |_, _| 0);
    let terrain = Cover::terrain(&flat, MIDDLE, MAX_REACH);
    let project = |bearing, drawn| {
        let mut field = terrain.clone();
        let sector = super::super::Sector {
            bearing,
            degrees: 60,
        };
        field.limit_range(MIDDLE, Some(sector), drawn);
        field
    };
    let current = project(0, None);
    let intermediate = project(65408, None);
    let smooth = project(0, Some(65408));
    assert_ne!(current, intermediate);
    let mut changed = 0;
    for ((scan, shown), both) in current
        .corners
        .iter()
        .flatten()
        .zip(intermediate.corners.iter().flatten())
        .zip(smooth.corners.iter().flatten())
    {
        assert_eq!(both.signal, scan.signal);
        assert_eq!(both.ground, shown.ground);
        changed += usize::from(scan.ground != both.ground);
    }
    assert!(changed > 0);
}

#[test]
fn a_ridge_blocks_its_crest_and_the_ground_behind_it() {
    let cover = Cover::of(&relief(80, ridge), MIDDLE);
    assert!(cover.sees([48.5, 40.5]), "the ground in front");
    for x in [50., 50.5, 51.5, 52.5, 54.5, 58.5, 65.5] {
        assert!(!cover.sees([x, 40.5]), "blocked at {x}");
    }
    assert!(cover.sees([20.5, 40.5]), "the other way");
}

#[test]
fn the_mast_height_is_relative_to_the_station_and_includes_the_first_step() {
    let station = Emitter {
        center: [40.5, 40.5],
    };
    let step = |rise: u8| {
        let ground = relief(80, |x, _| if x >= 41 { 5 + rise } else { 5 });
        Cover::of(&ground, station)
    };
    assert!(step(1).sees([50.5, 40.5]));
    for rise in [2, 4] {
        let cover = step(rise);
        assert!(!cover.sees([41.5, 40.5]));
        assert!(!cover.sees([50.5, 40.5]));
    }
    let wall = relief(80, |x, _| if x == 41 { 4 } else { 0 });
    assert!(!Cover::of(&wall, station).sees([60.5, 40.5]));
}

#[test]
fn smoothing_cannot_fill_a_single_blocked_tile() {
    let ground = relief(80, |x, y| if (x, y) == (45, 41) { 4 } else { 0 });
    let cover = Cover::of(&ground, MIDDLE);
    assert_eq!(cover.at(45, 41), [0; 4]);
    assert!(cover.sees([43.5, 41.5]));
    assert!(cover.sees([45.5, 43.5]));
}

#[test]
fn a_ramp_joins_at_the_foot_or_at_the_crest_without_moving_the_real_ground() {
    let level = GROUND_LEVEL_HEIGHT_LEPTONS as i16;
    // Side by side. The right edge of the first ramp meets the foot.
    let foot = Relief::new(2, vec![Some((1, 4)), Some((0, 3))]);
    let slopes = foot.heights(1).corners;
    assert_eq!(slopes[0][1], slopes[1][0]);
    assert_eq!(slopes[0][1], level);
    assert_eq!(foot.corners[0][1], 2 * level);

    // One above the other. The adjoining ramp starts at the high end.
    let crest = Relief::new(1, vec![Some((2, 1)), Some((3, 2))]);
    let slopes = crest.heights(1).corners;
    assert_eq!(slopes[0][2], slopes[1][0]);
    assert_eq!(slopes[0][2], 3 * level);
    assert_eq!(crest.corners[0][2], 2 * level);
    let sample = |signal| CoverageSample {
        signal,
        ground: signal,
    };
    let mut cover = Cover {
        width: 1,
        corners: vec![[sample(40); 4], [sample(103); 4]],
        ..Default::default()
    };
    cover.join_ramps(&crest);
    assert_eq!(cover.corners[1][0].ground, 40);
    assert_eq!(cover.at(0, 1), [103; 4]);
    assert_eq!(cover.corners[1][1].ground, 103);
}

#[test]
fn flat_terraces_and_whole_steps_never_join_a_ramp() {
    for next in [(1, 0), (2, 4), (4, 3)] {
        let ground = Relief::new(2, vec![Some((1, 4)), Some(next)]);
        assert!(ground.ramps.is_empty());
        assert_eq!(ground.heights(1).corners, ground.corners);
    }
}

#[test]
fn a_radar_on_a_hill_sees_over_the_ridge() {
    let ground = relief(80, |x, y| {
        let hill = (36..44).contains(&x) && (36..44).contains(&y);
        if hill { 8 } else { ridge(x, y) }
    });
    let cover = Cover::of(&ground, MIDDLE);
    assert!(cover.sees([62.5, 40.5]), "past the ridge");
    assert!(!cover.sees([54.5, 40.5]), "right behind it");
}

#[test]
fn a_separate_terrace_in_deep_shadow_stays_hidden() {
    let hollow = |side: usize| {
        let ground = relief(80, |x, y| {
            let low = (50..50 + side).contains(&x) && (38..38 + side).contains(&y);
            if low { 0 } else { 4 }
        });
        Cover::of(&ground, MIDDLE)
    };
    // Even the short depression has a fully opaque rim between it and
    // the tower. It is not a pinhole on the same continuous ground.
    assert!(!hollow(3).sees([51.5, 39.5]));
    assert!(!hollow(6).sees([51.5, 40.5]));
}

#[test]
fn an_elevated_target_cannot_lift_the_beam_over_a_cliff() {
    let hilltop = |side: usize| {
        let ground = relief(80, |x, y| {
            let high = (60..60 + side).contains(&x) && (38..38 + side).contains(&y);
            if high { 8 } else { ridge(x, y) }
        });
        Cover::of(&ground, MIDDLE)
    };
    assert!(!hilltop(2).sees([61.0, 39.0]));
    let high = hilltop(14);
    assert!(!high.sees([60.5, 41.0]));
    assert!(!high.sees([67.5, 41.0]));
}

#[test]
fn the_contour_crosses_the_last_low_tile_and_leaves_the_cliff_clear() {
    let cover = Cover::of(&relief(80, ridge), MIDDLE);
    let [near_top, far_top, near_bottom, far_bottom] = cover.at(49, 40);
    assert!(near_top > 128 && near_bottom > 128);
    assert!(far_top < 128 && far_bottom < 128);
    for x in 50..=53 {
        assert_eq!(cover.at(x, 40), [0; 4]);
    }
}

#[test]
fn radars_see_together_what_each_does() {
    let ground = relief(140, |_, _| 0);
    let [a, b] = [[32.0, 60.0], [104.0, 80.0]].map(|center| Cover::of(&ground, Emitter { center }));
    let both = Cover::joined([&a, &b]);
    for y in (0..140).step_by(3) {
        for x in (0..140).step_by(3) {
            let at = [x as f32 + 0.5, y as f32 + 0.5];
            assert_eq!(both.sees(at), a.sees(at) || b.sees(at), "{at:?}");
        }
    }
}

#[test]
fn a_radar_at_the_edge_of_the_map_sees_what_there_is() {
    let ground = relief(40, |_, _| 0);
    let corner = Cover::of(&ground, Emitter { center: [1.0, 1.0] });
    assert!(corner.sees([10.5, 10.5]));
    assert!(!corner.sees([39.5, 39.5]));
    for center in [[50., 10.], [-100., 10.], [10., f32::NAN]] {
        assert_eq!(Cover::of(&ground, Emitter { center }), Cover::default());
    }
    assert_eq!(
        Cover::of(&Relief::default(), Emitter { center: [1.0, 1.0] }),
        Cover::default()
    );
    let empty = Cover::empty_field(10);
    assert_eq!(empty.width, 0);
    assert!(empty.corners.is_empty());
}

#[test]
fn the_minimap_keeps_the_exact_signal_under_the_foreground_cliff() {
    let terrain = relief(80, ridge);
    let cover = Cover::of(&terrain, MIDDLE);
    let field = cover.field(9);
    assert_eq!(field.revision, 9);
    for x in [39, 48, 49, 50, 51, 52, 53, 59] {
        let index = (40 - field.origin[1]) * field.width + x - field.origin[0];
        let samples = field.corners[index as usize];
        let corner = samples.map(|c| f32::from(c.signal));
        assert!(samples.iter().all(|c| c.ground <= c.signal));
        if x == 48 {
            assert!(cover.sees([48.5, 40.5]));
            assert!(samples.iter().all(|c| c.ground < 128));
        } else if x == 39 {
            assert!(samples.iter().all(|c| c.ground == c.signal));
        }
        for u in [0.1, 0.5, 0.9] {
            assert_eq!(
                cover.sees([x as f32 + u, 40.5]),
                between(corner, [u, 0.5]) >= 127.5
            );
        }
    }
}

#[test]
fn drift_stays_on_its_terrace_even_when_both_sides_are_covered() {
    let terrain = relief(80, ridge);
    let low = Cover::of(&terrain, MIDDLE);
    let high = Cover::of(
        &terrain,
        Emitter {
            center: [51.5, 40.5],
        },
    );
    let cover = Cover::joined([&low, &high]);
    assert!(cover.sees([49.6, 40.5]) && cover.sees([50.2, 40.5]));
    let [x, y, h] = cover.estimate(&terrain, [49.6, 40.5], 0., [1.1, 0.]);
    assert!((49.6..50.).contains(&x));
    assert_eq!([y, h], [40.5, 0.0]);
    let [x, _, h] = cover.estimate(&terrain, [50.2, 40.5], 416., [-1., 0.]);
    assert!((50.0..=50.2).contains(&x));
    assert_eq!(h, 416.);
}

#[test]
fn drift_near_maximum_range_never_reports_an_uncovered_cell() {
    let terrain = relief(80, |_, _| 0);
    let cover = Cover::of(&terrain, MIDDLE);
    let [x, y, _] = cover.estimate(&terrain, [40., 69.7], 0., [0., 1.4]);
    assert!(cover.sees([x, y]));
    assert!((69.7..70.01).contains(&y));
}
