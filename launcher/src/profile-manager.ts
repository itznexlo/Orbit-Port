/**
 * Orbit Profile Manager — Profile CRUD with AMD Settings
 * Handles per-game profiles with full AMD feature support
 */

import { invoke } from '@tauri-apps/api/core'
import type { Profile, ProfileAMDSettings, GameLibraryEntry } from './types'
import { generateId } from './types'

/* ============================================================================
 * Types
 * ============================================================================ */

export interface ProfileManagerConfig {
  gameId: string
}

export interface ImportOptions {
  merge?: boolean
  replace?: boolean
}

export interface ExportOptions {
  gameId?: string
}

/* ============================================================================
 * Default AMD Settings Template
 * ============================================================================ */

const DEFAULT_AMD_SETTINGS: ProfileAMDSettings = {
  // FSR (FidelityFX Super Resolution)
  fsrEnabled: false,
  fsrMode: 'auto',           // auto | quality | balanced | performance | ultra-performance

  // Frame Generation
  fgEnabled: false,
  fgGenerator: 'fsr',        // fsr | afmf | xess | dlss
  fgMode: 'auto',            // auto | quality | balanced | performance

  // Anti-Lag
  antiLagEnabled: false,
  antiLagMode: 'anti-lag',   // anti-lag | anti-lag-plus

  // AFMF 2.0 (AMD Fluid Motion Frames)
  afmfEnabled: false,
  afmfMode: 'auto',          // auto | quality | balanced | performance

  // Radeon Boost
  boostEnabled: false,
  boostMinResolution: 0.5,   // 0.5 - 1.0

  // Radeon Chill
  chillEnabled: false,
  chillMinFps: 30,
  chillMaxFps: 144,

  // RSR (Radeon Super Resolution)
  rsrEnabled: false,
  rsrMode: 'auto',           // auto | quality | balanced | performance

  // SAM (Smart Access Memory)
  samEnabled: false,
}

/* ============================================================================
 * Profile Manager Class
 * ============================================================================ */

export class ProfileManager {
  private profiles: Profile[] = []
  private initialized = false
  private configPath = 'orbit-config.json'

  async initialize(config: { paths: { configDir: string } }): Promise<void> {
    if (this.initialized) return

    try {
      // Load profiles from Tauri backend
      this.profiles = await invoke<Profile[]>('get_profiles')
    } catch {
      // Fallback to localStorage
      const stored = localStorage.getItem('orbit-profiles')
      if (stored) {
        try {
          this.profiles = JSON.parse(stored)
        } catch {
          this.profiles = []
        }
      }
    }

    this.initialized = true
  }

  /* -------------------------------------------------------------------------
   * CRUD Operations
   * ---------------------------------------------------------------------- */

  async getAllProfiles(): Promise<Profile[]> {
    return [...this.profiles].sort((a, b) => a.name.localeCompare(b.name))
  }

  async getProfilesForGame(gameId: string): Promise<Profile[]> {
    return this.profiles
      .filter(p => p.gameId === gameId)
      .sort((a, b) => {
        // Default profile first
        if (a.isDefault && !b.isDefault) return -1
        if (!a.isDefault && b.isDefault) return 1
        return a.name.localeCompare(b.name)
      })
  }

  async getProfile(profileId: string): Promise<Profile | undefined> {
    return this.profiles.find(p => p.id === profileId)
  }

  async getDefaultProfile(gameId: string): Promise<Profile | undefined> {
    return this.profiles.find(p => p.gameId === gameId && p.isDefault)
  }

  async createProfile(data: Partial<Profile> & { gameId: string; name: string }): Promise<Profile> {
    const now = Date.now()
    const profile: Profile = {
      id: generateId('prof'),
      gameId: data.gameId,
      name: data.name,
      launchArgs: data.launchArgs ?? '',
      amdSettings: { ...DEFAULT_AMD_SETTINGS, ...data.amdSettings },
      envVars: data.envVars ?? {},
      workingDir: data.workingDir,
      priority: data.priority,
      affinity: data.affinity,
      isDefault: data.isDefault ?? false,
      createdAt: now,
      updatedAt: now,
      lastUsed: undefined,
      useCount: 0,
      tags: data.tags ?? [],
      description: data.description,
    }

    // If this is set as default, unset other defaults for this game
    if (profile.isDefault) {
      await this.unsetDefaultForGame(profile.gameId, profile.id)
    }

    this.profiles.push(profile)
    await this.save()
    return profile
  }

  async updateProfile(profileId: string, data: Partial<Profile>): Promise<Profile | null> {
    const index = this.profiles.findIndex(p => p.id === profileId)
    if (index === -1) return null

    const existing = this.profiles[index]
    const updated: Profile = {
      ...existing,
      ...data,
      amdSettings: { ...existing.amdSettings, ...data.amdSettings },
      updatedAt: Date.now(),
    }

    // Handle default profile change
    if (data.isDefault === true && !existing.isDefault) {
      await this.unsetDefaultForGame(existing.gameId, profileId)
    }

    this.profiles[index] = updated
    await this.save()
    return updated
  }

  async deleteProfile(profileId: string): Promise<boolean> {
    const index = this.profiles.findIndex(p => p.id === profileId)
    if (index === -1) return false

    const wasDefault = this.profiles[index].isDefault
    const gameId = this.profiles[index].gameId

    this.profiles.splice(index, 1)

    // If we deleted the default, promote another profile
    if (wasDefault) {
      const remaining = this.profiles.find(p => p.gameId === gameId)
      if (remaining) {
        remaining.isDefault = true
        remaining.updatedAt = Date.now()
      }
    }

    await this.save()
    return true
  }

  async setDefaultProfile(profileId: string): Promise<boolean> {
    const profile = this.profiles.find(p => p.id === profileId)
    if (!profile) return false

    await this.unsetDefaultForGame(profile.gameId, profileId)
    profile.isDefault = true
    profile.updatedAt = Date.now()
    await this.save()
    return true
  }

  private async unsetDefaultForGame(gameId: string, excludeId: string): Promise<void> {
    for (const p of this.profiles) {
      if (p.gameId === gameId && p.id !== excludeId && p.isDefault) {
        p.isDefault = false
        p.updatedAt = Date.now()
      }
    }
  }

  /* -------------------------------------------------------------------------
   * AMD Settings Helpers
   * ---------------------------------------------------------------------- */

  getDefaultAMDSettings(): ProfileAMDSettings {
    return { ...DEFAULT_AMD_SETTINGS }
  }

  getPresetAMDSettings(preset: 'quality' | 'performance' | 'competitive' | 'battery' | 'balanced'): ProfileAMDSettings {
    const base = { ...DEFAULT_AMD_SETTINGS }

    switch (preset) {
      case 'quality':
        return {
          ...base,
          fsrEnabled: true,
          fsrMode: 'quality',
          fgEnabled: true,
          fgGenerator: 'fsr',
          fgMode: 'quality',
          antiLagEnabled: true,
          antiLagMode: 'anti-lag-plus',
          afmfEnabled: true,
          afmfMode: 'quality',
          samEnabled: true,
        }
      case 'performance':
        return {
          ...base,
          fsrEnabled: true,
          fsrMode: 'performance',
          fgEnabled: true,
          fgGenerator: 'afmf',
          fgMode: 'performance',
          antiLagEnabled: true,
          antiLagMode: 'anti-lag-plus',
          afmfEnabled: true,
          afmfMode: 'performance',
          boostEnabled: true,
          boostMinResolution: 0.6,
          samEnabled: true,
        }
      case 'competitive':
        return {
          ...base,
          fsrEnabled: true,
          fsrMode: 'ultra-performance',
          antiLagEnabled: true,
          antiLagMode: 'anti-lag-plus',
          boostEnabled: true,
          boostMinResolution: 0.5,
          chillEnabled: true,
          chillMinFps: 144,
          chillMaxFps: 360,
          rsrEnabled: true,
          rsrMode: 'performance',
          samEnabled: true,
        }
      case 'battery':
        return {
          ...base,
          fsrEnabled: true,
          fsrMode: 'balanced',
          antiLagEnabled: true,
          antiLagMode: 'anti-lag',
          chillEnabled: true,
          chillMinFps: 30,
          chillMaxFps: 60,
          boostEnabled: false,
        }
      case 'balanced':
      default:
        return {
          ...base,
          fsrEnabled: true,
          fsrMode: 'balanced',
          fgEnabled: true,
          fgGenerator: 'fsr',
          fgMode: 'balanced',
          antiLagEnabled: true,
          antiLagMode: 'anti-lag-plus',
          afmfEnabled: true,
          afmfMode: 'balanced',
          samEnabled: true,
        }
    }
  }

  /* -------------------------------------------------------------------------
   * Import / Export
   * ---------------------------------------------------------------------- */

  async exportProfiles(options: ExportOptions = {}): Promise<string> {
    let profilesToExport = this.profiles

    if (options.gameId) {
      profilesToExport = this.profiles.filter(p => p.gameId === options.gameId)
    }

    const exportData = {
      version: 1,
      exportedAt: new Date().toISOString(),
      profileCount: profilesToExport.length,
      profiles: profilesToExport,
    }

    return JSON.stringify(exportData, null, 2)
  }

  async importProfiles(jsonString: string, options: ImportOptions = {}): Promise<{ imported: number; skipped: number; errors: string[] }> {
    const result = { imported: 0, skipped: 0, errors: [] as string[] }

    try {
      const data = JSON.parse(jsonString)

      if (!data.profiles || !Array.isArray(data.profiles)) {
        throw new Error('Invalid profile data format')
      }

      for (const profile of data.profiles) {
        try {
          // Validate required fields
          if (!profile.id || !profile.gameId || !profile.name) {
            result.errors.push(`Skipping profile with missing required fields: ${profile.name ?? 'unknown'}`)
            result.skipped++
            continue
          }

          // Check for existing profile
          const existingIndex = this.profiles.findIndex(p => p.id === profile.id)
          const gameIdExists = this.profiles.some(p => p.gameId === profile.gameId && p.name === profile.name)

          if (existingIndex >= 0) {
            if (options.replace) {
              // Replace existing
              this.profiles[existingIndex] = {
                ...profile,
                updatedAt: Date.now(),
              }
              result.imported++
            } else if (options.merge) {
              // Skip duplicate
              result.skipped++
            } else {
              // Create new with new ID
              const newProfile = {
                ...profile,
                id: generateId('prof'),
                createdAt: Date.now(),
                updatedAt: Date.now(),
              }
              this.profiles.push(newProfile)
              result.imported++
            }
          } else if (gameIdExists && !options.replace) {
            // Same game, same name - treat as duplicate
            if (options.merge) {
              result.skipped++
            } else {
              const newProfile = {
                ...profile,
                id: generateId('prof'),
                createdAt: Date.now(),
                updatedAt: Date.now(),
              }
              this.profiles.push(newProfile)
              result.imported++
            }
          } else {
            // New profile
            this.profiles.push({
              ...profile,
              updatedAt: Date.now(),
            })
            result.imported++
          }
        } catch (e) {
          result.errors.push(`Error importing profile ${profile.name}: ${e}`)
          result.skipped++
        }
      }

      await this.save()
      return result
    } catch (e) {
      throw new Error(`Failed to parse profile data: ${e}`)
    }
  }

  /* -------------------------------------------------------------------------
   * Profile Templates / Quick Create
   * ---------------------------------------------------------------------- */

  async createProfileFromPreset(
    gameId: string,
    name: string,
    preset: 'quality' | 'performance' | 'competitive' | 'battery' | 'balanced'
  ): Promise<Profile> {
    const amdSettings = this.getPresetAMDSettings(preset)
    return this.createProfile({ gameId, name, amdSettings })
  }

  async duplicateProfile(profileId: string, newName: string): Promise<Profile | null> {
    const source = await this.getProfile(profileId)
    if (!source) return null

    return this.createProfile({
      gameId: source.gameId,
      name: newName,
      launchArgs: source.launchArgs,
      amdSettings: { ...source.amdSettings },
      isDefault: false,
    })
  }

  /* -------------------------------------------------------------------------
   * Persistence
   * ---------------------------------------------------------------------- */

  private async save(): Promise<void> {
    try {
      await invoke('save_profiles', { profiles: this.profiles })
    } catch {
      // Fallback to localStorage
      localStorage.setItem('orbit-profiles', JSON.stringify(this.profiles))
    }
  }

  async clearAllProfiles(): Promise<void> {
    this.profiles = []
    await this.save()
  }

  /* -------------------------------------------------------------------------
   * Validation
   * ---------------------------------------------------------------------- */

  validateProfile(profile: Partial<Profile>): { valid: boolean; errors: string[] } {
    const errors: string[] = []

    if (!profile.name || profile.name.trim().length === 0) {
      errors.push('Profile name is required')
    }

    if (profile.name && profile.name.length > 64) {
      errors.push('Profile name must be 64 characters or less')
    }

    if (!profile.gameId) {
      errors.push('Game ID is required')
    }

    if (profile.launchArgs && profile.launchArgs.length > 2048) {
      errors.push('Launch arguments must be 2048 characters or less')
    }

    // Validate AMD settings
    if (profile.amdSettings) {
      const amd = profile.amdSettings

      if (amd.fsrEnabled && !['auto', 'quality', 'balanced', 'performance', 'ultra-performance'].includes(amd.fsrMode ?? '')) {
        errors.push('Invalid FSR mode')
      }

      if (amd.fgEnabled && !['fsr', 'afmf', 'xess', 'dlss'].includes(amd.fgGenerator ?? '')) {
        errors.push('Invalid Frame Generation generator')
      }

      if (amd.fgEnabled && !['auto', 'quality', 'balanced', 'performance'].includes(amd.fgMode ?? '')) {
        errors.push('Invalid Frame Generation mode')
      }

      if (amd.antiLagEnabled && !['anti-lag', 'anti-lag-plus'].includes(amd.antiLagMode ?? '')) {
        errors.push('Invalid Anti-Lag mode')
      }

      if (amd.afmfEnabled && !['auto', 'quality', 'balanced', 'performance'].includes(amd.afmfMode ?? '')) {
        errors.push('Invalid AFMF mode')
      }

      if (amd.boostEnabled && ((amd.boostMinResolution ?? 0) < 0.5 || (amd.boostMinResolution ?? 0) > 1.0)) {
        errors.push('Boost min resolution must be between 0.5 and 1.0')
      }

      if (amd.chillEnabled) {
        if ((amd.chillMinFps ?? 0) < 10 || (amd.chillMinFps ?? 0) > 360) {
          errors.push('Chill min FPS must be between 10 and 360')
        }
        if ((amd.chillMaxFps ?? 0) < 10 || (amd.chillMaxFps ?? 0) > 360) {
          errors.push('Chill max FPS must be between 10 and 360')
        }
        if ((amd.chillMinFps ?? 0) >= (amd.chillMaxFps ?? 0)) {
          errors.push('Chill min FPS must be less than max FPS')
        }
      }

      if (amd.rsrEnabled && !['auto', 'quality', 'balanced', 'performance'].includes(amd.rsrMode ?? '')) {
        errors.push('Invalid RSR mode')
      }
    }

    return { valid: errors.length === 0, errors }
  }
}

/* ============================================================================
 * Singleton Instance
 * ============================================================================ */

let profileManagerInstance: ProfileManager | null = null

export function getProfileManager(): ProfileManager {
  if (!profileManagerInstance) {
    profileManagerInstance = new ProfileManager()
  }
  return profileManagerInstance
}