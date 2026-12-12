use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use windows::Win32::UI::Input::XboxController::{
    XInputGetState, XInputSetState, XInputGetCapabilities, XInputGetBatteryInformation,
    XINPUT_STATE, XINPUT_VIBRATION, XINPUT_BATTERY_INFORMATION, XINPUT_CAPABILITIES,
    XINPUT_GAMEPAD, XINPUT_GAMEPAD_BUTTON_FLAGS, XINPUT_DEVSUBTYPE,
    XINPUT_DEVSUBTYPE_GAMEPAD, XINPUT_FLAG, XINPUT_FLAG_GAMEPAD,
    XINPUT_GAMEPAD_DPAD_UP, XINPUT_GAMEPAD_DPAD_DOWN, XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT,
    BATTERY_DEVTYPE, BATTERY_DEVTYPE_GAMEPAD, BATTERY_LEVEL,
    BATTERY_LEVEL_EMPTY, BATTERY_LEVEL_LOW, BATTERY_LEVEL_MEDIUM, BATTERY_LEVEL_FULL,
    XUSER_MAX_COUNT,
};
use windows::Win32::Foundation::ERROR_SUCCESS;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControllerInfo {
    pub id: u32,
    pub name: String,
    pub controller_type: ControllerType,
    pub connected: bool,
    pub battery_level: Option<u8>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ControllerType {
    XInput,
    DirectInput,
    SteamDeck,
    NintendoSwitchPro,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControllerStateInfo {
    pub buttons: u16,
    pub left_stick_x: i16,
    pub left_stick_y: i16,
    pub right_stick_x: i16,
    pub right_stick_y: i16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub dpad_right: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RumbleEffectInfo {
    pub left_motor: f32,
    pub right_motor: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub duration_ms: u32,
}

#[derive(Debug, Clone)]
pub struct Controller {
    pub id: u32,
    pub name: String,
    pub controller_type: ControllerType,
    pub connected: bool,
    pub battery_level: Option<u8>,
    pub capabilities: XINPUT_CAPABILITIES,
}

#[derive(Debug, Clone)]
pub struct ControllerState {
    pub buttons: u16,
    pub left_stick_x: i16,
    pub left_stick_y: i16,
    pub right_stick_x: i16,
    pub right_stick_y: i16,
    pub left_trigger: u8,
    pub right_trigger: u8,
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub dpad_right: bool,
}

#[derive(Debug, Clone)]
pub struct RumbleEffect {
    pub left_motor: f32,
    pub right_motor: f32,
    pub left_trigger: f32,
    pub right_trigger: f32,
    pub duration_ms: u32,
}

lazy_static::lazy_static! {
    static ref CONTROLLER_CACHE: Arc<Mutex<HashMap<u32, Controller>>> = Arc::new(Mutex::new(HashMap::new()));
    static ref RUMBLE_TIMERS: Arc<Mutex<HashMap<u32, std::thread::JoinHandle<()>>>> = Arc::new(Mutex::new(HashMap::new()));
}

pub fn get_controllers() -> Vec<ControllerInfo> {
    let mut controllers = Vec::new();

    for i in 0..XUSER_MAX_COUNT {
        if let Some(controller) = detect_controller(i) {
            controllers.push(controller.into());
        }
    }

    controllers
}

fn detect_controller(user_index: u32) -> Option<Controller> {
    unsafe {
        let mut capabilities = XINPUT_CAPABILITIES::default();
        let result = XInputGetCapabilities(user_index, XINPUT_FLAG_GAMEPAD, &mut capabilities);

        if result != 0 {
            return None;
        }

        let mut state = XINPUT_STATE::default();
        let result = XInputGetState(user_index, &mut state);
        let connected = result == 0;

        let battery = get_battery_level(user_index);

        let controller_type = if capabilities.SubType == XINPUT_DEVSUBTYPE_GAMEPAD {
            ControllerType::XInput
        } else {
            ControllerType::Unknown
        };

        let name = format!("XInput Controller {}", user_index + 1);

        Some(Controller {
            id: user_index,
            name,
            controller_type,
            connected,
            battery_level: battery,
            capabilities,
        })
    }
}

pub fn get_controller_state(user_index: u32) -> Option<ControllerState> {
    unsafe {
        let mut state = XINPUT_STATE::default();
        let result = XInputGetState(user_index, &mut state);

        if result != 0 {
            return None;
        }

        let gamepad = state.Gamepad;

        Some(ControllerState {
            buttons: gamepad.wButtons.0, // XINPUT_GAMEPAD_BUTTON_FLAGS wraps u16
            left_stick_x: gamepad.sThumbLX,
            left_stick_y: gamepad.sThumbLY,
            right_stick_x: gamepad.sThumbRX,
            right_stick_y: gamepad.sThumbRY,
            left_trigger: gamepad.bLeftTrigger,
            right_trigger: gamepad.bRightTrigger,
            dpad_up: (gamepad.wButtons.0 & XINPUT_GAMEPAD_DPAD_UP.0) != 0,
            dpad_down: (gamepad.wButtons.0 & XINPUT_GAMEPAD_DPAD_DOWN.0) != 0,
            dpad_left: (gamepad.wButtons.0 & XINPUT_GAMEPAD_DPAD_LEFT.0) != 0,
            dpad_right: (gamepad.wButtons.0 & XINPUT_GAMEPAD_DPAD_RIGHT.0) != 0,
        })
    }
}

pub fn get_battery_level(user_index: u32) -> Option<u8> {
    unsafe {
        let mut battery_info = XINPUT_BATTERY_INFORMATION::default();
        let result = XInputGetBatteryInformation(user_index, BATTERY_DEVTYPE_GAMEPAD, &mut battery_info);

        if result != 0 {
            return None;
        }

        // Convert battery level to percentage (0-100)
        let level = match battery_info.BatteryLevel {
            BATTERY_LEVEL_EMPTY => 0,
            BATTERY_LEVEL_LOW => 25,
            BATTERY_LEVEL_MEDIUM => 50,
            BATTERY_LEVEL_FULL => 75,
            _ => 100,
        };

        Some(level)
    }
}

pub fn set_rumble(user_index: u32, effect: RumbleEffect) -> Result<()> {
    unsafe {
        let vibration = XINPUT_VIBRATION {
            wLeftMotorSpeed: (effect.left_motor.clamp(0.0, 1.0) * 65535.0) as u16,
            wRightMotorSpeed: (effect.right_motor.clamp(0.0, 1.0) * 65535.0) as u16,
        };

        let result = XInputSetState(user_index, &vibration);

        if result != 0 {
            return Err(anyhow::anyhow!("Failed to set rumble: {}", result));
        }

        // If duration is specified, stop rumble after duration
        if effect.duration_ms > 0 {
            let handle = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(effect.duration_ms as u64));
                let _ = stop_rumble(user_index);
            });

            let mut timers = RUMBLE_TIMERS.lock().unwrap();
            if let Some(old_handle) = timers.insert(user_index, handle) {
                let _ = old_handle.join();
            }
        }

        Ok(())
    }
}

pub fn stop_rumble(user_index: u32) -> Result<()> {
    unsafe {
        let vibration = XINPUT_VIBRATION {
            wLeftMotorSpeed: 0,
            wRightMotorSpeed: 0,
        };

        let result = XInputSetState(user_index, &vibration);

        if result != 0 {
            return Err(anyhow::anyhow!("Failed to stop rumble: {}", result));
        }

        Ok(())
    }
}

// Tauri command wrappers
#[tauri::command]
pub fn get_controllers_command() -> Vec<ControllerInfo> {
    get_controllers()
}

#[tauri::command]
pub fn get_controller_state_command(user_index: u32) -> Option<ControllerStateInfo> {
    get_controller_state(user_index).map(|s| s.into())
}

#[tauri::command]
pub fn set_rumble_command(user_index: u32, effect: RumbleEffectInfo) -> Result<(), String> {
    let rumble = RumbleEffect {
        left_motor: effect.left_motor,
        right_motor: effect.right_motor,
        left_trigger: effect.left_trigger,
        right_trigger: effect.right_trigger,
        duration_ms: effect.duration_ms,
    };
    set_rumble(user_index, rumble).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_battery_command(user_index: u32) -> Option<u8> {
    get_battery_level(user_index)
}

#[tauri::command]
pub fn stop_rumble_command(user_index: u32) -> Result<(), String> {
    stop_rumble(user_index).map_err(|e| e.to_string())
}

impl From<Controller> for ControllerInfo {
    fn from(c: Controller) -> Self {
        ControllerInfo {
            id: c.id,
            name: c.name,
            controller_type: c.controller_type,
            connected: c.connected,
            battery_level: c.battery_level,
        }
    }
}

impl From<ControllerState> for ControllerStateInfo {
    fn from(s: ControllerState) -> Self {
        ControllerStateInfo {
            buttons: s.buttons,
            left_stick_x: s.left_stick_x,
            left_stick_y: s.left_stick_y,
            right_stick_x: s.right_stick_x,
            right_stick_y: s.right_stick_y,
            left_trigger: s.left_trigger,
            right_trigger: s.right_trigger,
            dpad_up: s.dpad_up,
            dpad_down: s.dpad_down,
            dpad_left: s.dpad_left,
            dpad_right: s.dpad_right,
        }
    }
}