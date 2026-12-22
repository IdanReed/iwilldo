//! The TUI in a Windows pseudo-console (ConPTY). `std` can't start a child
//! on one, so this calls `CreateProcessW` itself.

use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString, c_void},
    fs::File,
    io::{self, Read},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
        process::ExitStatusExt,
    },
    process::{Command, ExitStatus},
    ptr,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    System::{
        Console::{COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON},
        Threading::{
            CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
            EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
            STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
        },
    },
};

/// A child on a new pseudo-console, and the console's other side.
pub struct Pty {
    pub child: PtyChild,
    pub master: File,
    output: Arc<Mutex<Vec<u8>>>,
    console: HPCON,
}

pub struct PtyChild(OwnedHandle);

impl PtyChild {
    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        let process = self.0.as_raw_handle();
        // SAFETY: the handle is open while `self` lives.
        unsafe {
            if WaitForSingleObject(process, 0) != WAIT_OBJECT_0 {
                return Ok(None);
            }
            let mut code = 0;
            if GetExitCodeProcess(process, &mut code) == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Some(ExitStatus::from_raw(code)))
        }
    }
}

impl Pty {
    pub fn spawn(cmd: Command, cols: u16, rows: u16) -> Pty {
        let (console_in, master) = io::pipe().unwrap();
        let (from_console, console_out) = io::pipe().unwrap();
        let mut console: HPCON = 0;
        let size = COORD {
            X: cols.try_into().unwrap(),
            Y: rows.try_into().unwrap(),
        };
        // SAFETY: the pipe ends are open; the console duplicates them.
        let rc = unsafe {
            CreatePseudoConsole(
                size,
                console_in.as_raw_handle(),
                console_out.as_raw_handle(),
                0,
                &mut console,
            )
        };
        assert!(rc >= 0, "CreatePseudoConsole: {rc:#x}");
        let child = PtyChild(spawn_on(console, &cmd).unwrap());

        let output = Arc::new(Mutex::new(Vec::new()));
        let mut reader = from_console;
        let sink = Arc::clone(&output);
        thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                sink.lock().unwrap().extend_from_slice(&buf[..n]);
            }
        });
        Pty {
            child,
            master: File::from(OwnedHandle::from(master)),
            output,
            console,
        }
    }

    pub fn len(&self) -> usize {
        self.output.lock().unwrap().len()
    }

    /// Waits until `needle` shows up in the output written after `from`.
    pub fn wait_for(&self, from: usize, needle: &str, deadline: Instant) -> Option<Instant> {
        loop {
            {
                let out = self.output.lock().unwrap();
                if out[from.min(out.len())..]
                    .windows(needle.len())
                    .any(|w| w == needle.as_bytes())
                {
                    return Some(Instant::now());
                }
            }
            if Instant::now() > deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn screen_dump(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned()
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        // SAFETY: both are open and ours. A child that is already gone just
        // makes the first call fail; the reader thread drains the console,
        // so closing it can't block.
        unsafe {
            TerminateProcess(self.child.0.as_raw_handle(), 1);
            ClosePseudoConsole(self.console);
        }
    }
}

/// Starts `cmd` attached to `console`; its process handle.
fn spawn_on(console: HPCON, cmd: &Command) -> io::Result<OwnedHandle> {
    let mut line = quoted(cmd.get_program());
    for arg in cmd.get_args() {
        line.push(" ");
        line.push(quoted(arg));
    }
    let mut line: Vec<u16> = line.encode_wide().chain(Some(0)).collect();
    let environment = environment(cmd);

    // SAFETY: every buffer passed outlives the calls; the attribute list is
    // as large as Windows asked for (usize-aligned) and deleted after use;
    // the returned handles are ours.
    unsafe {
        let mut size = 0;
        InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut size);
        let mut list = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list: *mut c_void = list.as_mut_ptr().cast();
        if InitializeProcThreadAttributeList(list, 1, 0, &mut size) == 0 {
            return Err(io::Error::last_os_error());
        }
        // The attribute's value is the console handle itself.
        if UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console as *const c_void,
            size_of::<HPCON>(),
            ptr::null_mut(),
            ptr::null(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        // Null standard handles: without them the child would get ours,
        // which a test runner redirects, instead of the console's.
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.lpAttributeList = list;
        let mut process = PROCESS_INFORMATION::default();
        let ok = CreateProcessW(
            ptr::null(),
            line.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast(),
            ptr::null(),
            &startup.StartupInfo,
            &mut process,
        );
        let error = io::Error::last_os_error();
        DeleteProcThreadAttributeList(list);
        if ok == 0 {
            return Err(error);
        }
        CloseHandle(process.hThread);
        Ok(OwnedHandle::from_raw_handle(process.hProcess))
    }
}

/// Enough for this test's arguments: paths and plain words, no quotes and no
/// trailing backslash.
fn quoted(arg: &OsStr) -> OsString {
    assert!(!arg.to_string_lossy().contains('"') && !arg.to_string_lossy().ends_with('\\'));
    let mut quoted = OsString::from("\"");
    quoted.push(arg);
    quoted.push("\"");
    quoted
}

/// This process's environment with `cmd`'s changes, as `CreateProcessW`
/// wants it: `NAME=value` strings, each NUL-terminated, and one more NUL.
fn environment(cmd: &Command) -> Vec<u16> {
    let key = |name: &OsStr| name.to_string_lossy().to_uppercase();
    let mut vars: BTreeMap<String, (OsString, OsString)> = std::env::vars_os()
        .map(|(name, value)| (key(&name), (name, value)))
        .collect();
    for (name, value) in cmd.get_envs() {
        match value {
            Some(value) => vars.insert(key(name), (name.to_owned(), value.to_owned())),
            None => vars.remove(&key(name)),
        };
    }
    let mut block = Vec::new();
    for (name, value) in vars.values() {
        block.extend(name.encode_wide());
        block.push(u16::from(b'='));
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}
