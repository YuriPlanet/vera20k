//! gamemd's 20 x 20 airborne-object spatial bucket grid and the order a query
//! visits its buckets in.

/// Side length of gamemd's global airborne-object spatial bucket grid.
/// `FUN_00412870` constructs exactly 400 vectors as a 20 x 20 grid.
pub const AIR_SPATIAL_BUCKET_SIDE: u16 = 20;

/// Map a cell coordinate into gamemd's clamped 20 x 20 airborne spatial grid.
///
/// Both the session and terrain include storage for index zero. The tracking
/// rectangle starts at one, so divide its span by 20, leaving the cell itself
/// unshifted. Tiny synthetic grids still get a nonzero bucket size.
#[inline]
pub fn air_spatial_bucket_index(rx: u16, ry: u16, grid_width: u16, grid_height: u16) -> u16 {
    let bounds = crate::sim::sim_geo::NativeStartBounds::from_extents(grid_width, grid_height);
    bucket_for_span(rx, ry, bounds.width, bounds.height)
}

/// Match only memberships written using the old allocation-sized span.
/// In particular, preserve independent cache values in other saves.
pub fn migrated_air_bucket(
    cell: (i16, i16),
    saved: u16,
    grid_width: u16,
    grid_height: u16,
) -> Option<u16> {
    let (x, y) = (cell.0 as u16, cell.1 as u16);
    let current = air_spatial_bucket_index(x, y, grid_width, grid_height);
    (current != saved && saved == bucket_for_span(x, y, grid_width, grid_height)).then_some(current)
}

#[inline]
fn bucket_for_span(rx: u16, ry: u16, width: u16, height: u16) -> u16 {
    let bucket_width = (width / AIR_SPATIAL_BUCKET_SIDE).max(1);
    let bucket_height = (height / AIR_SPATIAL_BUCKET_SIDE).max(1);
    let bx = (rx / bucket_width).min(AIR_SPATIAL_BUCKET_SIDE - 1);
    let by = (ry / bucket_height).min(AIR_SPATIAL_BUCKET_SIDE - 1);
    bx + by * AIR_SPATIAL_BUCKET_SIDE
}

/// Exact bucket-copy order used by `FUN_00412B40` for the airborne phase of
/// `Apply_area_damage`.
///
/// Bucket vectors themselves retain insertion order. This helper returns only
/// the vector order: center, east/north/south/west cardinal runs, then the
/// northwest/southwest/northeast/southeast corner runs. The native radius is
/// already ftol-truncated by the caller and values below two become one.
pub fn air_spatial_query_bucket_order(
    center_rx: u16,
    center_ry: u16,
    radius_cells: i32,
    map_width: u16,
    map_height: u16,
) -> impl Iterator<Item = u16> {
    /// The query's buckets, held inline: an AA scan or an airborne AoE asks
    /// for them each time it runs. Each cardinal run steps from a bucket on
    /// the center's row or column to the center, at most `SIDE - 1` steps,
    /// and each corner run takes at most the shorter of its two cardinal
    /// runs plus two, so the center and eight runs hold at most `1 + 8 *
    /// SIDE` buckets.
    struct BucketOrder {
        buckets: [u16; 1 + 8 * AIR_SPATIAL_BUCKET_SIDE as usize],
        len: usize,
    }

    impl BucketOrder {
        fn push(&mut self, bucket: u16) {
            self.buckets[self.len] = bucket;
            self.len += 1;
        }
    }

    fn step_bucket(bucket: u16, dx: i16, dy: i16) -> u16 {
        let side = i32::from(AIR_SPATIAL_BUCKET_SIDE);
        let bx = (i32::from(bucket % AIR_SPATIAL_BUCKET_SIDE) + i32::from(dx)).clamp(0, side - 1);
        let by = (i32::from(bucket / AIR_SPATIAL_BUCKET_SIDE) + i32::from(dy)).clamp(0, side - 1);
        (bx + by * side) as u16
    }

    fn push_cardinal(
        order: &mut BucketOrder,
        mut bucket: u16,
        center: u16,
        step_dx: i16,
        step_dy: i16,
    ) -> usize {
        let mut count = 0;
        while bucket != center {
            order.push(bucket);
            count += 1;
            bucket = step_bucket(bucket, step_dx, step_dy);
        }
        count
    }

    fn push_corner(
        order: &mut BucketOrder,
        center: u16,
        x_count: usize,
        y_count: usize,
        dx: i16,
        dy: i16,
    ) {
        if x_count == 0 || y_count == 0 {
            return;
        }
        let mut bucket = center;
        for _ in 0..x_count.min(y_count) {
            bucket = step_bucket(bucket, dx, dy);
            order.push(bucket);
        }
        if x_count > 1 && y_count > 1 {
            order.push(step_bucket(center, dx * 2, dy));
            order.push(step_bucket(center, dx, dy * 2));
        }
    }

    let radius = if radius_cells < 2 { 1 } else { radius_cells };
    let center = air_spatial_bucket_index(center_rx, center_ry, map_width, map_height);
    let mut order = BucketOrder {
        buckets: [0; 1 + 8 * AIR_SPATIAL_BUCKET_SIDE as usize],
        len: 0,
    };
    order.push(center);
    let endpoint = |dx: i32, dy: i32| {
        let rx = (i32::from(center_rx) + dx).clamp(0, i32::from(u16::MAX)) as u16;
        let ry = (i32::from(center_ry) + dy).clamp(0, i32::from(u16::MAX)) as u16;
        air_spatial_bucket_index(rx, ry, map_width, map_height)
    };

    let east = push_cardinal(&mut order, endpoint(radius, 0), center, -1, 0);
    let north = push_cardinal(&mut order, endpoint(0, -radius), center, 0, 1);
    let south = push_cardinal(&mut order, endpoint(0, radius), center, 0, -1);
    let west = push_cardinal(&mut order, endpoint(-radius, 0), center, 1, 0);

    push_corner(&mut order, center, west, north, -1, -1);
    push_corner(&mut order, center, west, south, -1, 1);
    push_corner(&mut order, center, east, north, 1, -1);
    push_corner(&mut order, center, east, south, 1, 1);
    order.buckets.into_iter().take(order.len)
}

/// The buckets Phobos `AircraftTrackerClass_FillCurrentVector` (hook
/// `0x412B40`) reads instead: every one the square of `radius_cells` around
/// `center` touches, row by row and each once. The original's runs leave out
/// buckets such as (3, 1) from the center.
pub fn phobos_air_query_bucket_order(
    center: (i32, i32),
    radius_cells: i32,
    map_width: u16,
    map_height: u16,
) -> impl Iterator<Item = u16> {
    let radius = radius_cells.max(1);
    let corner = |delta: i32| {
        let cell = |v: i32| v.saturating_add(delta).clamp(0, i32::from(u16::MAX)) as u16;
        air_spatial_bucket_index(cell(center.0), cell(center.1), map_width, map_height)
    };
    let (first, last) = (corner(-radius), corner(radius));
    let side = AIR_SPATIAL_BUCKET_SIDE;
    (first / side..=last / side)
        .flat_map(move |row| (first % side..=last % side).map(move |column| row * side + column))
}
