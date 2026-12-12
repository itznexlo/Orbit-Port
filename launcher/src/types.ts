/**
 * Orbit Type Definitions
 * Shared types for the launcher frontend and Tauri backend
 */

/* ============================================================================
 * Theme / Palette Types
 * ============================================================================ */

export type BackendPresetId = 'ember' | 'obsidian' | 'paper' | 'zinc' | 'chalk' | 'ink'

export type PresetId = BackendPresetId

export interface Theme {
  preset: BackendPresetId
  colors: Record<string, string>
}

// For config.theme which can be a string (preset id) or Theme object
export type ThemeValue = string | Theme

/* ============================================================================
 * Configuration Types
 * ============================================================================ */

export interface Paths {
  gameDir: string
  configDir: string
  cacheDir: string
  logDir: string
  runtimeDir: string
  amdToolsDir?: string
  larpExe: string
  dataDir: string
  bindings: string
  shaderReplace: string
}

// Alias for backward compatibility
export type PathsConfig = Paths

export interface LaunchOptions {
  globalArgs: string
  envVars: Record<string, string>
  workingDir?: string
  priority?: 'idle' | 'below-normal' | 'normal' | 'above-normal' | 'high' | 'realtime'
  affinity?: number[]
  hideConsole?: boolean
  waitForExit?: boolean
  resolution: string
  console: string
  useMfgUnlocker: boolean
  mfgUnlocker: string
  dlssPreset: string
  dlssInt8: string
  ultrawide: boolean
  lazyPipelines: boolean
  perfOverlay: boolean
  subrenderWorkers: number
  skipIntro: boolean
  vsync: boolean
  allowTearing: boolean
  asyncCompute: boolean
  weatherFix: boolean
  dsTriggers: boolean
  dsHaptics: boolean
  dsTriggerStrength: string
  dsLightbar: string
  mipBias?: number
  keptMipsMb?: number
  dstorageCacheGb?: number
  streamBudget?: number
  cardBudget?: number
  gameLanguage: string
  ultimateEdition: boolean
  viceCityPack: boolean
  hidePipelineBanner: boolean
  autoMinimize?: boolean
}

// Alias for backward compatibility
export type LaunchOptionsConfig = LaunchOptions

export interface ThemeConfig {
  name: string
  mode: 'dark' | 'light' | 'system'
  accentColor: string
  fontScale: number
  reducedMotion: boolean
  highContrast: boolean
}

export interface UIConfig {
  theme: ThemeConfig
  language: string
  sidebarCollapsed: boolean
  showAdvancedSettings: boolean
  animationsEnabled: boolean
  compactMode: boolean
  autoScale: boolean
  scaleFactor: number
}

export interface AMDConfig {
  autoDetect: boolean
  preferredGpuIndex?: number
  driverPath?: string
  enableOverdrive: boolean
  enablePowerPlay: boolean
  fanCurve?: FanCurvePoint[]
}

export interface FanCurvePoint {
  temp: number
  speed: number
}

export interface PerformanceConfig {
  overlayEnabled: boolean
  overlayPosition: 'top-left' | 'top-right' | 'bottom-left' | 'bottom-right'
  metrics: PerformanceMetric[]
  historyLength: number
  updateInterval: number
}

export type PerformanceMetric = 'fps' | 'frametime' | 'cpu' | 'gpu' | 'vram' | 'ram' | 'temp' | 'power' | 'fan'

export interface NetworkConfig {
  proxyEnabled: boolean
  proxyHost?: string
  proxyPort?: number
  proxyAuth?: { username: string; password: string }
  timeout: number
  retryAttempts: number
}

export interface Config {
  paths: Paths
  launch: LaunchOptions
  ui: UIConfig
  amd: AMDConfig
  performance: PerformanceConfig
  network: NetworkConfig
  version: number
  lastUpdated: number
  theme?: ThemeValue
  language?: string
}

/* ============================================================================
 * Bootstrap / Initialization Types
 * ============================================================================ */

export interface Bootstrap {
  config: Config
  definitions: Definition[]
  notice?: string
  configPath: string
  appVersion: string
  defaultLaunch: LaunchOptions
}

export interface Definition {
  key: string
  name: string
  label?: string
  description?: string
  defaultDetail?: string
  type: 'boolean' | 'number' | 'string' | 'select' | 'multiselect' | 'color' | 'file' | 'directory' | 'keybind' | 'json'
  default: unknown
  options?: { value: unknown; label: string; description?: string; icon?: string }[]
  choices?: { value: unknown; label: string; description?: string; icon?: string }[]
  min?: number
  max?: number
  step?: number
  validation?: (value: unknown) => string | null
  requiresRestart?: boolean
  hidden?: boolean
  advanced?: boolean
  launchOnly?: boolean
  env?: string
}

export interface Values {
  [key: string]: unknown
}

/* ============================================================================
 * Hardware / System Types
 * ============================================================================ */

export interface Hardware {
  cpu: CPUInfo
  gpu: GPUInfo[]
  memory: MemoryInfo
  storage: StorageInfo[]
  os: OSInfo
  displays: DisplayInfo[]
  audio: AudioInfo[]
  network: NetworkInfo[]
  vramBytes: number
  logicalCores: number
}

export type Language =
  | 'en' | 'es' | 'fr' | 'de' | 'ja' | 'ko' | 'zh-CN' | 'zh-TW'
  | 'ru' | 'pt-BR' | 'it' | 'pl' | 'tr'

export type Tab = 'Play' | 'Launch' | 'Setup' | 'Settings' | 'Runtimes' | 'Console'

export type SettingsTab = 'general' | 'graphics' | 'upscaling' | 'advanced' | 'keybinds' | 'library' | 'launch' | 'amd' | 'game'

export type ProcessKind = 'play' | 'wine' | 'proton' | 'custom' | 'shaders'

export interface ProcessStatus {
  kind: 'idle' | 'starting' | 'running' | 'stopping' | 'crashed' | 'play' | 'shaders'
  active: boolean
  startedAt?: number
  pid?: number
  stage?: string
  code?: number
  failed?: boolean
  message?: string
  done?: number
  total?: number
}

export type AutoCenterMode = 'none' | 'window' | 'screen'

export type PromptStyle = 'native' | 'custom' | 'none'

export type SprintMode = 'off' | 'balanced' | 'aggressive'

export interface Package {
  id: string
  name: string
  title: string
  version: string
  description?: string
  type: 'wine' | 'proton' | 'proton-ge' | 'proton-experimental' | 'wine-ge' | 'wine-staging' | 'system' | 'custom'
  status: 'installed' | 'missing' | 'outdated' | 'verifying' | 'Missing' | 'Verified' | 'Installed' | 'Downloading'
  size?: number
  checksum?: string
  dependencies?: string[]
  folder?: string
  missing?: string[]
  mismatched?: string[]
  detail?: string
}

export interface PathCheckState {
  state: 'ok' | 'error' | 'warning' | 'pending' | 'optional' | 'missing'
  detail?: string
}

// Type for the full path check results object
export interface PathCheckResults {
  gameDir: PathCheckState
  configDir: PathCheckState
  cacheDir: PathCheckState
  logDir: PathCheckState
  runtimeDir: PathCheckState
  amdToolsDir?: PathCheckState
  larpExe: PathCheckState
  dataDir: PathCheckState
  bindings: PathCheckState
  shaderReplace: PathCheckState
}

// Partial path states for incremental updates
export type PartialPathStates = Partial<Record<keyof Paths, PathCheckState>>

export interface RuntimeProgress {
  packageId: string
  id?: string
  stage: 'downloading' | 'verifying' | 'extracting' | 'installing' | 'complete'
  progress: number
  total: number | null
  speed?: number
  error?: string
  message?: string
  bytes?: number
}

export interface SaveSource {
  name: string
  path: string
  type: 'steam' | 'epic' | 'gog' | 'ea' | 'ubisoft' | 'manual' | 'other'
  size: number
  lastModified: number
  newest?: number
  label?: string
  slots?: number
  dataDir?: string
}

export interface SetupCheck {
  id: string
  name: string
  title: string
  description: string
  detail?: string
  status: 'pass' | 'fail' | 'warning' | 'pending' | 'ok' | 'bad' | 'warn' | 'info'
  autoFix?: boolean
  fixCommand?: string
  fix?: string
  admin?: boolean
  reboot?: boolean
  folder?: string
}

export interface ShaderStats {
  total?: number | null
  compiled?: number | null
  cached?: number | null
  failed?: number | null
  time?: number | null
  translated?: number | null
  pipelines?: number | null
}

export interface StoredLogLine {
  timestamp: string
  level: 'trace' | 'debug' | 'info' | 'warn' | 'error'
  text: string
  message?: string
  module?: string
  category?: string
  source?: string
}

export interface UpdateInfo {
  version: string
  notes: string
  url: string
  size: number
  required: boolean
  publishedAt: number
  updateAvailable?: boolean
  latestVersion?: string
  currentVersion?: string
  assetSize?: number
  source?: string
}

export interface UpdateProgress {
  stage: 'checking' | 'downloading' | 'verifying' | 'installing' | 'complete'
  progress: number
  total: number | null
  message?: string
  bytes?: number
}

export interface LiveTelemetry {
  timestamp?: number
  fps?: number | null
  frametime?: number | null
  frameMs?: number | null
  cpuUsage?: number | null
  gpuUsage?: number | null
  vramUsed?: number | null
  vramTotal?: number | null
  ramUsed?: number | null
  ramTotal?: number | null
  gpuTemp?: number | null
  gpuHotspotTemp?: number | null
  cpuTemp?: number | null
  gpuPower?: number | null
  cpuPower?: number | null
  fanSpeed?: number | null
  fanPercent?: number | null
  clockCore?: number | null
  clockMemory?: number | null
  voltage?: number | null
  startedAt?: number | null
}

export interface LogFilterObject {
  level?: 'trace' | 'debug' | 'info' | 'warn' | 'error'
  module?: string
  search?: string
  since?: number
  until?: number
}

// LogFilter can be either a filter object or a simple string like 'all', 'error', etc.
export type LogFilter = LogFilterObject | 'all' | 'trace' | 'debug' | 'info' | 'warn' | 'error' | string

// Alias for backward compatibility
export type LogFilterValue = LogFilter

// For cases where only the object form is needed
export type LogFilterObjectOnly = LogFilterObject

export interface GamepadState {
  index: number
  connected: boolean
  mapping: string
  axes: number[]
  buttons: boolean[]
  timestamp: number
}

export interface GPUStat {
  name: string
  vendor: 'AMD' | 'NVIDIA' | 'Intel' | 'Unknown'
  vramTotal: number
  vramUsed: number
  vramFree: number
  gpuUsage: number
  gpuTemp: number
  gpuClock: number
  memClock: number
  fanSpeed: number
  fanPercent: number
  powerDraw: number
  powerLimit: number
  rdnaGen: number
}

export interface LogLine {
  timestamp: string
  level: 'trace' | 'debug' | 'info' | 'warn' | 'error'
  text: string
  module?: string
  category?: string
}

export interface Bindings {
  version: number
  bindings: Record<string, string>
  keys?: Record<string, string[]>
  aimSensitivity?: number
  sensitivity?: number
  invertY?: boolean
  menuMouse?: boolean
  prompts?: string
  nativeActions?: boolean
  [key: string]: unknown
}

export interface BindingsPayload {
  bindings: Bindings
  path: string
  exists: boolean
}

/* ============================================================================
 * Game Library Types
 * ============================================================================ */

export interface GameLibraryEntry {
  id: string
  name: string
  executable: string
  workingDir?: string
  coverUrl?: string
  backgroundUrl?: string
  genre?: string
  developer?: string
  publisher?: string
  releaseYear?: number
  description?: string
  platforms: string[]
  features: GameFeature[]
  playtime: number           // milliseconds
  lastPlayed?: number        // timestamp
  firstPlayed?: number       // timestamp
  favorite: boolean
  hidden: boolean
  profileCount: number
  defaultProfileId?: string
  launchOptions?: LaunchOptionsConfig
  installSize?: number       // bytes
  installPath?: string
  uninstallString?: string
  appId?: string             // Steam, Epic, etc.
  source?: 'steam' | 'epic' | 'gog' | 'ea' | 'ubisoft' | 'manual' | 'other'
  tags: string[]
  customFields: Record<string, string>
}

export type GameFeature =
  | 'fsr'
  | 'fg'
  | 'anti-lag'
  | 'afmf'
  | 'boost'
  | 'chill'
  | 'rsr'
  | 'sam'
  | 'hdr'
  | 'vr'
  | 'ray-tracing'
  | 'dlss'
  | 'xess'

export interface GameScanResult {
  games: GameLibraryEntry[]
  scannedPaths: string[]
  errors: ScanError[]
  duration: number
}

export interface ScanError {
  path: string
  error: string
}

/* ============================================================================
 * Profile Types
 * ============================================================================ */

export interface Profile {
  id: string
  gameId: string
  name: string
  launchArgs: string
  amdSettings: ProfileAMDSettings
  envVars: Record<string, string>
  workingDir?: string
  priority?: LaunchOptionsConfig['priority']
  affinity?: number[]
  isDefault: boolean
  createdAt: number
  updatedAt: number
  lastUsed?: number
  useCount: number
  tags: string[]
  description?: string
}

export interface ProfileAMDSettings {
  // FSR (FidelityFX Super Resolution)
  fsrEnabled?: boolean
  fsrMode?: FSRMode
  fsrSharpness?: number      // 0-1

  // Frame Generation
  fgEnabled?: boolean
  fgGenerator?: FGGenerator
  fgMode?: FGMode
  fgResolution?: number      // render resolution scale

  // Anti-Lag
  antiLagEnabled?: boolean
  antiLagMode?: AntiLagMode

  // AFMF 2.0
  afmfEnabled?: boolean
  afmfMode?: AFMFMode

  // Radeon Boost
  boostEnabled?: boolean
  boostMinResolution?: number  // 0.5-1.0

  // Radeon Chill
  chillEnabled?: boolean
  chillMinFps?: number
  chillMaxFps?: number
  chillTargetFps?: number

  // RSR (Radeon Super Resolution)
  rsrEnabled?: boolean
  rsrMode?: RSRMode
  rsrSharpness?: number

  // SAM (Smart Access Memory)
  samEnabled?: boolean

  // Advanced
  vsyncMode?: 'off' | 'on' | 'adaptive' | 'enhanced'
  tripleBuffering?: boolean
  shaderCache?: 'on' | 'off' | 'auto'
  textureFiltering?: 'performance' | 'quality' | 'high-quality'
  mipmapLevel?: number
  anisotropicFiltering?: 'off' | '2x' | '4x' | '8x' | '16x'
  surfaceFormatOptimization?: boolean
  tessellationMode?: 'off' | 'amd-optimized' | 'application'
  maxTessellationFactor?: number
  lodBias?: number
  waitForVerticalRefresh?: 'off' | 'always-on' | 'application'
  openGLTripleBuffering?: boolean
  frameRateTargetControl?: boolean
  targetFrameRate?: number
  powerEfficiency?: 'performance' | 'balanced' | 'power-saver'
  gpuWorkload?: 'graphics' | 'compute'
  voltageControl?: 'auto' | 'manual'
  voltageOffset?: number
  clockControl?: 'auto' | 'manual'
  coreClockOffset?: number
  memoryClockOffset?: number
  fanControl?: 'auto' | 'manual'
  fanSpeed?: number
  targetTemperature?: number
  acousticLimit?: number
  zeroRpmEnabled?: boolean
}

export type FSRMode = 'auto' | 'quality' | 'balanced' | 'performance' | 'ultra-performance' | 'native-aa'
export type FGGenerator = 'fsr' | 'afmf' | 'xess' | 'dlss'
export type FGMode = 'auto' | 'quality' | 'balanced' | 'performance'
export type AntiLagMode = 'anti-lag' | 'anti-lag-plus'
export type AFMFMode = 'auto' | 'quality' | 'balanced' | 'performance'
export type RSRMode = 'auto' | 'quality' | 'balanced' | 'performance'

/* ============================================================================
 * Hardware / System Types
 * ============================================================================ */

export interface HardwareInfo {
  cpu: CPUInfo
  gpu: GPUInfo[]
  memory: MemoryInfo
  storage: StorageInfo[]
  os: OSInfo
  displays: DisplayInfo[]
  audio: AudioInfo[]
  network: NetworkInfo[]
  vramBytes: number
  logicalCores: number
}

export interface CPUInfo {
  name: string
  vendor: string
  cores: number
  threads: number
  baseClock: number      // MHz
  boostClock: number     // MHz
  l1Cache: number        // KB
  l2Cache: number        // KB
  l3Cache: number        // KB
  architecture: string
  instructionSets: string[]
  temperature?: number   // Celsius
  power?: number         // Watts
  usage?: number         // 0-100
}

export interface GPUInfo {
  index: number
  name: string
  vendor: string
  vram: number           // MB
  vramType: string
  busWidth: number       // bits
  driverVersion: string
  driverDate: string
  apiVersion: string
  computeUnits: number
  streamProcessors: number
  baseClock: number      // MHz
  boostClock: number     // MHz
  memoryClock: number    // MHz
  temperature?: number   // Celsius
  hotspotTemp?: number   // Celsius
  power?: number         // Watts
  usage?: number         // 0-100
  vramUsage?: number     // MB
  fanSpeed?: number      // RPM or %
  fanCurve?: FanCurvePoint[]
  pcieVersion: number
  pcieLanes: number
  supportsFSR: boolean
  supportsFG: boolean
  supportsAFMF: boolean
  supportsRSR: boolean
  supportsSAM: boolean
  supportsRayTracing: boolean
  supportsAV1Encode: boolean
  supportsAV1Decode: boolean
  features: GPUFeature[]
}

export type GPUFeature =
  | 'fsr'
  | 'fg'
  | 'anti-lag'
  | 'afmf'
  | 'boost'
  | 'chill'
  | 'rsr'
  | 'sam'
  | 'ray-tracing'
  | 'av1-encode'
  | 'av1-decode'
  | 'vcn'
  | 'vce'

export interface MemoryInfo {
  total: number          // MB
  available: number      // MB
  used: number           // MB
  speed: number          // MHz
  type: string
  channels: number
  slots: number
  slotsUsed: number
}

export interface StorageInfo {
  name: string
  type: 'ssd' | 'hdd' | 'nvme' | 'removable' | 'unknown'
  total: number          // bytes
  free: number           // bytes
  used: number           // bytes
  filesystem: string
  mountPoint: string
  health?: number        // 0-100
  temperature?: number   // Celsius
}

export interface OSInfo {
  name: string
  version: string
  build: string
  arch: string
  kernelVersion?: string
  uptime: number         // seconds
  locale: string
  timezone: string
}

export interface DisplayInfo {
  index: number
  name: string
  width: number
  height: number
  refreshRate: number
  scaleFactor: number
  isPrimary: boolean
  rotation: number
  hdrEnabled: boolean
  colorDepth: number
  colorSpace: string
  vrrSupported: boolean
  vrrEnabled: boolean
}

export interface AudioInfo {
  index: number
  name: string
  isDefault: boolean
  isInput: boolean
  channels: number
  sampleRate: number
  bitDepth: number
}

export interface NetworkInfo {
  index: number
  name: string
  description: string
  mac: string
  ipv4: string[]
  ipv6: string[]
  speed: number          // Mbps
  isUp: boolean
  isWireless: boolean
  signalStrength?: number // 0-100
}

/* ============================================================================
 * Performance / Overlay Types
 * ============================================================================ */

export interface PerformanceData {
  timestamp: number
  fps: number | null
  frametime: number | null      // ms
  cpuUsage: number | null       // 0-100
  gpuUsage: number | null       // 0-100
  vramUsed: number | null       // MB
  vramTotal: number | null      // MB
  ramUsed: number | null        // MB
  ramTotal: number | null       // MB
  gpuTemp: number | null        // Celsius
  gpuHotspotTemp: number | null // Celsius
  cpuTemp: number | null        // Celsius
  gpuPower: number | null       // Watts
  cpuPower: number | null       // Watts
  fanSpeed: number | null       // RPM
  fanPercent: number | null     // 0-100
  clockCore: number | null      // MHz
  clockMemory: number | null    // MHz
  voltage: number | null        // mV
}

export interface PerformanceOverlaySettings {
  enabled: boolean
  position: 'top-left' | 'top-right' | 'bottom-left' | 'bottom-right'
  size: 'small' | 'medium' | 'large'
  opacity: number        // 0-1
  backgroundColor: string
  textColor: string
  accentColor: string
  showGraphs: boolean
  showMinMax: boolean
  showAverage: boolean
  metrics: PerformanceMetric[]
  updateInterval: number // ms
}

/* ============================================================================
 * Runtime / Process Types
 * ============================================================================ */

export interface RuntimeInfo {
  id: string
  name: string
  version: string
  path: string
  type: 'wine' | 'proton' | 'proton-ge' | 'proton-experimental' | 'wine-ge' | 'wine-staging' | 'system' | 'custom'
  description?: string
  compatible: boolean
  checksum?: string
  size: number
  installedAt: number
  lastUsed?: number
  settings: RuntimeSettings
}

export interface RuntimeSettings {
  esync: boolean
  fsync: boolean
  dxvk: boolean
  dgvoodoo2: boolean
  vkd3d: boolean
  nvapi: boolean
  dxvkAsync: boolean
  dxvkHud: string
  winedebug: string
  wineprefix?: string
  envVars: Record<string, string>
  dllOverrides: Record<string, string>
}

export interface ProcessInfo {
  pid: number
  name: string
  exe: string
  cmdline: string[]
  cwd: string
  status: 'running' | 'sleeping' | 'zombie' | 'stopped'
  cpuUsage: number
  memoryUsage: number
  startTime: number
  parentPid?: number
  children: number[]
  gpuUsage?: number
  gpuMemory?: number
}

/* ============================================================================
 * Settings / Preferences Types
 * ============================================================================ */

export interface SettingsCategory {
  id: string
  name: string
  icon: string
  description?: string
  order: number
}

export interface SettingDefinition {
  key: string
  category: string
  name: string
  description?: string
  type: 'boolean' | 'number' | 'string' | 'select' | 'multiselect' | 'color' | 'file' | 'directory' | 'keybind' | 'json'
  default: unknown
  options?: SettingOption[]
  min?: number
  max?: number
  step?: number
  validation?: (value: unknown) => string | null
  requiresRestart?: boolean
  hidden?: boolean
  advanced?: boolean
}

export interface SettingOption {
  value: unknown
  label: string
  description?: string
  icon?: string
}

export interface UserPreferences {
  // General
  language: string
  theme: string
  autoScale: boolean
  scaleFactor: number
  compactMode: boolean
  reducedMotion: boolean
  highContrast: boolean

  // Behavior
  minimizeToTray: boolean
  closeToTray: boolean
  startMinimized: boolean
  checkUpdates: boolean
  autoUpdate: boolean
  telemetryEnabled: boolean

  // Library
  defaultView: 'grid' | 'list'
  sortBy: 'name' | 'lastPlayed' | 'playtime' | 'genre'
  sortOrder: 'asc' | 'desc'
  groupByGenre: boolean
  showHiddenGames: boolean

  // Launch
  confirmBeforeLaunch: boolean
  showLaunchOptions: boolean
  defaultLaunchArgs: string
  useGamemode: boolean
  useMangohud: boolean
  useFpsLimiter: boolean
  fpsLimit: number

  // AMD
  amdAutoDetect: boolean
  amdDefaultProfile: string
  amdOverlayHotkey: string

  // Performance
  perfOverlayEnabled: boolean
  perfOverlayPosition: 'top-left' | 'top-right' | 'bottom-left' | 'bottom-right'
  perfOverlayMetrics: PerformanceMetric[]

  // Input
  gamepadDeadzone: number
  gamepadRepeatDelay: number
  gamepadRepeatInterval: number
  keyboardNavigation: boolean

  // Advanced
  logLevel: 'trace' | 'debug' | 'info' | 'warn' | 'error'
  maxLogFiles: number
  maxLogSize: number
  enableCrashReporter: boolean
}

/* ============================================================================
 * IPC / Command Types
 * ============================================================================ */

export interface TauriCommand<T = unknown, R = unknown> {
  name: string
  payload?: T
  response?: R
}

export interface InvokeOptions {
  timeout?: number
  retries?: number
}

/* ============================================================================
 * Event Types
 * ============================================================================ */

export interface AppEvent<T = unknown> {
  type: string
  payload: T
  timestamp: number
}

export type OrbitEvent =
  | { type: 'game:launch'; payload: { gameId: string; profileId?: string } }
  | { type: 'game:launched'; payload: { gameId: string; pid: number } }
  | { type: 'game:exited'; payload: { gameId: string; exitCode: number; duration: number } }
  | { type: 'profile:created'; payload: Profile }
  | { type: 'profile:updated'; payload: Profile }
  | { type: 'profile:deleted'; payload: { profileId: string } }
  | { type: 'settings:changed'; payload: { key: string; value: unknown } }
  | { type: 'theme:changed'; payload: { theme: string } }
  | { type: 'gamepad:connected'; payload: GamepadState }
  | { type: 'gamepad:disconnected'; payload: { index: number } }
  | { type: 'performance:update'; payload: PerformanceData }
  | { type: 'window:focus'; payload: { focused: boolean } }
  | { type: 'window:resize'; payload: { width: number; height: number } }

/* ============================================================================
 * Utility Types
 * ============================================================================ */

export function generateId(prefix?: string): string {
  const id = Math.random().toString(36).substring(2, 15) + Math.random().toString(36).substring(2, 15)
  return prefix ? `${prefix}_${id}` : id
}

export type DeepPartial<T> = {
  [P in keyof T]?: T[P] extends object ? DeepPartial<T[P]> : T[P]
}

export type NonEmptyArray<T> = [T, ...T[]]

export type Nullable<T> = T | null

export type Optional<T, K extends keyof T> = Omit<T, K> & Partial<Pick<T, K>>

export type RequireAtLeastOne<T, Keys extends keyof T = keyof T> =
  Pick<T, Exclude<keyof T, Keys>> &
  { [K in Keys]-?: Required<Pick<T, K>> & Partial<Pick<T, Exclude<Keys, K>>> }[Keys]

/* ============================================================================
 * Constants
 * ============================================================================ */

export const CONFIG_VERSION = 4

export const DEFAULT_CONFIG: Config = {
  paths: {
    gameDir: '',
    configDir: '',
    cacheDir: '',
    logDir: '',
    runtimeDir: '',
    larpExe: '',
    dataDir: '',
    bindings: '',
    shaderReplace: '',
  },
  launch: {
    globalArgs: '',
    envVars: {},
    priority: 'normal',
    hideConsole: true,
    waitForExit: false,
    resolution: '1920x1080',
    console: 'series-x',
    useMfgUnlocker: false,
    mfgUnlocker: '',
    dlssPreset: 'auto',
    dlssInt8: 'off',
    ultrawide: false,
    lazyPipelines: true,
    perfOverlay: false,
    subrenderWorkers: 4,
    skipIntro: false,
    vsync: false,
    allowTearing: true,
    asyncCompute: true,
    weatherFix: false,
    dsTriggers: true,
    dsHaptics: true,
    dsTriggerStrength: 'medium',
    dsLightbar: 'dynamic',
    mipBias: 0,
    keptMipsMb: 512,
    dstorageCacheGb: 0,
    streamBudget: 1024,
    cardBudget: 4096,
    gameLanguage: 'auto',
    ultimateEdition: false,
    viceCityPack: false,
    hidePipelineBanner: false,
  },
  ui: {
    theme: {
      name: 'ember',
      mode: 'dark',
      accentColor: '#f97316',
      fontScale: 1,
      reducedMotion: false,
      highContrast: false,
    },
    language: 'en',
    sidebarCollapsed: false,
    showAdvancedSettings: false,
    animationsEnabled: true,
    compactMode: false,
    autoScale: true,
    scaleFactor: 1,
  },
  amd: {
    autoDetect: true,
    enableOverdrive: false,
    enablePowerPlay: true,
  },
  performance: {
    overlayEnabled: false,
    overlayPosition: 'top-right',
    metrics: ['fps', 'frametime', 'gpu', 'vram', 'ram'],
    historyLength: 300,
    updateInterval: 1000,
  },
  network: {
    proxyEnabled: false,
    timeout: 30000,
    retryAttempts: 3,
  },
  version: CONFIG_VERSION,
  lastUpdated: Date.now(),
}

export const SUPPORTED_LANGUAGES = [
  { code: 'en', name: 'English', nativeName: 'English' },
  { code: 'es', name: 'Spanish', nativeName: 'Español' },
  { code: 'fr', name: 'French', nativeName: 'Français' },
  { code: 'de', name: 'German', nativeName: 'Deutsch' },
  { code: 'ja', name: 'Japanese', nativeName: '日本語' },
  { code: 'ko', name: 'Korean', nativeName: '한국어' },
  { code: 'zh-CN', name: 'Chinese (Simplified)', nativeName: '简体中文' },
  { code: 'zh-TW', name: 'Chinese (Traditional)', nativeName: '繁體中文' },
  { code: 'ru', name: 'Russian', nativeName: 'Русский' },
  { code: 'pt-BR', name: 'Portuguese (Brazil)', nativeName: 'Português (Brasil)' },
  { code: 'it', name: 'Italian', nativeName: 'Italiano' },
  { code: 'pl', name: 'Polish', nativeName: 'Polski' },
] as const

export const THEMES = [
  { id: 'ember', name: 'Ember', mode: 'dark', accent: '#f97316' },
  { id: 'obsidian', name: 'Obsidian', mode: 'dark', accent: '#a855f7' },
  { id: 'paper', name: 'Paper', mode: 'light', accent: '#0891b2' },
  { id: 'zinc', name: 'Zinc', mode: 'dark', accent: '#71717a' },
  { id: 'chalk', name: 'Chalk', mode: 'light', accent: '#ca8a04' },
  { id: 'ink', name: 'Ink', mode: 'dark', accent: '#22d3ee' },
] as const