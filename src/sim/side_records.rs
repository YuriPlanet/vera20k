//! Sparse per-object records kept in stable-id order.
//!
//! The three per-object side tables (`MinerStore`, `SpawnManagerStore`,
//! `SlaveManagerStore`) are read through views that do not carry the
//! `EntityStore` (presentation copies detach it), so their records stay keyed
//! by stable ID. The keys sit in a sorted vector of their own, so a lookup
//! searches ids alone and never steps over the records between them.

/// Physical manager owner, or the explicit coordinator bucket for records
/// whose actor has not yet been admitted. This is execution metadata only.
type Owner = Option<(u16,u16)>;

#[derive(Debug,Clone)]
struct RegionalRecords<T> {
    owners:std::collections::BTreeMap<u64,Owner>,
    buckets:std::collections::BTreeMap<Owner,std::collections::BTreeMap<u64,T>>,
    transfers:u64,
}

impl<T> RegionalRecords<T> {
    fn insert(&mut self,id:u64,owner:Owner,value:T) {
        assert!(self.owners.insert(id,owner).is_none());
        assert!(self.buckets.entry(owner).or_default().insert(id,value).is_none());
    }
    fn remove(&mut self,id:u64)->Option<T> {
        let owner=self.owners.remove(&id)?;
        let bucket=self.buckets.get_mut(&owner).expect("side record owner");
        let value=bucket.remove(&id).expect("side record row");
        if bucket.is_empty(){self.buckets.remove(&owner);}
        Some(value)
    }
    fn get(&self,id:u64)->Option<&T> {
        self.buckets.get(self.owners.get(&id)?)?.get(&id)
    }
    fn get_mut(&mut self,id:u64)->Option<&mut T> {
        let owner=*self.owners.get(&id)?;
        self.buckets.get_mut(&owner)?.get_mut(&id)
    }
}

/// Stable native IDs and canonical iteration are unchanged. Regional
/// buckets contain the actual records, never a projection or mirror.
#[derive(Debug, Clone)]
pub(crate) struct SideRecords<T> {
    ids: Vec<u64>,
    values: Vec<T>,
    regional:Option<RegionalRecords<T>>,
}

impl<T> Default for SideRecords<T> {
    fn default() -> Self {
        Self {ids:Vec::new(),values:Vec::new(),regional:None}
    }
}

impl<T> SideRecords<T> {
    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = (u64, &T)> {
        // Both branches have exact native lengths and stable-ID order.
        // A regional directory stores only IDs/owners, not record copies.
        let regional=self.regional.as_ref();
        let dense=self.ids.iter().copied().zip(&self.values);
        let owned=regional.into_iter().flat_map(|r|r.owners.keys().map(move |&id|(id,r.get(id).expect("owned side record"))));
        // Keep ordinary iteration allocation-free; the exact-size wrapper
        // avoids imposing an ExactSizeIterator bound on flat_map.
        Exact {remaining:regional.map_or(self.ids.len(),|r|r.owners.len()),iter:dense.chain(owned)}
    }

    #[inline]
    pub(crate) fn get(&self, id: u64) -> Option<&T> {
        if let Some(r)=&self.regional {return r.get(id);}
        let index = self.ids.binary_search(&id).ok()?;
        Some(&self.values[index])
    }

    #[inline]
    pub(crate) fn get_mut(&mut self, id: u64) -> Option<&mut T> {
        if let Some(r)=&mut self.regional {return r.get_mut(id);}
        let index = self.ids.binary_search(&id).ok()?;
        Some(&mut self.values[index])
    }

    #[inline]
    pub(crate) fn contains_key(&self, id: u64) -> bool {
        self.get(id).is_some()
    }

    pub(crate) fn insert(&mut self, id: u64, value: T) -> Option<T> {
        if let Some(r)=&mut self.regional {
            // Replacement retains its original physical owner. Native
            // constructors may create records before the actor is visible.
            let owner=r.owners.get(&id).copied().flatten();
            let old=r.remove(id);
            r.insert(id,owner,value);
            return old;
        }
        match self.ids.binary_search(&id) {
            Ok(index) => Some(std::mem::replace(&mut self.values[index], value)),
            Err(index) => {
                self.ids.insert(index, id);
                self.values.insert(index, value);
                None
            }
        }
    }

    pub(crate) fn remove(&mut self, id: u64) -> Option<T> {
        if let Some(r)=&mut self.regional {return r.remove(id);}
        let index = self.ids.binary_search(&id).ok()?;
        self.ids.remove(index);
        Some(self.values.remove(index))
    }

    pub(crate) fn replace_from_btree(&mut self, records: std::collections::BTreeMap<u64, T>) {
        // Native load/restore may replace the table. The next coordinator
        // boundary installs physical ownership from the restored actors.
        self.regional=None;
        (self.ids, self.values) = records.into_iter().unzip();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.regional.as_ref().map_or(self.ids.is_empty(),|r|r.owners.is_empty())
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = u64> + '_ {
        self.iter().map(|(id,_)|id)
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        let mut refs=Vec::new();
        if let Some(r)=&mut self.regional {
            refs.extend(r.buckets.values_mut().flat_map(|b|b.iter_mut()));
            refs.sort_unstable_by_key(|(id,_)|**id);
        }
        self.values.iter_mut().chain(refs.into_iter().map(|(_,v)|v))
    }

    /// Install or reconcile at an actual quiescent native frame boundary.
    /// Move every existing record in stable order. The actor's physical
    /// owner, not its current coordinate or House, determines the bucket.
    pub(crate) fn reconcile_regions(&mut self,owner:impl Fn(u64)->Owner)->usize {
        if self.regional.is_none() {
            let mut r=RegionalRecords{owners:Default::default(),buckets:Default::default(),transfers:0};
            for (id,v) in std::mem::take(&mut self.ids).into_iter().zip(std::mem::take(&mut self.values)){
                r.insert(id,owner(id),v);
            }
            self.regional=Some(r);
            return 0;
        }
        let r=self.regional.as_mut().unwrap();
        let changes:Vec<_>=r.owners.iter().filter_map(|(&id,&old)|{
            let next=owner(id);
            (next!=old).then_some((id,next))
        }).collect();
        for &(id,next) in &changes {
            let value=r.remove(id).expect("side record transfer source");
            r.insert(id,next,value);
        }
        r.transfers+=changes.len() as u64;
        changes.len()
    }

    pub(crate) fn regional_summary(&self)->Option<(usize,usize,usize,u64)> {
        self.regional.as_ref().map(|r|(r.buckets.keys().filter(|k|k.is_some()).count(),
            r.owners.len(),r.buckets.get(&None).map_or(0,|b|b.len()),r.transfers))
    }

    pub(crate) fn physical_owner(&self,id:u64)->Option<Owner> {
        self.regional.as_ref()?.owners.get(&id).copied()
    }

    /// Ordered coordinator receiver: resolve against the current physical
    /// actor owner. Native constructor/replacement can change that owner
    /// within a frame, so reconcile before the existing mutable borrow.
    /// This path never authorizes an independent worker.
    pub(crate) fn get_owned_mut(&mut self,id:u64,owner:Owner)->Option<&mut T> {
        if let Some(r)=&mut self.regional {
            let old=*r.owners.get(&id)?;
            if old!=owner {
                let value=r.remove(id).expect("manager rebind source");
                r.insert(id,owner,value);
                r.transfers+=1;
            }
            return r.get_mut(id);
        }
        let index=self.ids.binary_search(&id).ok()?;
        Some(&mut self.values[index])
    }
}

struct Exact<I> {remaining:usize,iter:I}
impl<I:Iterator> Iterator for Exact<I> {
    type Item=I::Item;
    fn next(&mut self)->Option<Self::Item>{
        let value=self.iter.next();
        if value.is_some(){self.remaining-=1;}
        value
    }
    fn size_hint(&self)->(usize,Option<usize>){(self.remaining,Some(self.remaining))}
}
impl<I:Iterator> ExactSizeIterator for Exact<I> {}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::SideRecords;
    use std::collections::BTreeMap;

    #[test]
    fn spatial_scope_side_records_move_actual_values_and_preserve_native_order() {
        let mut records=SideRecords::default();
        for id in [9,2,7] {records.insert(id,vec![id,10]);}
        assert_eq!(records.reconcile_regions(|id|Some(((id%2) as u16,0))),0);
        assert!(records.ids.is_empty() && records.values.is_empty());
        assert_eq!(records.regional_summary(),Some((2,3,0,0)));
        let before:Vec<_>=records.iter().map(|(id,v)|(id,v.clone())).collect();
        assert_eq!(records.reconcile_regions(|_|Some((2,0))),3);
        assert_eq!(records.iter().map(|(id,v)|(id,v.clone())).collect::<Vec<_>>(),before);
        assert_eq!(records.regional_summary(),Some((1,3,0,3)));
        records.insert(4,vec![4,10]);
        assert_eq!(records.physical_owner(4),Some(None));
        records.get_owned_mut(4,Some((3,0))).unwrap().push(20);
        assert_eq!(records.physical_owner(4),Some(Some((3,0))));
        for v in records.values_mut(){v.push(30);}
        assert_eq!(records.keys().collect::<Vec<_>>(),vec![2,4,7,9]);
        assert_eq!(records.remove(4),Some(vec![4,10,20,30]));
        assert_eq!(records.regional_summary(),Some((1,3,0,4)));
        eprintln!("spatial_scope_side_records actual_rows=true stable_order=true transfers=4 native_constructor_lane=true");
    }

    /// The same edits leave the same rows, and give the same answers, as the
    /// ordered map this replaces, a second insert of a stored ID included.
    #[test]
    fn edits_match_an_ordered_map() {
        let mut records = SideRecords::default();
        let mut map = BTreeMap::new();
        for (step, id) in [9_u64, 2, 7, 2, 4, 9, 1].into_iter().enumerate() {
            assert_eq!(records.insert(id, step), map.insert(id, step));
        }
        for id in [7, 3, 1] {
            assert_eq!(records.remove(id), map.remove(&id));
        }
        for id in 0..10 {
            assert_eq!(records.get(id), map.get(&id));
            assert_eq!(records.contains_key(id), map.contains_key(&id));
        }
        *records.get_mut(4).unwrap() += 10;
        *map.get_mut(&4).unwrap() += 10;
        assert!(
            records
                .iter()
                .eq(map.iter().map(|(&id, value)| (id, value)))
        );
        let mut restored = SideRecords::default();
        restored.replace_from_btree(map);
        assert!(restored.iter().eq(records.iter()));
    }
}
