use crate::backend::{Command, Mode, Update};
use crate::shortcuts::{Action, Config, Input, Modifiers, Mouse};
use crate::slots::{reconcile, reorder, target};
use core_foundation_sys::{
    array::{CFArrayGetCount, CFArrayGetTypeID, CFArrayGetValueAtIndex},
    base::{CFEqual, CFGetTypeID, CFRelease, CFRetain, CFTypeRef},
    data::CFDataGetBytePtr,
    mach_port::{CFMachPortCreateRunLoopSource, CFMachPortInvalidate, CFMachPortRef},
    runloop::{
        CFRunLoopAddSource, CFRunLoopGetCurrent, CFRunLoopRemoveSource, CFRunLoopRunInMode,
        kCFRunLoopDefaultMode, kCFRunLoopRunFinished, kCFRunLoopRunStopped,
    },
    string::{
        CFStringCreateWithCString, CFStringGetCString, CFStringGetLength,
        CFStringGetMaximumSizeForEncoding, CFStringGetTypeID, CFStringRef, kCFStringEncodingUTF8,
    },
};
use objc2::rc::{Retained, autoreleasepool};
use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSString, NSURL};
use std::cell::UnsafeCell;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, c_void};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

const KEY_DOWN: u32 = 10;
const KEY_UP: u32 = 11;
const LEFT_DOWN: u32 = 1;
const LEFT_UP: u32 = 2;
const RIGHT_DOWN: u32 = 3;
const RIGHT_UP: u32 = 4;
const SCROLL: u32 = 22;
const OTHER_DOWN: u32 = 25;
const OTHER_UP: u32 = 26;
const TAP_TIMEOUT: u32 = 0xffff_fffe;
const TAP_DISABLED: u32 = 0xffff_ffff;
const NO_AX_VALUE: i32 = -25212;
const UNSUPPORTED_AX_ATTRIBUTE: i32 = -25205;
pub const AX_PERMISSION: &str = "Autorisez le terminal (ou cet exécutable) dans Réglages Système > Confidentialité et sécurité > Accessibilité, puis relancez.";

pub fn open_accessibility_settings() -> Result<(), String> {
    let url = NSString::from_str(
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility",
    );
    let opened =
        NSURL::URLWithString(&url).is_some_and(|url| NSWorkspace::sharedWorkspace().openURL(&url));
    if opened {
        Ok(())
    } else {
        Err("Impossible d’ouvrir les réglages automatiquement. Ouvrez Réglages Système > Confidentialité et sécurité > Accessibilité.".into())
    }
}

type Event = *mut c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementGetTypeID() -> usize;
    fn AXUIElementSetMessagingTimeout(element: CFTypeRef, timeout: f32) -> i32;
    fn AXUIElementCopyAttributeValue(
        element: CFTypeRef,
        attr: CFStringRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementSetAttributeValue(element: CFTypeRef, attr: CFStringRef, value: CFTypeRef)
    -> i32;
    fn AXUIElementPerformAction(element: CFTypeRef, action: CFStringRef) -> i32;
    fn CGEventTapCreate(
        location: u32,
        placement: u32,
        options: u32,
        mask: u64,
        callback: unsafe extern "C" fn(*mut c_void, u32, Event, *mut c_void) -> Event,
        data: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
    fn CGEventGetFlags(event: Event) -> u64;
    fn CGEventGetIntegerValueField(event: Event, field: u32) -> i64;
}

struct Cf(CFTypeRef);

impl Drop for Cf {
    fn drop(&mut self) {
        unsafe { CFRelease(self.0) };
    }
}

fn name(value: &CStr) -> Cf {
    Cf(unsafe { CFStringCreateWithCString(null(), value.as_ptr(), kCFStringEncodingUTF8) }.cast())
}

fn ax_value(element: &Cf, key: &CStr) -> Result<Option<Cf>, i32> {
    let mut value = null();
    let key = name(key);
    match unsafe { AXUIElementCopyAttributeValue(element.0, key.0.cast(), &mut value) } {
        0 => Ok((!value.is_null()).then(|| Cf(value))),
        NO_AX_VALUE | UNSUPPORTED_AX_ATTRIBUTE => Ok(None),
        error => Err(error),
    }
}

fn ax_title(window: &Cf) -> Option<String> {
    let title = ax_value(window, c"AXTitle").ok().flatten()?;
    unsafe {
        if CFGetTypeID(title.0) != CFStringGetTypeID() {
            return None;
        }
        let string = title.0.cast();
        let capacity =
            CFStringGetMaximumSizeForEncoding(CFStringGetLength(string), kCFStringEncodingUTF8) + 1;
        let mut bytes = vec![0; usize::try_from(capacity).ok()?];
        if CFStringGetCString(string, bytes.as_mut_ptr(), capacity, kCFStringEncodingUTF8) == 0 {
            return None;
        }
        CStr::from_ptr(bytes.as_ptr())
            .to_str()
            .ok()
            .filter(|title| !title.is_empty())
            .map(str::to_owned)
    }
}

struct Window {
    id: usize,
    app: Retained<NSRunningApplication>,
    element: Cf,
    title: String,
}

#[derive(Default)]
struct Clients {
    windows: Vec<Window>,
    slots: Vec<Option<usize>>,
    shown: Vec<(usize, String)>,
    errors: Vec<(i32, i32)>,
    last_id: usize,
}

impl Clients {
    fn refresh(&mut self, config: &Config, mode: Mode<'_>, force: bool) {
        let workspace = NSWorkspace::sharedWorkspace();
        let running = workspace.runningApplications();
        let mut apps: Vec<_> = (0..running.count())
            .map(|index| running.objectAtIndex(index))
            .collect();
        apps.sort_by_key(|app| app.processIdentifier());
        let mut windows = Vec::new();
        let mut errors = Vec::new();
        for app in apps {
            let pid = app.processIdentifier();
            let label = app.localizedName().map(|name| name.to_string());
            let bundle = app.bundleIdentifier().map(|name| name.to_string());
            let executable = app
                .executableURL()
                .and_then(|url| url.lastPathComponent())
                .map(|name| name.to_string());
            if ![label.as_ref(), bundle.as_ref(), executable.as_ref()]
                .into_iter()
                .flatten()
                .any(|value| {
                    config
                        .macos_apps
                        .iter()
                        .any(|name| value.eq_ignore_ascii_case(name))
                })
            {
                continue;
            }
            let ax_app = Cf(unsafe { AXUIElementCreateApplication(pid) });
            unsafe { AXUIElementSetMessagingTimeout(ax_app.0, 0.2) };
            let array = match ax_value(&ax_app, c"AXWindows") {
                Ok(Some(array)) if unsafe { CFGetTypeID(array.0) == CFArrayGetTypeID() } => array,
                Ok(_) => continue,
                Err(error) => {
                    if !self.errors.contains(&(pid, error)) {
                        mode.warning(format!(
                            "Impossible de lire les fenêtres du client Dofus (PID {pid}, erreur AX {error})."
                        ));
                    }
                    errors.push((pid, error));
                    windows.extend(
                        self.windows
                            .iter()
                            .filter(|window| window.app.processIdentifier() == pid)
                            .map(|window| Window {
                                id: window.id,
                                app: window.app.clone(),
                                element: Cf(unsafe { CFRetain(window.element.0) }),
                                title: window.title.clone(),
                            }),
                    );
                    continue;
                }
            };
            let array_ref = array.0.cast();
            for index in 0..unsafe { CFArrayGetCount(array_ref) } {
                let element = unsafe { CFArrayGetValueAtIndex(array_ref, index) };
                if element.is_null() || unsafe { CFGetTypeID(element) != AXUIElementGetTypeID() } {
                    continue;
                }
                let existing = self.windows.iter().find(|window| {
                    window.app.processIdentifier() == pid
                        && unsafe { CFEqual(window.element.0, element) != 0 }
                });
                let id = existing.map(|window| window.id).unwrap_or_else(|| {
                    self.last_id += 1;
                    self.last_id
                });
                let element = Cf(unsafe { CFRetain(element) });
                let title = ax_title(&element)
                    .or_else(|| label.clone())
                    .unwrap_or_else(|| "Dofus".into());
                windows.push(Window {
                    id,
                    app: app.clone(),
                    element,
                    title,
                });
            }
        }
        self.errors = errors;
        let ids: Vec<_> = windows.iter().map(|window| window.id).collect();
        reconcile(&mut self.slots, &ids);
        self.windows = windows;
        let visible: Vec<_> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(index, id)| {
                let id = (*id)?;
                let window = self.windows.iter().find(|window| window.id == id)?;
                Some((index + 1, window.title.clone()))
            })
            .collect();
        mode.windows(visible, &mut self.shown, force);
    }

    fn current(&self, mode: Mode<'_>) -> Option<usize> {
        let front = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let pid = front.processIdentifier();
        if !self
            .windows
            .iter()
            .any(|window| window.app.processIdentifier() == pid)
        {
            return None;
        }
        let ax_app = Cf(unsafe { AXUIElementCreateApplication(pid) });
        let focused = match ax_value(&ax_app, c"AXFocusedWindow") {
            Ok(value) => value?,
            Err(error) => {
                mode.warning(format!(
                    "Impossible d’identifier la fenêtre active (erreur AX {error})."
                ));
                return None;
            }
        };
        self.windows
            .iter()
            .find(|window| {
                window.app.processIdentifier() == pid
                    && unsafe { CFEqual(window.element.0, focused.0) != 0 }
            })
            .map(|window| window.id)
    }

    fn activate(&self, action: Action, mode: Mode<'_>) -> Result<(), String> {
        let current = self.current(mode);
        let window = target(&self.slots, current, action)
            .and_then(|id| self.windows.iter().find(|window| window.id == id));
        let Some(window) = window else {
            return Err(match action {
                Action::Slot(index) => {
                    format!("Aucune fenêtre Dofus dans l’emplacement {}.", index + 1)
                }
                _ => "Aucune fenêtre Dofus à activer.".into(),
            });
        };
        if current == Some(window.id) {
            return Ok(());
        }
        let element = window.element.0;
        unsafe { AXUIElementSetMessagingTimeout(element, 0.2) };
        let minimized = name(c"AXMinimized");
        unsafe {
            use core_foundation_sys::number::kCFBooleanFalse;
            AXUIElementSetAttributeValue(element, minimized.0.cast(), kCFBooleanFalse.cast());
        }
        if !window.app.isActive()
            && !window
                .app
                .activateWithOptions(NSApplicationActivationOptions::empty())
        {
            return Err("macOS a refusé la mise au premier plan du client Dofus.".into());
        }
        let main = name(c"AXMain");
        let raise = name(c"AXRaise");
        let error = unsafe {
            use core_foundation_sys::number::kCFBooleanTrue;
            AXUIElementSetAttributeValue(element, main.0.cast(), kCFBooleanTrue.cast());
            AXUIElementPerformAction(element, raise.0.cast())
        };
        if error != 0 {
            return Err(format!(
                "Impossible d’activer la fenêtre Dofus (erreur AX {error})."
            ));
        }
        Ok(())
    }
}

struct Listener {
    tap: CFMachPortRef,
    source: core_foundation_sys::runloop::CFRunLoopSourceRef,
    state: Box<UnsafeCell<TapState>>,
}

struct TapState {
    tap: CFMachPortRef,
    bindings: HashMap<(Input, Modifiers), Action>,
    swallowed: HashSet<Input>,
    pending: Vec<Action>,
    disabled: bool,
}

unsafe extern "C" fn event_hook(
    _: *mut c_void,
    kind: u32,
    event: Event,
    context: *mut c_void,
) -> Event {
    let listener = unsafe { &mut *context.cast::<TapState>() };
    if kind == TAP_TIMEOUT {
        listener.swallowed.clear();
        unsafe { CGEventTapEnable(listener.tap, true) };
        return event;
    }
    if kind == TAP_DISABLED {
        listener.disabled = true;
        return event;
    }
    let field = |key| unsafe { CGEventGetIntegerValueField(event, key) };
    let input = match kind {
        KEY_DOWN | KEY_UP => Input::Keyboard(field(9) as u32),
        LEFT_DOWN | LEFT_UP => Input::Mouse(Mouse::Primary),
        RIGHT_DOWN | RIGHT_UP => Input::Mouse(Mouse::Secondary),
        OTHER_DOWN | OTHER_UP => Input::Mouse(match field(3) {
            2 => Mouse::Middle,
            3 => Mouse::Back,
            4 => Mouse::Forward,
            _ => return event,
        }),
        // Ignore trackpad gestures and momentum; these bindings are for a discrete wheel.
        SCROLL if field(88) == 0 && field(123) == 0 => Input::Mouse(match field(11).signum() {
            1 => Mouse::WheelUp,
            -1 => Mouse::WheelDown,
            _ => return event,
        }),
        _ => return event,
    };
    if matches!(kind, KEY_UP | OTHER_UP | LEFT_UP | RIGHT_UP) {
        return if listener.swallowed.remove(&input) {
            null_mut()
        } else {
            event
        };
    }
    if kind == KEY_DOWN && field(8) != 0 {
        return if listener.swallowed.contains(&input) {
            null_mut()
        } else {
            event
        };
    }
    let flags = unsafe { CGEventGetFlags(event) };
    let modifiers = Modifiers {
        shift: flags & (1 << 17) != 0,
        ctrl: flags & (1 << 18) != 0,
        alt: flags & (1 << 19) != 0,
        win: flags & (1 << 20) != 0,
    };
    if let Some(&action) = listener.bindings.get(&(input, modifiers)) {
        if kind != SCROLL {
            listener.swallowed.insert(input);
        }
        listener.pending.push(action);
        return null_mut();
    }
    event
}

fn mac_key(key: u32) -> Option<u32> {
    // macOS virtual keycodes are physical positions, unlike the Windows letter values.
    const LETTERS: [u32; 26] = [
        0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16,
        6,
    ];
    const DIGITS: [u32; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
    const FUNCTION_KEYS: [u32; 20] = [
        122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90,
    ];
    Some(match key {
        0x41..=0x5a => LETTERS[(key - 0x41) as usize],
        0x30..=0x39 => DIGITS[(key - 0x30) as usize],
        0x70..=0x83 => FUNCTION_KEYS[(key - 0x70) as usize],
        0x25 => 123,
        0x26 => 126,
        0x27 => 124,
        0x28 => 125,
        0x09 => 48,
        0x20 => 49,
        0x1b => 53,
        0x0d => 36,
        0x08 => 51,
        0x2d => 114,
        0x2e => 117,
        0x24 => 115,
        0x23 => 119,
        0x21 => 116,
        0x22 => 121,
        0xba => 41,
        0xbb => 24,
        0xbc => 43,
        0xbd => 27,
        0xbe => 47,
        0xbf => 44,
        0xc0 => 50,
        0xdb => 33,
        0xdc => 42,
        0xdd => 30,
        0xde => 39,
        0x14 => 57,
        0x60..=0x69 => [82, 83, 84, 85, 86, 87, 88, 89, 91, 92][(key - 0x60) as usize],
        _ => return None,
    })
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: CFStringRef;
    fn TISCopyCurrentKeyboardLayoutInputSource() -> CFTypeRef;
    fn TISGetInputSourceProperty(source: CFTypeRef, property: CFStringRef) -> CFTypeRef;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        key: u16,
        action: u16,
        modifiers: u32,
        keyboard_type: u32,
        options: u32,
        dead_key_state: *mut u32,
        capacity: usize,
        length: *mut usize,
        output: *mut u16,
    ) -> i32;
}

pub fn layout_key_label(key: u32) -> Option<String> {
    if !matches!(key, 0x30..=0x39 | 0x41..=0x5a) {
        return None;
    }
    let key = mac_key(key)? as u16;
    let mut buffer = [0; 8];
    let mut length = 0;
    let mut dead_key_state = 0;
    // The layout data is borrowed from the retained input source for the translation.
    unsafe {
        let source = TISCopyCurrentKeyboardLayoutInputSource();
        if source.is_null() {
            return None;
        }
        let source = Cf(source);
        let data = TISGetInputSourceProperty(source.0, kTISPropertyUnicodeKeyLayoutData);
        if data.is_null() {
            return None;
        }
        let layout = CFDataGetBytePtr(data.cast());
        if layout.is_null()
            || UCKeyTranslate(
                layout,
                key,
                3, // kUCKeyActionDisplay
                0,
                u32::from(LMGetKbdType()),
                1, // kUCKeyTranslateNoDeadKeysMask
                &mut dead_key_state,
                buffer.len(),
                &mut length,
                buffer.as_mut_ptr(),
            ) != 0
        {
            return None;
        }
    }
    let label = String::from_utf16(buffer.get(..length)?)
        .ok()?
        .to_uppercase();
    (!label.is_empty()
        && !label.contains(['+', '@'])
        && !label
            .chars()
            .any(|character| character.is_whitespace() || character.is_control()))
    .then_some(label)
}

impl Listener {
    fn start(config: &Config) -> Result<Self, String> {
        let bindings = config
            .bindings
            .iter()
            .map(|(shortcut, action)| {
                let input = match shortcut.input {
                    Input::Keyboard(key) => Input::Keyboard(
                        mac_key(key).ok_or("Cette touche n’est pas prise en charge sur macOS.")?,
                    ),
                    input => input,
                };
                Ok(((input, shortcut.modifiers), *action))
            })
            .collect::<Result<_, &str>>()?;
        let mut listener = Self {
            tap: null_mut(),
            source: null_mut(),
            state: Box::new(UnsafeCell::new(TapState {
                tap: null_mut(),
                bindings,
                swallowed: HashSet::new(),
                pending: Vec::new(),
                disabled: false,
            })),
        };
        let mask = [
            KEY_DOWN, KEY_UP, OTHER_DOWN, OTHER_UP, LEFT_DOWN, LEFT_UP, RIGHT_DOWN, RIGHT_UP,
            SCROLL,
        ]
        .into_iter()
        .fold(0, |mask, kind| mask | (1 << kind));
        listener.tap =
            unsafe { CGEventTapCreate(1, 0, 0, mask, event_hook, listener.state.get().cast()) };
        if listener.tap.is_null() {
            return Err("Impossible d’écouter les raccourcis. Vérifiez Accessibilité et Surveillance de l’entrée dans Réglages Système.".into());
        }
        listener.source = unsafe { CFMachPortCreateRunLoopSource(null(), listener.tap, 0) };
        if listener.source.is_null() {
            return Err("Impossible de démarrer la boucle d’événements macOS.".into());
        }
        unsafe {
            (*listener.state.get()).tap = listener.tap;
            CFRunLoopAddSource(
                CFRunLoopGetCurrent(),
                listener.source,
                kCFRunLoopDefaultMode,
            );
            CGEventTapEnable(listener.tap, true);
        }
        Ok(listener)
    }

    fn poll(&mut self) -> Result<Vec<Action>, &'static str> {
        let status = unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, 1) };
        // The tap runs on this thread; access its state only after the callback returns.
        let state = unsafe { &mut *self.state.get() };
        if state.disabled || status == kCFRunLoopRunFinished || status == kCFRunLoopRunStopped {
            Err("macOS a interrompu l’écoute des raccourcis.")
        } else {
            Ok(std::mem::take(&mut state.pending))
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe {
            if !self.source.is_null() {
                CFRunLoopRemoveSource(CFRunLoopGetCurrent(), self.source, kCFRunLoopDefaultMode);
                CFRelease(self.source.cast());
            }
            if !self.tap.is_null() {
                CFMachPortInvalidate(self.tap);
                CFRelease(self.tap.cast());
            }
        }
    }
}

pub fn run(mut config: Config, mode: Mode<'_>) -> Result<(), String> {
    let mut clients = Clients::default();
    let mut trusted = unsafe { AXIsProcessTrusted() } != 0;
    if trusted {
        autoreleasepool(|_| clients.refresh(&config, mode, true));
    } else if matches!(mode, Mode::Gui(_)) {
        mode.publish(Update::AccessibilityBlocked(true));
    } else {
        return Err(AX_PERMISSION.into());
    }
    if matches!(mode, Mode::List) {
        return Ok(());
    }

    let mut listener = if matches!(mode, Mode::Console) {
        let listener = Listener::start(&config)?;
        mode.publish(Update::Running(true));
        Some(listener)
    } else {
        None
    };
    let mut last_scan = Instant::now();
    loop {
        if let Mode::Gui(control) = mode {
            let command = if listener.is_some() {
                control.poll()
            } else {
                control.wait(Duration::from_millis(100))
            };
            match command {
                Some(Command::Start(next)) => {
                    drop(listener.take());
                    config = next;
                    if unsafe { AXIsProcessTrusted() } == 0 {
                        mode.publish(Update::Running(false));
                        continue;
                    }
                    match Listener::start(&config) {
                        Ok(active) => {
                            listener = Some(active);
                            mode.publish(Update::Running(true));
                        }
                        Err(error) => {
                            mode.publish(Update::Running(false));
                            mode.warning(error);
                        }
                    }
                }
                Some(Command::Stop) => {
                    drop(listener.take());
                    mode.publish(Update::Running(false));
                }
                Some(Command::Reorder(order)) => {
                    reorder(&mut clients.slots, &order);
                    if trusted {
                        autoreleasepool(|_| clients.refresh(&config, mode, true));
                    }
                }
                Some(Command::PrepareInvitations(invite_config)) => {
                    let result = if unsafe { AXIsProcessTrusted() } == 0 {
                        Err(AX_PERMISSION.into())
                    } else {
                        autoreleasepool(|_| {
                            clients.refresh(&invite_config, mode, false);
                            let (slot, text) = crate::window_title::invitation_commands(
                                &clients.shown,
                                &invite_config.leader,
                            )?;
                            clients.activate(Action::Slot(slot), mode)?;
                            Ok(text)
                        })
                    };
                    mode.publish(Update::Invitations(result));
                }
                Some(Command::Quit) => return Ok(()),
                None => {}
            }
        }

        if last_scan.elapsed() >= Duration::from_secs(1) {
            let now_trusted = unsafe { AXIsProcessTrusted() } != 0;
            if now_trusted != trusted && matches!(mode, Mode::Gui(_)) {
                mode.publish(Update::AccessibilityBlocked(!now_trusted));
            }
            if now_trusted {
                autoreleasepool(|_| clients.refresh(&config, mode, !trusted));
            } else if trusted {
                if matches!(mode, Mode::Console) {
                    return Err(AX_PERMISSION.into());
                }
                drop(listener.take());
                clients = Clients::default();
                mode.publish(Update::Windows(Vec::new()));
                mode.publish(Update::Running(false));
            }
            trusted = now_trusted;
            last_scan = Instant::now();
        }

        if let Some(active) = &mut listener {
            match active.poll() {
                Ok(actions) if !actions.is_empty() => autoreleasepool(|_| {
                    for action in actions {
                        let action = if action == Action::Leader {
                            crate::window_title::leader_slot(&clients.shown, &config.leader)
                                .map_or(Action::Leader, Action::Slot)
                        } else {
                            action
                        };
                        if let Err(error) = clients.activate(action, mode) {
                            mode.warning(error);
                        }
                    }
                }),
                Ok(_) => {}
                Err(error) => {
                    if matches!(mode, Mode::Console) {
                        return Err(error.into());
                    }
                    drop(listener.take());
                    mode.publish(Update::Running(false));
                    mode.warning(error);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_platform_defaults_map_to_mac_arrow_and_number_keys() {
        let config = Config::parse(include_str!("../default-shortcuts.toml")).unwrap();
        let keys: Vec<_> = config
            .bindings
            .iter()
            .filter_map(|(binding, _)| match binding.input {
                Input::Keyboard(key) => mac_key(key),
                Input::Mouse(_) => None,
            })
            .collect();
        assert_eq!(keys, [124, 123, 18, 19, 20, 21, 23, 22, 26, 28]);
    }
}
