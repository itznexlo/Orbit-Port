/**
 * Orbit Boot Animation — Console-Style Startup Sequence
 * Fullscreen animation with logo, particles, scanlines, and progress bar
 */

import { icons } from './controls'

/* ============================================================================
 * Types
 * ============================================================================ */

export interface BootAnimationOptions {
  duration?: number              // Total animation duration in ms
  logoDuration?: number          // Logo display duration
  particleCount?: number         // Number of particles
  scanlineSpeed?: number         // Scanline animation speed
  onProgress?: (progress: number) => void
  onComplete?: () => void
}

const DEFAULT_OPTIONS: Required<BootAnimationOptions> = {
  duration: 3500,
  logoDuration: 2000,
  particleCount: 40,
  scanlineSpeed: 100,
  onProgress: () => {},
  onComplete: () => {},
}

/* ============================================================================
 * Boot Animation Class
 * ============================================================================ */

export class BootAnimation {
  private element: HTMLElement | null = null
  private options: Required<BootAnimationOptions>
  private animationId: number | null = null
  private startTime = 0
  private resolved = false
  private promise: Promise<void> | null = null
  private particles: Particle[] = []
  private canvas: HTMLCanvasElement | null = null
  private ctx: CanvasRenderingContext2D | null = null

  constructor(options: BootAnimationOptions = {}) {
    this.options = { ...DEFAULT_OPTIONS, ...options }
  }

  /* -------------------------------------------------------------------------
   * Public API
   * ---------------------------------------------------------------------- */

  async play(): Promise<void> {
    if (this.promise) return this.promise

    this.promise = new Promise((resolve) => {
      this.options.onComplete = () => {
        this.resolved = true
        resolve()
      }
      this.createAndPlay()
    })

    return this.promise
  }

  skip(): void {
    if (this.animationId) {
      cancelAnimationFrame(this.animationId)
      this.animationId = null
    }
    this.hide()
    if (!this.resolved && this.options.onComplete) {
      this.resolved = true
      this.options.onComplete()
    }
  }

  destroy(): void {
    this.skip()
    this.element?.remove()
    this.element = null
    this.canvas = null
    this.ctx = null
    this.particles = []
  }

  /* -------------------------------------------------------------------------
   * Animation Creation
   * ---------------------------------------------------------------------- */

  private createAndPlay(): void {
    // Create boot screen element
    this.element = document.createElement('div')
    this.element.className = 'boot-screen'
    this.element.setAttribute('role', 'status')
    this.element.setAttribute('aria-live', 'polite')
    this.element.setAttribute('aria-label', 'Orbit is starting')

    // Build HTML structure
    this.element.innerHTML = `
      <div class="boot-logo" aria-hidden="true">
        <svg viewBox="0 0 64 64" fill="none" xmlns="http://www.w3.org/2000/svg">
          <defs>
            <linearGradient id="orbit-gradient" x1="0%" y1="0%" x2="100%" y2="100%">
              <stop offset="0%" stop-color="#f97316"/>
              <stop offset="50%" stop-color="#fb923c"/>
              <stop offset="100%" stop-color="#f97316"/>
            </linearGradient>
            <filter id="glow" x="-50%" y="-50%" width="200%" height="200%">
              <feGaussianBlur stdDeviation="4" result="blur"/>
              <feMerge>
                <feMergeNode in="blur"/>
                <feMergeNode in="SourceGraphic"/>
              </feMerge>
            </filter>
          </defs>
          <circle cx="32" cy="32" r="28" stroke="url(#orbit-gradient)" stroke-width="3" fill="none" filter="url(#glow)"/>
          <path d="M20 32 L28 40 L44 20" stroke="url(#orbit-gradient)" stroke-width="4" stroke-linecap="round" stroke-linejoin="round" fill="none" filter="url(#glow)"/>
          <!-- Orbit ring -->
          <ellipse cx="32" cy="32" rx="35" ry="12" stroke="url(#orbit-gradient)" stroke-width="1.5" fill="none" opacity="0.6">
            <animateTransform attributeName="transform" type="rotate" from="0 32 32" to="360 32 32" dur="8s" repeatCount="indefinite"/>
          </ellipse>
        </svg>
      </div>

      <canvas class="boot-particles" aria-hidden="true"></canvas>

      <div class="boot-scanlines" aria-hidden="true"></div>

      <div class="boot-text" aria-hidden="true">Initializing</div>

      <div class="boot-progress" aria-hidden="true">
        <div class="boot-progress-bar"></div>
      </div>
    `

    document.body.appendChild(this.element)

    // Setup canvas for particles
    this.canvas = this.element.querySelector('.boot-particles')
    if (this.canvas) {
      this.ctx = this.canvas.getContext('2d')
      this.resizeCanvas()
      window.addEventListener('resize', this.resizeCanvas.bind(this))
      this.initParticles()
    }

    // Start animation loop
    this.startTime = performance.now()
    this.animate()
  }

  private resizeCanvas(): void {
    if (!this.canvas) return
    const dpr = window.devicePixelRatio || 1
    this.canvas.width = window.innerWidth * dpr
    this.canvas.height = window.innerHeight * dpr
    this.canvas.style.width = `${window.innerWidth}px`
    this.canvas.style.height = `${window.innerHeight}px`
    if (this.ctx) {
      this.ctx.scale(dpr, dpr)
    }
  }

  private initParticles(): void {
    this.particles = []
    const count = this.options.particleCount
    const centerX = window.innerWidth / 2
    const centerY = window.innerHeight / 2

    for (let i = 0; i < count; i++) {
      const angle = (Math.PI * 2 * i) / count + Math.random() * 0.5
      const radius = 100 + Math.random() * 200
      const speed = 30 + Math.random() * 60
      const size = 2 + Math.random() * 3
      const delay = Math.random() * 1000

      this.particles.push({
        x: centerX + Math.cos(angle) * radius,
        y: centerY + Math.sin(angle) * radius,
        targetX: centerX + Math.cos(angle) * (radius * 0.3),
        targetY: centerY + Math.sin(angle) * (radius * 0.3),
        angle,
        radius,
        speed,
        size,
        delay,
        progress: 0,
        opacity: 0,
        hue: 20 + Math.random() * 30, // Orange/red hues
      })
    }
  }

  /* -------------------------------------------------------------------------
   * Animation Loop
   * ---------------------------------------------------------------------- */

  private animate(): void {
    const now = performance.now()
    const elapsed = now - this.startTime
    const progress = Math.min(elapsed / this.options.duration, 1)

    // Update progress callback
    this.options.onProgress(progress)

    // Update particles
    this.updateParticles(progress)

    // Render particles
    this.renderParticles()

    // Check completion
    if (progress >= 1) {
      this.complete()
      return
    }

    this.animationId = requestAnimationFrame(() => this.animate())
  }

  private updateParticles(progress: number): void {
    for (const p of this.particles) {
      // Delayed start
      const localProgress = Math.max(0, (progress * this.options.duration - p.delay) / (this.options.duration * 0.7))
      p.progress = Math.min(localProgress, 1)

      // Ease out cubic
      const eased = 1 - Math.pow(1 - p.progress, 3)

      // Move toward center
      p.x += (p.targetX - p.x) * eased * 0.1
      p.y += (p.targetY - p.y) * eased * 0.1

      // Orbit motion
      const orbitAngle = p.angle + progress * 0.5
      p.x += Math.cos(orbitAngle) * 0.5
      p.y += Math.sin(orbitAngle) * 0.5

      // Fade in/out
      if (p.progress < 0.3) {
        p.opacity = p.progress / 0.3
      } else if (p.progress > 0.8) {
        p.opacity = 1 - (p.progress - 0.8) / 0.2
      } else {
        p.opacity = 1
      }

      // Size pulse
      p.size = (2 + Math.sin(progress * 10 + p.angle) * 0.5) * (0.5 + eased * 0.5)
    }
  }

  private renderParticles(): void {
    if (!this.ctx || !this.canvas) return

    const ctx = this.ctx
    const width = this.canvas.width / (window.devicePixelRatio || 1)
    const height = this.canvas.height / (window.devicePixelRatio || 1)

    ctx.clearRect(0, 0, width, height)

    for (const p of this.particles) {
      if (p.opacity <= 0) continue

      ctx.save()
      ctx.globalAlpha = p.opacity
      ctx.fillStyle = `hsl(${p.hue}, 100%, 55%)`
      ctx.shadowColor = `hsl(${p.hue}, 100%, 55%)`
      ctx.shadowBlur = 8

      ctx.beginPath()
      ctx.arc(p.x, p.y, p.size, 0, Math.PI * 2)
      ctx.fill()
      ctx.restore()
    }
  }

  private complete(): void {
    this.animationId = null

    // Fade out
    if (this.element) {
      this.element.style.transition = 'opacity 400ms ease-out'
      this.element.style.opacity = '0'
    }

    setTimeout(() => {
      this.hide()
      if (this.options.onComplete) {
        this.resolved = true
        this.options.onComplete()
      }
    }, 400)
  }

  private hide(): void {
    if (this.element) {
      this.element.classList.add('hidden')
      this.element.remove()
      this.element = null
    }
    window.removeEventListener('resize', this.resizeCanvas.bind(this))
  }
}

/* ============================================================================
 * Particle Type
 * ============================================================================ */

interface Particle {
  x: number
  y: number
  targetX: number
  targetY: number
  angle: number
  radius: number
  speed: number
  size: number
  delay: number
  progress: number
  opacity: number
  hue: number
}

/* ============================================================================
 * Alternative: Simple DOM-based Boot Animation (lighter weight)
 * ============================================================================ */

export class SimpleBootAnimation {
  private element: HTMLElement | null = null
  private options: Required<BootAnimationOptions>
  private resolved = false
  private promise: Promise<void> | null = null

  constructor(options: BootAnimationOptions = {}) {
    this.options = { ...DEFAULT_OPTIONS, ...options }
  }

  async play(): Promise<void> {
    if (this.promise) return this.promise

    this.promise = new Promise((resolve) => {
      this.options.onComplete = () => {
        this.resolved = true
        resolve()
      }
      this.createAndPlay()
    })

    return this.promise
  }

  skip(): void {
    this.hide()
    if (!this.resolved && this.options.onComplete) {
      this.resolved = true
      this.options.onComplete()
    }
  }

  private createAndPlay(): void {
    this.element = document.createElement('div')
    this.element.className = 'boot-screen'
    this.element.setAttribute('role', 'status')
    this.element.setAttribute('aria-live', 'polite')

    // Create particles as DOM elements
    const particlesHtml = Array.from({ length: this.options.particleCount }, (_, i) => {
      const angle = (Math.PI * 2 * i) / this.options.particleCount
      const delay = (i / this.options.particleCount) * 500
      const duration = 2000 + Math.random() * 1000

      return `
        <div class="boot-particle" style="
          --angle: ${angle}rad;
          --delay: ${delay}ms;
          --duration: ${duration}ms;
          --hue: ${20 + Math.random() * 30};
        " aria-hidden="true"></div>
      `
    }).join('')

    this.element.innerHTML = `
      <style>
        .boot-particle {
          position: absolute;
          width: 4px;
          height: 4px;
          border-radius: 50%;
          background: hsl(var(--hue), 100%, 55%);
          box-shadow: 0 0 8px hsl(var(--hue), 100%, 55%);
          left: 50%;
          top: 50%;
          transform: translate(-50%, -50%);
          opacity: 0;
          animation: particle-rise var(--duration) ease-out var(--delay) forwards;
        }
        @keyframes particle-rise {
          0% {
            transform: translate(-50%, -50%) translateY(0) scale(0);
            opacity: 0;
          }
          10% { opacity: 1; }
          90% { opacity: 1; }
          100% {
            transform: translate(-50%, -50%) translateY(calc(cos(var(--angle)) * -300px)) scale(1);
            opacity: 0;
          }
        }
      </style>
      <div class="boot-particles">${particlesHtml}</div>

      <div class="boot-logo" aria-hidden="true">
        <svg viewBox="0 0 64 64" fill="none" xmlns="http://www.w3.org/2000/svg">
          <defs>
            <linearGradient id="orbit-gradient-simple" x1="0%" y1="0%" x2="100%" y2="100%">
              <stop offset="0%" stop-color="#f97316"/>
              <stop offset="50%" stop-color="#fb923c"/>
              <stop offset="100%" stop-color="#f97316"/>
            </linearGradient>
          </defs>
          <circle cx="32" cy="32" r="28" stroke="url(#orbit-gradient-simple)" stroke-width="3" fill="none"/>
          <path d="M20 32 L28 40 L44 20" stroke="url(#orbit-gradient-simple)" stroke-width="4" stroke-linecap="round" stroke-linejoin="round" fill="none"/>
          <ellipse cx="32" cy="32" rx="35" ry="12" stroke="url(#orbit-gradient-simple)" stroke-width="1.5" fill="none" opacity="0.6">
            <animateTransform attributeName="transform" type="rotate" from="0 32 32" to="360 32 32" dur="8s" repeatCount="indefinite"/>
          </ellipse>
        </svg>
      </div>

      <div class="boot-scanlines" aria-hidden="true"></div>

      <div class="boot-text" aria-hidden="true">Initializing Orbit</div>

      <div class="boot-progress" aria-hidden="true">
        <div class="boot-progress-bar"></div>
      </div>
    `

    document.body.appendChild(this.element)

    // Animate progress bar
    const progressBar = this.element.querySelector('.boot-progress-bar') as HTMLElement
    if (progressBar) {
      progressBar.style.transition = `width ${this.options.duration}ms cubic-bezier(0.4, 0, 0.2, 1)`
      // Force reflow
      progressBar.getBoundingClientRect()
      progressBar.style.width = '100%'
    }

    // Auto-complete
    setTimeout(() => {
      this.complete()
    }, this.options.duration)
  }

  private complete(): void {
    if (this.element) {
      this.element.style.transition = 'opacity 400ms ease-out'
      this.element.style.opacity = '0'
    }

    setTimeout(() => {
      this.hide()
      if (this.options.onComplete) {
        this.resolved = true
        this.options.onComplete()
      }
    }, 400)
  }

  private hide(): void {
    if (this.element) {
      this.element.classList.add('hidden')
      this.element.remove()
      this.element = null
    }
  }
}

/* ============================================================================
 * Factory Function
 * ============================================================================ */

export function createBootAnimation(options: BootAnimationOptions = {}): BootAnimation | SimpleBootAnimation {
  // Use canvas-based animation by default, fallback to simple if needed
  const prefersReducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches

  if (prefersReducedMotion) {
    return new SimpleBootAnimation({ ...options, duration: 500 })
  }

  // Check if canvas is well supported
  const canvas = document.createElement('canvas')
  const ctx = canvas.getContext('2d')
  if (!ctx) {
    return new SimpleBootAnimation(options)
  }

  return new BootAnimation(options)
}