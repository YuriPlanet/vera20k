//! The desktop's chooser for Add Mod and the startup recovery card's game
//! folder. The Mods page owns the selection and passes it to the same importer
//! as files dropped on the window. Android picks through the activity instead
//! (`App::browse_mod_parts`).

#[cfg(not(target_os = "android"))]
use std::{io, path::PathBuf};

#[cfg(not(target_os = "android"))]
use crate::app::state::PlatformWindow;
#[cfg(not(target_os = "android"))]
use winit::window::Window;

/// Android: the system file manager, through the activity
/// (`util::mod_actions`); its copy reaches Add Mod later.
#[cfg(target_os = "android")]
pub fn available() -> bool {
    crate::util::mod_actions::available()
}

#[cfg(any(windows, target_os = "macos"))]
pub const fn available() -> bool {
    true
}

#[cfg(target_os = "linux")]
pub fn available() -> bool {
    super::system_dialog::DialogTool::installed().is_some()
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Selection {
    Zips,
    Folders,
    OneFolder,
}

/// The parent window a desktop chooser attaches to. Only Windows needs the
/// native handle; macOS and Linux run the chooser app-modally.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
trait PickerParent {
    #[cfg(windows)]
    fn raw_owner(&self) -> io::Result<raw_window_handle::RawWindowHandle>;
}

#[cfg(windows)]
impl PickerParent for PlatformWindow {
    fn raw_owner(&self) -> io::Result<raw_window_handle::RawWindowHandle> {
        self.window_handle()
            .map(|handle| handle.as_raw())
            .map_err(io::Error::other)
    }
}

#[cfg(windows)]
impl PickerParent for Window {
    fn raw_owner(&self) -> io::Result<raw_window_handle::RawWindowHandle> {
        use winit::raw_window_handle::HasWindowHandle;
        self.window_handle()
            .map(|handle| handle.as_raw())
            .map_err(io::Error::other)
    }
}

#[cfg(all(not(windows), any(target_os = "macos", target_os = "linux")))]
impl PickerParent for PlatformWindow {}

#[cfg(all(not(windows), any(target_os = "macos", target_os = "linux")))]
impl PickerParent for Window {}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn pick(window: &PlatformWindow, title: &str) -> io::Result<Vec<PathBuf>> {
    pick_kind(window, title, Selection::Zips)
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn pick_folders(window: &PlatformWindow, title: &str) -> io::Result<Vec<PathBuf>> {
    pick_kind(window, title, Selection::Folders)
}

/// One folder for the startup card, owned by the game window (the in-window
/// status card fallback).
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn pick_single_folder_in(window: &PlatformWindow, title: &str) -> io::Result<Option<PathBuf>> {
    pick_kind(window, title, Selection::OneFolder).map(|mut paths| paths.drain(..).next())
}

/// One folder for the startup recovery window, owned by that modal window.
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
pub fn pick_single_folder_for_window(window: &Window, title: &str) -> io::Result<Option<PathBuf>> {
    pick_kind(window, title, Selection::OneFolder).map(|mut paths| paths.drain(..).next())
}

#[cfg(windows)]
fn pick_kind<P: PickerParent>(
    window: &P,
    title: &str,
    selection: Selection,
) -> io::Result<Vec<PathBuf>> {
    let _modal = crate::util::observability::ModalGuard::enter();
    use raw_window_handle::RawWindowHandle;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::Foundation::{E_UNEXPECTED, ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM, FOS_NOCHANGEDIR, FOS_PICKFOLDERS,
        FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };
    use windows::core::{HRESULT, HSTRING, w};

    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: the guard is created after a successful CoInitializeEx
            // and stays on the UI thread, until its dialog has been dropped.
            unsafe { CoUninitialize() };
        }
    }

    let owner = match window.raw_owner()? {
        RawWindowHandle::Win32(handle) => HWND(handle.hwnd.get() as *mut std::ffi::c_void),
        _ => return Err(io::Error::other("the chooser needs a Win32 window")),
    };

    // The modern dialog preserves the game's working directory.
    // https://learn.microsoft.com/windows/win32/shell/common-file-dialog
    let choose = || -> windows::core::Result<Vec<PathBuf>> {
        // SAFETY: the apartment and its interfaces stay on the calling
        // thread, the parent window remains live, and the Shell returns
        // null-terminated, COM-allocated strings that we free after copying.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let _apartment = Apartment;
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let mut options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR;
            match selection {
                Selection::Zips => {
                    options |= FOS_ALLOWMULTISELECT;
                    dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                        pszName: w!("ZIP"),
                        pszSpec: w!("*.zip"),
                    }])?;
                }
                Selection::Folders => options |= FOS_ALLOWMULTISELECT | FOS_PICKFOLDERS,
                Selection::OneFolder => options |= FOS_PICKFOLDERS,
            }
            dialog.SetOptions(options)?;
            dialog.SetTitle(&HSTRING::from(title))?;
            match dialog.Show(Some(owner)) {
                Err(error) if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => {
                    return Ok(Vec::new());
                }
                shown => shown?,
            }
            let results = dialog.GetResults()?;
            (0..results.GetCount()?)
                .map(|index| {
                    let path = results
                        .GetItemAt(index)?
                        .GetDisplayName(SIGDN_FILESYSPATH)?;
                    if path.is_null() {
                        return Err(windows::core::Error::from_hresult(E_UNEXPECTED));
                    }
                    let copied = OsString::from_wide(path.as_wide());
                    CoTaskMemFree(Some(path.as_ptr().cast()));
                    Ok(PathBuf::from(copied))
                })
                .collect()
        }
    };
    choose().map_err(io::Error::other)
}

#[cfg(target_os = "macos")]
fn pick_kind<P: PickerParent>(
    _window: &P,
    title: &str,
    selection: Selection,
) -> io::Result<Vec<PathBuf>> {
    let _modal = crate::util::observability::ModalGuard::enter();
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSModalResponseOK, NSOpenPanel};
    use objc2_foundation::{NSArray, NSString};

    let main = MainThreadMarker::new()
        .ok_or_else(|| io::Error::other("the file chooser needs the main thread"))?;
    let panel = NSOpenPanel::openPanel(main);
    let directories = matches!(selection, Selection::Folders | Selection::OneFolder);
    panel.setCanChooseFiles(!directories);
    panel.setCanChooseDirectories(true);
    panel.setAllowsMultipleSelection(matches!(selection, Selection::Zips | Selection::Folders));
    panel.setResolvesAliases(false);
    panel.setTitle(Some(&NSString::from_str(title)));
    if selection == Selection::Zips {
        let message = crate::i18n::tr("VERA:ModImportMacMultiSelect");
        panel.setMessage(Some(&NSString::from_str(&message)));
        let types = NSArray::from_retained_slice(&[
            NSString::from_str("zip"),
            NSString::from_str("public.folder"),
        ]);
        // AppKit accepts filename extensions and UTIs here with the existing
        // Foundation bindings. Keep ordinary folders available alongside ZIPs.
        #[expect(
            deprecated,
            reason = "takes extensions; its UTType replacement is not bound here"
        )]
        panel.setAllowedFileTypes(Some(&types));
    }
    if panel.runModal() != NSModalResponseOK {
        return Ok(Vec::new());
    }
    panel
        .URLs()
        .to_vec()
        .into_iter()
        .map(|url| {
            url.to_file_path()
                .ok_or_else(|| io::Error::other("the chooser returned an item without a file path"))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn pick_kind<P: PickerParent>(
    _window: &P,
    title: &str,
    selection: Selection,
) -> io::Result<Vec<PathBuf>> {
    let _modal = crate::util::observability::ModalGuard::enter();
    use super::system_dialog::DialogTool;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::process::Command;

    let tool = DialogTool::installed().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no desktop file chooser is installed",
        )
    })?;
    let (program, mut command, separator) = match tool {
        DialogTool::Zenity => {
            let program = "zenity";
            let mut command = Command::new(program);
            command.arg("--file-selection");
            command.arg(format!("--title={title}"));
            let separator = match selection {
                Selection::Zips => {
                    command.args(["--multiple", "--separator=\x1f"]);
                    command.arg("--file-filter=ZIP | *.[zZ][iI][pP]");
                    Some(b'\x1f')
                }
                Selection::Folders => {
                    command.args(["--multiple", "--separator=\x1f", "--directory"]);
                    Some(b'\x1f')
                }
                Selection::OneFolder => {
                    command.arg("--directory");
                    None
                }
            };
            (program, command, separator)
        }
        DialogTool::Kdialog => {
            let program = "kdialog";
            let mut command = Command::new(program);
            command.args(["--title", title]);
            let separator = match selection {
                Selection::Zips => {
                    command.args([
                        "--multiple",
                        "--separate-output",
                        "--getopenfilename",
                        ".",
                        "*.[zZ][iI][pP]",
                    ]);
                    Some(b'\n')
                }
                // KDE's folder picker returns one path at a time.
                Selection::Folders | Selection::OneFolder => {
                    command.args(["--getexistingdirectory", "."]);
                    None
                }
            };
            (program, command, separator)
        }
    };
    let output = command.output()?;
    match output.status.code() {
        Some(0) => {}
        Some(1) => return Ok(Vec::new()),
        _ => return Err(io::Error::other(format!("{program}: {}", output.status))),
    }
    let names = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
    names
        .split(|byte| separator == Some(*byte))
        .map(|name| {
            let path = PathBuf::from(OsStr::from_bytes(name));
            if !path.is_absolute() || name.contains(&0) {
                return Err(io::Error::other(
                    "the chooser returned an invalid file path",
                ));
            }
            Ok(path)
        })
        .collect()
}
