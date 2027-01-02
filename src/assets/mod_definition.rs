//! VERA's `mod.ini`: display metadata and the files a selected mod loads.
//!
//! This is a VERA UTF-8 manifest, not a gamemd INI. The same bounded reader
//! serves the Mods page, game startup and launch probes on every platform.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing
    )
)]

use std::{path::Path, sync::Arc};

use super::client_install::ClientInstall;

use crate::util::archive_names::ArchiveNames;
use crate::util::ares_launch::AresSetting;
use crate::util::file_system;
use crate::util::ini_roots::{IniProfile, IniRootConfig, IniRoots};
use crate::util::mod_package::ModFolder;

const MANIFEST: &str = "mod.ini";
const FILE_LIMIT: u64 = 64 * 1024;
const TEXT_LIMIT: usize = 300;

/// Optional `[NetTransport]` declaration in `mod.ini`: a self-contained Wasm
/// network transport module (`net.wasm`) run outside the simulation sandbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NetTransportDecl {
    /// Plain basename ending in `.wasm` inside the mod folder.
    pub module: String,
    /// Display name shown in Direct Connect (`Connect using {name}`).
    pub name: String,
    /// Optional ASCII prefix hint for auto-selecting the transport checkbox on paste.
    pub address_prefix: Option<String>,
}

impl NetTransportDecl {
    pub fn validate(&self) -> Result<(), String> {
        let m = self.module.as_str();
        let device = m.split('.').next().unwrap_or_default().trim_end();
        if !m.is_ascii()
            || m.len() > 255
            || m.contains("..")
            || m.bytes().any(|b| b.is_ascii_control())
            || crate::util::ini_roots::validate_basename("[NetTransport]", m, ".wasm").is_err()
            || crate::util::archive_names::reserved_device(device)
            || m.eq_ignore_ascii_case("rules.wasm")
            || m.eq_ignore_ascii_case("ui.wasm")
        {
            return Err(format!(
                "[NetTransport] Module must be a separate, plain .wasm filename, found {m:?}"
            ));
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 32 || self.name.chars().any(char::is_control) {
            return Err(format!(
                "[NetTransport] Name must be 1..=32 characters, found {name:?}"
            ));
        }
        if let Some(prefix) = &self.address_prefix {
            if prefix.is_empty()
                || !prefix.is_ascii()
                || prefix.len() > 16
                || prefix.bytes().any(|b| b.is_ascii_control())
            {
                return Err(format!(
                    "[NetTransport] AddressPrefix must be 1..=16 ASCII characters, found {prefix:?}"
                ));
            }
        }
        Ok(())
    }
}

/// The launch's resource choices. Retained by the process asset owner after
/// selection, so recovery does not read a changed manifest.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResourceConfig {
    pub ini: IniRootConfig,
    pub archives: ArchiveNames,
    pub requires_ares: bool,
    pub requires_kratos: bool,
    pub requires_phobos: bool,
    /// Optional pluggable Wasm network transport declared by the active mod.
    pub net_transport: Option<NetTransportDecl>,
    /// The existing launcher catalog of an imported client folder, shared
    /// with the provider and retained if its archive stack is recovered.
    pub client_install: Option<Arc<ClientInstall>>,
    /// The selected files, kept alive if this launch assembled package parts.
    pub mod_folder: Option<ModFolder>,
}

impl ResourceConfig {
    pub fn from_ini(ini: IniRootConfig) -> Self {
        Self {
            ini,
            ..Self::default()
        }
    }

    /// A mod's requirement belongs to this launch, never to the saved player
    /// setting. Explicit Off refuses the mod rather than misreading its rules.
    /// A mod that declares `[Extensions] Kratos=yes` plays with Kratos on for
    /// this launch. An explicit Off refuses it, as it refuses an Ares mod.
    pub fn effective_kratos(
        &self,
        setting: crate::util::kratos_launch::KratosSetting,
    ) -> Result<crate::util::kratos_launch::KratosSetting, String> {
        use crate::util::kratos_launch::KratosSetting;
        match (self.requires_kratos, setting) {
            (true, KratosSetting::Off) => Err(
                "This mod requires Kratos. Set Kratos to Auto or On in Options, restart, and choose the mod again."
                    .into(),
            ),
            (true, KratosSetting::Auto) => Ok(KratosSetting::On),
            _ => Ok(setting),
        }
    }

    /// A mod that declares `[Extensions] Phobos=yes` plays with Phobos on for
    /// this launch. An explicit Off refuses it, as it refuses an Ares or
    /// Kratos mod.
    pub fn effective_phobos(
        &self,
        setting: crate::util::phobos_launch::PhobosSetting,
    ) -> Result<crate::util::phobos_launch::PhobosSetting, String> {
        use crate::util::phobos_launch::PhobosSetting;
        match (self.requires_phobos, setting) {
            (true, PhobosSetting::Off) => Err(
                "This mod requires Phobos. Set Phobos to Auto or On in Options, restart, and choose the mod again."
                    .into(),
            ),
            (true, PhobosSetting::Auto) => Ok(PhobosSetting::On),
            _ => Ok(setting),
        }
    }

    pub fn effective_ares(&self, setting: AresSetting) -> Result<AresSetting, String> {
        match (self.requires_ares, setting) {
            (true, AresSetting::Off) => Err(
                "This mod requires Ares. Set Ares to Auto or On in Options, restart, and choose the mod again."
                    .into(),
            ),
            (true, AresSetting::Auto) => Ok(AresSetting::On),
            _ => Ok(setting),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModDefinition {
    pub name: Option<String>,
    pub version: Option<String>,
    pub author: Option<String>,
    pub about: Option<String>,
    pub terms: Option<String>,
    pub needs: Option<String>,
    /// Optional HUD features for this launch. Player preferences take priority.
    pub unit_command_panel: bool,
    pub radar_coverage: bool,
    files: Option<IniRootConfig>,
    archives: ArchiveNames,
    requires_ares: bool,
    requires_kratos: bool,
    requires_phobos: bool,
    pub net_transport: Option<NetTransportDecl>,
    explicit_loading: bool,
}

impl ModDefinition {
    /// Missing manifests preserve ordinary folder mods. An existing manifest
    /// with invalid loading declarations is refused with its file name.
    pub fn read(dir: &Path) -> Result<Self, String> {
        let Some(path) = crate::util::case_insensitive_path::find(dir, MANIFEST) else {
            return Ok(Self::default());
        };
        let metadata = file_system::metadata(&path)
            .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        if !metadata.is_file() || metadata.len() > FILE_LIMIT {
            return Err(format!(
                "{} must be a file smaller than 64 KiB",
                path.display()
            ));
        }
        let bytes = file_system::read(&path)
            .and_then(|bytes| crate::util::content_crypt::decode(bytes, Some(FILE_LIMIT)))
            .map_err(|error| format!("Cannot read {}: {error}", path.display()))?;
        Self::parse(&String::from_utf8_lossy(&bytes))
            .map_err(|error| format!("{}: {error}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut definition = Self::default();
        let mut net_module: Option<String> = None;
        let mut net_name: Option<String> = None;
        let mut net_prefix: Option<String> = None;
        let mut saw_net_transport = false;
        let mut section = String::new();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let line = line.split(';').next().unwrap_or_default().trim();
            if let Some(header) = line.strip_prefix('[') {
                section = header
                    .strip_suffix(']')
                    .ok_or("A section header must end with ]")?
                    .trim()
                    .to_ascii_lowercase();
                if section == "files" {
                    definition.files.get_or_insert_with(stock_files);
                }
                if section == "nettransport" {
                    saw_net_transport = true;
                }
                definition.explicit_loading |=
                    matches!(section.as_str(), "files" | "archives" | "extensions");
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                if !line.is_empty()
                    && matches!(
                        section.as_str(),
                        "files" | "archives" | "extensions" | "nettransport"
                    )
                {
                    return Err(format!("[{section}] expected Key=value, found {line:?}"));
                }
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = value.trim();
            match section.as_str() {
                "mod" => definition.read_metadata(&key, value),
                "hud" => {
                    let setting = match key.as_str() {
                        "unitcommandpanel" => &mut definition.unit_command_panel,
                        "radarcoverage" => &mut definition.radar_coverage,
                        _ => continue,
                    };
                    *setting = match value.to_ascii_lowercase().as_str() {
                        "yes" | "true" | "on" | "1" => true,
                        "no" | "false" | "off" | "0" => false,
                        _ => return Err(format!("[HUD] {key} must be yes or no")),
                    };
                }
                "files" => {
                    let files = definition.files.get_or_insert_with(stock_files);
                    let slot = match key.as_str() {
                        "rules" => &mut files.rules,
                        "art" => &mut files.art,
                        "ai" => &mut files.ai,
                        "sound" => &mut files.sound,
                        "eva" => &mut files.eva,
                        "theatersuffix" => &mut files.theater_suffix,
                        "theme" => &mut files.theme,
                        "battle" => &mut files.battle,
                        "mission" => &mut files.mission,
                        "mapselect" => &mut files.mapsel,
                        "modes" => &mut files.modes,
                        "mapcatalog" => &mut files.map_catalog,
                        _ => continue,
                    };
                    if value.is_empty() {
                        return Err(format!("[Files] {key} needs a file name"));
                    }
                    *slot = Some(value.to_owned());
                }
                "archives" => {
                    let slot = match key.as_str() {
                        "expansionprefix" => &mut definition.archives.expansion_prefix,
                        "mapprefix" => &mut definition.archives.map_prefix,
                        "multiplayer" => &mut definition.archives.multiplayer,
                        "theme" => &mut definition.archives.theme,
                        "movieprefix" => &mut definition.archives.movie_prefix,
                        _ => continue,
                    };
                    *slot = value.to_owned();
                }
                "extensions" => {
                    let required = match value.to_ascii_lowercase().as_str() {
                        "yes" | "true" | "1" => true,
                        "no" | "false" | "0" => false,
                        _ => return Err(format!("[Extensions] {key} must be yes or no")),
                    };
                    if key == "ares" {
                        definition.requires_ares = required;
                    } else if key == "kratos" {
                        definition.requires_kratos = required;
                    } else if key == "phobos" {
                        definition.requires_phobos = required;
                    } else if required {
                        return Err(format!(
                            "This build does not support required extension '{key}'. Use a compatible build or mod."
                        ));
                    }
                }
                "nettransport" => match key.as_str() {
                    "module" => net_module = Some(value.to_owned()),
                    "name" => net_name = Some(value.to_owned()),
                    "addressprefix" => {
                        net_prefix = (!value.is_empty()).then(|| value.to_owned());
                    }
                    _ => {
                        return Err(format!(
                            "[NetTransport] unknown key '{key}'"
                        ));
                    }
                },
                _ => {}
            }
        }
        if let Some(files) = &definition.files {
            files
                .validate()
                .map_err(|error| format!("[Files]: {error}"))?;
        }
        definition
            .archives
            .validate()
            .map_err(|error| format!("[Archives]: {error}"))?;
        if saw_net_transport {
            let module = net_module
                .ok_or_else(|| "[NetTransport] Module is required".to_owned())?;
            let name = net_name
                .ok_or_else(|| "[NetTransport] Name is required".to_owned())?;
            let decl = NetTransportDecl {
                module,
                name,
                address_prefix: net_prefix,
            };
            decl.validate()?;
            definition.net_transport = Some(decl);
        }
        Ok(definition)
    }

    fn read_metadata(&mut self, key: &str, value: &str) {
        let slot = match key {
            "name" => &mut self.name,
            "version" => &mut self.version,
            "author" => &mut self.author,
            "about" => &mut self.about,
            "terms" => &mut self.terms,
            "needs" => &mut self.needs,
            _ => return,
        };
        let value: String = value.chars().take(TEXT_LIMIT).collect();
        *slot = Some(value)
            .filter(|value| !value.is_empty() && (key == "needs" || !value.contains('\u{fffd}')));
    }

    pub fn title(&self, folder: &str) -> String {
        match (self.name.as_deref().unwrap_or(folder), &self.version) {
            (name, Some(version)) => format!("{name} {version}"),
            (name, None) => name.to_owned(),
        }
    }

    /// A metadata-only manifest inherits the host's existing INI choice.
    /// Declaring [Files] selects its own complete stock-based set instead.
    pub fn resources(&self, base: &IniRootConfig) -> ResourceConfig {
        ResourceConfig {
            ini: self.files.clone().unwrap_or_else(|| base.clone()),
            archives: self.archives.clone(),
            requires_ares: self.requires_ares,
            requires_kratos: self.requires_kratos,
            requires_phobos: self.requires_phobos,
            net_transport: self.net_transport.clone(),
            client_install: None,
            mod_folder: None,
        }
    }

    /// Even an empty loading section is an explicit choice of its defaults.
    pub fn declares_loading(&self) -> bool {
        self.explicit_loading
    }
}

fn stock_files() -> IniRootConfig {
    let stock = IniRoots::default();
    IniRootConfig {
        profile: IniProfile::Custom,
        rules: Some(stock.rules().into()),
        art: Some(stock.art().into()),
        ai: Some(stock.ai().into()),
        ..IniRootConfig::default()
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn hud_defaults_are_independent_of_mod_name_and_loading_sections() {
        let old = ModDefinition::parse("[Mod]\nName=VERA20k Extended\n").unwrap();
        assert!(!old.unit_command_panel && !old.radar_coverage);
        let hud = ModDefinition::parse(
            "[hUd]\nUnitCommandPanel=On ; client only\nRADARCOVERAGE=0\nFutureSetting=auto\n",
        )
        .unwrap();
        assert!(hud.unit_command_panel && !hud.radar_coverage);
        assert!(!hud.declares_loading());
        let radar = ModDefinition::parse("[HUD]\nRadarCoverage=true\n").unwrap();
        assert!(radar.radar_coverage && !radar.unit_command_panel);
        assert!(ModDefinition::parse("[HUD]\nUnitCommandPanel=maybe\n").is_err());
    }

    #[test]
    fn encrypted_manifest_supplies_the_mod_name() {
        use crate::util::content_crypt::testing::{install_xor, seal};
        install_xor();
        let dir = tempfile::tempdir().unwrap();
        let bytes = seal(b"[Mod]\nName=Winter War\n", 8, 7);
        std::fs::write(dir.path().join("mod.ini"), bytes).unwrap();
        let definition = ModDefinition::read(dir.path()).unwrap();
        assert_eq!(definition.name.as_deref(), Some("Winter War"));
    }

    #[test]
    fn unsupported_required_extensions_are_refused() {
        assert!(ModDefinition::parse("[Extensions]\nOtherEngine=yes\n").is_err());
        assert!(ModDefinition::parse("[Extensions]\nOtherEngine=no\n").is_ok());
        let kratos = ModDefinition::parse("[Extensions]\nKratos=yes\n").unwrap();
        assert!(kratos.resources(&IniRootConfig::default()).requires_kratos);
        let phobos = ModDefinition::parse("[Extensions]\nPhobos=yes\n").unwrap();
        let phobos_resources = phobos.resources(&IniRootConfig::default());
        assert!(phobos_resources.requires_phobos);
        assert_eq!(
            phobos_resources
                .effective_phobos(crate::util::phobos_launch::PhobosSetting::Auto)
                .unwrap(),
            crate::util::phobos_launch::PhobosSetting::On
        );
        assert_eq!(
            phobos_resources
                .effective_phobos(crate::util::phobos_launch::PhobosSetting::On)
                .unwrap(),
            crate::util::phobos_launch::PhobosSetting::On
        );
        assert!(
            phobos_resources
                .effective_phobos(crate::util::phobos_launch::PhobosSetting::Off)
                .unwrap_err()
                .contains("requires Phobos")
        );
        let phobos_no = ModDefinition::parse("[Extensions]\nPhobos=no\n").unwrap();
        let phobos_no_resources = phobos_no.resources(&IniRootConfig::default());
        assert!(!phobos_no_resources.requires_phobos);
        assert_eq!(
            phobos_no_resources
                .effective_phobos(crate::util::phobos_launch::PhobosSetting::Off)
                .unwrap(),
            crate::util::phobos_launch::PhobosSetting::Off
        );
        let definition = ModDefinition::parse("[Extensions]\nAres=yes\n").unwrap();
        assert!(
            definition
                .resources(&IniRootConfig::default())
                .requires_ares
        );
    }

    #[test]
    fn net_transport_section_parses_and_validates() {
        let ok = ModDefinition::parse(
            "[Mod]\nName=Tailcat\n[NetTransport]\nModule=net.wasm\nName=Tailcat\nAddressPrefix=tc\n",
        )
        .unwrap();
        let decl = ok.net_transport.as_ref().expect("net_transport");
        assert_eq!(decl.module, "net.wasm");
        assert_eq!(decl.name, "Tailcat");
        assert_eq!(decl.address_prefix.as_deref(), Some("tc"));
        assert!(!ok.declares_loading());

        assert!(ModDefinition::parse("[NetTransport]\nName=Tailcat\n").is_err());
        assert!(ModDefinition::parse("[NetTransport]\nModule=../evil.wasm\nName=Bad\n").is_err());
        assert!(ModDefinition::parse("[NetTransport]\nModule=net.dll\nName=Bad\n").is_err());
        for field in ["Name=Bad\tnetwork", "AddressPrefix=ov\tx"] {
            let ini = format!("[NetTransport]\nModule=custom.wasm\nName=Network mod\n{field}\n");
            assert!(ModDefinition::parse(&ini).is_err(), "{field:?}");
        }
        for file in ["C:net.wasm", "con.wasm", ".wasm", "rules.WASM", "UI.wasm", "x\t.wasm"] {
            let ini = format!("[NetTransport]\nModule={file}\nName=Network mod\n");
            assert!(ModDefinition::parse(&ini).is_err(), "{file:?}");
        }
        assert!(
            ModDefinition::parse("[NetTransport]\nModule=net.wasm\nName=Ok\nExtra=1\n").is_err()
        );
    }
}
