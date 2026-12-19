#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "windows")]
mod platform {
    use std::env;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, RegisterClassW,
        ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, MSG, SW_SHOWMINNOACTIVE,
        WNDCLASSW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW, WS_POPUP,
        WM_CLOSE, WM_DESTROY, WM_QUERYENDSESSION, WM_ENDSESSION,
    };

    /// Convert a Rust string to a null-terminated wide string for Windows API
    fn to_wide_string(s: &str) -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_CLOSE => 0,
            WM_DESTROY => 0,
            WM_QUERYENDSESSION => 1,
            WM_ENDSESSION => 0,
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    pub fn run() {
        let exe_path = env::current_exe().unwrap_or_default();
        let exe_name = Path::new(&exe_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("DisactivitySlave");

        let class_name = to_wide_string("DisactivitySlaveClass");
        let window_title = to_wide_string(exe_name);

        unsafe {
            let hinstance = GetModuleHandleW(null_mut());

            let wc = WNDCLASSW {
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(wndproc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: null_mut(),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null_mut(),
                lpszClassName: class_name.as_ptr(),
            };

            RegisterClassW(&wc);

            // Using WS_EX_APPWINDOW so it appears in taskbar (some detection methods need this)
            // Using WS_EX_NOACTIVATE so it doesn't steal focus
            let hwnd = CreateWindowExW(
                WS_EX_APPWINDOW | WS_EX_NOACTIVATE,
                class_name.as_ptr(),
                window_title.as_ptr(), // Window title matches exe name
                WS_POPUP | WS_OVERLAPPEDWINDOW,
                -32000, // Off-screen X
                -32000, // Off-screen Y
                1,
                1,
                null_mut(),
                null_mut(),
                hinstance,
                null_mut(),
            );

            ShowWindow(hwnd, SW_SHOWMINNOACTIVE);

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::CString;
    use std::os::raw::c_char;
    use std::path::Path;

    extern "C" {
        fn disactivity_slave_run(name: *const c_char);
    }

    pub fn run() {
        let exe_path = std::env::current_exe().unwrap_or_default();
        let exe_name = Path::new(&exe_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("DisactivitySlave");

        let c_name = CString::new(exe_name)
            .unwrap_or_else(|_| CString::new("DisactivitySlave").expect("static string"));

        // Never returns while the AppKit run loop is active.
        unsafe {
            disactivity_slave_run(c_name.as_ptr());
        }
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod platform {
    pub fn run() {
        eprintln!("Disactivity helper is only supported on Windows and macOS");
        std::process::exit(1);
    }
}

fn main() {
    platform::run();
}
