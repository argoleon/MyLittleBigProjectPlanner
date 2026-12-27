import { ApplicationInitStatus } from '@angular/core';
import { TestBed } from '@angular/core/testing';

import { provideMaterialDefaults } from './provide-material';

describe('provideMaterialDefaults', () => {
  beforeEach(() => {
    localStorage.clear();
    delete document.documentElement.dataset['theme'];
  });

  afterEach(() => {
    localStorage.clear();
    delete document.documentElement.dataset['theme'];
  });

  // A page without the theme menu (signing in) showed the system's mode
  // instead of the one chosen (L17-US04).
  it('applies the chosen mode at startup, before any component asks for it', async () => {
    localStorage.setItem('mlbpp.theme', 'dark');
    TestBed.configureTestingModule({ providers: [provideMaterialDefaults()] });
    await TestBed.inject(ApplicationInitStatus).donePromise;
    expect(document.documentElement.dataset['theme']).toBe('dark');
  });
});
