//! Editable connection form and validation that does not perform DNS or network I/O.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use miners_core::{GameConfig, GameMode, DEFAULT_HEIGHT, DEFAULT_MINES, DEFAULT_WIDTH};
use miners_protocol::Connect;

use crate::input::{byte_offset, cycle_index, previous_boundary};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldKind {
    Text,
    Number,
    Room,
}

#[derive(Debug, Clone)]
pub struct TextField {
    value: String,
    cursor: usize,
    limit: usize,
    kind: FieldKind,
}

impl TextField {
    pub fn new(value: impl Into<String>, limit: usize) -> Self {
        Self::with_kind(value, limit, FieldKind::Text)
    }

    fn with_kind(value: impl Into<String>, limit: usize, kind: FieldKind) -> Self {
        let mut field = Self {
            value: String::new(),
            cursor: 0,
            limit,
            kind,
        };
        for character in value.into().chars() {
            field.insert(character);
        }
        field
    }

    pub fn value(&self) -> &str {
        &self.value
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn cursor_byte(&self) -> usize {
        byte_offset(&self.value, self.cursor)
    }

    pub fn left(&self) -> &str {
        &self.value[..self.cursor_byte()]
    }

    pub fn right(&self) -> &str {
        &self.value[self.cursor_byte()..]
    }

    pub fn clear(&mut self) {
        self.value.clear();
        self.cursor = 0;
    }

    pub fn set(&mut self, value: &str) {
        self.clear();
        for character in value.chars() {
            self.insert(character);
        }
    }

    pub fn insert(&mut self, character: char) {
        if self.value.chars().count() >= self.limit || character.is_control() {
            return;
        }
        let character = match self.kind {
            FieldKind::Text => character,
            FieldKind::Number if character.is_ascii_digit() => character,
            FieldKind::Number => return,
            FieldKind::Room if character.is_ascii_alphanumeric() => character.to_ascii_uppercase(),
            FieldKind::Room => return,
        };
        let byte = self.cursor_byte();
        self.value.insert(byte, character);
        self.cursor += 1;
    }

    pub fn insert_str(&mut self, text: &str) {
        for character in text.chars() {
            self.insert(character);
        }
    }

    pub fn backspace(&mut self) {
        if self.cursor == 0 {
            return;
        }
        let start = previous_boundary(&self.value, self.cursor);
        let end = self.cursor_byte();
        self.value.replace_range(start..end, "");
        self.cursor -= 1;
    }

    pub fn delete(&mut self) {
        let start = self.cursor_byte();
        if start == self.value.len() {
            return;
        }
        let end = self.value[start..]
            .char_indices()
            .nth(1)
            .map(|(offset, _)| start + offset)
            .unwrap_or(self.value.len());
        self.value.replace_range(start..end, "");
    }

    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn move_right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.value.chars().count());
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.value.chars().count();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Server,
    Player,
    Room,
    Width,
    Height,
    Mines,
    Seed,
    Mode,
    NoGuess,
    Create,
    Join,
    Reconnect,
    Quit,
}

impl Focus {
    pub const ALL: [Self; 13] = [
        Self::Server,
        Self::Player,
        Self::Room,
        Self::Width,
        Self::Height,
        Self::Mines,
        Self::Seed,
        Self::Mode,
        Self::NoGuess,
        Self::Create,
        Self::Join,
        Self::Reconnect,
        Self::Quit,
    ];

    pub fn row(self) -> u16 {
        Self::ALL
            .iter()
            .position(|field| *field == self)
            .unwrap_or(0) as u16
    }

    fn next(self, delta: i32) -> Self {
        let index = Self::ALL.iter().position(|field| *field == self);
        let next = cycle_index(index, delta, Self::ALL.len()).unwrap_or(0);
        Self::ALL[next]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormAction {
    Create,
    Join,
    Reconnect,
    Quit,
}

#[derive(Debug, Clone)]
pub struct ConnectionRequest {
    pub server: String,
    pub connect: Connect,
}

#[derive(Debug, Clone)]
pub struct ConnectionForm {
    pub server: TextField,
    pub player: TextField,
    pub room: TextField,
    pub width: TextField,
    pub height: TextField,
    pub mines: TextField,
    pub seed: TextField,
    pub mode: GameMode,
    pub no_guess: bool,
    pub focus: Focus,
}

impl Default for ConnectionForm {
    fn default() -> Self {
        Self {
            server: TextField::new("127.0.0.1:7000", 512),
            player: TextField::new("Player", 24),
            room: TextField::with_kind("", 6, FieldKind::Room),
            width: TextField::with_kind(DEFAULT_WIDTH.to_string(), 3, FieldKind::Number),
            height: TextField::with_kind(DEFAULT_HEIGHT.to_string(), 3, FieldKind::Number),
            mines: TextField::with_kind(DEFAULT_MINES.to_string(), 5, FieldKind::Number),
            seed: TextField::with_kind("1", 20, FieldKind::Number),
            mode: GameMode::Shared,
            no_guess: false,
            focus: Focus::Server,
        }
    }
}

impl ConnectionForm {
    pub fn focused_text(&mut self) -> Option<&mut TextField> {
        match self.focus {
            Focus::Server => Some(&mut self.server),
            Focus::Player => Some(&mut self.player),
            Focus::Room => Some(&mut self.room),
            Focus::Width => Some(&mut self.width),
            Focus::Height => Some(&mut self.height),
            Focus::Mines => Some(&mut self.mines),
            Focus::Seed => Some(&mut self.seed),
            Focus::Mode
            | Focus::NoGuess
            | Focus::Create
            | Focus::Join
            | Focus::Reconnect
            | Focus::Quit => None,
        }
    }

    pub fn is_editing(&self) -> bool {
        matches!(
            self.focus,
            Focus::Server
                | Focus::Player
                | Focus::Room
                | Focus::Width
                | Focus::Height
                | Focus::Mines
                | Focus::Seed
        )
    }

    /// Handles editing and focus navigation. Connection actions are returned for the application
    /// to validate and dispatch through `ClientRuntime`.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<FormAction> {
        match key.code {
            KeyCode::Tab => {
                self.focus = self.focus.next(1);
                return None;
            }
            KeyCode::BackTab => {
                self.focus = self.focus.next(-1);
                return None;
            }
            KeyCode::Up => {
                self.focus = self.focus.next(-1);
                return None;
            }
            KeyCode::Down => {
                self.focus = self.focus.next(1);
                return None;
            }
            _ => {}
        }

        if matches!(self.focus, Focus::Mode | Focus::NoGuess) {
            match key.code {
                KeyCode::Left | KeyCode::Right | KeyCode::Char(' ') | KeyCode::Enter => {
                    if self.focus == Focus::Mode {
                        self.mode = match self.mode {
                            GameMode::Shared => GameMode::Race,
                            GameMode::Race => GameMode::Shared,
                        };
                    } else {
                        self.no_guess = !self.no_guess;
                    }
                    return None;
                }
                _ => return None,
            }
        }

        if let Some(action) = self.focused_action() {
            if matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')) {
                return Some(action);
            }
            match key.code {
                KeyCode::Left => self.focus = self.focus.next(-1),
                KeyCode::Right => self.focus = self.focus.next(1),
                _ => {}
            }
            return None;
        }

        let field = self.focused_text()?;
        match key.code {
            KeyCode::Char(character)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                field.insert(character);
            }
            KeyCode::Backspace => field.backspace(),
            KeyCode::Delete => field.delete(),
            KeyCode::Left => field.move_left(),
            KeyCode::Right => field.move_right(),
            KeyCode::Home => field.home(),
            KeyCode::End => field.end(),
            KeyCode::Enter => {
                // Moving instead of submitting avoids accidentally creating a room while editing.
                self.focus = self.focus.next(1);
            }
            _ => {}
        }
        None
    }

    pub fn paste(&mut self, text: &str) {
        if let Some(field) = self.focused_text() {
            field.insert_str(text);
        }
    }

    pub fn focused_action(&self) -> Option<FormAction> {
        match self.focus {
            Focus::Create => Some(FormAction::Create),
            Focus::Join => Some(FormAction::Join),
            Focus::Reconnect => Some(FormAction::Reconnect),
            Focus::Quit => Some(FormAction::Quit),
            _ => None,
        }
    }

    pub fn create_request(&self) -> Result<ConnectionRequest, String> {
        Ok(ConnectionRequest {
            server: self.valid_server()?,
            connect: Connect::Create {
                player_name: self.valid_player()?,
                config: self.config()?,
            },
        })
    }

    pub fn join_request(&self) -> Result<ConnectionRequest, String> {
        let room = self.room.value().trim();
        if room.len() != 6 || !room.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return Err("Room code must contain exactly 6 ASCII letters or digits.".into());
        }
        Ok(ConnectionRequest {
            server: self.valid_server()?,
            connect: Connect::Join {
                room: room.to_owned(),
                player_name: self.valid_player()?,
                session: None,
            },
        })
    }

    pub fn config(&self) -> Result<GameConfig, String> {
        let config = GameConfig {
            width: parse_number("Width", self.width.value())?,
            height: parse_number("Height", self.height.value())?,
            mines: parse_number("Mines", self.mines.value())?,
            seed: parse_number("Seed", self.seed.value())?,
            mode: self.mode,
            no_guess: self.no_guess,
        };
        config.validate().map_err(|error| error.to_string())?;
        Ok(config)
    }

    fn valid_server(&self) -> Result<String, String> {
        let server = self.server.value().trim();
        if server.is_empty() {
            return Err("Server address is required (for example, 127.0.0.1:7000).".into());
        }
        if server.chars().any(char::is_control) {
            return Err("Server address cannot contain control characters.".into());
        }
        Ok(server.to_owned())
    }

    fn valid_player(&self) -> Result<String, String> {
        valid_player_name(self.player.value())
    }
}

pub fn valid_player_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 24 || name.chars().any(char::is_control) {
        return Err("Player name must contain 1 to 24 non-control characters.".into());
    }
    Ok(name.to_owned())
}

fn parse_number<T>(name: &str, value: &str) -> Result<T, String>
where
    T: std::str::FromStr,
{
    value
        .trim()
        .parse()
        .map_err(|_| format!("{name} must be a valid non-negative decimal number."))
}

pub fn next_seed(seed: u64) -> u64 {
    seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    #[test]
    fn text_editing_is_utf8_safe_and_honors_character_limit() {
        let mut field = TextField::new("A玩家", 4);
        field.end();
        field.insert('🙂');
        assert_eq!(field.value(), "A玩家🙂");
        assert_eq!(field.cursor(), 4);
        field.backspace();
        field.backspace();
        assert_eq!(field.value(), "A玩");
        field.insert_str("家Cextra");
        assert_eq!(field.value(), "A玩家C");
        field.home();
        field.delete();
        assert_eq!(field.value(), "玩家C");
        field.move_right();
        assert_eq!(field.left(), "玩");
    }

    #[test]
    fn numeric_and_room_fields_filter_paste() {
        let mut form = ConnectionForm {
            focus: Focus::Width,
            ..ConnectionForm::default()
        };
        form.width.clear();
        form.paste("1x2\n3");
        assert_eq!(form.width.value(), "123");
        form.focus = Focus::Room;
        form.paste(" ab-12cXYZ ");
        assert_eq!(form.room.value(), "AB12CX");
    }

    #[test]
    fn navigation_reaches_every_form_control() {
        let mut form = ConnectionForm::default();
        for expected in Focus::ALL.into_iter().skip(1) {
            form.handle_key(key(KeyCode::Tab));
            assert_eq!(form.focus, expected);
        }
        form.handle_key(key(KeyCode::Tab));
        assert_eq!(form.focus, Focus::Server);
        form.handle_key(key(KeyCode::BackTab));
        assert_eq!(form.focus, Focus::Quit);
    }

    #[test]
    fn buttons_activate_but_enter_in_a_text_field_only_moves_focus() {
        let mut form = ConnectionForm::default();
        assert_eq!(form.handle_key(key(KeyCode::Enter)), None);
        assert_eq!(form.focus, Focus::Player);
        form.focus = Focus::Create;
        assert_eq!(
            form.handle_key(key(KeyCode::Enter)),
            Some(FormAction::Create)
        );
        form.focus = Focus::Join;
        assert_eq!(
            form.handle_key(key(KeyCode::Char(' '))),
            Some(FormAction::Join)
        );
    }

    #[test]
    fn create_uses_core_config_validation_and_normalizes_player() {
        let mut form = ConnectionForm::default();
        form.player.set("  Alice  ");
        let request = form.create_request().unwrap();
        assert_eq!(request.server, "127.0.0.1:7000");
        let Connect::Create {
            player_name,
            config,
        } = request.connect
        else {
            panic!("wrong connection kind");
        };
        assert_eq!(player_name, "Alice");
        assert_eq!(config.seed, 1);

        form.width.set("1");
        assert!(form.create_request().unwrap_err().contains("at least 2"));
        form.width.set("20");
        form.mines.set("0");
        assert!(form.config().is_err());
    }

    #[test]
    fn join_validation_occurs_without_opening_a_socket() {
        let mut form = ConnectionForm::default();
        assert!(form.join_request().is_err());
        form.room.set("abC234");
        let request = form.join_request().unwrap();
        assert_eq!(
            request.connect,
            Connect::Join {
                room: "ABC234".into(),
                player_name: "Player".into(),
                session: None,
            }
        );
    }

    #[test]
    fn mode_and_no_guess_are_keyboard_editable() {
        let mut form = ConnectionForm {
            focus: Focus::Mode,
            ..ConnectionForm::default()
        };
        form.handle_key(key(KeyCode::Right));
        assert_eq!(form.mode, GameMode::Race);
        form.handle_key(key(KeyCode::Left));
        assert_eq!(form.mode, GameMode::Shared);
        form.focus = Focus::NoGuess;
        form.handle_key(key(KeyCode::Char(' ')));
        assert!(form.no_guess);
    }

    #[test]
    fn seed_change_is_deterministic_and_wraps() {
        assert_eq!(next_seed(0), 1);
        assert_ne!(next_seed(1), 1);
        assert_eq!(next_seed(u64::MAX), 12_082_607_849_862_758_612);
    }
}
