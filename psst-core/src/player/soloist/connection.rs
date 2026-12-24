//! The thread that talks to Soloist.

use std::{
    io,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use crossbeam_channel::{Receiver, Sender, TryRecvError};

use crate::error::Error;

use super::{
    super::PlayerEvent,
    daemon::{Daemon, Socket, SoloistConfig, KEY_REJECTED},
    protocol::{Command, Message},
    SoloistEvent,
};

const TICK: Duration = Duration::from_secs(1);
const RECONNECT_ATTEMPTS: usize = 5;

pub fn spawn(
    config: SoloistConfig,
    commands: Receiver<Command>,
    events: Sender<PlayerEvent>,
) -> JoinHandle<()> {
    thread::spawn(move || loop {
        let send = |event| events.send(PlayerEvent::Soloist(event)).is_ok();
        send(SoloistEvent::Starting);
        match serve(&config, &commands, &send) {
            Ok(()) => return,
            Err(err) => {
                log::error!("soloist: {err}");
                send(SoloistEvent::Failed(err.to_string()));
            }
        }
        // Try again as soon as somebody wants to play something.
        if commands.recv().is_err() {
            return;
        }
    })
}

/// Run Soloist until the player is dropped or something fails.
fn serve(
    config: &SoloistConfig,
    commands: &Receiver<Command>,
    send: &dyn Fn(SoloistEvent) -> bool,
) -> Result<(), Error> {
    // Until it hears from Soloist the player sends nothing but wake-ups, so no
    // command gets lost here.
    let is_cancelled = || matches!(commands.try_recv(), Err(TryRecvError::Disconnected));
    let Some((mut daemon, mut socket)) = Daemon::start(config, is_cancelled)? else {
        return Ok(());
    };
    let mut logged_in = false;
    let mut last_tick = Instant::now();
    loop {
        let (pending, is_connected) = drain(commands);
        if !is_connected {
            return Ok(());
        }
        let mut sent = Ok(());
        for message in pending.iter().filter_map(Command::to_message) {
            sent = socket.send(tungstenite::Message::Text(message));
            if sent.is_err() {
                break;
            }
        }
        let received = match sent {
            Ok(()) => socket.read(),
            Err(err) => Err(err),
        };

        match received {
            Ok(tungstenite::Message::Text(text)) => match serde_json::from_str(&text) {
                Ok(message) => {
                    if let Message::AuthState { logged_in: now } = message {
                        logged_in = now;
                    }
                    send(SoloistEvent::Message(message));
                }
                Err(err) => log::warn!("soloist: cannot read message: {err}"),
            },
            Ok(_) => {}
            Err(tungstenite::Error::Io(err)) if is_timeout(&err) => {}
            Err(err) => {
                log::warn!("soloist: connection lost: {err}");
                socket = reconnect(&mut daemon)?;
            }
        }

        if last_tick.elapsed() >= TICK {
            last_tick = Instant::now();
            if let Some(reason) = daemon.failure() {
                return Err(reason);
            }
            if !logged_in && daemon.is_key_rejected() {
                return Err(Error::SoloistError(KEY_REJECTED.into()));
            }
            send(SoloistEvent::Tick);
        }
    }
}

/// All waiting commands, and whether there may be more.  Dragging the volume
/// slider produces plenty, of which only the last one matters.
fn drain(commands: &Receiver<Command>) -> (Vec<Command>, bool) {
    let mut pending = Vec::new();
    loop {
        match commands.try_recv() {
            Ok(command) => {
                if matches!(command, Command::SetVolume(_)) {
                    pending.retain(|earlier| !matches!(earlier, Command::SetVolume(_)));
                }
                pending.push(command);
            }
            Err(TryRecvError::Empty) => return (pending, true),
            Err(TryRecvError::Disconnected) => return (pending, false),
        }
    }
}

fn reconnect(daemon: &mut Daemon) -> Result<Socket, Error> {
    let mut last_error = Error::ConnectionFailed;
    for _ in 0..RECONNECT_ATTEMPTS {
        thread::sleep(Duration::from_millis(200));
        if let Some(reason) = daemon.failure() {
            return Err(reason);
        }
        match daemon.reconnect() {
            Ok(socket) => return Ok(socket),
            Err(err) => last_error = err,
        }
    }
    Err(last_error)
}

fn is_timeout(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}
