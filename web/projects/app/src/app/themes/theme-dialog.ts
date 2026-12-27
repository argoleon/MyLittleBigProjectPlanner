import { Component, computed, inject, linkedSignal, signal } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { FormControl, FormsModule, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  Corners,
  LocaleService,
  Theme,
  ThemeFields,
  ThemePalettes,
  createMyTheme,
  createTheme,
  errorTranslationKey,
  fieldErrorTranslationKey,
  formatNumber,
  isApiProblem,
  updateMyTheme,
  updateTheme,
} from 'ui';
import { PALETTE_COLORS, PaletteColor, PaletteProblem, ThemeColors, derivedPalettes, paletteProblems } from 'ui/custom-theme';

import { COLOR_PATTERN, PRODUCT_SEED } from '../portals/portal-appearance';
import { ColorField } from './color-field';
import { ThemePreview } from './theme-preview';

/** Longest name, as the API checks it. */
const NAME_MAX = 60;

/** Whose theme is edited: the organization's, or one of the account's own. */
export interface ThemeDialogData {
  readonly owner: 'organization' | 'personal';
  /** None: a new one. */
  readonly theme?: Theme;
}

/**
 * Creates or changes a theme. Simple mode: a main color and an accent, the
 * rest is derived; advanced mode: each color, light and dark, checked while
 * typing as the API does. Closes with the theme saved.
 */
@Component({
  selector: 'app-theme-dialog',
  imports: [
    ColorField,
    // The form itself: `ngSubmit`.
    FormsModule,
    MatButtonModule,
    MatButtonToggleModule,
    MatDialogModule,
    MatFormFieldModule,
    MatInputModule,
    ReactiveFormsModule,
    ThemePreview,
    TranslocoPipe,
  ],
  styleUrl: './theme-dialog.scss',
  templateUrl: './theme-dialog.html',
})
export class ThemeDialog {
  protected readonly data = inject<ThemeDialogData>(MAT_DIALOG_DATA);
  private readonly api = inject(Api);
  private readonly dialogRef = inject<MatDialogRef<ThemeDialog, Theme>>(MatDialogRef);
  private readonly transloco = inject(TranslocoService);
  private readonly locale = inject(LocaleService);
  private readonly idempotencyKey = crypto.randomUUID();
  /** Messages are translated again when the language changes. */
  private readonly language = toSignal(this.transloco.langChanges$);

  protected readonly nameMax = NAME_MAX;
  protected readonly paletteColors = PALETTE_COLORS;
  protected readonly schemes = ['light', 'dark'] as const;
  protected readonly name = new FormControl(this.data.theme?.name ?? '', {
    nonNullable: true,
    validators: [Validators.required, Validators.pattern(/\S/), Validators.maxLength(NAME_MAX)],
  });
  protected readonly mode = signal<'simple' | 'advanced'>(this.data.theme?.mode ?? 'simple');
  protected readonly corners = signal<Corners>(this.data.theme?.corners ?? 'round');
  protected readonly primary = signal(this.data.theme?.primaryColor ?? PRODUCT_SEED);
  /** '' when derived from the main color. */
  protected readonly accent = signal(this.data.theme?.accentColor ?? '');
  protected readonly palettes = signal<ThemePalettes | null>(this.data.theme?.colors ?? null);
  /** The mode whose colors are listed. */
  protected readonly edited = signal<'light' | 'dark'>('light');

  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  protected readonly primaryProblem = computed(() => (COLOR_PATTERN.test(this.primary()) ? null : this.text('themes.editor.format')));
  protected readonly accentProblem = computed(() =>
    !this.accent() || COLOR_PATTERN.test(this.accent()) ? null : this.text('themes.editor.format'),
  );
  /** What the API would refuse, in each mode. */
  protected readonly problems = computed(() => {
    const palettes = this.mode() === 'advanced' ? this.palettes() : null;
    return {
      light: palettes ? paletteProblems(palettes.light, false) : [],
      dark: palettes ? paletteProblems(palettes.dark, true) : [],
    };
  });
  protected readonly messages = computed(() => {
    const messages = new Map<PaletteColor, string>();
    for (const problem of this.problems()[this.edited()]) messages.set(problem.color, this.message(problem));
    return messages;
  });
  private readonly seedsValid = computed(() => !this.primaryProblem() && !this.accentProblem());
  private readonly valid = computed(
    () => this.seedsValid() && this.problems().light.length === 0 && this.problems().dark.length === 0,
  );

  /** What the preview shows: the last colors that are all colors. */
  protected readonly preview = linkedSignal<ThemeColors, ThemeColors>({
    source: () => ({
      mode: this.mode(),
      primaryColor: this.primary(),
      accentColor: this.accent() || null,
      colors: this.palettes(),
    }),
    computation: (colors, previous) => {
      const all = [...this.problems().light, ...this.problems().dark];
      const drawable = this.seedsValid() && !all.some((problem) => problem.code === 'format');
      return drawable ? colors : (previous?.value ?? { mode: 'simple', primaryColor: PRODUCT_SEED });
    },
  });

  /** The advanced mode starts from the colors of the simple one. */
  protected setMode(mode: 'simple' | 'advanced'): void {
    this.mode.set(mode);
    if (mode === 'advanced' && !this.palettes()) this.derive();
  }

  /** Computes every color again from the main one and the accent. */
  protected derive(): void {
    const primary = this.primaryProblem() ? PRODUCT_SEED : this.primary();
    this.palettes.set(derivedPalettes(primary, this.accentProblem() ? null : this.accent() || null));
  }

  protected setColor(color: PaletteColor, value: string): void {
    const edited = this.edited();
    this.palettes.update((palettes) => (palettes ? { ...palettes, [edited]: { ...palettes[edited], [color]: value } } : palettes));
  }

  protected async save(): Promise<void> {
    this.name.markAsTouched();
    this.errorKey.set(null);
    if (!this.valid()) {
      const { light, dark } = this.problems();
      if (this.problems()[this.edited()].length === 0 && light.length + dark.length > 0) {
        this.edited.set(light.length > 0 ? 'light' : 'dark');
      }
      this.errorKey.set('themes.editor.refused');
      return;
    }
    if (this.name.invalid) return;
    this.saving.set(true);
    try {
      this.dialogRef.close(await this.send(this.body()));
    } catch (error) {
      const nameError = isApiProblem(error) ? error.fieldErrors.find((e) => e.field === 'name') : undefined;
      if (nameError) this.name.setErrors({ api: fieldErrorTranslationKey(nameError.code) });
      else this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
    } finally {
      this.saving.set(false);
    }
  }

  private body(): ThemeFields {
    return {
      name: this.name.value.trim(),
      mode: this.mode(),
      corners: this.corners(),
      primaryColor: this.primary(),
      accentColor: this.accent() || null,
      colors: this.mode() === 'advanced' ? this.palettes() : null,
    };
  }

  private send(body: ThemeFields): Promise<Theme> {
    const { owner, theme } = this.data;
    if (theme) {
      const params = { id: theme.id, 'If-Match': `"${theme.version}"`, body };
      return owner === 'organization' ? this.api.invoke(updateTheme, params) : this.api.invoke(updateMyTheme, params);
    }
    const params = { 'Idempotency-Key': this.idempotencyKey, body };
    return owner === 'organization' ? this.api.invoke(createTheme, params) : this.api.invoke(createMyTheme, params);
  }

  private message(problem: PaletteProblem): string {
    if (problem.code !== 'low_contrast') return this.text(`themes.editor.${problem.code}`);
    // Rounded down: 4.46 is not shown as the 4.5 needed.
    const number = (value: number) => formatNumber(Math.floor(value * 10) / 10, this.locale.formattingLocale());
    return this.text('themes.editor.low_contrast', {
      ratio: number(problem.ratio ?? 0),
      needed: number(problem.needed ?? 0),
      behind: this.text(`themes.colors.${problem.behind}`),
    });
  }

  private text(translation: string, params?: Record<string, string>): string {
    this.language();
    return this.transloco.translate(translation, params);
  }
}
