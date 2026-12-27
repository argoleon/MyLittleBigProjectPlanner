/**
 * The colors of a custom theme (rules: `domain::themes` in the API).
 *
 * - Simple: a Material 3 scheme, light and dark, derived from the main color
 *   and the accent. The tones are the scheme's, so its contrasts hold
 *   whatever the color; unlike a portal's, its palettes keep the vividness
 *   of the color chosen.
 * - Advanced: the same, with the {@link PALETTE_COLORS} replaced by those
 *   chosen, for each mode. {@link paletteProblems} makes the checks of the
 *   API, to show them while editing.
 */
import { DynamicScheme, Hct, SchemeTonalSpot, TonalPalette, argbFromHex, hexFromArgb } from '@material/material-color-utilities';

import type { ThemePalette } from '../api/generated/models/theme-palette';
import type { ThemePalettes } from '../api/generated/models/theme-palettes';
import { ROLES, Role, toCssName } from './material-roles';

export type PaletteColor = keyof ThemePalette;

/** The colors chosen in an advanced theme, in the order of the editor. */
export const PALETTE_COLORS: readonly PaletteColor[] = [
  'background', 'navigation', 'panel', 'text', 'mutedText', 'outline',
  'primary', 'onPrimary', 'highlight', 'onHighlight', 'selection', 'onSelection', 'accent', 'onAccent',
];

/** What defines the colors of a theme. */
export interface ThemeColors {
  readonly mode: 'simple' | 'advanced';
  readonly primaryColor: string;
  readonly accentColor?: string | null;
  readonly colors?: ThemePalettes | null;
}

/** What needs which contrast: the color in front, the one behind, the ratio (as `domain::themes`). */
const CONTRASTS: readonly (readonly [PaletteColor, PaletteColor, number])[] = [
  ['text', 'background', 4.5],
  ['text', 'panel', 4.5],
  ['text', 'navigation', 4.5],
  ['mutedText', 'background', 4.5],
  ['mutedText', 'panel', 4.5],
  ['mutedText', 'navigation', 4.5],
  ['primary', 'background', 4.5],
  ['primary', 'panel', 4.5],
  ['primary', 'navigation', 4.5],
  ['outline', 'background', 3],
  ['outline', 'panel', 3],
  ['onPrimary', 'primary', 4.5],
  ['onHighlight', 'highlight', 4.5],
  ['onSelection', 'selection', 4.5],
  ['onAccent', 'accent', 4.5],
  ['highlight', 'primary', 3],
];
const SURFACES: readonly PaletteColor[] = ['background', 'panel', 'navigation'];
const LIGHT_SURFACE_MIN_LUMINANCE = 0.7;
const DARK_SURFACE_MAX_LUMINANCE = 0.08;

const HEX = /^#[0-9a-f]{6}$/i;

/** A color of a palette the API would refuse. */
export interface PaletteProblem {
  readonly color: PaletteColor;
  readonly code: 'format' | 'low_contrast' | 'too_dark' | 'too_light';
  /** For `low_contrast`: the color behind, the ratio found and the one needed. */
  readonly behind?: PaletteColor;
  readonly ratio?: number;
  readonly needed?: number;
}

/** The relative luminance of `#rrggbb` (WCAG 2.1). */
export function luminance(hex: string): number {
  const channel = (at: number) => {
    const value = parseInt(hex.slice(at, at + 2), 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * channel(1) + 0.7152 * channel(3) + 0.0722 * channel(5);
}

/** The contrast ratio of two colors, from 1 to 21. */
export function contrast(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)];
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

/** What the API would refuse in `palette`, at most one problem per color. */
export function paletteProblems(palette: ThemePalette, dark: boolean): PaletteProblem[] {
  const problems = new Map<PaletteColor, PaletteProblem>();
  for (const color of PALETTE_COLORS) {
    if (!HEX.test(palette[color])) problems.set(color, { color, code: 'format' });
  }
  const readable = (color: PaletteColor) => HEX.test(palette[color]);
  for (const color of SURFACES) {
    if (!readable(color)) continue;
    const value = luminance(palette[color]);
    if (dark && value > DARK_SURFACE_MAX_LUMINANCE) problems.set(color, { color, code: 'too_light' });
    if (!dark && value < LIGHT_SURFACE_MIN_LUMINANCE) problems.set(color, { color, code: 'too_dark' });
  }
  for (const [color, behind, needed] of CONTRASTS) {
    if (problems.has(color) || !readable(color) || !readable(behind)) continue;
    const ratio = contrast(palette[color], palette[behind]);
    if (ratio < needed) problems.set(color, { color, code: 'low_contrast', behind, ratio, needed });
  }
  return PALETTE_COLORS.flatMap((color) => problems.get(color) ?? []);
}

/** The Material 3 scheme of a main color and an accent. */
function schemeOf(primaryHex: string, accentHex: string | null | undefined, isDark: boolean): DynamicScheme {
  const source = Hct.fromInt(argbFromHex(primaryHex));
  const { hue, chroma } = source;
  const accent = accentHex ? Hct.fromInt(argbFromHex(accentHex)) : null;
  // A gray main color gives a gray theme: no color is brought in.
  return new DynamicScheme({
    sourceColorArgb: source.toInt(),
    // The library does not export its variants.
    variant: new SchemeTonalSpot(source, isDark, 0).variant,
    contrastLevel: 0,
    isDark,
    primaryPalette: TonalPalette.fromHueAndChroma(hue, chroma),
    secondaryPalette: TonalPalette.fromHueAndChroma(hue, Math.min(16, chroma / 2)),
    tertiaryPalette: accent
      ? TonalPalette.fromHueAndChroma(accent.hue, accent.chroma)
      : TonalPalette.fromHueAndChroma((hue + 60) % 360, Math.min(24, chroma)),
    neutralPalette: TonalPalette.fromHueAndChroma(hue, Math.min(6, chroma / 6)),
    neutralVariantPalette: TonalPalette.fromHueAndChroma(hue, Math.min(8, chroma / 4)),
  });
}

const colorOf = (scheme: DynamicScheme, role: Role) => hexFromArgb((scheme as unknown as Record<Role, number>)[role]);

/** The role each color of a palette starts from. */
const SOURCE_ROLES: Readonly<Record<PaletteColor, Role>> = {
  background: 'surface',
  panel: 'surfaceContainer',
  navigation: 'surfaceContainerLow',
  text: 'onSurface',
  mutedText: 'onSurfaceVariant',
  outline: 'outline',
  primary: 'primary',
  onPrimary: 'onPrimary',
  highlight: 'primaryContainer',
  onHighlight: 'onPrimaryContainer',
  selection: 'secondaryContainer',
  onSelection: 'onSecondaryContainer',
  accent: 'tertiaryContainer',
  onAccent: 'onTertiaryContainer',
};

/** The colors an advanced theme starts from: those of the simple one. */
export function derivedPalettes(primary: string, accent?: string | null): ThemePalettes {
  const palette = (isDark: boolean) => {
    const scheme = schemeOf(primary, accent, isDark);
    return Object.fromEntries(PALETTE_COLORS.map((color) => [color, colorOf(scheme, SOURCE_ROLES[color])])) as unknown as ThemePalette;
  };
  return { light: palette(false), dark: palette(true) };
}

/** `a` with a share of `b`, from 0 to 1. */
function mix(a: string, b: string, share: number): string {
  const part = (at: number) => {
    const [x, y] = [a, b].map((hex) => parseInt(hex.slice(at, at + 2), 16));
    return Math.round(x + (y - x) * share).toString(16).padStart(2, '0');
  };
  return `#${part(1)}${part(3)}${part(5)}`;
}

/** The roles given by the colors chosen: every surface and its text, whose contrasts are checked. */
function rolesOf(palette: ThemePalette): Partial<Record<Role, string>> {
  const { background, panel, navigation, text, mutedText, outline, primary, highlight, selection, accent } = palette;
  return {
    background, surface: background, surfaceBright: background, surfaceDim: background, surfaceContainerLowest: background,
    surfaceContainerLow: navigation,
    surfaceContainer: panel, surfaceContainerHigh: panel, surfaceContainerHighest: panel, surfaceVariant: panel,
    onSurface: text, onBackground: text, onSurfaceVariant: mutedText,
    inverseSurface: text, inverseOnSurface: background, inversePrimary: background,
    outline, outlineVariant: mix(background, text, 0.2),
    primary, onPrimary: palette.onPrimary, surfaceTint: primary,
    primaryContainer: highlight, onPrimaryContainer: palette.onHighlight,
    secondary: mutedText, onSecondary: background,
    secondaryContainer: selection, onSecondaryContainer: palette.onSelection,
    tertiaryContainer: accent, onTertiaryContainer: palette.onAccent,
  };
}

/** The first tone from `start` whose contrast with `background` reaches 3:1, toward the text's side. */
function graphicTone(palette: TonalPalette, start: number, background: string, dark: boolean): string {
  let tone = start;
  while (tone > 0 && tone < 100 && contrast(hexFromArgb(palette.tone(tone)), background) < 3) tone += dark ? 1 : -1;
  return hexFromArgb(palette.tone(tone));
}

/** The --app-* tokens tied to the palettes of the product (`_app-tokens.scss`), for this scheme. */
function appTokens(scheme: DynamicScheme, background: string, palette: ThemePalette | null): Record<string, string> {
  const dark = scheme.isDark;
  const { primaryPalette: primary, secondaryPalette: secondary, tertiaryPalette: tertiary, neutralVariantPalette: neutral } = scheme;
  const tone = (of: TonalPalette, light: number, night: number) => hexFromArgb(of.tone(dark ? night : light));
  const graphic = (of: TonalPalette, light: number, night: number) => graphicTone(of, dark ? night : light, background, dark);
  // Hatched under the text: as marked as the text's contrast allows.
  let confidential = tone(neutral, 80, 30);
  if (palette) {
    let share = 0.2;
    while (share > 0 && contrast(mix(palette.panel, palette.text, share), palette.text) < 4.5) share -= 0.02;
    confidential = mix(palette.panel, palette.text, Math.max(0, share));
  }
  return {
    '--app-chart-1': graphic(primary, 40, 80),
    '--app-chart-2': graphic(tertiary, 40, 80),
    '--app-chart-5': graphic(primary, 60, 60),
    '--app-chart-6': graphic(tertiary, 60, 60),
    '--app-chart-7': graphic(secondary, 40, 80),
    '--app-chart-8': graphic(neutral, 50, 70),
    '--app-load-1': tone(primary, 90, 20),
    '--app-load-1-on': tone(primary, 10, 90),
    '--app-load-2': tone(primary, 80, 30),
    '--app-load-2-on': tone(primary, 10, 90),
    '--app-load-3': tone(primary, 70, 40),
    '--app-load-3-on': tone(primary, 10, 100),
    '--app-load-4': tone(primary, 40, 80),
    '--app-load-4-on': tone(primary, 100, 20),
    '--app-load-confidential-a': confidential,
    '--app-load-provisional-a': tone(primary, 80, 30),
    '--app-load-provisional-b': tone(primary, 95, 10),
    '--app-load-provisional-on': tone(primary, 10, 90),
  };
}

/** The CSS variables of a theme, each a `light-dark()` pair. */
export function customThemeVariables(theme: ThemeColors): Record<string, string> {
  const values = (isDark: boolean): Record<string, string> => {
    const scheme = schemeOf(theme.primaryColor, theme.accentColor, isDark);
    const palette = theme.mode === 'advanced' && theme.colors ? theme.colors[isDark ? 'dark' : 'light'] : null;
    const chosen = palette ? rolesOf(palette) : {};
    const roles = Object.fromEntries(ROLES.map((role) => [toCssName(role), chosen[role] ?? colorOf(scheme, role)]));
    return { ...roles, ...appTokens(scheme, roles[toCssName('surface')], palette) };
  };
  const [light, dark] = [values(false), values(true)];
  return Object.fromEntries(Object.keys(light).map((name) => [name, `light-dark(${light[name]}, ${dark[name]})`]));
}
