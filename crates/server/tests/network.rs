use std::{
    net::SocketAddr,
    time::{Duration, Instant},
};

use miners_core::{Action, GameConfig, GameMode, GamePhase, MatchUpdate, RaceStatus, RoomSnapshot};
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
    snapshot: RoomSnapshot,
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
            room: snapshot.room.clone(),
            snapshot,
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
        ..GameConfig::default()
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
async fn race_routes_team_private_deltas_and_reconnects_to_the_same_board() {
    let server = start_server().await;
    let mut host = connect_client(
        server.address,
        Connect::Create {
            player_name: "Host".into(),
            config: GameConfig {
                mode: GameMode::Race,
                no_guess: true,
                ..test_config()
            },
        },
    )
    .await;
    let teammate = connect_client(
        server.address,
        Connect::Join {
            room: host.room.clone(),
            player_name: "Teammate".into(),
            session: None,
        },
    )
    .await;
    let mut rival = connect_client(
        server.address,
        Connect::Join {
            room: host.room.clone(),
            player_name: "Rival".into(),
            session: None,
        },
    )
    .await;
    send(
        &mut host.stream,
        &ClientMessage::AddTeam {
            name: "Team 2".into(),
        },
    )
    .await;
    send(
        &mut host.stream,
        &ClientMessage::SetTeam {
            player: rival.player,
            team: 2,
        },
    )
    .await;
    send(&mut host.stream, &ClientMessage::Start).await;
    let host_started = playing_snapshot(&mut host).await;
    let mut teammate = teammate;
    let teammate_started = playing_snapshot(&mut teammate).await;
    let rival_started = playing_snapshot(&mut rival).await;
    assert!(host_started.config.no_guess);
    assert_eq!(host_started.cells, teammate_started.cells);
    assert_eq!(host_started.cells, rival_started.cells);
    assert!(host_started
        .race_teams
        .iter()
        .all(|team| team.status == RaceStatus::Racing));
    let index = host_started
        .cells
        .iter()
        .find(|cell| cell.state == miners_core::CellState::Hidden)
        .unwrap()
        .index;

    send(
        &mut host.stream,
        &ClientMessage::Action {
            request_id: 61,
            action: Action::Flag { index },
        },
    )
    .await;
    let host_result = receive_action_result(&mut host, 61).await;
    let host_update = host_result.updates.last().unwrap();
    assert!(!host_update.cells.is_empty());
    let teammate_message = wait_for(&mut teammate, "teammate's private race delta", |message| {
        matches!(message, ServerMessage::Update(update) if update.revision == host_update.revision)
    })
    .await;
    let ServerMessage::Update(teammate_update) = teammate_message else {
        unreachable!()
    };
    assert_eq!(&teammate_update, host_update);

    let rival_message = wait_for(&mut rival, "rival's public-only race revision", |message| {
        matches!(message, ServerMessage::Update(update) if update.revision == host_update.revision)
    })
    .await;
    let ServerMessage::Update(rival_update) = rival_message else {
        unreachable!()
    };
    assert!(rival_update.cells.is_empty());
    assert_eq!(rival_update.race_teams, host_update.race_teams);
    assert_eq!(rival_update.remaining_safe, rival_started.remaining_safe);

    let player = teammate.player;
    let session = teammate.session;
    let room = teammate.room.clone();
    drop(teammate);
    wait_for(&mut host, "teammate's disconnected roster", |message| {
        matches!(message, ServerMessage::Roster { players, .. } if players.iter().any(|entry| entry.id == player && !entry.connected))
    })
    .await;
    let reconnected = connect_client(
        server.address,
        Connect::Join {
            room,
            player_name: "Teammate".into(),
            session: Some(session),
        },
    )
    .await;
    assert_eq!(reconnected.player, player);
    send(&mut host.stream, &ClientMessage::Resync).await;
    let host_state = wait_for(&mut host, "host's current team snapshot", |message| {
        matches!(message, ServerMessage::State { .. })
    })
    .await;
    let ServerMessage::State { snapshot, .. } = host_state else {
        unreachable!()
    };
    assert_eq!(reconnected.snapshot.cells, snapshot.cells);
    assert_eq!(
        reconnected.snapshot.cells[index as usize].state,
        miners_core::CellState::Flagged
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn race_orders_completions_and_reverse_explosions_without_cross_team_cells() {
    let server = start_server().await;
    let mut host = connect_client(
        server.address,
        Connect::Create {
            player_name: "First".into(),
            config: GameConfig {
                mode: GameMode::Race,
                ..test_config()
            },
        },
    )
    .await;
    let room = host.room.clone();
    let mut second = connect_client(
        server.address,
        Connect::Join {
            room: room.clone(),
            player_name: "Second".into(),
            session: None,
        },
    )
    .await;
    let mut third = connect_client(
        server.address,
        Connect::Join {
            player_name: "Third".into(),
            room,
            session: None,
        },
    )
    .await;
    for name in ["Team 2", "Team 3"] {
        send(
            &mut host.stream,
            &ClientMessage::AddTeam { name: name.into() },
        )
        .await;
    }
    for (player, team) in [(second.player, 2), (third.player, 3)] {
        send(&mut host.stream, &ClientMessage::SetTeam { player, team }).await;
    }
    send(&mut host.stream, &ClientMessage::Start).await;
    let first_started = playing_snapshot(&mut host).await;
    playing_snapshot(&mut second).await;
    let third_started = playing_snapshot(&mut third).await;

    // The third team deliberately reveals unknown cells until it explodes. Its private final
    // delta reveals the common layout, which this test can then use to force deterministic
    // actions on the other boards without exposing those layouts over their network messages.
    let mut mines = [false; 64];
    let mut exploded = false;
    for (offset, cell) in third_started.cells.iter().enumerate() {
        if cell.state != miners_core::CellState::Hidden {
            continue;
        }
        let request_id = 100 + offset as u64;
        send(
            &mut third.stream,
            &ClientMessage::Action {
                request_id,
                action: Action::Reveal { index: cell.index },
            },
        )
        .await;
        let result = receive_action_result(&mut third, request_id).await;
        for update in &result.updates {
            for cell in &update.cells {
                mines[cell.index as usize] |= cell.mine;
            }
        }
        if result
            .updates
            .last()
            .and_then(|update| update.race_teams.iter().find(|team| team.id == 3))
            .is_some_and(|team| team.status == RaceStatus::Exploded)
        {
            exploded = true;
            break;
        }
        assert_ne!(
            result.updates.last().map(|update| update.phase),
            Some(GamePhase::Finished),
            "test team unexpectedly solved before finding a mine"
        );
    }
    assert!(exploded, "test team did not find a mine");
    assert_eq!(mines.iter().filter(|mine| **mine).count(), 8);
    let second_mine = mines.iter().position(|mine| *mine).unwrap() as u32;
    send(
        &mut second.stream,
        &ClientMessage::Action {
            request_id: 201,
            action: Action::Reveal { index: second_mine },
        },
    )
    .await;
    let second_result = receive_action_result(&mut second, 201).await;
    assert_eq!(
        second_result
            .updates
            .last()
            .unwrap()
            .race_teams
            .iter()
            .find(|team| team.id == 2)
            .unwrap()
            .status,
        RaceStatus::Exploded
    );
    assert_eq!(
        second_result.updates.last().unwrap().phase,
        GamePhase::Playing
    );

    for (offset, is_mine) in mines.iter().copied().enumerate() {
        if !is_mine {
            continue;
        }
        let request_id = 300 + offset as u64;
        send(
            &mut host.stream,
            &ClientMessage::Action {
                request_id,
                action: Action::Flag {
                    index: offset as u32,
                },
            },
        )
        .await;
        let result = receive_action_result(&mut host, request_id).await;
        assert!(result
            .updates
            .iter()
            .filter(|update| { update.board_team.is_some() && update.board_team != Some(1) })
            .all(|update| update.cells.is_empty()));
        assert_eq!(result.updates.last().unwrap().phase, GamePhase::Playing);
    }
    for (offset, cell) in first_started.cells.iter().enumerate() {
        if mines[offset] || cell.state != miners_core::CellState::Hidden {
            continue;
        }
        let request_id = 500 + offset as u64;
        send(
            &mut host.stream,
            &ClientMessage::Action {
                request_id,
                action: Action::Reveal {
                    index: offset as u32,
                },
            },
        )
        .await;
        let result = receive_action_result(&mut host, request_id).await;
        assert!(result
            .updates
            .iter()
            .filter(|update| { update.board_team.is_some() && update.board_team != Some(1) })
            .all(|update| update.cells.is_empty()));
        // A previous flood fill may already have opened this cell. Such a request is a valid
        // ACK-only no-op and does not broadcast another Update.
        if result
            .updates
            .last()
            .is_some_and(|update| update.phase == GamePhase::Finished)
        {
            break;
        }
    }
    send(&mut host.stream, &ClientMessage::Resync).await;
    // The initial snapshot is still useful after all queued public-only revisions: no layout
    // information from another team can alter this client's private cell baseline.
    assert_eq!(first_started.config.mode, GameMode::Race);
    let final_message = wait_for(&mut host, "final race State", |message| {
        matches!(message, ServerMessage::State { snapshot, .. } if snapshot.phase == GamePhase::Finished)
    })
    .await;
    let ServerMessage::State {
        snapshot: final_host,
        ..
    } = final_message
    else {
        unreachable!()
    };
    assert_eq!(final_host.ranking, vec![1, 2, 3]);
    assert_eq!(final_host.winners, vec![1]);
    assert_eq!(final_host.race_teams[0].status, RaceStatus::Completed);
    assert_eq!(final_host.race_teams[1].status, RaceStatus::Exploded);
    assert_eq!(final_host.race_teams[2].status, RaceStatus::Exploded);

    for client in [&mut second, &mut third] {
        send(&mut client.stream, &ClientMessage::Resync).await;
        let message = wait_for(client, "other team's final race State", |message| {
            matches!(message, ServerMessage::State { snapshot, .. } if snapshot.phase == GamePhase::Finished)
        })
        .await;
        let ServerMessage::State { snapshot, .. } = message else {
            unreachable!()
        };
        assert_eq!(snapshot.ranking, final_host.ranking);
        assert_eq!(snapshot.winners, final_host.winners);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn impossible_no_guess_race_fails_start_explicitly() {
    let server = start_server().await;
    let mut client = connect_client(
        server.address,
        Connect::Create {
            player_name: "No guess".into(),
            config: GameConfig {
                width: 2,
                height: 2,
                mines: 2,
                seed: 5,
                mode: GameMode::Race,
                no_guess: true,
            },
        },
    )
    .await;
    send(&mut client.stream, &ClientMessage::Start).await;
    let message = wait_for(&mut client, "explicit no-guess generation error", |message| {
        matches!(message, ServerMessage::Error { message, .. } if message.contains("no-guess generation failed"))
    })
    .await;
    assert!(matches!(message, ServerMessage::Error { .. }));
    send(&mut client.stream, &ClientMessage::Ping { nonce: 606 }).await;
    wait_for(
        &mut client,
        "room remains usable after rejected start",
        |message| matches!(message, ServerMessage::Pong { nonce: 606 }),
    )
    .await;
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn legacy_v1_create_schema_gets_protocol_mismatch_before_full_decode() {
    let server = start_server().await;
    let mut stream = open_stream(server.address).await;
    // ClientMessage::Hello(0), version=1, Connect::Create(0), name="Old" and the v1
    // GameConfig { width: 8, height: 8, mines: 8, seed: 11 }, without v2's mode/no_guess.
    let payload = [0, 1, 0, 3, b'O', b'l', b'd', 8, 8, 8, 11];
    let mut frame = (payload.len() as u32).to_le_bytes().to_vec();
    frame.extend_from_slice(&payload);
    timeout(
        IO_TIMEOUT,
        tokio::io::AsyncWriteExt::write_all(&mut stream, &frame),
    )
    .await
    .expect("timed out writing legacy Hello")
    .expect("write legacy Hello");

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
