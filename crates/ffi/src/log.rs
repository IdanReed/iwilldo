//! Minimal error logging for failures the core can't see (a worker's handler
//! panicking): stderr everywhere, plus logcat on Android, where stderr goes
//! nowhere.

/// Log an error under the `iwilldo-ffi` tag.
pub fn error(message: &str) {
    eprintln!("iwilldo-ffi: {message}");
    #[cfg(target_os = "android")]
    android::write(message);
}

#[cfg(target_os = "android")]
mod android {
    use std::ffi::{CString, c_char, c_int};

    /// `ANDROID_LOG_ERROR` (`android/log.h`).
    const ERROR: c_int = 6;

    // liblog ships with every Android version (std links it too).
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(prio: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    pub fn write(message: &str) {
        let Ok(text) = CString::new(message.replace('\0', " ")) else {
            return;
        };
        // SAFETY: both pointers are NUL-terminated C strings that outlive the
        // call; liblog copies them.
        unsafe {
            __android_log_write(ERROR, c"iwilldo-ffi".as_ptr(), text.as_ptr());
        }
    }
}
