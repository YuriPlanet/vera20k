//! Whether this launch has a physical keyboard, a platform question both the
//! app layer and the shell pages ask.
//!
//! The Switch runtime answers whether the console has a USB or Bluetooth
//! keyboard attached; a page names the Keyboard button "Controller" when it
//! does not, since the on-screen mapping page stands in for one. The query
//! lives here rather than in `app/input` so `ui/` pages can ask it without
//! naming the app layer.
//!
//! ## Dependency rules
//! - Part of util/: no dependencies on game modules.

// The platform's answer: `1` when a keyboard is attached. A plain comment,
// since rustdoc does not document extern blocks.
#[cfg(target_os = "horizon")]
unsafe extern "C" {
    fn platform_keyboard_presence() -> i32;
}

/// Whether a physical keyboard is attached. Desktop and mobile builds always
/// have one reachable, so only the Switch asks its runtime.
pub fn keyboard_present() -> bool {
    #[cfg(target_os = "horizon")]
    {
        // SAFETY: the Switch runtime defines the symbol and takes no arguments;
        // it returns 1 or 0.
        unsafe { platform_keyboard_presence() == 1 }
    }
    #[cfg(not(target_os = "horizon"))]
    {
        true
    }
}
