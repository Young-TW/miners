use std::time::Instant;

use async_channel::Sender;
use gpui::{
    div, prelude::*, px, App, ClickEvent, Context, Div, ElementId, FocusHandle, KeyDownEvent,
    MouseButton, MouseDownEvent, Pixels, Point, Render, SharedString, Stateful, Task, Window,
};
use miners_client_core::{ClientRuntime, TICK_INTERVAL};
use miners_core::{
    GameConfig, GameMode, GamePhase, Player, RaceStatus, RoomSnapshot, Team, DEFAULT_HEIGHT,
    DEFAULT_MINES, DEFAULT_WIDTH,
};
use miners_protocol::{ClientMessage, Connect};

use crate::{
    board::{self, BoardViewState},
    theme::{self, Appearance, Palette},
};

// GPUI 0.3 maps .SystemUIFont to IBM Plex Sans on Linux, which is not a standard system font.
const UI_FONT_FAMILY: &str = if cfg!(target_os = "linux") {
    "DejaVu Sans"
} else {
    ".SystemUIFont"
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputField {
    Server,
    Player,
    Room,
    Team,
    Width,
    Height,
    Mines,
    Seed,
}

impl InputField {
    fn is_numeric(self) -> bool {
        matches!(self, Self::Width | Self::Height | Self::Mines | Self::Seed)
    }

    fn character_limit(self) -> usize {
        match self {
            Self::Player | Self::Team => 24,
            Self::Room => 6,
            Self::Width | Self::Height => 3,
            Self::Mines => 4,
            Self::Seed => 20,
            Self::Server => 255,
        }
    }
}

pub struct MinersView {
    pub(crate) client: ClientRuntime,
    board: BoardViewState,
    focus_handle: FocusHandle,
    wake_sender: Sender<()>,
    _network_task: Task<()>,
    _tick_task: Task<()>,
    server: String,
    player_name: String,
    room_code: String,
    new_team_name: String,
    width: String,
    height: String,
    mines: String,
    seed: String,
    mode: GameMode,
    no_guess: bool,
    pub(crate) flag_mode: bool,
    active_field: Option<InputField>,
    form_error: Option<String>,
    show_help: bool,
    appearance: Appearance,
}

impl MinersView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let (wake_sender, wake_receiver) = async_channel::bounded(128);
        let network_receiver = wake_receiver.clone();
        let network_task = cx.spawn(async move |this, cx| {
            while network_receiver.recv().await.is_ok() {
                if this
                    .update(cx, |view, cx| {
                        view.poll_network();
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let tick_task = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(TICK_INTERVAL).await;
            if this
                .update(cx, |view, cx| {
                    view.poll_network();
                    cx.notify();
                })
                .is_err()
            {
                break;
            }
        });
        let config = GameConfig::default();
        Self {
            client: ClientRuntime::default(),
            board: BoardViewState::default(),
            focus_handle: cx.focus_handle(),
            wake_sender,
            _network_task: network_task,
            _tick_task: tick_task,
            server: "127.0.0.1:7000".into(),
            player_name: "Player".into(),
            room_code: String::new(),
            new_team_name: String::new(),
            width: DEFAULT_WIDTH.to_string(),
            height: DEFAULT_HEIGHT.to_string(),
            mines: DEFAULT_MINES.to_string(),
            seed: config.seed.to_string(),
            mode: GameMode::Shared,
            no_guess: false,
            flag_mode: false,
            active_field: Some(InputField::Player),
            form_error: None,
            show_help: false,
            appearance: Appearance::Dark,
        }
    }

    pub(crate) fn focus_handle(&self) -> &FocusHandle {
        &self.focus_handle
    }

    fn poll_network(&mut self) {
        self.client.poll(Instant::now());
        if let Some(snapshot) = &self.client.state().snapshot {
            self.room_code = snapshot.room.clone();
        }
        let team_editor_visible = self.client.state().online
            && self.client.state().is_host()
            && self
                .client
                .state()
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| snapshot.phase == GamePhase::Lobby);
        if self.active_field == Some(InputField::Team) && !team_editor_visible {
            self.active_field = None;
        }
    }

    fn notifier(&self) -> impl Fn() + Send + Sync + Clone + 'static {
        let sender = self.wake_sender.clone();
        move || {
            let _ = sender.try_send(());
        }
    }

    fn game_config(&self) -> Result<GameConfig, String> {
        let parse = |field: &str, name: &str| {
            field
                .trim()
                .parse::<u64>()
                .map_err(|_| format!("{name} must be a non-negative integer"))
        };
        let config = GameConfig {
            width: parse(&self.width, "Width")?
                .try_into()
                .map_err(|_| "Width must fit in 2–100 cells".to_owned())?,
            height: parse(&self.height, "Height")?
                .try_into()
                .map_err(|_| "Height must fit in 2–100 cells".to_owned())?,
            mines: parse(&self.mines, "Mines")?
                .try_into()
                .map_err(|_| "Mine count is too large".to_owned())?,
            seed: parse(&self.seed, "Seed")?,
            mode: self.mode,
            no_guess: self.no_guess,
        };
        config.validate().map_err(|error| error.to_string())?;
        Ok(config)
    }

    fn create_room(&mut self, cx: &mut Context<Self>) {
        match self.game_config() {
            Ok(config) => {
                self.form_error = None;
                self.active_field = None;
                self.client.connect(
                    &self.server,
                    Connect::Create {
                        player_name: self.player_name.clone(),
                        config,
                    },
                    self.notifier(),
                );
            }
            Err(error) => self.form_error = Some(error),
        }
        cx.notify();
    }

    fn join_room(&mut self, cx: &mut Context<Self>) {
        self.room_code = self.room_code.trim().to_ascii_uppercase();
        self.form_error = None;
        self.active_field = None;
        self.client.connect(
            &self.server,
            Connect::Join {
                room: self.room_code.clone(),
                player_name: self.player_name.clone(),
                session: None,
            },
            self.notifier(),
        );
        cx.notify();
    }

    fn reconnect(&mut self, cx: &mut Context<Self>) {
        let notifier = self.notifier();
        self.client.reconnect(&self.server, notifier);
        self.active_field = None;
        cx.notify();
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        self.client.leave();
        self.active_field = None;
        cx.notify();
    }

    fn send(&mut self, message: ClientMessage, cx: &mut Context<Self>) {
        self.client.send(message);
        cx.notify();
    }

    fn add_team(&mut self, cx: &mut Context<Self>) {
        let name = self.new_team_name.trim().to_owned();
        if name.is_empty() {
            self.form_error = Some("Enter a team name first".into());
        } else {
            self.form_error = None;
            self.client.send(ClientMessage::AddTeam { name });
            self.new_team_name.clear();
            self.active_field = None;
        }
        cx.notify();
    }

    fn restart(&mut self, snapshot: &RoomSnapshot, cx: &mut Context<Self>) {
        let mut config = snapshot.config;
        // Snapshots deliberately redact their generation seed to zero. Advance our last requested
        // seed instead, otherwise every restart after the first would reuse the same public zero.
        let previous = self.seed.trim().parse().unwrap_or(1);
        config.seed = next_seed(previous);
        self.seed = config.seed.to_string();
        self.send(ClientMessage::Restart { config }, cx);
    }

    pub(crate) fn board_click(
        &mut self,
        position: Point<Pixels>,
        secondary: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(snapshot) = self.client.state().snapshot.as_ref() else {
            return;
        };
        if !self.client.state().can_interact_with_board(snapshot) {
            return;
        }
        let index = self
            .client
            .state()
            .snapshot
            .as_ref()
            .and_then(|snapshot| board::index_at(self.board.area.get(), position, snapshot));
        if let Some(index) = index {
            let (index, action, now) =
                board::timestamped_action(index, secondary || self.flag_mode);
            self.active_field = None;
            self.client.action(index, action, now);
            cx.notify();
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let command = event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
        if command && key == "v" {
            if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                self.insert_text(&text.replace(['\n', '\r'], " "));
                cx.notify();
            }
            return;
        }
        let Some(field) = self.active_field else {
            match key {
                "f" => self.flag_mode = !self.flag_mode,
                "?" => self.show_help = !self.show_help,
                _ => {}
            }
            cx.notify();
            return;
        };
        match key {
            "escape" => self.active_field = None,
            "backspace" => {
                self.field_value_mut(field).pop();
            }
            "tab" => {
                let next = if event.keystroke.modifiers.shift {
                    previous_field(field, !self.client.state().online)
                } else {
                    next_field(field, !self.client.state().online)
                };
                self.active_field = Some(next);
            }
            "enter" => {
                if !self.client.has_connection() {
                    self.create_room(cx);
                } else if field == InputField::Team {
                    self.add_team(cx);
                } else {
                    self.active_field = None;
                }
            }
            _ if !command => {
                if let Some(text) = &event.keystroke.key_char {
                    self.insert_text(text);
                }
            }
            _ => {}
        }
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn insert_text(&mut self, text: &str) {
        let Some(field) = self.active_field else {
            return;
        };
        for character in text.chars() {
            if character.is_control() || (field.is_numeric() && !character.is_ascii_digit()) {
                continue;
            }
            let value = self.field_value_mut(field);
            if value.chars().count() >= field.character_limit() {
                break;
            }
            if field == InputField::Room {
                value.extend(character.to_uppercase());
            } else {
                value.push(character);
            }
        }
    }

    fn field_value(&self, field: InputField) -> &str {
        match field {
            InputField::Server => &self.server,
            InputField::Player => &self.player_name,
            InputField::Room => &self.room_code,
            InputField::Team => &self.new_team_name,
            InputField::Width => &self.width,
            InputField::Height => &self.height,
            InputField::Mines => &self.mines,
            InputField::Seed => &self.seed,
        }
    }

    fn field_value_mut(&mut self, field: InputField) -> &mut String {
        match field {
            InputField::Server => &mut self.server,
            InputField::Player => &mut self.player_name,
            InputField::Room => &mut self.room_code,
            InputField::Team => &mut self.new_team_name,
            InputField::Width => &mut self.width,
            InputField::Height => &mut self.height,
            InputField::Mines => &mut self.mines,
            InputField::Seed => &mut self.seed,
        }
    }

    fn render_connection(&mut self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let palette = theme::palette(self.appearance);
        let connecting = self.client.has_connection();
        let can_reconnect = self.client.can_reconnect();
        div()
            .id("connection-scroll")
            .size_full()
            .overflow_y_scroll()
            .p_8()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w(px(720.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_2()
                            .pb_4()
                            .child(pill("MULTIPLAYER MINESWEEPER", palette, palette.accent))
                            .child(div().text_3xl().font_weight(gpui::FontWeight::SEMIBOLD).child("Miners · GPUI"))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.muted)
                                    .child("Clear the field. Beat the other teams."),
                            ),
                    )
                    .child(
                        card(palette)
                            .p_5()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(section_title("Connect to a game", palette))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(palette.muted)
                                    .child("Create a private room or join with a six-character code."),
                            )
                            .child(self.input_row("Server", InputField::Server, "127.0.0.1:7000", palette, cx))
                            .child(self.input_row("Player name", InputField::Player, "1–24 characters", palette, cx))
                            .child(self.input_row("Room code", InputField::Room, "Only needed to join", palette, cx))
                            .child(section_title("New room settings", palette))
                            .child(
                                div()
                                    .flex()
                                    .gap_3()
                                    .child(self.input_row("Width", InputField::Width, "20", palette, cx))
                                    .child(self.input_row("Height", InputField::Height, "16", palette, cx)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_3()
                                    .child(self.input_row("Mines", InputField::Mines, "50", palette, cx))
                                    .child(self.input_row("Map seed", InputField::Seed, "1", palette, cx)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(action_button(
                                        "toggle-mode",
                                        match self.mode {
                                            GameMode::Shared => "Mode: Shared board",
                                            GameMode::Race => "Mode: Team race",
                                        },
                                        palette,
                                        false,
                                        true,
                                        cx.listener(|this, _, _, cx| {
                                            this.mode = match this.mode {
                                                GameMode::Shared => GameMode::Race,
                                                GameMode::Race => GameMode::Shared,
                                            };
                                            cx.notify();
                                        }),
                                    ))
                                    .child(action_button(
                                        "toggle-no-guess",
                                        if self.no_guess { "No-guess: ON" } else { "No-guess: OFF" },
                                        palette,
                                        self.no_guess,
                                        true,
                                        cx.listener(|this, _, _, cx| {
                                            this.no_guess = !this.no_guess;
                                            cx.notify();
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.muted)
                                    .child("The server adds secret entropy. No-guess layouts are proven solvable by logic."),
                            )
                            .child(if connecting {
                                action_button(
                                    "cancel-connect",
                                    "Cancel connecting",
                                    palette,
                                    false,
                                    true,
                                    cx.listener(|this, _, _, cx| this.leave(cx)),
                                )
                                .into_any_element()
                            } else {
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(action_button(
                                        "create-room",
                                        "Create room",
                                        palette,
                                        true,
                                        true,
                                        cx.listener(|this, _, _, cx| this.create_room(cx)),
                                    ))
                                    .child(action_button(
                                        "join-room",
                                        "Join room",
                                        palette,
                                        false,
                                        true,
                                        cx.listener(|this, _, _, cx| this.join_room(cx)),
                                    ))
                                    .child(action_button(
                                        "reconnect",
                                        "Reconnect",
                                        palette,
                                        false,
                                        can_reconnect,
                                        cx.listener(|this, _, _, cx| this.reconnect(cx)),
                                    ))
                                    .into_any_element()
                            }),
                    )
                    .children(self.form_error.as_ref().map(|error| {
                        status_card(error, palette, palette.danger)
                    }))
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child("Tab moves between fields · Ctrl/Cmd+V pastes · Enter creates a room"),
                    ),
            )
            .into_any_element()
    }

    fn input_row(
        &self,
        label: &'static str,
        field: InputField,
        placeholder: &'static str,
        palette: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let value = self.field_value(field);
        let display = if value.is_empty() && self.active_field != Some(field) {
            placeholder.into()
        } else if self.active_field == Some(field) {
            format!("{value}▏")
        } else {
            value.into()
        };
        let text_color = if value.is_empty() && self.active_field != Some(field) {
            palette.muted
        } else {
            palette.text
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .flex_1()
            .child(div().text_xs().text_color(palette.muted).child(label))
            .child(
                div()
                    .id(field_id(field))
                    .h(px(38.0))
                    .px_3()
                    .flex()
                    .items_center()
                    .rounded_md()
                    .bg(palette.inset)
                    .border_1()
                    .border_color(if self.active_field == Some(field) {
                        palette.accent
                    } else {
                        palette.border
                    })
                    .cursor_text()
                    .text_sm()
                    .text_color(text_color)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            this.active_field = Some(field);
                            window.focus(&this.focus_handle, cx);
                            cx.notify();
                        }),
                    )
                    .child(display),
            )
    }

    fn render_lobby(
        &mut self,
        snapshot: &RoomSnapshot,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let palette = theme::palette(self.appearance);
        let is_host = self.client.state().is_host();
        let local_player = self.client.state().player;
        let players = snapshot.players.clone();
        let teams = snapshot.teams.clone();
        let config = snapshot.config;
        let mut roster = div().flex().flex_col().gap_2();
        for player in players {
            let mut team_buttons = div().flex().flex_wrap().gap_1();
            for team in &teams {
                let player_id = player.id;
                let team_id = team.id;
                team_buttons = team_buttons.child(action_button(
                    format!("team-{}-{}", player.id, team.id),
                    team.name.clone(),
                    palette,
                    player.team == team.id,
                    is_host || player.id == local_player,
                    cx.listener(move |this, _, _, cx| {
                        this.send(
                            ClientMessage::SetTeam {
                                player: player_id,
                                team: team_id,
                            },
                            cx,
                        );
                    }),
                ));
            }
            roster = roster.child(
                div()
                    .p_3()
                    .rounded_md()
                    .bg(palette.inset)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(
                                div()
                                    .text_color(theme::team_color(player.team))
                                    .child(if player.connected { "●" } else { "○" }),
                            )
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(format_player(&player)),
                            )
                            .children(
                                (player.id == self.client.state().host)
                                    .then(|| pill("HOST", palette, palette.accent)),
                            )
                            .children(
                                (player.id == local_player)
                                    .then(|| pill("YOU", palette, palette.success)),
                            ),
                    )
                    .child(team_buttons),
            );
        }

        div()
            .id("lobby-scroll")
            .size_full()
            .overflow_y_scroll()
            .p_5()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(pill("ROOM LOBBY", palette, palette.accent))
                    .child(div().text_2xl().font_weight(gpui::FontWeight::SEMIBOLD).child("Assemble your teams"))
                    .child(pill(format!("ROOM {}", snapshot.room), palette, palette.success)),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(palette.muted)
                    .child(format!("{} players · {} teams · any team size works", snapshot.players.len(), snapshot.teams.len())),
            )
            .children(is_host.then(|| {
                card(palette)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(section_title("Host controls", palette))
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap_2()
                            .child(self.input_row("New team name", InputField::Team, "1–24 characters", palette, cx))
                            .child(action_button(
                                "add-team",
                                "Add team",
                                palette,
                                false,
                                true,
                                cx.listener(|this, _, _, cx| this.add_team(cx)),
                            ))
                            .child(action_button(
                                "make-ffa",
                                "One player per team (FFA)",
                                palette,
                                false,
                                true,
                                cx.listener(|this, _, _, cx| this.send(ClientMessage::MakeFfa, cx)),
                            )),
                    )
            }))
            .child(
                div()
                    .flex()
                    .gap_4()
                    .items_start()
                    .child(
                        card(palette)
                            .w_1_2()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(section_title("Players & teams", palette))
                            .child(div().text_xs().text_color(palette.muted).child("Choose your own team, or let the host arrange everyone."))
                            .child(roster),
                    )
                    .child(
                        card(palette)
                            .w_1_2()
                            .p_4()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(section_title("Match rules", palette))
                            .child(div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).child(format!("{} × {} · {} mines", config.width, config.height, config.mines)))
                            .child(match config.mode {
                                GameMode::Shared => "Shared board · highest score wins",
                                GameMode::Race => "Team race · common center · identical mines",
                            })
                            .child(pill(
                                if config.no_guess { "NO-GUESS · LOGIC VERIFIED" } else { "CLASSIC SEEDED GENERATION" },
                                palette,
                                if config.no_guess { palette.success } else { palette.muted },
                            ))
                            .child(div().text_sm().text_color(palette.muted).child("Reveal every safe cell to finish. Marking every mine is not enough."))
                            .child(div().text_sm().child("Safe reveal +1 · Mine −5 · Correct flag/auto-solved mine +10 · Wrong flag −2")),
                    ),
            )
            .children(self.form_error.as_ref().map(|error| status_card(error, palette, palette.danger)))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(action_button(
                        "start-round",
                        "Start round",
                        palette,
                        true,
                        is_host && !snapshot.players.is_empty(),
                        cx.listener(|this, _, _, cx| {
                            this.active_field = None;
                            this.send(ClientMessage::Start, cx);
                        }),
                    ))
                    .child(action_button(
                        "leave-lobby",
                        "Leave room",
                        palette,
                        false,
                        true,
                        cx.listener(|this, _, _, cx| this.leave(cx)),
                    ))
                    .child(div().text_sm().text_color(palette.muted).child(format!("Connected as player {}", local_player))),
            )
            .into_any_element()
    }

    fn render_scores(&self, snapshot: &RoomSnapshot, cx: &mut Context<Self>) -> gpui::AnyElement {
        let palette = theme::palette(self.appearance);
        let racing = snapshot.config.mode == GameMode::Race;
        let mut teams = snapshot.teams.clone();
        if racing {
            teams.sort_by_key(|team| {
                snapshot
                    .ranking
                    .iter()
                    .position(|candidate| *candidate == team.id)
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
        let state = self.client.state();
        let ping = state
            .ping_rtt
            .map(|rtt| format!("{} ms", rtt.as_millis()))
            .unwrap_or_else(|| "measuring…".into());
        let action = state
            .action_rtt
            .map(|rtt| format!("{} ms", rtt.as_millis()))
            .unwrap_or_else(|| "no actions yet".into());
        let mut scoreboard = div()
            .id("score-scroll")
            .w(px(290.0))
            .h_full()
            .overflow_y_scroll()
            .bg(palette.panel)
            .border_l_1()
            .border_color(palette.border)
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(section_title(
                if racing {
                    "Race standings"
                } else {
                    "Scoreboard"
                },
                palette,
            ))
            .child(
                div()
                    .p_3()
                    .rounded_md()
                    .bg(palette.inset)
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(snapshot.remaining_safe.to_string()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child("safe cells left on your board"),
                    ),
            );
        for team in &teams {
            scoreboard = scoreboard.child(team_score(snapshot, team, palette));
        }
        scoreboard = scoreboard
            .child(section_title("Board controls", palette))
            .child(action_button(
                "flag-mode",
                if self.flag_mode {
                    "Flag mode: ON (F)"
                } else {
                    "Flag mode: OFF (F)"
                },
                palette,
                self.flag_mode,
                true,
                cx.listener(|this, _, _, cx| {
                    this.flag_mode = !this.flag_mode;
                    cx.notify();
                }),
            ))
            .child(
                div()
                    .text_xs()
                    .text_color(palette.muted)
                    .child("Left click: reveal / chord\nRight click: flag\nBoard size: auto-fit"),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.muted)
                    .child(format!("Ping {ping} · Action {action}")),
            );
        if snapshot.phase == GamePhase::Finished && self.client.state().is_host() {
            let next_snapshot = snapshot.clone();
            scoreboard = scoreboard.child(action_button(
                "restart-round",
                "New round · next seed",
                palette,
                true,
                true,
                cx.listener(move |this, _, _, cx| this.restart(&next_snapshot, cx)),
            ));
        }
        scoreboard.into_any_element()
    }

    fn render_game(&mut self, snapshot: &RoomSnapshot, cx: &mut Context<Self>) -> Div {
        let palette = theme::palette(self.appearance);
        let board = self
            .board
            .render(snapshot, self.client.state(), palette, cx);
        div()
            .size_full()
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(62.0))
                    .px_5()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Minefield"),
                    )
                    .child(div().text_sm().text_color(palette.muted).child(
                        match snapshot.config.mode {
                            GameMode::Shared => "One board. Every reveal counts.",
                            GameMode::Race => "Your team's board. Same mines, fastest finish wins.",
                        },
                    ))
                    .child(pill(
                        match snapshot.phase {
                            GamePhase::Playing => "ROUND IN PROGRESS",
                            GamePhase::Finished => "ROUND COMPLETE",
                            GamePhase::Lobby => "LOBBY",
                        },
                        palette,
                        if snapshot.phase == GamePhase::Finished {
                            palette.success
                        } else {
                            palette.accent
                        },
                    ))
                    .child(pill(
                        if snapshot.config.no_guess {
                            "NO-GUESS ON"
                        } else {
                            "NO-GUESS OFF"
                        },
                        palette,
                        if snapshot.config.no_guess {
                            palette.success
                        } else {
                            palette.muted
                        },
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .flex()
                    .child(div().flex_1().min_w(px(0.0)).h_full().p_3().child(board))
                    .child(self.render_scores(snapshot, cx)),
            )
    }

    fn render_help(&self, cx: &mut Context<Self>) -> Div {
        let palette = theme::palette(self.appearance);
        div()
            .bg(palette.card)
            .border_b_1()
            .border_color(palette.border)
            .p_4()
            .flex()
            .flex_col()
            .gap_1()
            .text_sm()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(section_title("How to play", palette))
                    .child(action_button(
                        "close-help",
                        "Close",
                        palette,
                        false,
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.show_help = false;
                            cx.notify();
                        }),
                    )),
            )
            .child("Reveal hidden cells; click a revealed number to chord when adjacent flags match.")
            .child("Safe reveal +1 · Mine −5 · Correct flag/auto-solved mine +10 · Wrong flag −2 at round end.")
            .child("Yellow borders are pending ACK. You must reveal every safe cell; flagging every mine is not enough.")
            .child("Race teams use private boards with identical mines. Finished and exploded teams cannot act again.")
            .child("Race: first reveal of each safe coordinate earns an extra +1 across all teams.")
            .child("Race finish: +round(3BV × 3BV/s), timed by the server; exploded teams receive none.")
    }
}

impl Render for MinersView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::palette(self.appearance);
        let online = self.client.state().online;
        let status = self.client.state().status.clone();
        let snapshot = self.client.state().snapshot.clone();
        let revision = snapshot.as_ref().map(|snapshot| snapshot.revision);
        let content = if online {
            match snapshot.as_ref().map(|snapshot| snapshot.phase) {
                Some(GamePhase::Lobby) => self.render_lobby(snapshot.as_ref().unwrap(), cx),
                Some(GamePhase::Playing | GamePhase::Finished) => self
                    .render_game(snapshot.as_ref().unwrap(), cx)
                    .into_any_element(),
                None => div()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(palette.muted)
                    .child("Connecting and synchronizing…")
                    .into_any_element(),
            }
        } else {
            // Keep the form and its cancel action reachable while the socket worker connects.
            self.render_connection(cx)
        };

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .flex()
            .flex_col()
            .bg(palette.window)
            .text_color(palette.text)
            .font_family(UI_FONT_FAMILY)
            .child(
                div()
                    .h(px(58.0))
                    .px_5()
                    .bg(palette.panel)
                    .border_b_1()
                    .border_color(palette.border)
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().text_xl().text_color(palette.accent).child("●"))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Miners"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.muted)
                            .child("GPUI · MULTIPLAYER MINESWEEPER"),
                    )
                    .child(div().flex_1())
                    .child(pill(
                        if online {
                            "● ONLINE"
                        } else if self.client.has_connection() {
                            "CONNECTING"
                        } else {
                            "○ OFFLINE"
                        },
                        palette,
                        if online {
                            palette.success
                        } else {
                            palette.muted
                        },
                    ))
                    .child(action_button(
                        "help",
                        "Help",
                        palette,
                        false,
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.show_help = !this.show_help;
                            cx.notify();
                        }),
                    ))
                    .child(action_button(
                        "appearance",
                        self.appearance.toggle_label(),
                        palette,
                        false,
                        true,
                        cx.listener(|this, _, _, cx| {
                            this.appearance = this.appearance.toggled();
                            cx.notify();
                        }),
                    )),
            )
            .children(self.show_help.then(|| self.render_help(cx)))
            .child(div().flex_1().min_h(px(0.0)).child(content))
            .child(
                div()
                    .min_h(px(38.0))
                    .px_5()
                    .bg(palette.panel)
                    .border_t_1()
                    .border_color(palette.border)
                    .flex()
                    .items_center()
                    .gap_3()
                    .text_xs()
                    .child(div().flex_1().child(status))
                    .children(revision.map(|revision| {
                        div()
                            .text_color(palette.muted)
                            .child(format!("Revision {revision}"))
                    }))
                    .children(online.then(|| {
                        action_button(
                            "disconnect",
                            "Disconnect",
                            palette,
                            false,
                            true,
                            cx.listener(|this, _, _, cx| this.leave(cx)),
                        )
                    })),
            )
    }
}

fn card(palette: Palette) -> Div {
    div()
        .bg(palette.card)
        .border_1()
        .border_color(palette.border)
        .rounded_lg()
}

fn section_title(title: &'static str, palette: Palette) -> Div {
    div()
        .text_base()
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(palette.text)
        .child(title)
}

fn pill(label: impl Into<SharedString>, palette: Palette, color: gpui::Hsla) -> Div {
    div()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(palette.inset)
        .text_xs()
        .text_color(color)
        .child(label.into())
}

fn status_card(message: &str, palette: Palette, color: gpui::Hsla) -> Div {
    div()
        .p_3()
        .rounded_md()
        .bg(palette.inset)
        .text_sm()
        .text_color(color)
        .child(message.to_owned())
}

#[allow(clippy::too_many_arguments)]
fn action_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    palette: Palette,
    primary: bool,
    enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let button = div()
        .id(id)
        .h(px(34.0))
        .px_3()
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_1()
        .border_color(if primary {
            palette.accent
        } else {
            palette.border
        })
        .bg(if primary {
            palette.accent
        } else {
            palette.inset
        })
        .text_sm()
        .text_color(if primary {
            palette.accent_text
        } else {
            palette.text
        })
        .child(label.into());
    if enabled {
        button
            .cursor_pointer()
            .hover(|style| style.border_color(palette.accent))
            .on_click(on_click)
    } else {
        button.opacity(0.45)
    }
}

fn team_score(snapshot: &RoomSnapshot, team: &Team, palette: Palette) -> Div {
    let race = snapshot
        .race_teams
        .iter()
        .find(|candidate| candidate.id == team.id);
    let rank = snapshot
        .ranking
        .iter()
        .position(|candidate| *candidate == team.id)
        .map(|position| position + 1);
    let winner = snapshot.winners.contains(&team.id);
    let title = match (race, rank, winner) {
        (Some(race), Some(rank), _)
            if race.status == RaceStatus::Completed || snapshot.phase == GamePhase::Finished =>
        {
            format!("#{rank} {}{}", if winner { "★ " } else { "" }, team.name)
        }
        (_, _, true) => format!("★ {}", team.name),
        _ => team.name.clone(),
    };
    let details = race.map(|race| {
        format!(
            "{} · {} safe left",
            match race.status {
                RaceStatus::Racing => "Racing",
                RaceStatus::Completed => "Completed",
                RaceStatus::Exploded => "Exploded",
            },
            race.remaining_safe
        )
    });
    div()
        .p_3()
        .rounded_md()
        .bg(palette.inset)
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme::team_color(team.id))
                        .child(title),
                )
                .child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(team.score.to_string()),
                ),
        )
        .children(details.map(|details| div().text_xs().text_color(palette.muted).child(details)))
        .child(div().text_xs().text_color(palette.muted).child(format!(
            "{} safe · {} mines · {}✓ · {}✗ flags",
            team.stats.safe_revealed,
            team.stats.mines_hit,
            team.stats.correct_flags,
            team.stats.wrong_flags
        )))
}

fn format_player(player: &Player) -> String {
    if player.name.chars().count() > 20 {
        format!("{}…", player.name.chars().take(19).collect::<String>())
    } else {
        player.name.clone()
    }
}

const fn next_seed(seed: u64) -> u64 {
    seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1)
}

fn field_id(field: InputField) -> String {
    format!("input-{field:?}")
}

fn connection_fields() -> [InputField; 7] {
    [
        InputField::Server,
        InputField::Player,
        InputField::Room,
        InputField::Width,
        InputField::Height,
        InputField::Mines,
        InputField::Seed,
    ]
}

fn next_field(field: InputField, connection: bool) -> InputField {
    if !connection {
        return InputField::Team;
    }
    let fields = connection_fields();
    let index = fields
        .iter()
        .position(|candidate| *candidate == field)
        .unwrap_or(0);
    fields[(index + 1) % fields.len()]
}

fn previous_field(field: InputField, connection: bool) -> InputField {
    if !connection {
        return InputField::Team;
    }
    let fields = connection_fields();
    let index = fields
        .iter()
        .position(|candidate| *candidate == field)
        .unwrap_or(0);
    fields[(index + fields.len() - 1) % fields.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_progress_is_deterministic_and_wraps() {
        assert_eq!(next_seed(0), 1);
        assert_eq!(
            next_seed(u64::MAX),
            1u64.wrapping_sub(6_364_136_223_846_793_005)
        );
    }

    #[test]
    fn field_navigation_wraps_in_both_directions() {
        assert_eq!(next_field(InputField::Seed, true), InputField::Server);
        assert_eq!(previous_field(InputField::Server, true), InputField::Seed);
        assert_eq!(next_field(InputField::Team, false), InputField::Team);
    }
}
