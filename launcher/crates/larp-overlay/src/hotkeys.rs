//! Global hotkey registration and management

use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, AtomicU32, Ordering},
        Arc, Mutex, OnceLock,
    },
    thread,
    time::Duration,
};

use anyhow::{Context, Result};
use parking_lot::RwLock;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostThreadMessageW,
            RegisterClassExW, RegisterHotKey, UnregisterHotKey, TranslateMessage, WM_HOTKEY,
            WNDCLASSEXW, CS_HREDRAW, CS_VREDRAW, WM_DESTROY, WM_QUIT,
        },
        UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, MOD_SHIFT, MOD_CONTROL, MOD_ALT, MOD_WIN},
        System::Threading::{GetCurrentThreadId, GetCurrentProcessId},
    },
    core::{PCWSTR, HRESULT},
};

use crate::{OverlayHotkeys, HotkeyDef, HotkeyAction};

/// Hotkey manager for global hotkeys
pub struct HotkeyManager {
    hotkeys: RwLock<OverlayHotkeys>,
    registered_ids: RwLock<HashMap<HotkeyAction, i32>>,
    next_id: AtomicU32,
    message_thread: Mutex<Option<thread::JoinHandle<()>>>,
    shutdown: AtomicBool,
    action_sender: crossbeam::channel::Sender<HotkeyAction>,
    action_receiver: crossbeam::channel::Receiver<HotkeyAction>,
}

impl HotkeyManager {
    /// Create a new hotkey manager
    pub fn new(hotkeys: OverlayHotkeys) -> Result<Self> {
        let (sender, receiver) = crossbeam::channel::unbounded();

        let manager = Self {
            hotkeys: RwLock::new(hotkeys),
            registered_ids: RwLock::new(HashMap::new()),
            next_id: AtomicU32::new(1),
            message_thread: Mutex::new(None),
            shutdown: AtomicBool::new(false),
            action_sender: sender,
            action_receiver: receiver,
        };

        // Register all hotkeys
        manager.register_all()?;

        // Start message loop thread
        manager.start_message_loop();

        Ok(manager)
    }

    /// Register all hotkeys
    fn register_all(&self) -> Result<()> {
        let hotkeys = self.hotkeys.read();
        let mut ids = self.registered_ids.write();

        // Clear existing
        for (_, &id) in ids.iter() {
            unsafe { UnregisterHotKey(HWND(0), id); }
        }
        ids.clear();

        let actions = [
            (HotkeyAction::ToggleOverlay, hotkeys.toggle_overlay),
            (HotkeyAction::ToggleFsr, hotkeys.toggle_fsr),
            (HotkeyAction::ToggleAfmf, hotkeys.toggle_afmf),
            (HotkeyAction::ToggleAntiLagPlus, hotkeys.toggle_anti_lag_plus),
            (HotkeyAction::ToggleBoost, hotkeys.toggle_boost),
            (HotkeyAction::ToggleChill, hotkeys.toggle_chill),
            (HotkeyAction::ToggleRsr, hotkeys.toggle_rsr),
            (HotkeyAction::ShowSam, hotkeys.show_sam),
            (HotkeyAction::ShowVram, hotkeys.show_vram),
            (HotkeyAction::ShowPerfGraph, hotkeys.show_perf_graph),
            (HotkeyAction::ShowSettings, hotkeys.show_settings),
            (HotkeyAction::Screenshot, hotkeys.screenshot),
        ];

        for (action, def) in actions {
            let id = self.next_id.fetch_add(1, Ordering::Relaxed) as i32;
            let result = unsafe {
                RegisterHotKey(
                    HWND(0),
                    id,
                    def.modifiers,
                    def.vk.0,
                )
            };

            if result.as_bool() {
                ids.insert(action, id);
                tracing::debug!("Registered hotkey {:?}: VK=0x{:X}, Mods=0x{:X}", action, def.vk.0, def.modifiers);
            } else {
                let error = windows::Win32::Foundation::GetLastError();
                tracing::warn!("Failed to register hotkey {:?}: {:?}", action, error);
            }
        }

        Ok(())
    }

    /// Start the message loop thread
    fn start_message_loop(&self) {
        let shutdown = self.shutdown.clone();
        let sender = self.action_sender.clone();

        let handle = thread::spawn(move || {
            // Create a hidden message-only window for hotkey messages
            let class_name = PCWSTR::from_raw("LARP_Overlay_Hotkey_Window\0".encode_utf16().collect::<Vec<_>>().as_ptr());

            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(window_proc),
                hInstance: unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap().into() },
                lpszClassName: class_name,
                ..Default::default()
            };

            unsafe { RegisterClassExW(&wc) };

            let hwnd = unsafe {
                CreateWindowExW(
                    Default::default(),
                    class_name,
                    PCWSTR::from_raw("LARP Overlay Hotkeys\0".encode_utf16().collect::<Vec<_>>().as_ptr()),
                    0,
                    0, 0, 0, 0,
                    HWND(0),
                    None,
                    wc.hInstance,
                    std::ptr::null_mut(),
                )
            };

            if hwnd.0 == 0 {
                tracing::error!("Failed to create hotkey window");
                return;
            }

            let mut msg = windows::Win32::UI::WindowsAndMessaging::MSG::default();

            while !shutdown.load(Ordering::Acquire) {
                let result = unsafe { GetMessageW(&mut msg, hwnd, 0, 0) };

                if result.0 <= 0 {
                    break;
                }

                if msg.message == WM_HOTKEY {
                    let hotkey_id = msg.wParam.0 as i32;
                    // Look up action by ID
                    // We'll use a static map for this
                    if let Some(action) = HOTKEY_ID_MAP.get().and_then(|m| m.read().get(&hotkey_id).copied()) {
                        let _ = sender.send(action);
                    }
                }

                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }

            unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd) };
        });

        *self.message_thread.lock().unwrap() = Some(handle);
    }

    /// Poll for hotkey actions
    pub fn poll(&self) -> Option<HotkeyAction> {
        self.action_receiver.try_recv().ok()
    }

    /// Update hotkeys configuration
    pub fn update_hotkeys(&self, new_hotkeys: OverlayHotkeys) {
        *self.hotkeys.write() = new_hotkeys;
        let _ = self.register_all();
    }

    /// Unregister all hotkeys
    pub fn unregister_all(&self) {
        self.shutdown.store(true, Ordering::Release);

        let mut ids = self.registered_ids.write();
        for (_, &id) in ids.iter() {
            unsafe { UnregisterHotKey(HWND(0), id); }
        }
        ids.clear();

        // Wake up message loop
        if let Some(thread) = self.message_thread.lock().unwrap().take() {
            let _ = PostThreadMessageW(GetCurrentThreadId(), WM_QUIT, WPARAM(0), LPARAM(0));
            let _ = thread.join();
        }
    }
}

/// Global hotkey ID to action map
static HOTKEY_ID_MAP: OnceLock<RwLock<HashMap<i32, HotkeyAction>>> = OnceLock::new();

/// Window procedure for hotkey window
extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_HOTKEY => {
            let hotkey_id = wparam.0 as i32;
            if let Some(map) = HOTKEY_ID_MAP.get() {
                if let Some(action) = map.read().get(&hotkey_id).copied() {
                    // Action will be sent via channel in message loop
                }
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            unsafe { windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Register a single hotkey
pub fn register_hotkey(action: HotkeyAction, def: HotkeyDef) -> Result<i32> {
    let id = 1000 + action as i32;
    let result = unsafe {
        RegisterHotKey(HWND(0), id, def.modifiers, def.vk.0)
    };

    if !result.as_bool() {
        return Err(anyhow::anyhow!("Failed to register hotkey"));
    }

    // Update global map
    let map = HOTKEY_ID_MAP.get_or_init(|| RwLock::new(HashMap::new()));
    map.write().insert(id, action);

    Ok(id)
}

/// Unregister a single hotkey
pub fn unregister_hotkey(id: i32) {
    unsafe { UnregisterHotKey(HWND(0), id); }
    if let Some(map) = HOTKEY_ID_MAP.get() {
        map.write().remove(&id);
    }
}

/// Get virtual key code from string
pub fn vk_from_str(key: &str) -> Option<VIRTUAL_KEY> {
    match key.to_uppercase().as_str() {
        "F1" => Some(VIRTUAL_KEY(0x70)),
        "F2" => Some(VIRTUAL_KEY(0x71)),
        "F3" => Some(VIRTUAL_KEY(0x72)),
        "F4" => Some(VIRTUAL_KEY(0x73)),
        "F5" => Some(VIRTUAL_KEY(0x74)),
        "F6" => Some(VIRTUAL_KEY(0x75)),
        "F7" => Some(VIRTUAL_KEY(0x76)),
        "F8" => Some(VIRTUAL_KEY(0x77)),
        "F9" => Some(VIRTUAL_KEY(0x78)),
        "F10" => Some(VIRTUAL_KEY(0x79)),
        "F11" => Some(VIRTUAL_KEY(0x7A)),
        "F12" => Some(VIRTUAL_KEY(0x7B)),
        "ESCAPE" | "ESC" => Some(VIRTUAL_KEY(0x1B)),
        "TAB" => Some(VIRTUAL_KEY(0x09)),
        "SPACE" => Some(VIRTUAL_KEY(0x20)),
        "ENTER" => Some(VIRTUAL_KEY(0x0D)),
        "BACKSPACE" => Some(VIRTUAL_KEY(0x08)),
        "DELETE" => Some(VIRTUAL_KEY(0x2E)),
        "INSERT" => Some(VIRTUAL_KEY(0x2D)),
        "HOME" => Some(VIRTUAL_KEY(0x24)),
        "END" => Some(VIRTUAL_KEY(0x23)),
        "PAGEUP" => Some(VIRTUAL_KEY(0x21)),
        "PAGEDOWN" => Some(VIRTUAL_KEY(0x22)),
        "UP" => Some(VIRTUAL_KEY(0x26)),
        "DOWN" => Some(VIRTUAL_KEY(0x28)),
        "LEFT" => Some(VIRTUAL_KEY(0x25)),
        "RIGHT" => Some(VIRTUAL_KEY(0x27)),
        _ => None,
    }
}

/// Get modifier flags from string
pub fn modifiers_from_str(mods: &str) -> u32 {
    let mut flags = 0;
    for part in mods.split('+') {
        match part.trim().to_uppercase().as_str() {
            "SHIFT" => flags |= MOD_SHIFT.0,
            "CTRL" | "CONTROL" => flags |= MOD_CONTROL.0,
            "ALT" => flags |= MOD_ALT.0,
            "WIN" | "WINDOWS" => flags |= MOD_WIN.0,
            _ => {}
        }
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vk_from_str() {
        assert_eq!(vk_from_str("F1"), Some(VIRTUAL_KEY(0x70)));
        assert_eq!(vk_from_str("F12"), Some(VIRTUAL_KEY(0x7B)));
        assert_eq!(vk_from_str("ESCAPE"), Some(VIRTUAL_KEY(0x1B)));
        assert_eq!(vk_from_str("INVALID"), None);
    }

    #[test]
    fn test_modifiers_from_str() {
        assert_eq!(modifiers_from_str("SHIFT"), MOD_SHIFT.0);
        assert_eq!(modifiers_from_str("CTRL+SHIFT"), MOD_CONTROL.0 | MOD_SHIFT.0);
        assert_eq!(modifiers_from_str("ALT+SHIFT"), MOD_ALT.0 | MOD_SHIFT.0);
        assert_eq!(modifiers_from_str("WIN+CTRL+SHIFT"), MOD_WIN.0 | MOD_CONTROL.0 | MOD_SHIFT.0);
    }
}