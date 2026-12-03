use miners_core::{Action, GameConfig, Match};
use miners_protocol::{encode, ClientMessage, ServerMessage};

fn main() {
    let mut game = Match::new(GameConfig {
        width: 20,
        height: 16,
        mines: 50,
        seed: 7,
        ..GameConfig::default()
    })
    .expect("valid config");
    game.add_team(1, "Red").expect("team");
    game.add_player(1, "Alice", 1).expect("player");
    let lobby = game.snapshot("ABC234");
    game.start().expect("start");
    let snapshot = game.snapshot("ABC234");
    let action = ClientMessage::Action {
        request_id: 129,
        action: Action::Flag { index: 250 },
    };
    let update = game
        .apply(1, Action::Flag { index: 250 })
        .expect("valid action");
    let action_bytes = encode(&action).expect("encode action").len();
    let delta_bytes = encode(&ServerMessage::Update(update))
        .expect("encode delta")
        .len();
    let lobby_bytes = encode(&lobby).expect("encode lobby").len();
    let snapshot_bytes = encode(&ServerMessage::State { host: 1, snapshot })
        .expect("encode snapshot")
        .len();

    println!("action frame:       {action_bytes:>6} bytes");
    println!("one-cell delta:     {delta_bytes:>6} bytes");
    println!("lobby snapshot:     {lobby_bytes:>6} bytes");
    println!("20x16 full state:   {snapshot_bytes:>6} bytes");
    assert!(action_bytes < 16);
    assert!(delta_bytes < snapshot_bytes);
}
