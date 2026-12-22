//! Telling the user why the app didn't start.
//!
//! In a terminal that is a line on standard error. The Windows release build
//! is a GUI program: it has no console of its own, so it borrows the one of
//! the terminal it was started from, and when there is none (the Start menu,
//! a shortcut key) the message comes in a box.

/// Prepares error output; the first thing `main` does.
pub fn init() {
    #[cfg(windows)]
    windows::init();
}

/// Shows why the app can't go on.
pub fn report(message: &str) {
    eprintln!("iwilldo-desktop: {message}");
    #[cfg(windows)]
    windows::show_box_unless_printed(message);
}

/// Ends the process the way clap does: `--help` and `--version` succeed, a
/// bad command line doesn't.
pub fn exit_with(error: &clap::Error) -> ! {
    #[cfg(windows)]
    windows::show_box_unless_printed(&error.to_string());
    error.exit()
}

#[cfg(windows)]
mod windows {
    use std::{
        ptr,
        sync::atomic::{AtomicBool, Ordering},
    };

    use iwilldo_runtime::windows::wide;
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{FILE_TYPE_UNKNOWN, GetFileType},
        System::Console::{
            ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE,
            STD_OUTPUT_HANDLE,
        },
        UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW},
    };

    pub fn init() {
        // Redirected output already has its handles; leave those alone.
        if !usable(STD_OUTPUT_HANDLE) && !usable(STD_ERROR_HANDLE) {
            // SAFETY: no preconditions. It fails when the parent has no
            // console, which leaves the message box.
            unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
        }
        let print = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            print(info);
            // One box: a panic often brings others with it.
            static SHOWN: AtomicBool = AtomicBool::new(false);
            if !SHOWN.swap(true, Ordering::Relaxed) {
                show_box_unless_printed(&format!("Something went wrong: {info}"));
            }
        }));
    }

    pub fn show_box_unless_printed(message: &str) {
        if usable(STD_ERROR_HANDLE) {
            return;
        }
        let (text, title) = (wide(message), wide("IWillDo"));
        // SAFETY: both strings are NUL-terminated and outlive the call.
        unsafe {
            MessageBoxW(
                ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
            );
        }
    }

    /// Whether something reads what is written to this standard handle.
    fn usable(which: STD_HANDLE) -> bool {
        // SAFETY: both calls take any value and report failure.
        unsafe {
            let handle = GetStdHandle(which);
            !handle.is_null()
                && handle != INVALID_HANDLE_VALUE
                && GetFileType(handle) != FILE_TYPE_UNKNOWN
        }
    }
}
