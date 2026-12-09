import { applyPortalTheme, clearPortalTheme, portalThemeVariables } from './portal-theme';

/** The light and dark colors of a `light-dark(#…, #…)` declaration. */
function pair(value: string): [string, string] {
  const match = /^light-dark\((#[0-9a-f]{6}), (#[0-9a-f]{6})\)$/.exec(value);
  if (!match) throw new Error(`not a light-dark pair of colors: ${value}`);
  return [match[1], match[2]];
}

/** WCAG relative luminance of `#rrggbb`. */
function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast ratio of two colors. */
function contrast(a: string, b: string): number {
  const [x, y] = [luminance(a), luminance(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
}

/** Brand colors of every kind: the presets, very light, very dark, grey, saturated. */
const BRANDS = ['#769cdf', '#0b6e4f', '#3b5ba9', '#7b4fa0', '#8a5a00', '#b3261e', '#ffeb3b', '#00ffff', '#111111', '#808080', '#ff00ff'];

/** Text on its container: pairs Angular Material draws text with. */
const TEXT_ON = [
  ['--mat-sys-on-primary', '--mat-sys-primary'],
  ['--mat-sys-on-primary-container', '--mat-sys-primary-container'],
  ['--mat-sys-on-secondary-container', '--mat-sys-secondary-container'],
  ['--mat-sys-on-surface', '--mat-sys-surface'],
  ['--mat-sys-on-surface-variant', '--mat-sys-surface-container-highest'],
  ['--mat-sys-on-error', '--mat-sys-error'],
  ['--mat-sys-primary', '--mat-sys-surface'],
] as const;

describe('portal theme', () => {
  it('gives every --mat-sys-* color role a light and a dark value', () => {
    const vars = portalThemeVariables('#0b6e4f');
    expect(Object.keys(vars)).toHaveLength(49);
    for (const [name, value] of Object.entries(vars)) {
      expect(name).toMatch(/^--mat-sys-[a-z-]+$/);
      expect(() => pair(value)).not.toThrow();
    }
    const [light, dark] = pair(vars['--mat-sys-primary']);
    expect(light).not.toBe(dark);
    // Light surfaces are light, dark surfaces dark.
    const [lightSurface, darkSurface] = pair(vars['--mat-sys-surface']);
    expect(luminance(lightSurface)).toBeGreaterThan(0.8);
    expect(luminance(darkSurface)).toBeLessThan(0.05);
  });

  it('derives the scheme from the brand color', () => {
    const green = pair(portalThemeVariables('#0b6e4f')['--mat-sys-primary']);
    const violet = pair(portalThemeVariables('#7b4fa0')['--mat-sys-primary']);
    expect(green).not.toEqual(violet);
    // A green brand gives a green primary: more green than red or blue.
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(green[0].slice(i, i + 2), 16));
    expect(g).toBeGreaterThan(r);
    expect(g).toBeGreaterThan(b);
  });

  it('keeps text readable (WCAG AA, 4.5:1) in light and dark, whatever the brand color', () => {
    for (const brand of BRANDS) {
      const vars = portalThemeVariables(brand);
      for (const [text, background] of TEXT_ON) {
        const [textLight, textDark] = pair(vars[text]);
        const [backLight, backDark] = pair(vars[background]);
        expect(contrast(textLight, backLight), `${brand} light ${text} on ${background}`).toBeGreaterThanOrEqual(4.5);
        expect(contrast(textDark, backDark), `${brand} dark ${text} on ${background}`).toBeGreaterThanOrEqual(4.5);
      }
    }
  });

  it('sets the tokens on an element, and clears them', () => {
    const element = document.createElement('div');
    element.style.setProperty('--app-spacing', '8px');
    applyPortalTheme(element, '#0b6e4f');
    expect(element.style.getPropertyValue('--mat-sys-primary')).toBe(portalThemeVariables('#0b6e4f')['--mat-sys-primary']);
    expect(element.style.getPropertyValue('--mat-sys-on-surface')).toMatch(/^light-dark\(/);
    clearPortalTheme(element);
    expect(element.style.getPropertyValue('--mat-sys-primary')).toBe('');
    expect(element.style.getPropertyValue('--app-spacing'), 'other properties stay').toBe('8px');
  });
});
