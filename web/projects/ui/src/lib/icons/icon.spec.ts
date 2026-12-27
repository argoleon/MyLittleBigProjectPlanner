import { FALLBACK_ICON, IconPipe, iconOrFallback } from './icon';
import { ICON_NAMES } from './icon-names';

describe('iconOrFallback', () => {
  it('keeps an icon the font holds', () => {
    expect(iconOrFallback('flag', new Set(['flag']))).toBe('flag');
  });

  it('falls back for an icon the font lacks, or none', () => {
    const names = new Set(['flag']);
    expect(iconOrFallback('rocket', names)).toBe(FALLBACK_ICON);
    expect(iconOrFallback('', names)).toBe(FALLBACK_ICON);
    expect(iconOrFallback(null, names)).toBe(FALLBACK_ICON);
    expect(iconOrFallback(undefined, names)).toBe(FALLBACK_ICON);
  });

  it('reads the generated list of the font by default, the fallback in it', () => {
    expect(ICON_NAMES.has(FALLBACK_ICON)).toBe(true);
    expect(iconOrFallback(FALLBACK_ICON)).toBe(FALLBACK_ICON);
    expect(iconOrFallback('no_such_icon_name')).toBe(FALLBACK_ICON);
  });

  it('is a pipe', () => {
    expect(new IconPipe().transform('no_such_icon_name')).toBe(FALLBACK_ICON);
  });
});
