//! Shared decoder and audio pipe reads, and platform readiness polling.
use super::Process;
use std::io::{self, Read};
#[cfg(windows)]
use std::{thread, time::Duration};
#[cfg(unix)]
use std::os::fd::{AsRawFd as PipeHandle, RawFd};
#[cfg(windows)]
use std::os::windows::io::AsRawHandle as PipeHandle;

#[cfg(unix)]
pub(crate) fn nonblocking(fd: RawFd) -> Result<(), String> {
    // Owned pipe descriptors stay alive in the process slot throughout these calls.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(format!("video pipe configuration failed: {}", io::Error::last_os_error()));
    }
    Ok(())
}
#[cfg(windows)]
fn peek_pipe(reader: &impl PipeHandle) -> Result<Option<usize>, String> {
    use std::{ffi::c_void, os::windows::io::RawHandle, ptr::null_mut};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn PeekNamedPipe(pipe: RawHandle, buffer: *mut c_void, size: u32, read: *mut u32,
            available: *mut u32, left: *mut u32) -> i32;
    }
    const ERROR_BROKEN_PIPE: i32 = 109;
    let mut available = 0;
    // Borrow the worker's pipe and query only the byte count, leaving buffered data in place.
    if unsafe { PeekNamedPipe(reader.as_raw_handle(), null_mut(), 0, null_mut(), &mut available, null_mut()) } == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_BROKEN_PIPE) { return Ok(Some(0)); }
        return Err(format!("video pipe completion unknown: {error}"));
    }
    // A connected but empty pipe is pending. Only a drained, closed pipe yields EOF.
    Ok((available != 0).then_some(available as usize))
}
pub(crate) fn read_pipe(reader: &mut (impl Read + PipeHandle), bytes: &mut [u8]) -> Result<Option<usize>, String> {
    // Each pipe has a single reader, so the bytes observed here stay available until read.
    #[cfg(windows)]
    let bytes = match peek_pipe(reader)? {
        Some(n) if n > 0 => { let len = bytes.len().min(n); &mut bytes[..len] }
        other => return Ok(other),
    };
    match reader.read(bytes) {
        Ok(count) => Ok(Some(count)),
        Err(error) if matches!(error.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => Ok(None),
        Err(error) => Err(format!("video pipe completion unknown: {error}")),
    }
}

#[cfg(windows)]
pub(super) fn wait_pipes(process: &Process, read_stdout: bool, read_stderr: bool) -> Result<(), String> {
    let out = read_stdout && !process.out_end;
    let err = read_stderr && !process.err_end;
    // Drain successive chunks immediately; only sleep when neither pipe can make progress.
    if out && peek_pipe(process.stdout.as_ref().unwrap())?.is_some()
        || err && peek_pipe(process.stderr.as_ref().unwrap())?.is_some() { return Ok(()); }
    thread::sleep(Duration::from_millis(if out || err { 1 } else { 20 }));
    Ok(())
}
#[cfg(unix)]
pub(super) fn wait_pipes(process: &Process, read_stdout: bool, read_stderr: bool) -> Result<(), String> {
    let mut fds = [
        libc::pollfd { fd: if read_stdout && !process.out_end { process.stdout.as_ref().unwrap().as_raw_fd() } else { -1 }, events: libc::POLLIN, revents: 0 },
        libc::pollfd { fd: if read_stderr && !process.err_end { process.stderr.as_ref().unwrap().as_raw_fd() } else { -1 }, events: libc::POLLIN, revents: 0 },
    ];
    let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 20) };
    if rc < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted { return Err("video pipe poll completion unknown".into()); }
    Ok(())
}
