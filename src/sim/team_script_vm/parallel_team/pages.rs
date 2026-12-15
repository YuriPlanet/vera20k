// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Team order is the order of the live slots at the start of the pass.
//! Keep identity and write stamp together. Only teams with a center to
//! publish carry that payload. The pages collect the due patrol leaders,
//! whose target scans then run as a work list of their own: a scan costs
//! far more than a team's plan, and the patrols gather on few pages. The
//! answers keep team order.

use super::{CenterPlan, MemberOp, PatrolReads, PatrolScans, TeamOrder};

const WIDTH: usize = u32::BITS as usize;

#[derive(Debug, Default)]
pub(super) struct Orders {
    pages: Vec<Work>,
    active_pages: usize,
    len: usize,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Ticket {
    pub(super) id: u64,
    pub(super) stamp: u64,
}

#[derive(Debug, Default)]
struct Page {
    tickets: Vec<Ticket>,
    live: u32,
    runs: u32,
    centers: u32,
    payloads: Vec<Option<CenterPlan>>,
}

#[derive(Debug, Default)]
struct Work {
    page_idx: usize,
    page: Page,
    recruits: Vec<u64>,
    leaders: Vec<u64>,
    ops: Vec<MemberOp>,
}

impl Page {
    #[inline]
    fn index(mask: u32, at: usize) -> Option<usize> {
        let bit = 1 << (at % WIDTH);
        (mask & bit != 0).then(|| (mask & (bit - 1)).count_ones() as usize)
    }

    fn clear(&mut self) {
        self.tickets.clear();
        self.live = 0;
        self.runs = 0;
        self.centers = 0;
        self.payloads.clear();
    }
}

impl Work {
    fn new(page_idx: usize) -> Self {
        Self {
            page_idx,
            page: Page {
                tickets: Vec::with_capacity(WIDTH),
                ..Page::default()
            },
            recruits: Vec::new(),
            leaders: Vec::new(),
            ops: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.page.clear();
        self.recruits.clear();
        self.leaders.clear();
        self.ops.clear();
    }
}

impl Orders {
    pub(super) fn clear(&mut self) {
        for work in &mut self.pages[..self.active_pages] {
            work.clear();
        }
        self.active_pages = 0;
        self.len = 0;
    }

    pub(super) fn compute_into(
        &mut self,
        len: usize,
        reads: Option<&PatrolReads<'_>>,
        patrol_scans: &mut PatrolScans,
        ops: &mut Vec<MemberOp>,
        recruits: &mut Vec<u64>,
        leaders: &mut Vec<u64>,
        plan: impl Fn(usize, &mut Vec<MemberOp>) -> Option<TeamOrder> + Sync,
    ) {
        let needed = len.div_ceil(WIDTH);
        if self.pages.len() < needed {
            let old_len = self.pages.len();
            self.pages.reserve(needed - old_len);
            for page_idx in old_len..needed {
                self.pages.push(Work::new(page_idx));
            }
        }
        self.active_pages = needed;
        self.len = len;
        crate::sim::parallel::for_each_mut(&mut self.pages[..needed], |out| {
            out.clear();
            let start = out.page_idx * WIDTH;
            let end = (start + WIDTH).min(len);
            let page = &mut out.page;
            for at in start..end {
                let Some(order) = plan(at, &mut out.ops) else {
                    continue;
                };
                let bit = 1 << (at - start);
                page.live |= bit;
                page.tickets.push(Ticket {
                    id: order.id,
                    stamp: order.stamp,
                });
                if order.runs {
                    page.runs |= bit;
                }
                if let Some(center) = order.center {
                    page.centers |= bit;
                    page.payloads.push(Some(center));
                }
                if order.recruits {
                    out.recruits.push(order.id);
                }
                if let Some(leader) = order.patrol_leader {
                    out.leaders.push(leader);
                }
            }
        });
        ops.clear();
        recruits.clear();
        leaders.clear();
        for work in &mut self.pages[..needed] {
            if !work.ops.is_empty() {
                let ops_base = ops.len() as u32;
                for payload in &mut work.page.payloads {
                    if let Some(center) = payload.as_mut() {
                        center.orders.offset_ops(ops_base);
                    }
                }
                ops.extend_from_slice(&work.ops);
            }
            recruits.extend_from_slice(&work.recruits);
            leaders.extend_from_slice(&work.leaders);
        }
        if let Some(reads) = reads {
            Self::scan(leaders, reads, patrol_scans);
        }
    }

    /// The due patrol leaders' target scans, written in place into reused
    /// slots in the leaders' order. Each scan answers as it would alone, so
    /// the work's split over threads changes nothing.
    fn scan(leaders: &[u64], reads: &PatrolReads<'_>, patrol_scans: &mut PatrolScans) {
        if leaders.is_empty() {
            patrol_scans.clear();
            return;
        }
        patrol_scans.prepare(leaders);
        crate::sim::parallel::for_each_mut(patrol_scans.active_slots_mut(), |slot| {
            reads.guard_slot(slot);
        });
    }

    /// Read the wake mask again after each dispatched turn. Work on this
    /// very page can change a later team or remove its slot entirely.
    #[inline]
    pub(super) fn next(&self, mut at: usize, wakes: impl Fn(usize) -> u32) -> Option<usize> {
        while at < self.len {
            let index = at / WIDTH;
            let page = &self.pages[index].page;
            let due = page.live & (page.runs | wakes(index)) & (u32::MAX << (at % WIDTH));
            if due != 0 {
                return Some(index * WIDTH + due.trailing_zeros() as usize);
            }
            at = (index + 1) * WIDTH;
        }
        None
    }

    #[cfg(all(test, tests_sim_teams))]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(super) fn ticket(&self, at: usize) -> Option<Ticket> {
        let page = &self.pages[..self.active_pages].get(at / WIDTH)?.page;
        Some(page.tickets[Page::index(page.live, at)?])
    }

    #[inline]
    pub(super) fn runs(&self, at: usize) -> bool {
        self.pages[..self.active_pages][at / WIDTH].page.runs & (1 << (at % WIDTH)) != 0
    }

    #[inline]
    pub(super) fn center(&self, at: usize) -> Option<CenterPlan> {
        let page = &self.pages[..self.active_pages].get(at / WIDTH)?.page;
        page.payloads[Page::index(page.centers, at)?]
    }

    pub(super) fn take_center(&mut self, at: usize) -> Option<CenterPlan> {
        let page = &mut self.pages[..self.active_pages].get_mut(at / WIDTH)?.page;
        page.payloads[Page::index(page.centers, at)?].take()
    }
}

#[cfg(all(test, tests_sim_teams))]
mod tests {
    use super::*;

    #[test]
    fn gaps_and_consumed_centers_do_not_shift_the_remaining_orders() {
        let mut orders = Orders::default();
        let mut scans = PatrolScans::default();
        let mut ops = Vec::new();
        let mut actual_recruits = Vec::new();
        let mut actual_leaders = Vec::new();
        orders.compute_into(
            3 * WIDTH + 1,
            None,
            &mut scans,
            &mut ops,
            &mut actual_recruits,
            &mut actual_leaders,
            |at, _| {
                (at % 5 != 3).then_some(TeamOrder {
                    id: u64::MAX - at as u64,
                    stamp: 10 + at as u64,
                    runs: at % 3 != 1,
                    recruits: at % 7 == 0,
                    patrol_leader: (at % 9 == 0).then_some(at as u64),
                    center: (at % 3 == 0).then_some(CenterPlan {
                        zone: None,
                        closest: Some(at as u64),
                        center_unchanged: false,
                        steady: super::super::Steady::No,
                        orders: super::super::OrderPlan::None,
                    }),
                })
            },
        );
        assert!(orders.ticket(orders.len()).is_none());
        for from in 0..=orders.len() {
            for mask in [0u32, u32::MAX, 1 << 31, 0x0202_0202] {
                let expected = (from..orders.len()).find(|&at| {
                    at % 5 != 3 && (at % 3 != 1 || mask & (1 << (at % WIDTH)) != 0)
                });
                assert_eq!(orders.next(from, |_| mask), expected);
            }
        }
        let mut leaders = Vec::new();
        let mut recruits = Vec::new();
        for at in 0..orders.len() {
            if at % 5 == 3 {
                assert!(orders.ticket(at).is_none());
                continue;
            }
            let ticket = orders.ticket(at).unwrap();
            assert_eq!(ticket.id, u64::MAX - at as u64);
            assert_eq!(ticket.stamp, 10 + at as u64);
            assert_eq!(orders.runs(at), at % 3 != 1);
            let expected = (at % 3 == 0).then_some(at as u64);
            assert_eq!(orders.center(at).and_then(|c| c.closest), expected);
            assert_eq!(orders.take_center(at).and_then(|c| c.closest), expected);
            assert!(orders.take_center(at).is_none());
            if at % 9 == 0 {
                leaders.push(at as u64);
            }
            if at % 7 == 0 {
                recruits.push(ticket.id);
            }
        }
        assert_eq!(actual_leaders, leaders);
        assert_eq!(actual_recruits, recruits);

        // Reusing `orders` with a smaller count leaves no stale pages visible.
        orders.compute_into(
            WIDTH + 2,
            None,
            &mut scans,
            &mut ops,
            &mut actual_recruits,
            &mut actual_leaders,
            |at, _| {
                Some(TeamOrder {
                    id: 100 + at as u64,
                    stamp: 1,
                    runs: at == WIDTH + 1,
                    recruits: false,
                    patrol_leader: None,
                    center: None,
                })
            },
        );
        assert_eq!(orders.len(), WIDTH + 2);
        assert!(orders.ticket(WIDTH + 2).is_none());
        assert!(orders.ticket(2 * WIDTH).is_none());
        assert_eq!(orders.next(0, |_| 0), Some(WIDTH + 1));
        assert!(actual_leaders.is_empty());
        assert!(actual_recruits.is_empty());
    }
}
