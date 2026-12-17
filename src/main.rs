#[cfg(any(windows, target_os = "macos"))]
mod backend;
#[cfg(any(windows, target_os = "macos"))]
mod gui;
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

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn run() -> Result<(), String> {
    use backend::Mode;
    use shortcuts::{Config, DEFAULT_SETTINGS};
    use std::{io::ErrorKind, path::PathBuf};

    let mut mode = None;
    let mut config_path = None;
    for arg in std::env::args_os().skip(1) {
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
        gui::run(path, &contents, first_run)
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn run() -> Result<(), String> {
    Err("Cette application nécessite Windows ou macOS.".into())
}
