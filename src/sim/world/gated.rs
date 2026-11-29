//! The world's fields that only some builds keep, as types every build has:
//! the field's own type where its build keeps it and `()` elsewhere. A
//! function that takes one keeps one signature in every build; the code
//! that reads or writes it stays behind the same `cfg`, and a build without
//! it carries an empty field.

/// The opt-in trainer's state.
#[cfg(feature = "debug-tools")]
pub(crate) type DebugTools = crate::sim::cheats::DebugToolsState;
#[cfg(not(feature = "debug-tools"))]
pub(crate) type DebugTools = ();

/// The warhead Phobos is reflecting right now.
#[cfg(feature = "phobos")]
pub(crate) type ReflectedWarhead = Option<crate::sim::intern::InternedId>;
#[cfg(not(feature = "phobos"))]
pub(crate) type ReflectedWarhead = ();

/// The lifecycle order tests record.
#[cfg(any(test, feature = "test-support"))]
pub(crate) type LifecycleTestEvents = Vec<super::LifecycleTestEvent>;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) type LifecycleTestEvents = ();

/// The damage receiver tests' fixture policy.
#[cfg(test)]
pub(crate) type ReceiverFixture = Option<crate::sim::combat::receiver_fixture::FixturePolicy>;
#[cfg(not(test))]
pub(crate) type ReceiverFixture = ();

/// The master-frame steps tests record.
#[cfg(any(test, feature = "test-support"))]
pub(crate) type FrameStepTrace = Vec<super::master_frame::FrameStep>;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) type FrameStepTrace = ();

/// The House AI activation order tests record.
#[cfg(any(test, feature = "test-support"))]
pub(crate) type HouseAiActivationOrderTestTrace = Vec<super::HouseAiActivationOrderTestEvent>;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) type HouseAiActivationOrderTestTrace = ();

/// Phobos's per-warhead animation counters.
#[cfg(feature = "phobos")]
pub(crate) type WarheadAnimRuntime = crate::sim::warhead_anim::WarheadAnimRuntime;
#[cfg(not(feature = "phobos"))]
pub(crate) type WarheadAnimRuntime = ();

/// The refinery unload gates tests record.
#[cfg(any(test, feature = "test-support"))]
pub(crate) type BaleEvents = Vec<crate::sim::components::BaleDepositEvent>;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) type BaleEvents = ();

/// The bunker wall rises and falls tests record.
#[cfg(any(test, feature = "test-support"))]
pub(crate) type BunkerWallEvents = Vec<crate::sim::components::BunkerWallAnimEvent>;
#[cfg(not(any(test, feature = "test-support")))]
pub(crate) type BunkerWallEvents = ();

/// Phobos's limbo delivery bookkeeping.
#[cfg(feature = "phobos")]
pub(crate) type PhobosLimboControl = crate::sim::house_tracking::PhobosLimboControl;
#[cfg(not(feature = "phobos"))]
pub(crate) type PhobosLimboControl = ();
