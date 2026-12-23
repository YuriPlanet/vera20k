//! Sealed tactical-capture CLI request and checkpoint types.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

pub use crate::app::diagnostics::tactical_capture::profile::CHECKPOINT_RADAR_ONLINE_V2;
use crate::app::diagnostics::tactical_capture::profile::{
    SealedJsonFile, TacticalCaptureContract, TacticalCaptureProfile, validate_new_output_directory,
};
use crate::app::diagnostics::tactical_capture::session::MapCaptureProfile;
use crate::skirmish_launch::SkirmishLaunchSession;

pub const TACTICAL_CAPTURE_FLAG: &str = "--tactical-capture";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TacticalCaptureCheckpoint {
    RadarOnlineV2,
    MapObserveV1,
}

impl TacticalCaptureCheckpoint {
    pub fn parse(value: &str) -> Result<Self> {
        match value {
            CHECKPOINT_RADAR_ONLINE_V2 => Ok(Self::RadarOnlineV2),
            "map-observe-v1" => Ok(Self::MapObserveV1),
            _ => bail!("unsupported tactical-capture checkpoint {value:?}"),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::RadarOnlineV2 => CHECKPOINT_RADAR_ONLINE_V2,
            Self::MapObserveV1 => "map-observe-v1",
        }
    }
}

#[derive(Debug, Clone)]
enum CaptureProfile {
    Radar(Box<SealedJsonFile<TacticalCaptureProfile>>),
    Map(Box<SealedJsonFile<MapCaptureProfile>>),
}

#[derive(Debug, Clone)]
pub struct TacticalCaptureRequest {
    checkpoint: TacticalCaptureCheckpoint,
    profile: CaptureProfile,
    contract: SealedJsonFile<TacticalCaptureContract>,
    output_dir: PathBuf,
    /// `--ares`: the Ares setting this start uses, as a `-SPAWN` launch's
    /// `[Settings] Ares=` gives one; a capture reads no VERA.INI.
    ares: Option<crate::util::ares_launch::AresSetting>,
    /// `--phobos`: the Phobos setting this start uses, as a `-SPAWN` launch's
    /// `[Settings] Phobos=` gives one; a capture reads no VERA.INI.
    phobos: Option<crate::util::phobos_launch::PhobosSetting>,
}

impl TacticalCaptureRequest {
    pub fn parse_args(args: Vec<OsString>) -> Result<Self> {
        let mut args = args.into_iter();
        let first = args.next().context("missing tactical-capture flag")?;
        ensure!(
            first == TACTICAL_CAPTURE_FLAG,
            "internal tactical dispatch mismatch"
        );
        let checkpoint_text = next_utf8(&mut args, "checkpoint after --tactical-capture")?;
        let checkpoint = TacticalCaptureCheckpoint::parse(&checkpoint_text)?;
        let mut profile_path = None;
        let mut contract_path = None;
        let mut output_dir = None;
        let mut ares = None;
        let mut phobos = None;

        while let Some(flag) = args.next() {
            let flag = flag
                .into_string()
                .map_err(|_| anyhow::anyhow!("tactical-capture option name is not valid UTF-8"))?;
            match flag.as_str() {
                "--profile" => set_once(
                    &mut profile_path,
                    PathBuf::from(
                        args.next()
                            .ok_or_else(|| anyhow::anyhow!("missing value after --profile"))?,
                    ),
                    "--profile",
                )?,
                "--contract" => set_once(
                    &mut contract_path,
                    PathBuf::from(
                        args.next()
                            .ok_or_else(|| anyhow::anyhow!("missing value after --contract"))?,
                    ),
                    "--contract",
                )?,
                "--output" => set_once(
                    &mut output_dir,
                    PathBuf::from(
                        args.next()
                            .ok_or_else(|| anyhow::anyhow!("missing value after --output"))?,
                    ),
                    "--output",
                )?,
                "--ares" => set_once(
                    &mut ares,
                    crate::util::ares_launch::AresSetting::parse(&next_utf8(
                        &mut args,
                        "value after --ares",
                    )?)
                    .context("\"--ares\" needs Auto, On or Off")?,
                    "--ares",
                )?,
                "--phobos" => set_once(
                    &mut phobos,
                    crate::util::phobos_launch::PhobosSetting::parse(&next_utf8(
                        &mut args,
                        "value after --phobos",
                    )?)
                    .context("\"--phobos\" needs Auto, On or Off")?,
                    "--phobos",
                )?,
                _ => bail!("unknown tactical-capture option {flag:?}"),
            }
        }

        let profile_path = profile_path.context("missing required --profile")?;
        let contract_path = contract_path.context("missing required --contract")?;
        let output_dir = output_dir.context("missing required --output")?;
        let profile = match checkpoint {
            TacticalCaptureCheckpoint::RadarOnlineV2 => {
                let profile = TacticalCaptureProfile::load_strict(&profile_path)?;
                ensure!(
                    profile.value.checkpoint == checkpoint.as_str(),
                    "profile checkpoint differs"
                );
                CaptureProfile::Radar(Box::new(profile))
            }
            TacticalCaptureCheckpoint::MapObserveV1 => {
                CaptureProfile::Map(Box::new(MapCaptureProfile::load(&profile_path)?))
            }
        };
        let contract = TacticalCaptureContract::load_external(&contract_path)?;
        if let CaptureProfile::Radar(profile) = &profile {
            ensure!(
                profile.value.budgets.absolute_timeout_max_seconds
                    == contract.value.absolute_max_child_timeout_seconds,
                "profile and contract absolute timeout maxima differ"
            );
        }
        validate_new_output_directory(&output_dir)?;

        Ok(Self {
            checkpoint,
            profile,
            contract,
            output_dir,
            ares,
            phobos,
        })
    }

    pub fn checkpoint(&self) -> TacticalCaptureCheckpoint {
        self.checkpoint
    }

    pub fn ares_setting(&self) -> Option<crate::util::ares_launch::AresSetting> {
        self.ares
    }

    pub fn phobos_setting(&self) -> Option<crate::util::phobos_launch::PhobosSetting> {
        self.phobos
    }

    pub fn is_radar_profile(&self) -> bool {
        matches!(self.profile, CaptureProfile::Radar(_))
    }

    pub fn map_ticks(&self) -> Option<u32> {
        self.map_profile().map(|profile| profile.value.ticks)
    }

    pub(crate) fn profile(&self) -> Result<&TacticalCaptureProfile> {
        Ok(&self.sealed_profile()?.value)
    }

    pub(crate) fn sealed_profile(&self) -> Result<&SealedJsonFile<TacticalCaptureProfile>> {
        match &self.profile {
            CaptureProfile::Radar(profile) => Ok(profile),
            CaptureProfile::Map(_) => bail!("radar profile requested for map observation"),
        }
    }

    pub(crate) fn map_profile(&self) -> Option<&SealedJsonFile<MapCaptureProfile>> {
        match &self.profile {
            CaptureProfile::Map(profile) => Some(profile),
            CaptureProfile::Radar(_) => None,
        }
    }

    pub fn seed(&self) -> u32 {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.launch.seed,
            CaptureProfile::Map(p) => p.value.seed,
        }
    }

    pub fn child_timeout_seconds(&self) -> u32 {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.budgets.child_timeout_seconds,
            CaptureProfile::Map(p) => p.value.timeout_seconds,
        }
    }

    pub fn post_l0_timeout_seconds(&self) -> u32 {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.budgets.post_l0_timeout_seconds,
            CaptureProfile::Map(p) => p.value.timeout_seconds,
        }
    }

    pub(crate) fn sealed_contract(&self) -> &SealedJsonFile<TacticalCaptureContract> {
        &self.contract
    }

    pub fn output_dir(&self) -> &Path {
        &self.output_dir
    }

    pub fn width(&self) -> u32 {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.capture.output_width,
            CaptureProfile::Map(p) => p.value.width,
        }
    }

    pub fn height(&self) -> u32 {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.capture.output_height,
            CaptureProfile::Map(p) => p.value.height,
        }
    }

    pub fn launch_session(&self) -> SkirmishLaunchSession {
        match &self.profile {
            CaptureProfile::Radar(p) => p.value.launch_session(),
            CaptureProfile::Map(p) => p.value.launch.clone(),
        }
    }

    pub fn validate_runtime_environment(&self) -> Result<()> {
        self.contract.value.validate_environment()?;
        crate::util::config::GameConfig::validate_capture_profile()
    }
}

fn next_utf8<I>(args: &mut I, what: &str) -> Result<String>
where
    I: Iterator<Item = OsString>,
{
    args.next()
        .ok_or_else(|| anyhow::anyhow!("missing {what}"))?
        .into_string()
        .map_err(|_| anyhow::anyhow!("{what} is not valid UTF-8"))
}

fn set_once<T>(slot: &mut Option<T>, value: T, flag: &str) -> Result<()> {
    ensure!(slot.is_none(), "duplicate tactical-capture option {flag}");
    *slot = Some(value);
    Ok(())
}
