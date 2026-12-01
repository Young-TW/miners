use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use miners_core::{GameConfig, Match};
use miners_protocol::{Connect, ServerMessage};
use rand::{rngs::OsRng, Rng};
use tokio::sync::{mpsc, oneshot};

use crate::room::{Command, Room, OUTBOUND_CAPACITY};

type Registry = HashMap<String, Entry>;

#[derive(Clone)]
struct Entry {
    id: u64,
    sender: mpsc::Sender<Command>,
}

pub(crate) struct Attachment {
    pub commands: mpsc::Sender<Command>,
    pub incoming: mpsc::Receiver<ServerMessage>,
    pub welcome: ServerMessage,
    pub shutdown: oneshot::Receiver<()>,
}

#[derive(Default)]
pub(crate) struct Rooms {
    entries: Mutex<Registry>,
}

impl Rooms {
    pub async fn attach(
        self: &Arc<Self>,
        connect: Connect,
        connection: u64,
    ) -> Result<Attachment, String> {
        let (outbound, incoming) = mpsc::channel(OUTBOUND_CAPACITY);
        let (shutdown, shutdown_signal) = oneshot::channel();
        let (commands, connect) = match connect {
            Connect::Create {
                player_name,
                config,
            } => {
                let commands = self.create_room(config)?;
                (
                    commands,
                    Connect::Join {
                        room: String::new(),
                        player_name,
                        session: None,
                    },
                )
            }
            Connect::Join { .. } => {
                let code = room_code(&connect)?;
                let commands = self.sender(&code).ok_or("room does not exist")?;
                (commands, connect)
            }
        };

        let (reply, result) = oneshot::channel();
        commands
            .send(Command::Connect {
                connect,
                connection,
                outbound,
                shutdown,
                reply,
            })
            .await
            .map_err(|_| "room is no longer available".to_owned())?;
        let welcome = result
            .await
            .map_err(|_| "room closed while joining".to_owned())??;
        Ok(Attachment {
            commands,
            incoming,
            welcome,
            shutdown: shutdown_signal,
        })
    }

    fn create_room(
        self: &Arc<Self>,
        mut config: GameConfig,
    ) -> Result<mpsc::Sender<Command>, String> {
        config.validate().map_err(|error| error.to_string())?;
        // A host may choose an entropy seed for a themed/reproducible request, but nobody—not
        // even the host—can predict the actual private layout without the server-only salt.
        config.seed ^= OsRng.gen::<u64>();
        let game = Match::new(config).map_err(|error| error.to_string())?;
        let mut entries = self.entries.lock().expect("room registry poisoned");
        for _ in 0..100 {
            let code = generate_code();
            if entries.contains_key(&code) {
                continue;
            }
            let id = OsRng.gen::<u64>();
            let (sender, receiver) = mpsc::channel(256);
            let room = Room::new(code.clone(), game, self.clone(), id);
            entries.insert(
                code,
                Entry {
                    id,
                    sender: sender.clone(),
                },
            );
            tokio::spawn(room.run(receiver));
            return Ok(sender);
        }
        Err("could not allocate a unique room code".into())
    }

    fn sender(&self, code: &str) -> Option<mpsc::Sender<Command>> {
        self.entries
            .lock()
            .expect("room registry poisoned")
            .get(code)
            .map(|entry| entry.sender.clone())
    }

    pub fn remove(&self, code: &str, id: u64) {
        let mut entries = self.entries.lock().expect("room registry poisoned");
        if entries.get(code).is_some_and(|entry| entry.id == id) {
            entries.remove(code);
        }
    }
}

fn room_code(connect: &Connect) -> Result<String, String> {
    let Connect::Join { room, .. } = connect else {
        return Err("internal create-room normalization failed".into());
    };
    let code = room.trim().to_ascii_uppercase();
    if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return Err("room code must contain exactly 6 ASCII letters or digits".into());
    }
    Ok(code)
}

fn generate_code() -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    (0..6)
        .map(|_| ALPHABET[OsRng.gen_range(0..ALPHABET.len())] as char)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_codes_are_unambiguous_and_normalized() {
        let code = generate_code();
        assert_eq!(code.len(), 6);
        assert!(!code.contains(['0', '1', 'I', 'O']));
        let connect = Connect::Join {
            room: format!(" {} ", code.to_ascii_lowercase()),
            player_name: "Player".into(),
            session: None,
        };
        assert_eq!(room_code(&connect).unwrap(), code);
    }
}
