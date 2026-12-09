import { Portal, PortalAppearance, PortalLogoRef } from 'ui';

/** Brand colors offered first (mockup 23), with the key of their name. */
export const BRAND_PRESETS = [
  { color: '#0b6e4f', nameKey: 'portals.appearance.colors.green' },
  { color: '#3b5ba9', nameKey: 'portals.appearance.colors.blue' },
  { color: '#7b4fa0', nameKey: 'portals.appearance.colors.violet' },
  { color: '#8a5a00', nameKey: 'portals.appearance.colors.brown' },
  { color: '#b3261e', nameKey: 'portals.appearance.colors.red' },
] as const;

/** The product's seed color (`_palettes.scss`), where a custom color starts. */
export const PRODUCT_SEED = '#769cdf';

/** A brand color as the API takes it. */
export const COLOR_PATTERN = /^#[0-9a-fA-F]{6}$/;

/** Longest welcome headline, as the API checks it. */
export const WELCOME_MAX = 120;

/** Logos the API takes: PNG, JPEG or WebP, 2 MB at most. */
export const LOGO_TYPES = ['image/png', 'image/jpeg', 'image/webp'] as const;
export const LOGO_MAX_BYTES = 2 * 1024 * 1024;

/** Where the colors of the toggles stand: no color, a preset, or another. */
export type Swatch = 'none' | 'custom' | (typeof BRAND_PRESETS)[number]['color'];

/** The swatch selected for `color` ('' for none). */
export function swatchOf(color: string): Swatch {
  if (!color) return 'none';
  const preset = BRAND_PRESETS.find((p) => p.color === color.toLowerCase());
  return preset ? preset.color : 'custom';
}

/** What the Appearance tab edits. */
export interface AppearanceValue {
  /** `#rrggbb`, or '' for the product's theme. */
  readonly brandColor: string;
  readonly welcome: { readonly fr: string; readonly en: string };
  readonly logo: PortalLogoRef | null;
}

export function appearanceValueOf(portal: Portal): AppearanceValue {
  return {
    brandColor: portal.brandColor ?? '',
    welcome: { fr: portal.welcomeTranslations['fr'] ?? '', en: portal.welcomeTranslations['en'] ?? '' },
    logo: portal.logo ?? null,
  };
}

/** The body to save: the color in lower case, headlines trimmed, empty ones left out. */
export function appearanceBodyOf(value: AppearanceValue): PortalAppearance {
  const welcomeTranslations: Record<string, string> = {};
  for (const language of ['fr', 'en'] as const) {
    const text = value.welcome[language].trim();
    if (text) welcomeTranslations[language] = text;
  }
  return {
    brandColor: value.brandColor ? value.brandColor.toLowerCase() : null,
    welcomeTranslations,
    logoId: value.logo?.id ?? null,
  };
}

export function sameAppearance(a: AppearanceValue, b: AppearanceValue): boolean {
  return JSON.stringify(appearanceBodyOf(a)) === JSON.stringify(appearanceBodyOf(b));
}

/** Why a file is not taken as a logo, before sending it; null if it is. */
export function logoRefusal(file: File): 'type' | 'size' | null {
  if (!(LOGO_TYPES as readonly string[]).includes(file.type)) return 'type';
  if (file.size === 0 || file.size > LOGO_MAX_BYTES) return 'size';
  return null;
}

/** Where the image of the logo `logoId` of the portal `portalId` is, for its admins. */
export function logoContentUrl(portalId: string, logoId: string): string {
  return `/api/v1/portals/${portalId}/logos/${logoId}/content`;
}
