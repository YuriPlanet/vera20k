use super::target_kind::{NativeCellIdentity, TargetKind, TargetTerrain};

struct FakeTerrain {
    real_cell: Option<usize>,
    dummy_coord: (i32, i32),
}

impl TargetTerrain for FakeTerrain {
    fn native_fixed_cell_index(&self, _x: i16, _y: i16) -> Option<usize> {
        self.real_cell
    }

    fn shared_cell_dummy_coord(&self) -> (i32, i32) {
        self.dummy_coord
    }
}

#[test]
fn cell_identity_distinguishes_real_dummy_and_non_cell_targets() {
    let real = FakeTerrain {
        real_cell: Some(17),
        dummy_coord: (510, 511),
    };
    let off_map = FakeTerrain {
        real_cell: None,
        dummy_coord: (510, 511),
    };

    assert_eq!(
        TargetKind::Cell(12, 34).cell_identity(&real),
        Some(NativeCellIdentity::Real(17))
    );
    assert_eq!(
        TargetKind::Cell(12, 34).cell_identity(&off_map),
        Some(NativeCellIdentity::Dummy)
    );
    // The blanket impl keeps `&&terrain` callers working as before.
    assert_eq!(
        TargetKind::Cell(12, 34).cell_identity(&&off_map),
        Some(NativeCellIdentity::Dummy)
    );
    assert_eq!(TargetKind::Entity(9).cell_identity(&real), None);
}

#[test]
fn tarcom_cell_keeps_the_requested_cell_or_reads_the_shared_dummy() {
    let real = FakeTerrain {
        real_cell: Some(17),
        dummy_coord: (510, 511),
    };
    let off_map = FakeTerrain {
        real_cell: None,
        dummy_coord: (510, 511),
    };

    assert_eq!(
        TargetKind::Cell(12, 34).tarcom_cell(Some(&real)),
        Some((12, 34))
    );
    assert_eq!(
        TargetKind::Cell(12, 34).tarcom_cell(Some(&off_map)),
        Some((510, 511))
    );
    assert_eq!(
        TargetKind::Cell(12, 34).tarcom_cell::<FakeTerrain>(None),
        Some((12, 34))
    );
    assert_eq!(
        TargetKind::Cell(12, 34).tarcom_cell(Some(&&off_map)),
        Some((510, 511))
    );
    assert_eq!(TargetKind::Entity(9).tarcom_cell(Some(&real)), None);
}
