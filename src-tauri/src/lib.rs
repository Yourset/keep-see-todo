//! keep-see-todo: 今日待办悬浮窗后端

mod fullscreen;

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State,
};
use tauri_plugin_autostart::ManagerExt;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Todo {
    pub id: String,
    pub text: String,
    pub done: bool,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub font_size: f32,
    pub always_on_top: bool,
    pub auto_hide_fullscreen: bool,
    pub autostart: bool,
    pub opacity: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_size: 13.0,
            always_on_top: true,
            auto_hide_fullscreen: true,
            autostart: false,
            opacity: 0.95,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppStateData {
    pub todos: Vec<Todo>,
    pub settings: Settings,
}

impl Default for AppStateData {
    fn default() -> Self {
        Self {
            todos: Vec::new(),
            settings: Settings::default(),
        }
    }
}

pub struct AppState {
    pub data: Mutex<AppStateData>,
    /// 是否已从磁盘加载过（懒加载防竞态：前端 load_state 可能早于 setup）
    pub loaded: std::sync::atomic::AtomicBool,
}

fn state_path(app: &AppHandle) -> std::path::PathBuf {
    app.path()
        .app_data_dir()
        .expect("failed to resolve app data dir")
        .join("state.json")
}

fn load_from_disk(app: &AppHandle) -> AppStateData {
    let path = state_path(app);
    std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_to_disk(app: &AppHandle, data: &AppStateData) {
    let path = state_path(app);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_string_pretty(data) {
        let _ = std::fs::write(&path, json);
    }
}

fn snapshot(state: &State<'_, AppState>) -> AppStateData {
    state.data.lock().unwrap().clone()
}

#[tauri::command]
fn load_state(app: AppHandle, state: State<AppState>) -> AppStateData {
    if !state.loaded.load(std::sync::atomic::Ordering::SeqCst) {
        // setup 尚未完成内存加载（双窗口页面加载竞态），此处直接懒加载
        let mut data = state.data.lock().unwrap();
        *data = load_from_disk(&app);
        drop(data);
        state.loaded.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    snapshot(&state)
}

#[tauri::command]
fn save_state(app: AppHandle, state: State<AppState>, data: AppStateData) {
    *state.data.lock().unwrap() = data.clone();
    state.loaded.store(true, std::sync::atomic::Ordering::SeqCst);
    save_to_disk(&app, &data);
}

#[tauri::command]
fn set_always_on_top(app: AppHandle, state: State<AppState>, on: bool) -> Result<(), String> {
    if let Some(win) = app.get_webview_window("main") {
        win.set_always_on_top(on).map_err(|e| e.to_string())?;
    }
    state.data.lock().unwrap().settings.always_on_top = on;
    let data = snapshot(&state);
    save_to_disk(&app, &data);
    Ok(())
}

#[tauri::command]
fn set_auto_hide_fullscreen(app: AppHandle, state: State<AppState>, on: bool) {
    state.data.lock().unwrap().settings.auto_hide_fullscreen = on;
    let data = snapshot(&state);
    save_to_disk(&app, &data);
}

#[tauri::command]
fn set_autostart(app: AppHandle, state: State<AppState>, on: bool) -> Result<bool, String> {
    let launcher = app.autolaunch();
    if on {
        launcher.enable().map_err(|e| e.to_string())?;
    } else {
        launcher.disable().map_err(|e| e.to_string())?;
    }
    let enabled = launcher.is_enabled().unwrap_or(false);
    state.data.lock().unwrap().settings.autostart = enabled;
    let data = snapshot(&state);
    save_to_disk(&app, &data);
    Ok(enabled)
}

#[tauri::command]
fn get_autostart(app: AppHandle) -> bool {
    app.autolaunch().is_enabled().unwrap_or(false)
}

#[tauri::command]
fn show_settings(app: AppHandle) {
    if let Some(win) = app.get_webview_window("settings") {
        let _ = win.show();
        let _ = win.set_focus();
    }
}

#[tauri::command]
fn notify_state_changed(app: AppHandle) {
    let _ = app.emit("state-changed", ());
}

#[tauri::command]
fn quit_app(app: AppHandle) {
    // 退出前把内存状态落盘，避免最后一次操作丢失
    {
        let state = app.state::<AppState>();
        let data = snapshot(&state);
        save_to_disk(&app, &data);
    }
    app.exit(0);
}

#[cfg(windows)]
fn current_boot_tick() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    Some(unsafe { GetTickCount64() })
}

#[cfg(not(windows))]
fn current_boot_tick() -> Option<u64> {
    None
}

fn boot_tick_path(app: &AppHandle) -> std::path::PathBuf {
    app.path()
        .app_data_dir()
        .expect("failed to resolve app data dir")
        .join("boot_tick")
}

fn read_boot_tick(app: &AppHandle) -> Option<u64> {
    std::fs::read_to_string(boot_tick_path(app))
        .ok()
        .and_then(|s| s.trim().parse().ok())
}

fn write_boot_tick(app: &AppHandle, tick: u64) {
    let path = boot_tick_path(app);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, tick.to_string());
}

/// 将窗口定位到主屏（测试屏）中央。
/// 屏幕约定：主屏 (0,0) 为轩轩的「屏幕2」（测试屏），左侧 (-2560,0) 为开发屏。
fn place_on_primary(app: &AppHandle, label: &str) {
    let Ok(monitors) = app.available_monitors() else { return };
    let target = app
        .primary_monitor()
        .ok()
        .flatten()
        .or_else(|| monitors.first().cloned());
    let Some(target) = target else { return };
    let Some(win) = app.get_webview_window(label) else { return };
    let pos = *target.position();
    let size = *target.size();
    if let Ok(wsize) = win.outer_size() {
        let x = pos.x + (size.width as i32 - wsize.width as i32) / 2;
        let y = pos.y + (size.height as i32 - wsize.height as i32) / 2;
        let _ = win.set_position(tauri::PhysicalPosition::new(x.max(pos.x), y.max(pos.y)));
    }
}

fn toggle_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(false) {
            let _ = win.hide();
        } else {
            let _ = win.show();
            let _ = win.set_focus();
        }
    }
}

/// 给窗口应用 WS_EX_TOOLWINDOW 样式：彻底不进任务栏/Alt+Tab（Windows 原生机制，比 skipTaskbar 配置可靠）。
/// 主悬浮窗「不当作窗口」，只通过托盘管理。
#[cfg(windows)]
fn apply_toolwindow(hwnd: *mut std::ffi::c_void) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        // 清除 APPWINDOW（强制任务栏按钮，会压过 TOOLWINDOW）+ 设置 TOOLWINDOW（不进任务栏）
        let new_style = (style & !(WS_EX_APPWINDOW as isize)) | (WS_EX_TOOLWINDOW as isize);
        if new_style != style {
            let _ = SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new_style);
            // 强制通知系统重算窗口样式（任务栏按钮才会被移除）
            let _ = SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let add = MenuItem::with_id(app, "add", "添加待办", true, None::<&str>)?;
    let settings = MenuItem::with_id(app, "settings", "设置", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "显示/隐藏", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&add, &settings, &toggle, &quit])?;

    TrayIconBuilder::with_id("main-tray")
        .icon(app.default_window_icon().cloned().expect("default icon"))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "add" => {
                let _ = app.emit("tray-add-todo", ());
                toggle_main_window(app);
            }
            "settings" => show_settings(app.clone()),
            "toggle" => toggle_main_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(tauri_plugin_window_state::StateFlags::all())
                .build(),
        )
        .manage(AppState {
            data: Mutex::new(AppStateData::default()),
            loaded: std::sync::atomic::AtomicBool::new(false),
        })
        .setup(|app| {
            {
                let state = app.state::<AppState>();
                *state.data.lock().unwrap() = load_from_disk(app.handle());
                state.loaded.store(true, std::sync::atomic::Ordering::SeqCst);
            }

            let settings = {
                let state = app.state::<AppState>();
                snapshot(&state).settings
            };

            if let Some(win) = app.get_webview_window("main") {
                let _ = win.set_always_on_top(settings.always_on_top);
                // 主窗口应用 TOOLWINDOW 样式：不进任务栏（Windows 原生机制，最可靠）
                #[cfg(windows)]
                {
                    if let Ok(h) = win.hwnd() {
                        apply_toolwindow(h.0);
                    }
                    // 延迟兜底：等窗口完全注册到任务栏后再设一次 + 刷新
                    let handle = app.handle().clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(1000));
                        if let Some(w2) = handle.get_webview_window("main") {
                            if let Ok(h2) = w2.hwnd() {
                                apply_toolwindow(h2.0);
                            }
                        }
                    });
                }
            }
            if settings.autostart {
                let _ = app.autolaunch().enable();
            }

            let _ = setup_tray(app.handle());

            // 设置窗口默认隐藏（window-state 插件可能恢复为可见，这里强制隐藏）
            if let Some(sw) = app.get_webview_window("settings") {
                let _ = sw.hide();
            }

            // 电脑重启检测：GetTickCount64 在系统重启后归零。
            // 电脑重启过 -> 窗口回到主屏（测试屏）中央；否则保持 window-state 恢复的上次位置。
            let system_restarted = match current_boot_tick() {
                Some(cur) => {
                    let last = read_boot_tick(app.handle());
                    let restarted = last.map_or(false, |l| cur < l);
                    let _ = write_boot_tick(app.handle(), cur);
                    restarted
                }
                None => false,
            };
            if system_restarted {
                for label in ["main", "settings"] {
                    let handle = app.handle().clone();
                    let label = label.to_string();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(800));
                        place_on_primary(&handle, &label);
                    });
                }
            }

            fullscreen::spawn_fullscreen_watcher(app.handle().clone());

            Ok(())
        })
        .on_window_event(|window, event| {
            // 主窗口任何「关闭」操作（Alt+F4 / 系统关闭）一律改为隐藏到托盘，不销毁窗口
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            load_state,
            save_state,
            set_always_on_top,
            set_auto_hide_fullscreen,
            set_autostart,
            get_autostart,
            show_settings,
            notify_state_changed,
            quit_app
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
