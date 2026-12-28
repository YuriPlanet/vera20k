//! Original56DB70 and56DAE0: record owner and synchronous activation callbacks.
//! Evidence: spatial_oracle/bridge_repair_zones and bridge_records.
use super::*;
use crate::sim::pathfinding::zone_build::find_high_bridge_record_index;

impl BridgeRuntimeState {
    fn native_records(&self, terrain: &ResolvedTerrainGrid) -> &[BridgeEndpointRecord] {
        let count = terrain.bridge_spans().map_or(0, |s| s.spans().count());
        &self.endpoint_records[..self.endpoint_records.len().saturating_sub(count)]
    }

    /// Shared56DB70/56DAE0 prologue: an initial FindBridgeRecord (56DA10,
    /// radius3) miss recomputes the native record vector (56D6E0) once.
    fn first_query_record(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        query: (u16, u16),
    ) -> Option<usize> {
        let first = find_high_bridge_record_index(self.native_records(terrain), 0, query, 3);
        if first.is_some() {
            return first;
        }
        self.endpoint_records =
            record_scan::compute_bridge_endpoints(terrain, self.native_zone_source_size);
        find_high_bridge_record_index(self.native_records(terrain), 0, query, 3)
    }

    /// Every matching inactive record is activated before its edge/reachability
    /// callback; an unsupported callback retains all preceding native-visible
    /// writes.
    pub fn validate_repaired_zones(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        query: (i16, i16),
        mut activated: impl FnMut(&BridgeEndpointRecord) -> Result<bool, String>,
    ) -> Result<bool, String> {
        let query = (query.0 as u16, query.1 as u16);
        let mut next = self.first_query_record(terrain, query);
        let mut connectivity = false;
        while let Some(index) = next {
            let record = &mut self.endpoint_records[index];
            if !record.active {
                record.active = true;
                connectivity |= activated(record)?;
            }
            next = find_high_bridge_record_index(self.native_records(terrain), index + 1, query, 3);
        }
        Ok(connectivity)
    }

    /// MapClass::InvalidateBridgeZones (0x56DAE0). Remove each active
    /// record's edges at 56DB3B before clearing its byte at 56DB48.
    /// The caller runs 56C510 once if any record deactivated.
    pub fn invalidate_bridge_zones(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        query: (i16, i16),
        mut removing: impl FnMut(&BridgeEndpointRecord),
    ) -> bool {
        let query = (query.0 as u16, query.1 as u16);
        let mut next = self.first_query_record(terrain, query);
        let mut changed = false;
        while let Some(index) = next {
            let record = &mut self.endpoint_records[index];
            if record.active {
                removing(record);
                record.active = false;
                changed = true;
            }
            next = find_high_bridge_record_index(self.native_records(terrain), index + 1, query, 3);
        }
        changed
    }
}
