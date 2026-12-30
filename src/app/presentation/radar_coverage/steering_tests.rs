use super::*;

fn unit(start: u16) -> Tracker {
    let house = crate::sim::intern::StringInterner::new().intern("Americans");
    Tracker::new(house, start, 0, 120)
}

fn at(frame: u32) -> Situation<'static> {
    Situation {
        frame,
        now: f64::from(frame) * 0.02,
        online: true,
        route: None,
        base: None,
        emitter: Emitter { center: [30., 30.] },
        neighbours: &[],
        terrain: None,
        relief: None,
        altitude: 0.,
        air: &[],
    }
}

fn update(t: &mut Tracker, here: Situation<'_>, pings: &[[f32; 2]]) -> Sector {
    let result = t.steer(
        here,
        pings.iter().enumerate().map(|(id, &at)| (id as u64, at)),
    );
    t.seen += 1;
    result
}

#[test]
fn redraws_interpolate_the_same_turn_without_advancing_the_sweep() {
    let mut t = unit(65451);
    t.order(Order::Mode(Mode::Spin));
    update(&mut t, at(0), &[]);
    assert_eq!(t.present_turn(Some(0.5)), None);
    let scan = update(&mut t, at(1), &[]);
    assert_eq!(scan.bearing, 85);
    assert_eq!(t.present_turn(Some(0.25)), Some(65494));
    assert_eq!(t.swept, 170);
    for (phase, expected) in [(0.5, 0), (0.75, 43), (1., 85)] {
        assert_eq!(update(&mut t, at(1), &[]), scan);
        t.present_turn(Some(phase));
        assert_eq!(t.displayed_bearing(), expected);
        assert_eq!(t.bearing, 85);
        assert_eq!(t.swept, 0);
    }

    t.order(Order::Point(65451));
    update(&mut t, at(2), &[]);
    assert_eq!(t.present_turn(Some(0.5)), Some(0));
    assert_eq!(t.present_turn(None), None);
    assert_eq!(t.displayed_bearing(), 65451);
}

#[test]
fn a_skipped_tick_or_lost_link_discards_the_old_turn() {
    let mut t = unit(0);
    t.order(Order::Mode(Mode::Spin));
    update(&mut t, at(0), &[]);
    update(&mut t, at(1), &[]);
    assert_eq!(t.present_turn(Some(0.5)), Some(85));
    for here in [
        at(5),
        Situation {
            online: false,
            ..at(6)
        },
        at(7),
    ] {
        let scan = update(&mut t, here, &[]);
        assert_eq!(t.present_turn(Some(0.25)), None);
        assert_eq!(t.displayed_bearing(), scan.bearing);
    }
    update(&mut t, at(8), &[]);
    assert!(t.present_turn(Some(0.5)).is_some());
    t.stow(8);
    assert_eq!(t.present_turn(Some(0.5)), None);
}

#[test]
fn one_pass_travels_a_full_revolution_then_holds_the_original_bearing() {
    let mut t = unit(60000);
    update(&mut t, at(0), &[]);
    t.order(Order::Mode(Mode::Hold));
    t.order(Order::Scan);
    for tick in 1..=256 {
        let scan = update(&mut t, at(tick), &[]);
        assert_eq!(scan.bearing, 60000u16.wrapping_add((tick * 256) as u16));
        assert_eq!(t.scanning(), tick < 256);
    }
    assert!(!t.turning());
    let held = update(&mut t, at(1000), &[[27., 40.]]);
    assert_eq!(held.bearing, 60000);
    assert_eq!(held.degrees, 120);
    t.order(Order::Mode(Mode::Spin));
    assert_eq!(
        update(&mut t, at(1096), &[]).bearing,
        60000u16.wrapping_add(16384)
    );
    assert_eq!(update(&mut t, at(1384), &[]).bearing, 60000);
    assert_eq!(update(&mut t, at(1768), &[]).bearing, 60000);
    assert_eq!(t.swept, 65536);
    assert!(t.scanning());
}

#[test]
fn a_route_takes_priority_and_automatic_watch_ignores_already_covered_reports() {
    let mut t = unit(0);
    update(&mut t, at(0), &[]);
    let east = [[38., 30.], [37., 30.], [36., 30.]];
    let ahead = update(
        &mut t,
        Situation {
            route: Some(32768),
            ..at(100)
        },
        &east,
    );
    assert_eq!(ahead.bearing, 32768);
    let guarded = update(&mut t, at(100 + GUARD - 1), &east);
    assert_eq!(guarded.bearing, 32768);
    assert!(!t.scanning());
    let earlier = Assignment {
        terrain: None,
        emitter: at(0).emitter,
        sector: Sector {
            bearing: 16384,
            degrees: 120,
        },
        scanning: false,
        continuous: false,
        aircraft: [None; MAX_AIR_TRACKS],
    };
    let reports = unit(0).watch(&at(0), east.into_iter().chain([[18., 30.]]), &[earlier]);
    assert_eq!(reports.goal, 49152);
    assert!(reports.score > 0);
    let none = unit(0).watch(&at(0), east.into_iter(), &[earlier]);
    assert_eq!(none.score, 0);
}

#[test]
fn adjacent_automatic_arrays_split_their_watch_and_stagger_full_scans() {
    let (mut a, mut b) = (unit(0), unit(0));
    let mut first = false;
    let mut second = false;
    for frame in 0..=(FIRST_PASS + 560) {
        let emitter = at(frame).emitter;
        if b.scanning() {
            update(&mut b, at(frame), &[]);
            update(
                &mut a,
                Situation {
                    neighbours: &[b.assignment(emitter, None)],
                    ..at(frame)
                },
                &[],
            );
        } else {
            update(&mut a, at(frame), &[]);
            update(
                &mut b,
                Situation {
                    neighbours: &[a.assignment(emitter, None)],
                    ..at(frame)
                },
                &[],
            );
        }
        if frame == 0 {
            assert!(difference(a.bearing, b.bearing) >= 10 * STEP);
        }
        assert!(!(a.scanning() && b.scanning()), "both scanning at {frame}");
        first |= a.scanning();
        second |= b.scanning();
    }
    assert!(first && second);
}

#[test]
fn route_interrupts_only_unrequested_surveys_and_power_stops_rotation() {
    let mut t = unit(0);
    update(&mut t, at(0), &[]);
    update(&mut t, at(FIRST_PASS), &[]);
    assert!(t.scanning());
    let drive = |frame| Situation {
        route: Some(16384),
        ..at(frame)
    };
    update(&mut t, drive(FIRST_PASS + 1), &[]);
    assert!(!t.scanning());
    t.order(Order::Scan);
    update(&mut t, drive(FIRST_PASS + 2), &[]);
    assert!(t.scanning());
    let bearing = t.bearing;
    update(
        &mut t,
        Situation {
            online: false,
            ..at(500)
        },
        &[],
    );
    assert!(!t.scanning());
    assert_eq!(t.bearing, bearing);
    update(&mut t, at(2000), &[]);
    assert_eq!(t.bearing, bearing);
}

#[test]
fn automatic_air_tracking_tilts_and_releases_while_manual_tilt_wins() {
    let mut t = unit(0);
    let air = [AirReport {
        id: 7,
        at: [38., 30., 8. * 256.],
    }];
    let high = |frame| Situation {
        air: &air,
        ..at(frame)
    };
    update(&mut t, at(0), &[]);
    update(&mut t, high(4), &[]);
    assert!(t.following_air());
    assert!(t.air_only());
    assert_eq!(t.elevation, REST_TILT + 4);
    update(&mut t, high(60), &[]);
    assert_eq!(t.elevation, 51);
    let other = [t.assignment(at(60).emitter, None)];
    let mut second = unit(0);
    update(
        &mut second,
        Situation {
            neighbours: &other,
            ..high(60)
        },
        &[],
    );
    assert!(!second.following_air());
    t.order(Order::Tilt(Some(0)));
    update(&mut t, high(120), &[]);
    assert_eq!(t.elevation, 0);
    t.order(Order::Tilt(None));
    update(&mut t, high(180), &[]);
    assert_eq!(t.elevation, 51);
    update(&mut t, at(240), &[]);
    assert!(!t.following_air());
    assert!(!t.air_only());
    assert_eq!(t.elevation, REST_TILT);
}

#[test]
fn tracking_and_air_aim_respect_an_operators_fixed_arc() {
    let mut tracker = unit(0);
    let report = [AirReport {
        id: 7,
        at: [71., 30., 256.],
    }];
    let here = Situation {
        air: &report,
        ..at(0)
    };
    for (degrees, in_range) in [(120, false), (90, false), (75, false), (60, true)] {
        tracker.order(Order::Width(Some(degrees)));
        tracker.degrees = degrees;
        assert_eq!(tracker.air_aim(&here).is_some(), in_range);
        let watch = tracker.watch(&here, [[71., 30.]].into_iter(), &[]);
        assert_eq!(watch.score > 0, in_range);
    }
    assert_eq!(arc_reach(75), 40.5);
    assert_eq!(arc_reach(105), 33.);
    assert_eq!(arc_reach(1), 45.);
    assert_eq!(arc_reach(180), 30.);
}

#[test]
fn auto_selects_the_widest_viable_arc_without_oscillating_at_range_boundaries() {
    let mut t = unit(16384);
    update(&mut t, at(0), &[]);
    // Isolate ordinary reviews from the periodic survey.
    t.due = u32::MAX;
    let mut frame = GUARD;
    for (distance, width) in [
        (20., 120),
        (28.5, 90),
        (27.5, 90),
        (26., 120),
        (32., 90),
        (35., 60),
        (33.5, 60),
        (32., 90),
        (41., 60),
        (46., 120),
    ] {
        for _ in 0..REVIEW {
            let old = t.degrees;
            let sector = update(&mut t, at(frame), &[[30. + distance, 30.]]);
            assert_eq!(sector.bearing, 16384);
            assert!(sector.degrees.abs_diff(old) <= WIDTH_STEP as u16);
            frame += 1;
        }
        assert_eq!(t.degrees, width, "contact {distance} cells away");
    }
    assert!(!t.tracking);
    assert!(t.due < frame + FIRST_PASS);
}

#[test]
fn a_deep_survey_covers_every_bearing_then_checks_the_group_across_the_seam() {
    let mut t = unit(0);
    update(&mut t, at(0), &[]);
    t.begin_pass(false);
    let mut travel = 0;
    for tick in 1..=277 {
        let mut here = at(tick);
        here.emitter.center = [60., 60.];
        // The two distant returns straddle north. Each is only seen at one
        // end of the turn. A single closer target is reported many times.
        let report = match tick {
            30 => (1, [67., 20.]),
            277 => (2, [53., 20.]),
            _ => (3, [60., 68.]),
        };
        let sector = t.steer(here, [report].into_iter());
        if t.swept != 0 {
            assert_eq!(sector.degrees, 60);
            assert_eq!(t.swept, SWEEP);
        }
        travel += t.swept;
    }
    assert_eq!(travel, 65536);
    assert!(!t.scanning());
    assert!(t.tracking);
    assert_eq!(t.desired, 0);
    assert_eq!(t.watch_width, 60);
    // A sweep can remember where to look. It never supplies a fresh fix.
    assert_eq!(update(&mut t, at(460), &[]).degrees, 60);
    assert_eq!(update(&mut t, at(491), &[]).degrees, 120);
    assert!(!t.tracking);
}

#[test]
fn a_newer_report_beyond_reach_cancels_an_earlier_fix_in_the_same_turn() {
    let mut t = unit(0);
    update(&mut t, at(0), &[]);
    t.begin_pass(false);
    update(&mut t, at(20), &[[71., 30.]]);
    update(&mut t, at(30), &[[76., 30.]]);
    update(&mut t, at(276), &[]);
    update(&mut t, at(277), &[]);
    assert!(!t.scanning() && !t.tracking);
    assert_eq!(t.desired, 0);
    assert_eq!(t.watch_width, 120);
}

#[test]
fn manual_width_persists_through_survey_and_auto_can_follow_a_distant_air_report() {
    let mut t = unit(0);
    update(&mut t, at(0), &[]);
    t.order(Order::Width(Some(120)));
    for frame in 1..=500 {
        let sector = update(&mut t, at(frame), &[[71., 30.]]);
        assert_eq!(sector.degrees, 120);
    }
    assert!(!t.tracking);
    let air = [AirReport {
        id: 4,
        at: [71., 30., 1024.],
    }];
    let high = |frame| Situation {
        air: &air,
        ..at(frame)
    };
    update(&mut t, high(520), &[]);
    assert!(!t.following_air());
    t.order(Order::Width(None));
    let locked = update(&mut t, high(560), &[]);
    assert!(t.following_air());
    // Air tracks use the native bearing, without rounding to a voxel step.
    assert_eq!(locked.bearing, facing16_from_delta(1, 0));
    assert_eq!(locked.degrees, 60);
    t.order(Order::Point(32768));
    let held = update(&mut t, high(600), &[]);
    assert_eq!((held.bearing, held.degrees), (32768, 120));
    assert!(!t.following_air());
}

#[test]
fn driving_adjusts_range_for_the_route_without_chasing_a_contact_behind() {
    let mut t = unit(16384);
    update(&mut t, at(0), &[]);
    let drive = |frame| Situation {
        route: Some(16384),
        ..at(frame)
    };
    for (frame, ahead, width) in [(20, 41., 60), (40, 32., 90), (60, 20., 120)] {
        let sector = update(
            &mut t,
            drive(frame),
            &[[30. + ahead, 30.], [22., 30.], [21., 31.]],
        );
        assert_eq!(
            sector,
            Sector {
                bearing: 16384,
                degrees: width
            }
        );
        assert_eq!(t.status(), "EN ROUTE");
    }
}

#[test]
fn air_mode_searches_past_ground_reports_then_keeps_the_long_range_lock() {
    let mut t = unit(0);
    t.order(Order::Mode(Mode::AirTrack));
    update(&mut t, at(0), &[]);
    update(&mut t, at(30), &[[42., 30.]]);
    assert_eq!(t.swept, 30 * 256);
    assert!(t.scanning());
    assert!(!t.tracking);
    let mut plane = [AirReport {
        id: 7,
        at: [50., 30., 800.],
    }];
    update(
        &mut t,
        Situation {
            air: &plane,
            ..at(60)
        },
        &[],
    );
    assert_eq!(t.tracked_aircraft(), [Some(7), None, None]);
    assert!(!t.scanning());
    plane[0].at[0] = 90.;
    for mode in [Mode::Auto, Mode::AirTrack] {
        t.order(Order::Mode(mode));
        update(
            &mut t,
            Situation {
                air: &plane,
                ..at(90)
            },
            &[],
        );
        assert_eq!(t.tracked_aircraft(), [Some(7), None, None]);
    }
    plane[0].at[0] = 98.;
    update(
        &mut t,
        Situation {
            air: &plane,
            ..at(120)
        },
        &[],
    );
    assert!(t.scanning());
    assert!(!t.following_air());
    assert!(t.air_only());
}

#[test]
fn three_beams_keep_their_ids_through_crossings_and_refill_only_vacant_slots() {
    let mut t = unit(16384);
    t.order(Order::Mode(Mode::AirTrack));
    let plane = |id, x| AirReport {
        id,
        at: [x, 30., 800.],
    };
    let track = |t: &mut Tracker, frame, reports: &[AirReport]| {
        update(
            t,
            Situation {
                air: reports,
                ..at(frame)
            },
            &[],
        );
        t.tracked_aircraft()
    };
    let first = [plane(3, 90.), plane(2, 85.), plane(1, 85.)];
    let slots = [Some(1), Some(2), Some(3)];
    assert_eq!(track(&mut t, 0, &first), slots);
    let crossing = [plane(4, 40.), plane(3, 80.), plane(2, 87.), plane(1, 92.)];
    assert_eq!(track(&mut t, 1, &crossing), slots);
    // The other array can take the fourth return without stealing a lock.
    let neighbours = [t.assignment(at(1).emitter, None)];
    let mut other = unit(16384);
    other.order(Order::Mode(Mode::AirTrack));
    update(
        &mut other,
        Situation {
            air: &crossing,
            neighbours: &neighbours,
            ..at(1)
        },
        &[],
    );
    assert_eq!(other.tracked_aircraft(), [Some(4), None, None]);
    let mut leaving = crossing;
    leaving[2] = plane(2, 98.);
    assert_eq!(track(&mut t, 2, &leaving), [Some(1), Some(4), Some(3)]);
    t.order(Order::Mode(Mode::Auto));
    assert_eq!(track(&mut t, 3, &[]), [None; MAX_AIR_TRACKS]);
    assert!(!t.air_only());
}

#[test]
fn distant_air_search_respects_terrain_range_and_sector_until_locked() {
    let side = 100;
    let ridge = super::super::Relief::new(
        side,
        (0..side * side)
            .map(|i| Some((if i % side == 60 { 4 } else { 0 }, 0)))
            .collect(),
    );
    let emitter = at(0).emitter;
    let mut t = unit(16384);
    t.order(Order::Mode(Mode::AirTrack));
    update(&mut t, at(0), &[]);
    let far = [97.5, 30., 1024.];
    assert!(t.receives_air(emitter, &ridge, 7, far));
    assert!(!t.receives_air(emitter, &ridge, 7, [97.6, 30., 1024.]));
    assert!(!t.receives_air(emitter, &ridge, 7, [97.5, 30., 256.]));
    let behind = [10., 30., 1024.];
    assert!(!t.receives_air(emitter, &ridge, 7, behind));
    let air = [AirReport { id: 7, at: far }];
    update(
        &mut t,
        Situation {
            air: &air,
            relief: Some(&ridge),
            ..at(1)
        },
        &[],
    );
    assert!(t.receives_air(emitter, &ridge, 7, behind));
    t.order(Order::Mode(Mode::Auto));
    assert!(t.receives_air(emitter, &ridge, 7, far));
    assert!(!t.receives_air(emitter, &ridge, 8, far));
    t.order(Order::Mode(Mode::Hold));
    assert!(!t.receives_air(emitter, &ridge, 7, far));
}

#[test]
fn group_hold_and_tilt_follow_the_displayed_tracking_member() {
    use super::super::{RadarCoverage, controls::Key};
    let mut coverage = RadarCoverage::default();
    let mut lead = unit(0);
    update(&mut lead, at(0), &[]);
    let mut active = unit(16384);
    let air = [AirReport {
        id: 10,
        at: [38., 30., 2048.],
    }];
    update(
        &mut active,
        Situation {
            air: &air,
            ..at(60)
        },
        &[],
    );
    coverage.arrays.insert(1, lead);
    coverage.arrays.insert(2, active);
    coverage.controls.selection = vec![1, 2];
    coverage.controls.resolve(&[1, 2], &mut coverage.arrays);

    let shown = coverage.readout(false).unwrap().tracker;
    let east = facing16_from_delta(1, 0);
    assert_eq!((shown.bearing, shown.elevation), (east, 51));
    coverage.operate(Key::Lower);
    coverage.operate(Key::Order(Order::Mode(Mode::Hold)));
    assert_eq!(coverage.controls.current, Some(1));
    for t in coverage.arrays.values() {
        assert_eq!(t.tilt, Some(39));
        assert_eq!(t.steering_order(), Order::Point(east));
    }
}

#[test]
fn a_neighbour_behind_a_ridge_cannot_claim_the_open_side() {
    let side = 84;
    let ridge = super::super::Relief::new(
        side,
        (0..side * side)
            .map(|i| Some((if i % side == 35 { 4 } else { 0 }, 0)))
            .collect(),
    );
    let west = Emitter {
        center: [30.5, 30.5],
    };
    let east = Emitter {
        center: [40.5, 30.5],
    };
    let at_west = Cover::terrain(&ridge, west, 45.);
    let at_east = Cover::terrain(&ridge, east, 45.);
    let contact = [62.5, 30.5];
    assert!(!at_west.sees(contact) && at_east.sees(contact));

    let mut peer = unit(16384);
    peer.order(Order::Width(Some(60)));
    let blocked = Situation {
        terrain: Some(&at_west),
        emitter: west,
        ..at(0)
    };
    assert_eq!(peer.watch(&blocked, [contact].into_iter(), &[]).score, 0);
    let open = Situation {
        terrain: Some(&at_east),
        emitter: east,
        ..at(0)
    };
    let other = [peer.assignment(west, Some(&at_west))];
    let watch = unit(0).watch(&open, [contact].into_iter(), &other);
    assert_eq!((watch.goal, watch.degrees), (16384, 120));
    assert!(watch.score > 0);
}
