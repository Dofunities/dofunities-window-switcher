#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(windows, target_os = "macos"))]
mod backend;
#[cfg(any(windows, target_os = "macos"))]
mod gui;
#[cfg(windows)]
mod instance;
#[cfg(any(windows, target_os = "macos"))]
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
mod platform;
#[cfg(any(windows, target_os = "macos", test))]
mod shortcuts;
#[cfg(any(windows, target_os = "macos", test))]
mod slots;
#[cfg(any(windows, target_os = "macos"))]
mod updater;
#[cfg(any(windows, target_os = "macos", test))]
mod window_title;
#[cfg(windows)]
mod windows_ui;

fn main() -> std::process::ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(windows)]
    let console_mode = args
        .iter()
        .any(|arg| arg.to_string_lossy().starts_with('-'));
    #[cfg(windows)]
    if console_mode && let Err(error) = windows_ui::attach_console() {
        windows_ui::show_error(&format!("Impossible d’ouvrir la console : {error}"));
        return std::process::ExitCode::FAILURE;
    }

    match run(args) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            #[cfg(windows)]
            if !console_mode {
                windows_ui::show_error(&error);
            } else {
                eprintln!("{error}");
            }
            #[cfg(not(windows))]
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn run(args: Vec<std::ffi::OsString>) -> Result<(), String> {
    use backend::Mode;
    use shortcuts::{Config, DEFAULT_SETTINGS};
    use std::{io::ErrorKind, path::PathBuf};

    let mut mode = None;
    let mut config_path = None;
    for arg in args {
        if arg == "--help" || arg == "-h" {
            println!(
                "Usage : {} [--list | --run] [chemin-vers-shortcuts.toml]",
                env!("CARGO_BIN_NAME")
            );
            return Ok(());
        } else if mode.is_none() && arg == "--list" {
            mode = Some(Mode::List);
        } else if mode.is_none() && arg == "--run" {
            mode = Some(Mode::Console);
        } else if config_path.is_none() && !arg.to_string_lossy().starts_with('-') {
            config_path = Some(PathBuf::from(arg));
        } else {
            return Err(format!(
                "Argument inconnu : {} (voir --help)",
                arg.to_string_lossy()
            ));
        }
    }

    #[cfg(windows)]
    let instance = if mode.is_none() {
        match instance::Instance::acquire(instance::APP_INSTANCE_NAME)
            .map_err(|error| format!("Impossible de vérifier l’application ouverte : {error}"))?
        {
            Some(instance) => Some(instance),
            None => return Ok(()),
        }
    } else {
        None
    };

    let explicit = config_path.is_some();
    let path = match config_path {
        Some(path) => path,
        None => {
            let local = PathBuf::from("shortcuts.toml");
            if local
                .try_exists()
                .map_err(|error| format!("shortcuts.toml : {error}"))?
            {
                local
            } else {
                dirs::config_dir()
                    .ok_or("Impossible de localiser le dossier de configuration.")?
                    .join("Dofus Window Switcher")
                    .join(local)
            }
        }
    };
    let (contents, first_run) = match std::fs::read_to_string(&path) {
        Ok(contents) => (contents, false),
        Err(error) if !explicit && error.kind() == ErrorKind::NotFound => {
            (DEFAULT_SETTINGS.into(), true)
        }
        Err(error) => return Err(format!("{} : {error}", path.display())),
    };
    if let Some(mode) = mode {
        let config =
            Config::parse(&contents).map_err(|error| format!("{} : {error}", path.display()))?;
        platform::run(config, mode)
    } else {
        gui::run(
            path,
            &contents,
            first_run,
            #[cfg(windows)]
            instance.expect("instance graphique initialisée"),
        )
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn run(_args: Vec<std::ffi::OsString>) -> Result<(), String> {
    Err("Cette application nécessite Windows ou macOS.".into())
}
