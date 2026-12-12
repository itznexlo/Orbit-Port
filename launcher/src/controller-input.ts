// Controller Input Manager - Handles all gamepad/controller input abstraction
// Supports XInput (Xbox), DirectInput (generic), Steam Deck, Nintendo Switch Pro

export interface ControllerButtonState {
  pressed: boolean;
  touched: boolean;
  value: number; // 0-1 for triggers, 0/1 for buttons
}

export interface ControllerStickState {
  x: number; // -1 to 1
  y: number; // -1 to 1 (inverted: up is negative)
}

export interface ControllerState {
  connected: boolean;
  buttons: {
    a: ControllerButtonState;
    b: ControllerButtonState;
    x: ControllerButtonState;
    y: ControllerButtonState;
    lb: ControllerButtonState;
    rb: ControllerButtonState;
    lt: ControllerButtonState;
    rt: ControllerButtonState;
    back: ControllerButtonState;
    start: ControllerButtonState;
    ls: ControllerButtonState;
    rs: ControllerButtonState;
    dpad_up: ControllerButtonState;
    dpad_down: ControllerButtonState;
    dpad_left: ControllerButtonState;
    dpad_right: ControllerButtonState;
    guide: ControllerButtonState;
  };
  left_stick: ControllerStickState;
  right_stick: ControllerStickState;
  timestamp: number;
}

export interface ControllerInfo {
  id: number;
  name: string;
  type: 'xinput' | 'directinput' | 'steamdeck' | 'switchpro' | 'unknown';
  connected: boolean;
  batteryLevel?: number; // 0-100
}

export interface RumbleEffect {
  leftMotor: number; // 0-1
  rightMotor: number; // 0-1
  leftTrigger?: number; // 0-1 (for impulse triggers)
  rightTrigger?: number; // 0-1
  durationMs: number;
}

type ControllerStateCallback = (state: ControllerState) => void;
type ControllerConnectionCallback = (controller: ControllerInfo, connected: boolean) => void;

// High-level action callback for navigation
export type ControllerActionCallback = (action: ControllerAction) => void;
export type ControllerAction =
  | 'up' | 'down' | 'left' | 'right'
  | 'select' | 'back' | 'menu'
  | 'triggerLeft' | 'triggerRight'
  | keyof ControllerState['buttons'];

const DEADZONE = 0.15;
const TRIGGER_DEADZONE = 0.05;
const POLL_INTERVAL = 16; // ~60fps

interface TauriControllerInfo {
  id: number;
  name: string;
  controller_type: string;
  connected: boolean;
  battery_level?: number;
}

interface TauriControllerState {
  buttons: number;
  left_stick_x: number;
  left_stick_y: number;
  right_stick_x: number;
  right_stick_y: number;
  left_trigger: number;
  right_trigger: number;
  dpad_up: boolean;
  dpad_down: boolean;
  dpad_left: boolean;
  dpad_right: boolean;
}

interface TauriRumbleEffect {
  left_motor: number;
  right_motor: number;
  left_trigger: number;
  right_trigger: number;
  duration_ms: number;
}

// XInput button mappings
const XINPUT_BUTTONS = {
  A: 0x1000,
  B: 0x2000,
  X: 0x4000,
  Y: 0x8000,
  LB: 0x0100,
  RB: 0x0200,
  BACK: 0x0010,
  START: 0x0008,
  LS: 0x0040,
  RS: 0x0080,
  DPAD_UP: 0x0001,
  DPAD_DOWN: 0x0002,
  DPAD_LEFT: 0x0004,
  DPAD_RIGHT: 0x0008,
  GUIDE: 0x0400,
} as const;

export class InputManager {
  private static instance: InputManager;
  private controllers: Map<number, ControllerInfo> = new Map();
  private states: Map<number, ControllerState> = new Map();
  private previousStates: Map<number, ControllerState> = new Map();
  private stateCallbacks: Set<ControllerStateCallback> = new Set();
  private connectionCallbacks: Set<ControllerConnectionCallback> = new Set();
  private actionCallbacks: Set<ControllerActionCallback> = new Set();
  private pollingInterval: number | null = null;
  private isPolling = false;
  private activeControllerId: number = 0;
  private buttonPressCallbacks: Map<string, Set<() => void>> = new Map();
  private buttonReleaseCallbacks: Map<string, Set<() => void>> = new Map();

  // Public callback for high-level actions
  onAction: ControllerActionCallback | null = null;

  private constructor() {
    this.initialize();
  }

  static getInstance(): InputManager {
    if (!InputManager.instance) {
      InputManager.instance = new InputManager();
    }
    return InputManager.instance;
  }

  private async initialize(): Promise<void> {
    await this.refreshControllers();
    this.startPolling();

    // Listen for controller connection changes
    window.addEventListener('focus', () => this.refreshControllers());
    window.addEventListener('blur', () => this.stopPolling());
  }

  async refreshControllers(): Promise<ControllerInfo[]> {
    try {
      const result = await (window as any).__TAURI__.invoke('get_controllers_command');
      const controllers: TauriControllerInfo[] = result || [];

      this.controllers.clear();
      for (const c of controllers) {
        const info: ControllerInfo = {
          id: c.id,
          name: c.name,
          type: c.controller_type as ControllerInfo['type'],
          connected: c.connected,
          batteryLevel: c.battery_level,
        };
        this.controllers.set(c.id, info);

        if (c.connected && this.activeControllerId === 0) {
          this.activeControllerId = c.id;
        }
      }

      return Array.from(this.controllers.values());
    } catch (error) {
      console.error('Failed to get controllers:', error);
      return [];
    }
  }

  getControllers(): ControllerInfo[] {
    return Array.from(this.controllers.values());
  }

  getActiveController(): ControllerInfo | null {
    return this.controllers.get(this.activeControllerId) || null;
  }

  setActiveController(id: number): void {
    if (this.controllers.has(id)) {
      this.activeControllerId = id;
    }
  }

  getControllerState(id?: number): ControllerState | null {
    const controllerId = id ?? this.activeControllerId;
    return this.states.get(controllerId) || null;
  }

  public startPolling(): void {
    if (this.isPolling) return;
    this.isPolling = true;

    this.pollingInterval = window.setInterval(() => this.pollControllers(), POLL_INTERVAL);
  }

  public stopPolling(): void {
    if (this.pollingInterval !== null) {
      clearInterval(this.pollingInterval);
      this.pollingInterval = null;
    }
    this.isPolling = false;
  }

  private async pollControllers(): Promise<void> {
    for (const [id, controller] of this.controllers) {
      if (!controller.connected) continue;

      try {
        const result = await (window as any).__TAURI__.invoke('get_controller_state_command', {
          user_index: id,
        });

        if (result) {
          const state = this.parseControllerState(id, result as TauriControllerState);
          this.previousStates.set(id, this.states.get(id) || this.createEmptyState(id));
          this.states.set(id, state);
          this.notifyStateChange(state);
        } else {
          // Controller disconnected
          if (controller.connected) {
            controller.connected = false;
            this.notifyConnectionChange(controller, false);
          }
        }
      } catch (error) {
        console.error(`Failed to poll controller ${id}:`, error);
      }
    }
  }

  private parseControllerState(id: number, raw: TauriControllerState): ControllerState {
    const buttons = raw.buttons;

    const createButtonState = (pressed: boolean, value: number = pressed ? 1 : 0): ControllerButtonState => ({
      pressed,
      touched: pressed,
      value,
    });

    const normalizeStick = (value: number): number => {
      const normalized = value / 32767;
      return Math.abs(normalized) < DEADZONE ? 0 : normalized;
    };

    const normalizeTrigger = (value: number): number => {
      const normalized = value / 255;
      return normalized < TRIGGER_DEADZONE ? 0 : normalized;
    };

    return {
      connected: true,
      buttons: {
        a: createButtonState((buttons & XINPUT_BUTTONS.A) !== 0),
        b: createButtonState((buttons & XINPUT_BUTTONS.B) !== 0),
        x: createButtonState((buttons & XINPUT_BUTTONS.X) !== 0),
        y: createButtonState((buttons & XINPUT_BUTTONS.Y) !== 0),
        lb: createButtonState((buttons & XINPUT_BUTTONS.LB) !== 0),
        rb: createButtonState((buttons & XINPUT_BUTTONS.RB) !== 0),
        lt: createButtonState(raw.left_trigger > 30, normalizeTrigger(raw.left_trigger)),
        rt: createButtonState(raw.right_trigger > 30, normalizeTrigger(raw.right_trigger)),
        back: createButtonState((buttons & XINPUT_BUTTONS.BACK) !== 0),
        start: createButtonState((buttons & XINPUT_BUTTONS.START) !== 0),
        ls: createButtonState((buttons & XINPUT_BUTTONS.LS) !== 0),
        rs: createButtonState((buttons & XINPUT_BUTTONS.RS) !== 0),
        dpad_up: createButtonState(raw.dpad_up),
        dpad_down: createButtonState(raw.dpad_down),
        dpad_left: createButtonState(raw.dpad_left),
        dpad_right: createButtonState(raw.dpad_right),
        guide: createButtonState((buttons & XINPUT_BUTTONS.GUIDE) !== 0),
      },
      left_stick: {
        x: normalizeStick(raw.left_stick_x),
        y: -normalizeStick(raw.left_stick_y), // Invert Y
      },
      right_stick: {
        x: normalizeStick(raw.right_stick_x),
        y: -normalizeStick(raw.right_stick_y), // Invert Y
      },
      timestamp: Date.now(),
    };
  }

  private createEmptyState(id: number): ControllerState {
    const emptyButton: ControllerButtonState = { pressed: false, touched: false, value: 0 };
    const emptyStick: ControllerStickState = { x: 0, y: 0 };

    return {
      connected: false,
      buttons: {
        a: emptyButton, b: emptyButton, x: emptyButton, y: emptyButton,
        lb: emptyButton, rb: emptyButton, lt: emptyButton, rt: emptyButton,
        back: emptyButton, start: emptyButton, ls: emptyButton, rs: emptyButton,
        dpad_up: emptyButton, dpad_down: emptyButton, dpad_left: emptyButton, dpad_right: emptyButton,
        guide: emptyButton,
      },
      left_stick: emptyStick,
      right_stick: emptyStick,
      timestamp: 0,
    };
  }

  private notifyStateChange(state: ControllerState): void {
    for (const callback of this.stateCallbacks) {
      try {
        callback(state);
      } catch (error) {
        console.error('State callback error:', error);
      }
    }
    this.checkButtonEvents(state);
  }

  private notifyConnectionChange(controller: ControllerInfo, connected: boolean): void {
    for (const callback of this.connectionCallbacks) {
      try {
        callback(controller, connected);
      } catch (error) {
        console.error('Connection callback error:', error);
      }
    }
  }

  private checkButtonEvents(state: ControllerState): void {
    const prevState = this.previousStates.get(this.activeControllerId);
    if (!prevState) return;

    const buttonNames: (keyof ControllerState['buttons'])[] = [
      'a', 'b', 'x', 'y', 'lb', 'rb', 'lt', 'rt',
      'back', 'start', 'ls', 'rs',
      'dpad_up', 'dpad_down', 'dpad_left', 'dpad_right', 'guide'
    ];

    for (const btn of buttonNames) {
      const prev = prevState.buttons[btn];
      const curr = state.buttons[btn];

      if (!prev.pressed && curr.pressed) {
        this.triggerButtonPress(btn);
        this.triggerAction(btn);
      } else if (prev.pressed && !curr.pressed) {
        this.triggerButtonRelease(btn);
      }
    }

    // Check stick for navigation
    const prevStick = prevState.left_stick;
    const currStick = state.left_stick;
    if (Math.abs(currStick.y - prevStick.y) > DEADZONE) {
      this.triggerAction(currStick.y < 0 ? 'up' : 'down');
    }
    if (Math.abs(currStick.x - prevStick.x) > DEADZONE) {
      this.triggerAction(currStick.x < 0 ? 'left' : 'right');
    }

    // Check triggers
    const prevLt = prevState.buttons.lt.value;
    const currLt = state.buttons.lt.value;
    if (prevLt < TRIGGER_DEADZONE && currLt >= TRIGGER_DEADZONE) {
      this.triggerAction('triggerLeft');
    }
    const prevRt = prevState.buttons.rt.value;
    const currRt = state.buttons.rt.value;
    if (prevRt < TRIGGER_DEADZONE && currRt >= TRIGGER_DEADZONE) {
      this.triggerAction('triggerRight');
    }
  }

  private triggerAction(button: string): void {
    let action: ControllerAction | null = null;

    switch (button) {
      case 'dpad_up':
      case 'up':
        action = 'up';
        break;
      case 'dpad_down':
      case 'down':
        action = 'down';
        break;
      case 'dpad_left':
      case 'left':
        action = 'left';
        break;
      case 'dpad_right':
      case 'right':
        action = 'right';
        break;
      case 'a':
        action = 'select';
        break;
      case 'b':
      case 'back':
        action = 'back';
        break;
      case 'start':
        action = 'menu';
        break;
      case 'triggerLeft':
      case 'triggerRight':
        action = button;
        break;
    }

    if (action && this.onAction) {
      try {
        this.onAction(action);
      } catch (e) {
        console.error('Action callback error:', e);
      }
    }
  }

  private triggerButtonPress(button: string): void {
    const callbacks = this.buttonPressCallbacks.get(button);
    if (callbacks) {
      for (const cb of callbacks) {
        try { cb(); } catch (e) { console.error('Button press callback error:', e); }
      }
    }
  }

  private triggerButtonRelease(button: string): void {
    const callbacks = this.buttonReleaseCallbacks.get(button);
    if (callbacks) {
      for (const cb of callbacks) {
        try { cb(); } catch (e) { console.error('Button release callback error:', e); }
      }
    }
  }

  // Public API for subscribing to button events
  onButtonPress(button: string, callback: () => void): () => void {
    if (!this.buttonPressCallbacks.has(button)) {
      this.buttonPressCallbacks.set(button, new Set());
    }
    this.buttonPressCallbacks.get(button)!.add(callback);
    return () => this.buttonPressCallbacks.get(button)?.delete(callback);
  }

  onButtonRelease(button: string, callback: () => void): () => void {
    if (!this.buttonReleaseCallbacks.has(button)) {
      this.buttonReleaseCallbacks.set(button, new Set());
    }
    this.buttonReleaseCallbacks.get(button)!.add(callback);
    return () => this.buttonReleaseCallbacks.get(button)?.delete(callback);
  }

  // Subscribe to state changes
  onStateChange(callback: ControllerStateCallback): () => void {
    this.stateCallbacks.add(callback);
    return () => this.stateCallbacks.delete(callback);
  }

  // Subscribe to connection changes
  onConnectionChange(callback: ControllerConnectionCallback): () => void {
    this.connectionCallbacks.add(callback);
    return () => this.connectionCallbacks.delete(callback);
  }

  // Rumble/vibration
  async rumble(effect: RumbleEffect): Promise<void> {
    try {
      await (window as any).__TAURI__.invoke('set_rumble_command', {
        user_index: this.activeControllerId,
        effect: {
          left_motor: effect.leftMotor,
          right_motor: effect.rightMotor,
          left_trigger: effect.leftTrigger || 0,
          right_trigger: effect.rightTrigger || 0,
          duration_ms: effect.durationMs,
        } as TauriRumbleEffect,
      });
    } catch (error) {
      console.error('Rumble failed:', error);
    }
  }

  async stopRumble(): Promise<void> {
    try {
      await (window as any).__TAURI__.invoke('stop_rumble_command', {
        user_index: this.activeControllerId,
      });
    } catch (error) {
      console.error('Stop rumble failed:', error);
    }
  }

  async getBatteryLevel(): Promise<number | null> {
    try {
      const result = await (window as any).__TAURI__.invoke('get_battery_command', {
        user_index: this.activeControllerId,
      });
      return result as number | null;
    } catch {
      return null;
    }
  }

  // Check if a button was just pressed (edge detection)
  wasPressed(button: keyof ControllerState['buttons']): boolean {
    const state = this.getControllerState();
    const prev = this.previousStates.get(this.activeControllerId);
    if (!state || !prev) return false;
    return !prev.buttons[button].pressed && state.buttons[button].pressed;
  }

  // Check if a button is currently held
  isPressed(button: keyof ControllerState['buttons']): boolean {
    const state = this.getControllerState();
    return state?.buttons[button].pressed ?? false;
  }

  // Check if a button was just released
  wasReleased(button: keyof ControllerState['buttons']): boolean {
    const state = this.getControllerState();
    const prev = this.previousStates.get(this.activeControllerId);
    if (!state || !prev) return false;
    return prev.buttons[button].pressed && !state.buttons[button].pressed;
  }

  // Get stick direction as normalized vector
  getLeftStick(): ControllerStickState {
    return this.getControllerState()?.left_stick || { x: 0, y: 0 };
  }

  getRightStick(): ControllerStickState {
    return this.getControllerState()?.right_stick || { x: 0, y: 0 };
  }

  // Get trigger values
  getLeftTrigger(): number {
    return this.getControllerState()?.buttons.lt.value ?? 0;
  }

  getRightTrigger(): number {
    return this.getControllerState()?.buttons.rt.value ?? 0;
  }

  // Navigation helpers
  getNavigationDirection(): { x: number; y: number } {
    const state = this.getControllerState();
    if (!state) return { x: 0, y: 0 };

    // Prioritize DPad over stick for navigation
    if (state.buttons.dpad_up.pressed) return { x: 0, y: -1 };
    if (state.buttons.dpad_down.pressed) return { x: 0, y: 1 };
    if (state.buttons.dpad_left.pressed) return { x: -1, y: 0 };
    if (state.buttons.dpad_right.pressed) return { x: 1, y: 0 };

    // Fall back to left stick
    const stick = state.left_stick;
    if (Math.abs(stick.x) > DEADZONE || Math.abs(stick.y) > DEADZONE) {
      return { x: stick.x, y: stick.y };
    }

    return { x: 0, y: 0 };
  }

  // Destroy/cleanup
  destroy(): void {
    this.stopPolling();
    this.stateCallbacks.clear();
    this.connectionCallbacks.clear();
    this.buttonPressCallbacks.clear();
    this.buttonReleaseCallbacks.clear();
    this.controllers.clear();
    this.states.clear();
    this.previousStates.clear();
  }
}

// Export singleton instance getter
export const inputManager = InputManager.getInstance();

// Convenience functions
export function getInputManager(): InputManager {
  return InputManager.getInstance();
}

// Type aliases for external use
export type ControllerInput = InputManager;