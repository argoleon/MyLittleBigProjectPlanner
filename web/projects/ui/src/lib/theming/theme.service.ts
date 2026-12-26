import { DOCUMENT, Injectable, Signal, computed, inject, signal } from '@angular/core';

/** `system` follows the operating system; the others force a mode. */
export type ThemeMode = 'system' | 'light' | 'dark';

export const THEME_MODES: readonly ThemeMode[] = ['system', 'light', 'dark'];

/** The shape of components: Material's rounded corners, or nearly square ones. */
export type Corners = 'round' | 'sharp';

/** The attributes of `<html>` that change with the theme: what is drawn on a canvas follows them. */
export const THEME_ATTRIBUTES = ['data-theme', 'data-corners', 'data-custom-theme'];

/** A look to show: the product's colors, or the CSS variables of a custom theme. */
export interface ThemeLook {
  readonly corners: Corners;
  /** Custom themes only: tells one from another, and its versions. */
  readonly id?: string;
  readonly variables?: Readonly<Record<string, string>>;
}

/** A theme the menu offers: named by a translation key (the product's) or by its author. */
export interface ThemeOption {
  readonly id: string;
  readonly group: 'product' | 'organization' | 'personal';
  readonly labelKey?: string;
  readonly name?: string;
}

/** What offers themes and keeps the choice, instead of this device (the internal application). */
export interface ThemeManager {
  readonly options: Signal<readonly ThemeOption[]>;
  /** The `id` of the option chosen. */
  readonly selected: Signal<string>;
  pick(id: string): void;
}

/** The product's own themes. */
export const PRODUCT_THEMES: readonly ThemeOption[] = [
  { id: 'standard', group: 'product', labelKey: 'shell.theme.standard' },
  { id: 'sharp', group: 'product', labelKey: 'shell.theme.sharp' },
];

const MODE_ITEM = 'mlbpp.theme';
const CORNERS_ITEM = 'mlbpp.corners';

/**
 * Light or dark mode, and the theme shown in it. The theme
 * (`ui/styles/theme`) follows the system with `color-scheme: light dark`;
 * forcing a mode sets `<html data-theme>`, so every `--mat-sys-*` and
 * `--app-*` token switches without other code. Sharp corners are
 * `<html data-corners="sharp">`, and the colors of a custom theme CSS
 * variables of `<html>`.
 *
 * The mode is kept on this device. So is the theme, among the product's
 * own, unless a {@link ThemeManager} takes over.
 */
@Injectable({ providedIn: 'root' })
export class ThemeService {
  private readonly document = inject(DOCUMENT);
  private readonly modeSignal = signal<ThemeMode>(THEME_MODES.find((m) => m === this.stored(MODE_ITEM)) ?? 'system');
  private readonly cornersSignal = signal<Corners>(this.stored(CORNERS_ITEM) === 'sharp' ? 'sharp' : 'round');
  private readonly manager = signal<ThemeManager | null>(null);
  /** The variables set on `<html>`, to remove them all. */
  private variables: readonly string[] = [];

  readonly mode = this.modeSignal.asReadonly();
  /** The themes offered. */
  readonly options = computed(() => this.manager()?.options() ?? PRODUCT_THEMES);
  /** The `id` of the theme chosen. */
  readonly selected = computed(() => this.manager()?.selected() ?? (this.cornersSignal() === 'sharp' ? 'sharp' : 'standard'));

  constructor() {
    this.applyMode(this.modeSignal());
    this.show({ corners: this.cornersSignal() });
  }

  /** Switches the mode and remembers the choice. */
  use(mode: ThemeMode): void {
    this.modeSignal.set(mode);
    this.applyMode(mode);
    this.store(MODE_ITEM, mode);
  }

  /** Chooses one of the {@link options}. */
  pick(id: string): void {
    const manager = this.manager();
    if (manager) {
      manager.pick(id);
      return;
    }
    const corners = id === 'sharp' ? 'sharp' : 'round';
    this.cornersSignal.set(corners);
    this.show({ corners });
    this.store(CORNERS_ITEM, corners);
  }

  /** Leaves the choice of themes to `manager`, which calls {@link show}. */
  manage(manager: ThemeManager): void {
    this.manager.set(manager);
  }

  /** Shows `look` on the whole page. */
  show(look: ThemeLook): void {
    const root = this.document.documentElement;
    const entries = Object.entries(look.variables ?? {});
    const names = entries.map(([name]) => name);
    for (const name of this.variables) {
      if (!names.includes(name)) root.style.removeProperty(name);
    }
    for (const [name, value] of entries) root.style.setProperty(name, value);
    this.variables = names;
    // The attributes last: the canvases read the variables when they change.
    this.attribute('corners', look.corners === 'sharp' ? 'sharp' : null);
    this.attribute('customTheme', (names.length > 0 && look.id) || null);
  }

  private applyMode(mode: ThemeMode): void {
    this.attribute('theme', mode === 'system' ? null : mode);
  }

  private attribute(name: string, value: string | null): void {
    const root = this.document.documentElement;
    if (value === null) delete root.dataset[name];
    else if (root.dataset[name] !== value) root.dataset[name] = value;
  }

  private stored(item: string): string | null {
    try {
      return this.document.defaultView?.localStorage.getItem(item) ?? null;
    } catch {
      return null;
    }
  }

  private store(item: string, value: string): void {
    try {
      this.document.defaultView?.localStorage.setItem(item, value);
    } catch {
      // Storage disabled: the choice lasts until the page is reloaded.
    }
  }
}
