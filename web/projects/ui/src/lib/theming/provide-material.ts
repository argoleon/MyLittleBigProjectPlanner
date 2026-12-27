import { EnvironmentProviders, inject, makeEnvironmentProviders, provideAppInitializer } from '@angular/core';
import { MAT_FORM_FIELD_DEFAULT_OPTIONS } from '@angular/material/form-field';
import { MAT_ICON_DEFAULT_OPTIONS } from '@angular/material/icon';

import { ThemeService } from './theme.service';

/**
 * Angular Material defaults shared by every application: Material Symbols
 * Outlined icons (self-hosted, `material-symbols/outlined.css` in the
 * application styles) and outlined form fields, as in the mockups. The
 * light or dark mode the user chose applies from the first page, those
 * without the theme menu included (signing in, consent).
 */
export function provideMaterialDefaults(): EnvironmentProviders {
  return makeEnvironmentProviders([
    { provide: MAT_ICON_DEFAULT_OPTIONS, useValue: { fontSet: 'material-symbols-outlined' } },
    { provide: MAT_FORM_FIELD_DEFAULT_OPTIONS, useValue: { appearance: 'outline' } },
    provideAppInitializer(() => {
      inject(ThemeService);
    }),
  ]);
}
