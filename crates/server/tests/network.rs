use std::{
    net::SocketAddr,
    time::{Duration, Instant},
};

use miners_core::{Action, GameConfig, GamePhase, MatchUpdate, RoomSnapshot};
use miners_protocol::{
    read_frame_async, write_frame_async, ClientMessage, Connect, ServerMessage, PROTOCOL_VERSION,
};
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::timeout,
};

const IO_TIMEOUT: Duration = Duration::from_secs(5);

struct TestServer {
    address: SocketAddr,
    task: JoinHandle<std::io::Result<()>>,
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct Client {
    stream: TcpStream,
    player: u64,
    session: u64,
    room: String,
}

struct ActionResult {
    revision: u64,
    updates: Vec<MatchUpdate>,
}

async fn start_server() -> TestServer {
    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("bind test server");
    let address = listener.local_addr().expect("test server address");
    let task = tokio::spawn(miners_server::run(listener));
    TestServer { address, task }
}

async fn open_stream(address: SocketAddr) -> TcpStream {
    timeout(IO_TIMEOUT, TcpStream::connect(address))
        .await
        .expect("timed out connecting to test server")
        .expect("connect to test server")
}

async fn send(stream: &mut TcpStream, message: &ClientMessage) {
    timeout(IO_TIMEOUT, write_frame_async(stream, message))
        .await
        .expect("timed out writing client message")
        .expect("write client message");
}

async fn receive(stream: &mut TcpStream) -> ServerMessage {
    timeout(IO_TIMEOUT, read_frame_async::<ServerMessage, _>(stream))
        .await
        .expect("timed out reading server message")
        .expect("read server message")
}

async fn wait_for(
    client: &mut Client,
    description: &str,
    mut predicate: impl FnMut(&ServerMessage) -> bool,
) -> ServerMessage {
    timeout(IO_TIMEOUT, async {
        loop {
            let message = read_frame_async::<ServerMessage, _>(&mut client.stream)
                .await
                .unwrap_or_else(|error| {
                    panic!("failed reading while waiting for {description}: {error}")
                });
            if predicate(&message) {
                return message;
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for {description}"))
}

async fn connect_client(address: SocketAddr, connect: Connect) -> Client {
    let mut stream = open_stream(address).await;
    send(
        &mut stream,
        &ClientMessage::Hello {
            version: PROTOCOL_VERSION,
            connect,
        },
    )
    .await;

    match receive(&mut stream).await {
        ServerMessage::Welcome {
            player,
            session,
            snapshot,
            ..
        } => Client {
            stream,
            player,
            session,
            room: snapshot.room,
        },
        other => panic!("expected Welcome after handshake, received {other:?}"),
    }
}

async fn playing_snapshot(client: &mut Client) -> RoomSnapshot {
    let message = wait_for(client, "playing State", |message| {
        matches!(
            message,
            ServerMessage::State { snapshot, .. } if snapshot.phase == GamePhase::Playing
        )
    })
    .await;
    match message {
        ServerMessage::State { snapshot, .. } => snapshot,
        _ => unreachable!("wait_for returned a non-matching message"),
    }
}

async fn receive_action_result(client: &mut Client, expected_request: u64) -> ActionResult {
    timeout(IO_TIMEOUT, async {
        let mut updates = Vec::new();
        loop {
            let message = read_frame_async::<ServerMessage, _>(&mut client.stream)
                .await
                .expect("read action response");
            match message {
                ServerMessage::Update(update) => updates.push(update),
                ServerMessage::ActionAck {
                    request_id,
                    revision,
                } if request_id == expected_request => {
                    return ActionResult { revision, updates };
                }
                ServerMessage::Error {
                    request_id,
                    message,
                } => {
                    panic!(
                        "action {expected_request} failed (error request {request_id:?}): {message}"
                    );
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for action {expected_request} ack"))
}

async fn assert_no_update_before_pong(client: &mut Client, expected_nonce: u64) {
    timeout(IO_TIMEOUT, async {
        loop {
            let message = read_frame_async::<ServerMessage, _>(&mut client.stream)
                .await
                .expect("read through Pong barrier");
            match message {
                ServerMessage::Pong { nonce } if nonce == expected_nonce => return,
                ServerMessage::Update(update) => {
                    panic!("unexpected extra board update before Pong: {update:?}");
                }
                ServerMessage::Error { message, .. } => {
                    panic!("unexpected server error before Pong: {message}");
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for Pong {expected_nonce}"));
}

fn test_config() -> GameConfig {
    GameConfig {
        width: 8,
        height: 8,
        mines: 8,
        seed: 11,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn uneven_2v2v3_teams_are_preserved_and_start_is_broadcast() {
    let server = start_server().await;
    let host = connect_client(
        server.address,
        Connect::Create {
            player_name: "P0".into(),
            config: test_config(),
        },
    )
    .await;
    let room = host.room.clone();
    let mut clients = vec![host];

    for index in 1..7 {
        clients.push(
            connect_client(
                server.address,
                Connect::Join {
                    room: room.clone(),
                    player_name: format!("P{index}"),
                    session: None,
                },
            )
            .await,
        );
    }

    let player_ids: Vec<u64> = clients.iter().map(|client| client.player).collect();
    let assignments = [1_u16, 1, 2, 2, 3, 3, 3];

    send(
        &mut clients[0].stream,
        &ClientMessage::AddTeam {
            name: "Team 2".into(),
        },
    )
    .await;
    send(
        &mut clients[0].stream,
        &ClientMessage::AddTeam {
            name: "Team 3".into(),
        },
    )
    .await;
    for (&player, &team) in player_ids.iter().zip(assignments.iter()) {
        if team != 1 {
            send(
                &mut clients[0].stream,
                &ClientMessage::SetTeam { player, team },
            )
            .await;
        }
    }
    send(&mut clients[0].stream, &ClientMessage::Start).await;

    for client in &mut clients {
        let snapshot = playing_snapshot(client).await;
        assert_eq!(snapshot.players.len(), 7);
        assert!(snapshot.players.iter().all(|player| player.connected));
        for (&player_id, &expected_team) in player_ids.iter().zip(assignments.iter()) {
            let player = snapshot
                .players
                .iter()
                .find(|player| player.id == player_id)
                .expect("player in started snapshot");
            assert_eq!(player.team, expected_team);
        }
        for (team, expected_size) in [(1, 2), (2, 2), (3, 3)] {
            assert!(snapshot.teams.iter().any(|entry| entry.id == team));
            assert_eq!(
                snapshot
                    .players
                    .iter()
                    .filter(|player| player.team == team)
                    .count(),
                expected_size,
                "team {team} must not be rebalanced"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn simultaneous_reveals_of_one_cell_emit_one_update_and_ack_both() {
    let server = start_server().await;
    let mut first = connect_client(
        server.address,
        Connect::Create {
            player_name: "Alice".into(),
            config: test_config(),
        },
    )
    .await;
    let mut second = connect_client(
        server.address,
        Connect::Join {
            room: first.room.clone(),
            player_name: "Bob".into(),
            session: None,
        },
    )
    .await;

    send(&mut first.stream, &ClientMessage::Start).await;
    playing_snapshot(&mut first).await;
    playing_snapshot(&mut second).await;

    let first_action = ClientMessage::Action {
        request_id: 101,
        action: Action::Reveal { index: 27 },
    };
    let second_action = ClientMessage::Action {
        request_id: 102,
        action: Action::Reveal { index: 27 },
    };
    let _ = tokio::join!(
        send(&mut first.stream, &first_action),
        send(&mut second.stream, &second_action)
    );

    let first_result = receive_action_result(&mut first, 101).await;
    let second_result = receive_action_result(&mut second, 102).await;

    // One logical update is broadcast to each client; the losing reveal is a no-op with an Ack.
    assert_eq!(first_result.updates.len(), 1);
    assert_eq!(second_result.updates.len(), 1);
    assert_eq!(first_result.updates, second_result.updates);
    let update = &first_result.updates[0];
    assert!(!update.cells.is_empty());
    assert!(update
        .cells
        .iter()
        .any(|cell| cell.index == 27 && cell.state == miners_core::CellState::Revealed));
    assert_eq!(update.phase, GamePhase::Playing);
    assert_eq!(first_result.revision, update.revision);
    assert_eq!(second_result.revision, update.revision);

    // Pongs are ordered barriers, so an erroneously broadcast second update cannot be missed.
    let _ = tokio::join!(
        send(&mut first.stream, &ClientMessage::Ping { nonce: 201 }),
        send(&mut second.stream, &ClientMessage::Ping { nonce: 202 })
    );
    assert_no_update_before_pong(&mut first, 201).await;
    assert_no_update_before_pong(&mut second, 202).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnected_player_reconnects_with_session_and_keeps_player_id() {
    let server = start_server().await;
    let mut first = connect_client(
        server.address,
        Connect::Create {
            player_name: "Alice".into(),
            config: test_config(),
        },
    )
    .await;
    let second = connect_client(
        server.address,
        Connect::Join {
            room: first.room.clone(),
            player_name: "Bob".into(),
            session: None,
        },
    )
    .await;
    let room = second.room.clone();
    let player_id = second.player;
    let session = second.session;
    drop(second);

    // This roster is the disconnect barrier: reconnecting earlier could look like a duplicate.
    wait_for(&mut first, "Bob's disconnected roster", |message| {
        matches!(
            message,
            ServerMessage::Roster { players, .. }
                if players.iter().any(|player| player.id == player_id && !player.connected)
        )
    })
    .await;

    let mut reconnected = connect_client(
        server.address,
        Connect::Join {
            room,
            player_name: "Bob".into(),
            session: Some(session),
        },
    )
    .await;
    assert_eq!(reconnected.player, player_id);
    assert_eq!(reconnected.session, session);

    send(&mut reconnected.stream, &ClientMessage::Ping { nonce: 303 }).await;
    wait_for(&mut reconnected, "reconnected client's Pong", |message| {
        matches!(message, ServerMessage::Pong { nonce: 303 })
    })
    .await;
    wait_for(&mut first, "Bob's reconnected roster", |message| {
        matches!(
            message,
            ServerMessage::Roster { players, .. }
                if players.iter().any(|player| player.id == player_id && player.connected)
        )
    })
    .await;
}

#[tokio::test]
async fn write_half_close_still_receives_queued_pong() {
    let server = start_server().await;
    let mut client = connect_client(
        server.address,
        Connect::Create {
            player_name: "Half close".into(),
            config: test_config(),
        },
    )
    .await;

    send(&mut client.stream, &ClientMessage::Ping { nonce: 505 }).await;
    tokio::io::AsyncWriteExt::shutdown(&mut client.stream)
        .await
        .expect("shut down only the client write half");

    wait_for(&mut client, "Pong after write-half close", |message| {
        matches!(message, ServerMessage::Pong { nonce: 505 })
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn valid_session_replaces_half_open_connection_and_closes_the_old_socket() {
    let server = start_server().await;
    let mut original = connect_client(
        server.address,
        Connect::Create {
            player_name: "Player".into(),
            config: test_config(),
        },
    )
    .await;

    let mut replacement = connect_client(
        server.address,
        Connect::Join {
            room: original.room.clone(),
            player_name: "Player".into(),
            session: Some(original.session),
        },
    )
    .await;
    assert_eq!(replacement.player, original.player);
    assert_eq!(replacement.session, original.session);

    send(&mut replacement.stream, &ClientMessage::Ping { nonce: 404 }).await;
    wait_for(&mut replacement, "replacement connection Pong", |message| {
        matches!(message, ServerMessage::Pong { nonce: 404 })
    })
    .await;
    timeout(IO_TIMEOUT, async {
        loop {
            if read_frame_async::<ServerMessage, _>(&mut original.stream)
                .await
                .is_err()
            {
                return;
            }
        }
    })
    .await
    .expect("old half-open socket was not closed after reconnect");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn protocol_version_mismatch_receives_error() {
    let server = start_server().await;
    let mut stream = open_stream(server.address).await;
    send(
        &mut stream,
        &ClientMessage::Hello {
            version: PROTOCOL_VERSION.wrapping_add(1),
            connect: Connect::Create {
                player_name: "Old client".into(),
                config: test_config(),
            },
        },
    )
    .await;

    match receive(&mut stream).await {
        ServerMessage::Error {
            request_id,
            message,
        } => {
            assert_eq!(request_id, None);
            assert!(message.contains("protocol mismatch"), "{message}");
        }
        other => panic!("expected protocol mismatch Error, received {other:?}"),
    }
}

/// Run with `cargo test --release -p miners-server --test network loopback_action_latency -- --ignored --nocapture`.
///
/// Sequential flag/unflag actions keep the board ungenerated and make every request a real
/// one-cell update. This is deliberately informational rather than a flaky wall-clock assertion.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "performance benchmark; run explicitly with --ignored --nocapture"]
async fn loopback_action_latency() {
    const WARMUP: u64 = 16;
    const SAMPLES: usize = 256;

    let server = start_server().await;
    let mut client = connect_client(
        server.address,
        Connect::Create {
            player_name: "Benchmark".into(),
            config: test_config(),
        },
    )
    .await;
    send(&mut client.stream, &ClientMessage::Start).await;
    let initial_revision = playing_snapshot(&mut client).await.revision;

    let mut timings = Vec::with_capacity(SAMPLES);
    for request_id in 1..=WARMUP + SAMPLES as u64 {
        let started = Instant::now();
        send(
            &mut client.stream,
            &ClientMessage::Action {
                request_id,
                action: Action::Flag { index: 0 },
            },
        )
        .await;
        let result = receive_action_result(&mut client, request_id).await;
        assert_eq!(
            result.revision,
            initial_revision + request_id,
            "one revision per action"
        );
        assert_eq!(result.updates.len(), 1, "one atomic update per action");
        assert_eq!(result.updates[0].cells.len(), 1, "one changed cell");
        if request_id > WARMUP {
            timings.push(started.elapsed());
        }
    }

    timings.sort_unstable();
    let mean = timings.iter().sum::<Duration>() / timings.len() as u32;
    let p50 = timings[timings.len() / 2];
    let p95 = timings[(timings.len() * 95).div_ceil(100) - 1];
    println!(
        "loopback flag Update+ACK ({} samples): mean {:.1} us, p50 {:.1} us, p95 {:.1} us",
        timings.len(),
        mean.as_secs_f64() * 1_000_000.0,
        p50.as_secs_f64() * 1_000_000.0,
        p95.as_secs_f64() * 1_000_000.0,
    );
}
