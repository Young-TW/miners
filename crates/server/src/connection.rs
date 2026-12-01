use std::sync::Arc;

use miners_protocol::{
    read_frame_async, write_frame_async, ClientMessage, ServerMessage, PROTOCOL_VERSION,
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
    let hello = match timeout(
        HANDSHAKE_TIMEOUT,
        read_frame_async::<ClientMessage, _>(&mut read),
    )
    .await
    {
        Ok(Ok(ClientMessage::Hello { version, connect })) if version == PROTOCOL_VERSION => connect,
        Ok(Ok(ClientMessage::Hello { .. })) => {
            send_initial_error(
                &mut write,
                format!("protocol mismatch; this server speaks version {PROTOCOL_VERSION}"),
            )
            .await;
            return;
        }
        Ok(Ok(_)) => {
            send_initial_error(&mut write, "the first message must be Hello".into()).await;
            return;
        }
        _ => return,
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
    let writer = tokio::spawn(write_messages(
        write,
        incoming,
        writer_commands,
        player,
        connection,
    ));
    loop {
        tokio::select! {
            biased;
            _ = &mut shutdown => break,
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
    // The peer is gone or this connection was explicitly superseded/pruned. Cancel the writer
    // too, so a blocked socket write cannot leave a detached task holding the old socket open.
    writer.abort();
    let _ = writer.await;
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
