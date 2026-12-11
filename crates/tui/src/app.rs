use std::{
    io,
    sync::mpsc::{self, Sender},
    time::Instant,
};

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use miners_client_core::ClientRuntime;
use miners_core::{Action, GameConfig, GamePhase};
use miners_protocol::{ClientMessage, Connect};
use ratatui::widgets::TableState;

use crate::{
    board_view::BoardView,
    form::{next_seed, ConnectionForm, ConnectionRequest, FormAction, TextField},
    input::{cycle_index, move_selection, Cursor, Direction},
};

#[derive(Debug)]
pub enum Wake {
    Terminal(io::Result<Event>),
    Network,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modal {
    Quit,
    Disconnect,
}

#[derive(Debug)]
pub struct LobbyView {
    pub selected_player: usize,
    pub table: TableState,
    pub new_team: TextField,
    pub editing_team: bool,
}

impl Default for LobbyView {
    fn default() -> Self {
        Self {
            selected_player: 0,
            table: TableState::default(),
            new_team: TextField::new("", 24),
            editing_team: false,
        }
    }
}

pub struct App {
    pub client: ClientRuntime,
    pub form: ConnectionForm,
    pub lobby: LobbyView,
    pub board: BoardView,
    pub cursor: Cursor,
    pub flag_mode: bool,
    pub help_open: bool,
    pub help_scroll: u16,
    pub modal: Option<Modal>,
    pub local_status: Option<String>,
    pub should_quit: bool,
    wake: Sender<Wake>,
    last_requested_seed: u64,
    board_size: Option<(u16, u16)>,
    was_online: bool,
}

impl App {
    pub fn new(wake: Sender<Wake>) -> Self {
        let form = ConnectionForm::default();
        let last_requested_seed = form.seed.value().parse().unwrap_or(1);
        Self {
            client: ClientRuntime::default(),
            form,
            lobby: LobbyView::default(),
            board: BoardView::default(),
            cursor: Cursor::default(),
            flag_mode: false,
            help_open: false,
            help_scroll: 0,
            modal: None,
            local_status: None,
            should_quit: false,
            wake,
            last_requested_seed,
            board_size: None,
            was_online: false,
        }
    }

    /// A constructor useful for focused frontend tests and non-terminal embedding.
    pub fn offline() -> (Self, mpsc::Receiver<Wake>) {
        let (wake, receiver) = mpsc::channel();
        (Self::new(wake), receiver)
    }

    pub fn poll(&mut self, now: Instant) {
        self.client.poll(now);
        self.synchronize_view();
    }

    fn synchronize_view(&mut self) {
        let online = self.client.state().online;
        if self.was_online && !online {
            // A stale informational hint must never hide the runtime's disconnect reason.
            self.local_status = None;
        }
        if online && !self.was_online {
            self.local_status = None;
            if let Some(snapshot) = &self.client.state().snapshot {
                self.lobby.selected_player = snapshot
                    .players
                    .iter()
                    .position(|player| player.id == self.client.state().player)
                    .unwrap_or(0);
            }
        }
        self.was_online = online;

        let Some(snapshot) = &self.client.state().snapshot else {
            return;
        };
        if self.form.room.value() != snapshot.room {
            self.form.room.set(&snapshot.room);
        }
        let size = (snapshot.config.width, snapshot.config.height);
        if self.board_size != Some(size) {
            self.cursor = Cursor::centered(size.0, size.1);
            self.board.reset_scroll();
            self.board_size = Some(size);
        } else {
            // Full snapshots can arrive after reconnect or a restart. Never retain an index from a
            // larger previous board, even if input has not happened since the replacement.
            self.cursor.clamp(size.0, size.1);
        }
        self.lobby.selected_player = self
            .lobby
            .selected_player
            .min(snapshot.players.len().saturating_sub(1));
    }

    pub fn handle_event(&mut self, event: Event) {
        match event {
            Event::Key(key) if matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) => {
                self.handle_key(key);
            }
            Event::Mouse(mouse) => self.handle_mouse(mouse),
            Event::Paste(text) => self.handle_paste(&text),
            Event::Resize(_, _) => self.board.invalidate_geometry(),
            _ => {}
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.should_quit = true;
            return;
        }
        if let Some(modal) = self.modal {
            self.handle_modal_key(modal, key);
            return;
        }
        if key.code == KeyCode::F(1) {
            self.help_open = !self.help_open;
            self.help_scroll = 0;
            return;
        }
        if self.help_open {
            self.handle_help_key(key);
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('q') {
            self.modal = Some(Modal::Quit);
            return;
        }

        if self.client.has_connection() && !self.client.state().online {
            match key.code {
                KeyCode::Esc => self.cancel_connection(),
                KeyCode::Char('q') => self.modal = Some(Modal::Quit),
                _ => {}
            }
            return;
        }

        if !self.client.state().online {
            self.handle_connection_key(key);
            return;
        }

        let phase = self
            .client
            .state()
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.phase);
        match phase {
            Some(GamePhase::Lobby) => self.handle_lobby_key(key),
            Some(GamePhase::Playing | GamePhase::Finished) => self.handle_match_key(key),
            None => {}
        }
    }

    fn handle_help_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::F(1) | KeyCode::Char('?') => {
                self.help_open = false;
                self.help_scroll = 0;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                self.help_scroll = self.help_scroll.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.help_scroll = self.help_scroll.saturating_add(1);
            }
            KeyCode::PageUp => self.help_scroll = self.help_scroll.saturating_sub(10),
            KeyCode::PageDown => self.help_scroll = self.help_scroll.saturating_add(10),
            KeyCode::Home => self.help_scroll = 0,
            _ => {}
        }
    }

    fn handle_modal_key(&mut self, modal: Modal, key: KeyEvent) {
        match key.code {
            KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('Y') => match modal {
                Modal::Quit => self.should_quit = true,
                Modal::Disconnect => self.leave(),
            },
            KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Char('q') => {
                self.modal = None;
            }
            _ => {}
        }
    }

    fn handle_connection_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::F(5) => self.start_form_action(FormAction::Create),
            KeyCode::F(6) => self.start_form_action(FormAction::Join),
            KeyCode::F(7) => self.start_form_action(FormAction::Reconnect),
            KeyCode::Char('n') if key.modifiers.contains(KeyModifiers::ALT) => {
                self.last_requested_seed = next_seed(self.last_requested_seed);
                self.form.seed.set(&self.last_requested_seed.to_string());
                self.local_status = Some("A new generation seed is ready.".into());
            }
            KeyCode::Char('?') if !self.form.is_editing() => {
                self.help_open = true;
                self.help_scroll = 0;
            }
            _ => {
                if let Some(action) = self.form.handle_key(key) {
                    self.start_form_action(action);
                } else {
                    self.local_status = None;
                }
            }
        }
    }

    fn start_form_action(&mut self, action: FormAction) {
        self.local_status = None;
        match action {
            FormAction::Create => match self.form.create_request() {
                Ok(request) => self.connect(request),
                Err(error) => self.local_status = Some(error),
            },
            FormAction::Join => match self.form.join_request() {
                Ok(request) => self.connect(request),
                Err(error) => self.local_status = Some(error),
            },
            FormAction::Reconnect => self.reconnect(),
            FormAction::Quit => self.modal = Some(Modal::Quit),
        }
    }

    fn connect(&mut self, request: ConnectionRequest) {
        if let Connect::Create { config, .. } = &request.connect {
            // This is deliberately independent from snapshots: the server redacts their seed.
            self.last_requested_seed = config.seed;
            self.form.seed.set(&config.seed.to_string());
        }
        self.form.server.set(request.server.trim());
        self.board_size = None;
        self.was_online = false;
        let notify = self.notifier();
        self.client
            .connect(&request.server, request.connect, notify);
    }

    fn reconnect(&mut self) {
        // Match the visible form and the other frontends: an edited address is intentional.
        let server = self.form.server.value().trim().to_owned();
        if server.is_empty() {
            self.local_status = Some("Enter a server address before reconnecting.".into());
            return;
        }
        if !self.client.can_reconnect() {
            self.local_status = Some("No previous room is available to reconnect to.".into());
            return;
        }
        self.board_size = None;
        self.was_online = false;
        let notify = self.notifier();
        if !self.client.reconnect(&server, notify) {
            self.local_status = Some("No previous room is available to reconnect to.".into());
        }
    }

    fn notifier(&self) -> impl Fn() + Send + Sync + 'static + Clone {
        let wake = self.wake.clone();
        move || {
            let _ = wake.send(Wake::Network);
        }
    }

    pub fn cancel_connection(&mut self) {
        self.client.leave();
        self.board_size = None;
        self.was_online = false;
        self.local_status = Some("Connection cancelled.".into());
    }

    pub fn leave(&mut self) {
        self.client.leave();
        self.board_size = None;
        self.was_online = false;
        self.modal = None;
        self.lobby.editing_team = false;
        self.local_status = Some("Disconnected. Your connection form is still available.".into());
    }

    fn handle_lobby_key(&mut self, key: KeyEvent) {
        if self.lobby.editing_team {
            self.handle_new_team_key(key);
            return;
        }
        let player_count = self
            .client
            .state()
            .snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.players.len());
        match key.code {
            KeyCode::Char('?') => {
                self.help_open = true;
                self.help_scroll = 0;
            }
            KeyCode::Char('q') => self.modal = Some(Modal::Quit),
            KeyCode::Char('d') => self.modal = Some(Modal::Disconnect),
            KeyCode::Up | KeyCode::Char('k') => {
                self.lobby.selected_player =
                    move_selection(self.lobby.selected_player, -1, player_count);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.lobby.selected_player =
                    move_selection(self.lobby.selected_player, 1, player_count);
            }
            KeyCode::Home => self.lobby.selected_player = 0,
            KeyCode::End => self.lobby.selected_player = player_count.saturating_sub(1),
            KeyCode::PageUp => {
                self.lobby.selected_player =
                    move_selection(self.lobby.selected_player, -10, player_count);
            }
            KeyCode::PageDown => {
                self.lobby.selected_player =
                    move_selection(self.lobby.selected_player, 10, player_count);
            }
            KeyCode::Left | KeyCode::Char('h') => self.cycle_selected_team(-1),
            KeyCode::Right | KeyCode::Char('l') => self.cycle_selected_team(1),
            KeyCode::Char('t') => self.cycle_own_team(),
            KeyCode::Char('a') if self.client.state().is_host() => {
                self.lobby.editing_team = true;
                self.lobby.new_team.end();
            }
            KeyCode::Char('f') if self.client.state().is_host() => {
                self.local_status = None;
                self.client.send(ClientMessage::MakeFfa);
            }
            KeyCode::Char('s') if self.client.state().is_host() => {
                if player_count == 0 {
                    self.local_status = Some("At least one player is required to start.".into());
                } else {
                    self.local_status = None;
                    self.client.send(ClientMessage::Start);
                }
            }
            _ => {}
        }
    }

    fn handle_new_team_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.lobby.editing_team = false;
                self.lobby.new_team.clear();
            }
            KeyCode::Enter => {
                let name = self.lobby.new_team.value().trim();
                if name.is_empty()
                    || name.chars().count() > 24
                    || name.chars().any(char::is_control)
                {
                    self.local_status =
                        Some("Team name must contain 1 to 24 non-control characters.".into());
                    return;
                }
                let name = name.to_owned();
                self.client.send(ClientMessage::AddTeam { name });
                self.lobby.editing_team = false;
                self.lobby.new_team.clear();
                self.local_status = None;
            }
            KeyCode::F(1) => {
                self.help_open = true;
                self.help_scroll = 0;
            }
            _ => {
                // Reuse text editing behavior through the connection form's field-independent
                // `TextField`; lobby labels and shortcuts remain inactive while entering a name.
                match key.code {
                    KeyCode::Char(character)
                        if !key
                            .modifiers
                            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                    {
                        self.lobby.new_team.insert(character);
                    }
                    KeyCode::Backspace => self.lobby.new_team.backspace(),
                    KeyCode::Delete => self.lobby.new_team.delete(),
                    KeyCode::Left => self.lobby.new_team.move_left(),
                    KeyCode::Right => self.lobby.new_team.move_right(),
                    KeyCode::Home => self.lobby.new_team.home(),
                    KeyCode::End => self.lobby.new_team.end(),
                    _ => {}
                }
            }
        }
    }

    fn cycle_own_team(&mut self) {
        let player = self.client.state().player;
        let Some(index) = self.client.state().snapshot.as_ref().and_then(|snapshot| {
            snapshot
                .players
                .iter()
                .position(|candidate| candidate.id == player)
        }) else {
            return;
        };
        self.lobby.selected_player = index;
        self.cycle_selected_team(1);
    }

    fn cycle_selected_team(&mut self, delta: i32) {
        match self.team_change_message(delta) {
            Ok(Some(message)) => {
                self.client.send(message);
                self.local_status = None;
            }
            Ok(None) => {
                self.local_status = Some("Add another team before changing assignments.".into());
            }
            Err(message) => self.local_status = Some(message.into()),
        }
    }

    fn team_change_message(&self, delta: i32) -> Result<Option<ClientMessage>, &'static str> {
        let state = self.client.state();
        let Some(snapshot) = state.snapshot.as_ref() else {
            return Ok(None);
        };
        let Some(player) = snapshot.players.get(self.lobby.selected_player) else {
            return Ok(None);
        };
        if !state.is_host() && player.id != state.player {
            return Err("You can change your own team; the host can arrange every player.");
        }
        let current = snapshot
            .teams
            .iter()
            .position(|team| team.id == player.team);
        let Some(selected) = cycle_index(current, delta, snapshot.teams.len()) else {
            return Ok(None);
        };
        let team = snapshot.teams[selected].id;
        Ok((team != player.team).then_some(ClientMessage::SetTeam {
            player: player.id,
            team,
        }))
    }

    fn handle_match_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Char('?') => {
                self.help_open = true;
                self.help_scroll = 0;
                return;
            }
            KeyCode::Char('q') => {
                self.modal = Some(Modal::Quit);
                return;
            }
            KeyCode::Char('d') => {
                self.modal = Some(Modal::Disconnect);
                return;
            }
            KeyCode::Char('m') => {
                self.flag_mode = !self.flag_mode;
                return;
            }
            KeyCode::Char('v') => {
                self.board.toggle_mode();
                return;
            }
            KeyCode::Char('r') => {
                self.restart_round();
                return;
            }
            KeyCode::Char('f') => {
                self.request_current_action(true);
                return;
            }
            KeyCode::Char('c') => {
                self.request_action_kind(false);
                return;
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.request_action_kind(self.flag_mode);
                return;
            }
            _ => {}
        }

        let Some((width, height)) = self
            .client
            .state()
            .snapshot
            .as_ref()
            .map(|snapshot| (snapshot.config.width, snapshot.config.height))
        else {
            return;
        };
        let direction = match key.code {
            KeyCode::Left | KeyCode::Char('h') => Some(Direction::Left),
            KeyCode::Right | KeyCode::Char('l') => Some(Direction::Right),
            KeyCode::Up | KeyCode::Char('k') => Some(Direction::Up),
            KeyCode::Down | KeyCode::Char('j') => Some(Direction::Down),
            _ => None,
        };
        if let Some(direction) = direction {
            self.cursor = self.cursor.moved(direction, width, height);
            return;
        }
        match key.code {
            KeyCode::Home if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.cursor = Cursor::default();
            }
            KeyCode::End if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.cursor = Cursor {
                    x: width.saturating_sub(1),
                    y: height.saturating_sub(1),
                };
            }
            KeyCode::Home => self.cursor.x = 0,
            KeyCode::End => self.cursor.x = width.saturating_sub(1),
            KeyCode::PageUp => {
                self.cursor = self
                    .cursor
                    .page(false, self.board.page_amount(), width, height);
            }
            KeyCode::PageDown => {
                self.cursor = self
                    .cursor
                    .page(true, self.board.page_amount(), width, height);
            }
            _ => {}
        }
    }

    fn request_current_action(&mut self, flag: bool) {
        self.request_action_kind(flag);
    }

    fn request_action_kind(&mut self, flag: bool) {
        let Some(index) = self.selected_cell_index() else {
            return;
        };
        let action = if flag {
            Action::Flag { index }
        } else {
            // Revealing an authoritative revealed number is the protocol's chord operation. The
            // server alone checks adjacent flags and determines which cells change.
            Action::Reveal { index }
        };
        self.perform_action(index, action);
    }

    fn selected_cell_index(&self) -> Option<u32> {
        let snapshot = self.client.state().snapshot.as_ref()?;
        miners_client_core::cell_index(snapshot, self.cursor.x, self.cursor.y)
    }

    fn perform_action(&mut self, index: u32, action: Action) {
        let allowed = {
            let state = self.client.state();
            state
                .snapshot
                .as_ref()
                .is_some_and(|snapshot| state.can_interact_with_board(snapshot))
        };
        if !allowed {
            self.local_status = Some(
                "The board is not accepting actions (offline, finished, or your race is over)."
                    .into(),
            );
            return;
        }
        self.client.action(index, action, Instant::now());
        self.local_status = None;
    }

    fn restart_round(&mut self) {
        let Some(current) = self
            .client
            .state()
            .snapshot
            .as_ref()
            .filter(|snapshot| snapshot.phase == GamePhase::Finished)
            .map(|snapshot| snapshot.config)
        else {
            self.local_status = Some("Restart is available after the round finishes.".into());
            return;
        };
        if !self.client.state().is_host() {
            self.local_status = Some("Only the host can restart the round.".into());
            return;
        }
        let config = restarted_config(current, self.last_requested_seed);
        self.last_requested_seed = config.seed;
        self.form.seed.set(&config.seed.to_string());
        self.client.send(ClientMessage::Restart { config });
        self.local_status = None;
    }

    fn handle_mouse(&mut self, mouse: MouseEvent) {
        if self.help_open || self.modal.is_some() || !self.client.state().online {
            return;
        }
        let Some(snapshot) = &self.client.state().snapshot else {
            return;
        };
        if snapshot.phase == GamePhase::Lobby {
            return;
        }
        let (width, height) = (snapshot.config.width, snapshot.config.height);
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.cursor = self.cursor.moved(Direction::Up, width, height);
            }
            MouseEventKind::ScrollDown => {
                self.cursor = self.cursor.moved(Direction::Down, width, height);
            }
            MouseEventKind::Down(MouseButton::Left | MouseButton::Right) => {
                let flag = matches!(mouse.kind, MouseEventKind::Down(MouseButton::Right))
                    || (self.flag_mode
                        && matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)));
                let Some(index) = self
                    .board
                    .geometry
                    .index_at(mouse.column, mouse.row, snapshot)
                else {
                    return;
                };
                self.cursor = Cursor {
                    x: (index % u32::from(width)) as u16,
                    y: (index / u32::from(width)) as u16,
                };
                let action = if flag {
                    Action::Flag { index }
                } else {
                    Action::Reveal { index }
                };
                self.perform_action(index, action);
            }
            _ => {}
        }
    }

    fn handle_paste(&mut self, text: &str) {
        if self.help_open || self.modal.is_some() {
            return;
        }
        if self.client.has_connection() && !self.client.state().online {
            return;
        }
        if !self.client.state().online {
            self.form.paste(text);
            self.local_status = None;
        } else if self.lobby.editing_team {
            self.lobby.new_team.insert_str(text);
        }
    }
}

/// Preserves every server-visible rule while replacing only the redacted generation seed.
/// `last_requested_seed` is frontend-local and must never be sourced from `current.seed`.
pub fn restarted_config(current: GameConfig, last_requested_seed: u64) -> GameConfig {
    GameConfig {
        seed: next_seed(last_requested_seed),
        ..current
    }
}

#[cfg(test)]
mod tests {
    use miners_core::GameMode;

    use super::*;

    #[test]
    fn restart_uses_local_seed_history_not_the_redacted_snapshot_seed() {
        let current = GameConfig {
            width: 31,
            height: 17,
            mines: 99,
            seed: 0,
            mode: GameMode::Race,
            no_guess: true,
        };
        let first = restarted_config(current, 41);
        let second = restarted_config(first, first.seed);
        assert_eq!(first.seed, next_seed(41));
        assert_eq!(second.seed, next_seed(first.seed));
        assert_ne!(first.seed, 1);
        assert_eq!(first.width, current.width);
        assert_eq!(first.height, current.height);
        assert_eq!(first.mines, current.mines);
        assert_eq!(first.mode, current.mode);
        assert_eq!(first.no_guess, current.no_guess);
    }

    #[test]
    fn offline_constructor_does_not_start_network_activity() {
        let (app, _receiver) = App::offline();
        assert!(!app.client.has_connection());
        assert!(!app.client.state().online);
        assert!(!app.should_quit);
    }

    #[test]
    fn ctrl_c_requests_shutdown_without_touching_form_input() {
        let (mut app, _receiver) = App::offline();
        app.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
        assert!(app.should_quit);
    }

    #[test]
    fn reconnect_uses_the_server_address_currently_visible_in_the_form() {
        let (mut app, _receiver) = App::offline();
        app.connect(ConnectionRequest {
            server: "127.0.0.1:1".into(),
            connect: Connect::Join {
                room: "ABC234".into(),
                player_name: "Player".into(),
                session: Some(7),
            },
        });
        app.form.server.set("127.0.0.1:2");
        app.reconnect();
        assert_eq!(app.client.state().status, "Connecting to 127.0.0.1:2…");
        app.leave();
    }

    #[test]
    fn confirmation_modal_keeps_input_priority_over_help() {
        let (mut app, _receiver) = App::offline();
        app.modal = Some(Modal::Quit);
        app.handle_key(KeyEvent::new(KeyCode::F(1), KeyModifiers::NONE));
        assert!(!app.help_open);
        assert_eq!(app.modal, Some(Modal::Quit));
        app.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::NONE));
        assert_eq!(app.modal, None);
    }

    #[test]
    fn resize_invalidates_previously_clickable_board_geometry() {
        let (mut app, _receiver) = App::offline();
        app.board.layout(
            ratatui::layout::Rect::new(0, 0, 30, 10),
            10,
            10,
            Cursor::default(),
        );
        assert!(!app.board.geometry.area.is_empty());
        app.handle_event(Event::Resize(1, 1));
        assert!(app.board.geometry.area.is_empty());
        assert_eq!(app.board.geometry.cell_width, 0);
    }
}
