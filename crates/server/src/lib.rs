//! Authoritative Miners server.
//!
//! Each room is an actor with a serialized command queue. Connections perform I/O in separate
//! Tokio tasks and never hold a global game-state lock while writing to a socket.

mod connection;
mod registry;
mod room;

use std::{sync::Arc, time::Duration};

use tokio::{net::TcpListener, sync::Semaphore};

pub use room::ROOM_GRACE_PERIOD;

const MAX_CONNECTIONS: usize = 4_096;

pub async fn run(listener: TcpListener) -> std::io::Result<()> {
    let rooms = Arc::new(registry::Rooms::default());
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut next_connection = 1_u64;
    loop {
        let (stream, peer) = listener.accept().await?;
        let permit = match permits.clone().try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => {
                eprintln!("connection limit reached; refusing {peer}");
                drop(stream);
                continue;
            }
        };
        if let Err(error) = stream.set_nodelay(true) {
            eprintln!("cannot enable TCP_NODELAY for {peer}: {error}");
            continue;
        }
        // A connection permit is held for the full lifetime of the I/O task.
        let rooms = rooms.clone();
        let connection = next_connection;
        next_connection = next_connection.wrapping_add(1);
        tokio::spawn(async move {
            let _permit = permit;
            connection::serve(stream, rooms, connection).await;
        });
    }
}

/// Duration used for handshake timeouts by both production and integration tests.
pub(crate) const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
