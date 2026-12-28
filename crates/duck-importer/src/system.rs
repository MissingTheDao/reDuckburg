//! What the system has to say about drives and room. The only place here that tells the systems apart.

use std::path::{Path, PathBuf};

/// The drives for discs and the discs that are mounted, by the folder where the system shows their files. A drive may be empty.
pub fn drives() -> Vec<PathBuf> {
    imp::drives()
}

/// Bytes that this player can still write in a folder; `None` if the system does not say. The folder may still be missing.
pub fn free_room(folder: &Path) -> Option<u64> {
    let there = folder.ancestors().find(|f| f.is_dir())?;
    imp::free_room(there)
}

/// While it lives, Windows shows no window of its own when there is no disc in a drive: this program says it itself.
/// It holds for the thread that made it.
pub struct Quiet(#[allow(dead_code)] imp::Mode);

impl Quiet {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self {
        Self(imp::Mode::quiet())
    }
}

/// The mount points of CDs and DVDs in the kernel's table of mounts.
#[cfg_attr(windows, allow(dead_code))]
fn mounted_discs(table: &str) -> Vec<String> {
    let mut places = vec![];
    for line in table.lines() {
        let mut fields = line.split(' ').skip(1);
        if let (Some(place), Some("iso9660" | "udf")) = (fields.next(), fields.next()) {
            places.push(unescaped(place));
        }
    }
    places
}

/// Spaces and the like are written there as `\` and three octal digits.
#[cfg_attr(windows, allow(dead_code))]
fn unescaped(text: &str) -> String {
    let mut parts = text.split('\\');
    let mut bytes = parts.next().unwrap_or_default().as_bytes().to_vec();
    for part in parts {
        let code = part.get(..3).and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match code {
            Some(code) => {
                bytes.push(code);
                bytes.extend(&part.as_bytes()[3..]);
            }
            None => {
                bytes.push(b'\\');
                bytes.extend(part.as_bytes());
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(unix)]
mod imp {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    pub struct Mode;

    impl Mode {
        pub fn quiet() -> Self {
            Self
        }
    }

    /// Elsewhere than on Linux there is no such table, and no disc is found.
    pub fn drives() -> Vec<PathBuf> {
        let table = std::fs::read("/proc/self/mounts").unwrap_or_default();
        super::mounted_discs(&String::from_utf8_lossy(&table)).into_iter().map(PathBuf::from).collect()
    }

    #[allow(clippy::unnecessary_cast)] // The numbers are not as wide on every system.
    pub fn free_room(folder: &Path) -> Option<u64> {
        let folder = CString::new(folder.as_os_str().as_bytes()).ok()?;
        let mut about = std::mem::MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: the path ends with a zero, and the structure is only read after the system has filled it.
        let about = unsafe {
            if libc::statvfs(folder.as_ptr(), about.as_mut_ptr()) != 0 {
                return None;
            }
            about.assume_init()
        };
        Some((about.f_bavail as u64).saturating_mul(about.f_frsize as u64))
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::ptr::null_mut;

    const DRIVE_CDROM: u32 = 5;
    const SEM_FAILCRITICALERRORS: u32 = 1;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalDrives() -> u32;
        fn GetDriveTypeW(root: *const u16) -> u32;
        fn GetDiskFreeSpaceExW(folder: *const u16, free_for_me: *mut u64, all: *mut u64, free: *mut u64) -> i32;
        fn SetThreadErrorMode(new: u32, old: *mut u32) -> i32;
    }

    /// The mode of the thread before.
    pub struct Mode(Option<u32>);

    impl Mode {
        pub fn quiet() -> Self {
            let mut old = 0;
            // SAFETY: `old` can be written.
            let done = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut old) };
            Self((done != 0).then_some(old))
        }
    }

    impl Drop for Mode {
        fn drop(&mut self) {
            if let Some(old) = self.0 {
                // SAFETY: nobody wants to know the mode that ends here, which may be null.
                unsafe { SetThreadErrorMode(old, null_mut()) };
            }
        }
    }

    pub fn drives() -> Vec<PathBuf> {
        // SAFETY: no arguments; one bit for each letter.
        let letters = unsafe { GetLogicalDrives() };
        let roots = (0..26u8).filter(|n| letters >> n & 1 != 0).map(|n| format!("{}:\\", (b'A' + n) as char));
        let is_disc = |root: &String| {
            let root: Vec<u16> = root.encode_utf16().chain([0]).collect();
            // SAFETY: the name ends with a zero.
            unsafe { GetDriveTypeW(root.as_ptr()) == DRIVE_CDROM }
        };
        roots.filter(is_disc).map(PathBuf::from).collect()
    }

    pub fn free_room(folder: &Path) -> Option<u64> {
        // This form has no limit to its length.
        let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.into());
        let mut name: Vec<u16> = folder.as_os_str().encode_wide().collect();
        // A folder of another computer needs one at its end; it hurts no other.
        if name.last() != Some(&u16::from(b'\\')) {
            name.push(b'\\'.into());
        }
        name.push(0);
        let mut free = 0;
        // SAFETY: the name ends with a zero, `free` can be written, and the other two may be null.
        let done = unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut free, null_mut(), null_mut()) };
        (done != 0).then_some(free)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discs_in_the_table_of_mounts() {
        let table = "/dev/sda1 / ext4 rw 0 0\n\
                     /dev/sr0 /run/media/me/DONALD iso9660 ro,nosuid 0 0\n\
                     /dev/loop0 /mnt/two\\040words\\134x udf ro 0 0\n\
                     broken\n\
                     none /iso9660 tmpfs rw 0 0\n";
        assert_eq!(mounted_discs(table), ["/run/media/me/DONALD", "/mnt/two words\\x"]);
        assert_eq!(unescaped("a\\9z\\"), "a\\9z\\");
    }

    #[test]
    fn there_is_room_where_nothing_is_yet() {
        let folder = std::env::temp_dir().join("not/there/yet");
        assert!(free_room(&folder).is_some());
        drives();
    }
}
