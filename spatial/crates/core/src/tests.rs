use crate::{cohorts::*, column::Column, ownership::*};

// Test executor only; production continues to use the native persistent pool.
struct Scoped;
impl WorkerBackend for Scoped {
    fn map_mut<T: Send, R: Send>(items: &mut [T], run: impl Fn(&mut T) -> R + Sync) -> Vec<R> {
        std::thread::scope(|scope| {
            let run = &run;
            let tasks: Vec<_> = items.iter_mut().map(|item| scope.spawn(move || run(item))).collect();
            tasks.into_iter().map(|task| task.join().unwrap()).collect()
        })
    }
}

#[test]
fn spatial_core_grouped_dispatch_restores_ordinals() {
    let mut schedule = RegionalCohortSchedule::default();
    let a = (1, 0); let b = (2, 0); let c = (3, 0); let d = (4, 0);
    schedule.observe(0, [(b, a), (b, c), (a, a)]);
    assert_eq!(schedule.linked_root(c), Some(a));
    let jobs = vec![(d, 0), (c, 1), (a, 2), (d, 3), (b, 4)];
    for parallel in [false, true] {
        let (output, report) = schedule.dispatch::<Scoped, _, _>(jobs.clone(), parallel,
            |job| Some(job.0), |job| (job.1, std::thread::current().id()));
        assert_eq!(output.iter().map(|x| x.0).collect::<Vec<_>>(), vec![0,1,2,3,4]);
        assert_eq!(output[1].1, output[2].1);
        assert_eq!(output[2].1, output[4].1);
        assert_eq!(report, CohortDispatchReport { jobs: 5, scheduled_groups: 3, coalesced_jobs: 2 });
        assert_eq!(schedule.record_physical_dispatch(report), !parallel);
    }
    assert_eq!(schedule.evidence().coalesced_physical_jobs, 4);
}

#[test]
fn spatial_core_cohort_hold_and_rewind() {
    let (a,b) = ((0,0),(1,0));
    let mut schedule = RegionalCohortSchedule::default();
    schedule.observe(0, [(a,b)]);
    schedule.observe(7, []);
    assert_eq!(schedule.evidence().samples, 1);
    for tick in [8,16] { schedule.observe(tick, []); assert_eq!(schedule.linked_root(b), Some(a)); }
    schedule.observe(24, []);
    assert_eq!(schedule.linked_root(b), None);
    assert_eq!(schedule.evidence().expired_edges, 1);
    schedule.observe(32, [(a,b)]);
    schedule.observe(1, []);
    assert_eq!(schedule.evidence().samples, 1);
    assert_eq!(schedule.linked_root(b), None);
}

#[test]
fn spatial_core_receipts_fail_closed_and_require_empty_owner() {
    let (a,b) = (RegionId(0),RegionId(1));
    let epoch = OwnershipEpoch(7);
    let dir = OwnerDirectory::new(epoch,[a,b],[(10,a)]).unwrap();
    // A whole-world merge leaves exactly one active owner; 1..N is legal.
    let merged = OwnerDirectory::new(epoch,[a],[(10,a)]).unwrap();
    assert_eq!(merged.epoch(),epoch);
    assert_eq!(merged.owner(10),Some(a));
    assert_eq!(merged.regions().collect::<Vec<_>>(),vec![a]);
    assert_eq!(OwnerDirectory::new(epoch,[],[]).err(),Some(ContractError::InvalidRegion));
    let stamp = PhaseStamp { frame: 1, epoch, phase: 2 };
    let receipt = Receipt { stamp, region: a, visited: vec![10], writes: vec![10] };
    let mut phase = PhaseReceipts::begin(&dir,stamp,[10]).unwrap();
    phase.accept(receipt.clone()).unwrap();
    assert_eq!(phase.finish(),Err(ContractError::MissingReceipt));
    let mut phase = PhaseReceipts::begin(&dir,stamp,[10]).unwrap();
    phase.accept(Receipt {stamp,region:b,visited:vec![],writes:vec![]}).unwrap();
    phase.accept(receipt.clone()).unwrap();
    assert_eq!(phase.finish().unwrap()[0],receipt);
    let mut phase = PhaseReceipts::begin(&dir,stamp,[10]).unwrap();
    let bad = Receipt { stamp: PhaseStamp { epoch: OwnershipEpoch(8), ..stamp }, ..receipt };
    assert_eq!(phase.accept(bad),Err(ContractError::WrongStamp));
    assert_eq!(phase.finish(),Err(ContractError::Poisoned));
}

#[test]
fn spatial_core_column_keeps_physical_rows_after_move_and_compaction() {
    let (a,b,c) = ((0,0),(1,0),(2,0));
    let mut col = Column::default();
    for i in 0..3 {
        col.write_with(i,false,a,i,|dense,value| dense.push(value));
    }
    col.regionalize(&[a,b,a]);
    col.write_with(1,false,c,9,|_,_| panic!("not a dense row"));
    col.relocate(3,a,b);
    col.write_with(2,true,c,8,|_,_| panic!("not a dense row"));
    assert_eq!(col.iter().copied().collect::<Vec<_>>(),vec![0,9,8,2]);
    col.retain_mask(&[false,true,true,true]);
    assert_eq!(col.iter().copied().collect::<Vec<_>>(),vec![9,8,2]);
    assert_eq!(col.region(0),Some(c));
    assert_eq!(col.region(1),Some(c));
    assert_eq!(col.region(2),Some(b));
    for slot in 0..col.len() { assert!(col.regional_location(slot).is_some()); }
    let buckets = col.buckets_mut().unwrap();
    assert_eq!(buckets.values().map(|bucket| bucket.values.len()).sum::<usize>(),3);
    assert!(!buckets.contains_key(&a));
}

#[test]
fn spatial_core_plane_partial_tiles_cow_and_atomic_refusal() {
    use crate::plane::RegionalPlane;
    let values: Vec<u16> = (0..209).collect();
    let mut plane = RegionalPlane::from(values.clone());
    assert!(!plane.can_enable(19, 11, 7));
    assert!(plane.enable(19, 11, 8));
    assert_eq!(plane.summary(), Some((6, 209)));
    let snapshot = plane.clone();
    let mut schedule = RegionalCohortSchedule::default();
    schedule.observe(0, [((0,0),(1,0))]);
    for edits in [vec![(8,1),(8,2)], vec![(0,1),(209,2)]] {
        assert!(plane.publish_unique::<Scoped>(edits,true,&schedule).is_none());
        assert_eq!(plane,snapshot);
        for i in 0..6 { assert_eq!(plane.shares_tile(&snapshot,i),Some(true)); }
    }
    let report = plane.publish_unique::<Scoped>(vec![(0,900),(8,901),(208,902)],true,&schedule).unwrap();
    assert_eq!((report.writes,report.regions,report.scheduled_groups,report.coalesced_jobs),(3,3,2,1));
    for i in 0..6 { assert_eq!(plane.shares_tile(&snapshot,i),Some(![0,1,5].contains(&i))); }
    assert_eq!(snapshot.to_vec(),values);
    assert_eq!((plane[0],plane[8],plane[208]),(900,901,902));
    assert_eq!(plane.materialize_dense_mut().len(),209);
    assert_eq!(plane.tile(),None);
}
