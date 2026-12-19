use std::{io, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE,
    System::Console::{
        ATTACH_PARENT_PROCESS, AllocConsole, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE,
    },
    UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
};

pub fn attach_console() -> io::Result<()> {
    // SAFETY: these console APIs take no pointers; the returned handle is only compared.
    unsafe {
        if AttachConsole(ATTACH_PARENT_PROCESS) != 0 {
            return Ok(());
        }
        let output = GetStdHandle(STD_OUTPUT_HANDLE);
        if !output.is_null() && output != INVALID_HANDLE_VALUE {
            return Ok(());
        }
        if AllocConsole() == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

pub fn show_error(message: &str) {
    let message: Vec<u16> = message.encode_utf16().chain(Some(0)).collect();
    let title: Vec<u16> = "Dofunities".encode_utf16().chain(Some(0)).collect();
    // SAFETY: both buffers are NUL-terminated UTF-16 and outlive the modal call.
    unsafe {
        MessageBoxW(
            null_mut(),
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}
