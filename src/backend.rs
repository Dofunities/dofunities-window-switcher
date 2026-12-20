use crate::shortcuts::Config;
use crate::window_title::print_windows;
#[cfg(target_os = "macos")]
use std::sync::mpsc::RecvTimeoutError;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
#[cfg(target_os = "macos")]
use std::time::Duration;

pub enum Command {
    Start(Config),
    Stop,
    /// Nouvel ordre des fenêtres, exprimé avec leurs numéros actuels.
    Reorder(Vec<usize>),
    CloseAllWindows,
    PrepareInvitations(Config),
    Quit,
}

pub enum Update {
    Windows(Vec<(usize, String)>),
    Running(bool),
    Warning(String),
    Failed(String),
    Invitations(Result<String, String>),
    #[cfg(windows)]
    ForegroundRestricted,
    WindowsClosed(Result<(), String>),
    #[cfg(windows)]
    InvitationsNeedFocus(String),
    #[cfg(target_os = "macos")]
    AccessibilityBlocked(bool),
}

pub struct Control {
    pub commands: Receiver<Command>,
    pub updates: Sender<Update>,
}

impl Control {
    pub fn poll(&self) -> Option<Command> {
        match self.commands.try_recv() {
            Ok(command) => Some(command),
            Err(TryRecvError::Disconnected) => Some(Command::Quit),
            Err(TryRecvError::Empty) => None,
        }
    }

    #[cfg(target_os = "macos")]
    pub fn wait(&self, timeout: Duration) -> Option<Command> {
        match self.commands.recv_timeout(timeout) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Disconnected) => Some(Command::Quit),
            Err(RecvTimeoutError::Timeout) => None,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Mode<'a> {
    List,
    Console,
    Gui(&'a Control),
}

impl Mode<'_> {
    pub fn publish(self, update: Update) {
        if let Self::Gui(control) = self {
            let _ = control.updates.send(update);
        } else {
            match update {
                Update::Windows(windows) => print_windows(&windows),
                Update::Running(true) => println!("Raccourcis actifs. Ctrl+C pour quitter."),
                Update::Warning(error) | Update::Failed(error) => eprintln!("{error}"),
                Update::Running(false) => {}
                Update::Invitations(Ok(text)) => println!("{text}"),
                Update::Invitations(Err(error)) => eprintln!("{error}"),
                #[cfg(windows)]
                Update::ForegroundRestricted => {
                    println!(
                        "Windows limite la bascule automatique. Sélectionnez la fenêtre manuellement."
                    );
                }
                Update::WindowsClosed(Ok(())) => {}
                Update::WindowsClosed(Err(error)) => eprintln!("{error}"),
                #[cfg(windows)]
                Update::InvitationsNeedFocus(text) => {
                    println!("{text}\nActivez la fenêtre du chef pour coller les invitations.");
                }
                #[cfg(target_os = "macos")]
                Update::AccessibilityBlocked(_) => {}
            }
        }
    }

    pub fn windows(
        self,
        windows: Vec<(usize, String)>,
        previous: &mut Vec<(usize, String)>,
        force: bool,
    ) {
        if force || *previous != windows {
            self.publish(Update::Windows(windows.clone()));
            *previous = windows;
        }
    }

    pub fn warning(self, message: impl Into<String>) {
        self.publish(Update::Warning(message.into()));
    }
}
