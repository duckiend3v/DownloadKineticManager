//! Keeps the browser's stdio pipes out of processes the host launches.
//!
//! Chromium starts the host with inheritable pipe handles. Rust's `Command`
//! on Windows creates children with handle inheritance enabled, so a
//! long-lived `dkm.exe` would otherwise hold the browser's pipes open after
//! the host exits.

/// Clears `HANDLE_FLAG_INHERIT` on this process's stdin, stdout and stderr.
#[cfg(windows)]
#[allow(unsafe_code)]
pub fn disinherit_stdio() -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    for handle in [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ] {
        if handle.is_null() {
            continue;
        }
        // SAFETY: `handle` is this process's standard handle, obtained from
        // std and not closed while this runs. SetHandleInformation only
        // changes the handle's flag bits; it does not close or replace it.
        // An invalid handle is reported through the return value. std offers
        // no stable API to change inheritability, and `raw_attribute` for a
        // handle list is nightly-only.
        if unsafe { SetHandleInformation(handle as _, HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn disinherit_stdio() -> std::io::Result<()> {
    Ok(())
}
