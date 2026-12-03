//! Blocking-socket client isolated on dedicated reader/writer threads.
//!
//! With `TCP_NODELAY`, each action is flushed immediately without Tokio runtime work on the GUI
//! thread. The UI receives a repaint notification as soon as a decoded message is queued.

use std::{
    net::{Shutdown, TcpStream},
    sync::mpsc::{self, Receiver, SyncSender, TrySendError},
    thread,
    time::Duration,
};

use miners_protocol::{
    read_frame, write_frame, ClientMessage, Connect, ServerMessage, PROTOCOL_VERSION,
};

const OUTBOUND_QUEUE: usize = 256;
const EVENT_QUEUE: usize = 1_024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(8);

#[derive(Debug)]
pub enum NetworkEvent {
    Message(Box<ServerMessage>),
    Disconnected(String),
}

pub struct Connection {
    outbound: SyncSender<ClientMessage>,
    events: Receiver<NetworkEvent>,
}

impl Connection {
    pub fn connect(
        address: String,
        connect: Connect,
        repaint: impl Fn() + Send + Sync + 'static + Clone,
    ) -> Self {
        let (outbound, receiver) = mpsc::sync_channel(OUTBOUND_QUEUE);
        let (sender, events) = mpsc::sync_channel(EVENT_QUEUE);
        thread::Builder::new()
            .name("miners-net-writer".into())
            .spawn(move || run_connection(address, connect, receiver, sender, repaint))
            .expect("cannot spawn network thread");
        Self { outbound, events }
    }

    pub fn send(&self, message: ClientMessage) -> Result<(), String> {
        match self.outbound.try_send(message) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => Err("outgoing action queue is full".into()),
            Err(TrySendError::Disconnected(_)) => Err("connection is closed".into()),
        }
    }

    pub fn try_recv(&self) -> Option<NetworkEvent> {
        self.events.try_recv().ok()
    }

    /// Blocking receive helper for embedding and headless integration tests. The native GUI uses
    /// [`Connection::try_recv`] instead, so rendering never waits for the network.
    pub fn recv_timeout(&self, duration: Duration) -> Result<NetworkEvent, mpsc::RecvTimeoutError> {
        self.events.recv_timeout(duration)
    }
}

fn run_connection(
    address: String,
    connect: Connect,
    outbound: Receiver<ClientMessage>,
    events: SyncSender<NetworkEvent>,
    repaint: impl Fn() + Send + Sync + 'static + Clone,
) {
    let socket = match resolve_and_connect(&address) {
        Ok(socket) => socket,
        Err(error) => {
            emit(&events, &repaint, NetworkEvent::Disconnected(error));
            return;
        }
    };
    let mut writer = socket;
    if let Err(error) = writer.set_nodelay(true) {
        emit(
            &events,
            &repaint,
            NetworkEvent::Disconnected(error.to_string()),
        );
        return;
    }
    let hello = ClientMessage::Hello {
        version: PROTOCOL_VERSION,
        connect,
    };
    if let Err(error) = write_frame(&mut writer, &hello) {
        emit(
            &events,
            &repaint,
            NetworkEvent::Disconnected(error.to_string()),
        );
        return;
    }
    match read_frame::<ServerMessage, _>(&mut writer) {
        Ok(message @ ServerMessage::Welcome { .. }) => {
            if !emit(&events, &repaint, NetworkEvent::Message(Box::new(message))) {
                return;
            }
        }
        Ok(ServerMessage::Error { message, .. }) => {
            emit(&events, &repaint, NetworkEvent::Disconnected(message));
            return;
        }
        Ok(_) => {
            emit(
                &events,
                &repaint,
                NetworkEvent::Disconnected("server did not send a Welcome message".into()),
            );
            return;
        }
        Err(error) => {
            emit(
                &events,
                &repaint,
                NetworkEvent::Disconnected(error.to_string()),
            );
            return;
        }
    }

    let mut reader = match writer.try_clone() {
        Ok(reader) => reader,
        Err(error) => {
            emit(
                &events,
                &repaint,
                NetworkEvent::Disconnected(error.to_string()),
            );
            return;
        }
    };
    let reader_events = events.clone();
    let reader_repaint = repaint.clone();
    let reader_shutdown = match reader.try_clone() {
        Ok(socket) => socket,
        Err(error) => {
            emit(
                &events,
                &repaint,
                NetworkEvent::Disconnected(error.to_string()),
            );
            return;
        }
    };
    let reader_thread = thread::Builder::new()
        .name("miners-net-reader".into())
        .spawn(move || loop {
            match read_frame::<ServerMessage, _>(&mut reader) {
                Ok(message) => {
                    if !emit(
                        &reader_events,
                        &reader_repaint,
                        NetworkEvent::Message(Box::new(message)),
                    ) {
                        return;
                    }
                }
                Err(error) => {
                    let message = if error.to_string().contains("early eof") {
                        "server closed the connection".to_owned()
                    } else {
                        error.to_string()
                    };
                    emit(
                        &reader_events,
                        &reader_repaint,
                        NetworkEvent::Disconnected(message),
                    );
                    let _ = reader_shutdown.shutdown(Shutdown::Both);
                    return;
                }
            }
        })
        .expect("cannot spawn network reader");

    for message in outbound {
        if let Err(error) = write_frame(&mut writer, &message) {
            emit(
                &events,
                &repaint,
                NetworkEvent::Disconnected(error.to_string()),
            );
            break;
        }
    }
    let _ = writer.shutdown(Shutdown::Both);
    drop(writer);
    let _ = reader_thread.join();
}

fn resolve_and_connect(address: &str) -> Result<TcpStream, String> {
    use std::net::ToSocketAddrs;

    let addresses = address
        .to_socket_addrs()
        .map_err(|error| format!("cannot resolve {address}: {error}"))?;
    let mut last_error = "address resolved to no endpoints".to_owned();
    for address in addresses {
        match TcpStream::connect_timeout(&address, CONNECT_TIMEOUT) {
            Ok(socket) => return Ok(socket),
            Err(error) => last_error = format!("cannot connect to {address}: {error}"),
        }
    }
    Err(last_error)
}

fn emit(sender: &SyncSender<NetworkEvent>, repaint: &impl Fn(), event: NetworkEvent) -> bool {
    let sent = sender.send(event).is_ok();
    if sent {
        repaint();
    }
    sent
}

#[cfg(test)]
mod tests {
    use miners_core::{Action, GameConfig, GamePhase};

    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn native_connection_plays_against_real_server() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(miners_server::run(listener));
        let connection = Connection::connect(
            address.to_string(),
            Connect::Create {
                player_name: "Headless GUI client".into(),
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

        wait_for(&connection, |message| {
            matches!(message, ServerMessage::Welcome { .. })
        });
        connection.send(ClientMessage::Start).unwrap();
        wait_for(&connection, |message| {
            matches!(
                message,
                ServerMessage::State { snapshot, .. } if snapshot.phase == GamePhase::Playing
            )
        });
        connection
            .send(ClientMessage::Action {
                request_id: 77,
                action: Action::Reveal { index: 27 },
            })
            .unwrap();
        wait_for(&connection, |message| {
            matches!(
                message,
                ServerMessage::Update(update) if !update.cells.is_empty()
            )
        });
        wait_for(&connection, |message| {
            matches!(message, ServerMessage::ActionAck { request_id: 77, .. })
        });
        drop(connection);
        server.abort();
    }

    fn wait_for(connection: &Connection, predicate: impl Fn(&ServerMessage) -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            let event = connection
                .recv_timeout(remaining)
                .expect("network test timed out");
            match event {
                NetworkEvent::Message(message) if predicate(&message) => return,
                NetworkEvent::Message(_) => {}
                NetworkEvent::Disconnected(error) => panic!("connection failed: {error}"),
            }
        }
    }
}
