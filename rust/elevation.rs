use std::{
    mem::{size_of, zeroed},
    os::windows::ffi::OsStrExt,
    ptr::null_mut,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY},
        System::Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::{
            Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
};

fn elevated(process: HANDLE) -> Option<bool> {
    unsafe {
        let mut token = null_mut();
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut info: TOKEN_ELEVATION = zeroed();
        let mut len = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&mut info as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        (ok != 0).then_some(info.TokenIsElevated != 0)
    }
}

pub fn needs_admin(pid: u32) -> bool {
    unsafe {
        if elevated(GetCurrentProcess()) != Some(false) {
            return false;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return false;
        }
        let result = elevated(process);
        CloseHandle(process);
        result == Some(true)
    }
}

pub fn resuming() -> bool {
    std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--resume-overlay"))
}

// Only launch this executable. Never forward a game path or user arguments.
pub fn restart(owner: HWND) -> Result<bool, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let file: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let mut request = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: owner,
            lpVerb: w!("runas"),
            lpFile: file.as_ptr(),
            lpParameters: w!("--resume-overlay"),
            nShow: SW_SHOWNORMAL,
            ..zeroed()
        };
        if ShellExecuteExW(&mut request) != 0 {
            return Ok(true);
        }
        match GetLastError() {
            ERROR_CANCELLED => Ok(false),
            code => Err(format!(
                "Не удалось перезапустить Vively. {}",
                std::io::Error::from_raw_os_error(code as i32)
            )),
        }
    }
}

#[test]
fn never_elevate_for_peer_or_missing_target() {
    assert!(!needs_admin(std::process::id()));
    assert!(!needs_admin(0));
}
