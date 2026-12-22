//! The Win32 calls behind the desktop runtime on Windows: DPAPI for the
//! session file ([`crate::session`]), the clipboard ([`crate::platform`])
//! and the default browser ([`crate::auth::xdg_open`]).

use std::{io, ptr, thread, time::Duration};

use windows_sys::Win32::{
    Foundation::{GlobalFree, HGLOBAL, LocalFree},
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
    System::{
        Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize},
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        Ole::CF_UNICODETEXT,
    },
    UI::{
        Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
        WindowsAndMessaging::SW_SHOWNORMAL,
    },
};

/// Encrypts `plain` for the signed-in Windows user on this PC (DPAPI): only
/// that account can read it back, and a copy of the file is useless
/// elsewhere.
///
/// # Errors
/// If Windows refuses (no user profile loaded, say).
pub fn protect(plain: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob(plain)?;
    let mut output = empty_blob();
    // SAFETY: `input` points at `plain`, which outlives the call, and
    // `output` is written by it; the optional pointers may be null.
    let ok = unsafe {
        CryptProtectData(
            &input,
            ptr::null(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    take(ok, output)
}

/// Reverses [`protect`].
///
/// # Errors
/// If `sealed` isn't DPAPI data, or another user or PC made it.
pub fn unprotect(sealed: &[u8]) -> io::Result<Vec<u8>> {
    let input = blob(sealed)?;
    let mut output = empty_blob();
    // SAFETY: as in `protect`.
    let ok = unsafe {
        CryptUnprotectData(
            &input,
            ptr::null_mut(),
            ptr::null(),
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
    };
    take(ok, output)
}

fn blob(bytes: &[u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(io::Error::other)?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}

fn empty_blob() -> CRYPT_INTEGER_BLOB {
    CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    }
}

/// Copies a DPAPI result out and frees it.
fn take(ok: i32, output: CRYPT_INTEGER_BLOB) -> io::Result<Vec<u8>> {
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    if output.pbData.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: DPAPI succeeded, so `output` is a LocalAlloc'd buffer of
    // `cbData` bytes that is ours to free.
    unsafe {
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

/// How often to retry a clipboard another program has open.
const CLIPBOARD_TRIES: u32 = 20;

/// Puts `text` on the clipboard, with Windows line ends. Windows keeps the
/// copy, so it outlives this process.
///
/// # Errors
/// If the clipboard stays busy or can't take it.
pub fn copy_text(text: &str) -> io::Result<()> {
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let wide = wide(&text);
    // SAFETY: plain Win32 calls. The memory is `wide.len()` u16s long and is
    // written only while locked; the clipboard owns it once
    // SetClipboardData succeeds, and we free it otherwise. The clipboard is
    // closed on every path after it was opened.
    unsafe {
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, wide.len() * size_of::<u16>());
        if memory.is_null() {
            return Err(io::Error::last_os_error());
        }
        let target = GlobalLock(memory).cast::<u16>();
        if target.is_null() {
            let error = io::Error::last_os_error();
            GlobalFree(memory);
            return Err(error);
        }
        ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
        GlobalUnlock(memory);

        if let Err(error) = open_clipboard() {
            GlobalFree(memory);
            return Err(error);
        }
        let taken =
            EmptyClipboard() != 0 && !SetClipboardData(u32::from(CF_UNICODETEXT), memory).is_null();
        let error = io::Error::last_os_error();
        CloseClipboard();
        if taken {
            Ok(())
        } else {
            GlobalFree(memory);
            Err(error)
        }
    }
}

/// Opens the clipboard, waiting a moment for a program that has it open.
fn open_clipboard() -> io::Result<()> {
    let mut tries = 0;
    loop {
        // SAFETY: a null owner is allowed; the caller closes it.
        if unsafe { OpenClipboard(ptr::null_mut()) } != 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        tries += 1;
        if tries == CLIPBOARD_TRIES {
            return Err(error);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

/// Opens `url` in the program registered for it.
///
/// The shell would just as happily start a program or open a file, and a
/// link can come from a shared task, so only web and mail links go through.
///
/// # Errors
/// If it is no such link, or nothing could open it.
pub fn open_url(url: &str) -> Result<(), String> {
    if !is_link(url) {
        return Err(format!("not a web or mail link: {url:?}"));
    }
    let file = wide(url);
    let verb = wide("open");
    // The shell may need COM in a mode the calling thread doesn't have.
    let opened = thread::spawn(move || {
        // SAFETY: the strings outlive the call, which returns only once the
        // launch is done (SEE_MASK_NOASYNC). COM is released only if this
        // thread got it.
        unsafe {
            let com = CoInitializeEx(
                ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            );
            let mut info = SHELLEXECUTEINFOW {
                cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
                fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
                lpVerb: verb.as_ptr(),
                lpFile: file.as_ptr(),
                nShow: SW_SHOWNORMAL,
                ..Default::default()
            };
            let result = if ShellExecuteExW(&mut info) == 0 {
                Err(io::Error::last_os_error())
            } else {
                Ok(())
            };
            if com >= 0 {
                CoUninitialize();
            }
            result
        }
    })
    .join();
    match opened {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(format!("can't open the browser: {e}")),
        Err(_) => Err("can't open the browser".to_owned()),
    }
}

fn is_link(url: &str) -> bool {
    let scheme = url.split_once(':').map(|(s, _)| s.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https" | "mailto"))
        && !url.chars().any(|c| c.is_control())
}

/// `text` as a NUL-terminated UTF-16 string.
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// What the clipboard holds as text (tests).
#[cfg(test)]
fn clipboard_text() -> Option<String> {
    use windows_sys::Win32::System::DataExchange::GetClipboardData;
    open_clipboard().ok()?;
    // SAFETY: the clipboard is open; its text is NUL-terminated and stays
    // valid until it is closed.
    unsafe {
        let memory: *mut std::ffi::c_void = GetClipboardData(u32::from(CF_UNICODETEXT));
        let text = (!memory.is_null()).then(|| {
            let start = GlobalLock(memory).cast::<u16>();
            let len = (0..).take_while(|i| *start.add(*i) != 0).count();
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, len));
            GlobalUnlock(memory);
            text
        });
        CloseClipboard();
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_round_trips_and_hides_the_text() {
        let sealed = protect(b"a refresh token").unwrap();
        assert!(!sealed.windows(7).any(|w| w == b"refresh"));
        assert_eq!(unprotect(&sealed).unwrap(), b"a refresh token");
        assert_eq!(unprotect(&protect(b"").unwrap()).unwrap(), b"");
        assert!(unprotect(b"not sealed").is_err());
    }

    #[test]
    fn the_clipboard_takes_text_with_windows_line_ends() {
        copy_text("Buy milk\nCall mum \u{1f95b}").unwrap();
        assert_eq!(
            clipboard_text().as_deref(),
            Some("Buy milk\r\nCall mum \u{1f95b}")
        );
    }

    #[test]
    fn only_web_and_mail_links_reach_the_shell() {
        for link in [
            "https://example.com/a?b=c&d",
            "HTTP://x",
            "mailto:a@example.com",
        ] {
            assert!(is_link(link), "{link}");
        }
        for other in [
            "calc.exe",
            r"C:\Windows\System32\calc.exe",
            "file:///C:/Windows/System32/calc.exe",
            r"\\server\share\x.exe",
            "ms-settings:",
            "",
            "https://example.com/\n",
        ] {
            assert!(open_url(other).is_err(), "{other:?}");
        }
    }
}
