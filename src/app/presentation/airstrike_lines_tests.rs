use super::*;
use crate::sim::rng::MainRng;
use serde_json::Value;

fn native() -> &'static Value {
    crate::test_fixture::json("tools/procedural_drawing_oracle/airstrike_beam.json")
}
fn point<const N: usize>(v: &Value) -> [i32; N] {
    std::array::from_fn(|i| v[i].as_i64().unwrap() as i32)
}
#[cfg(not(feature = "phobos"))]
fn coord(v: &Value) -> DriveCoord {
    let [x, y, z] = point(v);
    DriveCoord { x, y, z }
}
fn viewport(v: &Value) -> SurfaceLineViewport {
    let mut camera = point(&v["camera"]);
    camera[1] += 15;
    SurfaceLineViewport {
        camera,
        clip: point(&v["clip"]),
        z_origin_y: 0,
        zoom: 1.,
    }
}
fn style() -> FlareStyle {
    FlareStyle {
        #[cfg(feature = "phobos")]
        color: [255, 0, 0],
        #[cfg(feature = "phobos")]
        z_adjust: 0,
    }
}
#[cfg(not(feature = "phobos"))]
fn draws(row: &Value) -> Vec<SurfaceDraw> {
    let input = &row["input"];
    let view = viewport(input);
    let main = MainRng::new(input["seed"].as_u64().unwrap());
    let opaque = |key: &str| {
        let Some(value) = input.get(key) else {
            return Vec::new();
        };
        let a: [i32; 2] = point(&value[0]);
        let b: [i32; 2] = point(&value[1]);
        let mut strokes: Vec<_> = crate::render::surface_line::SurfaceStroke::rect(
            [
                a[0].min(b[0]),
                a[1].min(b[1]),
                (a[0] - b[0]).abs() + 1,
                (a[1] - b[1]).abs() + 1,
            ],
            value[2].as_u64().unwrap() as u16,
            crate::render::surface_line::StoreGate::All,
            view.camera,
        )
        .into_iter()
        .collect();
        let mut calls = Vec::new();
        drain_opaque(&mut calls, &mut strokes, view.camera, [0; 2]);
        calls
            .into_iter()
            .map(|call| match call {
                TacticalLineCall::Opaque {
                    rect,
                    word,
                    a_offset: None,
                } => SurfaceDraw::OpaqueRect { rect, word },
                _ => unreachable!(),
            })
            .collect::<Vec<_>>()
    };
    let mut result = opaque("opaque_before");
    result.extend(geometry(
        coord(&input["source"]),
        coord(&input["target"]),
        main.draws().ranged(190, 270),
        style(),
        view,
    ));
    result.extend(opaque("opaque_after"));
    result
}

#[cfg(not(feature = "phobos"))]
#[test]
fn original_beam_commands_match_color_boundaries_offsets_strength_and_cumulative_depth() {
    assert_eq!(native()["cases"].as_array().unwrap().len(), 18);
    for row in native()["cases"].as_array().unwrap() {
        let expected: Vec<_> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| match e["kind"].as_str().unwrap() {
                "line" => Some(SurfaceDraw::Line(SurfaceLine {
                    from: point(&e["from_xy"]),
                    to: point(&e["to_xy"]),
                    z_adjust: point(&e["z_adjust"]),
                    blend: SurfaceLineBlend::Mix {
                        rgb: std::array::from_fn(|i| e["rgb"][i].as_u64().unwrap() as u8),
                        strength: e["intensity"].as_i64().unwrap() as i32,
                    },
                })),
                "solid" => {
                    let a: [i32; 2] = point(&e["from_xy"]);
                    let b: [i32; 2] = point(&e["to_xy"]);
                    Some(SurfaceDraw::OpaqueRect {
                        rect: [
                            a[0].min(b[0]),
                            a[1].min(b[1]),
                            (a[0] - b[0]).abs() + 1,
                            (a[1] - b[1]).abs() + 1,
                        ],
                        word: e["word"].as_u64().unwrap() as u16,
                    })
                }
                _ => None,
            })
            .collect();
        assert_eq!(draws(row), expected, "{}", row["input"]);
    }
}

#[test]
fn wobble_uses_original_table_and_truncates_after_adding_the_building_coordinate() {
    let target = DriveCoord {
        x: 5504,
        y: 5248,
        z: 0,
    };
    for row in native()["tactical"].as_array().unwrap() {
        let Some(beam) = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["kind"] == "beam")
        else {
            continue;
        };
        let expected = DriveCoord {
            x: beam["coords"][3].as_i64().unwrap() as i32,
            y: beam["coords"][4].as_i64().unwrap() as i32,
            z: beam["coords"][5].as_i64().unwrap() as i32,
        };
        assert_eq!(
            wobble(target, row["input"]["wall_ms"].as_u64().unwrap_or(0) as u32),
            expected,
            "{}",
            row["input"]
        );
    }
}

#[test]
fn composite_preserves_opaque_beam_order_and_advances_only_the_shared_main_draws() {
    let main = MainRng::new(31);
    let reference = MainRng::new(31);
    let from = DriveCoord {
        x: 5248,
        y: 5248,
        z: 100,
    };
    let to = DriveCoord {
        x: 5504,
        y: 5248,
        z: 0,
    };
    let opaque = SurfaceDraw::OpaqueRect {
        rect: [25, 25, 3, 1],
        word: 0xFFFF,
    };
    let calls = [
        TacticalLineCall::Opaque {
            rect: [25, 25, 3, 1],
            word: 0xFFFF,
            a_offset: None,
        },
        TacticalLineCall::Designation {
            id: 7,
            coords: [from, to],
            style: style(),
        },
        TacticalLineCall::Opaque {
            rect: [25, 25, 3, 1],
            word: 0xFFFF,
            a_offset: None,
        },
    ];
    let view = viewport(&native()["cases"][0]["input"]);
    let mut shades = AirstrikeShades::default();
    for ms in [0, 128] {
        shades.step(&calls, &main.draws());
        let result = composite(&calls, ms, &shades, view);
        // Phobos's hook at 0x007058F6 resumes past the stock draw at
        // 0x00705905 and draws only its own scale.
        #[cfg(not(feature = "phobos"))]
        reference.draws().ranged(190, 270);
        #[cfg(feature = "phobos")]
        reference.draws().ranged(745, 1000);
        assert_eq!(result.first(), Some(&opaque));
        assert_eq!(result.last(), Some(&opaque));
        assert_eq!(main.logical_state(), reference.logical_state());
    }
}
