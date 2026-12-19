use crate::shortcuts::{Action, Settings, parse_shortcut, virtual_key};
#[cfg(test)]
use eframe::egui;
use eframe::egui::{Event, Key, MouseWheelUnit, PointerButton};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Device {
    Any,
    Keyboard,
    Mouse,
}

#[derive(Clone, Copy)]
pub(super) struct Target {
    pub device: Device,
    pub action: Action,
}

impl Target {
    pub fn value(self, settings: &Settings) -> &str {
        let bindings = match self.device {
            Device::Any => &settings.bindings,
            Device::Keyboard => &settings.keyboard,
            Device::Mouse => &settings.mouse,
        };
        match self.action {
            Action::Next => &bindings.next,
            Action::Previous => &bindings.previous,
            Action::Leader => &bindings.leader,
            Action::Slot(index) => bindings.slots.get(index).map_or("", String::as_str),
        }
    }

    pub fn label(self) -> String {
        let action = match self.action {
            Action::Next => "Suivante".into(),
            Action::Previous => "Précédente".into(),
            Action::Leader => "Chef du groupe".into(),
            Action::Slot(index) => format!("Fenêtre {:02}", index + 1),
        };
        let device = match self.device {
            Device::Keyboard => "Clavier",
            Device::Mouse => "Souris",
            Device::Any => "Raccourci",
        };
        format!("{action} · {device}")
    }

    pub fn set(self, settings: &mut Settings, value: String) {
        let bindings = match self.device {
            Device::Any => &mut settings.bindings,
            Device::Keyboard => &mut settings.keyboard,
            Device::Mouse => &mut settings.mouse,
        };
        match self.action {
            Action::Next => bindings.next = value,
            Action::Previous => bindings.previous = value,
            Action::Leader => bindings.leader = value,
            Action::Slot(index) => {
                if index >= bindings.slots.len() {
                    if value.is_empty() {
                        return;
                    }
                    bindings.slots.resize(index + 1, String::new());
                }
                bindings.slots[index] = value;
                while bindings.slots.last().is_some_and(String::is_empty) {
                    bindings.slots.pop();
                }
            }
        }
    }
}

pub(super) fn read_input(
    events: &[Event],
    device: Device,
    windows_key: bool,
) -> Option<Result<String, &'static str>> {
    #[cfg(target_os = "macos")]
    let layout_label = crate::platform::layout_key_label;
    #[cfg(not(target_os = "macos"))]
    let layout_label = |_| None;
    read_input_with_layout(events, device, windows_key, layout_label)
}

fn read_input_with_layout(
    events: &[Event],
    device: Device,
    windows_key: bool,
    layout_label: impl Fn(u32) -> Option<String>,
) -> Option<Result<String, &'static str>> {
    let (key, position, modifiers) = events.iter().find_map(|event| match *event {
        Event::Key {
            key,
            physical_key,
            modifiers,
            pressed,
            repeat: false,
            // egui-winit replaces the key-down for clipboard shortcuts, but forwards key-up.
        } if pressed || (modifiers.command && matches!(key, Key::C | Key::V | Key::X)) => {
            let key_name = |key: Key| match key {
                Key::Plus => "Plus",
                Key::Exclamationmark => "1",
                key => key.name(),
            };
            let physical = key_name(physical_key.unwrap_or(key));
            let logical = key_name(key);
            if cfg!(target_os = "macos") {
                let label = virtual_key(&physical.to_ascii_lowercase())
                    .and_then(&layout_label)
                    .unwrap_or_else(|| {
                        if virtual_key(&logical.to_ascii_lowercase()).is_some() {
                            logical.to_owned()
                        } else {
                            physical.to_owned()
                        }
                    });
                let position = (label != physical).then_some(physical);
                Some((label, position, modifiers))
            } else {
                let name = if physical.as_bytes()[0].is_ascii_digit() {
                    physical
                } else {
                    logical
                };
                Some((name.to_owned(), None, modifiers))
            }
        }
        Event::PointerButton {
            button,
            pressed: true,
            modifiers,
            ..
        } if device != Device::Keyboard => {
            let name = match button {
                PointerButton::Primary => "Mouse1",
                PointerButton::Secondary => "Mouse2",
                PointerButton::Middle => "Middle",
                PointerButton::Extra1 => "Mouse4",
                PointerButton::Extra2 => "Mouse5",
            };
            Some((name.to_owned(), None, modifiers))
        }
        Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta,
            modifiers,
            ..
        } if device != Device::Keyboard && delta.y != 0.0 => Some((
            if delta.y > 0.0 {
                "WheelUp"
            } else {
                "WheelDown"
            }
            .to_owned(),
            None,
            modifiers,
        )),
        _ => None,
    })?;
    let mut text = String::new();
    for (enabled, prefix) in [
        (modifiers.ctrl, "Ctrl+"),
        (modifiers.alt, "Alt+"),
        (modifiers.shift, "Shift+"),
        (modifiers.mac_cmd, "Cmd+"),
        (windows_key, "Win+"),
    ] {
        if enabled {
            text.push_str(prefix);
        }
    }
    text.push_str(&key);
    if let Some(position) = position {
        text.push('@');
        text.push_str(position);
    }
    Some(parse_shortcut(&text).map(|_| text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shortcuts::{DEFAULT_SETTINGS, Input, Mouse};

    fn key(key: Key, physical_key: Key, modifiers: egui::Modifiers, pressed: bool) -> Event {
        Event::Key {
            key,
            physical_key: Some(physical_key),
            modifiers,
            pressed,
            repeat: false,
        }
    }

    #[test]
    fn keyboard_capture_preserves_modifiers_and_respects_the_platform_layout() {
        let event = key(Key::A, Key::Q, egui::Modifiers::ALT, true);
        let expected = if cfg!(target_os = "macos") {
            "Alt+A@Q"
        } else {
            "Alt+A"
        };
        assert_eq!(
            read_input_with_layout(&[event], Device::Keyboard, false, |code| {
                (code == u32::from(b'Q')).then(|| "A".into())
            }),
            Some(Ok(expected.into()))
        );
        assert_eq!(
            parse_shortcut(expected).unwrap().input,
            Input::Keyboard(u32::from(if cfg!(target_os = "macos") {
                b'Q'
            } else {
                b'A'
            }))
        );
        let unmodified = key(Key::A, Key::A, egui::Modifiers::NONE, true);
        assert_eq!(
            read_input_with_layout(&[unmodified], Device::Any, false, |_| None),
            Some(Ok("A".into()))
        );
    }

    #[test]
    fn keyboard_capture_accepts_extended_function_keys() {
        let event = key(Key::F13, Key::F13, egui::Modifiers::CTRL, true);
        assert_eq!(
            read_input(&[event], Device::Keyboard, false),
            Some(Ok("Ctrl+F13".into()))
        );
    }

    #[test]
    fn unified_capture_accepts_escape_and_punctuation_without_modifiers() {
        for (key, expected) in [
            (Key::Escape, "Escape"),
            (Key::Plus, "Plus"),
            (Key::Enter, "Enter"),
        ] {
            assert_eq!(
                read_input(&[key_event(key)], Device::Any, false),
                Some(Ok(expected.into()))
            );
        }
    }

    #[test]
    fn mouse_capture_accepts_buttons_remapped_to_function_keys() {
        let mut settings =
            Settings::parse("executables = ['Dofus.exe']\n[keyboard]\nprevious = 'Ctrl+Alt+Left'")
                .unwrap();
        for (key, expected, action) in [
            (Key::F15, "F15", Action::Next),
            (Key::F16, "F16", Action::Previous),
        ] {
            let event = key_event(key);
            let text = read_input(&[event], Device::Mouse, false).unwrap().unwrap();
            assert_eq!(text, expected);
            Target {
                device: Device::Mouse,
                action,
            }
            .set(&mut settings, text);
        }
        let config = settings.compile().unwrap();
        assert!(config.bindings.iter().any(|(shortcut, action)| {
            *action == Action::Next && shortcut.input == Input::Keyboard(0x7e)
        }));
        assert!(config.bindings.iter().any(|(shortcut, action)| {
            *action == Action::Previous && shortcut.input == Input::Keyboard(0x7f)
        }));
        assert_eq!(
            read_input_with_layout(&[key_event(Key::A)], Device::Any, false, |_| None),
            Some(Ok("A".into()))
        );
    }

    fn key_event(key: Key) -> Event {
        self::key(key, key, egui::Modifiers::NONE, true)
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn non_latin_key_labels_keep_the_same_physical_binding() {
        let event = key(Key::Q, Key::Q, egui::Modifiers::ALT, true);
        let text = read_input_with_layout(&[event], Device::Keyboard, false, |_| Some("Й".into()))
            .unwrap()
            .unwrap();
        assert_eq!(text, "Alt+Й@Q");
        assert_eq!(parse_shortcut(&text), parse_shortcut("Alt+Q"),);
    }

    #[test]
    fn clipboard_key_release_can_be_captured_but_ordinary_key_releases_cannot() {
        let modifiers = egui::Modifiers {
            command: true,
            mac_cmd: cfg!(target_os = "macos"),
            ctrl: cfg!(windows),
            ..Default::default()
        };
        let event = key(Key::V, Key::V, modifiers, false);
        let expected = if cfg!(target_os = "macos") {
            "Cmd+V"
        } else {
            "Ctrl+V"
        };
        assert_eq!(
            read_input_with_layout(&[event], Device::Keyboard, false, |_| None),
            Some(Ok(expected.into()))
        );
        let event = key(Key::A, Key::A, modifiers, false);
        assert_eq!(
            read_input_with_layout(&[event], Device::Keyboard, false, |_| None),
            None
        );
    }

    #[test]
    fn records_all_mouse_buttons_and_discrete_wheel_but_not_trackpad() {
        let button = |button| Event::PointerButton {
            pos: egui::Pos2::ZERO,
            button,
            pressed: true,
            modifiers: egui::Modifiers::SHIFT,
        };
        let wheel = |unit, y| Event::MouseWheel {
            unit,
            delta: egui::vec2(0.0, y),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        };
        let events = [
            wheel(MouseWheelUnit::Point, 10.0),
            wheel(MouseWheelUnit::Line, -1.0),
        ];
        assert_eq!(
            read_input(&events, Device::Mouse, false),
            Some(Ok("WheelDown".into()))
        );
        assert_eq!(read_input(&events, Device::Keyboard, false), None);
        assert_eq!(
            read_input(&[button(PointerButton::Extra1)], Device::Mouse, false),
            Some(Ok("Shift+Mouse4".into()))
        );
        assert_eq!(
            read_input(&[button(PointerButton::Primary)], Device::Any, false),
            Some(Ok("Shift+Mouse1".into()))
        );
    }

    #[test]
    fn captured_mouse_shortcut_updates_only_the_selected_window_and_can_be_cleared() {
        let mut settings = Settings::parse(DEFAULT_SETTINGS).unwrap();
        let original = settings.clone();
        let target = Target {
            action: Action::Slot(2),
            device: Device::Mouse,
        };
        let text = read_input(
            &[Event::PointerButton {
                pos: egui::Pos2::ZERO,
                button: PointerButton::Extra2,
                pressed: true,
                modifiers: egui::Modifiers::ALT,
            }],
            target.device,
            false,
        )
        .unwrap()
        .unwrap();
        target.set(&mut settings, text);
        assert_eq!(settings.keyboard, original.keyboard);
        assert!(
            settings
                .compile()
                .unwrap()
                .bindings
                .iter()
                .any(|(shortcut, action)| {
                    *action == target.action
                        && shortcut.input == Input::Mouse(Mouse::Forward)
                        && shortcut.modifiers.alt
                })
        );
        target.set(&mut settings, String::new());
        assert_eq!(settings, original);
    }
}
