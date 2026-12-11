//! Terminal ownership, wake-driven event processing and unconditional cleanup.

use std::{
    io::{self, Stdout},
    sync::mpsc::{self, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use crossterm::{
    cursor::{Hide, Show},
    event::{DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use miners_client_core::TICK_INTERVAL;
use ratatui::{backend::CrosstermBackend, Terminal};

use crate::{app::Wake, ui, App};

const INPUT_INTERVAL: Duration = Duration::from_millis(50);

/// Restores raw mode, cursor, mouse capture, bracketed paste and the alternate screen on drop.
/// The explicit [`restore`](Self::restore) path lets `run` report teardown failures as well.
pub struct TerminalSession {
    active: bool,
}

impl TerminalSession {
    pub fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        // Treat the session as active immediately: even a partially successful sequence may have
        // changed the terminal, so every setup failure takes the same best-effort cleanup path.
        let mut session = Self { active: true };
        let mut stdout = io::stdout();
        if let Err(error) = execute!(stdout, EnterAlternateScreen, Hide) {
            let _ = session.restore();
            return Err(error);
        }
        if let Err(error) = execute!(stdout, EnableMouseCapture, EnableBracketedPaste) {
            let _ = session.restore();
            return Err(error);
        }
        Ok(session)
    }

    pub fn restore(&mut self) -> io::Result<()> {
        if !self.active {
            return Ok(());
        }
        // Mark inactive first so Drop cannot emit a second escape sequence if one operation fails.
        self.active = false;
        let mut first_error = None;
        let mut stdout = io::stdout();
        record(&mut first_error, execute!(stdout, DisableMouseCapture));
        record(&mut first_error, execute!(stdout, DisableBracketedPaste));
        record(&mut first_error, execute!(stdout, Show));
        record(&mut first_error, execute!(stdout, LeaveAlternateScreen));
        record(&mut first_error, disable_raw_mode());
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

fn record(slot: &mut Option<io::Error>, result: io::Result<()>) {
    if let Err(error) = result {
        if slot.is_none() {
            *slot = Some(error);
        }
    }
}

pub fn run() -> io::Result<()> {
    let mut session = TerminalSession::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    let result = run_terminal(&mut terminal);
    let cleanup = session.restore();
    match (result, cleanup) {
        (Err(error), _) => Err(error),
        (Ok(()), Err(error)) => Err(error),
        (Ok(()), Ok(())) => Ok(()),
    }
}

fn run_terminal(terminal: &mut Terminal<CrosstermBackend<Stdout>>) -> io::Result<()> {
    terminal.clear()?;
    let (wake, events) = mpsc::channel();
    spawn_input_reader(wake.clone())?;
    let mut app = App::new(wake);

    let result = event_loop(terminal, &events, &mut app);
    // Dropping the runtime closes socket channels even when setup, drawing or terminal input
    // failed. `leave` also discards private reconnect metadata before the process exits.
    app.client.leave();
    result
}

fn event_loop(
    terminal: &mut Terminal<CrosstermBackend<Stdout>>,
    events: &mpsc::Receiver<Wake>,
    app: &mut App,
) -> io::Result<()> {
    while !app.should_quit {
        app.poll(Instant::now());
        terminal.draw(|frame| ui::draw(frame, app))?;

        match events.recv_timeout(INPUT_INTERVAL.min(TICK_INTERVAL)) {
            Ok(Wake::Network) => {}
            Ok(Wake::Terminal(Ok(event))) => app.handle_event(event),
            Ok(Wake::Terminal(Err(error))) => return Err(error),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "terminal input channel closed",
                ));
            }
        }
    }
    Ok(())
}

fn spawn_input_reader(wake: mpsc::Sender<Wake>) -> io::Result<()> {
    thread::Builder::new()
        .name("miners-terminal-input".into())
        .spawn(move || loop {
            let event = crossterm::event::read();
            let failed = event.is_err();
            if wake.send(Wake::Terminal(event)).is_err() || failed {
                break;
            }
        })
        .map(|_| ())
        .map_err(|error| {
            io::Error::new(error.kind(), format!("cannot spawn input thread: {error}"))
        })
}
