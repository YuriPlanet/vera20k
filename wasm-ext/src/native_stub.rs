//! The module runtime when this build has no WebAssembly engine (`engine` off).
//!
//! The client's types still exist, so every caller compiles; a module load
//! fails with one plain message instead. Only the Android map-picture helper
//! builds this way: it draws a picture and never runs a module.

use crate::host::Ctx;
use crate::module::{Arg, Runtime, TrapKind, World};

/// A module that was never instantiated.
pub struct Embedded {
    ctx: Ctx,
}

/// What a module load says without an engine.
const NO_ENGINE: &str = "this build has no WebAssembly engine";

impl Runtime for Embedded {
    fn instantiate(_bytes: &[u8], ctx: Ctx, _world: World) -> Result<Self, String> {
        let _ = ctx;
        Err(NO_ENGINE.to_owned())
    }

    fn with_ctx<T>(&mut self, f: impl FnOnce(&mut Ctx) -> T) -> T {
        f(&mut self.ctx)
    }

    fn call(&mut self, _name: &str, _args: &[Arg]) -> Result<(), TrapKind> {
        Err(TrapKind::Other)
    }

    fn memory_len(&self) -> usize {
        0
    }

    fn read_memory(&self, _offset: usize, _buf: &mut [u8]) -> bool {
        false
    }

    fn write_memory(&mut self, _offset: usize, _bytes: &[u8]) -> bool {
        false
    }

    fn grow(&mut self, _pages: u64) -> Result<(), String> {
        Err(NO_ENGINE.to_owned())
    }

    fn global(&mut self, _name: &str) -> u64 {
        0
    }

    fn set_global(&mut self, _name: &str, _bits: u64) -> Result<(), String> {
        Err(NO_ENGINE.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::sections::Sections;

    /// Without an engine the runtime still exists, and its one honest answer is
    /// that no module can be loaded: the helper that builds this way never
    /// runs one.
    #[test]
    fn instantiate_without_an_engine_says_so() {
        let empty = wat::parse_str("(module)").expect("a valid empty module");
        let ctx = Ctx::new(Arc::new(Sections::read(&empty).expect("no sections")));
        let Err(error) = Embedded::instantiate(&[], ctx, World::Sim) else {
            panic!("a build without an engine must not load a module");
        };
        assert!(error.contains("no WebAssembly engine"), "{error}");
    }
}
