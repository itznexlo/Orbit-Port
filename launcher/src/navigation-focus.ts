// Navigation Focus Manager - Spatial navigation for controller/gamepad support
// Implements focus tree with spatial navigation (up/down/left/right), focus wrapping, focus restoration

export interface FocusableElement {
  element: HTMLElement;
  id: string;
  region: string; // Logical region/group (e.g., 'sidebar', 'main', 'modal', 'overlay')
  priority: number; // Higher priority = preferred focus target
  disabled: boolean;
  hidden: boolean;
  bounds: DOMRect | null;
  // Navigation overrides
  navUp?: string; // Override target ID for up navigation
  navDown?: string; // Override target ID for down navigation
  navLeft?: string; // Override target ID for left navigation
  navRight?: string; // Override target ID for right navigation
  // Callbacks
  onFocus?: () => void;
  onBlur?: () => void;
  onSelect?: () => void;
  onNavigate?: (direction: 'up' | 'down' | 'left' | 'right') => boolean; // Return true to prevent default
}

export interface FocusRegion {
  id: string;
  elements: Set<string>;
  parent?: string;
  trapFocus: boolean; // Keep focus within this region
  wrapNavigation: boolean; // Wrap around when reaching edges
  defaultElement?: string; // Default element to focus when entering region
}

export interface NavigationOptions {
  enableSpatialNavigation: boolean;
  enableFocusWrapping: boolean;
  enableFocusRestoration: boolean;
  focusIndicatorClass: string;
  disabledClass: string;
  hiddenClass: string;
  scrollBehavior: ScrollBehavior;
}

const DEFAULT_OPTIONS: NavigationOptions = {
  enableSpatialNavigation: true,
  enableFocusWrapping: true,
  enableFocusRestoration: true,
  focusIndicatorClass: 'controller-focused',
  disabledClass: 'controller-disabled',
  hiddenClass: 'controller-hidden',
  scrollBehavior: 'smooth',
};

type FocusChangeCallback = (element: FocusableElement | null, previous: FocusableElement | null) => void;
type NavigationCallback = (direction: 'up' | 'down' | 'left' | 'right', handled: boolean) => void;

interface FocusStackEntry {
  regionId: string;
  elementId: string;
  timestamp: number;
}

export class FocusManager {
  private static instance: FocusManager;
  private elements: Map<string, FocusableElement> = new Map();
  private regions: Map<string, FocusRegion> = new Map();
  private currentRegion: string = 'default';
  private currentElement: string | null = null;
  private previousElement: string | null = null;
  private focusStack: FocusStackEntry[] = [];
  private options: NavigationOptions = DEFAULT_OPTIONS;
  private focusChangeCallbacks: Set<FocusChangeCallback> = new Set();
  private navigationCallbacks: Set<NavigationCallback> = new Set();
  private isNavigating = false;
  private navigationCooldown = 0;
  private readonly NAVIGATION_COOLDOWN_MS = 150;

  private constructor() {
    this.initializeDefaultRegion();
    this.setupKeyboardFallback();
  }

  static getInstance(): FocusManager {
    if (!FocusManager.instance) {
      FocusManager.instance = new FocusManager();
    }
    return FocusManager.instance;
  }

  private initializeDefaultRegion(): void {
    this.regions.set('default', {
      id: 'default',
      elements: new Set(),
      trapFocus: false,
      wrapNavigation: true,
    });
  }

  private setupKeyboardFallback(): void {
    // Allow keyboard to work alongside controller for testing/accessibility
    document.addEventListener('keydown', (e) => {
      if (this.isNavigating) return;

      let direction: 'up' | 'down' | 'left' | 'right' | null = null;

      switch (e.key) {
        case 'ArrowUp':
        case 'w':
        case 'W':
          direction = 'up';
          break;
        case 'ArrowDown':
        case 's':
        case 'S':
          direction = 'down';
          break;
        case 'ArrowLeft':
        case 'a':
        case 'A':
          direction = 'left';
          break;
        case 'ArrowRight':
        case 'd':
        case 'D':
          direction = 'right';
          break;
      }

      if (direction) {
        e.preventDefault();
        this.navigate(direction);
      }

      if (e.key === 'Enter' || e.key === ' ') {
        this.select();
      }

      if (e.key === 'Escape' || e.key === 'Backspace') {
        this.goBack();
      }
    });
  }

  // Register a focusable element
  register(element: FocusableElement): void {
    // Update bounds
    element.bounds = element.element.getBoundingClientRect();

    this.elements.set(element.id, element);

    // Add to region
    const region = this.regions.get(element.region);
    if (region) {
      region.elements.add(element.id);
    } else {
      // Create region if it doesn't exist
      this.regions.set(element.region, {
        id: element.region,
        elements: new Set([element.id]),
        trapFocus: false,
        wrapNavigation: true,
      });
    }

    // Apply initial styles
    this.updateElementStyles(element);

    // If this is the first element in the current region, focus it
    if (this.currentElement === null && element.region === this.currentRegion) {
      this.focus(element.id, false);
    }
  }

  // Unregister a focusable element
  unregister(id: string): void {
    const element = this.elements.get(id);
    if (!element) return;

    // Remove from region
    const region = this.regions.get(element.region);
    if (region) {
      region.elements.delete(id);
    }

    // Clean up styles
    element.element.classList.remove(this.options.focusIndicatorClass);
    element.element.classList.remove(this.options.disabledClass);
    element.element.classList.remove(this.options.hiddenClass);

    // If this was the focused element, find next
    if (this.currentElement === id) {
      this.currentElement = null;
      this.findNextFocusable(element.region);
    }

    this.elements.delete(id);
  }

  // Update element bounds (call on layout changes)
  updateBounds(id: string): void {
    const element = this.elements.get(id);
    if (element) {
      element.bounds = element.element.getBoundingClientRect();
    }
  }

  // Update all bounds (call on resize/scroll)
  updateAllBounds(): void {
    for (const element of this.elements.values()) {
      element.bounds = element.element.getBoundingClientRect();
    }
  }

  // Set element disabled state
  setDisabled(id: string, disabled: boolean): void {
    const element = this.elements.get(id);
    if (element) {
      element.disabled = disabled;
      this.updateElementStyles(element);
      if (disabled && this.currentElement === id) {
        this.findNextFocusable(element.region);
      }
    }
  }

  // Set element hidden state
  setHidden(id: string, hidden: boolean): void {
    const element = this.elements.get(id);
    if (element) {
      element.hidden = hidden;
      this.updateElementStyles(element);
      if (hidden && this.currentElement === id) {
        this.findNextFocusable(element.region);
      }
    }
  }

  // Set navigation overrides
  setNavigationOverride(
    id: string,
    overrides: Partial<Pick<FocusableElement, 'navUp' | 'navDown' | 'navLeft' | 'navRight'>>
  ): void {
    const element = this.elements.get(id);
    if (element) {
      Object.assign(element, overrides);
    }
  }

  // Register a region
  registerRegion(region: FocusRegion): void {
    this.regions.set(region.id, region);
  }

  // Set current region (for modal dialogs, overlays, etc.)
  setRegion(regionId: string, pushToStack = true): void {
    const region = this.regions.get(regionId);
    if (!region) {
      console.warn(`Region "${regionId}" not found`);
      return;
    }

    if (pushToStack && this.currentElement) {
      this.focusStack.push({
        regionId: this.currentRegion,
        elementId: this.currentElement,
        timestamp: Date.now(),
      });
    }

    this.currentRegion = regionId;

    // Focus default element in new region
    const defaultId = region.defaultElement || this.getFirstFocusableInRegion(regionId);
    if (defaultId) {
      this.focus(defaultId, false);
    }
  }

  // Go back to previous region (pop from stack)
  popRegion(): boolean {
    if (this.focusStack.length === 0) return false;

    const previous = this.focusStack.pop()!;
    this.currentRegion = previous.regionId;

    if (this.options.enableFocusRestoration) {
      this.focus(previous.elementId, false);
    } else {
      const defaultId = this.getFirstFocusableInRegion(this.currentRegion);
      if (defaultId) this.focus(defaultId, false);
    }

    return true;
  }

  // Go back (alias for popRegion)
  goBack(): boolean {
    return this.popRegion();
  }

  // Focus an element by ID
  focus(id: string, triggerCallbacks = true): boolean {
    const element = this.elements.get(id);
    if (!element) return false;

    if (element.disabled || element.hidden) {
      return this.findNextFocusable(element.region, id);
    }

    // Blur previous element
    if (this.currentElement && this.currentElement !== id) {
      const prev = this.elements.get(this.currentElement);
      if (prev) {
        prev.element.classList.remove(this.options.focusIndicatorClass);
        prev.onBlur?.();
      }
    }

    this.previousElement = this.currentElement;
    this.currentElement = id;
    this.currentRegion = element.region;

    // Apply focus styles
    element.element.classList.add(this.options.focusIndicatorClass);
    element.element.scrollIntoView({ behavior: this.options.scrollBehavior, block: 'nearest', inline: 'nearest' });

    // Trigger callbacks
    if (triggerCallbacks) {
      element.onFocus?.();
      this.notifyFocusChange(element, this.previousElement ? this.elements.get(this.previousElement) || null : null);
    }

    return true;
  }

  // Get currently focused element
  getCurrentElement(): FocusableElement | null {
    return this.currentElement ? this.elements.get(this.currentElement) || null : null;
  }

  // Get previously focused element
  getPreviousElement(): FocusableElement | null {
    return this.previousElement ? this.elements.get(this.previousElement) || null : null;
  }

  // Spatial navigation
  navigate(direction: 'up' | 'down' | 'left' | 'right'): boolean {
    if (this.isNavigating || this.navigationCooldown > 0) return false;

    const current = this.getCurrentElement();
    if (!current) {
      // No current focus, try to focus first element in region
      const first = this.getFirstFocusableInRegion(this.currentRegion);
      return first ? this.focus(first) : false;
    }

    // Check for navigation override
    const override = current[`nav${direction.charAt(0).toUpperCase() + direction.slice(1)}` as keyof FocusableElement] as string | undefined;
    if (override && this.elements.has(override)) {
      const target = this.elements.get(override)!;
      if (!target.disabled && !target.hidden) {
        this.isNavigating = true;
        this.navigationCooldown = this.NAVIGATION_COOLDOWN_MS;
        const result = this.focus(override);
        this.isNavigating = false;
        this.notifyNavigation(direction, result);
        return result;
      }
    }

    // Check custom navigation handler
    if (current.onNavigate?.(direction)) {
      this.notifyNavigation(direction, true);
      return true;
    }

    // Spatial navigation
    const target = this.findSpatialTarget(current, direction);

    this.isNavigating = true;
    this.navigationCooldown = this.NAVIGATION_COOLDOWN_MS;
    const result = target ? this.focus(target.id) : false;
    this.isNavigating = false;

    this.notifyNavigation(direction, result);
    return result;
  }

  // Find spatial target based on element positions
  private findSpatialTarget(
    current: FocusableElement,
    direction: 'up' | 'down' | 'left' | 'right'
  ): FocusableElement | null {
    const currentBounds = current.bounds || current.element.getBoundingClientRect();
    const currentCenterX = currentBounds.left + currentBounds.width / 2;
    const currentCenterY = currentBounds.top + currentBounds.height / 2;

    let bestCandidate: FocusableElement | null = null;
    let bestScore = Infinity;

    const region = this.regions.get(current.region);
    if (!region) return null;

    for (const id of region.elements) {
      const candidate = this.elements.get(id);
      if (!candidate || candidate.disabled || candidate.hidden || candidate.id === current.id) continue;

      const bounds = candidate.bounds || candidate.element.getBoundingClientRect();
      const candidateCenterX = bounds.left + bounds.width / 2;
      const candidateCenterY = bounds.top + bounds.height / 2;

      let score = 0;
      let aligned = false;

      switch (direction) {
        case 'up':
          if (candidateCenterY < currentCenterY) {
            score = currentCenterY - candidateCenterY;
            aligned = Math.abs(candidateCenterX - currentCenterX) < Math.max(currentBounds.width, bounds.width);
          }
          break;
        case 'down':
          if (candidateCenterY > currentCenterY) {
            score = candidateCenterY - currentCenterY;
            aligned = Math.abs(candidateCenterX - currentCenterX) < Math.max(currentBounds.width, bounds.width);
          }
          break;
        case 'left':
          if (candidateCenterX < currentCenterX) {
            score = currentCenterX - candidateCenterX;
            aligned = Math.abs(candidateCenterY - currentCenterY) < Math.max(currentBounds.height, bounds.height);
          }
          break;
        case 'right':
          if (candidateCenterX > currentCenterX) {
            score = candidateCenterX - currentCenterX;
            aligned = Math.abs(candidateCenterY - currentCenterY) < Math.max(currentBounds.height, bounds.height);
          }
          break;
      }

      // Prefer aligned elements
      if (aligned) score *= 0.5;

      // Add priority factor (higher priority = lower score)
      score -= candidate.priority * 10;

      if (score < bestScore) {
        bestScore = score;
        bestCandidate = candidate;
      }
    }

    // If no candidate found and wrapping enabled, wrap around
    if (!bestCandidate && this.options.enableFocusWrapping && region.wrapNavigation) {
      return this.getWrapTarget(current, direction);
    }

    return bestCandidate;
  }

  // Get wrap target (first/last element in direction)
  private getWrapTarget(
    current: FocusableElement,
    direction: 'up' | 'down' | 'left' | 'right'
  ): FocusableElement | null {
    const region = this.regions.get(current.region);
    if (!region) return null;

    const candidates = Array.from(region.elements)
      .map(id => this.elements.get(id))
      .filter((e): e is FocusableElement => e !== undefined && !e.disabled && !e.hidden);

    if (candidates.length === 0) return null;

    // Sort by position
    candidates.sort((a, b) => {
      const aBounds = a.bounds || a.element.getBoundingClientRect();
      const bBounds = b.bounds || b.element.getBoundingClientRect();

      switch (direction) {
        case 'up':
        case 'down':
          return aBounds.top - bBounds.top;
        case 'left':
        case 'right':
          return aBounds.left - bBounds.left;
      }
    });

    return direction === 'up' || direction === 'left'
      ? candidates[candidates.length - 1]
      : candidates[0];
  }

  // Find next focusable element in region (for when current is disabled/hidden)
  private findNextFocusable(regionId: string, excludeId?: string): boolean {
    const region = this.regions.get(regionId);
    if (!region) return false;

    const candidates = Array.from(region.elements)
      .map(id => this.elements.get(id))
      .filter((e): e is FocusableElement =>
        e !== undefined &&
        !e.disabled &&
        !e.hidden &&
        e.id !== excludeId
      )
      .sort((a, b) => b.priority - a.priority);

    if (candidates.length > 0) {
      return this.focus(candidates[0].id);
    }

    this.currentElement = null;
    return false;
  }

  // Get first focusable element in region
  private getFirstFocusableInRegion(regionId: string): string | null {
    const region = this.regions.get(regionId);
    if (!region) return null;

    for (const id of region.elements) {
      const element = this.elements.get(id);
      if (element && !element.disabled && !element.hidden) {
        return id;
      }
    }
    return null;
  }

  // Select/activate current element
  select(): boolean {
    const current = this.getCurrentElement();
    if (!current) return false;

    current.onSelect?.();
    current.element.click(); // Also trigger click for compatibility
    return true;
  }

  // Update navigation cooldown (call in animation frame)
  update(deltaTime: number): void {
    if (this.navigationCooldown > 0) {
      this.navigationCooldown = Math.max(0, this.navigationCooldown - deltaTime);
    }
  }

  // Update element styles based on state
  private updateElementStyles(element: FocusableElement): void {
    const { element: el } = element;

    if (element.disabled) {
      el.classList.add(this.options.disabledClass);
      el.setAttribute('aria-disabled', 'true');
      el.tabIndex = -1;
    } else {
      el.classList.remove(this.options.disabledClass);
      el.removeAttribute('aria-disabled');
    }

    if (element.hidden) {
      el.classList.add(this.options.hiddenClass);
      el.setAttribute('aria-hidden', 'true');
    } else {
      el.classList.remove(this.options.hiddenClass);
      el.removeAttribute('aria-hidden');
    }

    if (this.currentElement === element.id) {
      el.classList.add(this.options.focusIndicatorClass);
    } else {
      el.classList.remove(this.options.focusIndicatorClass);
    }
  }

  // Notify focus change callbacks
  private notifyFocusChange(current: FocusableElement | null, previous: FocusableElement | null): void {
    for (const callback of this.focusChangeCallbacks) {
      try {
        callback(current, previous);
      } catch (error) {
        console.error('Focus change callback error:', error);
      }
    }
  }

  // Notify navigation callbacks
  private notifyNavigation(direction: 'up' | 'down' | 'left' | 'right', handled: boolean): void {
    for (const callback of this.navigationCallbacks) {
      try {
        callback(direction, handled);
      } catch (error) {
        console.error('Navigation callback error:', error);
      }
    }
  }

  // Subscribe to focus changes
  onFocusChange(callback: FocusChangeCallback): () => void {
    this.focusChangeCallbacks.add(callback);
    return () => this.focusChangeCallbacks.delete(callback);
  }

  // Subscribe to navigation events
  onNavigation(callback: NavigationCallback): () => void {
    this.navigationCallbacks.add(callback);
    return () => this.navigationCallbacks.delete(callback);
  }

  // Set options
  setOptions(options: Partial<NavigationOptions>): void {
    this.options = { ...this.options, ...options };
  }

  // Get options
  getOptions(): NavigationOptions {
    return { ...this.options };
  }

  // Check if currently navigating
  isCurrentlyNavigating(): boolean {
    return this.isNavigating;
  }

  // Get all registered elements
  getAllElements(): FocusableElement[] {
    return Array.from(this.elements.values());
  }

  // Get elements in region
  getElementsInRegion(regionId: string): FocusableElement[] {
    const region = this.regions.get(regionId);
    if (!region) return [];

    return Array.from(region.elements)
      .map(id => this.elements.get(id))
      .filter((e): e is FocusableElement => e !== undefined);
  }

  // Destroy/cleanup
  destroy(): void {
    this.elements.clear();
    this.regions.clear();
    this.focusStack.length = 0;
    this.focusChangeCallbacks.clear();
    this.navigationCallbacks.clear();
    this.currentElement = null;
    this.previousElement = null;
  }
}

// Export singleton instance getter
export const focusManager = FocusManager.getInstance();

// Convenience function for registering elements with minimal config
export function registerFocusable(
  element: HTMLElement,
  id: string,
  options: Partial<FocusableElement> = {}
): FocusableElement {
  const focusable: FocusableElement = {
    element,
    id,
    region: options.region || 'default',
    priority: options.priority || 0,
    disabled: options.disabled || false,
    hidden: options.hidden || false,
    bounds: null,
    onFocus: options.onFocus,
    onBlur: options.onBlur,
    onSelect: options.onSelect,
    onNavigate: options.onNavigate,
    navUp: options.navUp,
    navDown: options.navDown,
    navLeft: options.navLeft,
    navRight: options.navRight,
  };

  focusManager.register(focusable);
  return focusable;
}

// Auto-register elements with data-focusable attribute
export function autoRegisterFocusableElements(root: Document | HTMLElement = document): void {
  const elements = root.querySelectorAll<HTMLElement>('[data-focusable]');

  elements.forEach(el => {
    const id = el.getAttribute('data-focusable') || el.id || `focusable-${Math.random().toString(36).slice(2)}`;
    const region = el.getAttribute('data-focus-region') || 'default';
    const priority = parseInt(el.getAttribute('data-focus-priority') || '0', 10);

    registerFocusable(el, id, { region, priority });
  });
}

// Helper to create focus region
export function createFocusRegion(
  id: string,
  options: Partial<FocusRegion> = {}
): FocusRegion {
  const region: FocusRegion = {
    id,
    elements: new Set(),
    trapFocus: options.trapFocus || false,
    wrapNavigation: options.wrapNavigation !== false,
    defaultElement: options.defaultElement,
    parent: options.parent,
  };

  focusManager.registerRegion(region);
  return region;
}