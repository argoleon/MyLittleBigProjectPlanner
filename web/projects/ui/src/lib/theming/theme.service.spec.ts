import { signal } from '@angular/core';
import { TestBed } from '@angular/core/testing';

import { ThemeService } from './theme.service';

describe('ThemeService', () => {
  beforeEach(() => {
    localStorage.clear();
    for (const name of ['theme', 'corners', 'customTheme']) delete document.documentElement.dataset[name];
  });

  it('follows the system by default', () => {
    const theme = TestBed.inject(ThemeService);
    expect(theme.mode()).toBe('system');
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
  });

  it('forces light or dark with <html data-theme>, then back to the system', () => {
    const theme = TestBed.inject(ThemeService);
    theme.use('dark');
    expect(document.documentElement.dataset['theme']).toBe('dark');
    theme.use('light');
    expect(document.documentElement.dataset['theme']).toBe('light');
    theme.use('system');
    expect(document.documentElement.hasAttribute('data-theme')).toBe(false);
  });

  it('squares the corners whatever the mode, and remembers it', () => {
    const theme = TestBed.inject(ThemeService);
    expect(theme.options().map((option) => option.id)).toEqual(['standard', 'sharp']);
    expect(theme.selected()).toBe('standard');
    theme.use('dark');
    theme.pick('sharp');
    expect({ ...document.documentElement.dataset }).toEqual({ theme: 'dark', corners: 'sharp' });
    TestBed.resetTestingModule();
    delete document.documentElement.dataset['corners'];

    const again = TestBed.inject(ThemeService);
    expect(again.selected()).toBe('sharp');
    expect(document.documentElement.dataset['corners']).toBe('sharp');
    again.pick('standard');
    expect(document.documentElement.hasAttribute('data-corners')).toBe(false);
  });

  it('shows the variables of a custom theme, then removes them all', () => {
    const theme = TestBed.inject(ThemeService);
    const root = document.documentElement;
    theme.show({ corners: 'sharp', id: 'a:1', variables: { '--mat-sys-primary': '#123456', '--app-chart-1': '#654321' } });
    expect(root.dataset['customTheme']).toBe('a:1');
    expect(root.style.getPropertyValue('--app-chart-1')).toBe('#654321');
    theme.show({ corners: 'round', id: 'b:1', variables: { '--mat-sys-primary': '#abcdef' } });
    expect(root.style.getPropertyValue('--mat-sys-primary')).toBe('#abcdef');
    expect(root.style.getPropertyValue('--app-chart-1')).toBe('');
    theme.show({ corners: 'round' });
    expect(root.style.getPropertyValue('--mat-sys-primary')).toBe('');
    expect(root.hasAttribute('data-custom-theme')).toBe(false);
  });

  it('leaves the choice of themes to a manager', () => {
    const theme = TestBed.inject(ThemeService);
    const pick = vi.fn();
    theme.manage({
      options: signal([{ id: 'organization:1', group: 'organization', name: 'Forest' }]),
      selected: signal('organization:1'),
      pick,
    });
    expect(theme.options()).toHaveLength(1);
    expect(theme.selected()).toBe('organization:1');
    theme.pick('sharp');
    expect(pick).toHaveBeenCalledWith('sharp');
    expect(localStorage.getItem('mlbpp.corners')).toBeNull();
  });

  it('remembers the choice', () => {
    TestBed.inject(ThemeService).use('dark');
    expect(localStorage.getItem('mlbpp.theme')).toBe('dark');
    TestBed.resetTestingModule();
    delete document.documentElement.dataset['theme'];

    const restored = TestBed.inject(ThemeService);
    expect(restored.mode()).toBe('dark');
    expect(document.documentElement.dataset['theme']).toBe('dark');
  });

  it('ignores an invalid stored mode', () => {
    localStorage.setItem('mlbpp.theme', 'sepia');
    expect(TestBed.inject(ThemeService).mode()).toBe('system');
  });
});
