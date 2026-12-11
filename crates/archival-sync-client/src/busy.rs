//! Whether another process currently holds a file open.

use std::path::Path;

#[cfg(target_os = "macos")]
pub fn is_open(path: &Path) -> bool {
    use std::{
        ffi::{c_char, c_int, c_void, CString},
        os::unix::ffi::OsStrExt,
    };

    extern "C" {
        fn proc_listpidspath(
            kind: u32,
            typeinfo: u32,
            path: *const c_char,
            pathflags: u32,
            buffer: *mut c_void,
            buffersize: c_int,
        ) -> c_int;
    }
    const PROC_ALL_PIDS: u32 = 1;
    // Leaves out processes that only watch the file for events.
    const PROC_LISTPIDSPATH_EXCLUDE_EVTONLY: u32 = 2;

    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    let mut pids = [0i32; 256];
    // SAFETY: the buffer is valid for `size_of_val(&pids)` bytes and `c_path` is NUL-terminated.
    let written = unsafe {
        proc_listpidspath(
            PROC_ALL_PIDS,
            0,
            c_path.as_ptr(),
            PROC_LISTPIDSPATH_EXCLUDE_EVTONLY,
            pids.as_mut_ptr().cast(),
            std::mem::size_of_val(&pids) as c_int,
        )
    };
    if written <= 0 {
        return false;
    }
    let me = std::process::id() as i32;
    let count = (written as usize / std::mem::size_of::<i32>()).min(pids.len());
    pids[..count].iter().any(|pid| *pid != 0 && *pid != me)
}

#[cfg(target_os = "linux")]
pub fn is_open(path: &Path) -> bool {
    let Ok(target) = path.canonicalize() else {
        return false;
    };
    let me = std::process::id().to_string();
    let Ok(procs) = std::fs::read_dir("/proc") else {
        return false;
    };
    procs
        .flatten()
        .filter(|p| {
            let name = p.file_name();
            let name = name.to_string_lossy();
            name != me.as_str() && name.bytes().all(|b| b.is_ascii_digit())
        })
        .filter_map(|p| std::fs::read_dir(p.path().join("fd")).ok())
        .flat_map(|fds| fds.flatten())
        .any(|fd| std::fs::read_link(fd.path()).is_ok_and(|link| link == target))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn is_open(_path: &Path) -> bool {
    false
}
