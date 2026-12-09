import { Component, ElementRef, InjectionToken, computed, effect, inject, signal, untracked, viewChildren } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleChange, MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatIconModule } from '@angular/material/icon';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  AttachmentUploader,
  LocaleService,
  Portal,
  PortalLogo,
  PortalLogoRef,
  errorTranslationKey,
  getPortalLogo,
  isApiProblem,
  updatePortalAppearance,
} from 'ui';

import { placeApiErrors } from '../configuration/form-errors';
import {
  AppearanceValue,
  BRAND_PRESETS,
  COLOR_PATTERN,
  LOGO_TYPES,
  PRODUCT_SEED,
  Swatch,
  WELCOME_MAX,
  appearanceBodyOf,
  appearanceValueOf,
  logoContentUrl,
  logoRefusal,
  sameAppearance,
  swatchOf,
} from './portal-appearance';
import { PortalContext } from './portal-settings-page';

/** How long to wait between two looks at a logo being scanned, and how many looks before giving up. */
export const LOGO_SCAN_POLL = new InjectionToken<{ intervalMs: number; looks: number }>('LOGO_SCAN_POLL', {
  providedIn: 'root',
  factory: () => ({ intervalMs: 1000, looks: 60 }),
});

/**
 * "Appearance" tab of a portal's settings (mockup 23, L13-US07): the brand
 * color (presets, or any color), from which the portal's whole Material 3
 * scheme is derived, light and dark; the logo of its header, scanned and
 * drawn again by the server before it can be chosen; the welcome headline
 * of its home in French and English. A live preview, light and dark,
 * themed with the same function as the portal (`ui/portal-theme`). Saved
 * with the version it was read at.
 */
@Component({
  selector: 'app-portal-appearance-tab',
  imports: [
    MatButtonModule,
    MatButtonToggleModule,
    MatFormFieldModule,
    MatIconModule,
    MatInputModule,
    MatProgressBarModule,
    ReactiveFormsModule,
    TranslocoPipe,
  ],
  styleUrl: './portal-appearance-tab.scss',
  templateUrl: './portal-appearance-tab.html',
})
export class PortalAppearanceTab {
  private readonly api = inject(Api);
  private readonly uploader = inject(AttachmentUploader);
  private readonly context = inject(PortalContext);
  private readonly language = inject(LocaleService).language;
  private readonly poll = inject(LOGO_SCAN_POLL);

  protected readonly portal = this.context.portal;
  protected readonly presets = BRAND_PRESETS;
  protected readonly productSeed = PRODUCT_SEED;
  protected readonly welcomeMax = WELCOME_MAX;
  protected readonly logoTypes = LOGO_TYPES.join(',');
  protected readonly form = inject(FormBuilder).nonNullable.group({
    brandColor: ['', Validators.pattern(COLOR_PATTERN)],
    welcomeTranslations: inject(FormBuilder).nonNullable.group({
      fr: ['', Validators.maxLength(WELCOME_MAX)],
      en: ['', Validators.maxLength(WELCOME_MAX)],
    }),
  });
  /** The logo chosen: the portal's, a new one once clean, or none. */
  protected readonly logo = signal<PortalLogoRef | null>(null);
  /** Uploading or scanning a new logo. */
  protected readonly checking = signal(false);
  protected readonly logoNotice = signal<string | null>(null);
  protected readonly saving = signal(false);
  protected readonly notice = signal<{ ok: boolean; key: string } | null>(null);

  private readonly color = signal('');
  private readonly welcome = signal({ fr: '', en: '' });
  /** The color the form holds, if it is one. */
  protected readonly validColor = computed(() => (COLOR_PATTERN.test(this.color()) ? this.color().toLowerCase() : ''));
  /** "Other" picked, or a color other than the presets read: the color is typed or picked. */
  private readonly customMode = signal(false);
  protected readonly swatch = computed<Swatch>(() => (this.customMode() ? 'custom' : swatchOf(this.validColor())));
  /** The headline the preview shows, in the language of the page. */
  protected readonly headline = computed(() => {
    const welcome = this.welcome();
    const mine = welcome[this.language() as 'fr' | 'en'] ?? '';
    return mine.trim() || welcome.fr.trim() || welcome.en.trim() || this.portal()?.name || '';
  });
  protected readonly logoUrl = computed(() => {
    const [portal, logo] = [this.portal(), this.logo()];
    return portal && logo ? logoContentUrl(portal.id, logo.id) : null;
  });

  private readonly baseline = signal<AppearanceValue | null>(null);
  private readonly current = computed<AppearanceValue>(() => ({
    brandColor: this.color(),
    welcome: this.welcome(),
    logo: this.logo(),
  }));
  /** Whether there are changes not saved yet. */
  readonly dirty = computed(() => {
    const base = this.baseline();
    return !!base && !sameAppearance(base, this.current());
  });

  private readonly previews = viewChildren<ElementRef<HTMLElement>>('preview');

  constructor() {
    this.form.controls.brandColor.valueChanges.pipe(takeUntilDestroyed()).subscribe((color) => this.color.set(color));
    this.form.controls.welcomeTranslations.valueChanges
      .pipe(takeUntilDestroyed())
      .subscribe(() => this.welcome.set(this.form.controls.welcomeTranslations.getRawValue()));
    // The portal loaded or saved: the form starts from it, unless it holds
    // changes not saved yet.
    effect(() => {
      const portal = this.portal();
      if (portal) untracked(() => this.load(portal));
    });
    // The preview follows the color, with the portal's own theming.
    effect(() => {
      const [color, panes] = [this.validColor(), this.previews()];
      void this.theme(color, panes.map((pane) => pane.nativeElement));
    });
  }

  protected pickSwatch(change: MatButtonToggleChange): void {
    const swatch = change.value as Swatch;
    this.customMode.set(swatch === 'custom');
    if (swatch === 'custom') {
      if (!this.validColor()) this.setColor(PRODUCT_SEED);
      return;
    }
    this.setColor(swatch === 'none' ? '' : swatch);
  }

  protected setColor(color: string): void {
    this.form.controls.brandColor.setValue(color);
    this.form.controls.brandColor.markAsDirty();
  }

  /** Uploads the file picked as the new logo, then waits for its scan. */
  protected async pickLogo(input: HTMLInputElement, portal: Portal): Promise<void> {
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    const refusal = logoRefusal(file);
    if (refusal) {
      this.logoNotice.set(`portals.appearance.logoRefused.${refusal}`);
      return;
    }
    this.logoNotice.set(null);
    this.checking.set(true);
    try {
      let logo: PortalLogo = await this.uploader.uploadPortalLogo(portal.id, file);
      for (let look = 0; (logo.status === 'scanning' || logo.status === 'pending') && look < this.poll.looks; look++) {
        await new Promise((resolve) => setTimeout(resolve, this.poll.intervalMs));
        logo = await this.api.invoke(getPortalLogo, { id: portal.id, logoId: logo.id });
      }
      if (logo.status === 'clean' && logo.width && logo.height) {
        this.logo.set({ id: logo.id, width: logo.width, height: logo.height });
        this.logoNotice.set('portals.appearance.logoReady');
      } else {
        const waiting = logo.status === 'scanning' || logo.status === 'pending';
        this.logoNotice.set(waiting ? 'portals.appearance.logoSlow' : 'portals.appearance.logoRefused.scan');
      }
    } catch (error) {
      this.logoNotice.set(isApiProblem(error) ? errorTranslationKey(error.code) : 'portals.appearance.logoRefused.upload');
    } finally {
      this.checking.set(false);
    }
  }

  protected removeLogo(): void {
    this.logo.set(null);
    this.logoNotice.set(null);
  }

  protected async save(portal: Portal): Promise<void> {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.saving.set(true);
    this.notice.set(null);
    try {
      const saved = await this.api.invoke(updatePortalAppearance, {
        id: portal.id,
        'If-Match': `"${portal.version}"`,
        body: appearanceBodyOf(this.current()),
      });
      this.baseline.set(null);
      this.context.portal.set(saved);
      this.notice.set({ ok: true, key: 'portals.appearance.saved' });
    } catch (error) {
      if (!isApiProblem(error)) {
        this.notice.set({ ok: false, key: errorTranslationKey('unknown') });
        return;
      }
      const key = placeApiErrors(error, {
        brandColor: this.form.controls.brandColor,
        welcomeTranslations: this.form.controls.welcomeTranslations,
      });
      if (key) this.notice.set({ ok: false, key });
    } finally {
      this.saving.set(false);
    }
  }

  private load(portal: Portal): void {
    const value = appearanceValueOf(portal);
    if (this.dirty()) {
      this.baseline.set(value);
      return;
    }
    this.form.reset({ brandColor: value.brandColor, welcomeTranslations: { ...value.welcome } }, { emitEvent: false });
    this.color.set(value.brandColor);
    this.welcome.set({ ...value.welcome });
    this.logo.set(value.logo);
    this.customMode.set(swatchOf(value.brandColor) === 'custom');
    this.baseline.set(value);
  }

  /** Themes the preview `panes` with `color`, or the product's theme. */
  private async theme(color: string, panes: HTMLElement[]): Promise<void> {
    if (panes.length === 0) return;
    const theme = await import('ui/portal-theme');
    if (color !== this.validColor()) return;
    for (const pane of panes) {
      if (color) theme.applyPortalTheme(pane, color);
      else theme.clearPortalTheme(pane);
    }
  }
}
