//! Framework-neutral client lifecycle around [`ClientState`] and [`Connection`].

use std::time::{Duration, Instant};

use miners_core::Action;
use miners_protocol::{ClientMessage, Connect};

use crate::{
    net::{Connection, NetworkEvent},
    state::{ClientState, Effects},
};

const PING_INTERVAL: Duration = Duration::from_secs(2);

/// Maximum suggested delay between calls to [`ClientRuntime::poll`].
///
/// Frontends should also wake and poll immediately from their network-notification callback.
pub const TICK_INTERVAL: Duration = Duration::from_millis(500);

/// Owns all frontend-independent client behavior while leaving presentation to the caller.
///
/// The runtime is not internally synchronized: each frontend owns it on its UI/event-loop thread.
/// Socket I/O stays on dedicated threads, and `notify` can be as small as an egui repaint request,
/// a GPUI view notification, or a send into a terminal application's event channel.
#[derive(Default)]
pub struct ClientRuntime {
    state: ClientState,
    connection: Option<Connection>,
    last_connect: Option<Connect>,
    player_name: String,
    last_ping: Option<Instant>,
}

impl ClientRuntime {
    /// The latest sanitized server state and local pending/RTT information for rendering.
    pub fn state(&self) -> &ClientState {
        &self.state
    }

    /// Whether a socket worker still exists. Use `state().online` to distinguish a completed
    /// handshake from an in-progress connection.
    pub fn has_connection(&self) -> bool {
        self.connection.is_some()
    }

    pub fn can_reconnect(&self) -> bool {
        self.last_connect.is_some()
    }

    /// Starts a new socket worker and resets the previous local synchronization state.
    pub fn connect(
        &mut self,
        address: &str,
        connect: Connect,
        notify: impl Fn() + Send + Sync + 'static + Clone,
    ) {
        let address = address.trim();
        self.player_name = match &connect {
            Connect::Create { player_name, .. } | Connect::Join { player_name, .. } => {
                player_name.clone()
            }
        };
        self.last_connect = Some(connect.clone());
        self.last_ping = None;
        self.state = ClientState::default();
        self.state.status = format!("Connecting to {address}…");
        self.connection = Some(Connection::connect(address.to_owned(), connect, notify));
    }

    /// Reuses the last room and, after a successful welcome, its private session token.
    /// Returns `false` without changing state when there is no previous connection to retry.
    pub fn reconnect(
        &mut self,
        address: &str,
        notify: impl Fn() + Send + Sync + 'static + Clone,
    ) -> bool {
        let Some(connect) = self.last_connect.clone() else {
            return false;
        };
        self.connect(address, connect, notify);
        true
    }

    /// Drops the socket channels and forgets reconnect credentials and all room state.
    pub fn leave(&mut self) {
        self.connection = None;
        self.last_connect = None;
        self.player_name.clear();
        self.last_ping = None;
        self.state = ClientState::default();
    }

    /// Sends a room command, rolling back local pending bookkeeping if the queue rejects it.
    pub fn send(&mut self, message: ClientMessage) {
        let result = self
            .connection
            .as_ref()
            .ok_or_else(|| "Not connected".to_owned())
            .and_then(|connection| connection.send(message.clone()));
        if let Err(error) = result {
            self.state.cancel(&message);
            self.state.status = error;
        }
    }

    /// Queues a reveal, flag or chord with shared per-cell de-duplication and RTT tracking.
    pub fn action(&mut self, index: u32, action: Action, now: Instant) {
        if let Some(message) = self.state.begin_action(index, action, now) {
            self.send(message);
        }
    }

    /// Drains all available network events and advances resync/ping timers without blocking.
    pub fn poll(&mut self, now: Instant) {
        let mut events = Vec::new();
        if let Some(connection) = &self.connection {
            while let Some(event) = connection.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            match event {
                NetworkEvent::Message(message) => {
                    let effects = self.apply_message(*message, now);
                    self.send_effects(effects);
                }
                NetworkEvent::Disconnected(message) => {
                    self.state.mark_disconnected(message);
                    self.connection = None;
                }
            }
        }
        let effects = self.state.poll(now);
        self.send_effects(effects);
        let ping_due = match self.last_ping {
            Some(last) => now.saturating_duration_since(last) >= PING_INTERVAL,
            None => true,
        };
        if self.state.online && ping_due {
            self.last_ping = Some(now);
            let ping = self.state.begin_ping(now);
            self.send(ping);
        }
    }

    #[must_use]
    fn apply_message(&mut self, message: miners_protocol::ServerMessage, now: Instant) -> Effects {
        let effects = self.state.apply(message, now);
        if let Some((room, session)) = &effects.joined {
            self.last_ping = None;
            self.last_connect = Some(Connect::Join {
                room: room.clone(),
                player_name: self.player_name.clone(),
                session: Some(*session),
            });
        }
        effects
    }

    fn send_effects(&mut self, effects: Effects) {
        for message in effects.outbound {
            self.send(message);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use miners_core::{GameConfig, GamePhase, Match};
    use miners_protocol::ServerMessage;

    use super::*;

    #[test]
    fn welcome_replaces_reconnect_request_with_the_private_session() {
        let game = Match::new(GameConfig::default()).unwrap();
        let mut client = ClientRuntime {
            player_name: "Alice".into(),
            ..ClientRuntime::default()
        };
        let effects = client.apply_message(
            ServerMessage::Welcome {
                player: 7,
                host: 7,
                session: 42,
                snapshot: game.snapshot("ABC234"),
            },
            Instant::now(),
        );
        assert_eq!(effects.joined, Some(("ABC234".into(), 42)));
        assert_eq!(
            client.last_connect,
            Some(Connect::Join {
                room: "ABC234".into(),
                player_name: "Alice".into(),
                session: Some(42),
            })
        );
        assert!(client.can_reconnect());

        client.leave();
        assert!(!client.can_reconnect());
        assert!(client.state().snapshot.is_none());
    }

    #[test]
    fn failed_action_send_rolls_back_pending_bookkeeping() {
        let mut client = ClientRuntime::default();
        client.state.online = true;
        client.action(9, Action::Flag { index: 9 }, Instant::now());
        assert!(!client.state().is_pending(9));
        assert_eq!(client.state().status, "Not connected");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn runtime_drives_a_real_game_without_a_frontend() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(miners_server::run(listener));
        let mut client = ClientRuntime::default();
        client.connect(
            &address.to_string(),
            Connect::Create {
                player_name: "Frontend-neutral client".into(),
                config: GameConfig {
                    width: 8,
                    height: 8,
                    mines: 8,
                    seed: 21,
                    ..GameConfig::default()
                },
            },
            || {},
        );

        wait_until(&mut client, |client| client.state().online);
        client.send(ClientMessage::Start);
        wait_until(&mut client, |client| {
            client
                .state()
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.phase == GamePhase::Playing)
        });
        let index = client
            .state()
            .snapshot
            .as_ref()
            .and_then(|snapshot| snapshot.cells.first())
            .unwrap()
            .index;
        client.action(index, Action::Reveal { index }, Instant::now());
        wait_until(&mut client, |client| !client.state().is_pending(index));
        wait_until(&mut client, |client| client.state().ping_rtt.is_some());

        drop(client);
        server.abort();
    }

    fn wait_until(client: &mut ClientRuntime, mut predicate: impl FnMut(&ClientRuntime) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            client.poll(Instant::now());
            if predicate(client) {
                return;
            }
            assert!(Instant::now() < deadline, "runtime test timed out");
            thread::sleep(Duration::from_millis(5));
        }
    }
}
