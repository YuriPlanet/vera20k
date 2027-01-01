//! A House's player-facing name and text colour (`Layer::Match`), shared by
//! in-game messages, chat, score rows (`0x005C98FE`), and Diplomacy rows
//! (`0x00658330`): all read the same House UI name `+0x1602A` and colour it
//! through the House's colour scheme.

use crate::app::match_runtime::sim_host::SimHost;
use crate::app::strings::Strings;
use crate::assets::csf_file::CsfFile;
use crate::map::houses::HouseColorMap;
use crate::rules::color_scheme::ColorSchemeEntry;
use crate::sim::house_state::HouseUiName;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

/// What names and colours a House row.
pub struct HouseUiSources<'a> {
    /// The string table a map `UIName=` key resolves through.
    pub csf: Option<&'a CsfFile>,
    /// `TXT_COMPUTER`, already resolved.
    pub computer: &'a str,
    pub schemes: &'a [ColorSchemeEntry],
    pub colors: &'a HouseColorMap,
}

impl<'a> HouseUiSources<'a> {
    /// Build sources from the running match's color map and active rules.
    /// `computer` is the caller's resolved `TXT_COMPUTER`.
    pub fn new(
        colors: &'a HouseColorMap,
        rules: Option<&'a crate::rules::ruleset::RuleSet>,
        csf: Option<&'a CsfFile>,
        computer: &'a str,
    ) -> Self {
        Self {
            csf,
            computer,
            schemes: rules.map_or(&[][..], |rules| rules.color_schemes.as_slice()),
            colors,
        }
    }

    /// The House's UI name (`house+0x1602A`), as the House holds it. The
    /// type's UIName shows its country's display name, else the House name.
    pub fn ui_name(
        &self,
        sim: &Simulation,
        owner: InternedId,
        country: Option<InternedId>,
        country_name: impl Fn(InternedId) -> Option<String>,
    ) -> String {
        let name = sim.houses().get(&owner).map(|house| house.ui_name());
        self.text_of(name, sim, owner, country, country_name)
    }

    /// The text of `name`, one of `owner`'s.
    fn text_of(
        &self,
        name: Option<&HouseUiName>,
        sim: &Simulation,
        owner: InternedId,
        country: Option<InternedId>,
        country_name: impl Fn(InternedId) -> Option<String>,
    ) -> String {
        let type_name = || {
            country
                .and_then(&country_name)
                .unwrap_or_else(|| sim.house_display_name(owner).to_string())
        };
        match name {
            Some(HouseUiName::Handle(handle)) => handle.clone(),
            Some(HouseUiName::Computer) => self.computer.to_string(),
            // Read_Scenario_INI 500CD7..500CEC: LoadString, then 20 chars.
            Some(HouseUiName::Csf(key)) => HouseUiName::bounded(
                &self
                    .csf
                    .map_or_else(|| key.clone(), |csf| csf.text(key).into_owned()),
            ),
            Some(HouseUiName::TypeName) | None => type_name(),
        }
    }

    /// The House's colour scheme (`house+0x16054`) as text RGB.
    pub fn text_rgb(&self, sim: &Simulation, owner: InternedId) -> [u8; 3] {
        let color = self
            .colors
            .get(sim.interner().resolve(owner))
            .copied()
            .unwrap_or(crate::rules::house_colors::NO_REMAP);
        crate::rules::house_colors::house_text_rgb(self.schemes, color)
    }

    /// A named scheme's text RGB, as `ColorScheme::FindIndex` (`0x0068CA50`)
    /// finds it; `None` when `[Colors]` lacks it.
    pub fn named_scheme_rgb(&self, name: &str) -> Option<[u8; 3]> {
        let entry = crate::rules::color_scheme::scheme_entry_by_name(self.schemes, name)?;
        Some(crate::rules::house_colors::house_text_rgb(
            self.schemes,
            crate::rules::house_colors::HouseColorIndex(u8::try_from(entry).ok()?),
        ))
    }
}

/// The running match's UI name for `owner` (House+0x1602A), as every
/// House-named message reads it.
pub fn house_ui_name(
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    owner: InternedId,
) -> Option<String> {
    let sim = &sim_runtime.presentation()?.simulation;
    house_ui_name_from_sim(sim, rules, strings, owner)
}

/// UI name for `owner` directly from a simulation view.
pub fn house_ui_name_from_sim(
    sim: &Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    owner: InternedId,
) -> Option<String> {
    let name = sim.houses().get(&owner)?.ui_name();
    house_name_text(name, sim, rules, strings, owner)
}

/// VERA: the UI name of `owner`'s player, whose House shows as the
/// computer's while it stands in for them ([`crate::sim::stand_in`]).
pub fn player_ui_name(
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    owner: InternedId,
) -> Option<String> {
    let sim = &sim_runtime.presentation()?.simulation;
    let house = sim.houses().get(&owner)?;
    let name = house
        .stand_in()
        .map_or(house.ui_name(), |stand_in| stand_in.player_name());
    house_name_text(name, sim, rules, strings, owner)
}

/// The text of `name`, one of `owner`'s.
fn house_name_text(
    name: &HouseUiName,
    sim: &Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    owner: InternedId,
) -> Option<String> {
    let country = sim.houses().get(&owner)?.country();
    let computer = strings.text("TXT_COMPUTER");
    let empty_colors = HouseColorMap::new();
    Some(
        HouseUiSources::new(&empty_colors, rules, strings.table(), &computer).text_of(
            Some(name),
            sim,
            owner,
            country,
            |country| country_display_name(rules, strings.table(), sim, country),
        ),
    )
}

/// A country's display name: its `UIName=` through the string table, else
/// its plain `Name=`.
pub fn country_display_name(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    csf: Option<&CsfFile>,
    sim: &Simulation,
    country: InternedId,
) -> Option<String> {
    let country = sim.interner().resolve(country);
    let (ui_key, plain) = rules
        .map(|rules| rules.country_display_name_sources(country))
        .unwrap_or((None, None));
    let localized = ui_key
        .zip(csf)
        .map(|(key, csf)| csf.text(key).into_owned())
        .filter(|text| Some(text.as_str()) != ui_key);
    localized.or_else(|| plain.map(str::to_string))
}
