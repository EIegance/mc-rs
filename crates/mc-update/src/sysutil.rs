//! Where the system tools live, and the DLL search rule, for programs that run with administrator rights (update audit 2026-11-11, findings 1-2).
//!
//! Rust's `Command::new("reg")` searches the folder of the running exe FIRST, then the current folder, then PATH. The setup runs from `Downloads` (or a
//! copy in `%TEMP%`), so a planted `reg.exe` / `powershell.exe` there would run with the rights of the elevated setup. Every tool the elevated paths
//! start is therefore named by its absolute path in the Windows system folder (asked from the OS, not from an environment variable), and
//! [`harden_dll_search`] restricts the DLLs loaded at run time to the system folder.

use std::path::PathBuf;

#[cfg(windows)]
mod ffi {
    #[link(name = "kernel32")]
    extern "system" {
        pub fn GetSystemDirectoryW(buf: *mut u16, size: u32) -> u32;
        pub fn SetDefaultDllDirectories(flags: u32) -> i32;
        pub fn GetDiskFreeSpaceExW(dir: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
}

/// `LOAD_LIBRARY_SEARCH_SYSTEM32`.
pub const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

/// The Windows system folder (`C:\Windows\System32`), from `GetSystemDirectoryW`; off Windows the usual path (the tests only compare strings).
pub fn system_dir() -> PathBuf {
    #[cfg(windows)]
    {
        let mut buf = [0u16; 520];
        // SAFETY: the buffer is valid for `size` UTF-16 units; the call writes at most that many and returns the length written (0 = failure).
        let n = unsafe { ffi::GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n > 0 && n < buf.len() {
            return PathBuf::from(String::from_utf16_lossy(&buf[..n]));
        }
    }
    PathBuf::from(r"C:\Windows\System32")
}

/// A system tool by absolute path: `system_tool("reg.exe")` is `C:\Windows\System32\reg.exe`. `name` is a bare file name (no separators).
pub fn system_tool(name: &str) -> PathBuf {
    debug_assert!(!name.contains(['\\', '/', ':']), "a bare file name: {name}");
    system_dir().join(name)
}

/// Windows PowerShell 5.1 by absolute path.
pub fn powershell_exe() -> PathBuf {
    system_dir().join("WindowsPowerShell").join("v1.0").join("powershell.exe")
}

/// The bytes free for this user on the volume of `dir` (`GetDiskFreeSpaceExW`); None when unknown (not Windows, or the call failed): the free-space
/// rule of the update then does not apply.
pub fn free_space(dir: &std::path::Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        // SAFETY: `wide` is NUL-terminated and the three out pointers are valid u64s for the duration of the call.
        let ok = unsafe { ffi::GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
        return (ok != 0).then_some(avail);
    }
    #[cfg(not(windows))]
    {
        let _ = dir;
        None
    }
}

/// Restricts the DLLs this process loads from now on to the system folder (`SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`): a `.dll`
/// planted in Downloads or `%TEMP%` is never loaded by a later `LoadLibrary`. Call it first thing in `main`. (DLLs the exe imports statically are
/// resolved by the loader before `main` runs; the KnownDLLs list covers the system ones.) No-op off Windows. Returns whether it took effect.
pub fn harden_dll_search() -> bool {
    #[cfg(windows)]
    {
        // SAFETY: a plain flag call into kernel32 (Windows 8+, and 7 with KB2533623).
        unsafe { ffi::SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) != 0 }
    }
    #[cfg(not(windows))]
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn tools_are_absolute_paths_in_the_system_folder() {
        let reg = system_tool("reg.exe");
        assert!(reg.is_absolute() || cfg!(not(windows)), "{reg:?}");
        assert_eq!(reg.file_name().unwrap(), "reg.exe");
        assert_eq!(reg.parent().unwrap(), system_dir());
        let ps = powershell_exe();
        assert!(ps.ends_with(r"WindowsPowerShell/v1.0/powershell.exe") || ps.ends_with(r"WindowsPowerShell\v1.0\powershell.exe"), "{ps:?}");
        assert!(ps.starts_with(system_dir()));
        // never a bare name that the exe folder / PATH could shadow
        assert_ne!(reg, Path::new("reg.exe"));
        assert!(reg.parent().is_some_and(|p| !p.as_os_str().is_empty()) && ps.parent().is_some_and(|p| !p.as_os_str().is_empty()));
    }

    #[test]
    fn hardening_never_panics_and_is_idempotent() {
        let a = harden_dll_search();
        assert_eq!(a, harden_dll_search());
    }

    #[test]
    fn free_space_is_known_on_windows_and_never_panics() {
        let f = free_space(&std::env::temp_dir());
        if cfg!(windows) {
            assert!(f.is_some_and(|n| n > 0), "{f:?}");
        } else {
            assert_eq!(f, None);
        }
        let _ = free_space(Path::new("Z:/no/such/dir/at/all"));
    }
}
