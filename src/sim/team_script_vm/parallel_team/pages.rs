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

#[derive(Default)]
pub(super) struct Orders {
    pages: Vec<Page>,
    len: usize,
}

#[derive(Clone, Copy)]
pub(super) struct Ticket {
    pub(super) id: u64,
    pub(super) stamp: u64,
}

#[derive(Default)]
struct Page {
    tickets: Vec<Ticket>,
    live: u32,
    runs: u32,
    centers: u32,
    payloads: Vec<Option<CenterPlan>>,
}

#[derive(Default)]
struct Work {
    page: Page,
    recruits: Vec<u64>,
    leaders: Vec<u64>,
    ops: Vec<MemberOp>,
}

#[derive(Default)]
pub(super) struct Plans {
    pub(super) orders: Orders,
    pub(super) recruits: Vec<u64>,
    pub(super) scans: PatrolScans,
    pub(super) ops: Vec<MemberOp>,
    #[cfg(all(test, tests_sim_teams))]
    pub(super) leaders: Vec<u64>,
}

impl Page {
    #[inline]
    fn index(mask: u32, at: usize) -> Option<usize> {
        let bit = 1 << (at % WIDTH);
        (mask & bit != 0).then(|| (mask & (bit - 1)).count_ones() as usize)
    }
}

impl Orders {
    pub(super) fn compute(
        len: usize,
        reads: Option<&PatrolReads<'_>>,
        plan: impl Fn(usize, &mut Vec<MemberOp>) -> Option<TeamOrder> + Sync,
    ) -> Plans {
        let pages = crate::sim::parallel::map_indices_with_worker_init(
            len.div_ceil(WIDTH),
            || (),
            |(), page| {
                let start = page * WIDTH;
                let end = (start + WIDTH).min(len);
                let mut out = Work::default();
                let page = &mut out.page;
                page.tickets.reserve_exact(end - start);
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
                out
            },
        );
        let mut plans = Plans::default();
        plans.orders.len = len;
        plans.orders.pages.reserve_exact(pages.len());
        let mut leaders = Vec::new();
        for mut work in pages {
            if !work.ops.is_empty() {
                let ops_base = plans.ops.len() as u32;
                for payload in &mut work.page.payloads {
                    if let Some(center) = payload.as_mut() {
                        center.orders.offset_ops(ops_base);
                    }
                }
                plans.ops.extend(work.ops);
            }
            plans.orders.pages.push(work.page);
            plans.recruits.extend(work.recruits);
            leaders.extend(work.leaders);
        }
        if let Some(reads) = reads {
            plans.scans = Self::scan(&leaders, reads);
        }
        #[cfg(all(test, tests_sim_teams))]
        {
            plans.leaders = leaders;
        }
        plans
    }

    /// The due patrol leaders' target scans, one work item each, with the
    /// answers in the leaders' order. Each scan answers as it would alone,
    /// so the work's split over threads changes nothing.
    fn scan(leaders: &[u64], reads: &PatrolReads<'_>) -> PatrolScans {
        let mut scans = PatrolScans::default();
        if leaders.is_empty() {
            return scans;
        }
        let answers = crate::sim::parallel::map(leaders, |&leader| {
            let mut answer = PatrolScans::default();
            reads.guard(leader, &mut answer);
            answer
        });
        for answer in answers {
            scans.append(answer);
        }
        scans
    }

    /// Read the wake mask again after each dispatched turn. Work on this
    /// very page can change a later team or remove its slot entirely.
    #[inline]
    pub(super) fn next(&self, mut at: usize, wakes: impl Fn(usize) -> u32) -> Option<usize> {
        while at < self.len {
            let index = at / WIDTH;
            let page = &self.pages[index];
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
        let page = self.pages.get(at / WIDTH)?;
        Some(page.tickets[Page::index(page.live, at)?])
    }

    #[inline]
    pub(super) fn runs(&self, at: usize) -> bool {
        self.pages[at / WIDTH].runs & (1 << (at % WIDTH)) != 0
    }

    #[inline]
    pub(super) fn center(&self, at: usize) -> Option<CenterPlan> {
        let page = self.pages.get(at / WIDTH)?;
        page.payloads[Page::index(page.centers, at)?]
    }

    pub(super) fn take_center(&mut self, at: usize) -> Option<CenterPlan> {
        let page = self.pages.get_mut(at / WIDTH)?;
        page.payloads[Page::index(page.centers, at)?].take()
    }
}

#[cfg(all(test, tests_sim_teams))]
mod tests {
    use super::*;

    #[test]
    fn gaps_and_consumed_centers_do_not_shift_the_remaining_orders() {
        let mut plans = Orders::compute(3 * WIDTH + 1, None, |at, _| {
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
        });
        assert!(plans.orders.ticket(plans.orders.len()).is_none());
        for from in 0..=plans.orders.len() {
            for mask in [0u32, u32::MAX, 1 << 31, 0x0202_0202] {
                let expected = (from..plans.orders.len()).find(|&at| {
                    at % 5 != 3 && (at % 3 != 1 || mask & (1 << (at % WIDTH)) != 0)
                });
                assert_eq!(plans.orders.next(from, |_| mask), expected);
            }
        }
        let mut leaders = Vec::new();
        let mut recruits = Vec::new();
        for at in 0..plans.orders.len() {
            if at % 5 == 3 {
                assert!(plans.orders.ticket(at).is_none());
                continue;
            }
            let ticket = plans.orders.ticket(at).unwrap();
            assert_eq!(ticket.id, u64::MAX - at as u64);
            assert_eq!(ticket.stamp, 10 + at as u64);
            assert_eq!(plans.orders.runs(at), at % 3 != 1);
            let expected = (at % 3 == 0).then_some(at as u64);
            assert_eq!(plans.orders.center(at).and_then(|c| c.closest), expected);
            assert_eq!(
                plans.orders.take_center(at).and_then(|c| c.closest),
                expected
            );
            assert!(plans.orders.take_center(at).is_none());
            if at % 9 == 0 {
                leaders.push(at as u64);
            }
            if at % 7 == 0 {
                recruits.push(ticket.id);
            }
        }
        assert_eq!(plans.leaders, leaders);
        assert_eq!(plans.recruits, recruits);
    }
}
