use std::collections::HashMap;
use std::ffi::CString;
use std::ptr;
use std::sync::{Mutex, OnceLock};
use std::thread;

#[cfg(unix)]
extern "C" {
    fn forkpty(
        amaster: *mut libc::c_int,
        name: *mut libc::c_char,
        termp: *const libc::termios,
        winp: *const libc::winsize,
    ) -> libc::pid_t;
}

pub enum PtyEvent {
    Data { id: u32, data: String },
    Exit { id: u32, exit_code: i32 },
}

struct PtySession {
    master_fd: libc::c_int,
    pid: libc::pid_t,
}

static PTY_SESSIONS: OnceLock<Mutex<HashMap<u32, PtySession>>> = OnceLock::new();
static NEXT_PTY_ID: OnceLock<Mutex<u32>> = OnceLock::new();

fn sessions() -> &'static Mutex<HashMap<u32, PtySession>> {
    PTY_SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_id() -> u32 {
    let m = NEXT_PTY_ID.get_or_init(|| Mutex::new(1));
    let mut g = m.lock().unwrap();
    let id = *g;
    *g += 1;
    id
}

pub fn spawn_pty(
    shell: &str,
    args: &[String],
    cwd: &str,
    home_dir: &str,
    tmp_dir: &str,
    cols: u16,
    rows: u16,
    on_event: impl Fn(PtyEvent) + Send + 'static,
) -> Result<(u32, i32), String> {
    let id = next_id();

    let shell_bin = if std::path::Path::new(shell).exists() {
        shell
    } else if std::path::Path::new("/system/bin/sh").exists() {
        "/system/bin/sh"
    } else {
        "/bin/sh"
    };

    let c_shell = CString::new(shell_bin).map_err(|e| e.to_string())?;
    let c_cwd = CString::new(cwd).map_err(|e| e.to_string())?;

    let mut c_args = vec![c_shell.clone()];
    for a in args {
        c_args.push(CString::new(a.as_str()).map_err(|e| e.to_string())?);
    }
    let mut argv_ptrs: Vec<*const libc::c_char> = c_args.iter().map(|s| s.as_ptr()).collect();
    argv_ptrs.push(ptr::null());

    let env_strings = [
        "TERM=xterm-256color".to_string(),
        format!("HOME={home_dir}"),
        format!("TMPDIR={tmp_dir}"),
        "PATH=/system/bin:/system/xbin:/usr/bin:/bin".to_string(),
        "USER=shell".to_string(),
        "ELECTRON2APK_PTY=1".to_string(),
    ];
    let c_envs: Vec<CString> = env_strings
        .iter()
        .filter_map(|s| CString::new(s.as_str()).ok())
        .collect();
    let mut envp_ptrs: Vec<*const libc::c_char> = c_envs.iter().map(|s| s.as_ptr()).collect();
    envp_ptrs.push(ptr::null());

    let ws = libc::winsize {
        ws_row: rows.max(12),
        ws_col: cols.max(40),
        ws_xpixel: 0,
        ws_ypixel: 0,
    };

    let mut master_fd: libc::c_int = -1;
    let pid = unsafe { forkpty(&mut master_fd, ptr::null_mut(), ptr::null(), &ws) };
    if pid < 0 {
        return Err(format!(
            "forkpty failed: {}",
            std::io::Error::last_os_error()
        ));
    }

    if pid == 0 {
        // Async-signal-safe child path only
        unsafe {
            libc::chdir(c_cwd.as_ptr());
            libc::execve(c_shell.as_ptr(), argv_ptrs.as_ptr(), envp_ptrs.as_ptr());
            libc::_exit(127);
        }
    }

    if let Ok(mut map) = sessions().lock() {
        map.insert(id, PtySession { master_fd, pid });
    }

    thread::Builder::new()
        .name(format!("e2a-pty-{id}"))
        .spawn(move || {
            let mut buf = [0u8; 4096];
            loop {
                let n = unsafe { libc::read(master_fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
                if n > 0 {
                    let chunk = String::from_utf8_lossy(&buf[..n as usize]).into_owned();
                    on_event(PtyEvent::Data { id, data: chunk });
                } else {
                    break;
                }
            }
            let mut status: libc::c_int = 0;
            let _ = unsafe { libc::waitpid(pid, &mut status, 0) };
            let code = (status >> 8) & 0xff;
            if let Ok(mut map) = sessions().lock() {
                if let Some(sess) = map.remove(&id) {
                    unsafe { libc::close(sess.master_fd) };
                }
            } else {
                unsafe { libc::close(master_fd) };
            }
            on_event(PtyEvent::Exit { id, exit_code: code });
        })
        .map_err(|e| format!("failed spawning pty reader thread: {e}"))?;

    Ok((id, pid))
}

pub fn pty_write(id: u32, data: &str) -> Result<usize, String> {
    let fd = sessions()
        .lock()
        .map_err(|_| "pty lock poisoned".to_string())?
        .get(&id)
        .map(|s| s.master_fd)
        .ok_or_else(|| format!("Unknown PTY id {id}"))?;
    let bytes = data.as_bytes();
    let written = unsafe { libc::write(fd, bytes.as_ptr() as *const libc::c_void, bytes.len()) };
    if written < 0 {
        Err(format!("pty write error: {}", std::io::Error::last_os_error()))
    } else {
        Ok(written as usize)
    }
}

pub fn pty_resize(id: u32, cols: u16, rows: u16) -> Result<(), String> {
    let fd = sessions()
        .lock()
        .map_err(|_| "pty lock poisoned".to_string())?
        .get(&id)
        .map(|s| s.master_fd)
        .ok_or_else(|| format!("Unknown PTY id {id}"))?;
    let ws = libc::winsize {
        ws_row: rows.max(4),
        ws_col: cols.max(10),
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    let rc = unsafe { libc::ioctl(fd, libc::TIOCSWINSZ, &ws) };
    if rc < 0 {
        Err(format!("pty resize error: {}", std::io::Error::last_os_error()))
    } else {
        Ok(())
    }
}

pub fn pty_kill(id: u32) -> Result<(), String> {
    let sess = sessions()
        .lock()
        .map_err(|_| "pty lock poisoned".to_string())?
        .remove(&id);
    if let Some(s) = sess {
        unsafe {
            libc::kill(s.pid, libc::SIGHUP);
            libc::kill(s.pid, libc::SIGKILL);
            libc::close(s.master_fd);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn native_pty_executes_shell_command() {
        let (tx, rx) = mpsc::channel();
        let dir = std::env::temp_dir();
        let dir_s = dir.to_string_lossy().into_owned();
        let (id, pid) = spawn_pty(
            "/bin/sh",
            &[],
            &dir_s,
            &dir_s,
            &dir_s,
            80,
            24,
            move |ev| {
                let _ = tx.send(ev);
            },
        )
        .unwrap();
        assert!(pid > 0);
        pty_resize(id, 100, 32).unwrap();
        pty_write(id, "echo E2A_PTY_OK\nexit\n").unwrap();

        let mut collected = String::new();
        while let Ok(ev) = rx.recv_timeout(std::time::Duration::from_secs(3)) {
            match ev {
                PtyEvent::Data { data, .. } => collected.push_str(&data),
                PtyEvent::Exit { .. } => break,
            }
        }
        assert!(collected.contains("E2A_PTY_OK"), "got: {collected:?}");
    }
}
