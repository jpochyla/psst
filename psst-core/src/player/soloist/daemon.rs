//! The Soloist process.

use std::{
    env, fs,
    io::Write,
    net::{Ipv4Addr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicU32, Ordering},
        Once,
    },
    thread,
    time::{Duration, Instant},
};

use tungstenite::WebSocket;

use crate::error::Error;

/// Name of the device in Spotify's device list.
pub const DEVICE_NAME: &str = "Psst";

const BINARY_ENV_VAR: &str = "PSST_SOLOIST_BIN";
const EXIT_CODE_EXPIRED: i32 = 10;
const START_TIMEOUT: Duration = Duration::from_secs(30);
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);

/// How long a read blocks, and thus how long a command waits at most.
const READ_TIMEOUT: Duration = Duration::from_millis(50);

pub type Socket = WebSocket<TcpStream>;

/// Deliberately without `Debug`, so the key cannot end up in a log.
#[derive(Clone)]
pub struct SoloistConfig {
    /// Folder for the binary, the Spotify Connect session and the log.
    pub root: PathBuf,
    pub cache_dir: PathBuf,
    pub api_key: String,
    /// Volume to start with, in 0.0..=1.0 range.
    pub volume: f64,
}

impl SoloistConfig {
    pub fn binary(&self) -> PathBuf {
        env::var_os(BINARY_ENV_VAR)
            .map(PathBuf::from)
            .unwrap_or_else(|| super::install::installed_binary(&self.root))
    }

    fn data_dir(&self) -> PathBuf {
        self.root.join("data")
    }

    /// Where Soloist keeps the key that `store_key` hands over.
    fn stored_key_path(&self) -> PathBuf {
        self.data_dir().join("credentials").join("api_key")
    }

    fn log_path(&self) -> PathBuf {
        self.root.join("soloist.log")
    }

    fn read_number<T: std::str::FromStr>(&self, runtime_file: &str) -> Option<T> {
        fs::read_to_string(self.data_dir().join(runtime_file))
            .ok()?
            .trim()
            .parse()
            .ok()
    }
}

/// A running Soloist, stopped on drop.
pub struct Daemon {
    config: SoloistConfig,
    pid: Option<u32>,
    /// None if Soloist is left over from a Psst that has crashed.
    child: Option<Child>,
    port: u16,
}

impl Daemon {
    /// Start Soloist and connect to it.  Returns `None` if `is_cancelled` says
    /// so while waiting.
    pub fn start(
        config: &SoloistConfig,
        is_cancelled: impl Fn() -> bool,
    ) -> Result<Option<(Self, Socket)>, Error> {
        if let Some(port) = config.read_number("ws.port") {
            if let Ok(socket) = connect(port) {
                log::info!("soloist: using the instance that is already running");
                let daemon = Self::new(config, config.read_number("soloist.pid"), None, port);
                return Ok(Some((daemon, socket)));
            }
        }

        let child = spawn(config)?;
        let mut daemon = Self::new(config, Some(child.id()), Some(child), 0);
        let started_at = Instant::now();
        while started_at.elapsed() < START_TIMEOUT {
            if is_cancelled() {
                return Ok(None);
            }
            if let Some(reason) = daemon.failure() {
                return Err(reason);
            }
            if daemon.is_key_rejected() {
                return Err(Error::SoloistError(KEY_REJECTED.into()));
            }
            // Written once the server is listening.
            if let Some(port) = config.read_number("ws.port") {
                daemon.port = port;
                let socket = connect(port)?;
                return Ok(Some((daemon, socket)));
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err(Error::SoloistError(
            "Spotify Soloist took too long to start.".into(),
        ))
    }

    fn new(config: &SoloistConfig, pid: Option<u32>, child: Option<Child>, port: u16) -> Self {
        // Zero and one address process groups and the init process.
        let pid = pid.filter(|pid| *pid > 1);
        stop_at_exit(pid);
        Self {
            config: config.clone(),
            pid,
            child,
            port,
        }
    }

    pub fn reconnect(&self) -> Result<Socket, Error> {
        connect(self.port)
    }

    /// Why Soloist cannot be used any longer, if that is the case.
    pub fn failure(&mut self) -> Option<Error> {
        let status = match self.child.as_mut()?.try_wait() {
            Ok(status) => status?,
            Err(err) => return Some(err.into()),
        };
        let log = fs::read_to_string(self.config.log_path()).unwrap_or_default();
        Some(Error::SoloistError(
            explain_exit(status, &log).unwrap_or_else(|| {
                format!(
                    "Spotify Soloist stopped unexpectedly ({status}). See {}.",
                    self.config.log_path().display()
                )
            }),
        ))
    }

    /// Soloist may keep running with a key that Spotify does not accept.
    pub fn is_key_rejected(&self) -> bool {
        fs::read_to_string(self.config.log_path()).is_ok_and(|log| log.contains(LOG_LOGIN_FAILED))
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        stop_at_exit(None);
        if let Some(pid) = self.pid {
            // Let it clean up after itself first.
            terminate(pid);
        }
        // It is stored anew with every start.
        let _ = fs::remove_file(self.config.stored_key_path());
        let Some(child) = self.child.as_mut() else {
            return;
        };
        let stopping_since = Instant::now();
        while stopping_since.elapsed() < STOP_TIMEOUT {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        log::warn!("soloist: did not stop in time, killing it");
        let _ = child.kill();
        let _ = child.wait();
    }
}

const LOG_LOGIN_FAILED: &str = "login failed";
const LOG_EXPIRED: [&str; 2] = ["client expired", "build expired"];
const LOG_ALREADY_RUNNING: &str = "another session is running";

pub const KEY_REJECTED: &str =
    "Spotify rejected the Soloist API key. Check it in the account preferences.";

fn explain_exit(status: ExitStatus, log: &str) -> Option<String> {
    let is_expired = status.code() == Some(EXIT_CODE_EXPIRED)
        || LOG_EXPIRED.iter().any(|message| log.contains(message));
    let reason = if is_expired {
        "This version of Spotify Soloist has expired. Update it in the account preferences."
    } else if log.contains(LOG_LOGIN_FAILED) {
        KEY_REJECTED
    } else if log.contains(LOG_ALREADY_RUNNING) {
        "Another Spotify Soloist is already using Psst's Soloist folder."
    } else {
        return None;
    };
    Some(reason.into())
}

fn spawn(config: &SoloistConfig) -> Result<Child, Error> {
    let binary = config.binary();
    if !binary.is_file() {
        return Err(Error::SoloistError(
            "Spotify Soloist is not installed. Download it in the account preferences.".into(),
        ));
    }
    let data_dir = config.data_dir();
    fs::create_dir_all(&data_dir)?;
    fs::create_dir_all(&config.cache_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&data_dir, fs::Permissions::from_mode(0o700))?;
    }
    // A Soloist that was killed leaves these behind.
    for runtime_file in ["ws.addr", "ws.port", "soloist.pid"] {
        let _ = fs::remove_file(data_dir.join(runtime_file));
    }
    store_key(config)?;
    let log = fs::File::create(config.log_path())?;

    let mut command = command(&binary);
    command
        .args(["--device-name", DEVICE_NAME])
        .args(["--ws", "127.0.0.1:0"])
        .args(["--initial-volume", &percent(config.volume).to_string()])
        .arg("--data-dir")
        .arg(&data_dir)
        .arg("--cache-dir")
        .arg(&config.cache_dir)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    log::info!("soloist: starting {}", binary.display());
    Ok(command.spawn()?)
}

/// Hand the key over through stdin.  Other programs could read it from the
/// arguments of the process.
fn store_key(config: &SoloistConfig) -> Result<(), Error> {
    let mut child = command(&config.binary())
        .arg("setup-api-key")
        .arg("--data-dir")
        .arg(config.data_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // Fails if Soloist has quit already, and its exit code tells why.
        let _ = writeln!(stdin, "{}", config.api_key);
    }
    let output = child.wait_with_output()?;
    if output.status.success() {
        return Ok(());
    }
    let message = String::from_utf8_lossy(&output.stderr);
    log::error!("soloist: cannot store the API key: {}", message.trim());
    Err(Error::SoloistError(
        explain_exit(output.status, &message).unwrap_or_else(|| {
            "Spotify Soloist did not take the API key. Check the key and update Soloist in the \
             account preferences."
                .into()
        }),
    ))
}

fn command(binary: &Path) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(binary);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn connect(port: u16) -> Result<Socket, Error> {
    let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port))?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let (socket, _) = tungstenite::client(format!("ws://127.0.0.1:{port}/"), stream)
        .map_err(|err| Error::SoloistError(format!("Cannot connect to Spotify Soloist: {err}")))?;
    socket.get_ref().set_read_timeout(Some(READ_TIMEOUT))?;
    Ok(socket)
}

pub fn percent(volume: f64) -> u8 {
    (volume.clamp(0.0, 1.0) * 100.0).round() as u8
}

fn terminate(pid: u32) {
    #[cfg(unix)]
    // SAFETY: Sending a signal does not touch our memory.
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGTERM);
    }
    #[cfg(not(unix))]
    let _ = Command::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .status();
}

/// The music must not go on after Psst has quit, and macOS ends applications
/// with `exit`, which does not run destructors.
fn stop_at_exit(pid: Option<u32>) {
    static RUNNING: AtomicU32 = AtomicU32::new(0);
    static REGISTER: Once = Once::new();

    extern "C" fn stop_running() {
        let pid = RUNNING.swap(0, Ordering::SeqCst);
        if pid != 0 {
            terminate(pid);
        }
    }

    REGISTER.call_once(|| {
        // SAFETY: `stop_running` does not unwind and uses only static data.
        unsafe {
            libc::atexit(stop_running);
        }
    });
    RUNNING.store(pid.unwrap_or(0), Ordering::SeqCst);
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn hands_over_the_key_without_arguments() {
        let root = tempfile::tempdir().unwrap();
        let config = SoloistConfig {
            root: root.path().into(),
            cache_dir: root.path().join("cache"),
            api_key: "secret".into(),
            volume: 0.5,
        };
        let binary = super::super::install::installed_binary(root.path());
        fs::create_dir_all(binary.parent().unwrap()).unwrap();
        let script = r#"#!/bin/sh
echo "$@" >> "$0.args"
if [ "$1" = setup-api-key ]; then cat > "$0.key"; fi
"#;
        fs::write(&binary, script).unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();

        spawn(&config).unwrap().wait().unwrap();

        let read = |extension| fs::read_to_string(binary.with_extension(extension)).unwrap();
        assert_eq!(read("key"), "secret\n");
        assert_eq!(read("args").lines().count(), 2);
        assert!(!read("args").contains("secret"));
    }
}
