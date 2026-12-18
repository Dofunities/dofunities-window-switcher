use crate::backend::{Command, Mode, Update};
use crate::shortcuts::{Action, Config, Input, Modifiers, Mouse};
use crate::slots::{reconcile, reorder, target};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::{self, Error};
use std::os::windows::ffi::OsStringExt;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    GetCurrentProcessId, GetCurrentThreadId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const MOUSE_SHORTCUT: u32 = WM_APP + 1;

pub fn windows_key_down() -> bool {
    let down = |key| unsafe { GetAsyncKeyState(i32::from(key)) < 0 };
    down(VK_LWIN) || down(VK_RWIN)
}

pub fn keyboard_state() -> [bool; 256] {
    // SAFETY: GetAsyncKeyState accepts every virtual-key value in this range.
    std::array::from_fn(|key| unsafe { GetAsyncKeyState(key as i32) < 0 })
}

pub fn capture_keyboard(previous: &mut [bool; 256]) -> Option<String> {
    let current = keyboard_state();
    let key = (8..255).find(|&key| {
        current[key] && !previous[key] && !matches!(key, 0x10..=0x12 | 0x5b..=0x5c | 0xa0..=0xa5)
    });
    *previous = current;
    let key = key?;
    let mut text = String::new();
    for (enabled, label) in [
        (current[VK_CONTROL as usize], "Ctrl+"),
        (current[VK_MENU as usize], "Alt+"),
        (current[VK_SHIFT as usize], "Shift+"),
        (
            current[VK_LWIN as usize] || current[VK_RWIN as usize],
            "Win+",
        ),
    ] {
        if enabled {
            text.push_str(label);
        }
    }
    text.push_str(&format!("VK{key:02X}"));
    Some(text)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct WindowId {
    hwnd: HWND,
    pid: u32,
}

struct Window {
    id: WindowId,
    title: String,
}

struct Scan<'a> {
    executables: &'a [String],
    processes: HashMap<u32, bool>,
    windows: Vec<Window>,
}

fn scan_windows(executables: &[String]) -> io::Result<Vec<Window>> {
    let mut scan = Scan {
        executables,
        processes: HashMap::new(),
        windows: Vec::new(),
    };
    if unsafe { EnumWindows(Some(visit_window), (&mut scan as *mut Scan<'_>) as LPARAM) } == 0 {
        return Err(Error::last_os_error());
    }
    scan.windows
        .sort_by_key(|window| (window.id.pid, window.id.hwnd as usize));
    Ok(scan.windows)
}

unsafe extern "system" fn visit_window(hwnd: HWND, data: LPARAM) -> i32 {
    let scan = unsafe { &mut *(data as *mut Scan<'_>) };
    if unsafe {
        IsWindowVisible(hwnd) == 0
            || !GetWindow(hwnd, GW_OWNER).is_null()
            || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0
    } {
        return 1;
    }

    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == 0
        || !*scan.processes.entry(pid).or_insert_with(|| {
            process_executable(pid).is_some_and(|exe| {
                scan.executables
                    .iter()
                    .any(|name| exe.eq_ignore_ascii_case(name))
            })
        })
    {
        return 1;
    }

    let mut text = vec![0u16; 1 + unsafe { GetWindowTextLengthW(hwnd) } as usize];
    let len = unsafe { GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32) };
    if len > 0 {
        scan.windows.push(Window {
            id: WindowId { hwnd, pid },
            title: String::from_utf16_lossy(&text[..len as usize]),
        });
    }
    1
}

fn process_executable(pid: u32) -> Option<String> {
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut path = vec![0u16; 32_768];
    let mut len = path.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len) };
    unsafe { CloseHandle(process) };
    if ok == 0 {
        return None;
    }
    let path = OsString::from_wide(&path[..len as usize]);
    Some(Path::new(&path).file_name()?.to_str()?.to_owned())
}

#[derive(Default)]
struct Clients {
    slots: Vec<Option<WindowId>>,
    shown: Vec<(usize, String)>,
}

enum Activation {
    Activated,
    Restricted,
}

impl Clients {
    fn refresh(&mut self, config: &Config, mode: Mode<'_>, force: bool) -> io::Result<()> {
        let windows = scan_windows(&config.executables)?;
        let ids: Vec<_> = windows.iter().map(|window| window.id).collect();
        reconcile(&mut self.slots, &ids);
        let visible: Vec<_> = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                let id = (*slot)?;
                let window = windows.iter().find(|window| window.id == id)?;
                Some((index + 1, window.title.clone()))
            })
            .collect();
        mode.windows(visible, &mut self.shown, force);
        Ok(())
    }

    fn activate(&self, action: Action) -> Result<Activation, String> {
        let current = unsafe { GetForegroundWindow() };
        let current = self
            .slots
            .iter()
            .flatten()
            .find(|id| id.hwnd == current)
            .copied();
        let Some(window) = target(&self.slots, current, action) else {
            return Err(match action {
                Action::Slot(index) => {
                    format!("Aucune fenêtre Dofus dans l’emplacement {}.", index + 1)
                }
                _ => "Aucune fenêtre Dofus à activer.".into(),
            });
        };
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(window.hwnd, &mut pid);
            if pid != window.pid {
                return Err("La fenêtre Dofus n’est plus disponible.".into());
            }
            if current == Some(window) {
                return Ok(Activation::Activated);
            }
            if IsIconic(window.hwnd) != 0 && ShowWindowAsync(window.hwnd, SW_RESTORE) == 0 {
                return Err("Impossible de restaurer la fenêtre Dofus.".into());
            }
            SetForegroundWindow(window.hwnd);
            if GetForegroundWindow() != window.hwnd {
                return Ok(Activation::Restricted);
            }
        }
        Ok(Activation::Activated)
    }

    /// Empile les fenêtres Dofus dans l’ordre des emplacements, sous la première, sans les activer.
    fn stack(&self) -> Result<(), String> {
        let windows: Vec<_> = self
            .slots
            .iter()
            .flatten()
            .filter(|window| unsafe {
                let mut pid = 0;
                GetWindowThreadProcessId(window.hwnd, &mut pid);
                // Un appel synchrone bloquerait sur une fenêtre figée.
                pid == window.pid && IsHungAppWindow(window.hwnd) == 0
            })
            .collect();
        for pair in windows.windows(2) {
            let ok = unsafe {
                SetWindowPos(
                    pair[1].hwnd,
                    pair[0].hwnd,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                )
            };
            if ok == 0 {
                return Err(format!(
                    "Impossible de réordonner les fenêtres Dofus : {}",
                    Error::last_os_error()
                ));
            }
        }
        Ok(())
    }
}

#[derive(Default)]
struct MouseState {
    bindings: HashMap<(Mouse, Modifiers), usize>,
    swallowed: u8,
}

impl MouseState {
    fn handle(
        &mut self,
        button: Mouse,
        bit: u8,
        released: bool,
        modifiers: Modifiers,
        over_own_window: bool,
        post: impl FnOnce(usize) -> bool,
    ) -> bool {
        if released {
            let swallowed = self.swallowed & bit != 0;
            self.swallowed &= !bit;
            return swallowed;
        }
        if over_own_window {
            return false;
        }
        let Some(&index) = self.bindings.get(&(button, modifiers)) else {
            return false;
        };
        if !post(index) {
            return false;
        }
        self.swallowed |= bit;
        true
    }
}

thread_local! {
    static MOUSE_STATE: RefCell<MouseState> = RefCell::default();
}

fn mouse_event(message: u32, data: u32) -> Option<(Mouse, u8, bool)> {
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONUP => Some((Mouse::Primary, 8, message == WM_LBUTTONUP)),
        WM_RBUTTONDOWN | WM_RBUTTONUP => Some((Mouse::Secondary, 16, message == WM_RBUTTONUP)),
        WM_MBUTTONDOWN | WM_MBUTTONUP => Some((Mouse::Middle, 1, message == WM_MBUTTONUP)),
        WM_XBUTTONDOWN | WM_XBUTTONUP => {
            let (button, bit) = match data >> 16 {
                1 => (Mouse::Back, 2),
                2 => (Mouse::Forward, 4),
                _ => return None,
            };
            Some((button, bit, message == WM_XBUTTONUP))
        }
        WM_MOUSEWHEEL => match ((data >> 16) as i16).signum() {
            1 => Some((Mouse::WheelUp, 0, false)),
            -1 => Some((Mouse::WheelDown, 0, false)),
            _ => None,
        },
        _ => None,
    }
}

unsafe extern "system" fn mouse_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let event = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        if event.flags & LLMHF_INJECTED == 0
            && let Some((button, bit, released)) = mouse_event(wparam as u32, event.mouseData)
        {
            let over_own_window = if !released {
                // SAFETY: The hook provides a screen point and `pid` is valid for output.
                unsafe {
                    let window = WindowFromPoint(event.pt);
                    let mut pid = 0;
                    if !window.is_null() {
                        GetWindowThreadProcessId(window, &mut pid);
                    }
                    pid != 0 && pid == GetCurrentProcessId()
                }
            } else {
                false
            };
            let swallowed = MOUSE_STATE.with(|state| {
                let mut state = state.borrow_mut();
                let down = |key| unsafe { GetAsyncKeyState(i32::from(key)) < 0 };
                let modifiers = Modifiers {
                    alt: down(VK_MENU),
                    ctrl: down(VK_CONTROL),
                    shift: down(VK_SHIFT),
                    win: down(VK_LWIN) || down(VK_RWIN),
                };
                state.handle(button, bit, released, modifiers, over_own_window, |index| {
                    // SAFETY: The current thread owns the message queue and the index is a value.
                    if unsafe { PostThreadMessageW(GetCurrentThreadId(), MOUSE_SHORTCUT, index, 0) }
                        == 0
                    {
                        eprintln!(
                            "Impossible de transmettre le raccourci souris : {}",
                            Error::last_os_error()
                        );
                        return false;
                    }
                    true
                })
            });
            if swallowed {
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

#[derive(Default)]
struct Listener {
    keys: Vec<i32>,
    hook: HHOOK,
}

impl Listener {
    fn start(config: &Config) -> Result<Self, String> {
        let mut listener = Self::default();
        let mut mouse = HashMap::new();
        for (index, (shortcut, _)) in config.bindings.iter().enumerate() {
            let mods = shortcut.modifiers;
            match shortcut.input {
                Input::Keyboard(key) => {
                    let mut flags = MOD_NOREPEAT;
                    for (enabled, flag) in [
                        (mods.alt, MOD_ALT),
                        (mods.ctrl, MOD_CONTROL),
                        (mods.shift, MOD_SHIFT),
                        (mods.win, MOD_WIN),
                    ] {
                        if enabled {
                            flags |= flag;
                        }
                    }
                    let id = index as i32 + 1;
                    if unsafe { RegisterHotKey(null_mut(), id, flags, key) } == 0 {
                        return Err(format!(
                            "Impossible d’enregistrer {shortcut:?} : {}",
                            Error::last_os_error()
                        ));
                    }
                    listener.keys.push(id);
                }
                Input::Mouse(button) => {
                    mouse.insert((button, mods), index);
                }
            }
        }

        if !mouse.is_empty() {
            MOUSE_STATE.with(|state| {
                *state.borrow_mut() = MouseState {
                    bindings: mouse,
                    swallowed: 0,
                }
            });
            let module = unsafe { GetModuleHandleW(null()) };
            if module.is_null() {
                return Err(format!(
                    "Impossible d’identifier le module : {}",
                    Error::last_os_error()
                ));
            }
            listener.hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0) };
            if listener.hook.is_null() {
                return Err(format!(
                    "Impossible d’écouter les raccourcis souris : {}",
                    Error::last_os_error()
                ));
            }
        }

        Ok(listener)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe {
            if !self.hook.is_null() {
                UnhookWindowsHookEx(self.hook);
            }
            for &id in &self.keys {
                UnregisterHotKey(null_mut(), id);
            }
        }
    }
}

struct Timer(usize);

impl Drop for Timer {
    fn drop(&mut self) {
        unsafe { KillTimer(null_mut(), self.0) };
    }
}

fn shortcut_action(
    index: Option<usize>,
    config: &Config,
    listening: bool,
    gui_focused: bool,
) -> Option<Action> {
    if !listening || gui_focused {
        return None;
    }
    index.and_then(|index| config.bindings.get(index).map(|(_, action)| *action))
}

fn own_window_has_focus() -> bool {
    // SAFETY: The foreground window handle is supplied by Windows and `pid` is valid for output.
    unsafe {
        let window = GetForegroundWindow();
        let mut pid = 0;
        if !window.is_null() {
            GetWindowThreadProcessId(window, &mut pid);
        }
        pid != 0 && pid == GetCurrentProcessId()
    }
}

pub fn run(mut config: Config, mode: Mode<'_>) -> Result<(), String> {
    let mut clients = Clients::default();
    clients
        .refresh(&config, mode, true)
        .map_err(|error| format!("Détection des fenêtres : {error}"))?;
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
    let timer = unsafe { SetTimer(null_mut(), 0, 100, None) };
    if timer == 0 {
        return Err("Impossible de démarrer la détection périodique.".into());
    }
    let _timer = Timer(timer);
    let mut last_scan = Instant::now();
    let mut message = MSG::default();
    loop {
        match unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } {
            -1 => {
                return Err(format!(
                    "Lecture des messages Windows : {}",
                    Error::last_os_error()
                ));
            }
            0 => return Ok(()),
            _ => {}
        }
        let index = match message.message {
            WM_HOTKEY => message.wParam.checked_sub(1),
            MOUSE_SHORTCUT => Some(message.wParam),
            WM_TIMER if message.wParam == timer => {
                if let Mode::Gui(control) = mode {
                    while let Some(command) = control.poll() {
                        match command {
                            Command::Start(next) => {
                                drop(listener.take());
                                config = next;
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
                            Command::Stop => {
                                drop(listener.take());
                                mode.publish(Update::Running(false));
                            }
                            Command::Reorder(order) => {
                                reorder(&mut clients.slots, &order);
                                if let Err(error) = clients.refresh(&config, mode, true) {
                                    mode.warning(format!("Détection des fenêtres : {error}"));
                                } else if let Err(error) = clients.stack() {
                                    mode.warning(error);
                                }
                            }
                            Command::PrepareInvitations(invite_config) => {
                                let result = clients
                                    .refresh(&invite_config, mode, false)
                                    .map_err(|error| format!("Détection des fenêtres : {error}"))
                                    .and_then(|()| {
                                        let (slot, text) =
                                            crate::window_title::invitation_commands(
                                                &clients.shown,
                                                &invite_config.leader,
                                            )?;
                                        let activation = clients.activate(Action::Slot(slot))?;
                                        Ok((activation, text))
                                    });
                                match result {
                                    Ok((Activation::Activated, text)) => {
                                        mode.publish(Update::Invitations(Ok(text)));
                                    }
                                    Ok((Activation::Restricted, text)) => {
                                        mode.publish(Update::InvitationsNeedFocus(text));
                                    }
                                    Err(error) => mode.publish(Update::Invitations(Err(error))),
                                }
                            }
                            Command::Quit => return Ok(()),
                        }
                    }
                }
                if last_scan.elapsed() >= Duration::from_secs(1) {
                    if let Err(error) = clients.refresh(&config, mode, false) {
                        mode.warning(format!("Détection des fenêtres : {error}"));
                    }
                    last_scan = Instant::now();
                }
                None
            }
            _ => None,
        };
        let gui_focused = index.is_some() && matches!(mode, Mode::Gui(_)) && own_window_has_focus();
        if let Some(action) = shortcut_action(index, &config, listener.is_some(), gui_focused) {
            match clients.refresh(&config, mode, false) {
                Ok(()) => {
                    let action = if action == Action::Leader {
                        crate::window_title::leader_slot(&clients.shown, &config.leader)
                            .map_or(Action::Leader, Action::Slot)
                    } else {
                        action
                    };
                    match clients.activate(action) {
                        Ok(Activation::Activated) => {}
                        Ok(Activation::Restricted) => mode.publish(Update::ForegroundRestricted),
                        Err(error) => mode.warning(error),
                    }
                }
                Err(error) => mode.warning(format!("Détection des fenêtres : {error}")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::Control;
    use std::sync::mpsc;

    #[test]
    fn mouse_shortcuts_on_the_app_are_not_intercepted() {
        let modifiers = Modifiers::default();
        let mut state = MouseState::default();
        for (button, bit) in [
            (Mouse::Primary, 8),
            (Mouse::Secondary, 16),
            (Mouse::Middle, 1),
            (Mouse::Back, 2),
            (Mouse::Forward, 4),
            (Mouse::WheelUp, 0),
            (Mouse::WheelDown, 0),
        ] {
            state.bindings.insert((button, modifiers), 7);
            assert!(!state.handle(button, bit, false, modifiers, true, |_| {
                panic!("un événement sur l’application ne doit pas activer un raccourci")
            }));
        }
        assert_eq!(state.swallowed, 0);

        assert!(
            state.handle(Mouse::Primary, 8, false, modifiers, false, |index| {
                assert_eq!(index, 7);
                true
            })
        );
        assert!(state.handle(Mouse::Primary, 8, true, modifiers, true, |_| {
            panic!("un relâchement ne doit pas déclencher de raccourci")
        }));
        assert_eq!(state.swallowed, 0);
    }

    #[test]
    fn shortcuts_do_not_switch_windows_while_the_app_has_focus() {
        let config = Config::parse(crate::shortcuts::DEFAULT_SETTINGS).unwrap();
        let (index, (_, expected)) = config.bindings.iter().enumerate().next().unwrap();
        assert_eq!(shortcut_action(Some(index), &config, true, true), None);
        assert_eq!(
            shortcut_action(Some(index), &config, true, false),
            Some(*expected)
        );
        assert_eq!(shortcut_action(Some(index), &config, false, false), None);
    }

    #[test]
    fn stop_command_pauses_the_windows_listener() {
        let mut config = Config::parse(crate::shortcuts::DEFAULT_SETTINGS).unwrap();
        config.executables = vec!["dofunities-test-no-such-process.exe".into()];
        config.bindings.clear();
        let start_config = config.clone();
        let (commands, command_rx) = mpsc::channel();
        let (updates, update_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            let control = Control {
                commands: command_rx,
                updates,
            };
            run(config, Mode::Gui(&control))
        });

        commands.send(Command::Start(start_config)).unwrap();
        loop {
            if matches!(
                update_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
                Update::Running(true)
            ) {
                break;
            }
        }
        commands.send(Command::Stop).unwrap();
        loop {
            if matches!(
                update_rx.recv_timeout(Duration::from_secs(5)).unwrap(),
                Update::Running(false)
            ) {
                break;
            }
        }
        commands.send(Command::Quit).unwrap();
        worker.join().unwrap().unwrap();
    }
}
