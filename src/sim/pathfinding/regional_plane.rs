//! Native navigation seam: canonical wire format and native worker injection.
//! Physical rectangular rows and atomic batch preflight live in Spatial Core.
use std::ops::{Deref, DerefMut};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde::ser::SerializeSeq;
use vera20k_sim_base::sim::regional_cohorts::{NativeWorkers, RegionalCohortSchedule};
use vera20k_spatial_core::plane::RegionalPlane as CorePlane;
pub use vera20k_spatial_core::plane::NavigationPlaneReport;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct RegionalPlane<T>(CorePlane<T>);
impl<T> From<Vec<T>> for RegionalPlane<T> {
    fn from(rows: Vec<T>) -> Self { Self(CorePlane::from(rows)) }
}
impl<T> Deref for RegionalPlane<T> {
    type Target = CorePlane<T>;
    fn deref(&self) -> &Self::Target { &self.0 }
}
impl<T> DerefMut for RegionalPlane<T> {
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
}
impl<T: Clone> RegionalPlane<T> {
    #[cfg(any(test, feature="test-support"))]
    pub fn dense_mut_for_test(&mut self) -> &mut Vec<T> { self.0.materialize_dense_mut() }
}
impl<T: Clone + Send + Sync> RegionalPlane<T> {
    pub fn preflight_unique(&self, edits: &[(usize,T)]) -> bool {
        self.0.preflight_unique(edits)
    }
    pub fn publish_unique(&mut self, edits: Vec<(usize,T)>, parallel: bool,
        schedule: &RegionalCohortSchedule) -> Option<NavigationPlaneReport> {
        self.0.publish_unique::<NativeWorkers>(edits, parallel, schedule.core_schedule())
    }
}
impl<T:Serialize> Serialize for RegionalPlane<T>{
    fn serialize<S:Serializer>(&self,serializer:S)->Result<S::Ok,S::Error>{
        if let Some(rows)=self.dense(){return rows.serialize(serializer);}
        let mut seq=serializer.serialize_seq(Some(self.len()))?;
        for value in self.iter(){seq.serialize_element(value)?;}
        seq.end()
    }
}
impl<'de,T:Deserialize<'de>> Deserialize<'de> for RegionalPlane<T>{
    fn deserialize<D:Deserializer<'de>>(deserializer:D)->Result<Self,D::Error>{
        Vec::<T>::deserialize(deserializer).map(Self::from)
    }
}

#[cfg(all(test, tests_sim_pathfinding))]
mod tests {
    use super::*;

    #[test]
    fn spatial_regional_plane_partial_tiles_save_cow_and_refusal() {
        let values:Vec<u16>=(0..19*11).collect();
        let mut plane=RegionalPlane::from(values.clone());
        assert!(plane.enable(19,11,8));
        assert_eq!(plane.summary(),Some((6,209)));
        assert_eq!(plane.iter().copied().collect::<Vec<_>>(),values);
        let original=plane.clone();
        let wire=crate::util::save_codec::serialize(&values).unwrap();
        assert_eq!(crate::util::save_codec::serialize(&plane).unwrap(),wire);
        let restored:RegionalPlane<u16>=crate::util::save_codec::deserialize(&wire).unwrap();
        assert_eq!(restored,plane);
        assert_eq!(restored.tile(),None);
        let mut schedule=RegionalCohortSchedule::default();
        schedule.observe(0,[((0,0),(1,0))]);
        let edits=vec![(0,900),(8,901),(208,902)];
        assert!(plane.publish_unique(vec![(8,5),(8,6)],true,&schedule).is_none());
        assert!(plane.publish_unique(vec![(0,5),(209,6)],true,&schedule).is_none());
        assert_eq!(plane,original);
        let report=plane.publish_unique(edits.clone(),true,&schedule).unwrap();
        assert_eq!((report.writes,report.regions,report.scheduled_groups,report.coalesced_jobs),(3,3,2,1));
        for i in 0..6 {assert_eq!(original.shares_tile(&plane,i), Some(![0,1,5].contains(&i)));}
        let mut expected=values;
        for(i,value)in edits{expected[i]=value;}
        assert_eq!(plane.to_vec(),expected);
        assert_eq!(original.to_vec(),(0..209).collect::<Vec<_>>());
        assert_eq!(crate::util::save_codec::serialize(&plane).unwrap(),
            crate::util::save_codec::serialize(&expected).unwrap());
    }
}
