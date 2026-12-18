//! Presentation-owned Techno+3CA waterline. The native constructor writes zero;
//! Unit73BEA4..73BF7B captures a signed world row on the first sinking draw and
//! clips subsequent draws against it. Rendering never mutates simulation state.
//! Native integer execution: tools/spatial_oracle/naval_sinking_clip.py.

use std::collections::BTreeMap;

use crate::render::draw_state::{DrawState, FX_SINKING_CLIP};

/// Retained draw history, keyed by the same stable identity as Display layers.
/// The app persists this separately from simulation and its deterministic hash.
#[derive(Debug, Default)]
pub struct SinkingWaterlines {
    rows: BTreeMap<u64, i16>,
}

impl SinkingWaterlines {
    /// Only a native raster rectangle can establish a waterline. The
    /// capture itself draws unclipped. A positive row keeps clipping after
    /// sinking ends, including draws with only fallback geometry.
    pub fn unit_draw(&mut self, id: u64, sinking: bool, world_bottom: Option<i32>) -> Option<i16> {
        if let Some(row) = self.rows.get(&id).copied().filter(|&row| row > 0) {
            return Some(row);
        }
        if sinking && let Some(bottom) = world_bottom {
            self.rows.insert(id, bottom as i16);
        }
        None
    }

    pub fn saved(&self) -> Vec<(u64, i16)> {
        self.rows.iter().map(|(&id, &row)| (id, row)).collect()
    }

    pub fn restore(&mut self, rows: impl IntoIterator<Item = (u64, i16)>) {
        self.rows = rows.into_iter().collect();
    }

    pub fn clear(&mut self) {
        self.rows.clear();
    }

    pub fn retain(&mut self, mut live: impl FnMut(u64) -> bool) {
        self.rows.retain(|&id, _| live(id));
    }
}

/// The voxel shader's `sinking_row` lane transports this signed world row,
/// which it reads only under FX_SINKING_CLIP.
pub fn apply_waterline_clip(draw: &mut DrawState, row: Option<i16>) {
    draw.fx_flags &= !FX_SINKING_CLIP;
    if let Some(row) = row {
        draw.fx_flags |= FX_SINKING_CLIP;
        draw.sinking_row = f32::from(row);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod tests {
    use super::*;
    use serde_json::Value;

    pub fn unit_rows() -> Vec<Value> {
        let corpus: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/naval_sinking_clip.json",
        ))
        .unwrap();
        corpus["cases"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["input"]["kind"] == "unit")
            .cloned()
            .collect()
    }

    pub fn draw_input(cache: &mut SinkingWaterlines, input: &Value) -> Option<i16> {
        let n = |name: &str| input[name].as_i64().unwrap() as i32;
        cache.unit_draw(
            1,
            n("sinking") != 0,
            Some(
                n("camera_world_y")
                    .wrapping_add(n("draw_y"))
                    .wrapping_add(n("raster_y"))
                    .wrapping_sub(128)
                    .wrapping_add(n("raster_height")),
            ),
        )
    }

    #[test]
    fn fallback_geometry_only_uses_a_waterline_already_captured() {
        let mut history = SinkingWaterlines::default();
        assert_eq!(history.unit_draw(10, true, None), None);
        assert!(history.saved().is_empty());
        assert_eq!(history.unit_draw(10, true, Some(90)), None);
        assert_eq!(history.unit_draw(10, false, None), Some(90));
        assert_eq!(history.unit_draw(10, true, Some(240)), Some(90));
        assert_eq!(history.saved(), [(10, 90)]);
    }

    #[test]
    fn cached_unit_waterline_matches_original_capture_and_repeated_draws() {
        let mut visits = 0;
        for row in unit_rows() {
            let mut cache = SinkingWaterlines::default();
            cache.restore([(1, row["input"]["waterline"].as_i64().unwrap() as i16)]);
            let steps = row["sequence"]
                .as_array()
                .cloned()
                .unwrap_or_else(|| vec![row.clone()]);
            for step in steps {
                let clip = draw_input(&mut cache, &step["input"]);
                let expected = &step["output"];
                assert_eq!(
                    i64::from(cache.saved()[0].1),
                    expected["waterline_after"].as_i64().unwrap(),
                    "{}",
                    row["name"]
                );
                assert_eq!(
                    clip.map(i64::from),
                    (!expected["calls"].as_array().unwrap().is_empty())
                        .then(|| expected["waterline_before"].as_i64().unwrap()),
                    "{}",
                    row["name"]
                );
                visits += 1;
            }
        }
        assert_eq!(visits, 16);
    }
}
