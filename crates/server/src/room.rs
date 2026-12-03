use std::{collections::HashMap, sync::Arc, time::Duration};

use miners_core::{GamePhase, Match, MatchUpdate, PlayerId};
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
    shutdown: oneshot::Sender<()>,
}

pub(crate) enum Command {
    Connect {
        connect: Connect,
        connection: u64,
        outbound: mpsc::Sender<ServerMessage>,
        shutdown: oneshot::Sender<()>,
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
                        Command::Connect { connect, connection, outbound, shutdown, reply } => {
                            let result = self.connect(connect, connection, outbound, shutdown);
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
        shutdown: oneshot::Sender<()>,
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

        if let Some(previous) = self.connections.insert(
            player,
            Connection {
                id: connection_id,
                outbound,
                shutdown,
            },
        ) {
            // A valid session atomically replaces even a half-open socket. Its delayed packets
            // and Disconnect are ignored because they carry the superseded connection id.
            let _ = previous.shutdown.send(());
        }
        if self.host == 0 || !self.connections.contains_key(&self.host) {
            self.host = player;
        }
        let welcome = ServerMessage::Welcome {
            player,
            host: self.host,
            session: token,
            snapshot: self.game.snapshot_for(self.code.clone(), player),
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
                    self.broadcast_update(update);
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
                        snapshot: self.game.snapshot_for(self.code.clone(), player),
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
        self.prune_connections(&[player]);
        if !self.connections.is_empty() {
            self.broadcast_roster();
        }
    }

    fn prune_connections(&mut self, players: &[PlayerId]) {
        let mut removed = Vec::with_capacity(players.len());
        for &player in players {
            if let Some(connection) = self.connections.remove(&player) {
                let _ = connection.shutdown.send(());
                removed.push(player);
            }
        }
        if removed.is_empty() {
            return;
        }
        let _ = self.game.set_players_connected(&removed, false);
        self.elect_host();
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
        let players: Vec<PlayerId> = self.connections.keys().copied().collect();
        for player in players {
            self.send(
                player,
                ServerMessage::State {
                    host: self.host,
                    snapshot: self.game.snapshot_for(self.code.clone(), player),
                },
            );
        }
    }

    fn broadcast_update(&mut self, update: MatchUpdate) {
        if update.board_team.is_none() {
            self.broadcast(ServerMessage::Update(update));
            return;
        }
        let players: Vec<PlayerId> = self.connections.keys().copied().collect();
        for player in players {
            self.send(
                player,
                ServerMessage::Update(self.game.update_for(&update, player)),
            );
        }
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
            self.prune_connections(&lagged);
            if self.connections.is_empty() {
                break;
            }
            message = self.roster_message();
        }
    }

    fn send(&mut self, player: PlayerId, message: ServerMessage) {
        let failed = self
            .connections
            .get(&player)
            .is_some_and(|connection| connection.outbound.try_send(message).is_err());
        if failed {
            self.prune_connections(&[player]);
            if !self.connections.is_empty() {
                self.broadcast_roster();
            }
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

#[cfg(test)]
mod tests {
    use miners_core::GameConfig;

    use super::*;

    fn room() -> Room {
        let game = Match::new(GameConfig {
            width: 8,
            height: 8,
            mines: 8,
            seed: 1,
            ..GameConfig::default()
        })
        .unwrap();
        Room::new("ABC234".into(), game, Arc::new(Rooms::default()), 1)
    }

    fn join(
        room: &mut Room,
        name: &str,
        connection: u64,
    ) -> (PlayerId, mpsc::Receiver<ServerMessage>) {
        let (outbound, incoming) = mpsc::channel(OUTBOUND_CAPACITY);
        let (shutdown, _shutdown_signal) = oneshot::channel();
        let welcome = room
            .connect(
                Connect::Join {
                    room: room.code.clone(),
                    player_name: name.into(),
                    session: None,
                },
                connection,
                outbound,
                shutdown,
            )
            .unwrap();
        let ServerMessage::Welcome { player, .. } = welcome else {
            panic!("expected Welcome");
        };
        (player, incoming)
    }

    fn drain(receiver: &mut mpsc::Receiver<ServerMessage>) {
        while receiver.try_recv().is_ok() {}
    }

    fn fill(room: &Room, player: PlayerId) {
        let outbound = room.connections[&player].outbound.clone();
        while outbound.try_send(ServerMessage::Pong { nonce: 0 }).is_ok() {}
    }

    #[test]
    fn failed_targeted_send_prunes_peer_and_publishes_disconnect() {
        let mut room = room();
        let (host, mut host_incoming) = join(&mut room, "Host", 1);
        let (guest, mut guest_incoming) = join(&mut room, "Guest", 2);
        drain(&mut host_incoming);
        drain(&mut guest_incoming);
        fill(&room, host);
        let previous = room.game.revision();

        room.packet(host, 1, ClientMessage::Resync);

        assert!(!room.connections.contains_key(&host));
        assert_eq!(room.host, guest);
        let message = guest_incoming.try_recv().unwrap();
        let ServerMessage::Roster {
            revision,
            host: new_host,
            players,
            ..
        } = message
        else {
            panic!("expected disconnect Roster, got {message:?}");
        };
        assert_eq!(revision, previous + 1);
        assert_eq!(new_host, guest);
        assert!(
            !players
                .iter()
                .find(|player| player.id == host)
                .unwrap()
                .connected
        );
    }

    #[test]
    fn pruning_multiple_peers_is_one_atomic_roster_revision() {
        let mut room = room();
        let (healthy, mut healthy_incoming) = join(&mut room, "Healthy", 1);
        let (slow_a, mut slow_a_incoming) = join(&mut room, "Slow A", 2);
        let (slow_b, mut slow_b_incoming) = join(&mut room, "Slow B", 3);
        drain(&mut healthy_incoming);
        drain(&mut slow_a_incoming);
        drain(&mut slow_b_incoming);
        fill(&room, slow_a);
        fill(&room, slow_b);
        let previous = room.game.revision();

        room.broadcast(ServerMessage::Pong { nonce: 9 });

        assert!(matches!(
            healthy_incoming.try_recv().unwrap(),
            ServerMessage::Pong { nonce: 9 }
        ));
        let message = healthy_incoming.try_recv().unwrap();
        let ServerMessage::Roster {
            revision, players, ..
        } = message
        else {
            panic!("expected Roster, got {message:?}");
        };
        assert_eq!(revision, previous + 1);
        assert!(room.connections.contains_key(&healthy));
        assert!(!room.connections.contains_key(&slow_a));
        assert!(!room.connections.contains_key(&slow_b));
        assert!(players
            .iter()
            .filter(|player| !player.connected)
            .all(|player| player.id == slow_a || player.id == slow_b));
    }
}
