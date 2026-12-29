//! The CnCNet Yuri's Revenge clients whose recordings VERA knows.
//!
//! A client's `CnCNet-Spawner.dll` carries its own rule changes, and they
//! differ between releases, so a recording is only as good as the client it
//! is matched to. An unknown library is no release: there is no nearest guess.

/// A client release, named by its package version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum CncnetClient {
    V9_5_3,
    V9_5_4,
}

impl CncnetClient {
    pub const ALL: [Self; 2] = [Self::V9_5_3, Self::V9_5_4];

    /// The library whose build tells the releases apart.
    pub const SPAWNER: &str = "CnCNet-Spawner.dll";

    /// The package version, as saves and digests spell the client.
    pub const fn version(self) -> &'static str {
        match self {
            Self::V9_5_3 => "9.5.3",
            Self::V9_5_4 => "9.5.4",
        }
    }

    pub fn from_version(version: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|client| client.version() == version)
    }

    /// `SizeOfImage` and `TimeDateStamp` of the release's [`Self::SPAWNER`],
    /// as the running game lists its modules.
    const fn module(self) -> (u32, u32) {
        match self {
            Self::V9_5_3 => (2_117_632, 1_797_132_344),
            Self::V9_5_4 => (2_260_992, 1_797_969_287),
        }
    }

    /// SHA-1 of the release's [`Self::SPAWNER`] file, in lowercase hex.
    const fn sha1(self) -> &'static str {
        match self {
            Self::V9_5_3 => "5882da0e1cb343af381d3b7df8bd16bd3f514b48",
            Self::V9_5_4 => "fdbb0134f3942021b55953b75044d6a3fde30770",
        }
    }

    pub fn from_module(size: u32, stamp: u32) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|client| client.module() == (size, stamp))
    }

    pub fn from_sha1(sha1: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|client| client.sha1().eq_ignore_ascii_case(sha1))
    }
}
