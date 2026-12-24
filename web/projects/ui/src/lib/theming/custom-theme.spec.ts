import type { ThemePalette } from '../api/generated/models/theme-palette';
import { contrast, customThemeVariables, derivedPalettes, paletteProblems } from './custom-theme';

/** Main colors all around the wheel, vivid, dull and gray. */
const COLORS = [
  '#ff0000', '#ff8800', '#ffee00', '#88cc00', '#00aa44', '#00cccc', '#0066ff', '#3300ff', '#9900cc', '#ff0099',
  '#769cdf', '#5d4037', '#777777', '#000000', '#ffffff',
];

/** The light and dark values of a variable. */
function pair(variables: Record<string, string>, name: string): [string, string] {
  const [, light, dark] = /^light-dark\((#[0-9a-f]{6}), (#[0-9a-f]{6})\)$/.exec(variables[name])!;
  return [light, dark];
}

describe('custom themes', () => {
  it.each(COLORS)('derives from %s palettes the API accepts', (color) => {
    for (const accent of [null, ...COLORS.slice(0, 11)]) {
      const palettes = derivedPalettes(color, accent);
      expect(paletteProblems(palettes.light, false), `${color} ${accent} light`).toEqual([]);
      expect(paletteProblems(palettes.dark, true), `${color} ${accent} dark`).toEqual([]);
    }
  });

  it('keeps the vividness of the main color, and brings none into a gray theme', () => {
    const vivid = pair(customThemeVariables({ mode: 'simple', primaryColor: '#ff0000' }), '--mat-sys-primary')[0];
    expect(parseInt(vivid.slice(1, 3), 16)).toBeGreaterThan(180);
    const [gray] = pair(customThemeVariables({ mode: 'simple', primaryColor: '#777777' }), '--mat-sys-tertiary');
    const [r, g, b] = [1, 3, 5].map((at) => parseInt(gray.slice(at, at + 2), 16));
    expect(Math.max(r, g, b) - Math.min(r, g, b)).toBeLessThan(8);
  });

  it('takes the accent for what is set apart from the main color', () => {
    const own = customThemeVariables({ mode: 'simple', primaryColor: '#2e7d32', accentColor: '#ff8f00' });
    const derived = customThemeVariables({ mode: 'simple', primaryColor: '#2e7d32' });
    expect(own['--mat-sys-primary']).toBe(derived['--mat-sys-primary']);
    expect(own['--mat-sys-tertiary-container']).not.toBe(derived['--mat-sys-tertiary-container']);
    expect(own['--app-chart-2']).not.toBe(derived['--app-chart-2']);
  });

  it.each(COLORS)('keeps charts and workload readable from %s', (color) => {
    const variables = customThemeVariables({ mode: 'simple', primaryColor: color, accentColor: color });
    const surfaces = pair(variables, '--mat-sys-surface');
    for (const chart of [1, 2, 5, 6, 7, 8]) {
      pair(variables, `--app-chart-${chart}`).forEach((value, i) => expect(contrast(value, surfaces[i])).toBeGreaterThanOrEqual(3));
    }
    for (const level of ['1', '2', '3', '4']) {
      const on = pair(variables, `--app-load-${level}-on`);
      pair(variables, `--app-load-${level}`).forEach((value, i) => expect(contrast(value, on[i])).toBeGreaterThanOrEqual(4.5));
    }
  });

  it('puts the colors chosen in place of the derived ones, in each mode', () => {
    const colors = derivedPalettes('#2e7d32');
    colors.light = { ...colors.light, background: '#fff8e1', panel: '#ffecb3', text: '#3e2723' };
    const variables = customThemeVariables({ mode: 'advanced', primaryColor: '#2e7d32', colors });
    expect(pair(variables, '--mat-sys-surface')).toEqual(['#fff8e1', colors.dark.background]);
    expect(pair(variables, '--mat-sys-surface-container-highest')[0]).toBe('#ffecb3');
    expect(pair(variables, '--mat-sys-on-surface')[0]).toBe('#3e2723');
    // Simple again: the colors chosen are left aside.
    const simple = customThemeVariables({ mode: 'simple', primaryColor: '#2e7d32', colors });
    expect(pair(simple, '--mat-sys-surface')[0]).not.toBe('#fff8e1');
  });

  it('keeps the colors a theme does not change readable on the darkest and lightest surfaces allowed', () => {
    const colors = derivedPalettes('#2e7d32');
    // Luminances just within 0.70 and 0.08.
    for (const surface of ['background', 'panel', 'navigation'] as const) {
      colors.light = { ...colors.light, [surface]: '#dadada', text: '#000000', mutedText: '#222222' };
      colors.dark = { ...colors.dark, [surface]: '#4f4f4f', text: '#ffffff', mutedText: '#ffffff', primary: '#ffffff', outline: '#ffffff' };
    }
    expect(paletteProblems(colors.light, false).map((p) => p.code)).not.toContain('too_dark');
    expect(paletteProblems(colors.dark, true).map((p) => p.code)).not.toContain('too_light');
    const variables = customThemeVariables({ mode: 'advanced', primaryColor: '#2e7d32', colors });
    for (const name of ['--mat-sys-error', '--mat-sys-tertiary']) {
      const [light, dark] = pair(variables, name);
      expect(contrast(light, '#dadada'), name).toBeGreaterThanOrEqual(4.5);
      expect(contrast(dark, '#4f4f4f'), name).toBeGreaterThanOrEqual(4.5);
    }
    const hatch = pair(variables, '--app-load-confidential-a');
    expect(contrast(hatch[0], '#000000')).toBeGreaterThanOrEqual(4.5);
    expect(contrast(hatch[1], '#ffffff')).toBeGreaterThanOrEqual(4.5);
  });

  it('says what the API would refuse, once per color', () => {
    const { light, dark } = derivedPalettes('#415f91');
    const faint: ThemePalette = { ...light, text: '#aaaaaa', panel: '#333333', selection: 'blue' };
    const problems = paletteProblems(faint, false);
    expect(problems.find((p) => p.color === 'panel')).toEqual({ color: 'panel', code: 'too_dark' });
    expect(problems.find((p) => p.color === 'selection')).toEqual({ color: 'selection', code: 'format' });
    expect(problems.filter((p) => p.color === 'text')).toEqual([
      { color: 'text', code: 'low_contrast', behind: 'background', ratio: expect.closeTo(2.2, 0), needed: 4.5 },
    ]);
    expect(paletteProblems({ ...dark, navigation: '#ffffff' }, true)).toContainEqual({ color: 'navigation', code: 'too_light' });
  });
});
