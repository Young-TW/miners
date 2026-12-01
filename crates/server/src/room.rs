use std::{collections::HashMap, sync::Arc, time::Duration};

use miners_core::{GamePhase, Match, PlayerId};
use miners_protocol::{ClientMessage, Connect, ServerMessage};
use rand::{rngs::OsRng, Rng};
use tokio::{
    sync::{mpsc, oneshot},
    time::{sleep_until, Instant},
};

use crate::registry::Rooms;

pub const ROOM_GRACE_PERIOD: Duration = Duration::from_secs(30);
pub(crate) const OUTBOUND_CAPACITY: usize = 256;

struct Connection {
    id: u64,
    outbound: mpsc::Sender<ServerMessage>,
}

pub(crate) enum Command {
    Connect {
        connect: Connect,
        connection: u64,
        outbound: mpsc::Sender<ServerMessage>,
        reply: oneshot::Sender<Result<ServerMessage, String>>,
    },
    Packet {
        player: PlayerId,
        connection: u64,
        message: ClientMessage,
    },
    Disconnect {
        player: PlayerId,
        connection: u64,
    },
}

pub(crate) struct Room {
    code: String,
    game: Match,
    rooms: Arc<Rooms>,
    registry_id: u64,
    host: PlayerId,
    next_player: PlayerId,
    sessions: HashMap<u64, PlayerId>,
    connections: HashMap<PlayerId, Connection>,
}

impl Room {
    pub fn new(code: String, game: Match, rooms: Arc<Rooms>, registry_id: u64) -> Self {
        Self {
            code,
            game,
            rooms,
            registry_id,
            host: 0,
            next_player: 1,
            sessions: HashMap::new(),
            connections: HashMap::new(),
        }
    }

    pub async fn run(mut self, mut commands: mpsc::Receiver<Command>) {
        let mut empty_since: Option<Instant> = None;
        loop {
            let cleanup_deadline = empty_since;
            let cleanup = async move {
                match cleanup_deadline {
                    Some(since) => sleep_until(since + ROOM_GRACE_PERIOD).await,
                    None => std::future::pending::<()>().await,
                }
            };
            tokio::pin!(cleanup);
            tokio::select! {
                command = commands.recv() => {
                    let Some(command) = command else { break; };
                    match command {
                        Command::Connect { connect, connection, outbound, reply } => {
                            let result = self.connect(connect, connection, outbound);
                            let _ = reply.send(result);
                        }
                        Command::Packet { player, connection, message } => {
                            self.packet(player, connection, message);
                        }
                        Command::Disconnect { player, connection } => {
                            self.disconnect(player, connection);
                        }
                    }
                }
                _ = &mut cleanup => {
                    self.rooms.remove(&self.code, self.registry_id);
                    break;
                }
            }
            if self.connections.is_empty() {
                empty_since.get_or_insert_with(Instant::now);
            } else {
                empty_since = None;
            }
        }
    }

    fn connect(
        &mut self,
        connect: Connect,
        connection_id: u64,
        outbound: mpsc::Sender<ServerMessage>,
    ) -> Result<ServerMessage, String> {
        let Connect::Join {
            player_name,
            session,
            ..
        } = connect
        else {
            return Err("invalid room connection".into());
        };

        let (player, token) = if let Some(token) = session {
            let player = self
                .sessions
                .get(&token)
                .copied()
                .ok_or("reconnect session is invalid or expired")?;
            if self.connections.contains_key(&player) {
                return Err("player is already connected".into());
            }
            self.game
                .set_player_connected(player, true)
                .map_err(|error| error.to_string())?;
            (player, token)
        } else {
            if self.game.phase() != GamePhase::Lobby {
                return Err(
                    "round already started; new players must wait for the next room".into(),
                );
            }
            let team = self
                .game
                .roster()
                .1
                .first()
                .map(|team| team.id)
                .unwrap_or(1);
            if self.game.roster().1.is_empty() {
                self.game
                    .add_team(1, "Team 1")
                    .map_err(|error| error.to_string())?;
            }
            let player = self.next_player;
            self.next_player = self
                .next_player
                .checked_add(1)
                .ok_or("player id space exhausted")?;
            self.game
                .add_player(player, player_name, team)
                .map_err(|error| error.to_string())?;
            let token = self.new_session();
            self.sessions.insert(token, player);
            (player, token)
        };

        self.connections.insert(
            player,
            Connection {
                id: connection_id,
                outbound,
            },
        );
        if self.host == 0 || !self.connections.contains_key(&self.host) {
            self.host = player;
        }
        let welcome = ServerMessage::Welcome {
            player,
            host: self.host,
            session: token,
            snapshot: self.game.snapshot(self.code.clone()),
        };
        self.broadcast_roster();
        Ok(welcome)
    }

    fn packet(&mut self, player: PlayerId, connection: u64, message: ClientMessage) {
        if self.connections.get(&player).map(|entry| entry.id) != Some(connection) {
            return;
        }
        let request_id = match &message {
            ClientMessage::Action { request_id, .. } => Some(*request_id),
            _ => None,
        };
        let result = self.apply_packet(player, message);
        if let Err(message) = result {
            self.send(
                player,
                ServerMessage::Error {
                    request_id,
                    message,
                },
            );
        }
    }

    fn apply_packet(&mut self, player: PlayerId, message: ClientMessage) -> Result<(), String> {
        match message {
            ClientMessage::Hello { .. } => Err("connection is already initialized".into()),
            ClientMessage::SetTeam {
                player: target,
                team,
            } => {
                self.require_host_or_self(player, target)?;
                self.game
                    .set_team(target, team)
                    .map_err(|error| error.to_string())?;
                self.broadcast_roster();
                Ok(())
            }
            ClientMessage::AddTeam { name } => {
                self.require_host(player)?;
                let next = self
                    .game
                    .roster()
                    .1
                    .iter()
                    .map(|team| team.id)
                    .max()
                    .unwrap_or(0)
                    .checked_add(1)
                    .ok_or("team id space exhausted")?;
                self.game
                    .add_team(next, name)
                    .map_err(|error| error.to_string())?;
                self.broadcast_roster();
                Ok(())
            }
            ClientMessage::MakeFfa => {
                self.require_host(player)?;
                self.game.make_ffa().map_err(|error| error.to_string())?;
                self.broadcast_roster();
                Ok(())
            }
            ClientMessage::Start => {
                self.require_host(player)?;
                self.game.start().map_err(|error| error.to_string())?;
                self.broadcast_state();
                Ok(())
            }
            ClientMessage::Restart { mut config } => {
                self.require_host(player)?;
                config.validate().map_err(|error| error.to_string())?;
                config.seed ^= OsRng.gen::<u64>();
                self.game
                    .restart(config)
                    .map_err(|error| error.to_string())?;
                self.broadcast_state();
                Ok(())
            }
            ClientMessage::Action { request_id, action } => {
                let previous = self.game.revision();
                let update = self
                    .game
                    .apply(player, action)
                    .map_err(|error| error.to_string())?;
                if update.revision != previous {
                    self.broadcast(ServerMessage::Update(update));
                }
                self.send(
                    player,
                    ServerMessage::ActionAck {
                        request_id,
                        revision: self.game.revision(),
                    },
                );
                Ok(())
            }
            ClientMessage::Resync => {
                self.send(
                    player,
                    ServerMessage::State {
                        host: self.host,
                        snapshot: self.game.snapshot(self.code.clone()),
                    },
                );
                Ok(())
            }
            ClientMessage::Ping { nonce } => {
                self.send(player, ServerMessage::Pong { nonce });
                Ok(())
            }
        }
    }

    fn disconnect(&mut self, player: PlayerId, connection: u64) {
        if self.connections.get(&player).map(|entry| entry.id) != Some(connection) {
            return;
        }
        self.connections.remove(&player);
        let _ = self.game.set_player_connected(player, false);
        self.elect_host();
        if !self.connections.is_empty() {
            self.broadcast_roster();
        }
    }

    fn elect_host(&mut self) {
        if !self.connections.contains_key(&self.host) {
            self.host = self.connections.keys().next().copied().unwrap_or(0);
        }
    }

    fn require_host(&self, player: PlayerId) -> Result<(), String> {
        if player == self.host {
            Ok(())
        } else {
            Err("only the host can configure or start this room".into())
        }
    }

    fn require_host_or_self(&self, player: PlayerId, target: PlayerId) -> Result<(), String> {
        if player == self.host || player == target {
            Ok(())
        } else {
            Err("players can only change their own team".into())
        }
    }

    fn broadcast_state(&mut self) {
        self.broadcast(ServerMessage::State {
            host: self.host,
            snapshot: self.game.snapshot(self.code.clone()),
        });
    }

    fn broadcast_roster(&mut self) {
        self.broadcast(self.roster_message());
    }

    fn roster_message(&self) -> ServerMessage {
        let (players, teams) = self.game.roster();
        ServerMessage::Roster {
            revision: self.game.revision(),
            host: self.host,
            players,
            teams,
        }
    }

    fn broadcast(&mut self, message: ServerMessage) {
        let mut message = message;
        loop {
            let mut lagged = Vec::new();
            for (&player, connection) in &self.connections {
                if connection.outbound.try_send(message.clone()).is_err() {
                    lagged.push(player);
                }
            }
            if lagged.is_empty() {
                break;
            }
            // Every iteration disconnects at least one peer. A replacement roster is sent after
            // pruning so a slow socket cannot leave stale presence data on the other clients.
            for player in lagged {
                self.connections.remove(&player);
                let _ = self.game.set_player_connected(player, false);
            }
            self.elect_host();
            if self.connections.is_empty() {
                break;
            }
            message = self.roster_message();
        }
    }

    fn send(&self, player: PlayerId, message: ServerMessage) {
        if let Some(connection) = self.connections.get(&player) {
            let _ = connection.outbound.try_send(message);
        }
    }

    fn new_session(&self) -> u64 {
        loop {
            let token = OsRng.gen::<u64>();
            if token != 0 && !self.sessions.contains_key(&token) {
                return token;
            }
        }
    }
}
