//! Native slot-placement adapter for the independent physical column.
use std::ops::{Deref, DerefMut};
use vera20k_sim_storage::sim::slots::Placement;
use vera20k_spatial_core::column::Column as CoreColumn;
pub use vera20k_spatial_core::column::RegionKey;

#[derive(Debug,Clone,Copy,PartialEq,Eq)]
pub(super) struct StorageConfig {
    pub tile_side:u16,
    pub parallel:bool,
}

impl StorageConfig {
    pub fn region(self,x:u16,y:u16)->RegionKey {
        (x/self.tile_side,y/self.tile_side)
    }
}

#[derive(Debug, Clone)]
pub(super) struct Column<T>(CoreColumn<T>);

impl<T> Default for Column<T> {
    fn default() -> Self { Self(CoreColumn::default()) }
}
impl<T> Deref for Column<T> {
    type Target = CoreColumn<T>;
    #[inline]
    fn deref(&self) -> &Self::Target { &self.0 }
}
impl<T> DerefMut for Column<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target { &mut self.0 }
}
impl<T> Column<T> {
    #[inline]
    pub fn write(&mut self, edit: Placement, key: RegionKey, value: T) {
        self.0.write_with(edit.index(), edit.reuses_row(), key, value,
            |dense, value| edit.write(dense, value));
    }
}

#[cfg(all(test,tests_sim_world))]
mod tests {
    use super::*;
    use vera20k_sim_storage::sim::slots::Slots;

    #[test]
    fn spatial_column_real_storage_lifecycle_keeps_global_order() {
        let mut slots=Slots::default();
        let mut column=Column::default();
        for (id,key) in [(1,(0,0)),(3,(1,0)),(5,(0,0))] {
            column.write(slots.place(id),key,id);
        }
        column.regionalize(&[(0,0),(1,0),(0,0)]);
        column.write(slots.place(2),(2,0),2);
        assert_eq!(column.iter().copied().collect::<Vec<_>>(),vec![1,2,3,5]);
        column.write(slots.place(3),(0,0),33);
        assert_eq!(column.region(2),Some((0,0)));
        for value in column.iter_mut() {*value+=10;}
        slots.remove(2);
        let keep=[true,false,true,true];
        slots.compact(|_,_|{});
        column.retain_mask(&keep);
        assert_eq!(column.iter().copied().collect::<Vec<_>>(),vec![11,43,15]);
        assert_eq!(column.region(0),Some((0,0)));
        assert_eq!(column.region(1),Some((0,0)));
        assert_eq!(column.region(2),Some((0,0)));
        let mut buckets=column.buckets_mut().unwrap().values_mut();
        assert_eq!(buckets.next().unwrap().values.len(),3);
        assert!(buckets.next().is_none());
    }
}
