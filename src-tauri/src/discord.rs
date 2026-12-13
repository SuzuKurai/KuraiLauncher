//! Discord Rich Presence en un hilo dedicado con reintento cada 15 s
//! (Discord cerrado no bloquea el launcher, igual que en Electron).

use discord_rich_presence::{activity, DiscordIpc, DiscordIpcClient};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const DISCORD_CLIENT_ID: &str = "1509574161603887124";

#[derive(Debug, Clone)]
pub struct PresenceUpdate {
    pub details: String,
    pub state: String,
}

#[derive(Clone)]
pub struct DiscordHandle {
    tx: Sender<PresenceUpdate>,
}

impl DiscordHandle {
    pub fn set(&self, details: impl Into<String>, state: impl Into<String>) {
        let _ = self.tx.send(PresenceUpdate {
            details: details.into(),
            state: state.into(),
        });
    }
}

pub fn start() -> DiscordHandle {
    let (tx, rx) = channel::<PresenceUpdate>();
    std::thread::spawn(move || run(rx));
    DiscordHandle { tx }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[allow(unused_assignments)]
fn run(rx: Receiver<PresenceUpdate>) {
    let mut client: Option<DiscordIpcClient> = None;
    let mut start_timestamp: i64 = 0;
    let mut current = PresenceUpdate {
        details: "En el menú principal".to_string(),
        state: String::new(),
    };

    loop {
        if client.is_none() {
            let mut c = match DiscordIpcClient::new(DISCORD_CLIENT_ID) {
                Ok(c) => c,
                Err(_) => {
                    match rx.recv_timeout(Duration::from_secs(15)) {
                        Ok(u) => {
                            current = u;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    continue;
                }
            };
            match c.connect() {
                Ok(()) => {
                    eprintln!("[DISCORD RPC] Conectado");
                    start_timestamp = now_ms();
                    client = Some(c);
                    if let Err(e) = apply(client.as_mut().unwrap(), &current, start_timestamp) {
                        eprintln!("[DISCORD RPC] Error aplicando presencia: {e}");
                        client = None;
                    }
                }
                Err(_) => {
                    // Discord no abierto: reintentar en 15 s sin bloquear la UI.
                    match rx.recv_timeout(Duration::from_secs(15)) {
                        Ok(u) => {
                            current = u;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    }
                    continue;
                }
            }
        }

        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(u) => {
                current = u;
                start_timestamp = now_ms();
                if let Some(c) = client.as_mut() {
                    if let Err(e) = apply(c, &current, start_timestamp) {
                        eprintln!("[DISCORD RPC] Error actualizando actividad: {e}");
                        client = None;
                    }
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

fn apply(
    client: &mut DiscordIpcClient,
    u: &PresenceUpdate,
    start_ts: i64,
) -> Result<(), Box<dyn std::error::Error>> {
    let activity = activity::Activity::new()
        .details(&u.details)
        .state(&u.state)
        .assets(
            activity::Assets::new()
                .large_image("logo_grande")
                .large_text("Kurai Launcher"),
        )
        .timestamps(activity::Timestamps::new().start(start_ts));
    client.set_activity(activity)
}
