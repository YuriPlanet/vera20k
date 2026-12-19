//! Native LightConvert color resolution for ordinary indexed draws.
//!
//! `0x00556090 -> 0x007DE200` constructs RGB565 rows; `0x00420140`
//! selects them from brightness and A-buffer. The captured retail process uses
//! MMX, RGB565 and x87 CW 0x0e7f. Executed tables: `tools/palette_oracle`.
//! Palette ownership (cell versus ColorScheme), scalar brightness and the
//! per-index mask remain separate. Zero/default means precomposed RGBA/UI.

use crate::map::lighting::{CellLight, CellLightGrid};

/// House50B840/500DF7 initializes +56F9 from ColorScheme+330 (index16),
/// Convert+174 (the middle N53 row), then unpacks the RGB565 word. Raw house
/// ramps remain palette inputs; this is the shared resolved house RGB reader.
/// The separate normalized laser color at +56FC is not this value.
/// Native execution: tools/procedural_drawing_oracle/house_color.
pub fn house_color_rgb(
    ramps: &crate::rules::house_colors::HouseColorRamps,
    index: crate::rules::house_colors::HouseColorIndex,
) -> [u8; 3] {
    let color = ramps.ramp(index)[0];
    let word =
        PaletteLight::color_scheme([1000; 3], 1000).rgb565([color.r, color.g, color.b], 16, 127);
    crate::render::native_surface_format::RGB565.unpack_rgb8(word)
}

/// Player/AI House +56FC..56FE, produced by ComputeRemap50BA00 after
/// InitColor50B840 in Create_Houses687F10. Campaign500ECC..501086 produces
/// the same bytes. This is separate from palette remapping and radar RGB.
/// Native execution covers all 65,536 resolved RGB565 inputs and all 21
/// physical Colors entries: tools/procedural_drawing_oracle/house_color.
pub fn house_laser_rgb(
    ramps: &crate::rules::house_colors::HouseColorRamps,
    index: crate::rules::house_colors::HouseColorIndex,
) -> [u8; 3] {
    normalized_house_laser_rgb(house_color_rgb(ramps, index))
}

fn normalized_house_laser_rgb(rgb: [u8; 3]) -> [u8; 3] {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53, sqrt_approx_f32};

    // Presentation-only binary64 arithmetic; the shared native Sqrt_Approx
    // owner supplies its chopped f32 input and mantissa table. Ordinary f64
    // operations match the resulting bytes for the complete RGB565 domain,
    // without introducing another x87 arithmetic implementation.
    let normalize = |[r, g, b]: [f64; 3]| {
        let squared = b * b + g * g + r * r;
        let squared = X87Chop53::load_f64(NativeF64Bits::from_bits(squared.to_bits()))
            .expect("house color squares are finite");
        let root = f64::from(f32::from_bits(
            sqrt_approx_f32(squared)
                .expect("house color magnitude is finite")
                .bits(),
        ));
        if root == 0.0 {
            ([255.0; 3], false)
        } else {
            (
                [r, g, b].map(|channel| (channel * 240.0 / root).min(255.0)),
                true,
            )
        }
    };
    let (mut channels, nonzero) = normalize(rgb.map(f64::from));
    if nonzero {
        channels = channels.map(|channel| if channel < 96.0 { 0.0 } else { channel });
    }
    // RESIDUAL (invisible): a campaign map's laser colour takes this second
    // pass through Normalize_Color_To_240 @ 0x0050B920 (0x00501058), which
    // sums (r²+b²)+g². The house_color oracle matches every retail colour; a
    // mod colour could land one step off in one channel.
    normalize(channels).0.map(|channel| channel as u8)
}

/// Bit 23 of `PaletteLight.0[0]` marks a world draw that samples the lightmap.
/// UI and effects with their own lighting leave it clear.
pub const SMOOTH_LIGHT_BIT: u32 = 1 << 23;

/// Smooth lighting coordinate mode 0: reconstruct the ground projection row
/// from the snapped world pixel plus the packed signed `lift_px` offset
/// (`ground_row = snapped.y + lift_px`).
pub const SMOOTH_MODE_LIFT: u32 = 0;

/// Smooth lighting coordinate mode 1: terrain TMP depth-atlas mode, using the
/// per-pixel tile depth byte (`ground_row = canvas_top - (z_adjust + z_byte) - 0.5`)
/// so point lights wrap over sloped ramps and vertical cliff faces.
pub const SMOOTH_MODE_TERRAIN_Z: u32 = 1;

/// Minimum signed pixel lift packable in `PaletteLight`'s 13-bit smooth field.
pub const SMOOTH_LIFT_MIN: i32 = -4096;

/// Maximum signed pixel lift packable in `PaletteLight`'s 13-bit smooth field.
pub const SMOOTH_LIFT_MAX: i32 = 4095;

/// RGB scale uses bits 0..17; red's high byte stores N, green bit 30 the
/// plain-Convert flag and bit 31 the ColorScheme mask. Bits 18.. of each
/// channel word carry that channel's part of the colour word
/// ([`Self::with_colour_word`]). Unused red bit 23, green bits 24..30 and
/// blue bits 23..32 carry optional smooth-lightmap metadata when enabled.
/// The fourth word retains the signed brightness argument.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct PaletteLight(pub [u32; 4]);

impl PaletteLight {
    pub fn new(rgb_milli: [i32; 3], rows: u32, brightness: i32, color_scheme: bool) -> Self {
        assert!(matches!(rows, 1 | 27 | 53));
        let rgb = rgb_milli.map(native_scale16);
        Self([
            rgb[0] | (rows << 24),
            rgb[1] | (u32::from(color_scheme) << 31),
            rgb[2],
            brightness as u32,
        ])
    }

    /// CellClass owns its normalized hue-profile and row count (0x00544E70).
    pub fn cell(grid: &CellLightGrid, cell: (u16, u16), top: bool) -> Self {
        Self::from_cell_light(grid, grid.cell_light_at(cell), |light| {
            if top {
                light.top_scalar
            } else {
                light.common_scalar
            }
        })
    }

    /// Sample once for both the common tint and the draw's palette brightness.
    pub fn cell_with_tint(
        grid: &CellLightGrid,
        cell: (u16, u16),
        brightness: impl FnOnce(&CellLight) -> i32,
    ) -> ([f32; 3], Self) {
        let (light, tint) = grid.light_and_tint_at(cell);
        (tint, Self::from_cell_light(grid, light, brightness))
    }

    /// Cell palette light tagged for smooth sub-cell lightmap evaluation using
    /// the cell's point-light-free base top scalar and pixel lift.
    pub fn cell_smooth(grid: &CellLightGrid, cell: (u16, u16), lift_px: i32, mode: u32) -> Self {
        Self::from_cell_light(grid, grid.cell_light_at(cell), CellLight::base_top_no_lights)
            .with_smooth(lift_px, mode)
    }

    /// Sample once for both the common tint and a smooth sub-cell palette light.
    pub fn cell_smooth_with_tint(
        grid: &CellLightGrid,
        cell: (u16, u16),
        brightness: impl FnOnce(&CellLight) -> i32,
        lift_px: i32,
        mode: u32,
    ) -> ([f32; 3], Self) {
        let (light, tint) = grid.light_and_tint_at(cell);
        (
            tint,
            Self::from_cell_light(grid, light, brightness).with_smooth(lift_px, mode),
        )
    }

    fn from_cell_light(
        grid: &CellLightGrid,
        light: Option<&CellLight>,
        brightness: impl FnOnce(&CellLight) -> i32,
    ) -> Self {
        let Some(light) = light else {
            return Self::new([1000; 3], 53, 1000, false);
        };
        Self::new(
            grid.palette_rgb(light.profile_id),
            grid.palette_rows(light.profile_id),
            brightness(light),
            false,
        )
    }

    /// The selected house Convert uses 53 rows even on a cell with 27 rows
    /// (0x0066D3A0, 0x00705D70, selector caller 0x0070720E).
    pub fn color_scheme(rgb_milli: [i32; 3], brightness: i32) -> Self {
        Self::new(rgb_milli, 53, brightness, true)
    }

    /// Ordinary ConvertClass (0048E740 -> 004BBB00) uses exact unity and
    /// scalar channel multiplication, independent of MMX availability.
    pub fn plain(rows: u32, brightness: i32) -> Self {
        assert!(matches!(rows, 1 | 53));
        Self([
            65536 | (rows << 24),
            65536 | (1 << 30),
            65536,
            brightness as u32,
        ])
    }

    /// An attached animation uses its own palette but shares its parent's
    /// brightness and, when present, its world lightmap coordinates.
    pub fn as_plain_light(self, rows: u32) -> Self {
        let plain = Self::plain(rows, self.brightness());
        if self.is_smooth() {
            plain.with_smooth(self.smooth_lift_px(), self.smooth_mode())
        } else {
            plain
        }
    }

    pub fn with_brightness(mut self, brightness: i32) -> Self {
        self.0[3] = brightness as u32;
        self
    }

    /// Tag this palette light for smooth sub-cell lepton lightmap evaluation,
    /// packing a signed 13-bit world-pixel lift (`-4096..=4095`) and 2-bit mode
    /// into unused metadata bits without affecting any classic bit fields.
    pub fn with_smooth(mut self, lift_px: i32, mode: u32) -> Self {
        let clamped = lift_px.clamp(SMOOTH_LIFT_MIN, SMOOTH_LIFT_MAX);
        let bits = (clamped as u32) & 0x1FFF;
        let lo6 = bits & 0x3F;
        let hi7 = (bits >> 6) & 0x7F;
        self.0[0] |= SMOOTH_LIGHT_BIT;
        self.0[1] = (self.0[1] & !(0x3F << 24)) | (lo6 << 24);
        self.0[2] = (self.0[2] & !(0x1FF << 23)) | (hi7 << 23) | ((mode & 0x3) << 30);
        self
    }

    /// Clear the smooth sub-cell lightmap metadata bits.
    pub fn without_smooth(mut self) -> Self {
        self.0[0] &= !SMOOTH_LIGHT_BIT;
        self.0[1] &= !(0x3F << 24);
        self.0[2] &= !(0x1FF << 23);
        self
    }

    /// Whether this light is tagged for smooth sub-cell lightmap evaluation.
    pub fn is_smooth(self) -> bool {
        (self.0[0] & SMOOTH_LIGHT_BIT) != 0
    }

    /// Unpack the signed 13-bit pixel lift stored by [`Self::with_smooth`].
    pub fn smooth_lift_px(self) -> i32 {
        let bits = ((self.0[1] >> 24) & 0x3F) | (((self.0[2] >> 23) & 0x7F) << 6);
        ((bits << 19) as i32) >> 19
    }

    /// Unpack the 2-bit smooth coordinate mode stored by [`Self::with_smooth`].
    pub fn smooth_mode(self) -> u32 {
        self.0[2] >> 30
    }

    /// The colour word the blit ORs into each pixel it draws, after the
    /// conversion (`0x00494CD9`, `0x00498293`, `0x004993C2`): red's five
    /// bits ride bits 18..23 of the red word, green's six bits 18..24 of the
    /// green word and blue's five bits 18..23 of the blue word.
    pub fn with_colour_word(mut self, word: u16) -> Self {
        let word = u32::from(word);
        self.0[0] = self.0[0] & !(0x1F << 18) | (word >> 11 & 0x1F) << 18;
        self.0[1] = self.0[1] & !(0x3F << 18) | (word >> 5 & 0x3F) << 18;
        self.0[2] = self.0[2] & !(0x1F << 18) | (word & 0x1F) << 18;
        self
    }

    pub fn colour_word(self) -> u16 {
        ((self.0[0] >> 18 & 0x1F) << 11 | (self.0[1] >> 18 & 0x3F) << 5 | (self.0[2] >> 18 & 0x1F))
            as u16
    }

    pub fn rows(self) -> u32 {
        self.0[0] >> 24
    }
    pub fn brightness(self) -> i32 {
        self.0[3] as i32
    }

    pub fn rgb565(self, rgb: [u8; 3], source_index: u8, a: u8) -> u16 {
        let n = self.rows();
        assert!(n != 0, "precomposed RGBA has no native palette");
        if source_index == 0 && self.0[1] & (1 << 30) == 0 {
            return 0;
        }
        let row = native_row(self.brightness(), a, n);
        let mask = self.0[1] >> 31 != 0 && (240..=254).contains(&source_index);
        let scale = if mask {
            let d = (n * 30 / 200).saturating_sub(1).min((n - 1) / 2);
            [if n > 1 && row <= d {
                row * 65536 / d
            } else {
                65536
            }; 3]
        } else {
            [self.0[0], self.0[1], self.0[2]].map(|s| {
                let base = s & 0x3ffff;
                if n == 1 {
                    base
                } else {
                    base * 2 * row / (n - 1)
                }
            })
        };
        let lit: [u32; 3] = std::array::from_fn(|i| {
            if self.0[1] & (1 << 30) != 0 {
                ((u32::from(rgb[i]) * scale[i]) >> 16).min(255)
            } else {
                ((u32::from(rgb[i]) * (scale[i] >> 4)) >> 12).min(255)
            }
        });
        let word = (((lit[0] >> 3) << 11) | ((lit[1] >> 2) << 5) | (lit[2] >> 3)) as u16;
        // A blitter never draws index 0, so no word reaches it.
        if source_index == 0 {
            word
        } else {
            word | self.colour_word()
        }
    }
}

/// Exact reduction of the 53-bit/chop x87 expression on the clamped domain
/// 0..2000. Binary64 0.065536 is slightly below nominal: neutral is 65535.
/// The original-byte oracle covers all 2001 inputs.
pub fn native_scale16(light_milli: i32) -> u32 {
    let light = light_milli.clamp(0, 2000) as u32;
    (light * 65536).saturating_sub(1) / 1000
}

/// 0x00420140 table and 0x00493DF0/0x00494B60 active selectors.
pub fn native_row(brightness: i32, a: u8, rows: u32) -> u32 {
    let q = ((i64::from(brightness.max(0)) * 261) >> 11).min(254) as u32;
    (u32::from(a) * q * (rows - 1) / 32258).min(rows - 1)
}

/// One shared shader implementation and one existing presentation-profile
/// owner. wgpu27 sRGB texture reads decode RGB; framebuffer writes encode it.
/// https://docs.rs/wgpu/27.0.1/wgpu/enum.TextureFormat.html
pub fn shader_source(body: &str) -> String {
    let profile = super::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION;
    let five = retail_low_bits(&profile.five_bit);
    let six = retail_low_bits(&profile.six_bit);
    format!(
        "const RETAIL_FIVE_LOW: u32 = {}u;\n\
         const RETAIL_SIX_LOW: vec2u = vec2u({}u, {}u);\n{}\n{}",
        five as u32,
        six as u32,
        (six >> 32) as u32,
        include_str!("palette_light.wgsl"),
        body
    )
}

/// The presented bytes of an RGB565 channel as the shader computes them: each
/// is `round(i * 255 / max)`, less one where its bit here is set. A table
/// indexed per pixel cost an Adreno 540 most of a frame: the driver copies a
/// constant array into each invocation's scratch memory to index it (a
/// 1440x720 battlefield's moving terrain layer took 52 ms of GPU time; with
/// the arithmetic a pan holds 60 fps). The retail codebooks are a step of -1
/// off the rounding at five entries, which the bits carry.
fn retail_low_bits(bytes: &[u8]) -> u64 {
    let max = bytes.len() as u32 - 1;
    let mut bits = 0;
    for (i, &byte) in bytes.iter().enumerate() {
        let rounded = (i as u32 * 255 + max / 2) / max;
        if u32::from(byte) + 1 == rounded {
            bits |= 1 << i;
        } else {
            assert_eq!(
                u32::from(byte),
                rounded,
                "a retail channel byte off its rounding"
            );
        }
    }
    bits
}

#[cfg(test)]
pub struct NativePaletteFixture {
    pub rows: u32,
    pub rgb: [i32; 3],
    pub house: bool,
    pub plain: bool,
    pub bytes: &'static [u8],
}

#[cfg(test)]
pub fn native_fixtures() -> [NativePaletteFixture; 9] {
    macro_rules! fixture {
        ($n:expr, $rgb:expr, $house:expr, $file:literal) => {
            NativePaletteFixture {
                rows: $n,
                rgb: $rgb,
                house: $house,
                plain: false,
                bytes: crate::test_fixture::bytes(concat!("tools/palette_oracle/fixtures/", $file)),
            }
        };
    }
    [
        fixture!(1, [1000; 3], true, "palette-1-1000-1000-1000-mmx-house.bin"),
        fixture!(53, [1000; 3], false, "palette-53-1000-1000-1000-mmx.bin"),
        fixture!(53, [992, 768, 512], false, "palette-53-992-768-512-mmx.bin"),
        fixture!(27, [512, 640, 768], false, "palette-27-512-640-768-mmx.bin"),
        fixture!(53, [2000, 1, 1999], false, "palette-53-2000-1-1999-mmx.bin"),
        fixture!(
            53,
            [1000; 3],
            true,
            "palette-53-1000-1000-1000-mmx-house.bin"
        ),
        fixture!(
            53,
            [992, 768, 512],
            true,
            "palette-53-992-768-512-mmx-house.bin"
        ),
        NativePaletteFixture {
            rows: 1,
            rgb: [1000; 3],
            house: false,
            plain: true,
            bytes: crate::test_fixture::bytes("tools/palette_oracle/fixtures/palette-1-plain.bin"),
        },
        NativePaletteFixture {
            rows: 53,
            rgb: [1000; 3],
            house: false,
            plain: true,
            bytes: crate::test_fixture::bytes("tools/palette_oracle/fixtures/palette-53-plain.bin"),
        },
    ]
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn the_shaders_channel_bytes_are_the_retail_codebook() {
        // `retail_byte5`/`retail_byte6` in palette_light.wgsl.
        let profile = crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION;
        for bytes in [&profile.five_bit[..], &profile.six_bit[..]] {
            let max = bytes.len() as u32 - 1;
            let low = retail_low_bits(bytes);
            for (i, &byte) in bytes.iter().enumerate() {
                let computed = (i as u32 * 255 + max / 2) / max - ((low >> i) & 1) as u32;
                assert_eq!(computed, u32::from(byte), "entry {i} of {}", bytes.len());
            }
        }
        let source = shader_source("");
        assert!(!source.contains("array<f32"), "no table to index per pixel");
        naga::front::wgsl::parse_str(&source).expect("palette_light.wgsl parses");
    }

    #[test]
    fn retail_house_colors_match_original_normal_and_campaign_initialization() {
        use crate::rules::house_colors::{HouseColorIndex, NO_REMAP};
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
            return;
        };
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/procedural_drawing_oracle/house_color.json",
        ))
        .unwrap();
        assert_eq!(native["constructor_palette_index"], 16);
        let colors = native["colors"].as_array().unwrap();
        assert_eq!(colors.len(), 21);
        // VERA's built-in extra lobby colours follow the rules' own entries.
        assert_eq!(
            rules.color_schemes.len(),
            colors.len() + crate::rules::skirmish_colors::MAX_EXTRA_COLORS
        );
        for (index, row) in colors.iter().enumerate() {
            let scheme = &rules.color_schemes[index];
            assert_eq!(scheme.name, row["name"].as_str().unwrap());
            assert_eq!(serde_json::json!(scheme.hsv), row["hsv"], "{}", scheme.name);
            let index = HouseColorIndex(index as u8);
            let ramp: Vec<_> = rules
                .house_color_ramps
                .ramp(index)
                .iter()
                .map(|color| [color.r, color.g, color.b])
                .collect();
            assert_eq!(serde_json::json!(ramp), row["ramp_rgb"], "{}", scheme.name);
            let rgb = serde_json::json!(house_color_rgb(&rules.house_color_ramps, index));
            let laser_rgb = serde_json::json!(house_laser_rgb(&rules.house_color_ramps, index));
            for mode in ["scalar", "cmov", "mmx"] {
                assert_eq!(rgb, row["modes"][mode]["rgb"], "{} {mode}", scheme.name);
                assert_eq!(
                    rgb, row["modes"][mode]["campaign_rgb"],
                    "{} {mode}",
                    scheme.name
                );
                assert_eq!(
                    laser_rgb, row["modes"][mode]["laser_rgb"],
                    "{} {mode}",
                    scheme.name
                );
                assert_eq!(
                    laser_rgb, row["modes"][mode]["campaign_laser_rgb"],
                    "{} {mode}",
                    scheme.name
                );
            }
        }
        assert_eq!(
            serde_json::json!(house_color_rgb(&rules.house_color_ramps, NO_REMAP)),
            colors[crate::rules::house_colors::DEFAULT_SCHEME_ENTRY]["modes"]["scalar"]["rgb"]
        );
        // The negative-index control supplies a synthetic lookup table. It
        // establishes registry index5 (N53 variant of physical entry2), not
        // the RGB of the stock LightGrey table checked above.
        assert_eq!(native["negative_scheme"]["normal"]["scheme_index"], 5);
        assert_eq!(native["negative_scheme"]["campaign"]["scheme_index"], 5);
    }

    #[test]
    fn house_laser_normalization_matches_every_original_rgb565_input() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/procedural_drawing_oracle/house_color.json",
        ))
        .unwrap();
        let domain = &native["laser_rgb565_domain"];
        assert_eq!(domain["count"], 65536);
        assert_eq!(domain["bytes_per_result"], 3);
        let hex = domain["rgb_hex"].as_str().unwrap();
        assert_eq!(hex.len(), 65536 * 6);
        for (word, bytes) in hex.as_bytes().as_chunks::<6>().0.iter().enumerate() {
            let expected: [u8; 3] = std::array::from_fn(|channel| {
                u8::from_str_radix(
                    std::str::from_utf8(&bytes[channel * 2..channel * 2 + 2]).unwrap(),
                    16,
                )
                .unwrap()
            });
            let rgb = crate::render::native_surface_format::RGB565.unpack_rgb8(word as u16);
            assert_eq!(
                normalized_house_laser_rgb(rgb),
                expected,
                "RGB565 {word:04X}"
            );
        }
    }

    #[test]
    fn all_clamped_base_scales_match_original_x87_bytes() {
        let golden =
            crate::test_fixture::bytes("tools/palette_oracle/fixtures/base-scales-0-2000.bin");
        for (light, value) in golden.as_chunks::<4>().0.iter().enumerate() {
            assert_eq!(
                native_scale16(light as i32),
                u32::from_le_bytes(*value),
                "light={light}"
            );
        }
    }

    #[test]
    fn brightness_a_row_selection_matches_original_generated_luts() {
        for (n, bytes) in [
            (
                27,
                crate::test_fixture::bytes("tools/palette_oracle/fixtures/intensity-27.bin"),
            ),
            (
                53,
                crate::test_fixture::bytes("tools/palette_oracle/fixtures/intensity-53.bin"),
            ),
        ] {
            for b in -1i32..=2000 {
                let q = ((b.max(0) * 261) >> 11).min(254) as usize;
                for a in 0..=255u8 {
                    let offset = (usize::from(a) * 256 + q) * 2;
                    let native = u16::from_le_bytes([bytes[offset], bytes[offset + 1]]) >> 8;
                    assert_eq!(
                        native_row(b, a, n),
                        u32::from(native),
                        "n={n}, b={b}, A={a}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_entry_in_original_palette_tables_matches() {
        for fixture in native_fixtures() {
            for row in 0..fixture.rows {
                let b = (0..=2000)
                    .find(|b| native_row(*b, 127, fixture.rows) == row)
                    .unwrap();
                let light = if fixture.plain {
                    PaletteLight::plain(fixture.rows, b)
                } else {
                    PaletteLight::new(fixture.rgb, fixture.rows, b, fixture.house)
                };
                for index in 0..=255u8 {
                    let rgb = [index, index.wrapping_mul(73), 255 - index];
                    let offset = (row as usize * 256 + usize::from(index)) * 2;
                    let native =
                        u16::from_le_bytes([fixture.bytes[offset], fixture.bytes[offset + 1]]);
                    assert_eq!(
                        light.rgb565(rgb, index, 127),
                        native,
                        "rgb={:?}, n={}, house={}, row={row}, index={index}",
                        fixture.rgb,
                        fixture.rows,
                        fixture.house
                    );
                }
            }
        }
    }

    #[test]
    fn smooth_metadata_round_trips_without_disturbing_classic_fields() {
        let base = PaletteLight::color_scheme([850, 920, 1000], 640).with_colour_word(0xF81F);
        assert!(!base.is_smooth());
        assert_eq!(base.smooth_lift_px(), 0);
        assert_eq!(base.smooth_mode(), 0);

        for (lift, expected_lift) in [
            (0, 0),
            (15, 15),
            (60, 60),
            (-15, -15),
            (-4096, -4096),
            (4095, 4095),
            (-9999, -4096),
            (9999, 4095),
        ] {
            for mode in 0..=3 {
                let tagged = base.with_smooth(lift, mode);
                assert!(tagged.is_smooth());
                assert_eq!(tagged.smooth_lift_px(), expected_lift);
                assert_eq!(tagged.smooth_mode(), mode);
                assert_eq!(tagged.rows(), base.rows());
                assert_eq!(tagged.brightness(), base.brightness());
                assert_eq!(tagged.colour_word(), base.colour_word());
                assert_eq!(tagged.0[0] & 0x3FFFF, base.0[0] & 0x3FFFF);
                assert_eq!(tagged.0[1] & 0x3FFFF, base.0[1] & 0x3FFFF);
                assert_eq!(tagged.0[2] & 0x3FFFF, base.0[2] & 0x3FFFF);
                assert_eq!(tagged.0[1] >> 30, base.0[1] >> 30);
                assert_eq!(tagged.without_smooth(), base);
            }
        }

        // Plain and cell constructors keep smooth metadata cleared by default.
        assert!(!PaletteLight::plain(53, 1000).is_smooth());
        assert!(!PaletteLight::new([1000; 3], 27, 750, false).is_smooth());
    }

    #[test]
    fn fast_srgb_decode_polynomial_tracks_iec_srgb_across_all_bytes() {
        use crate::render::atlas_mips::{linear_to_srgb_u8, srgb_decode_channel};

        let wgsl = include_str!("palette_light.wgsl");
        const COEFF_STRS: [&str; 4] = ["0.050005662", "0.4559552", "0.694116209", "0.200077071"];
        for coeff in COEFF_STRS {
            assert!(
                wgsl.contains(coeff),
                "palette_light.wgsl srgb_decode_fast must retain coefficient {coeff}"
            );
        }
        let [c1, c2, c3, c4]: [f32; 4] = COEFF_STRS.map(|s| s.parse::<f32>().unwrap());
        let fast = |c: f32| c * (c1 + c * (c2 + c * (c3 - c4 * c)));

        assert_eq!(fast(0.0), 0.0);
        assert!((fast(1.0) - 1.0).abs() < 1e-6);

        let mut prev = -1.0_f32;
        for step in 0..=1000 {
            let x = step as f32 / 1000.0;
            let y = fast(x);
            assert!(y >= 0.0 && y <= 1.0 + 1e-6, "range at x={x}: {y}");
            assert!(y >= prev, "monotonicity broken at x={x}: {y} < {prev}");
            prev = y;
        }

        let mut max_dec_err = 0.0_f32;
        for byte in 0..=255u8 {
            let x = byte as f32 / 255.0;
            let exact = srgb_decode_channel(x);
            let approx = fast(x);
            max_dec_err = max_dec_err.max((exact - approx).abs());
            let roundtrip = linear_to_srgb_u8(approx);
            assert!(
                roundtrip.abs_diff(byte) <= 1,
                "roundtrip byte {byte}: got {roundtrip}"
            );
        }
        assert!(max_dec_err < 0.002, "max decode err {max_dec_err}");

        // 50/50 linear mix of pure black and pure white must land on ~188.
        let mid = linear_to_srgb_u8(0.5 * (fast(0.0) + fast(1.0)));
        assert_eq!(mid, linear_to_srgb_u8(0.5));
    }
}
