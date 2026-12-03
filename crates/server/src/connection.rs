use std::sync::Arc;

use miners_protocol::{
    decode, read_frame_async, read_payload_async, write_frame_async, ClientMessage, ServerMessage,
    PROTOCOL_VERSION,
};
use tokio::{
    net::{tcp::OwnedWriteHalf, TcpStream},
    sync::mpsc,
    time::timeout,
};

use crate::{
    registry::{Attachment, Rooms},
    room::Command,
    HANDSHAKE_TIMEOUT,
};

pub async fn serve(stream: TcpStream, rooms: Arc<Rooms>, connection: u64) {
    let (mut read, mut write) = stream.into_split();
    let payload = match timeout(HANDSHAKE_TIMEOUT, read_payload_async(&mut read)).await {
        Ok(Ok(payload)) => payload,
        _ => return,
    };
    let decoded = decode::<ClientMessage>(&payload);
    let hello = match decoded {
        Ok(ClientMessage::Hello { version, connect }) if version == PROTOCOL_VERSION => connect,
        Ok(ClientMessage::Hello { .. }) => {
            send_protocol_mismatch(&mut write).await;
            return;
        }
        Ok(_) => {
            send_initial_error(&mut write, "the first message must be Hello".into()).await;
            return;
        }
        Err(_) if hello_version(&payload).is_some_and(|version| version != PROTOCOL_VERSION) => {
            // Old Hello payloads can fail before version validation when GameConfig has a
            // different schema. The enum tag and u16 version prefix are stable across versions.
            send_protocol_mismatch(&mut write).await;
            return;
        }
        Err(_) => return,
    };

    let Attachment {
        commands,
        incoming,
        welcome,
        mut shutdown,
    } = match rooms.attach(hello, connection).await {
        Ok(attachment) => attachment,
        Err(message) => {
            send_initial_error(&mut write, message).await;
            return;
        }
    };
    let ServerMessage::Welcome { player, .. } = welcome else {
        let _ = commands
            .send(Command::Disconnect {
                player: 0,
                connection,
            })
            .await;
        return;
    };
    if write_frame_async(&mut write, &welcome).await.is_err() {
        let _ = commands
            .send(Command::Disconnect { player, connection })
            .await;
        return;
    }

    let writer_commands = commands.clone();
    let mut writer = tokio::spawn(write_messages(
        write,
        incoming,
        writer_commands,
        player,
        connection,
    ));
    let mut closed_by_room = false;
    loop {
        tokio::select! {
            biased;
            _ = &mut shutdown => {
                closed_by_room = true;
                break;
            },
            message = read_frame_async::<ClientMessage, _>(&mut read) => {
                let Ok(message) = message else { break; };
                if commands
                    .send(Command::Packet {
                        player,
                        connection,
                        message,
                    })
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }
    }
    let _ = commands
        .send(Command::Disconnect { player, connection })
        .await;
    drop(commands);
    if closed_by_room {
        // Replacement/pruning must also unblock a stuck write immediately.
        writer.abort();
    } else if timeout(HANDSHAKE_TIMEOUT, &mut writer).await.is_err() {
        // A read EOF can follow valid packets whose responses are still queued. Give the writer
        // a bounded drain window, but never leave a detached task holding the old socket open.
        writer.abort();
    }
    let _ = writer.await;
}

fn hello_version(payload: &[u8]) -> Option<u16> {
    let (&tag, remaining) = payload.split_first()?;
    if tag != 0 {
        return None;
    }
    postcard::take_from_bytes::<u16>(remaining)
        .ok()
        .map(|(version, _)| version)
}

async fn send_protocol_mismatch(write: &mut OwnedWriteHalf) {
    send_initial_error(
        write,
        format!("protocol mismatch; this server speaks version {PROTOCOL_VERSION}"),
    )
    .await;
}

async fn write_messages(
    mut write: OwnedWriteHalf,
    mut incoming: mpsc::Receiver<ServerMessage>,
    commands: mpsc::Sender<Command>,
    player: u64,
    connection: u64,
) {
    while let Some(message) = incoming.recv().await {
        if write_frame_async(&mut write, &message).await.is_err() {
            let _ = commands
                .send(Command::Disconnect { player, connection })
                .await;
            return;
        }
    }
}

async fn send_initial_error(write: &mut OwnedWriteHalf, message: String) {
    let _ = write_frame_async(
        write,
        &ServerMessage::Error {
            request_id: None,
            message,
        },
    )
    .await;
}
