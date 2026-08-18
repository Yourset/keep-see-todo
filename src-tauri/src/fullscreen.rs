//! 前台全屏应用检测（如全屏游戏）：检测到前台窗口覆盖整个显示器时，
//! 通过 "fullscreen-changed" 事件通知前端隐藏窗口，避免遮挡游戏画面。
//! Windows 用 Win32 SetWinEventHook 实现；其他平台为 no-op 占位（后续平台再实现）。

#[cfg(windows)]
mod imp {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;

    use tauri::{AppHandle, Emitter, Manager};
    use windows_sys::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST},
        UI::Accessibility::{SetWinEventHook, UnhookWinEvent},
        UI::WindowsAndMessaging::{
            DispatchMessageW, GetClassNameW, GetForegroundWindow, GetMessageW, GetWindowRect,
            TranslateMessage, EVENT_SYSTEM_FOREGROUND, MSG, WINEVENT_OUTOFCONTEXT,
        },
    };

    static APP: OnceLock<AppHandle> = OnceLock::new();
    static LAST_FULLSCREEN: AtomicBool = AtomicBool::new(false);

    pub fn spawn_fullscreen_watcher(app: AppHandle) {
        let _ = APP.set(app);
        std::thread::spawn(move || unsafe {
            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                std::ptr::null_mut(),
                Some(on_foreground_changed),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            );
            if hook.is_null() {
                return;
            }
            on_foreground_changed(
                hook,
                EVENT_SYSTEM_FOREGROUND,
                GetForegroundWindow(),
                0,
                0,
                0,
                0,
            );
            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            UnhookWinEvent(hook);
        });
    }

    unsafe extern "system" fn on_foreground_changed(
        _hwin: HWND,
        _event: u32,
        hwnd: HWND,
        _id_object: i32,
        _id_child: i32,
        _id_event_thread: u32,
        _dwms_event_time: u32,
    ) {
        let Some(app) = APP.get() else { return };
        let enabled = app
            .state::<crate::AppState>()
            .data
            .lock()
            .unwrap()
            .settings
            .auto_hide_fullscreen;
        let is_fullscreen = enabled && is_window_fullscreen(hwnd);
        let prev = LAST_FULLSCREEN.swap(is_fullscreen, Ordering::SeqCst);
        if prev != is_fullscreen {
            let _ = app.emit("fullscreen-changed", is_fullscreen);
        }
    }

    /// 排除系统桌面/Shell 窗口：点击桌面时桌面窗口矩形覆盖全屏，会误判为全屏。
    fn is_shell_window(hwnd: HWND) -> bool {
        unsafe {
            let mut buf = [0u16; 64];
            let len = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
            if len <= 0 {
                return false;
            }
            let name = String::from_utf16_lossy(&buf[..len as usize]);
            matches!(
                name.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "DV2ControlHost"
            )
        }
    }

    unsafe fn is_window_fullscreen(hwnd: HWND) -> bool {
        if hwnd.is_null() || is_shell_window(hwnd) {
            return false;
        }
        if let Some(app) = APP.get() {
            if let Some(win) = app.get_webview_window("main") {
                if let Ok(hwnd_self) = win.hwnd() {
                    if hwnd == hwnd_self.0 {
                        return false;
                    }
                }
            }
        }

        let mut rect: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return false;
        }
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if monitor.is_null() {
            return false;
        }
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return false;
        }
        let sw = (info.rcMonitor.right - info.rcMonitor.left) as i64;
        let sh = (info.rcMonitor.bottom - info.rcMonitor.top) as i64;
        let ww = (rect.right - rect.left) as i64;
        let wh = (rect.bottom - rect.top) as i64;
        if !(ww >= sw * 98 / 100 && wh >= sh * 98 / 100) {
            return false;
        }
        // 跨屏规则：只有「全屏窗口所在显示器」与「悬浮窗所在显示器」相同时才隐藏。
        // 全屏游戏/窗口在其他屏幕时，悬浮窗保持显示，不打扰随时查看。
        if let Some(app) = APP.get() {
            if let Some(win) = app.get_webview_window("main") {
                if let Ok(self_hwnd) = win.hwnd() {
                    let fg_monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                    let self_monitor = MonitorFromWindow(self_hwnd.0, MONITOR_DEFAULTTONEAREST);
                    if !fg_monitor.is_null() && !self_monitor.is_null() && fg_monitor != self_monitor {
                        return false;
                    }
                }
            }
        }
        true
    }
}

#[cfg(not(windows))]
mod imp {
    use tauri::AppHandle;

    pub fn spawn_fullscreen_watcher(_app: AppHandle) {}
}

pub use imp::spawn_fullscreen_watcher;
