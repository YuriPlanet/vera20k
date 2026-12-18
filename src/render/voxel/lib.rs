// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! CPU rasterizer and the draw data submitted to the GPU. Inputs are
//! parsed assets and numeric draw parameters, independent of world state.

#![forbid(unsafe_code)]

use vera20k_assets::assets;
#[cfg(test)]
use vera20k_map::rules;
#[cfg(test)]
use vera20k_util::test_fixture;
use vera20k_util::util;

#[path = ".."]
pub mod render {
    pub mod vxl_normals;
    pub mod vxl_raster;
}
