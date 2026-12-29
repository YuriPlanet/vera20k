//! Native ownership proposal adapter. This read-only scan grants no execution.
pub use vera20k_spatial_core::ownership::*;
use super::Simulation;

/// Audit the existing native store at a frame boundary. This merely
/// proposes a vertical split of current live map entities. Limbo/death/
/// off-map rows require explicit ownership rules, so refuse instead of
/// silently omitting them. Other registries, footprint/target closure
/// and region transfer are NOT certified by this read-only audit.
pub fn propose_native_vertical_split(
    sim: &Simulation, epoch: OwnershipEpoch, seam_x: u16,
) -> Result<OwnerDirectory, ContractError> {
    let terrain = sim.resolved_terrain().ok_or(ContractError::InvalidBoundary)?;
    if seam_x == 0 || seam_x >= terrain.width() {
        return Err(ContractError::InvalidBoundary);
    }
    if sim.has_suspended_frame() {
        return Err(ContractError::UnsupportedNativeState);
    }
    let mut assignments = Vec::new();
    for (id, entity, hot) in sim.entities().iter_with_hot() {
        let x = entity.position.rx();
        let y = entity.position.ry();
        if !hot.is_alive() || !hot.status().is_active() || hot.status().in_limbo()
            || !hot.status().in_playfield()
            || x >= terrain.width() || y >= terrain.height()
        {
            return Err(ContractError::UnsupportedNativeState);
        }
        assignments.push((id, RegionId(u16::from(x >= seam_x))));
    }
    OwnerDirectory::new(epoch, [RegionId(0), RegionId(1)], assignments)
}

#[cfg(all(test, tests_sim_world_p_s))]
mod tests {
    use super::*;
    const A: RegionId = RegionId(0);
    const B: RegionId = RegionId(1);
    const STAMP: PhaseStamp = PhaseStamp { frame: 12, epoch: OwnershipEpoch(1), phase: 2 };

    fn directory() -> OwnerDirectory {
        OwnerDirectory::new(STAMP.epoch, [A, B], [(11, A), (12, B)]).unwrap()
    }

    fn receipt(region: RegionId, id: u64) -> Receipt {
        Receipt { stamp: STAMP, region, visited: vec![id], writes: vec![id] }
    }

    #[test]
    fn spatial_directory_rejects_duplicate_or_unknown_owner() {
        assert_eq!(OwnerDirectory::new(STAMP.epoch, [A,B], [(11,A),(11,B)]),
            Err(ContractError::DuplicateActor));
        assert_eq!(OwnerDirectory::new(STAMP.epoch, [A,B], [(11,RegionId(9))]),
            Err(ContractError::UnknownRegion));
        assert_eq!(OwnerDirectory::new(OwnershipEpoch(0), [A,B], [(11,A)]),
            Err(ContractError::InvalidEpoch));
    }

    #[test]
    fn spatial_phase_receipt_order_is_independent_of_arrival() {
        let dir = directory();
        let run = |reverse| {
            let mut phase = PhaseReceipts::begin(&dir, STAMP, [11,12]).unwrap();
            let (a,b) = (receipt(A,11), receipt(B,12));
            if reverse { phase.accept(b).unwrap(); phase.accept(a).unwrap(); }
            else { phase.accept(a).unwrap(); phase.accept(b).unwrap(); }
            phase.finish().unwrap()
        };
        assert_eq!(run(false), run(true));
        assert_eq!(run(false)[0].region, A);
    }

    #[test]
    fn spatial_phase_rejects_stale_duplicate_and_cross_owner_receipts() {
        let dir = directory();
        for error in [ContractError::WrongStamp, ContractError::CrossOwnerWrite,
                      ContractError::WrongWorkset, ContractError::DuplicateReceipt] {
            let mut phase = PhaseReceipts::begin(&dir, STAMP, [11,12]).unwrap();
            let mut bad = receipt(A,11);
            match error {
                ContractError::WrongStamp => bad.stamp.epoch = OwnershipEpoch(2),
                ContractError::CrossOwnerWrite => bad.writes = vec![12],
                ContractError::WrongWorkset => bad.visited = vec![11,11],
                ContractError::DuplicateReceipt => phase.accept(bad.clone()).unwrap(),
                _ => unreachable!(),
            }
            assert_eq!(phase.accept(bad), Err(error));
            assert_eq!(phase.accept(receipt(B,12)), Err(ContractError::Poisoned));
            assert_eq!(phase.finish(), Err(ContractError::Poisoned));
        }
    }

    #[test]
    fn spatial_phase_needs_every_region_even_an_empty_one() {
        let dir = directory();
        let mut phase = PhaseReceipts::begin(&dir, STAMP, [11]).unwrap();
        phase.accept(receipt(A,11)).unwrap();
        assert_eq!(phase.finish(), Err(ContractError::MissingReceipt));
        let mut phase = PhaseReceipts::begin(&dir, STAMP, [11]).unwrap();
        phase.accept(receipt(A,11)).unwrap();
        phase.accept(Receipt { stamp: STAMP, region: B, visited: vec![], writes: vec![] }).unwrap();
        assert_eq!(phase.finish().unwrap().len(), 2);
        let mut phase = PhaseReceipts::begin(&dir, STAMP, [11]).unwrap();
        phase.abort();
        assert_eq!(phase.finish(), Err(ContractError::Poisoned));
    }
}
