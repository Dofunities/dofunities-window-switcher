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
const AX_CANNOT_COMPLETE: i32 = -25204;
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

/// Owned Core Foundation reference (+1 retain count), released exactly once on drop.
///
/// Invariant: the pointer is non-null and owned by this value.
struct Cf(CFTypeRef);

impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: `Cf` owns one retain on a non-null CF object.
        unsafe { CFRelease(self.0) };
    }
}

fn name(value: &CStr) -> Option<Cf> {
    // SAFETY: `value` is a valid NUL-terminated C string; the result follows the Create rule.
    let string =
        unsafe { CFStringCreateWithCString(null(), value.as_ptr(), kCFStringEncodingUTF8) };
    (!string.is_null()).then(|| Cf(string.cast()))
}

fn ax_value(element: &Cf, key: &CStr) -> Result<Option<Cf>, i32> {
    let mut value = null();
    let Some(key) = name(key) else {
        return Ok(None);
    };
    // SAFETY: `element` and `key` are live CF objects; `value` is writable and receives a +1
    // reference (Copy rule) that is wrapped in `Cf` below.
    match unsafe { AXUIElementCopyAttributeValue(element.0, key.0.cast(), &raw mut value) } {
        0 => Ok((!value.is_null()).then(|| Cf(value))),
        NO_AX_VALUE | UNSUPPORTED_AX_ATTRIBUTE => Ok(None),
        error => Err(error),
    }
}

fn ax_title(window: &Cf) -> Option<String> {
    let title = ax_value(window, c"AXTitle").ok().flatten()?;
    // SAFETY: `title` is a live CF object whose type is checked before use as a CFString;
    // `bytes` is writable for `capacity` bytes and NUL-terminated on success.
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

impl Window {
    fn is_closed(&self) -> bool {
        if self.app.isTerminated() {
            return true;
        }
        // SAFETY: Create rule; a null result is rejected before wrapping.
        let ax_app = unsafe { AXUIElementCreateApplication(self.app.processIdentifier()) };
        if ax_app.is_null() {
            return false;
        }
        let ax_app = Cf(ax_app);
        // SAFETY: `ax_app` is a live AX element.
        unsafe { AXUIElementSetMessagingTimeout(ax_app.0, 0.2) };
        let Ok(Some(windows)) = ax_value(&ax_app, c"AXWindows") else {
            return self.app.isTerminated();
        };
        // SAFETY: `windows` is a live CF object whose type is checked before array access.
        if unsafe { CFGetTypeID(windows.0) != CFArrayGetTypeID() } {
            return false;
        }
        let array = windows.0.cast();
        // SAFETY: `windows` is a live CFArray. Elements are borrowed within its lifetime;
        // `self.element` is a live CF object.
        unsafe {
            (0..CFArrayGetCount(array)).all(|index| {
                let element = CFArrayGetValueAtIndex(array, index);
                !element.is_null()
                    && CFGetTypeID(element) == AXUIElementGetTypeID()
                    && CFEqual(self.element.0, element) == 0
            })
        }
    }

    fn confirm_closed(&self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(1);
        loop {
            if self.is_closed() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            // SAFETY: this runs the current thread's default run loop briefly.
            let status = unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, 0) };
            if status == kCFRunLoopRunFinished || status == kCFRunLoopRunStopped {
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

fn close_action_result(error: i32, confirm_closed: impl FnOnce() -> bool) -> Result<(), String> {
    if error == 0 || (error == AX_CANNOT_COMPLETE && confirm_closed()) {
        Ok(())
    } else {
        Err(format!("erreur AX {error}"))
    }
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
            // SAFETY: Create rule; a null result is rejected before wrapping.
            let ax_app = unsafe { AXUIElementCreateApplication(pid) };
            if ax_app.is_null() {
                continue;
            }
            let ax_app = Cf(ax_app);
            // SAFETY: `ax_app` is a live AXUIElement.
            unsafe { AXUIElementSetMessagingTimeout(ax_app.0, 0.2) };
            let array = match ax_value(&ax_app, c"AXWindows") {
                // SAFETY: `array` is a live CF object.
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
                                // SAFETY: the element is live; the extra retain is owned by `Cf`.
                                element: Cf(unsafe { CFRetain(window.element.0) }),
                                title: window.title.clone(),
                            }),
                    );
                    continue;
                }
            };
            self.collect_windows(&app, &array, label.as_deref(), &mut windows);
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

    /// Records the AX windows of `app`, keeping the ids of windows already known so their slot
    /// numbers stay stable across scans.
    fn collect_windows(
        &mut self,
        app: &Retained<NSRunningApplication>,
        array: &Cf,
        label: Option<&str>,
        windows: &mut Vec<Window>,
    ) {
        let pid = app.processIdentifier();
        let array_ref = array.0.cast();
        // SAFETY: `array` was checked to be a live CFArray by the caller.
        for index in 0..unsafe { CFArrayGetCount(array_ref) } {
            // SAFETY: `index` is within bounds; the value is borrowed (Get rule) from `array`.
            let element = unsafe { CFArrayGetValueAtIndex(array_ref, index) };
            // SAFETY: `element` is non-null and kept alive by `array`.
            if element.is_null() || unsafe { CFGetTypeID(element) != AXUIElementGetTypeID() } {
                continue;
            }
            let existing = self.windows.iter().find(|window| {
                window.app.processIdentifier() == pid
                    // SAFETY: both references are live CF objects.
                    && unsafe { CFEqual(window.element.0, element) != 0 }
            });
            let id = existing.map_or_else(
                || {
                    self.last_id += 1;
                    self.last_id
                },
                |window| window.id,
            );
            // SAFETY: `element` is live; the extra retain is owned by `Cf`.
            let element = Cf(unsafe { CFRetain(element) });
            let title = ax_title(&element)
                .or_else(|| label.map(str::to_owned))
                .unwrap_or_else(|| "Dofus".into());
            windows.push(Window {
                id,
                app: app.clone(),
                element,
                title,
            });
        }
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
        // SAFETY: Create rule; a null result is rejected before wrapping.
        let ax_app = unsafe { AXUIElementCreateApplication(pid) };
        if ax_app.is_null() {
            return None;
        }
        let ax_app = Cf(ax_app);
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
                    // SAFETY: both references are live CF objects.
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
        let attribute_error = || "Impossible de préparer la requête d’accessibilité.".to_owned();
        let minimized = name(c"AXMinimized").ok_or_else(attribute_error)?;
        // SAFETY: `element` is kept alive by `window`; the attribute name and the static
        // kCFBooleanFalse are live CF objects.
        unsafe {
            use core_foundation_sys::number::kCFBooleanFalse;
            AXUIElementSetMessagingTimeout(element, 0.2);
            AXUIElementSetAttributeValue(element, minimized.0.cast(), kCFBooleanFalse.cast());
        }
        if !window.app.isActive()
            && !window
                .app
                .activateWithOptions(NSApplicationActivationOptions::empty())
        {
            return Err("macOS a refusé la mise au premier plan du client Dofus.".into());
        }
        let main = name(c"AXMain").ok_or_else(attribute_error)?;
        let raise = name(c"AXRaise").ok_or_else(attribute_error)?;
        // SAFETY: `element` is kept alive by `window`; all arguments are live CF objects.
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

    fn close_all(&self) -> Result<(), String> {
        if !self.errors.is_empty() {
            return Err(
                "Impossible de lire toutes les fenêtres Dofus. Vérifiez les autorisations d’accessibilité et réessayez.".into(),
            );
        }
        let press = name(c"AXPress").ok_or("Impossible de préparer la requête d’accessibilité.")?;
        let mut errors = Vec::new();
        for window in &self.windows {
            let result = match ax_value(&window.element, c"AXCloseButton") {
                Ok(Some(button)) => {
                    // SAFETY: `button` is a live CF object and is checked before use as an AX element.
                    if unsafe { CFGetTypeID(button.0) != AXUIElementGetTypeID() } {
                        Err("bouton de fermeture invalide".into())
                    } else {
                        // SAFETY: the button is a live AX element and `press` is a live CFString.
                        let error = unsafe { AXUIElementPerformAction(button.0, press.0.cast()) };
                        close_action_result(error, || window.confirm_closed())
                    }
                }
                Ok(None) => Err("bouton de fermeture indisponible".into()),
                Err(error) => close_action_result(error, || window.confirm_closed()),
            };
            if let Err(error) = result {
                errors.push(format!("{} : {error}", window.title));
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "Impossible de demander la fermeture de certaines fenêtres Dofus : {}",
                errors.join("; ")
            ))
        }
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

/// Event tap callback.
///
/// # Safety
///
/// `context` must be the `TapState` owned by a live `Listener`, and the callback must run on
/// the thread that polls that listener, so no other reference to the state exists meanwhile.
unsafe extern "C" fn event_hook(
    _: *mut c_void,
    kind: u32,
    event: Event,
    context: *mut c_void,
) -> Event {
    // SAFETY: guaranteed by the function contract above (see `Listener::start`/`poll`).
    let listener = unsafe { &mut *context.cast::<TapState>() };
    if kind == TAP_TIMEOUT {
        listener.swallowed.clear();
        // SAFETY: `listener.tap` is the live tap owning this callback.
        unsafe { CGEventTapEnable(listener.tap, true) };
        return event;
    }
    if kind == TAP_DISABLED {
        listener.disabled = true;
        return event;
    }
    // SAFETY: `event` is the live event passed to this callback.
    let field = |key| unsafe { CGEventGetIntegerValueField(event, key) };
    let input = match kind {
        KEY_DOWN | KEY_UP => match u32::try_from(field(9)) {
            Ok(key) => Input::Keyboard(key),
            Err(_) => return event,
        },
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
    // SAFETY: `event` is the live event passed to this callback.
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
        0x41..=0x5a => *LETTERS.get(usize::try_from(key - 0x41).ok()?)?,
        0x30..=0x39 => *DIGITS.get(usize::try_from(key - 0x30).ok()?)?,
        0x70..=0x83 => *FUNCTION_KEYS.get(usize::try_from(key - 0x70).ok()?)?,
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
        0x60..=0x69 => {
            *[82, 83, 84, 85, 86, 87, 88, 89, 91, 92].get(usize::try_from(key - 0x60).ok()?)?
        }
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
    let key = u16::try_from(mac_key(key)?).ok()?;
    let mut buffer = [0; 8];
    let mut length = 0;
    let mut dead_key_state = 0;
    // SAFETY: the input source is owned by `Cf` and the layout data (Get rule) is borrowed from
    // it for the whole translation; every out-pointer refers to a live, writable local.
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
                &raw mut dead_key_state,
                buffer.len(),
                &raw mut length,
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
                    Input::Mouse(button) => Input::Mouse(button),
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
        // SAFETY: the boxed state has a stable address and outlives the tap, which is
        // invalidated in `Drop` before the box is freed; the callback runs on this thread.
        listener.tap =
            unsafe { CGEventTapCreate(1, 0, 0, mask, event_hook, listener.state.get().cast()) };
        if listener.tap.is_null() {
            return Err("Impossible d’écouter les raccourcis. Vérifiez Accessibilité et Surveillance de l’entrée dans Réglages Système.".into());
        }
        // SAFETY: `listener.tap` is a live, non-null mach port.
        listener.source = unsafe { CFMachPortCreateRunLoopSource(null(), listener.tap, 0) };
        if listener.source.is_null() {
            return Err("Impossible de démarrer la boucle d’événements macOS.".into());
        }
        // SAFETY: the tap is not enabled yet, so no callback can alias the state; the source and
        // tap are live and removed/released in `Drop`.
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
        // SAFETY: runs the current thread's run loop; no Rust reference to the state is alive.
        let status = unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, 1) };
        // SAFETY: the tap callback runs on this thread and has returned, so this is the only
        // reference to the state until the next run loop iteration.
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
        // SAFETY: source and tap were created by `start` on this thread, are non-null when
        // released, and are released exactly once before the state box is freed.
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

fn is_trusted() -> bool {
    // SAFETY: AXIsProcessTrusted takes no arguments.
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Starts listening when Accessibility is granted, reporting the resulting state to the GUI.
fn start_listener(config: &Config, mode: Mode<'_>) -> Option<Listener> {
    if !is_trusted() {
        mode.publish(Update::Running(false));
        return None;
    }
    match Listener::start(config) {
        Ok(active) => {
            mode.publish(Update::Running(true));
            Some(active)
        }
        Err(error) => {
            mode.publish(Update::Running(false));
            mode.warning(error);
            None
        }
    }
}

fn prepare_invitations(
    clients: &mut Clients,
    config: &Config,
    mode: Mode<'_>,
) -> Result<String, String> {
    if !is_trusted() {
        return Err(AX_PERMISSION.into());
    }
    autoreleasepool(|_| {
        clients.refresh(config, mode, false);
        let (slot, text) =
            crate::window_title::invitation_commands(&clients.shown, &config.leader)?;
        clients.activate(Action::Slot(slot), mode)?;
        Ok(text)
    })
}

fn run_actions(clients: &Clients, actions: Vec<Action>, config: &Config, mode: Mode<'_>) {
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
}

pub fn run(mut config: Config, mode: Mode<'_>) -> Result<(), String> {
    let mut clients = Clients::default();
    let mut trusted = is_trusted();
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
                    listener = start_listener(&config, mode);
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
                Some(Command::CloseAllWindows) => {
                    let result = if is_trusted() {
                        autoreleasepool(|_| {
                            clients.refresh(&config, mode, true);
                            clients.close_all()
                        })
                    } else {
                        Err(AX_PERMISSION.into())
                    };
                    mode.publish(Update::WindowsClosed(result));
                }
                Some(Command::PrepareInvitations(invite_config)) => {
                    let result = prepare_invitations(&mut clients, &invite_config, mode);
                    mode.publish(Update::Invitations(result));
                }
                Some(Command::Quit) => return Ok(()),
                None => {}
            }
        }

        if last_scan.elapsed() >= Duration::from_secs(1) {
            let now_trusted = is_trusted();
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
                Ok(actions) if !actions.is_empty() => {
                    autoreleasepool(|_| run_actions(&clients, actions, &config, mode));
                }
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
    fn close_action_accepts_timeout_only_when_window_is_confirmed_closed() {
        assert!(close_action_result(AX_CANNOT_COMPLETE, || true).is_ok());
        assert_eq!(
            close_action_result(AX_CANNOT_COMPLETE, || false),
            Err("erreur AX -25204".into())
        );
    }

    #[test]
    fn close_action_does_not_probe_other_results() {
        assert!(close_action_result(0, || panic!("vérification inattendue")).is_ok());
        assert_eq!(
            close_action_result(-25205, || panic!("vérification inattendue")),
            Err("erreur AX -25205".into())
        );
    }

    #[test]
    fn cross_platform_defaults_map_only_to_mac_arrow_keys() {
        let config = Config::parse(crate::shortcuts::DEFAULT_SETTINGS).unwrap();
        let keys: Vec<_> = config
            .bindings
            .iter()
            .map(|(binding, action)| {
                let key = match binding.input {
                    Input::Keyboard(key) => mac_key(key),
                    Input::Mouse(_) => None,
                };
                (*action, key)
            })
            .collect();
        assert_eq!(
            keys,
            [(Action::Next, Some(124)), (Action::Previous, Some(123))]
        );
    }
}
