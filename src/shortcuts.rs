use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const DEFAULT_SETTINGS: &str = include_str!("../default-shortcuts.toml");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Next,
    Previous,
    Leader,
    Slot(usize),
}

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "touches modificatrices indépendantes, combinables librement"
)]
pub struct Modifiers {
    pub alt: bool,
    pub ctrl: bool,
    pub shift: bool,
    pub win: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Mouse {
    Primary,
    Secondary,
    Middle,
    Back,
    Forward,
    WheelUp,
    WheelDown,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Input {
    Keyboard(u32),
    Mouse(Mouse),
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Shortcut {
    pub modifiers: Modifiers,
    pub input: Input,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub executables: Vec<String>,
    #[serde(default = "default_macos_apps")]
    pub macos_apps: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub leader: String,
    #[serde(default)]
    pub bindings: Bindings,
    #[serde(default)]
    pub keyboard: Bindings,
    #[serde(default)]
    pub mouse: Bindings,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Bindings {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub next: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub previous: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub leader: String,
    pub slots: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct Config {
    #[cfg(windows)]
    pub executables: Vec<String>,
    #[cfg(target_os = "macos")]
    pub macos_apps: Vec<String>,
    pub bindings: Vec<(Shortcut, Action)>,
    pub leader: String,
}

impl Config {
    pub fn parse(source: &str) -> Result<Self, String> {
        Settings::parse(source)?.compile()
    }
}

impl Settings {
    pub fn parse(source: &str) -> Result<Self, String> {
        toml::from_str(source).map_err(|error| error.to_string())
    }

    pub fn compile(&self) -> Result<Config, String> {
        if self.executables.is_empty()
            || self.executables.iter().any(|name| {
                name.len() <= 4
                    || !name.to_ascii_lowercase().ends_with(".exe")
                    || name.contains(['/', '\\', ':', '*', '?'])
                    || name.trim() != name
            })
        {
            return Err("Indiquez au moins un nom d’exécutable .exe, sans chemin.".into());
        }
        if self.macos_apps.is_empty() || self.macos_apps.iter().any(|name| name.trim().is_empty()) {
            return Err("Indiquez au moins un nom ou identifiant d’application macOS.".into());
        }

        let mut bindings = Vec::new();
        let mut seen = HashSet::new();
        for (section, raw) in [
            ("bindings", &self.bindings),
            ("keyboard", &self.keyboard),
            ("mouse", &self.mouse),
        ] {
            for (action, text) in [
                (Action::Next, &raw.next),
                (Action::Previous, &raw.previous),
                (Action::Leader, &raw.leader),
            ]
            .into_iter()
            .chain(
                raw.slots
                    .iter()
                    .enumerate()
                    .map(|(index, text)| (Action::Slot(index), text)),
            ) {
                if text.trim().is_empty() {
                    continue;
                }
                let shortcut = parse_shortcut(text)
                    .map_err(|error| format!("[{section}] {text} : {error}"))?;
                if !seen.insert(shortcut) {
                    return Err(format!("[{section}] {text} : raccourci en double."));
                }
                bindings.push((shortcut, action));
            }
        }
        if bindings.is_empty() {
            return Err("Aucun raccourci configuré.".into());
        }
        Ok(Config {
            leader: self.leader.clone(),
            #[cfg(windows)]
            executables: self.executables.clone(),
            #[cfg(target_os = "macos")]
            macos_apps: self.macos_apps.clone(),
            bindings,
        })
    }
}

fn default_macos_apps() -> Vec<String> {
    [
        "Dofus",
        "Dofus Retro",
        "DofusRetro",
        "DofusClient",
        "Dofus Beta",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

pub fn parse_shortcut(text: &str) -> Result<Shortcut, &'static str> {
    let text = text.to_ascii_lowercase();
    let mut parts = text.split('+').map(str::trim);
    let key = parts.next_back().ok_or("touche manquante")?;
    let mut modifiers = Modifiers::default();
    for modifier in parts {
        let flag = match modifier {
            "alt" => &mut modifiers.alt,
            "ctrl" => &mut modifiers.ctrl,
            "shift" => &mut modifiers.shift,
            "win" | "cmd" => &mut modifiers.win,
            _ => return Err("modificateur inconnu"),
        };
        if std::mem::replace(flag, true) {
            return Err("modificateur répété");
        }
    }
    let input = match key {
        "mouse1" | "leftclick" => Input::Mouse(Mouse::Primary),
        "mouse2" | "rightclick" => Input::Mouse(Mouse::Secondary),
        "middle" => Input::Mouse(Mouse::Middle),
        "mouse4" => Input::Mouse(Mouse::Back),
        "mouse5" => Input::Mouse(Mouse::Forward),
        "wheelup" => Input::Mouse(Mouse::WheelUp),
        "wheeldown" => Input::Mouse(Mouse::WheelDown),
        _ => {
            // The optional label is what the user saw; the suffix is the macOS binding position.
            let code = if let Some((label, position)) = key.split_once('@') {
                if label.is_empty() || label.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    return Err("touche affichée inconnue");
                }
                let position = virtual_key(position).ok_or("position de touche inconnue")?;
                if cfg!(target_os = "macos") {
                    position
                } else {
                    virtual_key(label).unwrap_or(position)
                }
            } else {
                virtual_key(key).ok_or("touche inconnue")?
            };
            Input::Keyboard(code)
        }
    };
    #[cfg(target_os = "macos")]
    if matches!(input, Input::Keyboard(0x84..=0x87)) {
        return Err("macOS ne gère pas F21 à F24.");
    }
    Ok(Shortcut { modifiers, input })
}

pub fn virtual_key(key: &str) -> Option<u32> {
    match key.as_bytes() {
        [byte] if byte.is_ascii_alphanumeric() => Some(u32::from(byte.to_ascii_uppercase())),
        _ => match key {
            "left" => Some(0x25),
            "up" => Some(0x26),
            "right" => Some(0x27),
            "down" => Some(0x28),
            "tab" => Some(0x09),
            "space" => Some(0x20),
            "escape" | "esc" => Some(0x1b),
            "enter" => Some(0x0d),
            "backspace" => Some(0x08),
            "insert" => Some(0x2d),
            "delete" => Some(0x2e),
            "home" => Some(0x24),
            "end" => Some(0x23),
            "pageup" => Some(0x21),
            "pagedown" => Some(0x22),
            "capslock" => Some(0x14),
            "numlock" => Some(0x90),
            "scrolllock" => Some(0x91),
            "printscreen" => Some(0x2c),
            "pause" => Some(0x13),
            "semicolon" | ";" | "colon" | ":" => Some(0xba),
            "equals" | "=" | "plus" => Some(0xbb),
            "comma" | "," => Some(0xbc),
            "minus" | "-" => Some(0xbd),
            "period" | "." => Some(0xbe),
            "slash" | "/" | "questionmark" | "?" => Some(0xbf),
            "backtick" | "`" => Some(0xc0),
            "openbracket" | "[" | "opencurlybracket" | "{" => Some(0xdb),
            "backslash" | "\\" | "pipe" | "|" => Some(0xdc),
            "closebracket" | "]" | "closecurlybracket" | "}" => Some(0xdd),
            "quote" | "'" => Some(0xde),
            "browserback" => Some(0xa6),
            "browserforward" => Some(0xa7),
            "volumemute" => Some(0xad),
            "volumedown" => Some(0xae),
            "volumeup" => Some(0xaf),
            "medianext" => Some(0xb0),
            "mediaprevious" => Some(0xb1),
            "mediastop" => Some(0xb2),
            "mediaplaypause" => Some(0xb3),
            _ => {
                if let Some(code) = key.strip_prefix("vk") {
                    let code = u32::from_str_radix(code, 16).ok()?;
                    return (8..=254).contains(&code).then_some(code);
                }
                if let Some(number) = key
                    .strip_prefix("numpad")
                    .and_then(|n| n.parse::<u32>().ok())
                {
                    return (number <= 9).then_some(0x60 + number);
                }
                let number = key.strip_prefix('f')?.parse::<u32>().ok()?;
                (1..=24).contains(&number).then(|| 0x6f + number)
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_defaults_are_valid() {
        Config::parse(DEFAULT_SETTINGS).unwrap();
    }

    #[test]
    fn mouse_can_target_a_slot_without_shifting_empty_slots() {
        let config =
            Config::parse("executables = ['Dofus.exe']\n[mouse]\nslots = ['', 'Alt+WheelUp']")
                .unwrap();
        assert_eq!(
            config.bindings,
            vec![(parse_shortcut("Alt+WheelUp").unwrap(), Action::Slot(1))]
        );
    }

    #[test]
    fn extended_function_keys_are_valid_keyboard_bindings() {
        for (key, code) in [("F13", 0x7c), ("F16", 0x7f), ("F20", 0x83)] {
            let shortcut = parse_shortcut(key).unwrap();
            assert_eq!(shortcut.input, Input::Keyboard(code));
            assert_eq!(shortcut.modifiers, Modifiers::default());
        }
        #[cfg(not(target_os = "macos"))]
        assert_eq!(parse_shortcut("F24").unwrap().input, Input::Keyboard(0x87));
        assert!(parse_shortcut("F1").is_ok());
        assert!(parse_shortcut("A").is_ok());
        assert!(parse_shortcut("F12").is_ok());
        assert!(parse_shortcut("F25").is_err());
        assert!(parse_shortcut("Ctrl+F13").unwrap().modifiers.ctrl);
    }

    #[test]
    fn mouse_section_accepts_remapped_function_keys_and_detects_duplicates() {
        let config =
            Config::parse("executables = ['Dofus.exe']\n[mouse]\nnext = 'F15'\nprevious = 'F16'")
                .unwrap();
        assert_eq!(config.bindings[0].0.input, Input::Keyboard(0x7e));
        assert_eq!(config.bindings[1].0.input, Input::Keyboard(0x7f));
        let duplicate = Config::parse(
            "executables = ['Dofus.exe']\n[keyboard]\nnext = 'F15'\n[mouse]\nprevious = 'F15'",
        )
        .unwrap_err();
        assert!(duplicate.contains("double"));
        assert!(Config::parse("executables = ['Dofus.exe']\n[mouse]\nnext = 'Ctrl+A'").is_ok());
    }

    #[test]
    fn reordered_modifiers_cannot_hide_a_duplicate_binding() {
        let error = Config::parse(
            "executables = ['Dofus.exe']\n[keyboard]\nnext = 'Ctrl+Alt+Right'\nprevious = 'Alt+Ctrl+Right'",
        )
        .unwrap_err();
        assert!(error.contains("double"));
    }

    #[test]
    fn unified_bindings_preserve_legacy_shortcuts_and_save_the_leader() {
        let settings = Settings::parse(
            "executables = ['Dofus.exe']\nleader = 'Alice'\n[bindings]\nleader = 'F13'\nnext = 'Mouse1'\nprevious = 'Escape'\n[keyboard]\nslots = ['A']\n[mouse]\nslots = ['Mouse5']",
        ).unwrap();
        let config = settings.compile().unwrap();
        assert_eq!(config.leader, "Alice");
        assert_eq!(config.bindings.len(), 5);
        assert!(config.bindings.iter().any(|(shortcut, action)| {
            *action == Action::Leader && shortcut.input == Input::Keyboard(0x7c)
        }));
        let saved = toml::to_string(&settings).unwrap();
        assert_eq!(Settings::parse(&saved).unwrap(), settings);
        for name in [
            "Enter", "Delete", "Home", "PageDown", "Plus", "VolumeUp", "VKAD",
        ] {
            assert!(parse_shortcut(name).is_ok(), "{name}");
        }
    }
}
