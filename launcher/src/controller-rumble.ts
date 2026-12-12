// Controller Rumble/Haptics Manager - Rumble patterns and haptic feedback
// Supports standard rumble (left/right motors), impulse triggers, and Steam Deck HD haptics

import { inputManager, RumbleEffect } from './controller-input';

export interface RumblePattern {
  name: string;
  effects: RumbleStep[];
  loop?: boolean;
  loopCount?: number;
}

export interface RumbleStep {
  effect: RumbleEffect;
  delayMs?: number; // Delay before this step
}

export interface HapticWaveform {
  // For Steam Deck HD haptics / advanced controllers
  frequency: number; // Hz
  amplitude: number; // 0-1
  durationMs: number;
  attackMs?: number;
  decayMs?: number;
}

export type RumblePreset =
  | 'light'       // Light tap
  | 'medium'      // Medium bump
  | 'heavy'       // Strong impact
  | 'success'     // Success confirmation
  | 'error'       // Error/denied
  | 'warning'     // Warning
  | 'selection'   // Menu selection
  | 'navigation'  // Focus navigation
  | 'scroll'      // Scrolling
  | 'slider'      // Slider change
  | 'toggle'      // Toggle switch
  | 'buttonDown'  // Button press down
  | 'buttonUp'    // Button release
  | 'trigger'     // Trigger pull
  | 'impact'      // Impact/collision
  | 'explosion'   // Explosion
  | 'heartbeat'   // Heartbeat pattern
  | 'engine'      // Engine vibration
  | 'texture'     // Texture scrolling
  | 'custom';

const RUMBLE_PRESETS: Record<RumblePreset, RumblePattern> = {
  light: {
    name: 'Light Tap',
    effects: [
      { effect: { leftMotor: 0.2, rightMotor: 0.1, durationMs: 50 } },
    ],
  },
  medium: {
    name: 'Medium Bump',
    effects: [
      { effect: { leftMotor: 0.4, rightMotor: 0.3, durationMs: 80 } },
    ],
  },
  heavy: {
    name: 'Heavy Impact',
    effects: [
      { effect: { leftMotor: 0.8, rightMotor: 1.0, durationMs: 120 } },
      { effect: { leftMotor: 0.4, rightMotor: 0.5, durationMs: 60 }, delayMs: 40 },
    ],
  },
  success: {
    name: 'Success',
    effects: [
      { effect: { leftMotor: 0.3, rightMotor: 0.2, durationMs: 60 } },
      { effect: { leftMotor: 0.5, rightMotor: 0.3, durationMs: 80 }, delayMs: 40 },
      { effect: { leftMotor: 0.2, rightMotor: 0.1, durationMs: 50 }, delayMs: 40 },
    ],
  },
  error: {
    name: 'Error',
    effects: [
      { effect: { leftMotor: 1.0, rightMotor: 1.0, durationMs: 100 } },
      { effect: { leftMotor: 0.8, rightMotor: 0.8, durationMs: 80 }, delayMs: 60 },
      { effect: { leftMotor: 0.6, rightMotor: 0.6, durationMs: 60 }, delayMs: 60 },
    ],
  },
  warning: {
    name: 'Warning',
    effects: [
      { effect: { leftMotor: 0.6, rightMotor: 0.4, durationMs: 100 } },
      { effect: { leftMotor: 0.3, rightMotor: 0.2, durationMs: 80 }, delayMs: 80 },
    ],
  },
  selection: {
    name: 'Selection',
    effects: [
      { effect: { leftMotor: 0.15, rightMotor: 0.1, durationMs: 30 } },
    ],
  },
  navigation: {
    name: 'Navigation',
    effects: [
      { effect: { leftMotor: 0.1, rightMotor: 0.05, durationMs: 20 } },
    ],
  },
  scroll: {
    name: 'Scroll',
    effects: [
      { effect: { leftMotor: 0.08, rightMotor: 0.05, durationMs: 15 } },
    ],
  },
  slider: {
    name: 'Slider',
    effects: [
      { effect: { leftMotor: 0.12, rightMotor: 0.08, durationMs: 25 } },
    ],
  },
  toggle: {
    name: 'Toggle',
    effects: [
      { effect: { leftMotor: 0.25, rightMotor: 0.15, durationMs: 40 } },
      { effect: { leftMotor: 0.1, rightMotor: 0.05, durationMs: 20 }, delayMs: 30 },
    ],
  },
  buttonDown: {
    name: 'Button Down',
    effects: [
      { effect: { leftMotor: 0.2, rightMotor: 0.15, durationMs: 30 } },
    ],
  },
  buttonUp: {
    name: 'Button Up',
    effects: [
      { effect: { leftMotor: 0.1, rightMotor: 0.05, durationMs: 20 } },
    ],
  },
  trigger: {
    name: 'Trigger',
    effects: [
      { effect: { leftMotor: 0.1, rightMotor: 0.1, leftTrigger: 0.5, rightTrigger: 0.5, durationMs: 50 } },
    ],
  },
  impact: {
    name: 'Impact',
    effects: [
      { effect: { leftMotor: 0.9, rightMotor: 1.0, durationMs: 80 } },
      { effect: { leftMotor: 0.5, rightMotor: 0.6, durationMs: 50 }, delayMs: 30 },
      { effect: { leftMotor: 0.2, rightMotor: 0.3, durationMs: 30 }, delayMs: 20 },
    ],
  },
  explosion: {
    name: 'Explosion',
    effects: [
      { effect: { leftMotor: 1.0, rightMotor: 1.0, durationMs: 200 } },
      { effect: { leftMotor: 0.8, rightMotor: 0.9, durationMs: 150 }, delayMs: 50 },
      { effect: { leftMotor: 0.5, rightMotor: 0.6, durationMs: 100 }, delayMs: 50 },
      { effect: { leftMotor: 0.3, rightMotor: 0.4, durationMs: 80 }, delayMs: 40 },
    ],
  },
  heartbeat: {
    name: 'Heartbeat',
    effects: [
      { effect: { leftMotor: 0.6, rightMotor: 0.4, durationMs: 80 } },
      { effect: { leftMotor: 0.2, rightMotor: 0.1, durationMs: 30 }, delayMs: 100 },
      { effect: { leftMotor: 0.6, rightMotor: 0.4, durationMs: 80 }, delayMs: 200 },
      { effect: { leftMotor: 0.2, rightMotor: 0.1, durationMs: 30 }, delayMs: 500 },
    ],
    loop: true,
    loopCount: 4,
  },
  engine: {
    name: 'Engine',
    effects: [
      { effect: { leftMotor: 0.4, rightMotor: 0.5, durationMs: 1000 } },
    ],
    loop: true,
  },
  texture: {
    name: 'Texture',
    effects: [
      { effect: { leftMotor: 0.15, rightMotor: 0.1, durationMs: 50 } },
      { effect: { leftMotor: 0.1, rightMotor: 0.15, durationMs: 50 }, delayMs: 60 },
    ],
    loop: true,
  },
  custom: {
    name: 'Custom',
    effects: [],
  },
};

interface PlayingPattern {
  pattern: RumblePattern;
  currentStep: number;
  loopCount: number;
  timeoutId: number | null;
  resolve: () => void;
  reject: (error: Error) => void;
}

class RumbleManager {
  private static instance: RumbleManager;
  private patterns: Map<string, RumblePattern> = new Map();
  private playingPatterns: Map<string, PlayingPattern> = new Map();
  private globalIntensity = 1.0; // 0-1 global multiplier
  private enabled = true;
  private controllerType: 'xinput' | 'steamdeck' | 'dualsense' | 'unknown' = 'unknown';

  private constructor() {
    // Register built-in presets
    for (const [key, pattern] of Object.entries(RUMBLE_PRESETS)) {
      this.patterns.set(key, pattern);
    }

    // Detect controller type
    this.detectControllerType();
  }

  static getInstance(): RumbleManager {
    if (!RumbleManager.instance) {
      RumbleManager.instance = new RumbleManager();
    }
    return RumbleManager.instance;
  }

  private async detectControllerType(): Promise<void> {
    const controllers = inputManager.getControllers();
    const active = inputManager.getActiveController();

    if (active) {
      switch (active.type) {
        case 'steamdeck':
          this.controllerType = 'steamdeck';
          break;
        case 'xinput':
          // Could be Xbox, DualSense, or generic XInput
          this.controllerType = 'xinput';
          break;
        default:
          this.controllerType = 'unknown';
      }
    }
  }

  // Register a custom pattern
  registerPattern(id: string, pattern: RumblePattern): void {
    this.patterns.set(id, pattern);
  }

  // Get a pattern by ID
  getPattern(id: string): RumblePattern | undefined {
    return this.patterns.get(id);
  }

  // Play a preset pattern
  async playPreset(preset: RumblePreset): Promise<void> {
    const pattern = RUMBLE_PRESETS[preset];
    if (!pattern) {
      console.warn(`Rumble preset "${preset}" not found`);
      return;
    }
    return this.playPattern(pattern);
  }

  // Play a custom pattern by ID
  async playPatternById(id: string): Promise<void> {
    const pattern = this.patterns.get(id);
    if (!pattern) {
      console.warn(`Rumble pattern "${id}" not found`);
      return;
    }
    return this.playPattern(pattern);
  }

  // Play a pattern
  async playPattern(pattern: RumblePattern): Promise<void> {
    if (!this.enabled) return;

    return new Promise((resolve, reject) => {
      const playId = `pattern-${Date.now()}-${Math.random().toString(36).slice(2)}`;

      const playing: PlayingPattern = {
        pattern,
        currentStep: 0,
        loopCount: 0,
        timeoutId: null,
        resolve,
        reject,
      };

      this.playingPatterns.set(playId, playing);
      this.playNextStep(playId, playing);
    });
  }

  private async playNextStep(playId: string, playing: PlayingPattern): Promise<void> {
    const { pattern, currentStep, loopCount } = playing;
    const step = pattern.effects[currentStep];

    if (!step) {
      // Pattern finished
      if (pattern.loop && (pattern.loopCount === undefined || loopCount < (pattern.loopCount || 1))) {
        // Loop
        playing.currentStep = 0;
        playing.loopCount++;
        this.playNextStep(playId, playing);
      } else {
        // Done
        this.playingPatterns.delete(playId);
        playing.resolve();
      }
      return;
    }

    // Apply global intensity
    const effect: RumbleEffect = {
      leftMotor: step.effect.leftMotor * this.globalIntensity,
      rightMotor: step.effect.rightMotor * this.globalIntensity,
      leftTrigger: step.effect.leftTrigger ? step.effect.leftTrigger * this.globalIntensity : undefined,
      rightTrigger: step.effect.rightTrigger ? step.effect.rightTrigger * this.globalIntensity : undefined,
      durationMs: step.effect.durationMs,
    };

    try {
      await inputManager.rumble(effect);
    } catch (error) {
      this.playingPatterns.delete(playId);
      playing.reject(error as Error);
      return;
    }

    // Schedule next step
    const delay = step.delayMs || 0;
    playing.timeoutId = window.setTimeout(() => {
      playing.currentStep++;
      this.playNextStep(playId, playing);
    }, effect.durationMs + delay);
  }

  // Stop all rumble
  async stopAll(): Promise<void> {
    for (const [id, playing] of this.playingPatterns) {
      if (playing.timeoutId) {
        clearTimeout(playing.timeoutId);
      }
      playing.reject(new Error('Stopped'));
    }
    this.playingPatterns.clear();
    await inputManager.stopRumble();
  }

  // Stop a specific pattern
  async stopPattern(playId: string): Promise<void> {
    const playing = this.playingPatterns.get(playId);
    if (playing) {
      if (playing.timeoutId) {
        clearTimeout(playing.timeoutId);
      }
      playing.reject(new Error('Stopped'));
      this.playingPatterns.delete(playId);

      // If no more patterns playing, stop rumble
      if (this.playingPatterns.size === 0) {
        await inputManager.stopRumble();
      }
    }
  }

  // Play a single effect directly
  async playEffect(effect: RumbleEffect): Promise<void> {
    if (!this.enabled) return;

    const adjustedEffect: RumbleEffect = {
      leftMotor: effect.leftMotor * this.globalIntensity,
      rightMotor: effect.rightMotor * this.globalIntensity,
      leftTrigger: effect.leftTrigger ? effect.leftTrigger * this.globalIntensity : undefined,
      rightTrigger: effect.rightTrigger ? effect.rightTrigger * this.globalIntensity : undefined,
      durationMs: effect.durationMs,
    };

    await inputManager.rumble(adjustedEffect);
  }

  // Steam Deck HD Haptics - play waveform
  async playWaveform(waveform: HapticWaveform): Promise<void> {
    if (this.controllerType !== 'steamdeck') {
      // Fallback to regular rumble for non-Steam Deck controllers
      const effect: RumbleEffect = {
        leftMotor: waveform.amplitude * 0.5,
        rightMotor: waveform.amplitude * 0.5,
        durationMs: waveform.durationMs,
      };
      return this.playEffect(effect);
    }

    // For Steam Deck, we would use the advanced haptics API
    // This is a placeholder for the actual Steam Deck haptics implementation
    console.log('Playing HD haptic waveform:', waveform);

    // Simulate with regular rumble for now
    const effect: RumbleEffect = {
      leftMotor: waveform.amplitude * 0.6,
      rightMotor: waveform.amplitude * 0.4,
      durationMs: waveform.durationMs,
    };
    return this.playEffect(effect);
  }

  // Play multiple waveforms in sequence (for complex haptics)
  async playWaveforms(waveforms: HapticWaveform[]): Promise<void> {
    for (const waveform of waveforms) {
      await this.playWaveform(waveform);
      if (waveform.attackMs) {
        await new Promise(r => setTimeout(r, waveform.attackMs!));
      }
    }
  }

  // Set global intensity (0-1)
  setGlobalIntensity(intensity: number): void {
    this.globalIntensity = Math.max(0, Math.min(1, intensity));
  }

  // Get global intensity
  getGlobalIntensity(): number {
    return this.globalIntensity;
  }

  // Enable/disable rumble globally
  setEnabled(enabled: boolean): void {
    this.enabled = enabled;
    if (!enabled) {
      this.stopAll();
    }
  }

  // Check if enabled
  isEnabled(): boolean {
    return this.enabled;
  }

  // Get controller type
  getControllerType(): string {
    return this.controllerType;
  }

  // Convenience methods for common UI interactions
  async onFocusChange(): Promise<void> {
    await this.playPreset('navigation');
  }

  async onSelection(): Promise<void> {
    await this.playPreset('selection');
  }

  async onButtonPress(): Promise<void> {
    await this.playPreset('buttonDown');
  }

  async onButtonRelease(): Promise<void> {
    await this.playPreset('buttonUp');
  }

  async onToggle(): Promise<void> {
    await this.playPreset('toggle');
  }

  async onSliderChange(): Promise<void> {
    await this.playPreset('slider');
  }

  async onScroll(): Promise<void> {
    await this.playPreset('scroll');
  }

  async onError(): Promise<void> {
    await this.playPreset('error');
  }

  async onSuccess(): Promise<void> {
    await this.playPreset('success');
  }

  async onWarning(): Promise<void> {
    await this.playPreset('warning');
  }

  // Context-aware rumble based on element type
  async onElementFocus(elementType: string): Promise<void> {
    switch (elementType) {
      case 'button':
      case 'nav-item':
        await this.playPreset('navigation');
        break;
      case 'toggle':
      case 'switch':
        await this.playPreset('toggle');
        break;
      case 'slider':
      case 'range':
        await this.playPreset('slider');
        break;
      case 'tab':
        await this.playPreset('selection');
        break;
      case 'menu-item':
        await this.playPreset('navigation');
        break;
      case 'card':
      case 'panel':
        await this.playPreset('light');
        break;
      default:
        await this.playPreset('light');
    }
  }

  // Cleanup
  destroy(): void {
    this.stopAll();
    this.patterns.clear();
    this.playingPatterns.clear();
  }
}

// Export singleton
export const rumbleManager = RumbleManager.getInstance();

// Convenience function
export function getRumbleManager(): RumbleManager {
  return RumbleManager.getInstance();
}

// Export presets for external use
export { RUMBLE_PRESETS };