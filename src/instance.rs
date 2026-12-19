use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::null,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::{ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject},
    UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId},
};

pub const APP_INSTANCE_NAME: &str = "Local\\DofunitiesWindowSwitcher";

pub struct Instance {
    _mutex: OwnedHandle,
    event: OwnedHandle,
    stopping: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

fn name(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

impl Instance {
    pub fn acquire(base_name: &str) -> io::Result<Option<Self>> {
        let event_name = name(&format!("{base_name}-activate"));
        let mutex_name = name(&format!("{base_name}-instance"));
        // SAFETY: names are NUL-terminated UTF-16 buffers living across the calls; returned
        // handles are checked for null and immediately wrapped in `OwnedHandle`, which closes
        // them exactly once; `process_id` is a valid, writable u32.
        unsafe {
            let event = CreateEventW(null(), 0, 0, event_name.as_ptr());
            if event.is_null() {
                return Err(io::Error::last_os_error());
            }
            let event = OwnedHandle::from_raw_handle(event);
            let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
            if mutex.is_null() {
                return Err(io::Error::last_os_error());
            }
            let already_running = GetLastError() == ERROR_ALREADY_EXISTS;
            let mutex = OwnedHandle::from_raw_handle(mutex);
            if already_running {
                if base_name == APP_INSTANCE_NAME {
                    let window = FindWindowW(null(), name(crate::gui::APP_TITLE).as_ptr());
                    if !window.is_null() {
                        let mut process_id = 0;
                        if GetWindowThreadProcessId(window, &raw mut process_id) != 0
                            && process_id != 0
                            && AllowSetForegroundWindow(process_id) == 0
                        {
                            eprintln!(
                                "Impossible d’autoriser la fenêtre à passer au premier plan : {}",
                                io::Error::last_os_error()
                            );
                        }
                    }
                }
                if SetEvent(event.as_raw_handle()) == 0 {
                    return Err(io::Error::last_os_error());
                }
                return Ok(None);
            }
            Ok(Some(Self {
                _mutex: mutex,
                event,
                stopping: Arc::new(AtomicBool::new(false)),
                listener: None,
            }))
        }
    }

    pub fn listen(&mut self, activate: impl Fn() + Send + 'static) -> io::Result<()> {
        let event = self.event.try_clone()?;
        let stopping = Arc::clone(&self.stopping);
        self.listener = Some(
            thread::Builder::new()
                .name("instance-activation".into())
                .spawn(move || {
                    while !stopping.load(Ordering::Acquire) {
                        // SAFETY: `event` is an owned, open handle kept alive by this thread.
                        match unsafe { WaitForSingleObject(event.as_raw_handle(), 250) } {
                            WAIT_OBJECT_0 => activate(),
                            WAIT_TIMEOUT => {}
                            _ => {
                                crate::windows_ui::show_error(&format!(
                                    "Impossible de surveiller les lancements : {}",
                                    io::Error::last_os_error()
                                ));
                                break;
                            }
                        }
                    }
                })?,
        );
        Ok(())
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        if let Some(listener) = self.listener.take()
            && listener.join().is_err()
        {
            crate::windows_ui::show_error(
                "Le service de lancement s’est arrêté de manière inattendue.",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    #[test]
    fn second_launch_activates_existing_instance_even_before_listener_starts() {
        let base = format!("Local\\DofunitiesTest-{}", std::process::id());
        let mut first = Instance::acquire(&base).unwrap().unwrap();
        assert!(Instance::acquire(&base).unwrap().is_none());
        let (tx, rx) = mpsc::channel();
        first.listen(move || tx.send(()).unwrap()).unwrap();
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(Instance::acquire(&base).unwrap().is_none());
        rx.recv_timeout(Duration::from_secs(3)).unwrap();
        drop(first);
        assert!(Instance::acquire(&base).unwrap().is_some());
    }
}
