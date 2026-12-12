/**
 * AMD Settings Panel
 * FSR 4/3.1/2.2, Anti-Lag+, RSR, Radeon Boost, AFMF 2.0, Chill, SAM
 * RDNA 4 / RX 9070 series optimization
 */

import { invoke } from '@tauri-apps/api/core'
import { listen, type UnlistenFn } from '@tauri-apps/api/event'
import { hardware } from './main'

/* ============================================================================
 * Types
 * ============================================================================ */

export interface AMDSettings {
  // Allow dynamic property access for settings updates
  [key: string]: unknown
  // FSR Settings
  fsrEnabled: boolean
  fsrMode: 'off' | 'quality' | 'balanced' | 'performance' | 'ultra-performance' | 'auto'
  fsrSharpness: number // 0-1
  fsrVersion: 'auto' | '4' | '3.1' | '2.2'

  // Frame Generation
  fgEnabled: boolean
  fgMode: 'off' | '2x' | '3x' | '4x'
  fgGenerator: 'fsr' | 'afmf' | 'xess' | 'dlss'

  // Anti-Lag
  antiLagEnabled: boolean
  antiLagMode: 'off' | 'anti-lag' | 'anti-lag-plus'
  antiLagInGame: boolean

  // Radeon Super Resolution
  rsrEnabled: boolean
  rsrSharpness: number

  // Radeon Boost
  boostEnabled: boolean
  boostResolution: number // percentage 50-100
  boostMinFps: number

  // AFMF 2.0 (AMD Fluid Motion Frames)
  afmfEnabled: boolean
  afmfMode: 'off' | '2x' | '3x' | '4x'
  afmfQuality: 'quality' | 'balanced' | 'performance'
  // GPU Capabilities (read-only, from backend)
  afmf2Supported: boolean
  antiLagPlusSupported: boolean

  // Radeon Chill
  chillEnabled: boolean
  chillMinFps: number
  chillMaxFps: number

  // Smart Access Memory
  samEnabled: boolean
  samSupported: boolean

  // GPU Tuning
  gpuTuningEnabled: boolean
  powerLimit: number // percentage
  tempLimit: number // Celsius
  fanCurve: FanCurvePoint[]

  // Driver
  driverVersion: string
  driverDate: string
}

export interface FanCurvePoint {
  temp: number
  fanSpeed: number
}

export interface RDNAInfo {
  isRdna4: boolean
  rdnaGen: number
  gpuName: string
  vramGB: number
  computeUnits: number
  maxBoostClock: number
  gameClock: number
  fsr4Supported: boolean
  afmf2Supported: boolean
  antiLagPlusSupported: boolean
  samSupported: boolean
}

const DEFAULT_AMD_SETTINGS: AMDSettings = {
  fsrEnabled: true,
  fsrMode: 'auto',
  fsrSharpness: 0.2,
  fsrVersion: 'auto',
  fgEnabled: false,
  fgMode: '2x',
  fgGenerator: 'fsr',
  antiLagEnabled: true,
  antiLagMode: 'anti-lag-plus',
  antiLagInGame: false,
  rsrEnabled: false,
  rsrSharpness: 0.3,
  boostEnabled: false,
  boostResolution: 80,
  boostMinFps: 60,
  afmfEnabled: false,
  afmfMode: '2x',
  afmfQuality: 'balanced',
  afmf2Supported: false,
  antiLagPlusSupported: false,
  chillEnabled: false,
  chillMinFps: 30,
  chillMaxFps: 144,
  samEnabled: true,
  samSupported: false,
  gpuTuningEnabled: false,
  powerLimit: 100,
  tempLimit: 95,
  fanCurve: [
    { temp: 30, fanSpeed: 20 },
    { temp: 50, fanSpeed: 40 },
    { temp: 70, fanSpeed: 70 },
    { temp: 85, fanSpeed: 100 },
  ],
  driverVersion: '',
  driverDate: '',
}

/* ============================================================================
 * AMD Settings Panel Class
 * ============================================================================ */

export class AMDSettingsPanel {
  private element: HTMLElement | null = null
  private settings: AMDSettings = { ...DEFAULT_AMD_SETTINGS }
  private rdnaInfo: RDNAInfo | null = null
  private isOpen = false
  private settingsListener: UnlistenFn | null = null
  private saveDebounce: number | null = null

  // Callbacks for integration
  private onApplySettings: ((settings: AMDSettings) => Promise<void>) | null = null
  private onClose: (() => void) | null = null

  constructor() {
    this.loadSettings()
    this.detectRDNA()
    this.createPanel()
    this.bindEvents()
  }

  private async detectRDNA(): Promise<void> {
    try {
      const info = await invoke<RDNAInfo>('detect_rdna_info')
      this.rdnaInfo = info
      this.updateSettingsForRDNA(info)
    } catch (error) {
      console.warn('RDNA detection failed, using hardware detection:', error)
      this.fallbackRDNADetection()
    }
  }

  private fallbackRDNADetection(): void {
    if (!hardware?.gpu?.length) return

    const primaryGpu = hardware.gpu[0]
    const gpuName = primaryGpu?.name ?? ''
    const gpu = gpuName.toLowerCase()
    let rdnaGen = 0
    let isRdna4 = false

    // Detect RDNA generation from GPU name
    if (/rx\s*9\d{3}|radeon\s*rx\s*9/i.test(gpu)) {
      rdnaGen = 4
      isRdna4 = true
    } else if (/rx\s*7\d{3}|radeon\s*rx\s*7/i.test(gpu)) {
      rdnaGen = 3
    } else if (/rx\s*6\d{3}|radeon\s*rx\s*6/i.test(gpu)) {
      rdnaGen = 2
    } else if (/rx\s*5\d{3}|radeon\s*rx\s*5/i.test(gpu)) {
      rdnaGen = 1
    }

    const vramGB = hardware.vramBytes ? Math.round(hardware.vramBytes / 1024 / 1024 / 1024) : 0

    this.rdnaInfo = {
      isRdna4,
      rdnaGen,
      gpuName,
      vramGB,
      computeUnits: this.estimateComputeUnits(gpu, vramGB),
      maxBoostClock: this.estimateBoostClock(rdnaGen),
      gameClock: this.estimateGameClock(rdnaGen),
      fsr4Supported: isRdna4,
      afmf2Supported: rdnaGen >= 3,
      antiLagPlusSupported: rdnaGen >= 3,
      samSupported: rdnaGen >= 2, // SAM requires RDNA 2 or newer
    }

    if (this.rdnaInfo) this.updateSettingsForRDNA(this.rdnaInfo)
  }

  private estimateComputeUnits(gpu: string, vramGB: number): number {
    if (/xtx|xt/i.test(gpu)) return vramGB >= 16 ? 84 : 72
    if (/xl|pro/i.test(gpu)) return vramGB >= 12 ? 60 : 48
    return vramGB >= 16 ? 72 : vramGB >= 12 ? 60 : 40
  }

  private estimateBoostClock(gen: number): number {
    switch (gen) {
      case 4: return 3100
      case 3: return 2600
      case 2: return 2400
      default: return 2000
    }
  }

  private estimateGameClock(gen: number): number {
    switch (gen) {
      case 4: return 2400
      case 3: return 2100
      case 2: return 1900
      default: return 1600
    }
  }

  private updateSettingsForRDNA(info: RDNAInfo): void {
    // Sync GPU capabilities to settings
    this.settings.afmf2Supported = info.afmf2Supported
    this.settings.antiLagPlusSupported = info.antiLagPlusSupported
    this.settings.samSupported = info.samSupported

    if (info.isRdna4) {
      this.settings.fsrVersion = '4'
      this.settings.fsrMode = 'quality'
      this.settings.antiLagMode = 'anti-lag-plus'
    } else if (info.rdnaGen >= 3) {
      this.settings.fsrVersion = '3.1'
      this.settings.fsrMode = 'quality'
      this.settings.antiLagMode = 'anti-lag-plus'
    } else if (info.rdnaGen === 2) {
      this.settings.fsrVersion = '2.2'
      this.settings.fsrMode = 'balanced'
      this.settings.antiLagMode = 'anti-lag'
    }
    this.render()
  }

  private createPanel(): void {
    this.element = document.createElement('div')
    this.element.id = 'amd-settings-panel'
    this.element.className = 'amd-panel hidden'
    this.element.innerHTML = this.getPanelHTML()
    document.body.appendChild(this.element)
  }

  private getPanelHTML(): string {
    const rdna = this.rdnaInfo
    const gpuName = rdna?.gpuName ?? 'AMD GPU'
    const rdnaGen = rdna?.rdnaGen ?? 0
    const isRdna4 = rdna?.isRdna4 ?? false
    const vramGB = rdna?.vramGB ?? 0

    return `
      <div class="amd-panel-backdrop" data-action="close"></div>
      <div class="amd-panel-container">
        <div class="amd-panel-header">
          <div class="amd-panel-title">
            <span class="amd-badge">${isRdna4 ? 'RDNA 4' : `RDNA ${rdnaGen || '?'}`}</span>
            <h2>AMD Performance Settings</h2>
            <span class="gpu-name">${gpuName}${vramGB ? ` · ${vramGB}GB VRAM` : ''}</span>
          </div>
          <div class="amd-panel-actions">
            <button class="amd-btn secondary" data-action="reset-defaults">Reset Defaults</button>
            <button class="amd-btn primary" data-action="apply">Apply Settings</button>
            <button class="amd-btn icon" data-action="close" aria-label="Close">×</button>
          </div>
        </div>

        <div class="amd-panel-tabs" role="tablist">
          <button role="tab" data-tab="upscaling" aria-selected="true">Upscaling & Frame Gen</button>
          <button role="tab" data-tab="latency">Anti-Lag & Latency</button>
          <button role="tab" data-tab="super-res">Super Resolution</button>
          <button role="tab" data-tab="boost">Radeon Boost</button>
          <button role="tab" data-tab="afmf">AFMF 2.0</button>
          <button role="tab" data-tab="chill">Chill</button>
          <button role="tab" data-tab="tuning">GPU Tuning</button>
          <button role="tab" data-tab="driver">Driver Info</button>
        </div>

        <div class="amd-panel-content">
          <!-- Upscaling & Frame Gen Tab -->
          <div class="amd-tab-panel" data-tab-content="upscaling" role="tabpanel">
            ${this.renderUpscalingTab()}
          </div>

          <!-- Anti-Lag & Latency Tab -->
          <div class="amd-tab-panel hidden" data-tab-content="latency" role="tabpanel">
            ${this.renderLatencyTab()}
          </div>

          <!-- Super Resolution Tab -->
          <div class="amd-tab-panel hidden" data-tab-content="super-res" role="tabpanel">
            ${this.renderSuperResTab()}
          </div>

          <!-- Radeon Boost Tab -->
          <div class="amd-tab-panel hidden" data-tab-content="boost" role="tabpanel">
            ${this.renderBoostTab()}
          </div>

          <!-- AFMF 2.0 Tab -->
          <div class="amd-tab-panel hidden" data-tab-content="afmf" role="tabpanel">
            ${this.renderAFMFTab()}
          </div>

          <!-- Chill Tab -->
          <div class="amd-tab-panel hidden" data-tab-content="chill" role="tabpanel">
            ${this.renderChillTab()}
          </div>

          <!-- GPU Tuning Tab -->
          <div class="amd-tab-panel hidden" data-tab-content="tuning" role="tabpanel">
            ${this.renderTuningTab()}
          </div>

          <!-- Driver Info Tab -->
          <div class="amd-tab-panel hidden" data-tab-content="driver" role="tabpanel">
            ${this.renderDriverTab()}
          </div>
        </div>
      </div>
    `
  }

  private renderUpscalingTab(): string {
    const s = this.settings
    const rdna = this.rdnaInfo
    const fsr4Available = rdna?.fsr4Supported ?? false
    const fsr31Available = (rdna?.rdnaGen ?? 0) >= 3

    return `
      <div class="amd-section">
        <h3>FidelityFX Super Resolution (FSR)</h3>
        <p class="amd-desc">AMD's open-source spatial/temporal upscaling. FSR 4 uses AI on RDNA 4, FSR 3.1 on RDNA 3, FSR 2.2 on RDNA 2.</p>

        <div class="amd-field">
          <label class="amd-switch">
            <input type="checkbox" data-setting="fsrEnabled"${s.fsrEnabled ? ' checked' : ''}>
            <span class="amd-switch-track"></span>
          </label>
          <div class="amd-field-info">
            <strong>Enable FSR</strong>
            <small>Upscales lower resolution to target resolution</small>
          </div>
        </div>

        <div class="amd-field" id="fsr-mode-field"${!s.fsrEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Quality Mode</label>
          <div class="amd-segmented" data-setting="fsrMode">
            <button type="button" data-value="auto"${s.fsrMode === 'auto' ? ' class="active"' : ''}>Auto</button>
            <button type="button" data-value="quality"${s.fsrMode === 'quality' ? ' class="active"' : ''}>Quality</button>
            <button type="button" data-value="balanced"${s.fsrMode === 'balanced' ? ' class="active"' : ''}>Balanced</button>
            <button type="button" data-value="performance"${s.fsrMode === 'performance' ? ' class="active"' : ''}>Performance</button>
            <button type="button" data-value="ultra-performance"${s.fsrMode === 'ultra-performance' ? ' class="active"' : ''}>Ultra Perf</button>
          </div>
          <small class="amd-hint">Auto selects based on VRAM and target FPS</small>
        </div>

        <div class="amd-field" id="fsr-sharpness-field"${!s.fsrEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Sharpness <span class="amd-value" id="fsr-sharpness-val">${s.fsrSharpness.toFixed(1)}</span></label>
          <input type="range" data-setting="fsrSharpness" min="0" max="1" step="0.05" value="${s.fsrSharpness}">
          <small class="amd-hint">Higher = sharper but more artifacts. FSR 4 ignores this (AI-based).</small>
        </div>

        <div class="amd-field" id="fsr-version-field"${!s.fsrEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>FSR Version</label>
          <div class="amd-segmented" data-setting="fsrVersion">
            <button type="button" data-value="auto"${s.fsrVersion === 'auto' ? ' class="active"' : ''}>Auto</button>
            <button type="button" data-value="4"${s.fsrVersion === '4' ? ' class="active"' : ''}${!fsr4Available ? ' disabled' : ''}>FSR 4 <span class="badge">RDNA 4</span></button>
            <button type="button" data-value="3.1"${s.fsrVersion === '3.1' ? ' class="active"' : ''}${!fsr31Available ? ' disabled' : ''}>FSR 3.1 <span class="badge">RDNA 3</span></button>
            <button type="button" data-value="2.2"${s.fsrVersion === '2.2' ? ' class="active"' : ''}>FSR 2.2</button>
          </div>
          <small class="amd-hint">Auto uses best available for your GPU. FSR 4 requires RX 9070 series.</small>
        </div>
      </div>

      <div class="amd-section">
        <h3>Frame Generation</h3>
        <p class="amd-desc">Generate interpolated frames for higher FPS. FSR FG works on all GPUs, AFMF 2.0 on RDNA 3+, DLSS FG on NVIDIA.</p>

        <div class="amd-field">
          <label class="amd-switch">
            <input type="checkbox" data-setting="fgEnabled"${s.fgEnabled ? ' checked' : ''}>
            <span class="amd-switch-track"></span>
          </label>
          <div class="amd-field-info">
            <strong>Enable Frame Generation</strong>
            <small>Inserts AI-generated frames between rendered frames</small>
          </div>
        </div>

        <div class="amd-field" id="fg-mode-field"${!s.fgEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Mode</label>
          <div class="amd-segmented" data-setting="fgMode">
            <button type="button" data-value="2x"${s.fgMode === '2x' ? ' class="active"' : ''}>2×</button>
            <button type="button" data-value="3x"${s.fgMode === '3x' ? ' class="active"' : ''}>3×</button>
            <button type="button" data-value="4x"${s.fgMode === '4x' ? ' class="active"' : ''}>4×</button>
          </div>
          <small class="amd-hint">FSR FG supports 2× only. AFMF 2.0 and DLSS FG support 2×-4×.</small>
        </div>

        <div class="amd-field" id="fg-generator-field"${!s.fgEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Generator</label>
          <div class="amd-segmented" data-setting="fgGenerator">
            <button type="button" data-value="fsr"${s.fgGenerator === 'fsr' ? ' class="active"' : ''}>FSR FG</button>
            <button type="button" data-value="afmf"${s.fgGenerator === 'afmf' ? ' class="active"' : ''}${!rdna?.afmf2Supported ? ' disabled' : ''}>AFMF 2.0 <span class="badge">RDNA 3+</span></button>
            <button type="button" data-value="xess"${s.fgGenerator === 'xess' ? ' class="active"' : ''}>XeSS FG</button>
            <button type="button" data-value="dlss"${s.fgGenerator === 'dlss' ? ' class="active"' : ''}>DLSS FG <span class="badge">NVIDIA</span></button>
          </div>
          <small class="amd-hint">FSR FG: all GPUs. AFMF 2.0: RDNA 3+. DLSS FG: RTX 20/30/40/50 with MFG-Unlocker.</small>
        </div>
      </div>
    `
  }

  private renderLatencyTab(): string {
    const s = this.settings
    const rdna = this.rdnaInfo
    const alPlusSupported = rdna?.antiLagPlusSupported ?? false

    return `
      <div class="amd-section">
        <h3>AMD Anti-Lag / Anti-Lag+</h3>
        <p class="amd-desc">Reduces input latency by controlling CPU work submission pace. Anti-Lag+ (RDNA 3+) uses driver-level frame alignment for lower latency.</p>

        <div class="amd-field">
          <label class="amd-switch">
            <input type="checkbox" data-setting="antiLagEnabled"${s.antiLagEnabled ? ' checked' : ''}>
            <span class="amd-switch-track"></span>
          </label>
          <div class="amd-field-info">
            <strong>Enable Anti-Lag</strong>
            <small>Reduces input-to-display latency</small>
          </div>
        </div>

        <div class="amd-field" id="antilag-mode-field"${!s.antiLagEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Mode</label>
          <div class="amd-segmented" data-setting="antiLagMode">
            <button type="button" data-value="anti-lag"${s.antiLagMode === 'anti-lag' ? ' class="active"' : ''}>Anti-Lag</button>
            <button type="button" data-value="anti-lag-plus"${s.antiLagMode === 'anti-lag-plus' ? ' class="active"' : ''}${!alPlusSupported ? ' disabled' : ''}>Anti-Lag+ <span class="badge">RDNA 3+</span></button>
          </div>
          <small class="amd-hint">Anti-Lag+ requires RDNA 3 (RX 7000) or newer. Uses driver frame pacing.</small>
        </div>
      </div>

      <div class="amd-section">
        <h3>Radeon Anti-Lag in Game</h3>
        <p class="amd-desc">Configure per-game Anti-Lag behavior. Works with the game's own latency reduction.</p>

        <div class="amd-field">
          <label class="amd-switch">
            <input type="checkbox" data-setting="antiLagInGame"${s.antiLagInGame ? ' checked' : ''}>
            <span class="amd-switch-track"></span>
          </label>
          <div class="amd-field-info">
            <strong>Enable in Game</strong>
            <small>Apply Anti-Lag when game is running</small>
          </div>
        </div>
      </div>
    `
  }

  private renderSuperResTab(): string {
    const s = this.settings

    return `
      <div class="amd-section">
        <h3>Radeon Super Resolution (RSR)</h3>
        <p class="amd-desc">Driver-level integer scaling upscaler. Works in any fullscreen game without game support. Best for older titles.</p>

        <div class="amd-field">
          <label class="amd-switch">
            <input type="checkbox" data-setting="rsrEnabled"${s.rsrEnabled ? ' checked' : ''}>
            <span class="amd-switch-track"></span>
          </label>
          <div class="amd-field-info">
            <strong>Enable RSR</strong>
            <small>Driver-level upscaling for all fullscreen apps</small>
          </div>
        </div>

        <div class="amd-field" id="rsr-sharpness-field"${!s.rsrEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Sharpness <span class="amd-value" id="rsr-sharpness-val">${s.rsrSharpness.toFixed(1)}</span></label>
          <input type="range" data-setting="rsrSharpness" min="0" max="1" step="0.05" value="${s.rsrSharpness}">
          <small class="amd-hint">Sharpening strength for RSR upscaled image</small>
        </div>

        <div class="amd-callout warning">
          <span class="callout-icon">⚠</span>
          <div>
            <strong>Note:</strong> RSR and in-game FSR cannot be used simultaneously. Disable in-game upscaling when using RSR.
          </div>
        </div>
      </div>
    `
  }

  private renderBoostTab(): string {
    const s = this.settings

    return `
      <div class="amd-section">
        <h3>Radeon Boost</h3>
        <p class="amd-desc">Dynamically lowers resolution during fast motion to maintain target FPS, then restores quality when static.</p>

        <div class="amd-field">
          <label class="amd-switch">
            <input type="checkbox" data-setting="boostEnabled"${s.boostEnabled ? ' checked' : ''}>
            <span class="amd-switch-track"></span>
          </label>
          <div class="amd-field-info">
            <strong>Enable Radeon Boost</strong>
            <small>Dynamic resolution scaling during motion</small>
          </div>
        </div>

        <div class="amd-field" id="boost-resolution-field"${!s.boostEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Minimum Resolution <span class="amd-value" id="boost-res-val">${s.boostResolution}%</span></label>
          <input type="range" data-setting="boostResolution" min="50" max="100" step="5" value="${s.boostResolution}">
          <small class="amd-hint">Lowest resolution percentage during fast motion</small>
        </div>

        <div class="amd-field" id="boost-minfps-field"${!s.boostEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Target Minimum FPS <span class="amd-value" id="boost-minfps-val">${s.boostMinFps}</span></label>
          <input type="range" data-setting="boostMinFps" min="30" max="144" step="1" value="${s.boostMinFps}">
          <small class="amd-hint">Boost activates when FPS drops below this</small>
        </div>
      </div>

      <div class="amd-section">
        <h3>Compatibility</h3>
        <div class="amd-callout info">
          <span class="callout-icon">ℹ</span>
          <div>
            <strong>Works with:</strong> DX11/DX12 fullscreen games. May conflict with in-game dynamic resolution.
          </div>
        </div>
      </div>
    `
  }

  private renderAFMFTab(): string {
    const s = this.settings
    const rdna = this.rdnaInfo
    const supported = rdna?.afmf2Supported ?? false

    return `
      <div class="amd-section">
        <h3>AMD Fluid Motion Frames 2.0 (AFMF)</h3>
        <p class="amd-desc">Driver-level frame generation that works in ANY game (DX11/DX12/Vulkan). No game integration required. RDNA 3 (RX 7000) or newer required.</p>

        <div class="amd-field">
          <label class="amd-switch">
            <input type="checkbox" data-setting="afmfEnabled"${s.afmfEnabled ? ' checked' : ''}${!supported ? ' disabled' : ''}>
            <span class="amd-switch-track"></span>
          </label>
          <div class="amd-field-info">
            <strong>Enable AFMF 2.0</strong>
            <small>Driver-level frame gen for all games${!supported ? ' (Requires RDNA 3+)' : ''}</small>
          </div>
        </div>

        <div class="amd-field" id="afmf-mode-field"${!s.afmfEnabled || !supported ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Mode</label>
          <div class="amd-segmented" data-setting="afmfMode">
            <button type="button" data-value="2x"${s.afmfMode === '2x' ? ' class="active"' : ''}>2×</button>
            <button type="button" data-value="3x"${s.afmfMode === '3x' ? ' class="active"' : ''}>3×</button>
            <button type="button" data-value="4x"${s.afmfMode === '4x' ? ' class="active"' : ''}>4×</button>
          </div>
        </div>

        <div class="amd-field" id="afmf-quality-field"${!s.afmfEnabled || !supported ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Quality</label>
          <div class="amd-segmented" data-setting="afmfQuality">
            <button type="button" data-value="quality"${s.afmfQuality === 'quality' ? ' class="active"' : ''}>Quality</button>
            <button type="button" data-value="balanced"${s.afmfQuality === 'balanced' ? ' class="active"' : ''}>Balanced</button>
            <button type="button" data-value="performance"${s.afmfQuality === 'performance' ? ' class="active"' : ''}>Performance</button>
          </div>
          <small class="amd-hint">Quality: best image, more latency. Performance: lowest latency, more artifacts.</small>
        </div>

        ${!supported ? `
        <div class="amd-callout warning">
          <span class="callout-icon">⚠</span>
          <div>
            <strong>Unsupported GPU:</strong> AFMF 2.0 requires RDNA 3 (Radeon RX 7000 series) or newer. Your GPU: ${rdna?.gpuName ?? 'Unknown'}
          </div>
        </div>
        ` : ''}
      </div>
    `
  }

  private renderChillTab(): string {
    const s = this.settings

    return `
      <div class="amd-section">
        <h3>Radeon Chill</h3>
        <p class="amd-desc">Dynamically regulates FPS based on mouse/keyboard activity. Saves power and reduces heat when idle. Great for laptops and battery life.</p>

        <div class="amd-field">
          <label class="amd-switch">
            <input type="checkbox" data-setting="chillEnabled"${s.chillEnabled ? ' checked' : ''}>
            <span class="amd-switch-track"></span>
          </label>
          <div class="amd-field-info">
            <strong>Enable Chill</strong>
            <small>Dynamic FPS cap based on input activity</small>
          </div>
        </div>

        <div class="amd-field" id="chill-min-field"${!s.chillEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Minimum FPS <span class="amd-value" id="chill-min-val">${s.chillMinFps}</span></label>
          <input type="range" data-setting="chillMinFps" min="15" max="60" step="1" value="${s.chillMinFps}">
          <small class="amd-hint">FPS when no input detected (idle/menu)</small>
        </div>

        <div class="amd-field" id="chill-max-field"${!s.chillEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Maximum FPS <span class="amd-value" id="chill-max-val">${s.chillMaxFps}</span></label>
          <input type="range" data-setting="chillMaxFps" min="60" max="240" step="1" value="${s.chillMaxFps}">
          <small class="amd-hint">FPS during active gameplay</small>
        </div>
      </div>
    `
  }

  private renderTuningTab(): string {
    const s = this.settings
    const rdna = this.rdnaInfo

    return `
      <div class="amd-section">
        <h3>GPU Tuning (Power, Temp, Fan Curve)</h3>
        <p class="amd-desc">Manual GPU tuning for performance or efficiency. Requires AMD Adrenalin driver with tuning support.</p>

        <div class="amd-field">
          <label class="amd-switch">
            <input type="checkbox" data-setting="gpuTuningEnabled"${s.gpuTuningEnabled ? ' checked' : ''}>
            <span class="amd-switch-track"></span>
          </label>
          <div class="amd-field-info">
            <strong>Enable GPU Tuning</strong>
            <small>Unlock power limit, temp limit, and fan curve control</small>
          </div>
        </div>

        <div class="amd-field" id="power-limit-field"${!s.gpuTuningEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Power Limit <span class="amd-value" id="power-limit-val">${s.powerLimit}%</span></label>
          <input type="range" data-setting="powerLimit" min="50" max="150" step="1" value="${s.powerLimit}">
          <small class="amd-hint">100% = stock. >100% = overclock (requires cooling). <100% = undervolt for efficiency.</small>
        </div>

        <div class="amd-field" id="temp-limit-field"${!s.gpuTuningEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Temperature Limit <span class="amd-value" id="temp-limit-val">${s.tempLimit}°C</span></label>
          <input type="range" data-setting="tempLimit" min="60" max="110" step="1" value="${s.tempLimit}">
          <small class="amd-hint">GPU will throttle at this temperature</small>
        </div>

        <div class="amd-field" id="fan-curve-field"${!s.gpuTuningEnabled ? ' style="opacity:0.5;pointer-events:none"' : ''}>
          <label>Fan Curve</label>
          <div class="amd-fan-curve" id="fan-curve-editor">
            ${s.fanCurve.map((point, i) => `
              <div class="fan-curve-point">
                <input type="number" data-fan-temp="${i}" value="${point.temp}" min="0" max="110" step="1" placeholder="Temp (°C)">
                <span>=</span>
                <input type="number" data-fan-speed="${i}" value="${point.fanSpeed}" min="0" max="100" step="1" placeholder="Fan %">
                <button type="button" class="amd-btn sm" data-fan-remove="${i}"${s.fanCurve.length <= 2 ? ' disabled' : ''}>×</button>
              </div>
            `).join('')}
            <button type="button" class="amd-btn secondary sm" data-fan-add>+ Add Point</button>
          </div>
          <small class="amd-hint">Define fan speed at specific temperatures. Linear interpolation between points.</small>
        </div>

        ${rdna ? `
        <div class="amd-callout info">
          <span class="callout-icon">ℹ</span>
          <div>
            <strong>Stock Specs:</strong> ${rdna.maxBoostClock} MHz boost · ${rdna.gameClock} MHz game clock · ${rdna.computeUnits} CUs · ${rdna.vramGB}GB VRAM
          </div>
        </div>
        ` : ''}
      </div>
    `
  }

  private renderDriverTab(): string {
    const s = this.settings
    const rdna = this.rdnaInfo

    return `
      <div class="amd-section">
        <h3>Driver Information</h3>
        <div class="driver-info-grid">
          <div class="driver-info-item">
            <span class="driver-label">GPU</span>
            <span class="driver-value">${rdna?.gpuName ?? 'Detecting...'}</span>
          </div>
          <div class="driver-info-item">
            <span class="driver-label">Architecture</span>
            <span class="driver-value">${rdna?.isRdna4 ? 'RDNA 4' : `RDNA ${rdna?.rdnaGen ?? '?'}`}</span>
          </div>
          <div class="driver-info-item">
            <span class="driver-label">VRAM</span>
            <span class="driver-value">${rdna?.vramGB ?? '?'} GB</span>
          </div>
          <div class="driver-info-item">
            <span class="driver-label">Compute Units</span>
            <span class="driver-value">${rdna?.computeUnits ?? '?'}</span>
          </div>
          <div class="driver-info-item">
            <span class="driver-label">Max Boost Clock</span>
            <span class="driver-value">${rdna?.maxBoostClock ?? '?'} MHz</span>
          </div>
          <div class="driver-info-item">
            <span class="driver-label">Game Clock</span>
            <span class="driver-value">${rdna?.gameClock ?? '?'} MHz</span>
          </div>
          <div class="driver-info-item">
            <span class="driver-label">Driver Version</span>
            <span class="driver-value" id="driver-version">${s.driverVersion || 'Detecting...'}</span>
          </div>
          <div class="driver-info-item">
            <span class="driver-label">Driver Date</span>
            <span class="driver-value" id="driver-date">${s.driverDate || 'Detecting...'}</span>
          </div>
          <div class="driver-info-item">
            <span class="driver-label">SAM Support</span>
            <span class="driver-value">${rdna?.samSupported ? 'Yes' : 'Unknown'}</span>
          </div>
          <div class="driver-info-item">
            <span class="driver-label">FSR 4 Support</span>
            <span class="driver-value">${rdna?.fsr4Supported ? 'Yes (Native)' : 'No'}</span>
          </div>
          <div class="driver-info-item">
            <span class="driver-label">AFMF 2.0 Support</span>
            <span class="driver-value">${rdna?.afmf2Supported ? 'Yes' : 'No'}</span>
          </div>
          <div class="driver-info-item">
            <span class="driver-label">Anti-Lag+ Support</span>
            <span class="driver-value">${rdna?.antiLagPlusSupported ? 'Yes' : 'No'}</span>
          </div>
        </div>

        <div class="amd-field">
          <button type="button" class="amd-btn primary" data-action="check-driver-update">Check for Driver Updates</button>
          <button type="button" class="amd-btn secondary" data-action="open-adrenalin">Open Adrenalin Software</button>
        </div>
      </div>
    `
  }

  private bindEvents(): void {
    if (!this.element) return

    // Tab switching
    this.element.querySelectorAll('[data-tab]').forEach(btn => {
      const el = btn as HTMLElement
      el.addEventListener('click', () => this.switchTab(el.dataset.tab!))
    })

    // Panel actions
    this.element.querySelectorAll('[data-action]').forEach(btn => {
      const el = btn as HTMLElement
      el.addEventListener('click', () => this.handleAction(el.dataset.action!))
    })

    // Settings inputs
    this.element.querySelectorAll('[data-setting]').forEach(input => {
      const el = input as HTMLInputElement
      const setting = el.dataset.setting!
      if (el.type === 'checkbox') {
        el.addEventListener('change', () => this.updateSetting(setting, el.checked))
      } else if (el.type === 'range') {
        el.addEventListener('input', () => this.updateSetting(setting, parseFloat(el.value)))
      }
    })

    // Segmented controls
    this.element.querySelectorAll('.amd-segmented [data-value]').forEach(btn => {
      const el = btn as HTMLElement
      el.addEventListener('click', () => {
        const setting = (el.closest('.amd-segmented') as HTMLElement)?.dataset.setting
        const value = el.dataset.value
        if (setting && value) this.updateSetting(setting, value)
      })
    })

    // Fan curve
    this.bindFanCurveEvents()

    // Close on backdrop click
    this.element.querySelector('.amd-panel-backdrop')?.addEventListener('click', () => this.close())

    // ESC key to close
    this.element.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') this.close()
    })
  }

  private bindFanCurveEvents(): void {
    const container = this.element?.querySelector('#fan-curve-editor')
    if (!container) return

    container.addEventListener('input', (e) => {
      const target = e.target as HTMLInputElement
      if (target.dataset.fanTemp !== undefined) {
        const idx = parseInt(target.dataset.fanTemp)
        this.settings.fanCurve[idx].temp = parseInt(target.value)
        this.debouncedSave()
      } else if (target.dataset.fanSpeed !== undefined) {
        const idx = parseInt(target.dataset.fanSpeed)
        this.settings.fanCurve[idx].fanSpeed = parseInt(target.value)
        this.debouncedSave()
      }
    })

    container.addEventListener('click', (e) => {
      const target = e.target as HTMLElement
      if (target.dataset.fanRemove !== undefined) {
        const idx = parseInt(target.dataset.fanRemove)
        if (this.settings.fanCurve.length > 2) {
          this.settings.fanCurve.splice(idx, 1)
          this.renderFanCurve()
          this.debouncedSave()
        }
      } else if (target.dataset.fanAdd) {
        const last = this.settings.fanCurve[this.settings.fanCurve.length - 1]
        this.settings.fanCurve.push({ temp: last.temp + 10, fanSpeed: Math.min(100, last.fanSpeed + 10) })
        this.renderFanCurve()
        this.debouncedSave()
      }
    })
  }

  private renderFanCurve(): void {
    const container = this.element?.querySelector('#fan-curve-editor')
    if (!container) return
    container.innerHTML = this.settings.fanCurve.map((point, i) => `
      <div class="fan-curve-point">
        <input type="number" data-fan-temp="${i}" value="${point.temp}" min="0" max="110" step="1" placeholder="Temp (°C)">
        <span>=</span>
        <input type="number" data-fan-speed="${i}" value="${point.fanSpeed}" min="0" max="100" step="1" placeholder="Fan %">
        <button type="button" class="amd-btn sm" data-fan-remove="${i}"${this.settings.fanCurve.length <= 2 ? ' disabled' : ''}>×</button>
      </div>
    `).join('') + '<button type="button" class="amd-btn secondary sm" data-fan-add>+ Add Point</button>'
    this.bindFanCurveEvents()
  }

  private switchTab(tab: string): void {
    this.element?.querySelectorAll('[data-tab]').forEach(btn => {
      const el = btn as HTMLElement
      el.setAttribute('aria-selected', String(el.dataset.tab === tab))
    })
    this.element?.querySelectorAll('[data-tab-content]').forEach(panel => {
      const el = panel as HTMLElement
      el.classList.toggle('hidden', el.dataset.tabContent !== tab)
    })
  }

  private handleAction(action: string): void {
    switch (action) {
      case 'close':
        this.close()
        break
      case 'apply':
        this.apply()
        break
      case 'reset-defaults':
        this.resetDefaults()
        break
      case 'check-driver-update':
        this.checkDriverUpdate()
        break
      case 'open-adrenalin':
        this.openAdrenalin()
        break
    }
  }

  private updateSetting(key: string, value: unknown): void {
    (this.settings as Record<string, unknown>)[key] = value
    this.updateDependentFields(key)
  }

  // Type helper for dynamic property access
  private setSetting<K extends string & keyof AMDSettings>(key: K, value: AMDSettings[K]): void {
    this.settings[key] = value
    this.updateDependentFields(key)
    this.debouncedSave()
  }

  private updateDependentFields(key: string): void {
    if (!this.element) return

    // Enable/disable dependent fields
    if (key === 'fsrEnabled') {
      this.toggleFieldVisibility('fsr-mode-field', this.settings.fsrEnabled)
      this.toggleFieldVisibility('fsr-sharpness-field', this.settings.fsrEnabled)
      this.toggleFieldVisibility('fsr-version-field', this.settings.fsrEnabled)
    } else if (key === 'fgEnabled') {
      this.toggleFieldVisibility('fg-mode-field', this.settings.fgEnabled)
      this.toggleFieldVisibility('fg-generator-field', this.settings.fgEnabled)
    } else if (key === 'antiLagEnabled') {
      this.toggleFieldVisibility('antilag-mode-field', this.settings.antiLagEnabled)
    } else if (key === 'rsrEnabled') {
      this.toggleFieldVisibility('rsr-sharpness-field', this.settings.rsrEnabled)
    } else if (key === 'boostEnabled') {
      this.toggleFieldVisibility('boost-resolution-field', this.settings.boostEnabled)
      this.toggleFieldVisibility('boost-minfps-field', this.settings.boostEnabled)
    } else if (key === 'afmfEnabled') {
      const afmfSupported = this.rdnaInfo?.afmf2Supported ?? false
      this.toggleFieldVisibility('afmf-mode-field', this.settings.afmfEnabled && afmfSupported)
      this.toggleFieldVisibility('afmf-quality-field', this.settings.afmfEnabled && afmfSupported)
    } else if (key === 'chillEnabled') {
      this.toggleFieldVisibility('chill-min-field', this.settings.chillEnabled)
      this.toggleFieldVisibility('chill-max-field', this.settings.chillEnabled)
    } else if (key === 'gpuTuningEnabled') {
      this.toggleFieldVisibility('power-limit-field', this.settings.gpuTuningEnabled)
      this.toggleFieldVisibility('temp-limit-field', this.settings.gpuTuningEnabled)
      this.toggleFieldVisibility('fan-curve-field', this.settings.gpuTuningEnabled)
    }

    // Update value displays
    this.updateValueDisplays()
  }

  private toggleFieldVisibility(id: string, visible: boolean): void {
    const field = this.element?.querySelector(`#${id}`) as HTMLElement
    if (field) {
      field.style.opacity = visible ? '1' : '0.5'
      field.style.pointerEvents = visible ? 'auto' : 'none'
      const inputs = field.querySelectorAll('input, button')
      inputs.forEach(input => {
        (input as HTMLInputElement).disabled = !visible
      })
    }
  }

  private updateValueDisplays(): void {
    const displays = {
      'fsr-sharpness-val': this.settings.fsrSharpness.toFixed(1),
      'rsr-sharpness-val': this.settings.rsrSharpness.toFixed(1),
      'boost-res-val': `${this.settings.boostResolution}%`,
      'boost-minfps-val': String(this.settings.boostMinFps),
      'chill-min-val': String(this.settings.chillMinFps),
      'chill-max-val': String(this.settings.chillMaxFps),
      'power-limit-val': `${this.settings.powerLimit}%`,
      'temp-limit-val': `${this.settings.tempLimit}°C`,
    }
    Object.entries(displays).forEach(([id, value]) => {
      const el = this.element?.querySelector(`#${id}`)
      if (el) el.textContent = value
    })

    // Update segmented buttons
    this.element?.querySelectorAll('.amd-segmented').forEach(seg => {
      const segEl = seg as HTMLElement
      const setting = segEl.dataset.setting
      const value = this.settings[setting as keyof AMDSettings]
      segEl.querySelectorAll('[data-value]').forEach(btn => {
        const btnEl = btn as HTMLElement
        btnEl.classList.toggle('active', btnEl.dataset.value === value)
      })
    })
  }

  private debouncedSave(): void {
    if (this.saveDebounce) window.clearTimeout(this.saveDebounce)
    this.saveDebounce = window.setTimeout(() => this.saveSettings(), 500)
  }

  private async saveSettings(): Promise<void> {
    try {
      await invoke('save_amd_settings', { settings: this.settings })
      localStorage.setItem('amd-settings', JSON.stringify(this.settings))
    } catch (error) {
      console.error('Failed to save AMD settings:', error)
    }
  }

  private loadSettings(): void {
    try {
      const saved = localStorage.getItem('amd-settings')
      if (saved) {
        this.settings = { ...DEFAULT_AMD_SETTINGS, ...JSON.parse(saved) }
      }
    } catch {}
  }

  public async apply(): Promise<void> {
    if (this.onApplySettings) {
      await this.onApplySettings(this.settings)
    }
    await this.saveSettings()
  }

  private resetDefaults(): void {
    this.settings = { ...DEFAULT_AMD_SETTINGS }
    if (this.rdnaInfo) this.updateSettingsForRDNA(this.rdnaInfo)
    this.render()
    this.updateValueDisplays()
    this.debouncedSave()
  }

  private async checkDriverUpdate(): Promise<void> {
    try {
      await invoke('check_amd_driver_update')
    } catch (error) {
      console.error('Driver update check failed:', error)
    }
  }

  private async openAdrenalin(): Promise<void> {
    try {
      await invoke('open_adrenalin_software')
    } catch (error) {
      console.error('Failed to open Adrenalin:', error)
    }
  }

  public open(): void {
    this.isOpen = true
    this.element?.classList.remove('hidden')
    this.element?.querySelector('[data-tab="upscaling"]')?.setAttribute('aria-selected', 'true')
    this.element?.querySelector('[data-tab-content="upscaling"]')?.classList.remove('hidden')
    document.body.style.overflow = 'hidden'
    this.updateValueDisplays()

    // Focus trap
    const firstFocusable = this.element?.querySelector('button, input, select') as HTMLElement
    firstFocusable?.focus()
  }

  public close(): void {
    this.isOpen = false
    this.element?.classList.add('hidden')
    document.body.style.overflow = ''
    this.onClose?.()
  }

  public toggle(): void {
    if (this.isOpen) this.close()
    else this.open()
  }

  public setOnApplySettings(callback: (settings: AMDSettings) => Promise<void>): void {
    this.onApplySettings = callback
  }

  public setOnClose(callback: () => void): void {
    this.onClose = callback
  }

  public getSettings(): AMDSettings {
    return { ...this.settings }
  }

  public getRDNAInfo(): RDNAInfo | null {
    return this.rdnaInfo
  }

  private render(): void {
    if (!this.element) return
    // Re-render the content
    const content = this.element.querySelector('.amd-panel-content')
    if (content) {
      content.innerHTML = `
        <div class="amd-tab-panel" data-tab-content="upscaling" role="tabpanel">${this.renderUpscalingTab()}</div>
        <div class="amd-tab-panel hidden" data-tab-content="latency" role="tabpanel">${this.renderLatencyTab()}</div>
        <div class="amd-tab-panel hidden" data-tab-content="super-res" role="tabpanel">${this.renderSuperResTab()}</div>
        <div class="amd-tab-panel hidden" data-tab-content="boost" role="tabpanel">${this.renderBoostTab()}</div>
        <div class="amd-tab-panel hidden" data-tab-content="afmf" role="tabpanel">${this.renderAFMFTab()}</div>
        <div class="amd-tab-panel hidden" data-tab-content="chill" role="tabpanel">${this.renderChillTab()}</div>
        <div class="amd-tab-panel hidden" data-tab-content="tuning" role="tabpanel">${this.renderTuningTab()}</div>
        <div class="amd-tab-panel hidden" data-tab-content="driver" role="tabpanel">${this.renderDriverTab()}</div>
      `
      this.bindEvents()
    }
  }

  public destroy(): void {
    if (this.settingsListener) this.settingsListener()
    if (this.saveDebounce) window.clearTimeout(this.saveDebounce)
    this.element?.remove()
  }
}

/* ============================================================================
 * Singleton Instance
 * ============================================================================ */

let amdSettingsInstance: AMDSettingsPanel | null = null

export function initAMDSettingsPanel(): AMDSettingsPanel {
  if (!amdSettingsInstance) {
    amdSettingsInstance = new AMDSettingsPanel()
  }
  return amdSettingsInstance
}

export function getAMDSettingsPanel(): AMDSettingsPanel | null {
  return amdSettingsInstance
}

export function destroyAMDSettingsPanel(): void {
  if (amdSettingsInstance) {
    amdSettingsInstance.destroy()
    amdSettingsInstance = null
  }
}