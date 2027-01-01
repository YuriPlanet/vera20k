//! Which part of a map load failed. The lobby hears no more than this of an
//! online match that did not load here (`outcome.failure`,
//! docs/en/lobby-protocol.md); the player reads the error itself.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LoadPart {
    /// The game's or the mod's archives.
    Assets,
    Rules,
    Map,
    /// The match's own pictures.
    Graphics,
    Sidebar,
    /// The loading screen.
    Screen,
    /// The connection to the relay, or between the players' games.
    Network,
    /// Nothing on this side: another player gave the start up. The relay
    /// uses the same word for a start that it calls off.
    Players,
}

impl LoadPart {
    #[cfg(all(test, tests_app))]
    pub(crate) const ALL: [Self; 8] = [
        Self::Assets,
        Self::Rules,
        Self::Map,
        Self::Graphics,
        Self::Sidebar,
        Self::Screen,
        Self::Network,
        Self::Players,
    ];

    /// `error` as a failure of this part, unless a step within already named
    /// another.
    pub(crate) fn failed(self, error: impl Into<anyhow::Error>) -> anyhow::Error {
        let error = error.into();
        if error.is::<Failed>() {
            return error;
        }
        Failed { part: self, error }.into()
    }

    fn code(self) -> &'static str {
        match self {
            Self::Assets => "load_assets",
            Self::Rules => "load_rules",
            Self::Map => "load_map",
            Self::Graphics => "load_graphics",
            Self::Sidebar => "load_sidebar",
            Self::Screen => "load_screen",
            Self::Network => "load_network",
            Self::Players => "start_cancelled",
        }
    }
}

/// The part that `error` is from, where a step named one.
pub(crate) fn failed_part(error: &anyhow::Error) -> Option<LoadPart> {
    error.downcast_ref::<Failed>().map(|failed| failed.part)
}

/// The code of that part.
pub(crate) fn failure_code(error: &anyhow::Error) -> Option<&'static str> {
    failed_part(error).map(LoadPart::code)
}

/// An error and the part it is from. It reads as the error alone does.
#[derive(Debug)]
struct Failed {
    part: LoadPart,
    error: anyhow::Error,
}

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for Failed {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.error.source()
    }
}

pub(crate) trait InPart<T> {
    /// A failure here is one of `part` ([`LoadPart::failed`]).
    fn in_part(self, part: LoadPart) -> anyhow::Result<T>;
}

impl<T, E: Into<anyhow::Error>> InPart<T> for Result<T, E> {
    fn in_part(self, part: LoadPart) -> anyhow::Result<T> {
        self.map_err(|error| part.failed(error))
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use anyhow::Context;

    fn failed(part: LoadPart) -> anyhow::Error {
        let missing = std::io::Error::other("no such file");
        let result: anyhow::Result<()> = Err(missing).context("cannot read the map");
        result.in_part(part).unwrap_err()
    }

    #[test]
    fn a_failure_names_its_part_and_reads_as_before() {
        let error = failed(LoadPart::Map);
        assert_eq!(failure_code(&error), Some("load_map"));
        assert_eq!(format!("{error}"), "cannot read the map");
        assert_eq!(format!("{error:#}"), "cannot read the map: no such file");
        assert_eq!(failure_code(&anyhow::anyhow!("anything")), None);
    }

    #[test]
    fn the_step_that_failed_names_the_part() {
        let rules: anyhow::Result<()> = Err(failed(LoadPart::Rules));
        let preparing = rules
            .context("preparing the scenario")
            .in_part(LoadPart::Map)
            .unwrap_err();
        assert_eq!(failure_code(&preparing), Some("load_rules"));
        assert_eq!(
            format!("{preparing:#}"),
            "preparing the scenario: cannot read the map: no such file"
        );
    }
}
