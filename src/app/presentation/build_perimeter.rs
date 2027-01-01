//! Cached building-placement perimeter geometry.
//!
//! The outline depends only on the selected building's foundation, `Adjacent=`
//! and Phobos candidate-provider filters, the map size and the provider cells
//! captured in the presentation frame. It does not depend on the camera or
//! terrain heights, so
//! the expensive origin/foundation/outline trace is kept across draw frames
//! and projected fresh for each view.

use std::collections::BTreeMap;

use crate::rules::foundation::Foundation;
use crate::rules::object_type::ObjectType;
use crate::sim::production::BuildAreaProviderSnapshot;

#[derive(Debug, Default)]
pub(super) struct BuildPerimeterCache {
    key: Option<PerimeterKey>,
    vertices: Vec<[i32; 2]>,
    edges: Vec<IndexedEdge>,
    #[cfg(test)]
    rebuilds: u32,
}

#[derive(Debug)]
struct PerimeterKey {
    adjacent: i32,
    foundation: Foundation,
    adjacent_allowed: Vec<String>,
    adjacent_disallowed: Vec<String>,
    adjacent_disallowed_prohibit: bool,
    adjacent_disallowed_prohibit_distance: i32,
    map_width: u16,
    map_height: u16,
    providers: Vec<BuildAreaProviderSnapshot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct IndexedEdge {
    pub(super) from: usize,
    pub(super) to: usize,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PerimeterGeometry<'a> {
    pub(super) vertices: &'a [[i32; 2]],
    pub(super) edges: &'a [IndexedEdge],
}

impl BuildPerimeterCache {
    #[allow(dead_code)]
    pub(super) fn geometry<'a>(
        &'a mut self,
        obj: &ObjectType,
        provider_cells: &[(u16, u16)],
        map_width: u16,
        map_height: u16,
    ) -> PerimeterGeometry<'a> {
        let providers = [BuildAreaProviderSnapshot {
            cells: provider_cells.to_vec(),
            type_id: None,
            own: false,
        }];
        self.geometry_with_providers(obj, &providers, map_width, map_height)
    }

    pub(super) fn geometry_with_providers<'a>(
        &'a mut self,
        obj: &ObjectType,
        providers: &[BuildAreaProviderSnapshot],
        map_width: u16,
        map_height: u16,
    ) -> PerimeterGeometry<'a> {
        let reusable = self.key.as_ref().is_some_and(|key| {
            key.adjacent == obj.adjacent
                && key.foundation == obj.foundation
                && key.adjacent_allowed.as_slice() == obj.adjacent_allowed()
                && key.adjacent_disallowed.as_slice() == obj.adjacent_disallowed()
                && key.adjacent_disallowed_prohibit == obj.adjacent_disallowed_prohibit()
                && key.adjacent_disallowed_prohibit_distance
                    == obj.adjacent_disallowed_prohibit_distance()
                && key.map_width == map_width
                && key.map_height == map_height
                && key.providers.as_slice() == providers
        });
        if !reusable {
            let origins = crate::sim::production::build_area_origin_cells_from_snapshots(
                obj, providers, map_width, map_height,
            );
            let area = crate::sim::production::build_area_foundation_cells(
                obj, &origins, map_width, map_height,
            );
            let (vertices, edges) = index_outline_edges(&outline_edges(&area));
            self.vertices = vertices;
            self.edges = edges;
            self.key = Some(PerimeterKey {
                adjacent: obj.adjacent,
                foundation: obj.foundation.clone(),
                adjacent_allowed: obj.adjacent_allowed().to_vec(),
                adjacent_disallowed: obj.adjacent_disallowed().to_vec(),
                adjacent_disallowed_prohibit: obj.adjacent_disallowed_prohibit(),
                adjacent_disallowed_prohibit_distance: obj.adjacent_disallowed_prohibit_distance(),
                map_width,
                map_height,
                providers: providers.to_vec(),
            });
            #[cfg(test)]
            {
                self.rebuilds += 1;
            }
        }
        PerimeterGeometry {
            vertices: &self.vertices,
            edges: &self.edges,
        }
    }

    pub(super) fn clear(&mut self) {
        self.key = None;
        self.vertices.clear();
        self.edges.clear();
    }

    #[cfg(test)]
    fn rebuild_count(&self) -> u32 {
        self.rebuilds
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OutlineEdge {
    /// Vertices in cell-grid coordinates, not cell centres.
    from: [i32; 2],
    to: [i32; 2],
}

/// Trace every exposed edge of the union. Shared edges disappear, while holes
/// and disconnected eligible regions retain their own closed perimeters.
fn outline_edges(cells: &[(u16, u16)]) -> Vec<OutlineEdge> {
    let cells: std::collections::BTreeSet<(i32, i32)> = cells
        .iter()
        .map(|&(rx, ry)| (i32::from(rx), i32::from(ry)))
        .collect();
    let mut out = Vec::new();
    for &(rx, ry) in &cells {
        let top_left = [rx, ry];
        let top_right = [rx + 1, ry];
        let bottom_right = [rx + 1, ry + 1];
        let bottom_left = [rx, ry + 1];
        for (neighbor, from, to) in [
            ((rx, ry - 1), top_left, top_right),
            ((rx + 1, ry), top_right, bottom_right),
            ((rx, ry + 1), bottom_right, bottom_left),
            ((rx - 1, ry), bottom_left, top_left),
        ] {
            if !cells.contains(&neighbor) {
                out.push(OutlineEdge { from, to });
            }
        }
    }
    out
}

/// Give each unique grid vertex one index and keep every edge pointing at it,
/// so shared outline corners are projected once per view.
fn index_outline_edges(edges: &[OutlineEdge]) -> (Vec<[i32; 2]>, Vec<IndexedEdge>) {
    let mut vertices = Vec::new();
    let mut vertex_indices = BTreeMap::new();
    let mut indexed = Vec::with_capacity(edges.len());
    for &edge in edges {
        let from = *vertex_indices.entry(edge.from).or_insert_with(|| {
            let index = vertices.len();
            vertices.push(edge.from);
            index
        });
        let to = *vertex_indices.entry(edge.to).or_insert_with(|| {
            let index = vertices.len();
            vertices.push(edge.to);
            index
        });
        indexed.push(IndexedEdge { from, to });
    }
    (vertices, indexed)
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::arena_fixture::clear_ground_ini;

    fn test_rules() -> RuleSet {
        let rules = clear_ground_ini(
            "[General]\nPhobos=yes\n\
             [BuildingTypes]\n0=POWER\n1=BIG\n2=WIDE\n3=ONLY\n4=NOT\n5=NO_PROHIBIT\n6=PROHIBIT_ZERO\n7=PROHIBIT_FAR\n\
             [POWER]\nStrength=100\nAdjacent=1\n\
             [BIG]\nStrength=100\nAdjacent=1\n\
             [WIDE]\nStrength=100\nAdjacent=2\n\
             [ONLY]\nStrength=100\nAdjacent=1\nAdjacent.Allowed=GAPOWER\n\
             [NOT]\nStrength=100\nAdjacent=1\nAdjacent.Disallowed=GAPOWER\n\
             [NO_PROHIBIT]\nStrength=100\nAdjacent=3\nAdjacent.Disallowed=ROCK\n\
             [PROHIBIT_ZERO]\nStrength=100\nAdjacent=3\nAdjacent.Disallowed=ROCK\nAdjacent.Disallowed.Prohibit=yes\n\
             [PROHIBIT_FAR]\nStrength=100\nAdjacent=3\nAdjacent.Disallowed=ROCK\nAdjacent.Disallowed.Prohibit=yes\nAdjacent.Disallowed.ProhibitDistance=2\n",
        );
        let art = IniFile::from_str(
            "[POWER]\nFoundation=1x1\n\
             [BIG]\nFoundation=2x2\n\
             [WIDE]\nFoundation=1x1\n\
             [ONLY]\nFoundation=1x1\n\
             [NOT]\nFoundation=1x1\n\
             [NO_PROHIBIT]\nFoundation=1x1\n\
             [PROHIBIT_ZERO]\nFoundation=1x1\n\
             [PROHIBIT_FAR]\nFoundation=1x1\n",
        );
        RuleSet::from_ini_with_fixed_art_for_test(&rules, &art)
            .expect("minimal placement rules parse")
    }

    #[test]
    fn shared_cell_edges_disappear_and_holes_keep_their_perimeter() {
        assert_eq!(
            outline_edges(&[(1, 1), (2, 1)]),
            [
                OutlineEdge {
                    from: [1, 1],
                    to: [2, 1]
                },
                OutlineEdge {
                    from: [2, 2],
                    to: [1, 2]
                },
                OutlineEdge {
                    from: [1, 2],
                    to: [1, 1]
                },
                OutlineEdge {
                    from: [2, 1],
                    to: [3, 1]
                },
                OutlineEdge {
                    from: [3, 1],
                    to: [3, 2]
                },
                OutlineEdge {
                    from: [3, 2],
                    to: [2, 2]
                },
            ]
        );
        let with_hole: Vec<_> = (1..=3)
            .flat_map(|ry| (1..=3).map(move |rx| (rx, ry)))
            .filter(|&cell| cell != (2, 2))
            .collect();
        assert_eq!(outline_edges(&with_hole).len(), 16);
        assert!(outline_edges(&[]).is_empty());

        let mut separated = with_hole;
        separated.push((10, 10));
        let outline = outline_edges(&separated);
        let (vertices, indexed) = index_outline_edges(&outline);
        let restored: Vec<_> = indexed
            .iter()
            .map(|edge| OutlineEdge {
                from: vertices[edge.from],
                to: vertices[edge.to],
            })
            .collect();
        assert_eq!(restored.len(), 20);
        assert_eq!(restored, outline);
    }

    #[test]
    fn indexed_outline_reuses_a_shared_grid_vertex() {
        let edges = outline_edges(&[(1, 1), (2, 1)]);
        let (vertices, indexed) = index_outline_edges(&edges);
        assert_eq!(indexed.len(), 6);
        assert_eq!(vertices.len(), 6);
        let mut unique = vertices.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), vertices.len());
        assert_eq!(
            vertices.iter().filter(|&&vertex| vertex == [2, 1]).count(),
            1
        );
        let shared = vertices
            .iter()
            .position(|&vertex| vertex == [2, 1])
            .expect("shared corner vertex");
        assert_eq!(
            indexed
                .iter()
                .filter(|edge| edge.from == shared || edge.to == shared)
                .count(),
            2,
            "both exposed segments must reference the one projected shared vertex"
        );
    }

    #[test]
    fn geometry_is_reused_across_frames_until_its_inputs_change() {
        let rules = test_rules();
        let power = rules.object("POWER").expect("POWER type");
        let big = rules.object("BIG").expect("BIG type");
        let wide = rules.object("WIDE").expect("WIDE type");
        assert_eq!(big.foundation, Foundation::from("2x2"));
        assert_eq!(wide.adjacent, 2);
        let providers = [(31, 10)];
        let mut cache = BuildPerimeterCache::default();

        let (first_vertices, first_edges, first_vertices_ptr, first_edges_ptr) = {
            let first = cache.geometry(power, &providers, 64, 64);
            assert!(!first.edges.is_empty());
            assert!(!first.vertices.is_empty());
            (
                first.vertices.to_vec(),
                first.edges.to_vec(),
                first.vertices.as_ptr(),
                first.edges.as_ptr(),
            )
        };
        assert_eq!(cache.rebuild_count(), 1);

        let reused = cache.geometry(power, &providers, 64, 64);
        assert_eq!(reused.vertices.as_ptr(), first_vertices_ptr);
        assert_eq!(reused.edges.as_ptr(), first_edges_ptr);
        assert_eq!(reused.vertices, first_vertices.as_slice());
        assert_eq!(reused.edges, first_edges.as_slice());
        assert_eq!(cache.rebuild_count(), 1);

        // Start each comparison with the same cached geometry. Vary only
        // one input so another changed field cannot mask a missing check.
        for (why, object, cells, width, height) in [
            ("provider", power, [(32, 10)], 64, 64),
            ("adjacency", wide, providers, 64, 64),
            ("foundation", big, providers, 64, 64),
            ("map width", power, providers, 32, 64),
            ("map height", power, providers, 64, 11),
        ] {
            let mut cache = BuildPerimeterCache::default();
            cache.geometry(power, &providers, 64, 64);
            let changed = cache.geometry(object, &cells, width, height);
            assert_ne!(changed.vertices, first_vertices.as_slice(), "{why}");
            let mut fresh = BuildPerimeterCache::default();
            let expected = fresh.geometry(object, &cells, width, height);
            assert_eq!(changed.vertices, expected.vertices, "{why}");
            assert_eq!(changed.edges, expected.edges, "{why}");
            assert_eq!(cache.rebuild_count(), 2, "{why}");
        }

        // No input changed since the cache hit above. Clearing alone
        // must force another trace when a new world has the same layout.
        cache.clear();
        let after_clear = cache.geometry(power, &providers, 64, 64);
        assert_eq!(after_clear.vertices, first_vertices.as_slice());
        assert_eq!(after_clear.edges, first_edges.as_slice());
        assert_eq!(cache.rebuild_count(), 2);
    }

    #[test]
    fn geometry_rebuilds_when_candidate_provider_lists_change() {
        let rules = test_rules();
        let allowed = rules.object("ONLY").expect("ONLY type");
        let disallowed = rules.object("NOT").expect("NOT type");
        assert_eq!(allowed.foundation, disallowed.foundation);
        assert_eq!(allowed.adjacent, disallowed.adjacent);
        let providers = [BuildAreaProviderSnapshot {
            cells: vec![(31, 10)],
            type_id: Some("GAPOWER".to_owned()),
            own: true,
        }];
        let mut cache = BuildPerimeterCache::default();
        let admitted = cache.geometry_with_providers(allowed, &providers, 64, 64);
        assert!(!admitted.edges.is_empty());
        assert_eq!(cache.rebuild_count(), 1);

        let rejected = cache.geometry_with_providers(disallowed, &providers, 64, 64);
        assert!(rejected.edges.is_empty());
        assert_eq!(cache.rebuild_count(), 2);
    }

    #[test]
    fn geometry_rebuilds_when_prohibit_flag_or_distance_changes() {
        let rules = test_rules();
        let no_prohibit = rules.object("NO_PROHIBIT").expect("NO_PROHIBIT type");
        let prohibit_zero = rules.object("PROHIBIT_ZERO").expect("PROHIBIT_ZERO type");
        let prohibit_far = rules.object("PROHIBIT_FAR").expect("PROHIBIT_FAR type");
        assert_eq!(no_prohibit.foundation, prohibit_zero.foundation);
        assert_eq!(no_prohibit.adjacent, prohibit_zero.adjacent);
        assert_eq!(no_prohibit.foundation, prohibit_far.foundation);
        assert_eq!(no_prohibit.adjacent, prohibit_far.adjacent);
        let providers = [
            BuildAreaProviderSnapshot {
                cells: vec![(31, 10)],
                type_id: Some("GAPOWER".to_owned()),
                own: true,
            },
            BuildAreaProviderSnapshot {
                cells: vec![(31, 13)],
                type_id: Some("ROCK".to_owned()),
                own: true,
            },
        ];

        let mut cache = BuildPerimeterCache::default();
        let baseline = cache
            .geometry_with_providers(no_prohibit, &providers, 64, 64)
            .vertices
            .to_vec();
        assert!(!baseline.is_empty());
        assert_eq!(cache.rebuild_count(), 1);

        let zero = cache
            .geometry_with_providers(prohibit_zero, &providers, 64, 64)
            .vertices
            .to_vec();
        assert_eq!(cache.rebuild_count(), 2);
        let mut expected_cache = BuildPerimeterCache::default();
        let expected_zero = expected_cache
            .geometry_with_providers(prohibit_zero, &providers, 64, 64)
            .vertices
            .to_vec();
        assert_eq!(zero, expected_zero);
        assert_ne!(zero, baseline, "enabling Prohibit changes the perimeter");

        let far = cache
            .geometry_with_providers(prohibit_far, &providers, 64, 64)
            .vertices
            .to_vec();
        assert_eq!(cache.rebuild_count(), 3);
        let expected_far = expected_cache
            .geometry_with_providers(prohibit_far, &providers, 64, 64)
            .vertices
            .to_vec();
        assert_eq!(far, expected_far);
        assert_ne!(far, zero, "ProhibitDistance changes the perimeter");
    }
}
