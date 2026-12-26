//! One ordinary desktop window per profile. The existing workspace tick consumes requests.
use std::{hash::{DefaultHasher, Hash, Hasher}, io, path::Path};

pub(crate) use platform::Inbox;

pub(super) fn register(profile: &Path) -> io::Result<Option<Inbox>> {
    let mut hash = DefaultHasher::new();
    #[cfg(windows)]
    let profile = profile.to_string_lossy().to_lowercase();
    profile.hash(&mut hash);
    platform::open(&format!("oneiron-{:016x}", hash.finish()))
}

#[cfg(unix)]
mod platform {
    use std::{env, fs, io, os::unix::net::UnixDatagram, path::PathBuf};

    pub(crate) struct Inbox {
        socket: UnixDatagram,
        path: PathBuf,
    }

    pub(super) fn open(name: &str) -> io::Result<Option<Inbox>> {
        #[cfg(target_os = "linux")]
        let dir = env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(env::temp_dir);
        #[cfg(target_os = "macos")]
        let dir = env::temp_dir();
        let path = dir.join(format!("{name}.sock"));
        let socket = match UnixDatagram::bind(&path) {
            Ok(socket) => socket,
            Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                let sender = UnixDatagram::unbound()?;
                sender.set_nonblocking(true)?;
                let token = env::var("XDG_ACTIVATION_TOKEN").unwrap_or_default();
                match sender.send_to(token.as_bytes(), &path) {
                    Ok(_) => return Ok(None),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                    Err(e) if e.kind() == io::ErrorKind::ConnectionRefused && is_socket(&path) => {
                        // A crash may leave the previous socket name in the user's runtime directory.
                        fs::remove_file(&path)?;
                        UnixDatagram::bind(&path)?
                    }
                    Err(e) => return Err(e),
                }
            }
            Err(e) => return Err(e),
        };
        socket.set_nonblocking(true)?;
        Ok(Some(Inbox { socket, path }))
    }

    fn is_socket(path: &std::path::Path) -> bool {
        use std::os::unix::fs::FileTypeExt;
        fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_socket())
    }

    impl Inbox {
        pub(crate) fn take(&self) -> Option<String> {
            let mut token = [0; 4096];
            let mut latest = None;
            while let Ok(size) = self.socket.recv(&mut token) {
                latest = Some(String::from_utf8_lossy(&token[..size]).into_owned());
            }
            latest
        }
    }

    impl Drop for Inbox {
        fn drop(&mut self) { let _ = fs::remove_file(&self.path); }
    }
}

#[cfg(windows)]
mod platform {
    use std::{io, os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle}};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, WAIT_OBJECT_0},
        System::Threading::{CreateEventW, SetEvent, WaitForSingleObject},
        UI::WindowsAndMessaging::{AllowSetForegroundWindow, EnumWindows, GetPropW, GetWindowThreadProcessId, RemovePropW, SetPropW},
    };

    pub(crate) struct Inbox {
        event: OwnedHandle,
        name: Vec<u16>,
        window: HWND,
    }

    // Only the launcher received the user's foreground grant. Pass it to the matching window.
    unsafe extern "system" fn grant_foreground(window: HWND, name: LPARAM) -> i32 {
        unsafe {
            if GetPropW(window, name as *const u16).is_null() { return 1; }
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            AllowSetForegroundWindow(pid);
        }
        0
    }

    pub(super) fn open(name: &str) -> io::Result<Option<Inbox>> {
        let name: Vec<_> = format!("Local\\{name}").encode_utf16().chain([0]).collect();
        // The auto-reset event coalesces launches, including while the HWND is being created.
        unsafe {
            let event = CreateEventW(std::ptr::null(), 0, 0, name.as_ptr());
            if event.is_null() { return Err(io::Error::last_os_error()); }
            let existing = GetLastError() == ERROR_ALREADY_EXISTS;
            let handle = OwnedHandle::from_raw_handle(event);
            if !existing { return Ok(Some(Inbox { event: handle, name, window: std::ptr::null_mut() })); }
            // EnumWindows is synchronous; the UTF-16 property name lives through the callback.
            EnumWindows(Some(grant_foreground), name.as_ptr() as LPARAM);
            if SetEvent(event) == 0 { return Err(io::Error::last_os_error()); }
            Ok(None)
        }
    }

    impl Inbox {
        pub(crate) fn bind(mut self, window: &impl HasWindowHandle) -> Self {
            if let Ok(handle) = window.window_handle() && let RawWindowHandle::Win32(win) = handle.as_raw() {
                self.window = win.hwnd.get() as HWND;
                unsafe { SetPropW(self.window, self.name.as_ptr(), self.window); }
            }
            self
        }

        pub(crate) fn take(&self) -> Option<String> {
            (unsafe { WaitForSingleObject(self.event.as_raw_handle(), 0) } == WAIT_OBJECT_0).then(String::new)
        }
    }

    impl Drop for Inbox {
        fn drop(&mut self) {
            if !self.window.is_null() { unsafe { RemovePropW(self.window, self.name.as_ptr()); } }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn repeated_launch_signals_only_the_matching_profile() {
        let profile = std::env::temp_dir().join(format!("oneiron-activation-{}", std::process::id()));
        let first = super::register(&profile).unwrap().unwrap();
        let other = super::register(&profile.join("other")).unwrap().unwrap();
        assert!(super::register(&profile).unwrap().is_none());
        assert!(first.take().is_some());
        assert!(first.take().is_none());
        assert!(other.take().is_none());
        drop(first);
        assert!(super::register(&profile).unwrap().is_some());
    }
}
