/**
 * Orbit Launch Menu — Console-style Game Launcher
 * Xbox/PS5 style dashboard with game library, profiles, and AMD settings
 */

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { open } from '@tauri-apps/plugin-dialog'
import { esc, formatDuration } from './main'
import { icons } from './controls'
import { t, setLanguage } from './i18n'
import type { Config, Profile, GameLibraryEntry, LaunchOptions } from './types'
import { ProfileManager } from './profile-manager'
import { BootAnimation } from './boot-animation'
import { ControllerInput, getInputManager, type ControllerAction, type InputManager } from './controller-input'
import './launch-menu.css'

/* ============================================================================
 * Types
 * ============================================================================ */

export interface LaunchMenuState {
  games: GameLibraryEntry[]
  profiles: Profile[]
  selectedGameIndex: number
  selectedProfileIndex: number
  view: 'library' | 'profile' | 'arguments' | 'settings'
  searchQuery: string
  filter: 'all' | 'recent' | 'favorites' | 'genre'
  sortBy: 'name' | 'lastPlayed' | 'playtime' | 'genre'
  genreFilter: string
}

const DEFAULT_STATE: LaunchMenuState = {
  games: [],
  profiles: [],
  selectedGameIndex: 0,
  selectedProfileIndex: 0,
  view: 'library',
  searchQuery: '',
  filter: 'all',
  sortBy: 'name',
  genreFilter: '',
}

/* ============================================================================
 * Launch Menu Class
 * ============================================================================ */

export class LaunchMenu {
  private state: LaunchMenuState = { ...DEFAULT_STATE }
  private element: HTMLElement | null = null
  private config: Config | null = null
  private profileManager: ProfileManager
  public bootAnimation: BootAnimation
  private controller: InputManager | null = null
  private focusableElements: HTMLElement[] = []
  private focusedIndex = 0
  private isControllerMode = false
  private animationFrameId: number | null = null
  private unlistenGamepad: (() => void) | null = null

  constructor() {
    this.profileManager = new ProfileManager()
    this.bootAnimation = new BootAnimation()
  }

  async initialize(config: Config): Promise<void> {
    this.config = config
    await this.profileManager.initialize(config)
    await this.loadGames()
    await this.loadProfiles()
    this.createUI()
    this.bindEvents()
    this.setupController()
    this.render()
  }

  private async loadGames(): Promise<void> {
    try {
      const games = await invoke<GameLibraryEntry[]>('get_game_library')
      this.state.games = games
    } catch {
      // Fallback: scan game directory for installed games
      this.state.games = await this.scanGameDirectory()
    }
    this.sortAndFilterGames()
  }

  private async scanGameDirectory(): Promise<GameLibraryEntry[]> {
    if (!this.config?.paths.gameDir) return []
    try {
      const entries = await invoke<GameLibraryEntry[]>('scan_game_directory', {
        gameDir: this.config.paths.gameDir,
      })
      return entries
    } catch {
      return []
    }
  }

  private async loadProfiles(): Promise<void> {
    this.state.profiles = await this.profileManager.getAllProfiles()
  }

  private sortAndFilterGames(): void {
    let games = [...this.state.games]

    // Search filter
    if (this.state.searchQuery) {
      const q = this.state.searchQuery.toLowerCase()
      games = games.filter(g =>
        g.name.toLowerCase().includes(q) ||
        g.genre?.toLowerCase().includes(q) ||
        g.executable?.toLowerCase().includes(q)
      )
    }

    // Filter by category
    switch (this.state.filter) {
      case 'recent':
        games = games.filter(g => g.lastPlayed).sort((a, b) => (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0))
        break
      case 'favorites':
        games = games.filter(g => g.favorite)
        break
      case 'genre':
        if (this.state.genreFilter) {
          games = games.filter(g => g.genre === this.state.genreFilter)
        }
        break
    }

    // Sort
    games.sort((a, b) => {
      switch (this.state.sortBy) {
        case 'lastPlayed':
          return (b.lastPlayed ?? 0) - (a.lastPlayed ?? 0)
        case 'playtime':
          return (b.playtime ?? 0) - (a.playtime ?? 0)
        case 'genre':
          return (a.genre ?? '').localeCompare(b.genre ?? '')
        case 'name':
        default:
          return a.name.localeCompare(b.name)
      }
    })

    this.state.games = games
    // Clamp selection
    this.state.selectedGameIndex = Math.min(this.state.selectedGameIndex, games.length - 1)
    if (this.state.selectedGameIndex < 0) this.state.selectedGameIndex = 0
  }

  private createUI(): void {
    const app = document.getElementById('app')
    if (!app) return

    app.innerHTML = `
      <div class="launch-menu" id="launch-menu">
        <!-- Boot Animation Overlay -->
        <div class="boot-overlay" id="boot-overlay"></div>

        <!-- Header / Top Bar -->
        <header class="lm-header">
          <div class="lm-brand">
            <svg class="lm-logo" viewBox="0 0 32 32" fill="none" aria-hidden="true">
              <circle cx="16" cy="16" r="14" stroke="currentColor" stroke-width="2"/>
              <path d="M10 16 L16 22 L22 10" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/>
            </svg>
            <span class="lm-title">Orbit</span>
          </div>
          <div class="lm-search" role="search">
            <svg class="lm-search-icon" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
              <circle cx="7" cy="7" r="4.5"/>
              <path d="M11 11 L14 14" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>
            </svg>
            <input type="search" class="lm-search-input" id="lm-search-input" placeholder="Search games..." aria-label="Search games" autocomplete="off" spellcheck="false">
            <button type="button" class="lm-search-clear" id="lm-search-clear" aria-label="Clear search">${icons.close}</button>
          </div>
          <div class="lm-header-actions">
            <button type="button" class="lm-btn lm-btn-ghost" id="lm-filter-btn" aria-haspopup="listbox" aria-label="Filter and sort">
              ${icons.chevron} Filter
            </button>
            <button type="button" class="lm-btn lm-btn-ghost" id="lm-settings-btn" aria-label="Settings">
              ${icons.settings}
            </button>
            <button type="button" class="lm-btn lm-btn-ghost" id="lm-power-btn" aria-label="Power options">
              ${icons.stop}
            </button>
          </div>
        </header>

        <!-- Filter/Sort Dropdown -->
        <div class="lm-dropdown hidden" id="lm-filter-dropdown" role="listbox" aria-label="Filter and sort options">
          <div class="lm-dropdown-section">
            <h3>Filter</h3>
            <button type="button" class="lm-dropdown-item ${this.state.filter === 'all' ? 'active' : ''}" data-filter="all" role="option">All Games</button>
            <button type="button" class="lm-dropdown-item ${this.state.filter === 'recent' ? 'active' : ''}" data-filter="recent" role="option">Recently Played</button>
            <button type="button" class="lm-dropdown-item ${this.state.filter === 'favorites' ? 'active' : ''}" data-filter="favorites" role="option">Favorites</button>
            <div class="lm-dropdown-divider"></div>
            <h3>Sort By</h3>
            <button type="button" class="lm-dropdown-item ${this.state.sortBy === 'name' ? 'active' : ''}" data-sort="name" role="option">Name (A-Z)</button>
            <button type="button" class="lm-dropdown-item ${this.state.sortBy === 'lastPlayed' ? 'active' : ''}" data-sort="lastPlayed" role="option">Last Played</button>
            <button type="button" class="lm-dropdown-item ${this.state.sortBy === 'playtime' ? 'active' : ''}" data-sort="playtime" role="option">Playtime</button>
            <button type="button" class="lm-dropdown-item ${this.state.sortBy === 'genre' ? 'active' : ''}" data-sort="genre" role="option">Genre</button>
          </div>
        </div>

        <!-- Main Content Area -->
        <main class="lm-main">
          <!-- Sidebar: Categories / Genres -->
          <aside class="lm-sidebar" aria-label="Categories">
            <nav class="lm-categories" role="navigation">
              <button type="button" class="lm-category ${this.state.filter === 'all' ? 'active' : ''}" data-category="all" role="tab">
                <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="2" y="2" width="12" height="12" rx="2"/></svg>
                <span>All Games</span>
                <span class="lm-category-count">${this.state.games.length}</span>
              </button>
              <button type="button" class="lm-category ${this.state.filter === 'recent' ? 'active' : ''}" data-category="recent" role="tab">
                <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><circle cx="8" cy="8" r="6"/><path d="M8 4v4l3 3"/></svg>
                <span>Recent</span>
                <span class="lm-category-count">${this.state.games.filter(g => g.lastPlayed).length}</span>
              </button>
              <button type="button" class="lm-category ${this.state.filter === 'favorites' ? 'active' : ''}" data-category="favorites" role="tab">
                <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M8 2.5l2.5 4.5 5 1-3.5 3.5 1.5 5L8 11.5 4.5 14.5l1.5-5L2 8l5-1Z"/></svg>
                <span>Favorites</span>
                <span class="lm-category-count">${this.state.games.filter(g => g.favorite).length}</span>
              </button>
              <div class="lm-category-divider"></div>
              <div class="lm-genres" id="lm-genres" role="tablist" aria-label="Genres"></div>
            </nav>
            <div class="lm-sidebar-footer">
              <button type="button" class="lm-btn lm-btn-secondary" id="lm-add-game-btn">${icons.folder}<span>Add Game</span></button>
              <button type="button" class="lm-btn lm-btn-secondary" id="lm-refresh-btn">${icons.refresh}<span>Refresh</span></button>
            </div>
          </aside>

          <!-- Game Grid / Detail View -->
          <section class="lm-content" id="lm-content" role="main">
            <!-- Library Grid View -->
            <div class="lm-view lm-library-view" id="lm-library-view" data-view="library">
              <div class="lm-grid-header">
                <h2 class="lm-section-title" id="lm-grid-title">All Games</h2>
                <div class="lm-view-options">
                  <button type="button" class="lm-btn lm-btn-icon ${this.state.view === 'library' ? 'active' : ''}" data-view="grid" aria-label="Grid view" title="Grid View">
                    <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="1" y="1" width="6" height="6" rx="1"/><rect x="9" y="1" width="6" height="6" rx="1"/><rect x="1" y="9" width="6" height="6" rx="1"/><rect x="9" y="9" width="6" height="6" rx="1"/></svg>
                  </button>
                  <button type="button" class="lm-btn lm-btn-icon" data-view="list" aria-label="List view" title="List View">
                    <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="1" y="2" width="14" height="3" rx="0.5"/><rect x="1" y="6.5" width="14" height="3" rx="0.5"/><rect x="1" y="11" width="14" height="3" rx="0.5"/></svg>
                  </button>
                </div>
              </div>
              <div class="lm-game-grid" id="lm-game-grid" role="list" aria-label="Game library"></div>
              <div class="lm-empty-state hidden" id="lm-empty-state">
                <svg viewBox="0 0 64 64" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="8" y="8" width="48" height="48" rx="8"/><path d="M24 24h16M32 16v16M16 40h32"/></svg>
                <h3>No games found</h3>
                <p>Add a game to get started</p>
                <button type="button" class="lm-btn lm-btn-primary" id="lm-empty-add-btn">${icons.folder}<span>Add Game</span></button>
              </div>
            </div>

            <!-- Game Detail / Profile View -->
            <div class="lm-view hidden" id="lm-profile-view" data-view="profile">
              <div class="lm-detail-header">
                <button type="button" class="lm-btn lm-btn-ghost lm-back-btn" id="lm-back-btn" aria-label="Back to library">${icons.arrowRight}</button>
                <div class="lm-detail-cover" id="lm-detail-cover"></div>
                <div class="lm-detail-info">
                  <h2 class="lm-detail-title" id="lm-detail-title"></h2>
                  <p class="lm-detail-meta" id="lm-detail-meta"></p>
                  <div class="lm-detail-stats" id="lm-detail-stats"></div>
                </div>
              </div>
              <div class="lm-detail-actions">
                <button type="button" class="lm-btn lm-btn-primary lm-btn-lg" id="lm-play-btn">
                  <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M4 2.8a.6.6 0 0 1 .9-.52l8.1 4.8a.6.6 0 0 1 0 1.04l-8.1 4.8a.6.6 0 0 1-.9-.52V2.8Z"/></svg>
                  <span>Play</span>
                </button>
                <button type="button" class="lm-btn lm-btn-secondary" id="lm-profile-btn" aria-label="Manage profiles">
                  ${icons.settings}<span>Profiles</span>
                </button>
                <button type="button" class="lm-btn lm-btn-ghost" id="lm-arguments-btn" aria-label="Launch arguments">
                  ${icons.chevron}<span>Arguments</span>
                </button>
                <button type="button" class="lm-btn lm-btn-ghost" id="lm-favorite-btn" aria-label="Toggle favorite">
                  <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M8 2.5l2.5 4.5 5 1-3.5 3.5 1.5 5L8 11.5 4.5 14.5l1.5-5L2 8l5-1Z"/></svg>
                  <span class="lm-favorite-text">Favorite</span>
                </button>
              </div>
              <div class="lm-profile-list" id="lm-profile-list" role="list" aria-label="Game profiles"></div>
            </div>

            <!-- Launch Arguments Editor -->
            <div class="lm-view hidden" id="lm-arguments-view" data-view="arguments">
              <div class="lm-detail-header">
                <button type="button" class="lm-btn lm-btn-ghost lm-back-btn" id="lm-args-back-btn" aria-label="Back">${icons.arrowRight}</button>
                <div class="lm-detail-info">
                  <h2 class="lm-detail-title">Launch Arguments</h2>
                  <p class="lm-detail-meta">Customize launch parameters for <span id="lm-args-game-name"></span></p>
                </div>
              </div>
              <div class="lm-arguments-editor">
                <div class="lm-arg-section">
                  <h3>Global Arguments</h3>
                  <textarea class="lm-arg-input" id="lm-global-args" placeholder="Global launch arguments (applied to all profiles)" spellcheck="false" aria-label="Global launch arguments"></textarea>
                </div>
                <div class="lm-arg-section">
                  <h3>Profile Arguments</h3>
                  <select class="lm-select" id="lm-args-profile-select" aria-label="Select profile to edit arguments">
                    <option value="">Select a profile...</option>
                  </select>
                  <textarea class="lm-arg-input" id="lm-profile-args" placeholder="Profile-specific launch arguments" spellcheck="false" aria-label="Profile launch arguments" disabled></textarea>
                </div>
                <div class="lm-arg-section">
                  <h3>Per-Game Overrides</h3>
                  <div class="lm-arg-overrides" id="lm-arg-overrides"></div>
                  <button type="button" class="lm-btn lm-btn-secondary" id="lm-add-override">${icons.add}<span>Add Override</span></button>
                </div>
                <div class="lm-arg-actions">
                  <button type="button" class="lm-btn lm-btn-secondary" id="lm-args-cancel">Cancel</button>
                  <button type="button" class="lm-btn lm-btn-primary" id="lm-args-save">Save Arguments</button>
                </div>
              </div>
            </div>
          </section>
        </main>

        <!-- Footer / Status Bar -->
        <footer class="lm-footer" role="status" aria-live="polite">
          <div class="lm-footer-left">
            <span class="lm-controller-hint" id="lm-controller-hint">
              <kbd>↑↓←→</kbd> Navigate  <kbd>A</kbd> Select  <kbd>B</kbd> Back  <kbd>☰</kbd> Menu
            </span>
          </div>
          <div class="lm-footer-center">
            <span class="lm-status" id="lm-status">Ready</span>
          </div>
          <div class="lm-footer-right">
            <span class="lm-version">Orbit v1.0.0</span>
          </div>
        </footer>

        <!-- Profile Editor Modal -->
        <dialog class="lm-modal" id="lm-profile-modal" role="dialog" aria-modal="true" aria-labelledby="lm-profile-modal-title">
          <div class="lm-modal-backdrop" data-action="close-modal"></div>
          <div class="lm-modal-content">
            <header class="lm-modal-header">
              <h2 id="lm-profile-modal-title">Create Profile</h2>
              <button type="button" class="lm-modal-close" data-action="close-modal" aria-label="Close">${icons.close}</button>
            </header>
            <form class="lm-modal-body" id="lm-profile-form">
              <div class="lm-form-group">
                <label for="lm-profile-name">Profile Name</label>
                <input type="text" id="lm-profile-name" class="lm-input" placeholder="e.g., Competitive, Quality, Battery Saver" required aria-required="true">
              </div>
              <div class="lm-form-group">
                <label>AMD Settings</label>
                <div class="lm-profile-amd-settings" id="lm-profile-amd-settings"></div>
              </div>
              <div class="lm-form-group">
                <label for="lm-profile-args">Launch Arguments</label>
                <textarea id="lm-profile-args" class="lm-input lm-textarea" placeholder="Additional launch arguments" rows="3"></textarea>
              </div>
            </form>
            <footer class="lm-modal-footer">
              <button type="button" class="lm-btn lm-btn-secondary" data-action="close-modal">Cancel</button>
              <button type="button" class="lm-btn lm-btn-primary" id="lm-profile-save">Save Profile</button>
            </footer>
          </div>
        </dialog>

        <!-- Confirmation Modal -->
        <dialog class="lm-modal" id="lm-confirm-modal" role="dialog" aria-modal="true" aria-labelledby="lm-confirm-title">
          <div class="lm-modal-backdrop" data-action="close-confirm"></div>
          <div class="lm-modal-content lm-modal-sm">
            <header class="lm-modal-header">
              <h2 id="lm-confirm-title">Confirm</h2>
            </header>
            <div class="lm-modal-body" id="lm-confirm-body"></div>
            <footer class="lm-modal-footer">
              <button type="button" class="lm-btn lm-btn-secondary" data-action="close-confirm">Cancel</button>
              <button type="button" class="lm-btn lm-btn-danger" id="lm-confirm-ok">Confirm</button>
            </footer>
          </div>
        </dialog>

        <!-- Import/Export Modal -->
        <dialog class="lm-modal" id="lm-ie-modal" role="dialog" aria-modal="true" aria-labelledby="lm-ie-title">
          <div class="lm-modal-backdrop" data-action="close-ie"></div>
          <div class="lm-modal-content">
            <header class="lm-modal-header">
              <h2 id="lm-ie-title">Import / Export Profiles</h2>
              <button type="button" class="lm-modal-close" data-action="close-ie" aria-label="Close">${icons.close}</button>
            </header>
            <div class="lm-modal-body">
              <div class="lm-ie-tabs" role="tablist">
                <button type="button" class="lm-ie-tab active" role="tab" data-ie-tab="export">Export</button>
                <button type="button" class="lm-ie-tab" role="tab" data-ie-tab="import">Import</button>
              </div>
              <div class="lm-ie-panel active" data-ie-panel="export">
                <p>Export profiles to a JSON file for backup or sharing.</p>
                <div class="lm-ie-options">
                  <label class="lm-checkbox"><input type="checkbox" id="lm-export-all" checked><span>Export all profiles</span></label>
                  <label class="lm-checkbox"><input type="checkbox" id="lm-export-game" disabled><span>Export current game only</span></label>
                </div>
                <button type="button" class="lm-btn lm-btn-primary" id="lm-export-btn">${icons.download}<span>Export to File</span></button>
              </div>
              <div class="lm-ie-panel" data-ie-panel="import">
                <p>Import profiles from a JSON file.</p>
                <div class="lm-ie-options">
                  <label class="lm-checkbox"><input type="checkbox" id="lm-import-merge"><span>Merge with existing (skip duplicates)</span></label>
                  <label class="lm-checkbox"><input type="checkbox" id="lm-import-replace"><span>Replace existing profiles</span></label>
                </div>
                <button type="button" class="lm-btn lm-btn-primary" id="lm-import-btn">${icons.upload}<span>Import from File</span></button>
              </div>
            </div>
            <footer class="lm-modal-footer">
              <button type="button" class="lm-btn lm-btn-secondary" data-action="close-ie">Done</button>
            </footer>
          </div>
        </dialog>
      </div>
    `

    this.element = document.getElementById('launch-menu')
    this.cacheFocusableElements()
    this.populateGenres()
  }

  private populateGenres(): void {
    const genresContainer = document.getElementById('lm-genres')
    if (!genresContainer) return

    const genres = [...new Set(this.state.games.map(g => g.genre).filter(Boolean))].sort()
    genresContainer.innerHTML = genres.map(genre => `
      <button type="button" class="lm-category ${this.state.genreFilter === genre ? 'active' : ''}" data-category="genre" data-genre="${esc(genre)}" role="tab">
        <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><path d="M4 12l4-8 4 8M4 12h8"/></svg>
        <span>${esc(genre)}</span>
        <span class="lm-category-count">${this.state.games.filter(g => g.genre === genre).length}</span>
      </button>
    `).join('')
  }

  private bindEvents(): void {
    if (!this.element) return

    // Search input
    const searchInput = document.getElementById('lm-search-input') as HTMLInputElement
    const searchClear = document.getElementById('lm-search-clear')
    searchInput?.addEventListener('input', (e) => {
      this.state.searchQuery = (e.target as HTMLInputElement).value
      this.sortAndFilterGames()
      this.render()
      searchClear!.classList.toggle('hidden', !this.state.searchQuery)
    })
    searchClear?.addEventListener('click', () => {
      searchInput!.value = ''
      this.state.searchQuery = ''
      this.sortAndFilterGames()
      this.render()
      searchClear.classList.add('hidden')
      searchInput!.focus()
    })

    // Filter dropdown
    const filterBtn = document.getElementById('lm-filter-btn')
    const filterDropdown = document.getElementById('lm-filter-dropdown')
    filterBtn?.addEventListener('click', (e) => {
      e.stopPropagation()
      filterDropdown!.classList.toggle('hidden')
      this.positionDropdown(filterBtn!, filterDropdown!)
    })
    filterDropdown?.addEventListener('click', (e) => {
      const target = e.target as HTMLElement
      const item = target.closest('.lm-dropdown-item') as HTMLElement | null
      if (!item) return
      if (item.dataset.filter) {
        this.state.filter = item.dataset.filter as LaunchMenuState['filter']
        this.state.genreFilter = ''
      } else if (item.dataset.sort) {
        this.state.sortBy = item.dataset.sort as LaunchMenuState['sortBy']
      }
      this.sortAndFilterGames()
      this.render()
      filterDropdown.classList.add('hidden')
    })
    document.addEventListener('click', () => filterDropdown?.classList.add('hidden'))

    // Category navigation
    this.element.addEventListener('click', (e) => {
      const target = e.target as HTMLElement
      const category = target.closest('.lm-category') as HTMLElement | null
      if (category) {
        const cat = category.dataset.category
        if (cat === 'genre') {
          this.state.filter = 'genre'
          this.state.genreFilter = category.dataset.genre ?? ''
        } else {
          this.state.filter = cat as LaunchMenuState['filter']
          this.state.genreFilter = ''
        }
        this.state.selectedGameIndex = 0
        this.sortAndFilterGames()
        this.render()
        this.updateFocus()
      }
    })

    // View toggle
    this.element.addEventListener('click', (e) => {
      const target = e.target as HTMLElement
      const viewBtn = target.closest('[data-view]') as HTMLElement | null
      if (viewBtn && viewBtn.dataset.view) {
        const view = viewBtn.dataset.view as 'library' | 'profile' | 'arguments'
        this.switchView(view)
      }
    })

    // Game grid clicks
    this.element.addEventListener('click', (e) => {
      const target = e.target as HTMLElement
      const gameCard = target.closest('.lm-game-card') as HTMLElement | null
      if (gameCard) {
        const index = Number(gameCard.dataset.index)
        if (!isNaN(index)) {
          this.selectGame(index)
        }
      }
    })

    // Play button
    document.getElementById('lm-play-btn')?.addEventListener('click', () => this.launchGame())

    // Profile button
    document.getElementById('lm-profile-btn')?.addEventListener('click', () => this.switchView('profile'))

    // Arguments button
    document.getElementById('lm-arguments-btn')?.addEventListener('click', () => this.switchView('arguments'))

    // Favorite toggle
    document.getElementById('lm-favorite-btn')?.addEventListener('click', () => this.toggleFavorite())

    // Back buttons
    document.getElementById('lm-back-btn')?.addEventListener('click', () => this.switchView('library'))
    document.getElementById('lm-args-back-btn')?.addEventListener('click', () => this.switchView('profile'))

    // Add game
    document.getElementById('lm-add-game-btn')?.addEventListener('click', () => this.addGame())
    document.getElementById('lm-empty-add-btn')?.addEventListener('click', () => this.addGame())

    // Refresh
    document.getElementById('lm-refresh-btn')?.addEventListener('click', () => this.refreshGames())

    // Arguments editor
    document.getElementById('lm-args-save')?.addEventListener('click', () => this.saveArguments())
    document.getElementById('lm-args-cancel')?.addEventListener('click', () => this.switchView('profile'))
    document.getElementById('lm-args-profile-select')?.addEventListener('change', (e) => this.onArgsProfileChange(e))

    // Profile management
    document.getElementById('lm-profile-save')?.addEventListener('click', () => this.saveProfile())
    document.querySelectorAll('[data-action="close-modal"]').forEach(btn =>
      btn.addEventListener('click', () => this.closeModal('lm-profile-modal'))
    )
    document.querySelectorAll('[data-action="close-confirm"]').forEach(btn =>
      btn.addEventListener('click', () => this.closeModal('lm-confirm-modal'))
    )
    document.querySelectorAll('[data-action="close-ie"]').forEach(btn =>
      btn.addEventListener('click', () => this.closeModal('lm-ie-modal'))
    )

    // Import/Export tabs
    this.element.querySelectorAll('.lm-ie-tab').forEach((tab: Element) => {
      const ht = tab as HTMLElement
      ht.addEventListener('click', () => this.switchIETab(ht.dataset.ieTab as 'export' | 'import'))
    })
    document.getElementById('lm-export-btn')?.addEventListener('click', () => this.exportProfiles())
    document.getElementById('lm-import-btn')?.addEventListener('click', () => this.importProfiles())

    // Settings button
    document.getElementById('lm-settings-btn')?.addEventListener('click', () => {
      // Navigate to main settings tab
      window.dispatchEvent(new CustomEvent('orbit:navigate', { detail: { tab: 'Settings' } }))
    })

    // Keyboard navigation
    document.addEventListener('keydown', (e) => this.handleKeyboard(e))

    // Gamepad events
    this.bindGamepadEvents()

    // Window events
    window.addEventListener('resize', () => this.positionDropdown(filterBtn!, filterDropdown!))
    window.addEventListener('focus', () => this.cacheFocusableElements())
  }

  private bindGamepadEvents(): void {
    window.addEventListener('gamepadconnected', (e) => {
      this.isControllerMode = true
      this.updateControllerHint()
      this.controller = getInputManager()
      this.controller.onAction = (action: ControllerAction) => this.handleControllerAction(action)
      this.controller.startPolling()
    })

    window.addEventListener('gamepaddisconnected', () => {
      const gamepads = navigator.getGamepads()
      if (!Array.from(gamepads).some(gp => gp)) {
        this.isControllerMode = false
        this.updateControllerHint()
        this.controller?.stopPolling()
        this.controller = null
      }
    })
  }

  private handleControllerAction(action: ControllerAction): void {
    switch (action) {
      case 'up':
        this.navigateFocus('up')
        break
      case 'down':
        this.navigateFocus('down')
        break
      case 'left':
        this.navigateFocus('left')
        break
      case 'right':
        this.navigateFocus('right')
        break
      case 'select':
        this.activateFocused()
        break
      case 'back':
        this.handleBack()
        break
      case 'menu':
        this.toggleOverlay()
        break
      case 'triggerLeft':
        this.adjustSlider(-1)
        break
      case 'triggerRight':
        this.adjustSlider(1)
        break
    }
  }

  private navigateFocus(direction: 'up' | 'down' | 'left' | 'right'): void {
    if (!this.element) return

    const focused = document.activeElement as HTMLElement
    if (!focused || !this.element.contains(focused)) {
      this.focusFirst()
      return
    }

    // Find next focusable element in direction
    const rect = focused.getBoundingClientRect()
    const centerX = rect.left + rect.width / 2
    const centerY = rect.top + rect.height / 2

    let best: HTMLElement | null = null
    let bestDistance = Infinity

    for (const el of this.focusableElements) {
      const isDisabled = (el as HTMLButtonElement | HTMLInputElement | HTMLSelectElement | HTMLTextAreaElement).disabled
      if (el === focused || isDisabled || el.hidden || el.offsetParent === null) continue
      const r = el.getBoundingClientRect()
      const cx = r.left + r.width / 2
      const cy = r.top + r.height / 2

      let dx = cx - centerX
      let dy = cy - centerY

      switch (direction) {
        case 'up':
          if (dy >= -5) continue
          break
        case 'down':
          if (dy <= 5) continue
          break
        case 'left':
          if (dx >= -5) continue
          break
        case 'right':
          if (dx <= 5) continue
          break
      }

      const distance = Math.sqrt(dx * dx + dy * dy)
      if (distance < bestDistance) {
        bestDistance = distance
        best = el
      }
    }

    if (best) {
      best.focus({ preventScroll: true })
      best.scrollIntoView({ behavior: 'smooth', block: 'nearest', inline: 'nearest' })
    }
  }

  private activateFocused(): void {
    const focused = document.activeElement as HTMLElement
    if (!focused) return
    focused.click()
  }

  private handleBack(): void {
    switch (this.state.view) {
      case 'library':
        // Could minimize or show power menu
        break
      case 'profile':
      case 'arguments':
        this.switchView('library')
        break
    }
  }

  private toggleOverlay(): void {
    // Toggle AMD settings overlay or similar
    window.dispatchEvent(new CustomEvent('orbit:toggle-amd-overlay'))
  }

  private adjustSlider(delta: number): void {
    const focused = document.activeElement as HTMLInputElement
    if (focused?.type === 'range') {
      const step = Number(focused.step) || 1
      const value = Number(focused.value) + delta * step
      const min = Number(focused.min)
      const max = Number(focused.max)
      focused.value = String(Math.max(min, Math.min(max, value)))
      focused.dispatchEvent(new Event('input', { bubbles: true }))
    }
  }

  private focusFirst(): void {
    if (this.focusableElements.length > 0) {
      this.focusableElements[0].focus({ preventScroll: true })
    }
  }

  private handleKeyboard(e: KeyboardEvent): void {
    // Don't handle if typing in input
    const target = e.target as HTMLElement
    if (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable) {
      if (e.key === 'Escape') {
        target.blur()
      }
      return
    }

    // Global shortcuts
    if (e.key === 'Escape') {
      this.handleBack()
      this.closeAllModals()
      return
    }

    if (e.key === '/') {
      e.preventDefault()
      const searchInput = document.getElementById('lm-search-input') as HTMLInputElement
      searchInput?.focus()
      return
    }

    // Arrow navigation when not in input
    if (!this.isControllerMode && ['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight'].includes(e.key)) {
      e.preventDefault()
      this.navigateFocus(e.key.replace('Arrow', '').toLowerCase() as 'up' | 'down' | 'left' | 'right')
    }

    if (e.key === 'Enter' || e.key === ' ') {
      const focused = document.activeElement as HTMLElement
      if (focused && focused.tagName === 'BUTTON') {
        e.preventDefault()
        focused.click()
      }
    }
  }

  private switchView(view: 'library' | 'profile' | 'arguments'): void {
    this.state.view = view

    // Hide all views
    document.querySelectorAll('.lm-view').forEach(v => v.classList.add('hidden'))
    document.querySelectorAll('.lm-view-btn').forEach(b => b.classList.remove('active'))

    // Show selected view
    const viewEl = document.getElementById(`lm-${view}-view`)
    viewEl?.classList.remove('hidden')

    // Update active button
    document.querySelector(`[data-view="${view}"]`)?.classList.add('active')

    // Render view-specific content
    switch (view) {
      case 'library':
        this.renderGameGrid()
        break
      case 'profile':
        this.renderProfileView()
        break
      case 'arguments':
        this.renderArgumentsView()
        break
    }

    this.cacheFocusableElements()
    this.focusFirst()
    this.updateControllerHint()
  }

  private selectGame(index: number): void {
    if (index < 0 || index >= this.state.games.length) return
    this.state.selectedGameIndex = index
    this.state.selectedProfileIndex = 0
    this.switchView('profile')
  }

  private render(): void {
    this.renderGameGrid()
    this.updateCategories()
    this.updateControllerHint()
    this.updateStatus()
  }

  private renderGameGrid(): void {
    const grid = document.getElementById('lm-game-grid')
    const emptyState = document.getElementById('lm-empty-state')
    const gridTitle = document.getElementById('lm-grid-title')
    if (!grid) return

    const games = this.state.games
    const filterLabels: Record<string, string> = {
      all: 'All Games',
      recent: 'Recently Played',
      favorites: 'Favorites',
      genre: this.state.genreFilter || 'Genre',
    }

    if (gridTitle) {
      gridTitle.textContent = filterLabels[this.state.filter] || 'Games'
    }

    if (games.length === 0) {
      grid.innerHTML = ''
      emptyState?.classList.remove('hidden')
      return
    }

    emptyState?.classList.add('hidden')

    grid.innerHTML = games.map((game, index) => this.renderGameCard(game, index)).join('')
  }

  private renderGameCard(game: GameLibraryEntry, index: number): string {
    const isSelected = index === this.state.selectedGameIndex
    const lastPlayed = game.lastPlayed ? this.formatRelativeTime(game.lastPlayed) : 'Never'
    const playtime = game.playtime ? formatDuration(game.playtime * 1000) : '--'

    return `
      <article class="lm-game-card ${isSelected ? 'selected' : ''}" data-index="${index}" role="listitem" tabindex="0" aria-selected="${isSelected}">
        <div class="lm-card-cover">
          ${game.coverUrl
            ? `<img src="${esc(game.coverUrl)}" alt="" loading="lazy" class="lm-cover-img">`
            : `<div class="lm-cover-placeholder">${icons.console}</div>`
          }
          ${game.favorite ? '<span class="lm-card-favorite" aria-label="Favorite">★</span>' : ''}
          <div class="lm-card-overlay">
            <button type="button" class="lm-card-play" aria-label="Play ${esc(game.name)}">
              <svg viewBox="0 0 16 16" fill="currentColor" aria-hidden="true"><path d="M4 2.8a.6.6 0 0 1 .9-.52l8.1 4.8a.6.6 0 0 1 0 1.04l-8.1 4.8a.6.6 0 0 1-.9-.52V2.8Z"/></svg>
            </button>
          </div>
        </div>
        <div class="lm-card-info">
          <h3 class="lm-card-title" title="${esc(game.name)}">${esc(game.name)}</h3>
          <div class="lm-card-meta">
            ${game.genre ? `<span class="lm-card-genre">${esc(game.genre)}</span>` : ''}
            <span class="lm-card-playtime">${playtime}</span>
          </div>
          <div class="lm-card-stats">
            <span class="lm-card-lastplayed" title="Last played">${icons.console} ${lastPlayed}</span>
            ${game.profileCount ? `<span class="lm-card-profiles">${icons.settings} ${game.profileCount} profiles</span>` : ''}
          </div>
        </div>
      </article>
    `
  }

  private renderProfileView(): void {
    const game = this.state.games[this.state.selectedGameIndex]
    if (!game) return this.switchView('library')

    // Update detail header
    const cover = document.getElementById('lm-detail-cover')
    const title = document.getElementById('lm-detail-title')
    const meta = document.getElementById('lm-detail-meta')
    const stats = document.getElementById('lm-detail-stats')
    const favoriteBtn = document.getElementById('lm-favorite-btn')
    const favoriteText = favoriteBtn?.querySelector('.lm-favorite-text')

    if (cover) {
      cover.innerHTML = game.coverUrl
        ? `<img src="${esc(game.coverUrl)}" alt="" class="lm-detail-cover-img">`
        : `<div class="lm-cover-placeholder lm-large">${icons.console}</div>`
    }
    if (title) title.textContent = game.name
    if (meta) {
      const parts = []
      if (game.genre) parts.push(game.genre)
      if (game.developer) parts.push(game.developer)
      if (game.releaseYear) parts.push(String(game.releaseYear))
      meta.textContent = parts.join(' · ')
    }
    if (stats) {
      const lastPlayed = game.lastPlayed ? this.formatRelativeTime(game.lastPlayed) : 'Never played'
      const playtime = game.playtime ? formatDuration(game.playtime * 1000) : 'No playtime recorded'
      stats.innerHTML = `
        <span class="lm-stat"><strong>${playtime}</strong> total playtime</span>
        <span class="lm-stat"><strong>${lastPlayed}</strong> last played</span>
        <span class="lm-stat"><strong>${this.getProfilesForGame(game.id).length}</strong> profiles</span>
      `
    }
    if (favoriteText) favoriteText.textContent = game.favorite ? 'Unfavorite' : 'Favorite'

    // Render profile list
    const profileList = document.getElementById('lm-profile-list')
    const profiles = this.getProfilesForGame(game.id)

    if (profileList) {
      if (profiles.length === 0) {
        profileList.innerHTML = `
          <div class="lm-empty-profile">
            <svg viewBox="0 0 32 32" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true"><rect x="4" y="4" width="24" height="24" rx="4"/><path d="M12 16h8M16 12v8"/></svg>
            <h3>No profiles yet</h3>
            <p>Create a profile to customize AMD settings and launch arguments for this game.</p>
            <button type="button" class="lm-btn lm-btn-primary" id="lm-create-first-profile">${icons.add}<span>Create Profile</span></button>
          </div>
        `
        document.getElementById('lm-create-first-profile')?.addEventListener('click', () => this.openProfileModal())
      } else {
        profileList.innerHTML = profiles.map((profile, idx) => this.renderProfileCard(profile, idx)).join('')
      }
    }

    // Attach profile card events
    this.bindProfileEvents()
  }

  private renderProfileCard(profile: Profile, index: number): string {
    const isSelected = index === this.state.selectedProfileIndex
    const amd = profile.amdSettings
    const badges = []

    if (amd?.fsrEnabled) badges.push(`FSR ${amd.fsrMode}`)
    if (amd?.fgEnabled) badges.push(`${amd.fgGenerator?.toUpperCase()} FG ${amd.fgMode}`)
    if (amd?.antiLagEnabled) badges.push(`Anti-Lag${amd.antiLagMode === 'anti-lag-plus' ? '+' : ''}`)
    if (amd?.afmfEnabled) badges.push(`AFMF ${amd.afmfMode}`)
    if (amd?.boostEnabled) badges.push(`Boost`)
    if (amd?.chillEnabled) badges.push(`Chill`)
    if (amd?.rsrEnabled) badges.push(`RSR`)
    if (amd?.samEnabled) badges.push(`SAM`)

    return `
      <article class="lm-profile-card ${isSelected ? 'selected' : ''}" data-profile-id="${esc(profile.id)}" role="listitem" tabindex="0" aria-selected="${isSelected}">
        <div class="lm-profile-header">
          <div class="lm-profile-info">
            <h4 class="lm-profile-name">${esc(profile.name)}</h4>
            <div class="lm-profile-badges">${badges.map(b => `<span class="lm-badge">${esc(b)}</span>`).join('')}</div>
          </div>
          <div class="lm-profile-actions">
            <button type="button" class="lm-btn lm-btn-ghost lm-profile-play" aria-label="Play with ${esc(profile.name)}">${icons.play}</button>
            <button type="button" class="lm-btn lm-btn-ghost lm-profile-edit" aria-label="Edit ${esc(profile.name)}">${icons.settings}</button>
            <button type="button" class="lm-btn lm-btn-ghost lm-profile-delete" aria-label="Delete ${esc(profile.name)}">${icons.close}</button>
          </div>
        </div>
        ${profile.launchArgs ? `<div class="lm-profile-args"><code>${esc(profile.launchArgs)}</code></div>` : ''}
      </article>
    `
  }

  private bindProfileEvents(): void {
    const profileList = document.getElementById('lm-profile-list')
    if (!profileList) return

    profileList.querySelectorAll('.lm-profile-card').forEach((card: Element) => {
      const ht = card as HTMLElement
      const profileId = ht.dataset.profileId
      if (!profileId) return

      ht.querySelector('.lm-profile-play')?.addEventListener('click', () => this.launchGame(profileId))
      ht.querySelector('.lm-profile-edit')?.addEventListener('click', () => this.openProfileModal(profileId))
      ht.querySelector('.lm-profile-delete')?.addEventListener('click', () => this.confirmDeleteProfile(profileId))
    })
  }

  private renderArgumentsView(): void {
    const game = this.state.games[this.state.selectedGameIndex]
    if (!game) return this.switchView('library')

    const gameNameEl = document.getElementById('lm-args-game-name')
    if (gameNameEl) gameNameEl.textContent = game.name

    // Populate profile select
    const select = document.getElementById('lm-args-profile-select') as HTMLSelectElement
    const profiles = this.getProfilesForGame(game.id)
    if (select) {
      select.innerHTML = '<option value="">Select a profile...</option>' +
        profiles.map(p => `<option value="${esc(p.id)}">${esc(p.name)}</option>`).join('')
    }

    // Load global args
    const globalArgs = document.getElementById('lm-global-args') as HTMLTextAreaElement
    if (globalArgs) {
      globalArgs.value = this.config?.launch?.globalArgs ?? ''
    }

    // Load profile args on change
    this.onArgsProfileChange({ target: select } as unknown as Event)
  }

  private onArgsProfileChange(e: Event): void {
    const select = e.target as HTMLSelectElement
    const profileId = select.value
    const profileArgs = document.getElementById('lm-profile-args') as HTMLTextAreaElement

    if (!profileId || !profileArgs) {
      profileArgs.disabled = true
      profileArgs.value = ''
      return
    }

    const profile = this.state.profiles.find(p => p.id === profileId)
    profileArgs.disabled = false
    profileArgs.value = profile?.launchArgs ?? ''
  }

  private getProfilesForGame(gameId: string): Profile[] {
    return this.state.profiles.filter(p => p.gameId === gameId)
  }

  private async launchGame(profileId?: string): Promise<void> {
    const game = this.state.games[this.state.selectedGameIndex]
    if (!game) return

    const profile = profileId ? this.state.profiles.find(p => p.id === profileId) : this.state.profiles.find(p => p.gameId === game.id && p.isDefault)

    try {
      this.setStatus('Launching...')
      await invoke('launch_game', {
        gameId: game.id,
        profileId: profile?.id,
        customArgs: profile?.launchArgs,
      })

      // Update last played
      game.lastPlayed = Date.now()
      game.playtime = (game.playtime ?? 0) + 1 // Increment playtime (will be updated properly by backend)
      await this.saveGameLibrary()

      this.setStatus('Launched')
      this.renderGameGrid()
    } catch (error) {
      this.setStatus(`Launch failed: ${error}`)
    }
  }

  private async toggleFavorite(): Promise<void> {
    const game = this.state.games[this.state.selectedGameIndex]
    if (!game) return

    game.favorite = !game.favorite
    await this.saveGameLibrary()
    this.renderProfileView()
    this.renderGameGrid()
  }

  private async addGame(): Promise<void> {
    const chosen = await open({ title: 'Select game executable', multiple: false, filters: [{ name: 'Executables', extensions: ['exe'] }] })
    if (!chosen || Array.isArray(chosen)) return

    const path = chosen as string
    // Add game to library via backend
    try {
      const newGame = await invoke<GameLibraryEntry>('add_game', { path })
      this.state.games.push(newGame)
      this.sortAndFilterGames()
      this.render()
    } catch (error) {
      this.setStatus(`Failed to add game: ${error}`)
    }
  }

  private async refreshGames(): Promise<void> {
    this.setStatus('Refreshing...')
    await this.loadGames()
    this.render()
    this.setStatus('Refreshed')
  }

  private async saveGameLibrary(): Promise<void> {
    try {
      await invoke('save_game_library', { games: this.state.games })
    } catch (error) {
      console.error('Failed to save game library:', error)
    }
  }

  private openProfileModal(profileId?: string): void {
    const modal = document.getElementById('lm-profile-modal') as HTMLDialogElement
    const form = document.getElementById('lm-profile-form') as HTMLFormElement
    const title = document.getElementById('lm-profile-modal-title')
    const saveBtn = document.getElementById('lm-profile-save')

    if (!modal || !form) return

    // Reset form
    form.reset()

    const isEditing = !!profileId
    const profile = profileId ? this.state.profiles.find(p => p.id === profileId) : null

    if (title) title.textContent = isEditing ? 'Edit Profile' : 'Create Profile'
    if (saveBtn) saveBtn.textContent = isEditing ? 'Save Changes' : 'Create Profile'

    if (isEditing && profile) {
      ;(document.getElementById('lm-profile-name') as HTMLInputElement).value = profile.name
      ;(document.getElementById('lm-profile-args') as HTMLTextAreaElement).value = profile.launchArgs ?? ''
      this.renderAMDSettingsInModal(profile.amdSettings)
    } else {
      this.renderAMDSettingsInModal({})
    }

    // Store editing profile ID
    modal.dataset.editingId = profileId ?? ''

    modal.showModal()
    this.cacheFocusableElements()
    ;(document.getElementById('lm-profile-name') as HTMLInputElement)?.focus()
  }

  private renderAMDSettingsInModal(settings: Profile['amdSettings'] = {}): void {
    const container = document.getElementById('lm-profile-amd-settings')
    if (!container) return

    const amd = settings as Record<string, unknown>

    container.innerHTML = `
      <div class="lm-amd-grid">
        <div class="lm-amd-field">
          <label class="lm-switch">
            <input type="checkbox" name="fsrEnabled"${amd.fsrEnabled ? ' checked' : ''}>
            <span class="lm-switch-track"></span>
          </label>
          <div class="lm-field-info"><strong>FSR</strong><small>FidelityFX Super Resolution</small></div>
        </div>
        <div class="lm-amd-field">
          <label>Mode</label>
          <select name="fsrMode" class="lm-select"${!amd.fsrEnabled ? ' disabled' : ''}>
            <option value="auto"${amd.fsrMode === 'auto' ? ' selected' : ''}>Auto</option>
            <option value="quality"${amd.fsrMode === 'quality' ? ' selected' : ''}>Quality</option>
            <option value="balanced"${amd.fsrMode === 'balanced' ? ' selected' : ''}>Balanced</option>
            <option value="performance"${amd.fsrMode === 'performance' ? ' selected' : ''}>Performance</option>
            <option value="ultra-performance"${amd.fsrMode === 'ultra-performance' ? ' selected' : ''}>Ultra Performance</option>
          </select>
        </div>
        <div class="lm-amd-field">
          <label class="lm-switch">
            <input type="checkbox" name="fgEnabled"${amd.fgEnabled ? ' checked' : ''}>
            <span class="lm-switch-track"></span>
          </label>
          <div class="lm-field-info"><strong>Frame Gen</strong><small>Frame Generation</small></div>
        </div>
        <div class="lm-amd-field">
          <label>Generator</label>
          <select name="fgGenerator" class="lm-select"${!amd.fgEnabled ? ' disabled' : ''}>
            <option value="fsr"${amd.fgGenerator === 'fsr' ? ' selected' : ''}>FSR FG</option>
            <option value="afmf"${amd.fgGenerator === 'afmf' ? ' selected' : ''}>AFMF 2.0</option>
            <option value="xess"${amd.fgGenerator === 'xess' ? ' selected' : ''}>XeSS FG</option>
            <option value="dlss"${amd.fgGenerator === 'dlss' ? ' selected' : ''}>DLSS FG</option>
          </select>
        </div>
        <div class="lm-amd-field">
          <label class="lm-switch">
            <input type="checkbox" name="antiLagEnabled"${amd.antiLagEnabled ? ' checked' : ''}>
            <span class="lm-switch-track"></span>
          </label>
          <div class="lm-field-info"><strong>Anti-Lag</strong><small>Anti-Lag / Anti-Lag+</small></div>
        </div>
        <div class="lm-amd-field">
          <label class="lm-switch">
            <input type="checkbox" name="afmfEnabled"${amd.afmfEnabled ? ' checked' : ''}>
            <span class="lm-switch-track"></span>
          </label>
          <div class="lm-field-info"><strong>AFMF 2.0</strong><small>Fluid Motion Frames</small></div>
        </div>
        <div class="lm-amd-field">
          <label class="lm-switch">
            <input type="checkbox" name="boostEnabled"${amd.boostEnabled ? ' checked' : ''}>
            <span class="lm-switch-track"></span>
          </label>
          <div class="lm-field-info"><strong>Radeon Boost</strong><small>Dynamic Resolution</small></div>
        </div>
        <div class="lm-amd-field">
          <label class="lm-switch">
            <input type="checkbox" name="chillEnabled"${amd.chillEnabled ? ' checked' : ''}>
            <span class="lm-switch-track"></span>
          </label>
          <div class="lm-field-info"><strong>Radeon Chill</strong><small>Dynamic FPS Cap</small></div>
        </div>
        <div class="lm-amd-field">
          <label class="lm-switch">
            <input type="checkbox" name="rsrEnabled"${amd.rsrEnabled ? ' checked' : ''}>
            <span class="lm-switch-track"></span>
          </label>
          <div class="lm-field-info"><strong>RSR</strong><small>Radeon Super Resolution</small></div>
        </div>
        <div class="lm-amd-field">
          <label class="lm-switch">
            <input type="checkbox" name="samEnabled"${amd.samEnabled ? ' checked' : ''}>
            <span class="lm-switch-track"></span>
          </label>
          <div class="lm-field-info"><strong>SAM</strong><small>Smart Access Memory</small></div>
        </div>
      </div>
    `

    // Bind enable/disable logic
    const toggles = container.querySelectorAll<HTMLInputElement>('input[type="checkbox"][name]')
    toggles.forEach(toggle => {
      toggle.addEventListener('change', () => {
        const name = toggle.name
        const selects = container.querySelectorAll<HTMLSelectElement>(`select[name="${name.replace('Enabled', '')}Mode"], select[name="${name.replace('Enabled', '')}Generator"]`)
        selects.forEach(sel => {
          sel.disabled = !toggle.checked
        })
      })
    })
  }

  private async saveProfile(): Promise<void> {
    const modal = document.getElementById('lm-profile-modal') as HTMLDialogElement
    const form = document.getElementById('lm-profile-form') as HTMLFormElement
    if (!modal || !form) return

    const formData = new FormData(form)
    const editingId = modal.dataset.editingId

    const amdSettings: Profile['amdSettings'] = {}
    for (const [key, value] of formData.entries()) {
      if (key.startsWith('fsr') || key.startsWith('fg') || key.startsWith('antiLag') ||
          key.startsWith('afmf') || key.startsWith('boost') || key.startsWith('chill') ||
          key.startsWith('rsr') || key.startsWith('sam')) {
        if (key.includes('Enabled') || key.includes('Generator') || key.includes('Mode')) {
          ;(amdSettings as Record<string, unknown>)[key] = value === 'on' ? true : value
        }
      }
    }

    // Convert checkbox values
    ;['fsrEnabled', 'fgEnabled', 'antiLagEnabled', 'afmfEnabled', 'boostEnabled', 'chillEnabled', 'rsrEnabled', 'samEnabled'].forEach(key => {
      ;(amdSettings as Record<string, unknown>)[key] = formData.get(key) === 'on'
    })

    const profileData: Partial<Profile> = {
      name: formData.get('lm-profile-name') as string,
      launchArgs: formData.get('lm-profile-args') as string,
      amdSettings,
      gameId: this.state.games[this.state.selectedGameIndex]?.id ?? '',
    }

    if (editingId) {
      await this.profileManager.updateProfile(editingId, profileData)
    } else {
      await this.profileManager.createProfile(profileData as Profile)
    }

    await this.loadProfiles()
    this.renderProfileView()
    modal.close()
  }

  private confirmDeleteProfile(profileId: string): void {
    const modal = document.getElementById('lm-confirm-modal') as HTMLDialogElement
    const body = document.getElementById('lm-confirm-body')
    const okBtn = document.getElementById('lm-confirm-ok')

    if (!modal || !body || !okBtn) return

    const profile = this.state.profiles.find(p => p.id === profileId)
    body.innerHTML = `<p>Delete profile "<strong>${esc(profile?.name ?? '')}</strong>"? This cannot be undone.</p>`

    okBtn.onclick = async () => {
      await this.profileManager.deleteProfile(profileId)
      await this.loadProfiles()
      this.renderProfileView()
      modal.close()
    }

    modal.showModal()
  }

  private switchIETab(tab: 'export' | 'import'): void {
    document.querySelectorAll('.lm-ie-tab').forEach((t: Element) => {
      const ht = t as HTMLElement
      ht.classList.toggle('active', ht.dataset.ieTab === tab)
    })
    document.querySelectorAll('.lm-ie-panel').forEach((p: Element) => {
      const hp = p as HTMLElement
      hp.classList.toggle('active', hp.dataset.iePanel === tab)
    })
  }

  private async exportProfiles(): Promise<void> {
    const exportAll = (document.getElementById('lm-export-all') as HTMLInputElement)?.checked ?? true
    const gameId = exportAll ? undefined : this.state.games[this.state.selectedGameIndex]?.id

    try {
      const json = await this.profileManager.exportProfiles({ gameId })
      const blob = new Blob([json], { type: 'application/json' })
      const url = URL.createObjectURL(blob)
      const a = document.createElement('a')
      a.href = url
      a.download = `orbit-profiles-${gameId ? gameId : 'all'}-${new Date().toISOString().split('T')[0]}.json`
      a.click()
      URL.revokeObjectURL(url)
      this.setStatus('Profiles exported')
    } catch (error) {
      this.setStatus(`Export failed: ${error}`)
    }
  }

  private async importProfiles(): Promise<void> {
    const chosen = await open({ title: 'Select profiles JSON file', multiple: false, filters: [{ name: 'JSON', extensions: ['json'] }] })
    if (!chosen || Array.isArray(chosen)) return

    const merge = (document.getElementById('lm-import-merge') as HTMLInputElement)?.checked ?? true
    const replace = (document.getElementById('lm-import-replace') as HTMLInputElement)?.checked ?? false

    try {
      const text = await invoke<string>('read_file', { path: chosen })
      await this.profileManager.importProfiles(text, { merge, replace })
      await this.loadProfiles()
      this.renderProfileView()
      this.setStatus('Profiles imported')
    } catch (error) {
      this.setStatus(`Import failed: ${error}`)
    }
  }

  private closeModal(id: string): void {
    const modal = document.getElementById(id) as HTMLDialogElement
    modal?.close()
  }

  private closeAllModals(): void {
    document.querySelectorAll('dialog[open]').forEach(d => (d as HTMLDialogElement).close())
  }

  private positionDropdown(trigger: HTMLElement, dropdown: HTMLElement): void {
    const rect = trigger.getBoundingClientRect()
    dropdown.style.top = `${rect.bottom + 4}px`
    dropdown.style.right = `${window.innerWidth - rect.right}px`
  }

  private updateCategories(): void {
    document.querySelectorAll('.lm-category').forEach((cat: Element) => {
      const ht = cat as HTMLElement
      const category = ht.dataset.category
      const genre = ht.dataset.genre
      let active = false
      if (category === 'genre') {
        active = this.state.filter === 'genre' && this.state.genreFilter === genre
      } else {
        active = this.state.filter === category
      }
      ht.classList.toggle('active', active)
      ht.setAttribute('aria-selected', String(active))
    })
    this.populateGenres()
  }

  private updateControllerHint(): void {
    const hint = document.getElementById('lm-controller-hint')
    if (!hint) return

    if (this.isControllerMode) {
      hint.innerHTML = '<kbd>↑↓←→</kbd> Navigate  <kbd>✕</kbd> Select  <kbd>○</kbd> Back  <kbd>☰</kbd> Menu'
    } else {
      hint.innerHTML = '<kbd>↑↓←→</kbd> Navigate  <kbd>Enter</kbd> Select  <kbd>Esc</kbd> Back'
    }
  }

  private setStatus(message: string): void {
    const status = document.getElementById('lm-status')
    if (status) status.textContent = message
  }

  private updateStatus(): void {
    const game = this.state.games[this.state.selectedGameIndex]
    if (game) {
      this.setStatus(`${this.state.games.length} games · ${game.name}`)
    } else {
      this.setStatus(`${this.state.games.length} games`)
    }
  }

  private formatRelativeTime(timestamp: number): string {
    const diff = Date.now() - timestamp
    const minutes = Math.floor(diff / 60000)
    const hours = Math.floor(diff / 3600000)
    const days = Math.floor(diff / 86400000)

    if (minutes < 1) return 'Just now'
    if (minutes < 60) return `${minutes}m ago`
    if (hours < 24) return `${hours}h ago`
    if (days < 7) return `${days}d ago`
    return new Date(timestamp).toLocaleDateString()
  }

  private setupController(): void {
    // Check for already connected gamepads
    const gamepads = navigator.getGamepads()
    if (Array.from(gamepads).some(gp => gp)) {
      this.isControllerMode = true
      this.controller = getInputManager()
      this.controller.onAction = (action: ControllerAction) => this.handleControllerAction(action)
      this.controller.startPolling()
    }
    this.updateControllerHint()
  }

  private updateFocus(): void {
    // Focus the first focusable element in the current view
    this.cacheFocusableElements()
    if (this.focusableElements.length > 0) {
      this.focusedIndex = 0
      this.focusableElements[0]?.focus()
    }
  }

  private saveArguments(): void {
    // Save launch arguments for the selected game/profile
    const argsInput = document.getElementById('lm-args-editor') as HTMLTextAreaElement
    if (!argsInput || !this.config) return

    const game = this.state.games[this.state.selectedGameIndex]
    if (!game) return

    // Update the game's launch options
    const launchOptions: LaunchOptions = game.launchOptions ?? {
      globalArgs: '',
      envVars: {},
      resolution: 'native',
      console: 'auto',
      useMfgUnlocker: false,
      mfgUnlocker: '',
      dlssPreset: 'auto',
      dlssInt8: 'auto',
      ultrawide: false,
      lazyPipelines: true,
      perfOverlay: false,
      subrenderWorkers: 2,
      skipIntro: true,
      vsync: true,
      allowTearing: false,
      asyncCompute: true,
      weatherFix: false,
      dsTriggers: false,
      dsHaptics: false,
      dsTriggerStrength: 'auto',
      dsLightbar: 'auto',
      gameLanguage: 'en',
      ultimateEdition: false,
      viceCityPack: false,
      hidePipelineBanner: false,
    }
    launchOptions.globalArgs = argsInput.value
    game.launchOptions = launchOptions

    this.saveGameLibrary()
    this.setStatus('Arguments saved')
    this.switchView('profile')
  }

  private cacheFocusableElements(): void {
    if (!this.element) return
    this.focusableElements = Array.from(
      this.element.querySelectorAll<HTMLElement>(
        'button:not(:disabled), a[href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])'
      )
    ).filter(el => el.offsetParent !== null && !el.hidden)
  }

  public destroy(): void {
    this.controller?.stopPolling()
    this.unlistenGamepad?.()
    if (this.animationFrameId) cancelAnimationFrame(this.animationFrameId)
  }
}

/* ============================================================================
 * Initialize Launch Menu on App Start
 * ============================================================================ */

let launchMenu: LaunchMenu | null = null

export async function initLaunchMenu(config: Config): Promise<LaunchMenu> {
  launchMenu = new LaunchMenu()

  // Show boot animation first
  await launchMenu.bootAnimation.play()

  // Initialize launch menu
  await launchMenu.initialize(config)

  return launchMenu
}

export function getLaunchMenu(): LaunchMenu | null {
  return launchMenu
}