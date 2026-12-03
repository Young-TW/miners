use std::time::{Duration, Instant};

use eframe::{
    egui::{self, Color32, RichText},
    CreationContext,
};
use miners_core::{
    GameConfig, GameMode, GamePhase, Player, RaceStatus, DEFAULT_HEIGHT, DEFAULT_MINES,
    DEFAULT_WIDTH, MAX_BOARD_SIDE,
};
use miners_protocol::{ClientMessage, Connect};

use crate::{
    board,
    net::{Connection, NetworkEvent},
    state::ClientState,
};

const PING_INTERVAL: Duration = Duration::from_secs(2);

pub struct MinersApp {
    connection: Option<Connection>,
    state: ClientState,
    server: String,
    player_name: String,
    room_code: String,
    new_team_name: String,
    width: u16,
    height: u16,
    mines: u32,
    seed: u64,
    mode: GameMode,
    no_guess: bool,
    cell_size: f32,
    flag_mode: bool,
    last_connect: Option<Connect>,
    last_ping: Instant,
    show_help: bool,
}

impl MinersApp {
    pub fn new(context: &CreationContext<'_>) -> Self {
        context.egui_ctx.set_visuals(egui::Visuals::dark());
        let mut style = (*context.egui_ctx.style()).clone();
        style.spacing.item_spacing = [8.0, 8.0].into();
        style.spacing.button_padding = [12.0, 7.0].into();
        context.egui_ctx.set_style(style);
        Self {
            connection: None,
            state: ClientState::default(),
            server: "127.0.0.1:7000".into(),
            player_name: "Player".into(),
            room_code: String::new(),
            new_team_name: String::new(),
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            mines: DEFAULT_MINES,
            seed: 1,
            mode: GameMode::Shared,
            no_guess: false,
            cell_size: 30.0,
            flag_mode: false,
            last_connect: None,
            last_ping: Instant::now() - PING_INTERVAL,
            show_help: false,
        }
    }

    fn connect(&mut self, connect: Connect, context: &egui::Context) {
        let address = self.server.trim().to_owned();
        self.last_connect = Some(connect.clone());
        self.state = ClientState::default();
        self.state.status = format!("Connecting to {address}…");
        let repaint_context = context.clone();
        self.connection = Some(Connection::connect(address, connect, move || {
            repaint_context.request_repaint();
        }));
        context.request_repaint();
    }

    fn leave(&mut self) {
        self.connection = None;
        self.last_connect = None;
        self.state = ClientState::default();
    }

    fn dispatch(&mut self, message: ClientMessage) {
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

    fn poll_network(&mut self) {
        let now = Instant::now();
        let mut events = Vec::new();
        if let Some(connection) = &self.connection {
            while let Some(event) = connection.try_recv() {
                events.push(event);
            }
        }
        for event in events {
            match event {
                NetworkEvent::Message(message) => {
                    let effects = self.state.apply(*message, now);
                    if let Some((room, session)) = effects.joined {
                        self.room_code = room.clone();
                        self.last_connect = Some(Connect::Join {
                            room,
                            player_name: self.player_name.clone(),
                            session: Some(session),
                        });
                        self.last_ping = now - PING_INTERVAL;
                    }
                    for message in effects.outbound {
                        self.dispatch(message);
                    }
                }
                NetworkEvent::Disconnected(message) => {
                    self.state.mark_disconnected(message);
                    self.connection = None;
                }
            }
        }
        for message in self.state.poll(now).outbound {
            self.dispatch(message);
        }
        if self.state.online && now.saturating_duration_since(self.last_ping) >= PING_INTERVAL {
            self.last_ping = now;
            let ping = self.state.begin_ping(now);
            self.dispatch(ping);
        }
    }

    fn show_connection(&mut self, ui: &mut egui::Ui, context: &egui::Context) {
        ui.vertical_centered(|ui| {
            ui.add_space(20.0);
            ui.heading(
                RichText::new("MINERS")
                    .size(42.0)
                    .strong()
                    .color(Color32::from_rgb(250, 204, 21)),
            );
            ui.label("Competitive multiplayer Minesweeper");
            ui.add_space(16.0);
        });
        ui.vertical(|ui| {
            ui.set_max_width(520.0);
            egui::Grid::new("connection-options")
                .num_columns(2)
                .spacing([16.0, 10.0])
                .show(ui, |ui| {
                    ui.label("Server IP:PORT");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.server)
                            .desired_width(300.0)
                            .hint_text("127.0.0.1:7000"),
                    );
                    ui.end_row();
                    ui.label("Player name (1–24 chars)");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.player_name)
                            .desired_width(300.0)
                            .char_limit(24),
                    );
                    ui.end_row();
                    ui.label("Room code");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.room_code)
                            .desired_width(300.0)
                            .char_limit(6)
                            .hint_text("6-character join code"),
                    );
                    ui.end_row();
                });

            ui.add_space(12.0);
            ui.collapsing("New room board settings", |ui| {
                self.config_controls(ui);
            });
            ui.add_space(8.0);

            if self.connection.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Connecting and synchronizing…");
                    if ui.button("Cancel").clicked() {
                        self.leave();
                    }
                });
            } else {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_sized([160.0, 40.0], egui::Button::new("Create room"))
                        .clicked()
                    {
                        let config = self.game_config();
                        self.connect(
                            Connect::Create {
                                player_name: self.player_name.clone(),
                                config,
                            },
                            context,
                        );
                    }
                    if ui
                        .add_sized([160.0, 40.0], egui::Button::new("Join room"))
                        .clicked()
                    {
                        self.room_code = self.room_code.trim().to_ascii_uppercase();
                        self.connect(
                            Connect::Join {
                                room: self.room_code.clone(),
                                player_name: self.player_name.clone(),
                                session: None,
                            },
                            context,
                        );
                    }
                    if let Some(connect) = self.last_connect.clone() {
                        if ui
                            .add_sized([160.0, 40.0], egui::Button::new("Reconnect"))
                            .clicked()
                        {
                            self.connect(connect, context);
                        }
                    }
                });
            }
            ui.add_space(14.0);
            ui.label(RichText::new(&self.state.status).color(Color32::LIGHT_YELLOW));
            ui.separator();
            ui.label("No account required. The server must be reachable from every player.");
            ui.label("LAN / same computer: keep the default server address.");
        });
    }

    fn config_controls(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label("Width");
            ui.add(egui::DragValue::new(&mut self.width).range(2..=MAX_BOARD_SIDE));
            ui.label("Height");
            ui.add(egui::DragValue::new(&mut self.height).range(2..=MAX_BOARD_SIDE));
        });
        let maximum = (usize::from(self.width) * usize::from(self.height))
            .saturating_sub(1)
            .min(9_999) as u32;
        self.mines = self.mines.clamp(1, maximum.max(1));
        ui.horizontal(|ui| {
            ui.label("Mines");
            ui.add(egui::DragValue::new(&mut self.mines).range(1..=maximum.max(1)));
            ui.label(format!("Maximum {} cells", 10_000));
        });
        egui::ComboBox::from_id_salt("game-mode")
            .selected_text(match self.mode {
                GameMode::Shared => "Shared board (score attack)",
                GameMode::Race => "Team race (identical mines)",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut self.mode,
                    GameMode::Shared,
                    "Shared board (score attack)",
                );
                ui.selectable_value(
                    &mut self.mode,
                    GameMode::Race,
                    "Team race (identical mines)",
                );
            });
        ui.checkbox(&mut self.no_guess, "No-guess boards")
            .on_hover_text(
                "Accepts only layouts proven solvable by number and subset logic; generation can fail explicitly at start/first reveal",
            );
        ui.small(match self.mode {
            GameMode::Shared => "Everyone plays one board; highest score wins.",
            GameMode::Race => {
                "Each occupied team opens the same center and races on an independent board."
            }
        });
        ui.horizontal(|ui| {
            ui.label("Map entropy (server adds a secret salt)");
            ui.add(egui::DragValue::new(&mut self.seed).speed(1));
            if ui.button("New seed").clicked() {
                self.seed = self
                    .seed
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1);
            }
        });
    }

    fn game_config(&self) -> GameConfig {
        GameConfig {
            width: self.width,
            height: self.height,
            mines: self.mines,
            seed: self.seed,
            mode: self.mode,
            no_guess: self.no_guess,
        }
    }

    fn show_lobby(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = &self.state.snapshot else {
            return;
        };
        self.room_code = snapshot.room.clone();
        let players = snapshot.players.clone();
        let teams = snapshot.teams.clone();
        let is_host = self.state.is_host();
        let local_player = self.state.player;
        let mut messages = Vec::new();

        ui.heading(RichText::new("ROOM LOBBY").size(27.0));
        ui.horizontal_wrapped(|ui| {
            ui.label("Room code:");
            ui.heading(
                RichText::new(&self.room_code)
                    .monospace()
                    .color(Color32::LIGHT_YELLOW),
            );
            if ui.button("Copy").on_hover_text("Copy room code").clicked() {
                ui.ctx().copy_text(self.room_code.clone());
            }
            ui.separator();
            ui.label(format!("{} players • {} teams", players.len(), teams.len()));
        });
        ui.add_space(8.0);

        if is_host {
            ui.group(|ui| {
                ui.label(RichText::new("Host controls").strong());
                ui.horizontal_wrapped(|ui| {
                    ui.label("New team name");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.new_team_name)
                            .desired_width(160.0)
                            .char_limit(24),
                    );
                    let name = self.new_team_name.trim();
                    if ui
                        .add_enabled(!name.is_empty(), egui::Button::new("Add team"))
                        .clicked()
                    {
                        messages.push(ClientMessage::AddTeam { name: name.into() });
                        self.new_team_name.clear();
                    }
                    if ui
                        .button("One player per team (FFA)")
                        .on_hover_text("Replaces all teams and gives every player their own team")
                        .clicked()
                    {
                        messages.push(ClientMessage::MakeFfa);
                    }
                });
            });
        } else {
            ui.label("The host adds teams and starts the round. Choose your team below.");
        }

        ui.add_space(8.0);
        ui.columns(2, |columns| {
            columns[0].heading("Players & teams");
            egui::ScrollArea::vertical()
                .id_salt("lobby-players")
                .max_height(380.0)
                .show(&mut columns[0], |ui| {
                    for player in &players {
                        ui.horizontal(|ui| {
                            ui.label(if player.connected { "●" } else { "○" });
                            ui.label(RichText::new(format_player(player)).strong());
                            if player.id == self.state.host {
                                ui.small("HOST");
                            }
                            ui.add_space(8.0);
                            let can_change = is_host || player.id == local_player;
                            let selected = teams
                                .iter()
                                .find(|team| team.id == player.team)
                                .map(|team| team.name.clone())
                                .unwrap_or_else(|| "Unknown".into());
                            egui::ComboBox::from_id_salt(("team-for", player.id))
                                .selected_text(selected)
                                .show_ui(ui, |ui| {
                                    for team in &teams {
                                        if ui
                                            .add_enabled(
                                                can_change,
                                                egui::Button::new(&team.name)
                                                    .selected(player.team == team.id),
                                            )
                                            .clicked()
                                        {
                                            messages.push(ClientMessage::SetTeam {
                                                player: player.id,
                                                team: team.id,
                                            });
                                        }
                                    }
                                });
                        });
                    }
                });
            columns[1].heading("Match");
            columns[1].label(format!(
                "{} × {} • {} mines",
                snapshot.config.width, snapshot.config.height, snapshot.config.mines
            ));
            columns[1].label("Generation seed: server-side secret");
            columns[1].label(match snapshot.config.mode {
                GameMode::Shared => "Mode: shared board • highest score wins",
                GameMode::Race => "Mode: team race • common center • identical mines",
            });
            columns[1].label(if snapshot.config.no_guess {
                "No-guess: ON (logic-verified generation)"
            } else {
                "No-guess: OFF (ordinary seeded generation)"
            });
            if snapshot.config.mode == GameMode::Race {
                columns[1].small(
                    "Finish order ranks first; explosions rank last, earliest explosion last.",
                );
                columns[1].small("The round ends after every occupied team finishes or explodes.");
            }
            columns[1].add_space(10.0);
            columns[1].label("Any team sizes are valid:");
            columns[1].label("• FFA: use one player per team");
            columns[1].label("• n vs n: assign two teams");
            columns[1].label("• 2v2v3 or anything else: assign any teams");
            columns[1].add_space(10.0);
            columns[1].label("Safe cell +1 • Mine −5");
            columns[1].label("Finish: correct flag +10, wrong flag −2");
            columns[1].small("Finish by revealing every safe cell or marking every mine.");
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let start = ui
                .add_enabled(
                    is_host && !players.is_empty(),
                    egui::Button::new(RichText::new("START ROUND").size(20.0).strong()),
                )
                .on_hover_text(if is_host {
                    "Start with the current teams"
                } else {
                    "Only the host can start"
                });
            if start.clicked() {
                messages.push(ClientMessage::Start);
            }
            if ui.button("Leave room").clicked() {
                self.leave();
            }
            ui.label(format!("Connected as player {}", self.state.player));
        });
        for message in messages {
            self.dispatch(message);
        }
    }

    fn show_scores(&mut self, context: &egui::Context) {
        let Some(snapshot) = &self.state.snapshot else {
            return;
        };
        let mut teams = snapshot.teams.clone();
        let players = snapshot.players.clone();
        let winners = snapshot.winners.clone();
        let race_teams = snapshot.race_teams.clone();
        let ranking = snapshot.ranking.clone();
        let racing = snapshot.config.mode == GameMode::Race;
        let phase = snapshot.phase;
        let no_guess = snapshot.config.no_guess;
        let mut restart = false;
        egui::SidePanel::right("scoreboard")
            .default_width(252.0)
            .resizable(true)
            .show(context, |ui| {
                ui.heading(if racing {
                    "RACE STANDINGS"
                } else {
                    "SCOREBOARD"
                });
                ui.label(format!(
                    "{} safe cells left on your board",
                    snapshot.remaining_safe
                ));
                if racing {
                    ui.small(format!(
                        "Identical mines • common center • No-guess {}",
                        if no_guess { "ON" } else { "OFF" }
                    ));
                }
                ui.separator();
                if racing {
                    teams.sort_by_key(|team| {
                        ranking
                            .iter()
                            .position(|id| *id == team.id)
                            .unwrap_or(usize::MAX)
                    });
                } else {
                    teams.sort_by(|left, right| {
                        right
                            .score
                            .cmp(&left.score)
                            .then_with(|| left.id.cmp(&right.id))
                    });
                }
                for team in &teams {
                    ui.group(|ui| {
                        let race = race_teams.iter().find(|entry| entry.id == team.id);
                        let rank = ranking
                            .iter()
                            .position(|id| *id == team.id)
                            .map(|position| position + 1);
                        ui.horizontal(|ui| {
                            let title = if let Some(race) = race {
                                let show_rank = race.status == RaceStatus::Completed
                                    || phase == GamePhase::Finished;
                                match (show_rank, rank, race.status, winners.contains(&team.id)) {
                                    (true, Some(rank), _, true) => {
                                        format!("#{rank} ★ {}", team.name)
                                    }
                                    (true, Some(rank), _, false) => {
                                        format!("#{rank} {}", team.name)
                                    }
                                    _ => team.name.clone(),
                                }
                            } else if winners.contains(&team.id) {
                                format!("★ {}", team.name)
                            } else {
                                team.name.clone()
                            };
                            ui.label(
                                RichText::new(title)
                                    .strong()
                                    .color(board::team_color(team.id)),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.heading(team.score.to_string());
                                },
                            );
                        });
                        if let Some(race) = race {
                            ui.small(format!(
                                "{} • {} safe cells left",
                                match race.status {
                                    RaceStatus::Racing => "Racing",
                                    RaceStatus::Completed => "Completed",
                                    RaceStatus::Exploded => "Exploded",
                                },
                                race.remaining_safe
                            ));
                        }
                        ui.small(format!(
                            "{} safe • {} mines • {}✓ flags • {}✗ flags",
                            team.stats.safe_revealed,
                            team.stats.mines_hit,
                            team.stats.correct_flags,
                            team.stats.wrong_flags
                        ));
                    });
                }
                ui.separator();
                ui.label(RichText::new("PLAYERS").strong());
                egui::ScrollArea::vertical()
                    .id_salt("match-players")
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for player in &players {
                            ui.horizontal(|ui| {
                                ui.colored_label(
                                    board::team_color(player.team),
                                    if player.connected { "●" } else { "○" },
                                );
                                let suffix = if player.id == self.state.player {
                                    " (you)"
                                } else {
                                    ""
                                };
                                ui.label(format!("{}{}", player.name, suffix));
                            });
                        }
                    });
                ui.separator();
                ui.checkbox(&mut self.flag_mode, "Flag mode (touch / one-button mouse)");
                ui.add(
                    egui::Slider::new(&mut self.cell_size, 14.0..=48.0)
                        .text("Cell size")
                        .suffix(" px"),
                );
                let ping = self
                    .state
                    .ping_rtt
                    .map(|rtt| format!("{} ms", rtt.as_millis()))
                    .unwrap_or_else(|| "measuring…".into());
                let action = self
                    .state
                    .action_rtt
                    .map(|rtt| format!("{} ms", rtt.as_millis()))
                    .unwrap_or_else(|| "no actions yet".into());
                ui.small(format!("Ping RTT: {ping}\nAction RTT: {action}"));
                if snapshot.phase == GamePhase::Finished && self.state.is_host() {
                    ui.separator();
                    restart = ui.button("NEW ROUND").clicked();
                }
            });
        if restart {
            let mut config = snapshot.config;
            self.seed = self
                .seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            config.seed = self.seed;
            self.dispatch(ClientMessage::Restart { config });
        }
    }

    fn show_match(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = &self.state.snapshot else {
            return;
        };
        let requested = board::show(ui, snapshot, &self.state, self.cell_size, self.flag_mode);
        if let Some((index, action)) = requested {
            if let Some(message) = self.state.begin_action(index, action, Instant::now()) {
                self.dispatch(message);
            }
        }
    }

    fn show_help_window(&mut self, context: &egui::Context) {
        if !self.show_help {
            return;
        }
        let racing = self
            .state
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.config.mode == GameMode::Race);
        egui::Window::new("How to play")
            .open(&mut self.show_help)
            .resizable(false)
            .show(context, |ui| {
                ui.label("Left-click a hidden cell to reveal it. Right-click toggles a flag.");
                ui.label("Click a revealed number to chord after placing the same number of adjacent flags.");
                ui.label("A zero opens an empty region automatically. Numbers count adjacent mines.");
                ui.add_space(6.0);
                ui.label("Safe reveal: +1 per cell • Mine reveal: −5");
                ui.label("Correct flags: +10 • Wrong flags: −2 at the end of the round");
                if racing {
                    ui.label("Your team has a private board; every team has exactly the same mines.");
                    ui.label("The common center opens automatically and awards no opening score.");
                    ui.label("Completed teams rank by finish order. Exploded teams follow, earliest explosion last.");
                    ui.label("The round ends after every occupied team completes or explodes.");
                } else {
                    ui.label("The highest scoring team wins; equal scores share the win.");
                }
                ui.add_space(6.0);
                ui.label("Yellow outlines are awaiting server acknowledgement. Cells never reveal hidden mines in network data.");
            });
    }
}

impl eframe::App for MinersApp {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_network();
        self.show_help_window(context);

        egui::TopBottomPanel::top("top-bar").show(context, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.heading(RichText::new("MINERS").color(Color32::from_rgb(250, 204, 21)));
                ui.separator();
                ui.label("MULTIPLAYER MINESWEEPER");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("? Help").clicked() {
                        self.show_help = true;
                    }
                    if self.state.online {
                        ui.colored_label(Color32::LIGHT_GREEN, "● ONLINE");
                    } else if self.connection.is_some() {
                        ui.spinner();
                    } else {
                        ui.colored_label(Color32::GRAY, "○ OFFLINE");
                    }
                });
            });
        });

        if self.state.online {
            if let Some(snapshot) = self.state.snapshot.as_ref() {
                if snapshot.phase != GamePhase::Lobby {
                    self.show_scores(context);
                }
            }
            egui::TopBottomPanel::bottom("connection-status").show(context, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(&self.state.status);
                    if let Some(snapshot) = &self.state.snapshot {
                        ui.separator();
                        ui.label(format!(
                            "Room {} • Revision {}",
                            snapshot.room, snapshot.revision
                        ));
                        if snapshot.phase == GamePhase::Finished {
                            ui.colored_label(Color32::LIGHT_YELLOW, "ROUND FINISHED");
                        }
                    }
                    if ui.button("Disconnect").clicked() {
                        self.leave();
                    }
                });
            });
        }

        egui::CentralPanel::default().show(context, |ui| {
            if self.connection.is_none() && !self.state.online {
                self.show_connection(ui, context);
                return;
            }
            let phase = self.state.snapshot.as_ref().map(|snapshot| snapshot.phase);
            match phase {
                Some(GamePhase::Lobby) => self.show_lobby(ui),
                Some(GamePhase::Playing | GamePhase::Finished) => self.show_match(ui),
                None => {
                    ui.vertical_centered(|ui| {
                        ui.add_space(80.0);
                        ui.spinner();
                        ui.label("Waiting for the initial snapshot…");
                    });
                }
            }
        });

        context.request_repaint_after(if self.connection.is_some() {
            Duration::from_millis(500)
        } else {
            Duration::from_secs(1)
        });
    }
}

fn format_player(player: &Player) -> String {
    if player.name.chars().count() > 16 {
        let truncated: String = player.name.chars().take(15).collect();
        format!("{truncated}…")
    } else {
        player.name.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_player_names_are_shortened_without_splitting_utf8() {
        let player = Player {
            id: 1,
            name: "玩家玩家玩家玩家玩家玩家玩家玩家玩家".into(),
            team: 1,
            connected: true,
        };
        assert_eq!(format_player(&player).chars().count(), 16);
    }
}
