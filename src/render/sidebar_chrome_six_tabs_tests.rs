use super::*;

fn solid_entry(w: u32, h: u32, rgba: [u8; 4]) -> RenderedChromeEntry {
    let mut buf = vec![0u8; (w * h * 4) as usize];
    for px in buf.as_chunks_mut::<4>().0 {
        *px = rgba;
    }
    RenderedChromeEntry {
        indices: vec![0u8; (w * h) as usize],
        rgba: buf,
        width: w,
        height: h,
    }
}

fn clone_entry(entry: &RenderedChromeEntry) -> RenderedChromeEntry {
    RenderedChromeEntry {
        indices: entry.indices.clone(),
        rgba: entry.rgba.clone(),
        width: entry.width,
        height: entry.height,
    }
}

fn set_px(entry: &mut RenderedChromeEntry, x: u32, y: u32, c: [u8; 4]) {
    let off = ((y * entry.width + x) * 4) as usize;
    entry.rgba[off..off + 4].copy_from_slice(&c);
}

/// Build a synthetic Soviet-like brushed silver tab with a deep ruby-red idle
/// emblem surrounded by bright silver bevel pixels and a molten-gold active emblem.
fn silver_tab_with_red_gold_emblem(
    w: u32,
    h: u32,
    ix0: u32,
    ix1: u32,
    iy0: u32,
    iy1: u32,
) -> Vec<Option<RenderedChromeEntry>> {
    let blank = solid_entry(w, h, [175, 178, 185, 255]);
    let mut idle = clone_entry(&blank);
    let mut active = clone_entry(&blank);
    // Stamp bright silver rim around the emblem (the pixel class that tricked the old luma sort).
    for y in iy0.saturating_sub(1)..=(iy1 + 1).min(h - 1) {
        for x in ix0.saturating_sub(1)..=(ix1 + 1).min(w - 1) {
            set_px(&mut idle, x, y, [242, 244, 250, 255]);
            set_px(&mut active, x, y, [242, 244, 250, 255]);
        }
    }
    for y in iy0..=iy1 {
        for x in ix0..=ix1 {
            set_px(&mut idle, x, y, [216, 12, 16, 255]);
            set_px(&mut active, x, y, [252, 224, 24, 255]);
        }
    }
    vec![Some(idle), Some(active), Some(blank)]
}

/// Shared realistic Allied blue-glass 28x27 tab fixture with vertical gradient,
/// arched outer chrome bevels on Tabs 0 & 3, peaked Building roof, 1px bright
/// cyan bottom specular rims, and soft anti-aliased bottom edges.
fn make_allied_realistic_tab(
    tab_idx: usize,
    active_fg: [u8; 4],
) -> Vec<Option<RenderedChromeEntry>> {
    let mut blank = solid_entry(28, 27, [33, 105, 255, 255]);
    for y in 0..27u32 {
        for x in 0..28u32 {
            let c = if y <= 1 || y == 26 {
                [28, 30, 38, 255]
            } else if y <= 3 {
                [115, 220, 255, 255]
            } else if y >= 25 {
                [18, 44, 118, 255]
            } else if tab_idx == 1 && x == 0 {
                [33, 60, 115, 255]
            } else if x == 25 {
                [123, 231, 255, 255]
            } else if x == 26 {
                [99, 211, 255, 255]
            } else if x == 27 && tab_idx == 2 {
                [60, 56, 51, 255]
            } else if x == 27 {
                [33, 60, 115, 255]
            } else {
                let g = (89 + ((y.saturating_sub(4) * 60) / 19)).min(152) as u8;
                let r = (24 + ((y.saturating_sub(4) * 28) / 19)).min(52) as u8;
                [r, g, 255, 255]
            };
            set_px(&mut blank, x, y, c);
        }
    }
    if tab_idx == 0 {
        for y in 0..27 {
            set_px(&mut blank, 0, y, [188, 192, 198, 255]);
        }
        for x in 1..15u32 {
            let drop = ((15 - x) * 5 / 14).min(5);
            for y in 0..(2 + drop) {
                set_px(&mut blank, x, y, [156, 162, 174, 255]);
            }
        }
    } else if tab_idx == 3 {
        for y in 0..27 {
            set_px(&mut blank, 27, y, [188, 192, 198, 255]);
        }
        for x in 13..27u32 {
            let drop = ((x - 12) * 5 / 14).min(5);
            for y in 0..(2 + drop) {
                set_px(&mut blank, x, y, [156, 162, 174, 255]);
            }
        }
    }

    let make_lit = |dr: i32, dg: i32, db: i32| {
        let mut e = clone_entry(&blank);
        for y in 2..26u32 {
            for x in 0..28u32 {
                let p = entry_pixel(&blank, x, y);
                if i32::from(p[2]) - i32::from(p[0]) > 40 {
                    set_px(
                        &mut e,
                        x,
                        y,
                        [
                            (i32::from(p[0]) + dr).clamp(0, 255) as u8,
                            (i32::from(p[1]) + dg).clamp(0, 255) as u8,
                            (i32::from(p[2]) + db).clamp(0, 255) as u8,
                            255,
                        ],
                    );
                }
            }
        }
        e
    };
    let lit_ref = make_lit(64, 62, 16);
    let mut f0 = clone_entry(&blank);
    let mut f1 = make_lit(64, 62, 16);
    let mut f3 = clone_entry(&blank);
    let mut f4 = clone_entry(&blank);

    let paint = |f0: &mut RenderedChromeEntry,
                 f1: &mut RenderedChromeEntry,
                 f3: &mut RenderedChromeEntry,
                 f4: &mut RenderedChromeEntry,
                 x: u32,
                 y: u32,
                 strength: f32| {
        let pb = entry_pixel(&blank, x, y);
        let p1b = entry_pixel(&lit_ref, x, y);
        let blend = |bg: [u8; 4], fg: [u8; 4], a: f32| -> [u8; 4] {
            [
                clamp_u8(lerp_f32(f32::from(bg[0]), f32::from(fg[0]), a)),
                clamp_u8(lerp_f32(f32::from(bg[1]), f32::from(fg[1]), a)),
                clamp_u8(lerp_f32(f32::from(bg[2]), f32::from(fg[2]), a)),
                255,
            ]
        };
        set_px(f0, x, y, blend(pb, [0, 28, 165, 255], strength));
        set_px(f1, x, y, blend(p1b, active_fg, strength));
        set_px(f3, x, y, blend(pb, [8, 16, 74, 255], strength));
        set_px(f4, x, y, blend(pb, [0, 28, 165, 255], strength));
    };
    let paint_rim = |f0: &mut RenderedChromeEntry,
                     f1: &mut RenderedChromeEntry,
                     f3: &mut RenderedChromeEntry,
                     f4: &mut RenderedChromeEntry,
                     x: u32,
                     y: u32| {
        set_px(f0, x, y, [120, 210, 255, 255]);
        set_px(f1, x, y, [185, 250, 255, 255]);
        set_px(f3, x, y, [120, 210, 255, 255]);
        set_px(f4, x, y, [120, 210, 255, 255]);
    };

    match tab_idx {
        0 => {
            for y in 4..=23u32 {
                let (x0, x1) = match y {
                    4 => (13, 14),
                    5 => (11, 16),
                    6 => (9, 18),
                    7 => (7, 20),
                    8..=9 => (5, 22),
                    _ => (6, 21),
                };
                let s = if y == 4 {
                    0.35
                } else if y == 5 {
                    0.55
                } else if y == 23 {
                    0.72
                } else {
                    1.0
                };
                for x in x0..=x1 {
                    paint(&mut f0, &mut f1, &mut f3, &mut f4, x, y, s);
                }
            }
            for x in 6..=21u32 {
                paint_rim(&mut f0, &mut f1, &mut f3, &mut f4, x, 24);
            }
        }
        1 => {
            for y in 5..=22u32 {
                let inset = if y <= 12 { 0 } else { (y - 12) / 2 };
                let s = if y == 22 { 0.85 } else { 1.0 };
                for x in (5 + inset)..=(21 - inset) {
                    paint(&mut f0, &mut f1, &mut f3, &mut f4, x, y, s);
                }
            }
            for x in 10..=16u32 {
                paint_rim(&mut f0, &mut f1, &mut f3, &mut f4, x, 23);
            }
        }
        2 => {
            for y in 4..=22u32 {
                let s = if y == 22 { 0.45 } else { 1.0 };
                for x in 7..=18u32 {
                    paint(&mut f0, &mut f1, &mut f3, &mut f4, x, y, s);
                }
            }
            for x in 7..=18u32 {
                paint_rim(&mut f0, &mut f1, &mut f3, &mut f4, x, 23);
            }
        }
        _ => {
            for y in 5..=24u32 {
                let s = if y == 24 { 0.42 } else { 1.0 };
                for x in 5..=21u32 {
                    paint(&mut f0, &mut f1, &mut f3, &mut f4, x, y, s);
                }
            }
        }
    }
    vec![Some(f0), Some(f1), Some(blank), Some(f3), Some(f4)]
}

#[test]
fn six_tab_spans_fit_allied_and_soviet_bays_exactly() {
    let allied = six_tab_spans(115);
    assert_eq!(allied.map(|(_, w)| w), [20, 19, 19, 19, 19, 19]);
    assert_eq!(allied[5].0 + allied[5].1, 115);

    let soviet = six_tab_spans(128);
    assert_eq!(soviet.map(|(_, w)| w), [22, 21, 21, 21, 21, 22]);
    assert_eq!(soviet[5].0 + soviet[5].1, 128);
}

#[test]
fn synthesize_builds_six_by_five_frames_with_anchor_icon_for_all_themes() {
    for (theme, pitch, tab_w, tab_h) in [
        (SidebarTheme::Allied, 29, 28, 27),
        (SidebarTheme::Soviet, 32, 32, 28),
        (SidebarTheme::Yuri, 32, 32, 28),
    ] {
        let frames = vec![
            Some(solid_entry(tab_w, tab_h, [60, 70, 90, 255])),
            Some(solid_entry(tab_w, tab_h, [60, 70, 90, 255])),
            Some(solid_entry(tab_w, tab_h, [60, 70, 90, 255])),
        ];
        let synth = synthesize(theme, pitch, [&frames, &frames, &frames, &frames], None)
            .expect("6-tab chrome should synthesize");
        let total_w: u32 = synth.iter().map(|tab| tab[0].width).sum();
        assert_eq!(total_w, pitch * 3 + tab_w);
        // Idle (frame 0) and Active (frame 1) must differ from blank (frame 2) on Naval Anchor tab.
        assert_ne!(synth[5][0].rgba, synth[5][2].rgba);
        assert_ne!(synth[5][1].rgba, synth[5][0].rgba);
    }
}

#[test]
fn synthesize_preserves_saturated_red_idle_icon_on_bright_silver_plate() {
    let frames = silver_tab_with_red_gold_emblem(32, 28, 8, 23, 6, 21);
    let synth = synthesize(
        SidebarTheme::Soviet,
        32,
        [&frames, &frames, &frames, &frames],
        None,
    )
    .expect("Soviet 6-tab chrome should synthesize");

    // Regression check: Aircraft (tab 4) & Anchor (tab 5) idle frames must sample
    // true ruby-red body color, not bright grey bevel pixels, and keep the silver plate untinted.
    for tab_idx in [4usize, 5usize] {
        let idle = &synth[tab_idx][0];
        let red_px = (0..idle.height)
            .flat_map(|y| (0..idle.width).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let p = entry_pixel(idle, x, y);
                i32::from(p[0]) - i32::from(p[1]) > 100
                    && i32::from(p[0]) - i32::from(p[2]) > 100
            })
            .count();
        assert!(
            red_px >= 20,
            "tab {tab_idx} idle icon must be saturated red (got only {red_px} red px)"
        );
    }

    // Active silver plate must not wash out when stock art keeps the plate unchanged.
    let corner_blank = entry_pixel(&synth[4][2], 2, 2);
    let corner_active = entry_pixel(&synth[4][1], 2, 2);
    assert_eq!(corner_active, corner_blank);
}

#[test]
fn synthesize_scales_narrow_tall_infantry_proportionally_to_peers() {
    let wide_icon = silver_tab_with_red_gold_emblem(32, 28, 6, 25, 4, 23); // 20x20
    let tall_narrow = silver_tab_with_red_gold_emblem(32, 28, 10, 21, 3, 24); // 12x22
    let synth = synthesize(
        SidebarTheme::Soviet,
        32,
        [&wide_icon, &wide_icon, &tall_narrow, &wide_icon],
        None,
    )
    .expect("6-tab chrome should synthesize");

    let red_height = |entry: &RenderedChromeEntry| -> u32 {
        let mut min_y = entry.height;
        let mut max_y = 0u32;
        for y in 0..entry.height {
            for x in 0..entry.width {
                let p = entry_pixel(entry, x, y);
                if i32::from(p[0]) - i32::from(p[1]) > 80 {
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        max_y.saturating_sub(min_y) + 1
    };

    let h_def = red_height(&synth[1][0]);
    let h_inf = red_height(&synth[2][0]);
    assert!(
        h_inf <= h_def + 2,
        "narrow tall Infantry icon ({h_inf}px) must not loom taller than Defense ({h_def}px)"
    );
}

#[test]
fn synthesize_leaves_neutral_chrome_untinted_on_allied_active_tab() {
    // Allied-like 28x27 tab: neutral silver corner at top-right, bright blue glass body,
    // active frame brightens the blue glass to cyan while keeping the silver corner neutral.
    let mut blank = solid_entry(28, 27, [48, 126, 224, 255]);
    let mut idle = clone_entry(&blank);
    let mut active = solid_entry(28, 27, [120, 192, 218, 255]);
    for y in 0..4 {
        for x in 24..28 {
            let silver = [196, 198, 202, 255];
            set_px(&mut blank, x, y, silver);
            set_px(&mut idle, x, y, silver);
            set_px(&mut active, x, y, silver);
        }
    }
    for y in 6..21 {
        for x in 6..21 {
            set_px(&mut idle, x, y, [10, 42, 170, 255]);
            set_px(&mut active, x, y, [16, 108, 224, 255]);
        }
    }
    let frames = vec![Some(idle), Some(active), Some(blank)];
    let synth = synthesize(
        SidebarTheme::Allied,
        29,
        [&frames, &frames, &frames, &frames],
        None,
    )
    .expect("Allied 6-tab chrome should synthesize");

    // Tab 5's top-right outer corner (silver housing) must remain neutral grey when active.
    let corner = entry_pixel(&synth[5][1], synth[5][1].width - 2, 1);
    let chroma =
        corner[0].max(corner[1]).max(corner[2]) - corner[0].min(corner[1]).min(corner[2]);
    assert!(
        chroma <= 12,
        "silver chrome corner must stay neutral on active Allied tab, got {corner:?}"
    );
}

#[test]
fn synthesize_middle_heals_four_tab_top_notches_and_draws_six_tab_dividers() {
    let w = 168u32;
    let h = 69u32;
    let tab_x = 20u32;
    let tab_y = 39u32;
    let pitch = 32u32;
    let bay_w = 128u32;

    let mut side1 = solid_entry(w, h, [160, 165, 170, 255]);
    for y in 0..h {
        for x in 0..w {
            let c = if y < 31 {
                if x == 84 {
                    [12, 12, 12, 255]
                } else {
                    [150, 150, 150, 255]
                }
            } else if y < 34 {
                [16, 16, 16, 255]
            } else {
                [160, 165, 170, 255]
            };
            set_px(&mut side1, x, y, c);
        }
    }
    // Stamp the 3 old 4-tab dark vertical divider notches across Y=34..69.
    for seam in 1..=3u32 {
        let sx = tab_x + seam * pitch;
        for y in 34..h {
            set_px(&mut side1, sx, y, [24, 24, 24, 255]);
        }
    }

    // Build 6 distinct blank capsules with dark right-edge divider seams.
    let spans = six_tab_spans(bay_w);
    let blanks: [RenderedChromeEntry; 6] = std::array::from_fn(|i| {
        let (_, sw) = spans[i];
        let mut p = solid_entry(sw, 28, [160, 165, 170, 255]);
        if i < 5 {
            for y in 0..28 {
                set_px(&mut p, sw - 1, y, [24, 24, 24, 255]);
            }
        }
        p
    });
    let blank_refs: [&RenderedChromeEntry; 6] = std::array::from_fn(|i| &blanks[i]);

    let patched = synthesize_middle_for_six_tabs(&side1, tab_x, tab_y, pitch, blank_refs)
        .expect("side1 should synthesize for 6-tab mode");

    // 1. Repair/Sell center seam above the dark trough must remain untouched.
    assert_eq!(entry_pixel(&patched, 84, 20), [12, 12, 12, 255]);

    // 2. Old 4-tab divider notch at tab_x + 32 (= 52) on the upper rim (Y=36) must be healed.
    let healed = entry_pixel(&patched, tab_x + pitch, 36);
    assert!(
        healed[0] > 100 && healed[1] > 100,
        "old 4-tab seam at x={} must be healed, got {:?}",
        tab_x + pitch,
        healed
    );

    // 3. All 5 new 6-tab divider seams must appear on both the upper rim (Y=36) and sockets (Y=50).
    for span in spans.iter().take(5) {
        let div_x = tab_x + span.0 + span.1;
        let rim_dark = entry_pixel(&patched, div_x, 36);
        assert!(
            rim_dark[0] < 60 && rim_dark[1] < 60 && rim_dark[2] < 60,
            "new 6-tab rim notch expected at x={}, got {:?}",
            div_x,
            rim_dark
        );
        let socket_dark = entry_pixel(&patched, div_x - 1, 50);
        assert!(
            socket_dark[0] < 50 && socket_dark[1] < 50 && socket_dark[2] < 50,
            "new 6-tab socket seam expected at x={}, got {:?}",
            div_x - 1,
            socket_dark
        );
    }
}

#[test]
fn synthesize_refuses_degenerate_or_tiny_blank_frames() {
    for (w, h) in [(0u32, 0u32), (0, 28), (32, 0), (4, 4), (7, 28)] {
        let tiny = vec![Some(solid_entry(w, h, [80, 90, 100, 255]))];
        let valid = vec![Some(solid_entry(32, 28, [80, 90, 100, 255]))];
        assert!(
            synthesize(
                SidebarTheme::Soviet,
                32,
                [&valid, &tiny, &valid, &valid],
                None,
            )
            .is_none(),
            "degenerate {w}x{h} tab frame must return None without panicking"
        );
    }
}

#[test]
fn synthesize_middle_preserves_repair_sell_above_trough_and_bottom_frame() {
    // Curved-steel side1 (Soviet/Yuri style): Repair/Sell center seam above y=38,
    // dark horizontal trough sitting right across tab_y=39, bright silver
    // arch below y=40, and golden bottom housing border at y=67..68.
    let w = 168u32;
    let h = 69u32;
    let tab_x = 20u32;
    let tab_y = 39u32;
    let pitch = 32u32;
    let bay_w = 128u32;
    let mut side1 = solid_entry(w, h, [175, 178, 185, 255]);
    for y in 0..h {
        for x in 0..w {
            let c = if y <= 37 {
                if x == 84 {
                    [18, 18, 22, 255]
                } else {
                    [142, 146, 154, 255]
                }
            } else if y <= 40 {
                // Dark trough sitting at tab_y=39 (luma < 40).
                [16, 18, 20, 255]
            } else if y >= 67 {
                // Golden bottom housing rim below tab_y + tab_h (39 + 28 = 67).
                [220, 192, 68, 255]
            } else {
                [190, 194, 202, 255]
            };
            set_px(&mut side1, x, y, c);
        }
    }
    let spans = six_tab_spans(bay_w);
    let blanks: [RenderedChromeEntry; 6] = std::array::from_fn(|i| {
        let mut p = solid_entry(spans[i].1, 28, [190, 194, 202, 255]);
        for y in 0..2 {
            for x in 0..spans[i].1 {
                set_px(&mut p, x, y, [16, 18, 20, 255]);
            }
        }
        p
    });
    let blank_refs: [&RenderedChromeEntry; 6] = std::array::from_fn(|i| &blanks[i]);

    let patched = synthesize_middle_for_six_tabs(&side1, tab_x, tab_y, pitch, blank_refs)
        .expect("Soviet/Yuri side1 should synthesize");

    // Every pixel above tab_y (including Repair/Sell center seam at x=84)
    // and every pixel on the bottom frame (y >= 67) must stay bit-exact.
    for y in 0..tab_y {
        for x in 0..w {
            assert_eq!(
                entry_pixel(&patched, x, y),
                entry_pixel(&side1, x, y),
                "Repair/Sell region above trough changed at ({x}, {y})"
            );
        }
    }
    for y in (tab_y + 28)..h {
        for x in 0..w {
            assert_eq!(
                entry_pixel(&patched, x, y),
                entry_pixel(&side1, x, y),
                "bottom housing frame changed at ({x}, {y})"
            );
        }
    }
}

#[test]
fn synthesize_middle_leaves_smooth_allied_upper_arch_untouched() {
    let w = 168u32;
    let h = 69u32;
    let tab_x = 26u32;
    let tab_y = 39u32;
    let pitch = 29u32;
    let bay_w = 115u32;
    let mut side1 = solid_entry(w, h, [168, 174, 188, 255]);
    // Smooth unbroken bright chrome arch above tab_y=39 (no 4-tab dark notches).
    for y in 0..34 {
        for x in 0..w {
            set_px(&mut side1, x, y, [12, 16, 22, 255]);
        }
    }
    for y in 66..h {
        for x in 0..w {
            set_px(&mut side1, x, y, [128, 134, 148, 255]);
        }
    }
    let spans = six_tab_spans(bay_w);
    let blanks: [RenderedChromeEntry; 6] =
        std::array::from_fn(|i| solid_entry(spans[i].1, 27, [44, 118, 224, 255]));
    let blank_refs: [&RenderedChromeEntry; 6] = std::array::from_fn(|i| &blanks[i]);

    let patched = synthesize_middle_for_six_tabs(&side1, tab_x, tab_y, pitch, blank_refs)
        .expect("Allied side1 should synthesize");

    for y in 0..tab_y {
        for x in 0..w {
            assert_eq!(
                entry_pixel(&patched, x, y),
                entry_pixel(&side1, x, y),
                "smooth Allied upper arch changed at ({x}, {y})"
            );
        }
    }
    for y in (tab_y + 27)..h {
        for x in 0..w {
            assert_eq!(
                entry_pixel(&patched, x, y),
                entry_pixel(&side1, x, y),
                "Allied bottom housing border changed at ({x}, {y})"
            );
        }
    }
}

#[test]
fn synthesize_middle_heals_m_roof_peaks_and_cuts_pitch_black_center_valley() {
    // M-shaped weathered stone roof: peaks rise to y=33 around old
    // seams x=50..51 & x=114..115, center valley dips to y=37 at x=82..83,
    // dark red backdrop sits above the roof, and 2px pure-black dividers
    // sit at dx = -2, -1 of each 4-tab seam (50..51, 82..83, 114..115).
    let w = 168u32;
    let h = 69u32;
    let tab_x = 20u32;
    let tab_y = 39u32;
    let pitch = 32u32;
    let bay_w = 128u32;
    let roof_top = |x: u32| -> u32 {
        // Peak y=33 at x=50 and x=114, valley y=37 at x=82..83.
        let d_l = (x as i32 - 50).abs();
        let d_r = (x as i32 - 114).abs();
        let d = d_l.min(d_r).min(32) as u32;
        33 + (d * 4) / 32
    };
    let mut side1 = solid_entry(w, h, [145, 138, 126, 255]);
    for y in 0..h {
        for x in 0..w {
            if y < roof_top(x) {
                set_px(&mut side1, x, y, [52, 8, 6, 255]); // dark red backdrop
            } else if y < tab_y {
                set_px(&mut side1, x, y, [224, 218, 206, 255]); // bright stone roof
            } else if y >= tab_y + 28 {
                set_px(&mut side1, x, y, [132, 126, 116, 255]); // bottom border
            }
        }
    }
    for seam in 1..=3u32 {
        let sx = tab_x + seam * pitch;
        for x in (sx - 2)..sx {
            for y in roof_top(x)..(tab_y + 25) {
                set_px(&mut side1, x, y, [0, 0, 0, 255]);
            }
        }
    }

    let spans = six_tab_spans(bay_w);
    let blanks: [RenderedChromeEntry; 6] = std::array::from_fn(|i| {
        let mut p = solid_entry(spans[i].1, 28, [145, 138, 126, 255]);
        if i < 5 {
            for y in 0..25 {
                set_px(&mut p, spans[i].1 - 2, y, [0, 0, 0, 255]);
                set_px(&mut p, spans[i].1 - 1, y, [0, 0, 0, 255]);
            }
        }
        p
    });
    let blank_refs: [&RenderedChromeEntry; 6] = std::array::from_fn(|i| &blanks[i]);
    let patched = synthesize_middle_for_six_tabs(&side1, tab_x, tab_y, pitch, blank_refs)
        .expect("M-roof side1 should synthesize");

    // 1. Old 4-tab seams at peaks (x=50..51, 114..115) are healed to bright
    // stone with intact peaks (no dark-red bleed into y=34..38).
    for x in [50u32, 51, 114, 115] {
        for y in 34..tab_y {
            let p = entry_pixel(&patched, x, y);
            assert!(
                luma_u8(p) > 170.0,
                "peak seam at ({x},{y}) must heal to bright stone, got {p:?}"
            );
        }
    }

    // 2. All 5 new 6-tab boundaries cut pitch-black (< 12 luma) through the
    // upper stone roof, INCLUDING the center valley at x=82..83 (y=37..38).
    let mut acc = 0u32;
    for span in spans.iter().take(5) {
        acc += span.1;
        let div_x = tab_x + acc;
        for x in (div_x - 2)..div_x {
            let p = entry_pixel(&patched, x, 38);
            assert!(
                luma_u8(p) < 12.0,
                "new 6-tab roof divider at ({x}, 38) must be pitch black, got {p:?}"
            );
        }
    }
    // Explicitly check center valley row y=37 (previously dropped by cap_shift).
    for x in [82u32, 83] {
        let p = entry_pixel(&patched, x, 37);
        assert!(
            luma_u8(p) < 12.0,
            "center valley roof divider at ({x}, 37) must be pitch black, got {p:?}"
        );
    }

    // 3. Bottom border below tab_y + 28 untouched.
    for y in (tab_y + 28)..h {
        for x in 0..w {
            assert_eq!(entry_pixel(&patched, x, y), entry_pixel(&side1, x, y));
        }
    }
}

#[test]
fn synthesize_continuous_band_straightens_slanted_seams_and_eliminates_flat_row0_blip() {
    // Subcase A: curved arch with slanted outer seams (tab00|tab01, tab02|tab03)
    // and straight vertical center seam (tab01|tab02).
    let make_curved_blank = |tab_idx: usize| -> RenderedChromeEntry {
        let mut e = solid_entry(32, 28, [195, 198, 206, 255]);
        for x in 0..32u32 {
            let gx = tab_idx as u32 * 32 + x;
            let dist = (gx as f32 - 64.0).abs() / 64.0;
            let top_y = (5.0 - 4.0 * dist * dist).round() as u32;
            let bot_y = 25u32;
            for y in 0..top_y {
                set_px(&mut e, x, y, [14, 14, 16, 255]);
            }
            for y in (bot_y + 1)..28 {
                set_px(&mut e, x, y, [16, 16, 18, 255]);
            }
        }
        // Straight vertical center seam on b1 right + b2 left.
        if tab_idx == 1 {
            for y in 5..=25 {
                set_px(&mut e, 31, y, [62, 64, 68, 255]);
            }
        } else if tab_idx == 2 {
            for y in 5..=25 {
                set_px(&mut e, 0, y, [62, 64, 68, 255]);
            }
        }
        // Slanted outer seam on b0 right (leans inward at top).
        if tab_idx == 0 {
            for y in 3..=25 {
                let sx = if y < 14 { 30 } else { 31 };
                set_px(&mut e, sx, y, [55, 57, 60, 255]);
            }
        } else if tab_idx == 1 {
            for y in 3..=25 {
                if y < 14 {
                    set_px(&mut e, 0, y, [55, 57, 60, 255]);
                }
            }
        }
        e
    };
    let b: [RenderedChromeEntry; 4] = std::array::from_fn(make_curved_blank);
    let bay = build_six_blank_plates([&b[0], &b[1], &b[2], &b[3]], 32, None);
    // Tab 1's right boundary (`1|2`) must be straight vertical with NO dark wedge
    // sticking out at x = span_w - 2 on upper rows.
    let p1 = &bay.plates[1];
    let w1 = bay.spans[1].1;
    let upper_inner = pixel_at(p1, w1, w1 - 2, 8);
    let upper_seam = pixel_at(p1, w1, w1 - 1, 8);
    assert!(
        luma_u8(upper_inner) > 150.0,
        "Tab 1|2 must have no slanted dark wedge at w-2, got {upper_inner:?}"
    );
    assert!(
        luma_u8(upper_seam) < 110.0,
        "Tab 1|2 must carry straight vertical seam at w-1, got {upper_seam:?}"
    );

    // Subcase B: flat dark-grid bay whose center valley `b1` has a soft
    // anti-aliased row 0 (`[30, 30, 30]`) while rows 1..22 are pure black.
    let make_flat_blank = |tab_idx: usize| -> RenderedChromeEntry {
        let mut e = solid_entry(32, 28, [152, 146, 134, 255]);
        if tab_idx < 3 {
            for y in 0..24 {
                let c = if tab_idx == 1 && y == 0 {
                    [28, 28, 28, 255]
                } else {
                    [0, 0, 0, 255]
                };
                set_px(&mut e, 30, y, c);
                set_px(&mut e, 31, y, c);
            }
        }
        e
    };
    let fb: [RenderedChromeEntry; 4] = std::array::from_fn(make_flat_blank);
    let fbay = build_six_blank_plates([&fb[0], &fb[1], &fb[2], &fb[3]], 32, None);
    for i in 0..5 {
        let sw = fbay.spans[i].1;
        let p_row0 = pixel_at(&fbay.plates[i], sw, sw - 1, 0);
        assert!(
            luma_u8(p_row0) < 8.0,
            "flat dark-grid tab {i} seam row 0 must snap to pure black, got {p_row0:?}"
        );
    }
}

#[test]
fn synthesize_symmetric_rollers_isolates_center_rib_to_middle_boundary() {
    // Cylindrical roller tabs: narrow 2px dark outer seams, wide 5px dark+teal
    // center divider on `b1` right (x=27..32) and `b2` left (x=0..5).
    let make_roller = |tab_idx: usize| -> RenderedChromeEntry {
        let mut e = solid_entry(32, 28, [136, 142, 144, 255]);
        // Narrow dark sidewalls on both edges of every roller.
        for y in 0..28 {
            for x in 0..2 {
                set_px(&mut e, x, y, [14, 20, 20, 255]);
            }
            for x in 30..32 {
                set_px(&mut e, x, y, [14, 20, 20, 255]);
            }
        }
        // Wide teal-accented center divider bar at b1 right + b2 left.
        if tab_idx == 1 {
            for y in 0..28 {
                for x in 27..32 {
                    let c = if x == 31 {
                        [18, 92, 90, 255]
                    } else {
                        [16, 26, 26, 255]
                    };
                    set_px(&mut e, x, y, c);
                }
            }
        } else if tab_idx == 2 {
            for y in 0..28 {
                for x in 0..5 {
                    let c = if x == 0 {
                        [18, 92, 90, 255]
                    } else {
                        [16, 26, 26, 255]
                    };
                    set_px(&mut e, x, y, c);
                }
            }
        }
        e
    };
    let b: [RenderedChromeEntry; 4] = std::array::from_fn(make_roller);
    let bay = build_six_blank_plates([&b[0], &b[1], &b[2], &b[3]], 32, None);

    // Tab 1 right edge (`1|2`) must NOT carry the teal center rib.
    let p1 = &bay.plates[1];
    let w1 = bay.spans[1].1;
    let seam12 = pixel_at(p1, w1, w1 - 1, 14);
    assert!(
        seam12[1] < 40,
        "Tab 1|2 must stay narrow dark seam without leaked teal rib, got {seam12:?}"
    );

    // Tab 2 right edge and Tab 3 left edge (`2|3`) MUST carry the center teal rib.
    let p2 = &bay.plates[2];
    let w2 = bay.spans[2].1;
    let p3 = &bay.plates[3];
    let w3 = bay.spans[3].1;
    assert!(
        pixel_at(p2, w2, w2 - 1, 14)[1] > 70,
        "Tab 2|3 right side should carry center teal rib"
    );
    assert!(
        pixel_at(p3, w3, 0, 14)[1] > 70,
        "Tab 2|3 left side should carry center teal rib"
    );
}

#[test]
fn detect_arch_band_ignores_isolated_low_luma_bottom_noise() {
    let w = 28u32;
    let h = 27u32;
    let mut entry = solid_entry(w, h, [18, 20, 24, 255]);
    for y in 3..=25 {
        for x in 0..w {
            set_px(&mut entry, x, y, [46, 122, 226, 255]); // luma ~ 111
        }
    }
    // Inject isolated luma ~32 dark-blue noise on row 26 (the exact pixel
    // class that caused vertical bottom dents on Allied Tabs 3 & 4).
    set_px(&mut entry, 14, 26, [12, 30, 88, 255]);

    let (_top, bot) = detect_arch_band(&entry.rgba, w, h);
    assert!(
        (bot[14] - bot[12]).abs() < 0.5,
        "isolated row-26 low-luma pixel must not dent arch bottom: bot[12]={}, bot[14]={}",
        bot[12],
        bot[14]
    );
}

#[test]
fn synthesize_preserves_stone_plate_dark_outline_opens_active_bottom_and_centers_icons() {
    // Build 4 weathered stone-plate tabs (32x28) with:
    // - 2px pure black vertical divider on right edge (x=30..31)
    // - 2px pure black horizontal bottom bar (y=23..24) in f0/f2 that opens
    //   into warm grey stone on f1 (active)
    // - Gold emblem framed by 1px black top-left outline & 1px white bottom-right rim.
    let make_tab = |has_right_seam: bool| -> Vec<Option<RenderedChromeEntry>> {
        let mut f2 = solid_entry(32, 28, [144, 138, 128, 255]);
        let mut f0 = solid_entry(32, 28, [154, 148, 138, 255]);
        let mut f1 = solid_entry(32, 28, [132, 126, 118, 255]);
        for y in 23..=24 {
            for x in 0..32 {
                set_px(&mut f2, x, y, [0, 0, 0, 255]);
                set_px(&mut f0, x, y, [0, 0, 0, 255]);
                // Active frame opens the bottom bar into stone!
                set_px(&mut f1, x, y, [136, 130, 122, 255]);
            }
        }
        if has_right_seam {
            for y in 0..25 {
                for x in 30..32 {
                    set_px(&mut f2, x, y, [0, 0, 0, 255]);
                    set_px(&mut f0, x, y, [0, 0, 0, 255]);
                    set_px(&mut f1, x, y, [0, 0, 0, 255]);
                }
            }
        }
        // Gold shield-like icon (x=8..21, y=5..19) with top-left black shadow
        // and bottom-right crisp white highlight.
        for y in 4..=20 {
            for x in 7..=22 {
                let is_body = (8..=21).contains(&x) && (5..=19).contains(&y);
                let is_tl = !is_body && (x == 7 || y == 4) && x <= 21 && y <= 19;
                let is_br = !is_body && (x == 22 || y == 20) && x >= 8 && y >= 5;
                if is_body {
                    set_px(&mut f0, x, y, [242, 186, 28, 255]);
                    set_px(&mut f1, x, y, [252, 240, 124, 255]);
                } else if is_tl {
                    set_px(&mut f0, x, y, [18, 16, 14, 255]);
                    set_px(&mut f1, x, y, [18, 16, 14, 255]);
                } else if is_br {
                    set_px(&mut f0, x, y, [252, 252, 248, 255]);
                    set_px(&mut f1, x, y, [252, 252, 248, 255]);
                }
            }
        }
        vec![Some(f0), Some(f1), Some(f2)]
    };

    let t0 = make_tab(true);
    let t1 = make_tab(true);
    let t2 = make_tab(true);
    let t3 = make_tab(false);
    let synth = synthesize(SidebarTheme::Soviet, 32, [&t0, &t1, &t2, &t3], None)
        .expect("stone-plate 6-tab chrome should synthesize");

    // 1. Active frame (f1) opens the bottom bar (y=23..24) into stone inside
    // the tab interior while keeping the right black vertical wall intact and
    // keeping idle (f0) bottom bar pure black.
    let t1_active = &synth[1][1];
    let t1_idle = &synth[1][0];
    assert!(
        luma_u8(entry_pixel(t1_active, 9, 23)) > 90.0,
        "active stone-plate tab must open bottom bar into stone"
    );
    assert!(
        luma_u8(entry_pixel(t1_idle, 9, 23)) < 15.0,
        "idle stone-plate tab must keep bottom bar pure black"
    );
    assert!(
        luma_u8(entry_pixel(t1_active, t1_active.width - 1, 23)) < 15.0,
        "active stone-plate tab must preserve right vertical black divider"
    );

    // 2. Extracted idle icon on Tab 1 preserves dark shadow outline pixels
    // AND never overwrites the right black divider (x=19..20) or bottom bar.
    let dark_outline_px = (2..21)
        .flat_map(|y| (0..19).map(move |x| (x, y)))
        .filter(|&(x, y)| luma_u8(entry_pixel(t1_idle, x, y)) < 68.0)
        .count();
    assert!(
        dark_outline_px >= 6,
        "stone-plate extracted icon must retain dark outline pixels (got {dark_outline_px})"
    );

    // 3. Synthesized Aircraft (Tab 4) gets BOTH crisp dark top-left outline
    // and bright white bottom-right rim without touching its right seam.
    let air_idle = &synth[4][0];
    let air_dark_px = (2..22)
        .flat_map(|y| (0..19).map(move |x| (x, y)))
        .filter(|&(x, y)| luma_u8(entry_pixel(air_idle, x, y)) < 68.0)
        .count();
    let air_white_px = (2..22)
        .flat_map(|y| (0..19).map(move |x| (x, y)))
        .filter(|&(x, y)| {
            let p = entry_pixel(air_idle, x, y);
            luma_u8(p) > 215.0 && rgb_sat(f32::from(p[0]), f32::from(p[1]), f32::from(p[2])) < 35.0
        })
        .count();
    assert!(
        air_dark_px >= 6,
        "stone-plate Aircraft SDF must have crisp top-left dark outline (got {air_dark_px})"
    );
    assert!(
        air_white_px >= 6,
        "stone-plate Aircraft SDF must have crisp bottom-right white rim (got {air_white_px})"
    );
    for y in 0..24 {
        assert!(
            luma_u8(entry_pixel(air_idle, air_idle.width - 1, y)) < 15.0,
            "Aircraft icon must not overwrite right seam at y={y}"
        );
    }
}

#[test]
fn apply_plate_transform_keeps_allied_cyan_highlights_blue_dominant() {
    let xf = PlateTransform {
        enabled: true,
        gain: [0.73, 0.50, 1.04],
        bias: [83.0, 137.0, -12.0],
        blue_glass_only: true,
    };
    let pale_blue = [101u8, 146, 175, 255];
    let out = apply_plate_transform(&pale_blue, 1, 1, xf);
    assert!(
        out[2] >= out[1],
        "active Allied cyan highlight must stay blue-dominant (B >= G), got {out:?}"
    );
}

#[test]
fn patch_button_for_six_tabs_heals_old_roof_seams_and_carves_new_ones() {
    // Simulate stone-roof `repair.shp` (52x32 @ (33, 7)) whose bottom rows
    // (side1 y=33..38) overlap the M-roof and bake the old 4-tab seam at
    // x=50..51 while sitting on top of `six_tabs_middle`.
    let w = 168u32;
    let h = 69u32;
    let tab_y = 39u32;
    let mut raw_s1 = solid_entry(w, h, [145, 138, 126, 255]);
    for y in 33..tab_y {
        for x in 20..148 {
            set_px(&mut raw_s1, x, y, [212, 206, 196, 255]);
        }
    }
    // Old 4-tab seam at x=50..51 in raw side1.
    for y in 33..tab_y {
        set_px(&mut raw_s1, 50, y, [0, 0, 0, 255]);
        set_px(&mut raw_s1, 51, y, [0, 0, 0, 255]);
    }

    // Synthesized 6-tab side1 heals x=50..51 and carves x=40..41, 61..62, 82..83.
    let mut six_s1 = clone_entry(&raw_s1);
    for y in 33..tab_y {
        set_px(&mut six_s1, 50, y, [212, 206, 196, 255]);
        set_px(&mut six_s1, 51, y, [212, 206, 196, 255]);
        for x in [40u32, 41, 61, 62, 82, 83] {
            set_px(&mut six_s1, x, y, [0, 0, 0, 255]);
        }
    }

    // Idle repair button (`f0`) has slightly brighter roof stone (+16) and a
    // gold wrench pixel above the roof (`y=15`, local `y=8`).
    let mut btn_f0 = solid_entry(52, 32, [130, 124, 114, 255]);
    set_px(&mut btn_f0, 20, 8, [240, 196, 40, 255]); // wrench above roof
    for ly in (33 - 7)..32 {
        for lx in 0..52u32 {
            let gx = 33 + lx;
            let c = if matches!(gx, 50 | 51) {
                [0, 0, 0, 255]
            } else {
                [228, 222, 212, 255]
            };
            set_px(&mut btn_f0, lx, ly, c);
        }
    }

    let patched = patch_button_for_six_tabs(&btn_f0, 33, 7, &raw_s1, &six_s1, tab_y)
        .expect("overlapping repair button must be patched");

    // 1. Wrench icon above the roof is bit-for-bit untouched.
    assert_eq!(entry_pixel(&patched, 20, 8), [240, 196, 40, 255]);

    // 2. Old 4-tab seam at gx=50..51 (lx=17..18) heals to `f0`'s own
    // brighter roof tone ([228, 222, 212]), NOT dimmer side1 ([212, 206, 196]).
    for lx in [17u32, 18] {
        assert_eq!(entry_pixel(&patched, lx, 36 - 7), [228, 222, 212, 255]);
    }

    // 3. New 6-tab roof dividers at gx=40..41, 61..62, 82..83 become pitch black.
    for gx in [40u32, 41, 61, 62, 82, 83] {
        let lx = gx - 33;
        assert_eq!(
            entry_pixel(&patched, lx, 36 - 7),
            [0, 0, 0, 255],
            "new 6-tab divider expected in repair button at gx={gx}"
        );
    }

    // 4. Unaffected sidebars (no roof changes in y < tab_y) return None.
    assert!(patch_button_for_six_tabs(&btn_f0, 33, 7, &raw_s1, &raw_s1, tab_y).is_none());
}

#[test]
fn plate_interior_x_excludes_neutral_silver_housing_on_blue_glass_tabs() {
    // Outer-left Allied blue-glass capsule (20x27, btn_w=19):
    // x=0 neutral silver outer housing, x=1..17 blue glass, x=17 shaded
    // blue right bevel (luma ~54, B-R > 100), x=18 dark drop shadow.
    let mut outer = solid_entry(20, 27, [48, 122, 224, 255]);
    for y in 0..27 {
        set_px(&mut outer, 0, y, [190, 195, 200, 255]);
        set_px(&mut outer, 17, y, [26, 62, 130, 255]);
        set_px(&mut outer, 18, y, [16, 20, 32, 255]);
        set_px(&mut outer, 19, y, [16, 20, 32, 255]);
    }
    assert_eq!(plate_interior_x(&outer.rgba, 20, 19, 27), (1, 18));

    // Inner Allied blue-glass capsule (19x27, btn_w=18):
    // x=0..18 blue glass including shaded right bevel x=17 stays symmetric.
    let mut inner = solid_entry(19, 27, [48, 122, 224, 255]);
    for y in 0..27 {
        set_px(&mut inner, 17, y, [26, 62, 130, 255]);
        set_px(&mut inner, 18, y, [16, 20, 32, 255]);
    }
    assert_eq!(plate_interior_x(&inner.rgba, 19, 18, 27), (0, 18));
}

#[test]
fn synthesize_allied_blue_glass_icons_share_uniform_scale_and_level_vertical_alignment() {
    // Build 4 Allied-style 28x27 blue-glass tabs (pitch=29) with bright top
    // cyan bevel (y=2..4), deep-blue bottom glass (y=23..25), neutral silver
    // outer housing on tab 0 left / tab 3 right, and 4 native icons centered
    // at y=14 (Building 19x21, Shield 18x19, Infantry 13x20, Vehicle 18x21).
    let make_allied_tab = |tab_idx: usize,
                           ix0: u32,
                           ix1: u32,
                           iy0: u32,
                           iy1: u32|
     -> Vec<Option<RenderedChromeEntry>> {
        let mut blank = solid_entry(28, 27, [48, 122, 224, 255]);
        for y in 0..27u32 {
            for x in 0..28u32 {
                let c = if y <= 1 || y == 26 {
                    [14, 18, 28, 255]
                } else if y <= 4 {
                    [122, 186, 246, 255]
                } else if y >= 23 {
                    [18, 52, 128, 255]
                } else if x == 27 {
                    [24, 62, 138, 255]
                } else {
                    [48, 122, 224, 255]
                };
                set_px(&mut blank, x, y, c);
            }
        }
        if tab_idx == 0 {
            for y in 0..27 {
                set_px(&mut blank, 0, y, [188, 192, 198, 255]);
                set_px(&mut blank, 1, y, [164, 168, 176, 255]);
            }
        } else if tab_idx == 3 {
            for y in 0..27 {
                set_px(&mut blank, 26, y, [164, 168, 176, 255]);
                set_px(&mut blank, 27, y, [188, 192, 198, 255]);
            }
        }
        let mut idle = clone_entry(&blank);
        let mut active = clone_entry(&blank);
        // Active frame brightens the blue glass plate to cyan while keeping
        // silver outer rails and dark shadow borders untouched.
        for y in 2..26u32 {
            for x in 0..28u32 {
                let p = entry_pixel(&blank, x, y);
                if i32::from(p[2]) - i32::from(p[0]) > 40 {
                    set_px(
                        &mut active,
                        x,
                        y,
                        [
                            (u16::from(p[0]) + 64).min(255) as u8,
                            (u16::from(p[1]) + 62).min(255) as u8,
                            (u16::from(p[2]) + 16).min(255) as u8,
                            255,
                        ],
                    );
                }
            }
        }
        for y in (iy0.saturating_sub(1))..=(iy1 + 1).min(25) {
            for x in (ix0.saturating_sub(1))..=(ix1 + 1).min(26) {
                let is_body = (ix0..=ix1).contains(&x) && (iy0..=iy1).contains(&y);
                let is_tl_rim = !is_body && (x + 1 == ix0 || y + 1 == iy0) && x <= ix1 && y <= iy1;
                if is_body {
                    set_px(&mut idle, x, y, [4, 24, 136, 255]);
                    set_px(&mut active, x, y, [12, 76, 210, 255]);
                } else if is_tl_rim {
                    set_px(&mut idle, x, y, [146, 218, 255, 255]);
                    set_px(&mut active, x, y, [210, 242, 255, 255]);
                }
            }
        }
        vec![Some(idle), Some(active), Some(blank)]
    };

    let t0 = make_allied_tab(0, 6, 22, 5, 23); // Building 17x19, cy=14.0
    let t1 = make_allied_tab(1, 6, 21, 5, 22); // Shield   16x18, cy=13.5
    let t2 = make_allied_tab(2, 9, 19, 5, 23); // Infantry 11x19, cy=14.0
    let t3 = make_allied_tab(3, 6, 21, 5, 23); // Vehicle  16x19, cy=14.0

    let synth = synthesize(SidebarTheme::Allied, 29, [&t0, &t1, &t2, &t3], None)
        .expect("Allied 6-tab chrome should synthesize");

    let measure_icon = |tab_idx: usize| -> (f32, f32, u32, u32, f32) {
        let idle = &synth[tab_idx][0];
        let blank = &synth[tab_idx][2];
        let btn_w = if tab_idx < 5 {
            blank.width.saturating_sub(1)
        } else {
            blank.width
        };
        let (il, ir) = plate_interior_x(&blank.rgba, blank.width, btn_w, blank.height);
        let plate_cx = il as f32 + (ir.saturating_sub(il) as f32 - 1.0) * 0.5;
        let (mut x0, mut x1, mut y0, mut y1) = (idle.width, 0u32, idle.height, 0u32);
        for y in 2..idle.height.saturating_sub(1) {
            for x in il..ir {
                let pi = entry_pixel(idle, x, y);
                let pb = entry_pixel(blank, x, y);
                // Detect dark-navy core emblem pixels cleanly (darker than blue glass).
                if luma_u8(pb) - luma_u8(pi) > 18.0 {
                    x0 = x0.min(x);
                    x1 = x1.max(x);
                    y0 = y0.min(y);
                    y1 = y1.max(y);
                }
            }
        }
        assert!(x1 >= x0 && y1 >= y0, "tab {tab_idx} missing visible emblem");
        (
            0.5 * (x0 + x1) as f32,
            0.5 * (y0 + y1) as f32,
            x1 - x0 + 1,
            y1 - y0 + 1,
            plate_cx,
        )
    };

    let m: [(f32, f32, u32, u32, f32); 6] = std::array::from_fn(measure_icon);

    // 1. Defense Shield (Tab 1) must NOT loom wider or taller than Building (Tab 0).
    assert!(
        m[1].2 <= m[0].2 + 1 && m[1].3 <= m[0].3,
        "Defense Shield ({}x{}) must not bloat larger than Building ({}x{})",
        m[1].2,
        m[1].3,
        m[0].2,
        m[0].3
    );

    // 2. Native tabs 0..4 stay level (<= 1.5px) while all 6 tabs stay within
    //    2.0px after Aircraft (-1px) and Anchor (+1px) vertical alignment.
    let nat_min_cy = m[..4].iter().map(|v| v.1).fold(f32::INFINITY, f32::min);
    let nat_max_cy = m[..4].iter().map(|v| v.1).fold(f32::NEG_INFINITY, f32::max);
    assert!(
        nat_max_cy - nat_min_cy <= 1.5,
        "Allied native tabs 0..4 vertical centers must stay level (spread {:.2}px across {:?})",
        nat_max_cy - nat_min_cy,
        &m.map(|v| v.1)[..4]
    );
    let min_cy = m.iter().map(|v| v.1).fold(f32::INFINITY, f32::min);
    let max_cy = m.iter().map(|v| v.1).fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_cy - min_cy <= 2.0,
        "Allied 6-tab vertical icon centers must stay within 2.0px (spread {:.2}px across {:?})",
        max_cy - min_cy,
        m.map(|v| v.1)
    );
    assert!(
        m[5].1 >= m[4].1 + 1.5,
        "Anchor center ({:.2}) must sit below Aircraft center ({:.2}) after +1px/-1px alignment",
        m[5].1,
        m[4].1
    );

    // 3. Every icon must sit centered inside its blue-glass capsule interior.
    for (i, &(cx, cy, _, _, plate_cx)) in m.iter().enumerate() {
        assert!(
            (cx - plate_cx).abs() <= 1.0,
            "Tab {i} icon horizontal center {cx:.2} drifted from glass center {plate_cx:.2}"
        );
        assert!(
            (cy - 14.0).abs() <= 1.5,
            "Tab {i} icon vertical center {cy:.2} drifted from native line 14.0"
        );
    }
}

#[test]
fn synthesize_curved_steel_keys_follow_native_vertical_centerline() {
    // Curved steel bay (Soviet/Yuri curved-arch geometry): 4 contiguous
    // 32x28 keys (`pitch == 32`, `!flat_bay && !has_gap`) whose outer steel
    // key faces extend into `side1.shp` above `tab_y = 39` (up to `tab_y - 3`),
    // while the center dips down to `tab_y + 5`.
    let tab_x = 20u32;
    let tab_y = 39u32;
    let full_top = |gx: u32| -> i32 {
        let u = ((gx as f32 - 63.5).abs() / 63.5).clamp(0.0, 1.0);
        (5.0 - 11.5 * u * u).round().max(-3.0) as i32
    };
    let face_bot = |gx: u32| -> i32 {
        let u = ((gx as f32 - 63.5).abs() / 63.5).clamp(0.0, 1.0);
        if u > 0.78 {
            24
        } else if u > 0.4 {
            25
        } else {
            26
        }
    };

    // Build `side1.shp` (168x69) carrying the upper curved steel key face
    // extending into `y < tab_y` above the dark trough.
    let mut side1 = solid_entry(168, 69, [14, 14, 16, 255]);
    for gx in 0..128u32 {
        let top_s1 = (tab_y as i32 + full_top(gx)).max(0) as u32;
        let bot_s1 = (tab_y as i32 + face_bot(gx)).min(68) as u32;
        for y in top_s1..=bot_s1 {
            let c = if y == top_s1 {
                [245, 245, 248, 255]
            } else {
                [182, 186, 194, 255]
            };
            set_px(&mut side1, tab_x + gx, y, c);
        }
        if bot_s1 + 2 < 69 {
            set_px(&mut side1, tab_x + gx, bot_s1 + 2, [239, 219, 115, 255]);
        }
    }

    // Authentic native 4-tab icon vertical spans (matching curved-arch steel keys):
    // nat0 (face -1..25): y=1..20 (top=2, bot=5)
    // nat1 (face +4..26): y=7..25 (top=3, bot=1)
    // nat2 (face +4..26): y=6..24 (top=2, bot=2)
    // nat3 (face -2..25): y=1..21 (top=3, bot=4)
    let native_rows: [(u32, u32); 4] = [(1, 20), (7, 25), (6, 24), (1, 21)];
    let make_curved_tab = |tab_idx: usize| -> Vec<Option<RenderedChromeEntry>> {
        let mut blank = solid_entry(32, 28, [14, 14, 16, 255]);
        for x in 0..32u32 {
            let gx = tab_idx as u32 * 32 + x;
            let top_y = full_top(gx).max(0) as u32;
            let bot_y = face_bot(gx).min(27) as u32;
            for y in top_y..=bot_y {
                let c = if full_top(gx) >= 0 && y == top_y {
                    [245, 245, 248, 255]
                } else {
                    [182, 186, 194, 255]
                };
                set_px(&mut blank, x, y, c);
            }
            if bot_y + 2 < 28 {
                set_px(&mut blank, x, bot_y + 2, [239, 219, 115, 255]);
            }
        }
        if tab_idx == 1 {
            for y in 5..=25 {
                set_px(&mut blank, 31, y, [62, 64, 68, 255]);
            }
        } else if tab_idx == 2 {
            for y in 5..=25 {
                set_px(&mut blank, 0, y, [62, 64, 68, 255]);
            }
        }
        let mut idle = clone_entry(&blank);
        let mut active = clone_entry(&blank);
        let (iy0, iy1) = native_rows[tab_idx];
        for y in iy0..=iy1 {
            for x in 8..=23 {
                set_px(&mut idle, x, y, [216, 12, 16, 255]);
                set_px(&mut active, x, y, [252, 224, 24, 255]);
            }
        }
        vec![Some(idle), Some(active), Some(blank)]
    };

    let t0 = make_curved_tab(0);
    let t1 = make_curved_tab(1);
    let t2 = make_curved_tab(2);
    let t3 = make_curved_tab(3);

    let synth = synthesize(
        SidebarTheme::Soviet,
        32,
        [&t0, &t1, &t2, &t3],
        Some((&side1, tab_x, tab_y)),
    )
    .expect("curved steel 6-tab chrome should synthesize");

    let expected_top_gaps = [5i32, 3, 2, 2, 3, 5];
    let mut actual_top_gaps = [0i32; 6];
    let mut actual_y0 = [0u32; 6];
    let mut ox = 0u32;
    for tab_idx in 0..6usize {
        let idle = &synth[tab_idx][0];
        let blank = &synth[tab_idx][2];
        let gx_mid = ox + idle.width / 2;
        let mut y0 = idle.height;
        let mut y1 = 0u32;
        for y in 0..idle.height {
            for x in 0..idle.width {
                let pi = entry_pixel(idle, x, y);
                let pb = entry_pixel(blank, x, y);
                if pi[3] >= 128 && pb[3] >= 128 && l1_rgb(pi, pb) >= 45.0 {
                    y0 = y0.min(y);
                    y1 = y1.max(y);
                }
            }
        }
        assert!(y1 >= y0, "curved tab {tab_idx} missing visible red icon");
        assert!(
            y1 as i32 <= face_bot(gx_mid),
            "curved tab {tab_idx} icon bottom {y1} clipped past face_bot {}",
            face_bot(gx_mid)
        );
        actual_y0[tab_idx] = y0;
        actual_top_gaps[tab_idx] = y0 as i32 - full_top(gx_mid);
        ox += idle.width;
    }

    // Outer curved keys (Tab 0 & Tab 5) must sit geometrically centered
    // inside their full side1+tab face (half-pixel rounded up): y0 == 2, top_gap == 5.
    for outer in [0usize, 5] {
        assert_eq!(
            actual_y0[outer], 2,
            "outer curved tab {outer} visible top must be y=2 (all y0={actual_y0:?}, gaps={actual_top_gaps:?})"
        );
        assert_eq!(
            actual_top_gaps[outer], 5,
            "outer curved tab {outer} top gap must be 5px (all gaps={actual_top_gaps:?})"
        );
    }
    for tab_idx in 1..5usize {
        let got = actual_top_gaps[tab_idx];
        let exp = expected_top_gaps[tab_idx];
        assert!(
            (got - exp).abs() <= 1,
            "curved tab {tab_idx} top gap {got}px drifted from expected {exp}px +/-1 (all={actual_top_gaps:?})"
        );
    }
}

#[test]
fn synthesize_allied_centered_icons_have_equal_left_and_right_gaps() {
    // Allied blue-glass 28x27 tabs (pitch=29) with symmetrically centered
    // native icons: Building (18px), Shield (17px), Infantry (12px), Tank (17px).
    // On 6-tab middle keys (`inner_w = 18` even), integer `ox` rounding caused
    // Shield/Infantry/Tank to sit 0.5px off-center (e.g. L=3 / R=2).
    let make_allied_tab = |tab_idx: usize,
                           ix0: u32,
                           ix1: u32,
                           iy0: u32,
                           iy1: u32|
     -> Vec<Option<RenderedChromeEntry>> {
        let mut blank = solid_entry(28, 27, [48, 122, 224, 255]);
        for y in 0..27u32 {
            for x in 0..28u32 {
                let c = if y <= 1 || y == 26 {
                    [14, 18, 28, 255]
                } else if y <= 4 {
                    [122, 186, 246, 255]
                } else if y >= 23 {
                    [18, 52, 128, 255]
                } else {
                    [48, 122, 224, 255]
                };
                set_px(&mut blank, x, y, c);
            }
        }
        if tab_idx == 0 {
            for y in 0..27 {
                set_px(&mut blank, 0, y, [188, 192, 198, 255]);
            }
        } else if tab_idx == 3 {
            for y in 0..27 {
                set_px(&mut blank, 27, y, [188, 192, 198, 255]);
            }
        }
        let mut idle = clone_entry(&blank);
        let mut active = clone_entry(&blank);
        for y in 2..26u32 {
            for x in 0..28u32 {
                let p = entry_pixel(&blank, x, y);
                if i32::from(p[2]) - i32::from(p[0]) > 40 {
                    set_px(
                        &mut active,
                        x,
                        y,
                        [
                            (u16::from(p[0]) + 64).min(255) as u8,
                            (u16::from(p[1]) + 62).min(255) as u8,
                            (u16::from(p[2]) + 16).min(255) as u8,
                            255,
                        ],
                    );
                }
            }
        }
        for y in iy0..=iy1 {
            for x in ix0..=ix1 {
                set_px(&mut idle, x, y, [4, 24, 136, 255]);
                set_px(&mut active, x, y, [12, 76, 210, 255]);
            }
        }
        vec![Some(idle), Some(active), Some(blank)]
    };

    let t0 = make_allied_tab(0, 5, 23, 3, 23); // Building 19x21 (stock YR Allied)
    let t1 = make_allied_tab(1, 5, 21, 4, 22); // Shield   17x19 (symmetric)
    let t2 = make_allied_tab(2, 8, 19, 4, 23); // Infantry 12x20 (symmetric)
    let t3 = make_allied_tab(3, 5, 21, 3, 23); // Tank     17x21 (symmetric)

    let synth = synthesize(SidebarTheme::Allied, 29, [&t0, &t1, &t2, &t3], None)
        .expect("Allied 6-tab chrome should synthesize");

    for (tab_idx, label) in [(1usize, "Shield"), (2, "Infantry"), (3, "Tank")] {
        let idle = &synth[tab_idx][0];
        let blank = &synth[tab_idx][2];
        let btn_w = blank.width.saturating_sub(1);
        let (il, ir) = plate_interior_x(&blank.rgba, blank.width, btn_w, blank.height);
        let mut x0 = idle.width;
        let mut x1 = 0u32;
        for y in 2..idle.height.saturating_sub(1) {
            for x in il..ir {
                let pi = entry_pixel(idle, x, y);
                let pb = entry_pixel(blank, x, y);
                if luma_u8(pb) - luma_u8(pi) > 18.0 {
                    x0 = x0.min(x);
                    x1 = x1.max(x);
                }
            }
        }
        assert!(x1 >= x0, "{label} (tab {tab_idx}) missing visible icon");
        let left_gap = x0.saturating_sub(il);
        let right_gap = ir.saturating_sub(1).saturating_sub(x1);
        assert_eq!(
            left_gap, right_gap,
            "{label} (tab {tab_idx}, range=[{il}..{ir}), icon=[{x0}..={x1}]) must have equal left/right gaps, got L={left_gap} R={right_gap}"
        );
        if tab_idx == 1 {
            assert_eq!(
                (left_gap, right_gap),
                (3, 3),
                "Allied Shield on 18px bright face must leave 3px on both sides, got L={left_gap} R={right_gap} (icon=[{x0}..={x1}])"
            );
        }
    }
}

#[test]
fn synthesize_allied_shield_preserves_right_bright_bevel_across_all_frames() {
    // Allied blue-glass 28x27 tabs (pitch=29) matching stock YR Allied geometry:
    // - Tab 1 has 1px dark outer columns at x=0 and x=27 (`[36, 59, 103]`)
    //   plus the 2px bright cyan right bevel at x=25..26 (`[128, 231, 255]` /
    //   `[99, 211, 255]`).
    // - Synthesizing 6 tabs must widen Tab 1's bright face to the full 18px
    //   (`x=0..=17`, moving the 2px right bevel to `x=16..=17`, keeping `x=18`
    //   chrome gap untouched), preserve Shield's native aspect ratio (~12px
    //   wide with 3px left/right margins and zero bevel overwrite on frames
    //   0,1,3,4), and align Aircraft (-1px) and Anchor (+1px) vertically while
    //   leaving `six_tab_spans` unchanged.
    assert_eq!(
        six_tab_spans(115),
        [(0, 20), (20, 19), (39, 19), (58, 19), (77, 19), (96, 19)],
        "Allied 6-tab spans must remain unchanged"
    );
    let click_rects = crate::ui::sidebar::SidebarChromeLayoutSpec::for_theme(
        SidebarTheme::Allied,
    )
    .six_tab_rects([26.0, 39.0], Some([28.0, 27.0]));
    let expected_click_rects = [
        (26.0, 39.0, 20.0, 27.0),
        (46.0, 39.0, 19.0, 27.0),
        (65.0, 39.0, 19.0, 27.0),
        (84.0, 39.0, 19.0, 27.0),
        (103.0, 39.0, 19.0, 27.0),
        (122.0, 39.0, 19.0, 27.0),
    ];
    assert_eq!(
        click_rects.map(|r| (r.x, r.y, r.w, r.h)),
        expected_click_rects,
        "Allied 6-tab click rects must remain unchanged"
    );

    let make_bevel_allied_tab = |tab_idx: usize,
                                 ix0: u32,
                                 ix1: u32,
                                 iy0: u32,
                                 iy1: u32,
                                 add_right_speck: bool|
     -> Vec<Option<RenderedChromeEntry>> {
        let mut blank = solid_entry(28, 27, [48, 122, 224, 255]);
        for y in 0..27u32 {
            for x in 0..28u32 {
                let c = if y <= 1 || y == 26 {
                    [14, 18, 28, 255]
                } else if y <= 4 {
                    [122, 186, 246, 255]
                } else if y >= 25 {
                    [18, 52, 128, 255]
                } else if tab_idx == 1 && x == 0 {
                    [36, 59, 103, 255]
                } else if x == 25 {
                    [128, 231, 255, 255]
                } else if x == 26 {
                    [99, 211, 255, 255]
                } else if x == 27 && tab_idx == 2 {
                    [60, 56, 51, 255]
                } else if x == 27 {
                    [36, 59, 103, 255]
                } else {
                    [48, 122, 224, 255]
                };
                set_px(&mut blank, x, y, c);
            }
        }
        if tab_idx == 0 {
            for y in 0..27 {
                set_px(&mut blank, 0, y, [188, 192, 198, 255]);
            }
        } else if tab_idx == 3 {
            for y in 0..27 {
                set_px(&mut blank, 27, y, [188, 192, 198, 255]);
            }
        }

        let make_lit_plate = |add_r: i32, add_g: i32, add_b: i32| -> RenderedChromeEntry {
            let mut e = clone_entry(&blank);
            for y in 2..26u32 {
                for x in 0..28u32 {
                    let p = entry_pixel(&blank, x, y);
                    if i32::from(p[2]) - i32::from(p[0]) > 40 {
                        set_px(
                            &mut e,
                            x,
                            y,
                            [
                                (i32::from(p[0]) + add_r).clamp(0, 255) as u8,
                                (i32::from(p[1]) + add_g).clamp(0, 255) as u8,
                                (i32::from(p[2]) + add_b).clamp(0, 255) as u8,
                                255,
                            ],
                        );
                    }
                }
            }
            e
        };

        let mut f0 = clone_entry(&blank);
        let mut f1 = make_lit_plate(64, 62, 16);
        let mut f3 = make_lit_plate(-10, -14, -12);
        let mut f4 = make_lit_plate(84, 78, 20);
        for y in iy0..=iy1 {
            for x in ix0..=ix1 {
                set_px(&mut f0, x, y, [4, 24, 136, 255]);
                set_px(&mut f1, x, y, [12, 76, 210, 255]);
                set_px(&mut f3, x, y, [4, 20, 118, 255]);
                set_px(&mut f4, x, y, [22, 98, 232, 255]);
            }
        }
        if add_right_speck {
            // Emulate stock YR Allied nat1's 1px right-edge speck at
            // `x = ix1 + 1` with `L1 RGB = 100 >= 55` (genuinely entering
            // `im.core`) and `luma_diff = 16.99` in `(15.0, 20.0)` so only
            // the `20.0` threshold excludes it from Shield's `core_w`.
            for y in (iy0 + 4)..=(iy0 + 7) {
                set_px(&mut f0, ix1 + 1, y, [28, 118, 148, 255]);
                set_px(&mut f1, ix1 + 1, y, [92, 180, 164, 255]);
                set_px(&mut f3, ix1 + 1, y, [18, 104, 136, 255]);
                set_px(&mut f4, ix1 + 1, y, [112, 196, 168, 255]);
            }
        }
        vec![Some(f0), Some(f1), Some(blank), Some(f3), Some(f4)]
    };

    let t0 = make_bevel_allied_tab(0, 5, 22, 5, 24, false); // Building 18x20 (cy=14.5)
    let t1 = make_bevel_allied_tab(1, 6, 21, 5, 22, true); // Shield   16x18 (cy=13.5) + high-L1 low-dL speck
    let t2 = make_bevel_allied_tab(2, 7, 18, 4, 22, false); // Infantry 12x19 (cy=13.0)
    let t3 = make_bevel_allied_tab(3, 5, 21, 5, 23, false); // Tank     17x19 (cy=14.0)
    let native_tabs = [t0.as_slice(), t1.as_slice(), t2.as_slice(), t3.as_slice()];

    let synth = synthesize(SidebarTheme::Allied, 29, native_tabs, None)
        .expect("Allied 6-tab chrome should synthesize");

    let icon_masks: [Option<IconMaskResult>; 4] =
        std::array::from_fn(|t| extract_icon_mask(native_tabs[t]));
    assert!(
        icon_masks[1].as_ref().expect("Shield mask").core[9 * 28 + 22],
        "Shield right-edge speck (22, 9) must enter im.core (L1 >= 55) to exercise debossed_dark_thr"
    );
    let blank = &synth[1][2];

    // 1. Shield blank plate bright face must span all 18px (x=0..=17),
    //    leaving x=18 as the chrome gap, with the 2px bright right bevel at x=16..=17.
    let mut bright_face_cols = Vec::new();
    let mut bevel_cols = Vec::new();
    for x in 0..blank.width {
        let mut lumas: Vec<f32> = (6..21)
            .map(|y| luma_u8(entry_pixel(blank, x, y)))
            .collect();
        let mut blues: Vec<f32> = (6..21)
            .map(|y| {
                let p = entry_pixel(blank, x, y);
                f32::from(p[2]) - f32::from(p[0])
            })
            .collect();
        let med_l = median_f32(&mut lumas);
        let med_b = median_f32(&mut blues);
        if med_l >= 70.0 && med_b >= 32.0 {
            bright_face_cols.push(x);
        }
        if x >= 10 && x < blank.width.saturating_sub(1) && med_l > 155.0 {
            bevel_cols.push(x);
        }
    }
    assert_eq!(
        bright_face_cols,
        (0..18u32).collect::<Vec<_>>(),
        "Allied Shield blank plate bright face must be 18px (x=0..=17), got {bright_face_cols:?}"
    );
    assert_eq!(
        bevel_cols,
        vec![16, 17],
        "Allied Shield 2px right bright bevel must sit at x=16..=17, got {bevel_cols:?}"
    );

    // 2. Frames 0, 1, 3, 4 must keep right bright bevel (x=16..=17) bit-exact,
    //    center the Shield body with 3px margin on left and right, and preserve
    //    native aspect ratio (16/18) within 10%.
    let native_ar = 16.0f32 / 18.0f32;
    for frame_idx in [0usize, 1, 3, 4] {
        let xf = if frame_idx == 0 {
            PlateTransform::IDENTITY
        } else {
            learn_plate_transform(native_tabs, &icon_masks, frame_idx)
                .unwrap_or_else(|| fallback_plate_transform(SidebarTheme::Allied, frame_idx))
        };
        let expected_plate =
            apply_plate_transform(&blank.rgba, blank.width, blank.height, xf);
        let frame = &synth[1][frame_idx];
        for &bx in &bevel_cols {
            for y in 2..blank.height.saturating_sub(1) {
                let got = entry_pixel(frame, bx, y);
                let exp = pixel_at(&expected_plate, blank.width, bx, y);
                assert_eq!(
                    got, exp,
                    "Shield frame {frame_idx} overwrote right bright bevel at ({bx}, {y})"
                );
            }
        }
        let mut x0 = frame.width;
        let mut x1 = 0u32;
        let mut y0 = frame.height;
        let mut y1 = 0u32;
        for y in 2..blank.height.saturating_sub(1) {
            for x in 0..18u32 {
                let pi = entry_pixel(frame, x, y);
                let pb = pixel_at(&expected_plate, blank.width, x, y);
                if luma_u8(pb) - luma_u8(pi) > 35.0 {
                    x0 = x0.min(x);
                    x1 = x1.max(x);
                    y0 = y0.min(y);
                    y1 = y1.max(y);
                }
            }
        }
        assert!(x1 >= x0 && y1 >= y0, "Shield frame {frame_idx} missing visible emblem");
        let left_gap = x0;
        let right_gap = 17u32.saturating_sub(x1);
        assert_eq!(
            (left_gap, right_gap),
            (3, 3),
            "Shield frame {frame_idx} icon=[{x0}..={x1}] must leave 3px on both sides of 0..=17, got L={left_gap} R={right_gap}"
        );
        let got_w = (x1 - x0 + 1) as f32;
        let got_h = (y1 - y0 + 1) as f32;
        let got_ar = got_w / got_h;
        let ar_err = (got_ar - native_ar).abs() / native_ar;
        assert!(
            ar_err <= 0.10,
            "Shield frame {frame_idx} aspect ratio {got_w}x{got_h} ({got_ar:.3}) drifted {:.1}% from native {native_ar:.3} (> 10%)",
            ar_err * 100.0
        );
    }

    // 3. Vertical alignment on frame 0: Aircraft moved up 1px and Anchor moved
    //    down 1px so Anchor matches Building top/bottom (±1px) and Aircraft
    //    shares the same row band as Shield/Infantry/Tank (bottom diff <= 1px).
    let mut tops = [0i32; 6];
    let mut bots = [0i32; 6];
    for tab_idx in 0..6usize {
        let f0 = &synth[tab_idx][0];
        let f2 = &synth[tab_idx][2];
        let btn_w = if tab_idx < 5 {
            f0.width.saturating_sub(1)
        } else {
            f0.width
        };
        let mut y0 = f0.height;
        let mut y1 = 0u32;
        for y in 2..f0.height.saturating_sub(1) {
            for x in 0..btn_w {
                if luma_u8(entry_pixel(f2, x, y)) - luma_u8(entry_pixel(f0, x, y)) > 40.0 {
                    y0 = y0.min(y);
                    y1 = y1.max(y);
                }
            }
        }
        assert!(y1 >= y0, "Allied tab {tab_idx} missing dark body");
        tops[tab_idx] = y0 as i32;
        bots[tab_idx] = y1 as i32;
    }
    assert!(
        (bots[5] - bots[0]).abs() <= 1,
        "Anchor bottom ({}) must match Building bottom ({}) within +/-1px (all tops={tops:?}, bots={bots:?})",
        bots[5],
        bots[0]
    );
    assert!(
        tops[5] >= tops[4] + 2 && bots[5] >= bots[4] + 2,
        "Anchor ({}..={}) must sit at least 2px below Aircraft ({}..={}) after Aircraft -1px and Anchor +1px (all tops={tops:?}, bots={bots:?})",
        tops[5],
        bots[5],
        tops[4],
        bots[4]
    );
    let mid_min_bot = bots[1..=4].iter().copied().min().unwrap();
    let mid_max_bot = bots[1..=4].iter().copied().max().unwrap();
    assert!(
        mid_max_bot - mid_min_bot <= 1,
        "Shield/Infantry/Tank/Aircraft bottoms {:?} must differ by <= 1px",
        &bots[1..=4]
    );
}

#[test]
fn synthesize_allied_aircraft_and_anchor_vertical_alignment() {
    // Dedicated vertical-alignment test for YR Allied 6-tab:
    // Aircraft (Tab 4) moves up 1px and Anchor (Tab 5) moves down 1px so
    // Anchor matches Building top/bottom (+/-1px) and sits clearly below
    // Aircraft, while Shield/Infantry/Tank/Aircraft bottoms stay within 1px.
    let make_tab = |tab_idx: usize,
                    ix0: u32,
                    ix1: u32,
                    iy0: u32,
                    iy1: u32|
     -> Vec<Option<RenderedChromeEntry>> {
        let mut blank = solid_entry(28, 27, [48, 122, 224, 255]);
        for y in 0..27u32 {
            for x in 0..28u32 {
                let c = if y <= 1 || y == 26 {
                    [14, 18, 28, 255]
                } else if y <= 4 {
                    [122, 186, 246, 255]
                } else if y >= 25 {
                    [18, 52, 128, 255]
                } else if x == 27 && tab_idx == 2 {
                    [60, 56, 51, 255]
                } else {
                    [48, 122, 224, 255]
                };
                set_px(&mut blank, x, y, c);
            }
        }
        if tab_idx == 0 {
            for y in 0..27 {
                set_px(&mut blank, 0, y, [188, 192, 198, 255]);
            }
        } else if tab_idx == 3 {
            for y in 0..27 {
                set_px(&mut blank, 27, y, [188, 192, 198, 255]);
            }
        }
        let mut idle = clone_entry(&blank);
        let mut active = clone_entry(&blank);
        for y in 2..26u32 {
            for x in 0..28u32 {
                let p = entry_pixel(&blank, x, y);
                if i32::from(p[2]) - i32::from(p[0]) > 40 {
                    set_px(
                        &mut active,
                        x,
                        y,
                        [
                            (u16::from(p[0]) + 64).min(255) as u8,
                            (u16::from(p[1]) + 62).min(255) as u8,
                            (u16::from(p[2]) + 16).min(255) as u8,
                            255,
                        ],
                    );
                }
            }
        }
        for y in iy0..=iy1 {
            for x in ix0..=ix1 {
                set_px(&mut idle, x, y, [4, 24, 136, 255]);
                set_px(&mut active, x, y, [12, 76, 210, 255]);
            }
        }
        vec![Some(idle), Some(active), Some(blank)]
    };

    let t0 = make_tab(0, 5, 22, 5, 24); // Building 18x20 (cy=14.5)
    let t1 = make_tab(1, 6, 21, 5, 22); // Shield   16x18 (cy=13.5)
    let t2 = make_tab(2, 7, 18, 4, 22); // Infantry 12x19 (cy=13.0)
    let t3 = make_tab(3, 5, 21, 5, 23); // Tank     17x19 (cy=14.0)
    let synth = synthesize(SidebarTheme::Allied, 29, [&t0, &t1, &t2, &t3], None)
        .expect("Allied 6-tab chrome should synthesize");

    let mut tops = [0i32; 6];
    let mut bots = [0i32; 6];
    for tab_idx in 0..6usize {
        let f0 = &synth[tab_idx][0];
        let f2 = &synth[tab_idx][2];
        let btn_w = if tab_idx < 5 {
            f0.width.saturating_sub(1)
        } else {
            f0.width
        };
        let mut y0 = f0.height;
        let mut y1 = 0u32;
        for y in 2..f0.height.saturating_sub(1) {
            for x in 0..btn_w {
                if luma_u8(entry_pixel(f2, x, y)) - luma_u8(entry_pixel(f0, x, y)) > 40.0 {
                    y0 = y0.min(y);
                    y1 = y1.max(y);
                }
            }
        }
        assert!(y1 >= y0, "Allied tab {tab_idx} missing dark body");
        tops[tab_idx] = y0 as i32;
        bots[tab_idx] = y1 as i32;
    }
    assert!(
        (bots[5] - bots[0]).abs() <= 1,
        "Anchor bottom ({}) must match Building bottom ({}) within +/-1px (tops={tops:?}, bots={bots:?})",
        bots[5],
        bots[0]
    );
    assert!(
        tops[5] >= tops[4] + 2 && bots[5] >= bots[4] + 2,
        "Anchor ({}..={}) must sit >= 2px below Aircraft ({}..={}) after -1px/+1px shifts (tops={tops:?}, bots={bots:?})",
        tops[5],
        bots[5],
        tops[4],
        bots[4]
    );
    let mid_min_bot = bots[1..=4].iter().copied().min().unwrap();
    let mid_max_bot = bots[1..=4].iter().copied().max().unwrap();
    assert!(
        mid_max_bot - mid_min_bot <= 1,
        "Shield/Infantry/Tank/Aircraft bottoms {:?} must differ by <= 1px (tops={tops:?})",
        &bots[1..=4]
    );
}

#[test]
fn extract_native_icon_debossed_threshold_20_excludes_high_l1_low_luma_speck_and_preserves_frame3_bevel() {
    // Mirror stock YR Allied `tab01` right-shoulder pixels `(22, 8)` and `(22, 9)`:
    // - `(22, 8)`: blank `[33, 89, 255]` (`L = 91.18`), f0/f4 `[16, 73, 214]`
    //   (`L1 = 74 >= 55` -> enters `im.core`, `dL = 19.15 ∈ (15, 20)`),
    //   f1 `[74, 178, 239]`, f3 `[8, 52, 173]` (`L1 = 144`, `dL = 38.54`).
    // - `(22, 9)`: blank `[33, 97, 255]` (`L = 95.88`), f0/f4 `[24, 97, 231]`
    //   (`L1 = 33 ∈ [30.25, 55)` -> enters `im.mask` via `core_dil` but NOT `im.core`),
    //   f1 `[99, 211, 255]`, f3 `[33, 65, 173]` (`L1 = 114`, `dL = 28.13` ->
    //   soft-mask alpha jumps from `0.10` on f0 to `0.88` on f3).
    let make_tab = |tab_idx: usize,
                    with_22_8: bool,
                    with_22_9_f0: bool,
                    with_22_9_f3: bool|
     -> Vec<Option<RenderedChromeEntry>> {
        let mut blank = solid_entry(28, 27, [33, 89, 255, 255]);
        for y in 0..27u32 {
            for x in 0..28u32 {
                let c = if y <= 1 || y == 26 {
                    [14, 18, 28, 255]
                } else if y <= 3 {
                    [115, 220, 255, 255]
                } else if y >= 25 {
                    [18, 44, 118, 255]
                } else if tab_idx == 1 && x == 0 {
                    [33, 60, 115, 255]
                } else if x == 25 {
                    [123, 231, 255, 255]
                } else if x == 26 {
                    [99, 211, 255, 255]
                } else if x == 27 && tab_idx == 2 {
                    [60, 56, 51, 255]
                } else if x == 27 {
                    [33, 60, 115, 255]
                } else if tab_idx == 1 && x == 22 && y == 9 {
                    [33, 97, 255, 255]
                } else {
                    [33, 89, 255, 255]
                };
                set_px(&mut blank, x, y, c);
            }
        }
        if tab_idx == 0 {
            for y in 0..27 {
                set_px(&mut blank, 0, y, [188, 192, 198, 255]);
            }
        } else if tab_idx == 3 {
            for y in 0..27 {
                set_px(&mut blank, 27, y, [188, 192, 198, 255]);
            }
        }
        let make_active = || {
            let mut e = clone_entry(&blank);
            for y in 2..26u32 {
                for x in 0..28u32 {
                    let p = entry_pixel(&blank, x, y);
                    if i32::from(p[2]) - i32::from(p[0]) > 40 {
                        set_px(
                            &mut e,
                            x,
                            y,
                            [
                                (u16::from(p[0]) + 64).min(255) as u8,
                                (u16::from(p[1]) + 62).min(255) as u8,
                                255,
                                255,
                            ],
                        );
                    }
                }
            }
            e
        };
        let mut f0 = clone_entry(&blank);
        let mut f1 = make_active();
        let mut f3 = clone_entry(&blank);
        let mut f4 = clone_entry(&blank);
        let (ix0, ix1, iy0, iy1) = match tab_idx {
            0 => (5u32, 22u32, 5u32, 24u32),
            1 => (5, 21, 5, 22), // symmetric 17x18 Shield body (center x=13.0)
            2 => (7, 18, 4, 22),
            _ => (5, 21, 5, 23),
        };
        for y in iy0..=iy1 {
            let (rx0, rx1) = if tab_idx == 1 {
                // Taper Shield lower half like stock `tab01` so border ring
                // `x in 3..6` keeps `core_thr = 55.0` and `mask_thr = 30.25`.
                let inset = if y <= 11 { 0 } else { (y - 11).min(6) };
                (ix0 + inset, ix1 - inset)
            } else {
                (ix0, ix1)
            };
            for x in rx0..=rx1 {
                set_px(&mut f0, x, y, [0, 32, 165, 255]);
                set_px(&mut f1, x, y, [0, 82, 206, 255]);
                set_px(&mut f3, x, y, [8, 16, 74, 255]);
                set_px(&mut f4, x, y, [0, 32, 165, 255]);
            }
        }
        if tab_idx == 1 && with_22_8 {
            set_px(&mut f0, 22, 8, [16, 73, 214, 255]);
            set_px(&mut f4, 22, 8, [16, 73, 214, 255]);
            set_px(&mut f1, 22, 8, [74, 178, 239, 255]);
            set_px(&mut f3, 22, 8, [8, 52, 173, 255]);
        }
        if tab_idx == 1 && with_22_9_f0 {
            set_px(&mut f0, 22, 9, [24, 97, 231, 255]);
            set_px(&mut f4, 22, 9, [24, 97, 231, 255]);
            set_px(&mut f1, 22, 9, [99, 211, 255, 255]);
        }
        if tab_idx == 1 && with_22_9_f3 {
            set_px(&mut f3, 22, 9, [33, 65, 173, 255]);
        }
        vec![Some(f0), Some(f1), Some(blank), Some(f3), Some(f4)]
    };

    let t1_clean = make_tab(1, false, false, false);
    let t1_no_22_9 = make_tab(1, true, false, false);
    let t1_old_gap = make_tab(1, true, false, true);
    let t1_full = make_tab(1, true, true, true);
    let im_clean = extract_icon_mask(&t1_clean).expect("clean Shield mask");
    let im_old_gap = extract_icon_mask(&t1_old_gap).expect("old-gap Shield mask");
    let im_full = extract_icon_mask(&t1_full).expect("full speck Shield mask");

    // 1. Confirm exact mask membership on the stock-matching fixture:
    //    - `(22, 8)` enters `im.core` (`L1 = 74 >= 55`).
    //    - `(22, 9)` enters `im.mask` (`L1 = 33 >= 30.25`) but NOT `im.core`.
    //    - Omitting `f0(22, 9)` (negative control reproducing the old fixture)
    //      gives `d02 = 0`, leaving `(22, 9)` completely outside `im.mask`.
    assert!(
        im_full.core[8 * 28 + 22],
        "stock-like speck at (22, 8) must enter im.core (L1 = 74 >= 55)"
    );
    assert!(
        !im_full.core[9 * 28 + 22],
        "stock-like AA pixel at (22, 9) must stay outside im.core (L1 = 33 < 55)"
    );
    assert!(
        im_full.mask[9 * 28 + 22],
        "stock-like AA pixel at (22, 9) must enter im.mask via core_dil (L1 = 33 >= 30.25)"
    );
    assert!(
        !im_old_gap.mask[9 * 28 + 22],
        "negative control: omitting f0(22, 9) leaves d02 = 0 so (22, 9) never enters im.mask"
    );

    let ic_clean = extract_native_icon(&t1_clean, &im_clean, 0, 20.0).expect("clean icon");
    let ic_old15 = extract_native_icon(&t1_full, &im_full, 0, 15.0).expect("old thr=15");
    let ic_new20 = extract_native_icon(&t1_full, &im_full, 0, 20.0).expect("new thr=20");
    let ic_f3_20 = extract_native_icon(&t1_full, &im_full, 3, 20.0).expect("f3 thr=20");
    let ic_old_gap_f3 =
        extract_native_icon(&t1_old_gap, &im_old_gap, 3, 20.0).expect("old-gap f3");

    // 2. Verify `(22, 9)` extracted soft-mask alpha jumps from 0.10 (`26/255`)
    //    on Frame 0 to 0.88 (`224/255`) on Frame 3, while the old-gap fixture
    //    produces alpha == 0 on Frame 3.
    let extracted_alpha_at = |ic: &ExtractedIcon, sx: usize, sy: usize| -> u8 {
        // Body x=5..=21 (center 13.5), y=5..=22 (center 14.0).
        let x0 = (13.5 - ic.core_cx).round() as usize;
        let y0 = (ic.native_cy + 0.5 - ic.core_cy).round() as usize;
        assert_eq!((x0, y0), (5, 5), "unexpected crop origin for Shield fixture");
        assert!(
            sx >= x0 && sx < x0 + ic.width as usize && sy >= y0 && sy < y0 + ic.height as usize,
            "source pixel ({sx}, {sy}) outside extracted crop {}x{} at ({x0}, {y0})",
            ic.width,
            ic.height
        );
        let lx = sx - x0;
        let ly = sy - y0;
        ic.rgba[(ly * ic.width as usize + lx) * 4 + 3]
    };
    let alpha_f0_22_9 = extracted_alpha_at(&ic_new20, 22, 9);
    let alpha_f3_22_9 = extracted_alpha_at(&ic_f3_20, 22, 9);
    let alpha_old_gap_f3_22_9 = extracted_alpha_at(&ic_old_gap_f3, 22, 9);
    assert_eq!(
        alpha_f0_22_9, 26,
        "Frame 0 soft-mask alpha at (22, 9) must be round(0.10 * 255) = 26"
    );
    assert_eq!(
        alpha_f3_22_9, 224,
        "Frame 3 soft-mask alpha at (22, 9) must jump to round(0.88 * 255) = 224"
    );
    assert!(
        alpha_f3_22_9 > alpha_f0_22_9,
        "Frame 3 AA weight at (22, 9) must exceed Frame 0 ({alpha_f3_22_9} vs {alpha_f0_22_9})"
    );
    assert_eq!(
        alpha_old_gap_f3_22_9, 0,
        "negative control: without f0(22, 9), Frame 3 alpha at (22, 9) stays 0"
    );

    // 3. Old threshold 15.0 fails to exclude the speck (`core_w == 18`, centroid +0.5px);
    //    new threshold 20.0 restores exact `core_w == 17` and symmetric center on f0 & f3.
    assert_eq!(ic_clean.core_w, 17);
    assert_eq!(
        ic_old15.core_w, 18,
        "old debossed_dark_thr=15.0 must be inflated to 18 by the (22,8) dL=19.15 speck"
    );
    assert!(
        (ic_old15.core_cx - ic_clean.core_cx - 0.5).abs() < 1e-4,
        "old debossed_dark_thr=15.0 must shift horizontal center by +0.5px (clean={}, old15={})",
        ic_clean.core_cx,
        ic_old15.core_cx
    );
    assert_eq!(
        ic_new20.core_w, 17,
        "new debossed_dark_thr=20.0 must exclude the dL=19.15 speck and keep core_w=17"
    );
    assert!(
        (ic_new20.core_cx - ic_clean.core_cx).abs() < 1e-4,
        "new debossed_dark_thr=20.0 must preserve exact horizontal center (clean={}, new20={})",
        ic_clean.core_cx,
        ic_new20.core_cx
    );
    assert_eq!(ic_f3_20.core_w, 17, "Frame 3 must keep identical core_w=17");
    assert!(
        (ic_f3_20.core_cx - ic_new20.core_cx).abs() < 1e-4,
        "Frame 3 must not shift horizontal centroid vs Frame 0"
    );

    // 4. Controlled A/B end-to-end synthesis (only pixel `(22, 9)` varies):
    //    - Right 2px bright bevel (`x=16..=17`) stays bit-exact on frames 0, 1, 3, 4.
    //    - `old_gap` Frame 3 is byte-identical to `no_22_9`, proving the old fixture
    //      never exercised `(22, 9)` during synthesis.
    //    - `full` vs `no_22_9` proves `(22, 9)` directly darkens Frame 3's right AA edge
    //      at `(15, 10)` (`0.0 -> >= 15.0` dL) while keeping bevel `x=16..=17` untouched.
    let t0 = make_tab(0, false, false, false);
    let t2 = make_tab(2, false, false, false);
    let t3 = make_tab(3, false, false, false);
    let native_full = [t0.as_slice(), t1_full.as_slice(), t2.as_slice(), t3.as_slice()];
    let native_no_22_9 = [
        t0.as_slice(),
        t1_no_22_9.as_slice(),
        t2.as_slice(),
        t3.as_slice(),
    ];
    let native_old_gap = [
        t0.as_slice(),
        t1_old_gap.as_slice(),
        t2.as_slice(),
        t3.as_slice(),
    ];
    let synth_full = synthesize(SidebarTheme::Allied, 29, native_full, None)
        .expect("Allied 6-tab chrome (full) should synthesize");
    let synth_no_22_9 = synthesize(SidebarTheme::Allied, 29, native_no_22_9, None)
        .expect("Allied 6-tab chrome (no 22,9) should synthesize");
    let synth_old_gap = synthesize(SidebarTheme::Allied, 29, native_old_gap, None)
        .expect("Allied 6-tab chrome (old gap) should synthesize");

    let masks: [Option<IconMaskResult>; 4] =
        std::array::from_fn(|t| extract_icon_mask(native_full[t]));
    let blank = &synth_full[1][2];

    for frame_idx in [0usize, 1, 3, 4] {
        let xf = if frame_idx == 0 {
            PlateTransform::IDENTITY
        } else {
            learn_plate_transform(native_full, &masks, frame_idx)
                .unwrap_or_else(|| fallback_plate_transform(SidebarTheme::Allied, frame_idx))
        };
        let exp_plate = apply_plate_transform(&blank.rgba, blank.width, blank.height, xf);
        let frame = &synth_full[1][frame_idx];
        for bx in [16u32, 17] {
            for y in 2..blank.height.saturating_sub(1) {
                assert_eq!(
                    entry_pixel(frame, bx, y),
                    pixel_at(&exp_plate, blank.width, bx, y),
                    "Shield frame {frame_idx} overwrote right bright bevel at ({bx}, {y})"
                );
            }
        }
    }

    assert_eq!(
        synth_old_gap[1][3].rgba, synth_no_22_9[1][3].rgba,
        "negative control: omitting f0(22, 9) must leave Frame 3 synthesis identical to no-(22,9)"
    );
    assert_ne!(
        synth_full[1][3].rgba, synth_no_22_9[1][3].rgba,
        "controlled A/B: adding (22, 9) into im.mask must measurably affect Frame 3 output"
    );
    let dl_full_f3_15_10 =
        luma_u8(entry_pixel(blank, 15, 10)) - luma_u8(entry_pixel(&synth_full[1][3], 15, 10));
    let dl_no_22_9_f3_15_10 = luma_u8(entry_pixel(blank, 15, 10))
        - luma_u8(entry_pixel(&synth_no_22_9[1][3], 15, 10));
    assert!(
        dl_no_22_9_f3_15_10 <= 1.0 && dl_full_f3_15_10 >= 15.0,
        "controlled A/B: (22, 9) must add right-edge AA darkening at (15, 10) on Frame 3 (without={dl_no_22_9_f3_15_10:.2}, with={dl_full_f3_15_10:.2})"
    );

    let f0 = &synth_full[1][0];
    let f3 = &synth_full[1][3];
    let f4 = &synth_full[1][4];
    let dl_f0_15_9 = luma_u8(entry_pixel(blank, 15, 9)) - luma_u8(entry_pixel(f0, 15, 9));
    let dl_f3_15_9 = luma_u8(entry_pixel(blank, 15, 9)) - luma_u8(entry_pixel(f3, 15, 9));
    let dl_no_22_9_f3_15_9 =
        luma_u8(entry_pixel(blank, 15, 9)) - luma_u8(entry_pixel(&synth_no_22_9[1][3], 15, 9));
    assert!(
        dl_f3_15_9 > dl_f0_15_9 && dl_f3_15_9 >= dl_no_22_9_f3_15_9,
        "Frame 3 darker native shoulder must produce stronger AA at (15,9) than Frame 0 (f0={dl_f0_15_9:.2}, f3_no229={dl_no_22_9_f3_15_9:.2}, f3_full={dl_f3_15_9:.2})"
    );

    let span_x = |frame: &RenderedChromeEntry, pred: &dyn Fn(f32, f32) -> bool| -> (u32, u32) {
        let (mut x0, mut x1) = (18u32, 0u32);
        for y in 2..blank.height.saturating_sub(1) {
            for x in 0..18u32 {
                let lb = luma_u8(entry_pixel(blank, x, y));
                let lf = luma_u8(entry_pixel(frame, x, y));
                if pred(lb, lf) {
                    x0 = x0.min(x);
                    x1 = x1.max(x);
                }
            }
        }
        (x0, x1)
    };
    assert_eq!(
        span_x(f0, &|lb, lf| lb - lf > 35.0),
        (3, 14),
        "Frame 0 Shield >35 must be x=3..=14 (L=3, R=3)"
    );
    assert_eq!(
        span_x(f4, &|lb, lf| lb - lf > 35.0),
        (3, 14),
        "Frame 4 Shield >35 must be x=3..=14 (L=3, R=3)"
    );
    assert_eq!(
        span_x(f3, &|lb, lf| lb - lf > 50.0),
        (3, 14),
        "Frame 3 Shield core >50 must remain x=3..=14 (L=3, R=3)"
    );
    assert_eq!(
        span_x(f3, &|lb, lf| lb >= 40.0 && (lb - lf) / lb >= 0.42),
        (3, 14),
        "Frame 3 Shield at 42% relative darkness must remain x=3..=14 (L=3, R=3)"
    );
}

#[test]
fn synthesize_allied_realistic_gradient_and_aa_vertical_alignment() {
    // Realistic YR Allied fixture with vertical blue-glass brightness gradient,
    // arched outer chrome bevel on Tabs 0 & 3, peaked Building roof, 1px bright
    // cyan bottom specular rims (`L1 >= 80`), and soft anti-aliased bottom edges.
    // Verifies:
    // 1. Anchor vs Building BOTH top and bottom stay within +/-1px across >35, >40, >50,
    //    and local relative contrast >= 0.42.
    // 2. Shield/Infantry/Tank/Aircraft solid silhouettes (>50 and relative >= 0.42)
    //    keep bottom spread <= 1px, while softer AA thresholds (>35/>40) expose the
    //    expected 1px Lanczos AA bottom fringe (spread == 2px) seen on retail art.
    let t0 = make_allied_realistic_tab(0, [12, 96, 224, 255]);
    let t1 = make_allied_realistic_tab(1, [12, 96, 224, 255]);
    let t2 = make_allied_realistic_tab(2, [12, 96, 224, 255]);
    let t3 = make_allied_realistic_tab(3, [12, 96, 224, 255]);
    let synth = synthesize(SidebarTheme::Allied, 29, [&t0, &t1, &t2, &t3], None)
        .expect("Allied 6-tab chrome should synthesize");

    let measure_rows = |pred: &dyn Fn(f32, f32) -> bool| -> ([i32; 6], [i32; 6]) {
        let mut tops = [0i32; 6];
        let mut bots = [0i32; 6];
        for tab_idx in 0..6usize {
            let f0 = &synth[tab_idx][0];
            let f2 = &synth[tab_idx][2];
            let btn_w = if tab_idx < 5 {
                f0.width.saturating_sub(1)
            } else {
                f0.width
            };
            let (mut y0, mut y1) = (f0.height, 0u32);
            for y in 2..f0.height.saturating_sub(1) {
                for x in 0..btn_w {
                    let lb = luma_u8(entry_pixel(f2, x, y));
                    let lf = luma_u8(entry_pixel(f0, x, y));
                    if pred(lb, lf) {
                        y0 = y0.min(y);
                        y1 = y1.max(y);
                    }
                }
            }
            assert!(y1 >= y0, "tab {tab_idx} missing dark body");
            tops[tab_idx] = y0 as i32;
            bots[tab_idx] = y1 as i32;
        }
        (tops, bots)
    };

    for thr in [35.0f32, 40.0, 50.0] {
        let (tops, bots) = measure_rows(&|lb, lf| lb - lf > thr);
        assert!(
            (tops[5] - tops[0]).abs() <= 1 && (bots[5] - bots[0]).abs() <= 1,
            "thr>{thr}: Anchor ({}..={}) must match Building ({}..={}) top & bottom within +/-1px (tops={tops:?}, bots={bots:?})",
            tops[5],
            bots[5],
            tops[0],
            bots[0]
        );
        let mid_spread = bots[1..=4].iter().copied().max().unwrap()
            - bots[1..=4].iter().copied().min().unwrap();
        if thr >= 50.0 {
            assert!(
                mid_spread <= 1,
                "thr>{thr}: solid silhouettes bots {:?} must differ by <= 1px",
                &bots[1..=4]
            );
        } else {
            assert_eq!(
                mid_spread, 2,
                "thr>{thr}: realistic AA fixture should capture the 1px Lanczos AA bottom fringe (spread 2px across {:?})",
                &bots[1..=4]
            );
        }
    }

    // Local relative contrast (>= 42% drop against local blank-plate luma)
    // removes gradient & 1px AA fringe bias uniformly across all 6 tabs.
    let (rel_tops, rel_bots) =
        measure_rows(&|lb, lf| lb >= 40.0 && (lb - lf) / lb >= 0.42);
    assert!(
        (rel_tops[5] - rel_tops[0]).abs() <= 1 && (rel_bots[5] - rel_bots[0]).abs() <= 1,
        "rel>=0.42: Anchor ({}..={}) must match Building ({}..={}) top & bottom within +/-1px",
        rel_tops[5],
        rel_bots[5],
        rel_tops[0],
        rel_bots[0]
    );
    let rel_mid_spread = rel_bots[1..=4].iter().copied().max().unwrap()
        - rel_bots[1..=4].iter().copied().min().unwrap();
    assert!(
        rel_mid_spread <= 1,
        "rel>=0.42: Shield/Infantry/Tank/Aircraft bottoms {:?} must differ by <= 1px",
        &rel_bots[1..=4]
    );
}

#[test]
fn synthesize_allied_six_tab_48_frame_combos_meet_42_percent_standard() {
    // Reuse the production 6-tab frame-selection pipeline
    // (`build_sidebar_view_with_spec` -> `SidebarGadgetState::tab_frame` for
    // Tabs 0..3 and `shape_button_frame(..., flashing=false)` for Tabs 3..6)
    // across all 48 enabled combinations (6 active tabs x 8 flash states on
    // Tabs 0..3), plus disabled Frame 2 verification.
    // Each frame is measured against its own `apply_plate_transform` blank
    // plate at the candidate 42% relative-darkness standard:
    //   `L_blank >= 40.0 && (L_blank - L_frame) / L_blank >= 0.42`.
    use crate::sim::intern::StringInterner;
    use crate::sim::production_types::{BuildOption, ProductionCategory};
    use crate::ui::sidebar::{
        SidebarChromeLayoutSpec, SidebarFrame, SidebarTab, build_sidebar_view_with_spec,
        cameo_order::CameoStrips,
        gadget_flash::{SidebarGadgetState, shape_button_frame},
    };

    let make_option =
        |interner: &mut StringInterner, id: &str, category: ProductionCategory| BuildOption {
            type_id: interner.intern(id),
            cost: 900,
            object_category: category.object_category(),
            queue_category: category,
            enabled: true,
            at_build_limit: false,
            reason: None,
        };

    let mut interner = StringInterner::new();
    let all_options = vec![
        make_option(&mut interner, "GAPOWR", ProductionCategory::Building),
        make_option(&mut interner, "GAPILL", ProductionCategory::Defense),
        make_option(&mut interner, "E1", ProductionCategory::Infantry),
        make_option(&mut interner, "MTNK", ProductionCategory::Vehicle),
        make_option(&mut interner, "ORCA", ProductionCategory::Aircraft),
        make_option(&mut interner, "DEST", ProductionCategory::Ship),
    ];
    let mut strips = CameoStrips::layout_fixture(&all_options, &[], &[]);
    strips.set_six_tabs(true);
    assert_eq!(strips.six_tab_unit_counts(), [1, 1, 1]);

    let mut spec =
        SidebarChromeLayoutSpec::for_theme(crate::ui::sidebar::SidebarTheme::Allied);
    spec.six_tabs = true;
    let frame = SidebarFrame::native(1024, 768);
    let tab_size = Some([28.0, 27.0]);

    // Disabled-tab contract: disabled Tabs 0..3 (via `tab_disabled`) and empty
    // 6-tab unit sub-tabs (e.g. Naval without Ship cameos) both resolve to
    // Frame 2 (disabled blank plate), which is excluded from contour checks.
    {
        let mut strips_no_naval = CameoStrips::layout_fixture(&all_options[..5], &[], &[]);
        strips_no_naval.set_six_tabs(true);
        let mut disabled_gadgets = SidebarGadgetState::new();
        disabled_gadgets.set_tab_disabled(0, true);
        disabled_gadgets.tab_flashes[0].state = 1;
        let view = build_sidebar_view_with_spec(
            spec,
            frame,
            SidebarTab::Defense,
            1000,
            100,
            0,
            tab_size,
            &[],
            &[],
            &[],
            None,
            Some(&interner),
            &[],
            &disabled_gadgets,
            None,
            None,
            None,
            None,
            [None; 2],
            &strips_no_naval,
        );
        assert!(view.tabs[0].disabled && view.tabs[0].frame_index == 2);
        assert!(view.tabs[5].disabled && view.tabs[5].frame_index == 2);
    }

    // Realistic gradient + AA Allied fixture with stock-like active Frame 1 contrast.
    let t0 = make_allied_realistic_tab(0, [0, 82, 206, 255]);
    let t1 = make_allied_realistic_tab(1, [0, 82, 206, 255]);
    let t2 = make_allied_realistic_tab(2, [0, 82, 206, 255]);
    let t3 = make_allied_realistic_tab(3, [0, 82, 206, 255]);
    let native_tabs = [t0.as_slice(), t1.as_slice(), t2.as_slice(), t3.as_slice()];
    let synth = synthesize(SidebarTheme::Allied, 29, native_tabs, None)
        .expect("Allied 6-tab chrome should synthesize");

    // Precompute each frame's exact transformed blank plate (`PlateTransform`).
    let masks: [Option<IconMaskResult>; 4] =
        std::array::from_fn(|t| extract_icon_mask(native_tabs[t]));
    let plate_xfs: [PlateTransform; 5] = std::array::from_fn(|frame_idx| {
        if frame_idx == 0 || frame_idx == 2 {
            PlateTransform::IDENTITY
        } else {
            learn_plate_transform(native_tabs, &masks, frame_idx)
                .unwrap_or_else(|| fallback_plate_transform(SidebarTheme::Allied, frame_idx))
        }
    });
    assert!(
        plate_xfs[1].enabled && plate_xfs[1].blue_glass_only,
        "Frame 1 must apply a learned blue-glass PlateTransform rather than raw Frame 2 blank"
    );
    let exp_plates: [[Vec<u8>; 5]; 6] = std::array::from_fn(|tab_idx| {
        let blank = &synth[tab_idx][2];
        std::array::from_fn(|frame_idx| {
            apply_plate_transform(&blank.rgba, blank.width, blank.height, plate_xfs[frame_idx])
        })
    });

    let mut combos_checked = 0usize;
    let mut seen_frames = [[false; 5]; 6];
    for active_tab in SidebarTab::all_six() {
        for flash_mask in 0u8..8 {
            let mut gadgets = SidebarGadgetState::new();
            for i in 0..3usize {
                gadgets.tab_flashes[i].state = (flash_mask >> i) & 1;
            }
            // Even if native strip 3's flash bit were lit, 6-tab unit sub-tabs
            // (Vehicle, Aircraft, Naval) must never enter flashing frames 3/4.
            gadgets.tab_flashes[3].state = 1;

            let view = build_sidebar_view_with_spec(
                spec,
                frame,
                active_tab,
                1000,
                100,
                0,
                tab_size,
                &[],
                &all_options,
                &[],
                None,
                Some(&interner),
                &[],
                &gadgets,
                None,
                None,
                None,
                None,
                [None; 2],
                &strips,
            );
            assert_eq!(view.tabs.len(), 6);

            let mut tops = [0i32; 6];
            let mut bots = [0i32; 6];
            let mut xs = [(0u32, 0u32); 6];
            let mut frames_chosen = [0usize; 6];

            for (tab_idx, tab_btn) in view.tabs.iter().enumerate() {
                assert!(!tab_btn.disabled, "all 6 tabs must be enabled in 48-combo matrix");
                let fi = usize::from(tab_btn.frame_index);
                assert_ne!(fi, 2, "enabled tab {tab_idx} must never select disabled Frame 2");
                if tab_idx < 3 {
                    assert_eq!(
                        tab_btn.frame_index,
                        gadgets.tab_frame(tab_idx, tab_btn.tab == active_tab),
                        "tab {tab_idx} must match SidebarGadgetState::tab_frame"
                    );
                } else {
                    assert_eq!(
                        tab_btn.frame_index,
                        shape_button_frame(false, true, false, tab_btn.tab == active_tab, false),
                        "6-tab unit sub-tab {tab_idx} must never flash (only frames 0/1)"
                    );
                    assert!(matches!(fi, 0 | 1));
                }
                seen_frames[tab_idx][fi] = true;
                frames_chosen[tab_idx] = fi;

                let entry = &synth[tab_idx][fi];
                let exp_plate = &exp_plates[tab_idx][fi];
                let btn_w = if tab_idx < 5 {
                    entry.width.saturating_sub(1)
                } else {
                    entry.width
                };
                let (mut x0, mut x1, mut y0, mut y1) = (btn_w, 0u32, entry.height, 0u32);
                for y in 2..entry.height.saturating_sub(1) {
                    for x in 0..btn_w {
                        let lb = luma_u8(pixel_at(exp_plate, entry.width, x, y));
                        let lf = luma_u8(entry_pixel(entry, x, y));
                        if lb >= 40.0 && (lb - lf) / lb >= 0.42 {
                            x0 = x0.min(x);
                            x1 = x1.max(x);
                            y0 = y0.min(y);
                            y1 = y1.max(y);
                        }
                    }
                }
                assert!(
                    y1 >= y0 && x1 >= x0,
                    "combo active={active_tab:?} flash={flash_mask:03b} tab={tab_idx} f{fi} missing 42% silhouette"
                );
                xs[tab_idx] = (x0, x1);
                tops[tab_idx] = y0 as i32;
                bots[tab_idx] = y1 as i32;
            }

            assert!(
                (tops[5] - tops[0]).abs() <= 1 && (bots[5] - bots[0]).abs() <= 1,
                "combo active={active_tab:?} flash={flash_mask:03b} frames={frames_chosen:?}: Anchor ({}..={}) vs Building ({}..={}) must stay within +/-1px",
                tops[5],
                bots[5],
                tops[0],
                bots[0]
            );
            let mid_spread = bots[1..=4].iter().copied().max().unwrap()
                - bots[1..=4].iter().copied().min().unwrap();
            assert!(
                mid_spread <= 1,
                "combo active={active_tab:?} flash={flash_mask:03b} frames={frames_chosen:?}: Shield/Infantry/Tank/Aircraft bottoms {:?} must differ by <= 1px",
                &bots[1..=4]
            );
            assert_eq!(
                xs[1],
                (3, 14),
                "combo active={active_tab:?} flash={flash_mask:03b} frames={frames_chosen:?}: Shield must stay centered x=3..=14 (L=3, R=3)"
            );
            let sh_fi = frames_chosen[1];
            let sh_entry = &synth[1][sh_fi];
            let sh_plate = &exp_plates[1][sh_fi];
            for bx in [16u32, 17] {
                for y in 2..sh_entry.height.saturating_sub(1) {
                    assert_eq!(
                        entry_pixel(sh_entry, bx, y),
                        pixel_at(sh_plate, sh_entry.width, bx, y),
                        "combo active={active_tab:?} flash={flash_mask:03b} Shield f{sh_fi} overwrote right bevel at ({bx}, {y})"
                    );
                }
            }
            combos_checked += 1;
        }
    }

    assert_eq!(combos_checked, 48, "must exhaust all 6 active x 8 flash combinations");
    for (tab_idx, seen) in seen_frames.iter().enumerate().take(3) {
        assert_eq!(
            *seen,
            [true, true, false, true, true],
            "tab {tab_idx} must exercise frames 0, 1, 3, 4 (never 2)"
        );
    }
    for (offset, seen) in seen_frames.iter().skip(3).enumerate() {
        let tab_idx = offset + 3;
        assert_eq!(
            *seen,
            [true, true, false, false, false],
            "6-tab unit sub-tab {tab_idx} must only exercise frames 0 and 1"
        );
    }
}

#[test]
fn extract_icon_mask_preserves_top_rows_for_saturated_emblem_without_roof_bleed() {
    // Low-saturation weathered stone plate (32x28) with:
    // - Bright white stone roof highlight band at y=0..1 (L2 ~ 216, lifted to L0 ~ 241)
    // - 2px black vertical dividers at x=30..31 and bottom black bar at y=23..24
    // - Tab 2 (Infantry): round head reaching y=0..5 (4px at y=0, 6px at y=1..4, 4px at y=5)
    // - Tab 3 (Tank): tall barrel reaching y=0..2 with left dark shadow outline at x=13, y=0..2.
    let make_stone_tab = |kind: usize| -> Vec<Option<RenderedChromeEntry>> {
        let mut f2 = solid_entry(32, 28, [120, 114, 106, 255]);
        let mut f0 = solid_entry(32, 28, [140, 134, 126, 255]);
        let mut f1 = solid_entry(32, 28, [118, 112, 104, 255]);
        // Bright neutral stone-roof highlight band across y=0..1 (`L2 = 216`, `L0 = 241`,
        // `d02 = 75 >= 65`, `L0 - L2 = 25 < 45`) that must NOT bleed into icon mask.
        for y in 0..2u32 {
            for x in 2..30u32 {
                set_px(&mut f2, x, y, [220, 216, 210, 255]);
                set_px(&mut f0, x, y, [245, 241, 235, 255]);
                set_px(&mut f1, x, y, [220, 216, 210, 255]);
            }
        }
        // Bottom black bar (y=23..24) and right vertical black divider (x=30..31).
        for y in 23..=24u32 {
            for x in 0..32u32 {
                set_px(&mut f2, x, y, [0, 0, 0, 255]);
                set_px(&mut f0, x, y, [0, 0, 0, 255]);
                set_px(&mut f1, x, y, [118, 112, 104, 255]);
            }
        }
        for y in 0..25u32 {
            for x in 30..32u32 {
                set_px(&mut f2, x, y, [0, 0, 0, 255]);
                set_px(&mut f0, x, y, [0, 0, 0, 255]);
                set_px(&mut f1, x, y, [0, 0, 0, 255]);
            }
        }
        let paint_gold = |f0: &mut RenderedChromeEntry,
                          f1: &mut RenderedChromeEntry,
                          x: u32,
                          y: u32| {
            set_px(f0, x, y, [247, 186, 33, 255]);
            set_px(f1, x, y, [245, 224, 110, 255]);
        };
        let paint_shadow = |f0: &mut RenderedChromeEntry,
                            f1: &mut RenderedChromeEntry,
                            x: u32,
                            y: u32| {
            set_px(f0, x, y, [24, 20, 16, 255]);
            set_px(f1, x, y, [8, 8, 8, 255]);
        };
        match kind {
            2 => {
                // Round Infantry head (y=0..5) + torso/legs (y=7..20).
                for x in 13..=16u32 {
                    paint_gold(&mut f0, &mut f1, x, 0);
                    paint_gold(&mut f0, &mut f1, x, 5);
                }
                for y in 1..=4u32 {
                    for x in 12..=17u32 {
                        paint_gold(&mut f0, &mut f1, x, y);
                    }
                }
                for y in 7..=20u32 {
                    for x in 10..=19u32 {
                        paint_gold(&mut f0, &mut f1, x, y);
                    }
                }
            }
            3 => {
                // Tall Tank barrel (x=14..=17, y=0..=2) with left cast shadow (x=13, y=0..=2)
                // directly over stone roof, plus treads/hull (x=7..=24, y=3..=19).
                for y in 0..=2u32 {
                    set_px(&mut f2, 13, y, [110, 106, 100, 255]);
                    paint_shadow(&mut f0, &mut f1, 13, y);
                    for x in 14..=17u32 {
                        paint_gold(&mut f0, &mut f1, x, y);
                    }
                }
                for y in 3..=19u32 {
                    for x in 7..=24u32 {
                        paint_gold(&mut f0, &mut f1, x, y);
                    }
                }
            }
            _ => {
                // Standard centered gold shield (y=2..=19).
                for y in 2..=19u32 {
                    for x in 8..=22u32 {
                        paint_gold(&mut f0, &mut f1, x, y);
                    }
                }
            }
        }
        vec![Some(f0), Some(f1), Some(f2)]
    };

    let t0 = make_stone_tab(0);
    let t1 = make_stone_tab(1);
    let t2 = make_stone_tab(2);
    let t3 = make_stone_tab(3);

    // 1. Infantry mask captures y=0..1 round head AND excludes adjacent white stone roof.
    let m2 = extract_icon_mask(&t2).expect("Infantry icon mask");
    assert!(
        (13..=16).all(|x| m2.core[x]) && (12..=17).all(|x| m2.core[32 + x]),
        "Infantry top head rows y=0..1 must enter core mask without top-row clipping"
    );
    assert!(
        !m2.mask[12] && !m2.mask[17] && !m2.mask[32 + 11] && !m2.mask[32 + 18],
        "Bright white stone-roof pixels next to head at y=0..1 must NOT bleed into icon mask"
    );

    // 2. Tank mask captures y=0..1 barrel AND its cast dark outline at x=13, y=0..1,
    //    while excluding white roof at x=18, y=0..1 and black vertical dividers at x=30..31.
    let m3 = extract_icon_mask(&t3).expect("Tank icon mask");
    assert!(
        (14..=17).all(|x| m3.core[x] && m3.core[32 + x]),
        "Tank barrel rows y=0..1 must enter core mask"
    );
    assert!(
        m3.core[13] && m3.core[32 + 13],
        "Tank barrel cast dark outline at (13, 0..1) must be preserved in core mask"
    );
    assert!(
        !m3.mask[18] && !m3.mask[32 + 18] && !m3.mask[30] && !m3.mask[31],
        "Stone roof highlights and vertical dividers must stay excluded from Tank mask"
    );

    // 3. Extracted native icons report full unclipped core_h (21px Infantry, 20px Tank)
    //    and synthesized 6-tab Tank preserves barrel height above hull.
    let ic2 = extract_native_icon(&t2, &m2, 0, 15.0).expect("extracted Infantry");
    let ic3 = extract_native_icon(&t3, &m3, 0, 15.0).expect("extracted Tank");
    assert_eq!(ic2.core_h, 21, "Infantry core_h must include y=0..20");
    assert_eq!(ic3.core_h, 20, "Tank core_h must include y=0..19");

    let synth = synthesize(SidebarTheme::Soviet, 32, [&t0, &t1, &t2, &t3], None)
        .expect("stone-plate 6-tab chrome should synthesize");
    let tank_f0 = &synth[3][0];
    // Count gold-bearing rows above the wide hull (>= 10 gold px/row) on synthesized Tank.
    let row_gold = |y: u32| -> usize {
        (0..tank_f0.width.saturating_sub(2))
            .filter(|&x| {
                let p = entry_pixel(tank_f0, x, y);
                rgb_sat(f32::from(p[0]), f32::from(p[1]), f32::from(p[2])) > 65.0
            })
            .count()
    };
    let hull_top = (0..tank_f0.height)
        .find(|&y| row_gold(y) >= 10)
        .expect("synthesized Tank must have wide hull");
    let barrel_rows = (0..hull_top).filter(|&y| row_gold(y) >= 2).count();
    assert!(
        barrel_rows >= 2,
        "synthesized Tank must preserve unclipped tall barrel above hull (got {barrel_rows} rows above y={hull_top})"
    );
}

#[test]
fn patch_button_for_six_tabs_protects_overlapping_button_body_and_icon() {
    let w = 168u32;
    let h = 69u32;
    let tab_y = 39u32;
    let mut raw_s1 = solid_entry(w, h, [145, 138, 126, 255]);
    for y in 33..tab_y {
        for x in 20..148u32 {
            set_px(&mut raw_s1, x, y, [212, 206, 196, 255]);
        }
        set_px(&mut raw_s1, 50, y, [0, 0, 0, 255]);
        set_px(&mut raw_s1, 51, y, [0, 0, 0, 255]);
    }
    let mut six_s1 = clone_entry(&raw_s1);
    for y in 33..tab_y {
        set_px(&mut six_s1, 50, y, [212, 206, 196, 255]);
        set_px(&mut six_s1, 51, y, [212, 206, 196, 255]);
        set_px(&mut six_s1, 40, y, [0, 0, 0, 255]);
        set_px(&mut six_s1, 41, y, [0, 0, 0, 255]);
    }

    // Case 1: Third-party Repair button whose own dark metallic bezel + bright
    // golden wrench extends down into `side1` y=33..38 (NOT echoing the stone roof).
    // `patch_button_for_six_tabs` must refuse to modify it and return `None`.
    let mut mod_btn = solid_entry(52, 32, [48, 56, 72, 255]);
    for ly in (33 - 7)..32u32 {
        for lx in 0..52u32 {
            if matches!(33 + lx, 40 | 41 | 50 | 51) {
                set_px(&mut mod_btn, lx, ly, [242, 194, 32, 255]); // golden wrench over seam
            }
        }
    }
    assert!(
        patch_button_for_six_tabs(&mod_btn, 33, 7, &raw_s1, &six_s1, tab_y).is_none(),
        "button drawing its own icon/bezel over side1 roof must not be overwritten"
    );

    // Case 2: Mixed button — echoes stone roof at x=40..41 (must carve divider),
    // but draws a golden emblem pixel over x=50..51 at y=34 (must stay untouched!).
    let mut mixed_btn = solid_entry(52, 32, [130, 124, 114, 255]);
    for ly in (33 - 7)..32u32 {
        for lx in 0..52u32 {
            let gx = 33 + lx;
            let c = if matches!(gx, 50 | 51) && ly == (34 - 7) {
                [245, 198, 28, 255] // own golden icon pixel
            } else if matches!(gx, 50 | 51) {
                [0, 0, 0, 255] // roof-echo old seam
            } else {
                [222, 216, 206, 255] // roof-echo stone (+10)
            };
            set_px(&mut mixed_btn, lx, ly, c);
        }
    }
    let patched = patch_button_for_six_tabs(&mixed_btn, 33, 7, &raw_s1, &six_s1, tab_y)
        .expect("roof-echo rows should still patch");
    assert_eq!(
        entry_pixel(&patched, 50 - 33, 34 - 7),
        [245, 198, 28, 255],
        "colored icon pixel overlapping old seam must remain untouched"
    );
    assert!(
        luma_u8(entry_pixel(&patched, 50 - 33, 36 - 7)) > 180.0,
        "roof-echo old seam pixel must still heal"
    );
    assert!(
        luma_u8(entry_pixel(&patched, 40 - 33, 36 - 7)) < 15.0,
        "roof-echo new 6-tab divider must still carve"
    );
}

#[test]
fn synthesize_handles_edge_cases_transparent_mismatched_and_truncated_inputs() {
    // 1. Fully transparent blank tabs never panic and produce valid 6x5 output.
    let clear = vec![Some(solid_entry(28, 27, [0, 0, 0, 0]))];
    let out = synthesize(
        SidebarTheme::Allied,
        29,
        [&clear, &clear, &clear, &clear],
        None,
    )
    .expect("transparent valid-sized tabs should synthesize cleanly");
    assert_eq!(out[0][0].width, 20);

    // 2. Truncated RGBA buffer is rejected safely instead of panicking.
    let truncated = vec![Some(RenderedChromeEntry {
        rgba: vec![0u8; 16],
        indices: vec![0u8; 4],
        width: 28,
        height: 27,
    })];
    assert!(
        synthesize(
            SidebarTheme::Soviet,
            32,
            [&truncated, &clear, &clear, &clear],
            None
        )
        .is_none(),
        "truncated RGBA buffer must return None safely"
    );

    // 3. Mismatched dimensions across tabs and missing frames f1/f2/f3/f4 never panic.
    let small = vec![Some(solid_entry(20, 20, [140, 140, 140, 255]))];
    let wide = vec![
        Some(solid_entry(36, 30, [150, 145, 140, 255])),
        None,
        Some(solid_entry(36, 30, [140, 135, 130, 255])),
    ];
    let mixed = synthesize(SidebarTheme::Yuri, 32, [&small, &wide, &small, &wide], None)
        .expect("mismatched tab sizes should synthesize without panicking");
    let blanks = std::array::from_fn(|i| &mixed[i][2]);
    let s1_ok = solid_entry(168, 69, [120, 120, 120, 255]);
    assert!(
        synthesize_middle_for_six_tabs(&s1_ok, 20, 39, 0, blanks).is_none(),
        "zero pitch must return None safely"
    );
    let s1_trunc = RenderedChromeEntry {
        rgba: vec![0u8; 8],
        indices: vec![0u8; 2],
        width: 168,
        height: 69,
    };
    assert!(
        synthesize_middle_for_six_tabs(&s1_trunc, 20, 39, 32, blanks).is_none(),
        "truncated side1 buffer must return None safely"
    );
    assert!(
        patch_button_for_six_tabs(&s1_trunc, 33, 7, &s1_ok, &s1_ok, 39).is_none(),
        "truncated button buffer must return None safely"
    );
}
