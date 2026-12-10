use std::time::{Duration, Instant};

use eframe::{
    egui::{self, RichText},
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
    theme::{self, Appearance},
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
    appearance: Appearance,
}

impl MinersApp {
    pub fn new(context: &CreationContext<'_>) -> Self {
        theme::apply(&context.egui_ctx, Appearance::Dark);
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
            appearance: Appearance::Dark,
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
        let palette = theme::palette(ui.ctx());
        ui.vertical_centered(|ui| {
            ui.add_space(24.0);
            theme::pill(ui, "MULTIPLAYER MINESWEEPER", palette.accent);
            ui.add_space(8.0);
            ui.heading(RichText::new("Miners").size(46.0).strong());
            ui.label(
                RichText::new("Clear the field. Beat the other teams.")
                    .size(17.0)
                    .color(palette.muted),
            );
            ui.add_space(20.0);
            ui.set_max_width(640.0);
            theme::card(ui.ctx()).show(ui, |ui| {
                ui.vertical(|ui| {
                    theme::section_title(ui, "Connect to a game");
                    ui.label(
                        RichText::new("Create a private room or join with a six-character code.")
                            .color(palette.muted),
                    );
                    ui.add_space(12.0);
                    egui::Grid::new("connection-options")
                        .num_columns(2)
                        .spacing([18.0, 12.0])
                        .show(ui, |ui| {
                            ui.label("Server");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.server)
                                    .desired_width(320.0)
                                    .hint_text("127.0.0.1:7000"),
                            );
                            ui.end_row();
                            ui.label("Player name");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.player_name)
                                    .desired_width(320.0)
                                    .char_limit(24)
                                    .hint_text("1–24 characters"),
                            );
                            ui.end_row();
                            ui.label("Room code");
                            ui.add(
                                egui::TextEdit::singleline(&mut self.room_code)
                                    .desired_width(320.0)
                                    .char_limit(6)
                                    .hint_text("Only needed to join"),
                            );
                            ui.end_row();
                        });

                    ui.add_space(10.0);
                    egui::CollapsingHeader::new("New room settings")
                        .default_open(false)
                        .show(ui, |ui| {
                            self.config_controls(ui);
                        });
                    ui.add_space(10.0);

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
                                .add_sized(
                                    [170.0, 42.0],
                                    theme::accent_button(ui.ctx(), "Create room"),
                                )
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
                                .add_sized([150.0, 42.0], egui::Button::new("Join room"))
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
                                    .add_sized([140.0, 42.0], egui::Button::new("Reconnect"))
                                    .clicked()
                                {
                                    self.connect(connect, context);
                                }
                            }
                        });
                    }
                    if !self.state.status.is_empty() {
                        ui.add_space(10.0);
                        theme::inset_card(ui.ctx()).show(ui, |ui| {
                            ui.label(RichText::new(&self.state.status).color(palette.warning));
                        });
                    }
                });
            });
            ui.add_space(12.0);
            ui.label(
                RichText::new("No account required · LAN-ready · Server-authoritative")
                    .small()
                    .color(palette.muted),
            );
            ui.label(
                RichText::new("For same-computer play, keep the default server address.")
                    .small()
                    .color(palette.muted),
            );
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

        let palette = theme::palette(ui.ctx());
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                theme::pill(ui, "ROOM LOBBY", palette.accent);
                ui.heading("Assemble your teams");
            });
            ui.add_space(12.0);
            theme::inset_card(ui.ctx()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("ROOM").small().color(palette.muted));
                    ui.heading(RichText::new(&self.room_code).monospace());
                    if ui.button("Copy").on_hover_text("Copy room code").clicked() {
                        ui.ctx().copy_text(self.room_code.clone());
                    }
                });
            });
        });
        ui.label(
            RichText::new(format!(
                "{} players · {} teams · Share the room code when you're ready",
                players.len(),
                teams.len()
            ))
            .color(palette.muted),
        );
        ui.add_space(10.0);

        if is_host {
            theme::card(ui.ctx()).show(ui, |ui| {
                theme::section_title(ui, "Host controls");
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
            theme::card(columns[0].ctx()).show(&mut columns[0], |ui| {
                theme::section_title(ui, "Players & teams");
                ui.label(
                    RichText::new("Choose a team for yourself or let the host arrange the match.")
                        .color(palette.muted),
                );
                ui.add_space(8.0);
                egui::ScrollArea::vertical()
                    .id_salt("lobby-players")
                    .max_height(380.0)
                    .show(ui, |ui| {
                        for player in &players {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(
                                    if player.connected {
                                        palette.success
                                    } else {
                                        palette.muted
                                    },
                                    if player.connected { "●" } else { "○" },
                                );
                                ui.label(RichText::new(format_player(player)).strong());
                                if player.id == self.state.host {
                                    theme::pill(ui, "HOST", palette.accent);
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
            });
            theme::card(columns[1].ctx()).show(&mut columns[1], |ui| {
                theme::section_title(ui, "Match rules");
                ui.heading(format!(
                    "{} × {}  ·  {} mines",
                    snapshot.config.width, snapshot.config.height, snapshot.config.mines
                ));
                ui.label(match snapshot.config.mode {
                    GameMode::Shared => "Shared board · highest score wins",
                    GameMode::Race => "Team race · common center · identical mines",
                });
                ui.label(
                    RichText::new("Generation seed is kept secret by the server.")
                        .color(palette.muted),
                );
                theme::pill(
                    ui,
                    if snapshot.config.no_guess {
                        "NO-GUESS · LOGIC VERIFIED"
                    } else {
                        "CLASSIC SEEDED GENERATION"
                    },
                    if snapshot.config.no_guess {
                        palette.success
                    } else {
                        palette.muted
                    },
                );
                if snapshot.config.mode == GameMode::Race {
                    ui.add_space(8.0);
                    ui.label(
                        "Finish order ranks first; exploded teams follow, earliest explosion last.",
                    );
                    ui.small("Reveal every safe cell to finish. The round ends after every team finishes or explodes.");
                } else {
                    ui.add_space(8.0);
                    ui.label("Safe cell +1 · Mine −5");
                    ui.label("Finish: correct flag +10 · wrong flag −2");
                    ui.small("Reveal every safe cell to finish. Marking every mine is not enough.");
                }
                ui.add_space(10.0);
                theme::section_title(ui, "Any team size works");
                ui.label(RichText::new("FFA · n vs n · 2v2v3 · custom teams").color(palette.muted));
            });
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let start = ui
                .add_enabled(
                    is_host && !players.is_empty(),
                    theme::accent_button(ui.ctx(), "Start round").min_size(egui::vec2(190.0, 44.0)),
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
        let palette = theme::palette(context);
        egui::SidePanel::right("scoreboard")
            .default_width(282.0)
            .resizable(true)
            .frame(theme::panel_frame(context))
            .show(context, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.heading(if racing {
                            "Race standings"
                        } else {
                            "Scoreboard"
                        });
                        ui.label(
                            RichText::new(if racing {
                                "Live team progress"
                            } else {
                                "Live team scores"
                            })
                            .color(palette.muted),
                        );
                        theme::inset_card(ui.ctx()).show(ui, |ui| {
                            ui.heading(snapshot.remaining_safe.to_string());
                            ui.label(
                                RichText::new("safe cells left on your board").color(palette.muted),
                            );
                        });
                        if racing {
                            theme::pill(
                                ui,
                                format!(
                                    "IDENTICAL MINES · NO-GUESS {}",
                                    if no_guess { "ON" } else { "OFF" }
                                ),
                                palette.accent,
                            );
                        }
                        ui.add_space(8.0);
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
                            theme::inset_card(ui.ctx()).show(ui, |ui| {
                                let race = race_teams.iter().find(|entry| entry.id == team.id);
                                let rank = ranking
                                    .iter()
                                    .position(|id| *id == team.id)
                                    .map(|position| position + 1);
                                ui.horizontal(|ui| {
                                    let title = if let Some(race) = race {
                                        let show_rank = race.status == RaceStatus::Completed
                                            || phase == GamePhase::Finished;
                                        match (
                                            show_rank,
                                            rank,
                                            race.status,
                                            winners.contains(&team.id),
                                        ) {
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
                                            .color(board::team_label_color(context, team.id)),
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
                        ui.add_space(8.0);
                        theme::section_title(ui, "Players");
                        egui::ScrollArea::vertical()
                            .id_salt("match-players")
                            .max_height(180.0)
                            .show(ui, |ui| {
                                for player in &players {
                                    ui.horizontal(|ui| {
                                        ui.colored_label(
                                            board::team_label_color(context, player.team),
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
                        ui.add_space(8.0);
                        theme::section_title(ui, "Board controls");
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
                        ui.label(
                            RichText::new(format!("Ping {ping}  ·  Action {action}"))
                                .small()
                                .color(palette.muted),
                        );
                        if snapshot.phase == GamePhase::Finished && self.state.is_host() {
                            ui.add_space(8.0);
                            restart = ui
                                .add_sized(
                                    [ui.available_width(), 40.0],
                                    theme::accent_button(ui.ctx(), "New round"),
                                )
                                .clicked();
                        }
                    });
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
        let palette = theme::palette(ui.ctx());
        ui.horizontal_wrapped(|ui| {
            ui.vertical(|ui| {
                ui.heading("Minefield");
                ui.label(
                    RichText::new(match snapshot.config.mode {
                        GameMode::Shared => "One board. Every reveal counts.",
                        GameMode::Race => "Your team's board. Same mines, fastest finish wins.",
                    })
                    .color(palette.muted),
                );
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                theme::pill(
                    ui,
                    match snapshot.phase {
                        GamePhase::Playing => "ROUND IN PROGRESS",
                        GamePhase::Finished => "ROUND COMPLETE",
                        GamePhase::Lobby => "LOBBY",
                    },
                    if snapshot.phase == GamePhase::Finished {
                        palette.success
                    } else {
                        palette.accent
                    },
                );
            });
        });
        ui.add_space(6.0);
        let requested = theme::card(ui.ctx())
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                board::show(ui, snapshot, &self.state, self.cell_size, self.flag_mode)
            })
            .inner;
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
                ui.label("Amber outlines are awaiting server acknowledgement. Cells never reveal hidden mines in network data.");
            });
    }
}

impl eframe::App for MinersApp {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_network();
        self.show_help_window(context);

        let palette = theme::palette(context);
        egui::TopBottomPanel::top("top-bar")
            .exact_height(64.0)
            .frame(theme::toolbar_frame(context))
            .show(context, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("●").size(24.0).color(palette.accent));
                    ui.heading(RichText::new("Miners").size(25.0).strong());
                    ui.separator();
                    ui.label(
                        RichText::new("MULTIPLAYER MINESWEEPER")
                            .small()
                            .color(palette.muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Help").clicked() {
                            self.show_help = true;
                        }
                        if ui.button(self.appearance.toggle_label()).clicked() {
                            self.appearance = self.appearance.toggled();
                            theme::apply(context, self.appearance);
                        }
                        if self.state.online {
                            theme::pill(ui, "●  ONLINE", palette.success);
                        } else if self.connection.is_some() {
                            ui.spinner();
                            ui.label(RichText::new("Connecting").color(palette.muted));
                        } else {
                            theme::pill(ui, "○  OFFLINE", palette.muted);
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
            egui::TopBottomPanel::bottom("connection-status")
                .frame(theme::toolbar_frame(context))
                .show(context, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(&self.state.status);
                        if let Some(snapshot) = &self.state.snapshot {
                            ui.separator();
                            ui.label(
                                RichText::new(format!(
                                    "Room {}  ·  Revision {}",
                                    snapshot.room, snapshot.revision
                                ))
                                .color(palette.muted),
                            );
                            if snapshot.phase == GamePhase::Finished {
                                theme::pill(ui, "ROUND FINISHED", palette.success);
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Disconnect").clicked() {
                                self.leave();
                            }
                        });
                    });
                });
        }

        egui::CentralPanel::default()
            .frame(theme::central_frame(context))
            .show(context, |ui| {
                if self.connection.is_none() && !self.state.online {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.show_connection(ui, context));
                    return;
                }
                let phase = self.state.snapshot.as_ref().map(|snapshot| snapshot.phase);
                match phase {
                    Some(GamePhase::Lobby) => {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| self.show_lobby(ui));
                    }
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
