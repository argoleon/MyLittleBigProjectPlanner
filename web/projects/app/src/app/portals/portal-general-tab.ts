import { Component, computed, effect, inject, resource, signal, untracked } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatRadioModule } from '@angular/material/radio';
import { MatSelectModule } from '@angular/material/select';
import { MatSlideToggleModule } from '@angular/material/slide-toggle';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, Portal, PortalVisibility, errorTranslationKey, isApiProblem, listNodes, updatePortal } from 'ui';

import { placeApiErrors } from '../configuration/form-errors';
import { PortalContext } from './portal-settings-page';
import {
  GeneralValue,
  NAME_MAX,
  RATE_LIMIT_MAX,
  RATE_LIMIT_MIN,
  SLUG_MAX,
  SLUG_PATTERN,
  VISIBILITIES,
  allowsAnonymous,
  allowsSelfSignup,
  bodyOf,
  generalValueOf,
  isLiveProject,
  sameValue,
} from './portals';

/** A project offered as the portal's target. */
interface ProjectChoice {
  readonly id: string;
  readonly label: string;
}

/**
 * "General" tab of a portal's settings (mockup 23, L13-US01): who reaches
 * it (visibility cards, anonymous requests, self sign-up), its name,
 * address and project, saved with the version they were read at. The
 * options a visibility does not allow are turned off and disabled; the
 * address is fixed while the portal is published. Its own rate limit
 * (L13-US07) protects the application from a support spike.
 */
@Component({
  selector: 'app-portal-general-tab',
  imports: [MatButtonModule, MatFormFieldModule, MatInputModule, MatRadioModule, MatSelectModule, MatSlideToggleModule, ReactiveFormsModule, TranslocoPipe],
  styleUrl: './portal-general-tab.scss',
  templateUrl: './portal-general-tab.html',
})
export class PortalGeneralTab {
  private readonly api = inject(Api);
  private readonly context = inject(PortalContext);

  protected readonly portal = this.context.portal;
  protected readonly visibilities = VISIBILITIES;
  protected readonly nameMax = NAME_MAX;
  protected readonly slugMax = SLUG_MAX;
  protected readonly rateLimitMin = RATE_LIMIT_MIN;
  protected readonly rateLimitMax = RATE_LIMIT_MAX;
  protected readonly form = inject(FormBuilder).nonNullable.group({
    name: ['', [Validators.required, Validators.maxLength(NAME_MAX)]],
    slug: ['', [Validators.required, Validators.pattern(SLUG_PATTERN), Validators.minLength(2)]],
    projectId: ['', Validators.required],
    visibility: ['internal' as PortalVisibility],
    anonymousEnabled: [false],
    selfSignupEnabled: [false],
    rateLimitPerMinute: [null as number | null, [Validators.min(RATE_LIMIT_MIN), Validators.max(RATE_LIMIT_MAX)]],
  });
  private readonly projects = resource({
    loader: () => this.api.invoke(listNodes, { type: 'project', limit: 200 }),
  });
  /** Live projects, and the current one even if archived since. */
  protected readonly projectChoices = computed<readonly ProjectChoice[]>(() => {
    const portal = this.portal();
    const live = this.projects.hasValue() ? this.projects.value().items.filter(isLiveProject) : [];
    const choices = live.map((p) => ({ id: p.id, label: `${p.name} (${p.key})` }));
    if (portal && !choices.some((c) => c.id === portal.project.id)) {
      choices.unshift({ id: portal.project.id, label: `${portal.project.name} (${portal.project.key})` });
    }
    return choices;
  });
  private readonly baseline = signal<GeneralValue | null>(null);
  private readonly current = signal<GeneralValue | null>(null);
  /** Whether there are changes not saved yet. */
  readonly dirty = computed(() => {
    const [base, now] = [this.baseline(), this.current()];
    return !!base && !!now && !sameValue(base, now);
  });
  protected readonly saving = signal(false);
  protected readonly notice = signal<{ ok: boolean; key: string } | null>(null);

  constructor() {
    this.form.valueChanges.pipe(takeUntilDestroyed()).subscribe(() => this.current.set(this.form.getRawValue()));
    this.form.controls.visibility.valueChanges.pipe(takeUntilDestroyed()).subscribe((visibility) => this.applyVisibility(visibility));
    // The portal loaded, saved or published: the form starts from it,
    // unless it holds changes not saved yet.
    effect(() => {
      const portal = this.portal();
      if (portal) untracked(() => this.load(portal));
    });
  }

  protected async save(portal: Portal): Promise<void> {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.saving.set(true);
    this.notice.set(null);
    try {
      const saved = await this.api.invoke(updatePortal, {
        id: portal.id,
        'If-Match': `"${portal.version}"`,
        body: bodyOf(this.form.getRawValue()),
      });
      this.baseline.set(null);
      this.context.portal.set(saved);
      this.notice.set({ ok: true, key: 'portals.general.saved' });
    } catch (error) {
      const key = isApiProblem(error) ? placeApiErrors(error, this.form.controls) : errorTranslationKey('unknown');
      if (key) this.notice.set({ ok: false, key });
    } finally {
      this.saving.set(false);
    }
  }

  private load(portal: Portal): void {
    // The address of a published portal stays.
    if (portal.published) this.form.controls.slug.disable({ emitEvent: false });
    else this.form.controls.slug.enable({ emitEvent: false });
    // The project of a portal with request types stays: they create
    // tickets of its configuration's types.
    if (portal.requestTypeCount > 0) this.form.controls.projectId.disable({ emitEvent: false });
    else this.form.controls.projectId.enable({ emitEvent: false });
    if (this.dirty()) {
      this.baseline.set(generalValueOf(portal));
      return;
    }
    const value = generalValueOf(portal);
    this.form.reset(value, { emitEvent: false });
    this.applyVisibility(value.visibility);
    this.baseline.set(value);
    this.current.set(this.form.getRawValue());
  }

  /** Turns off and disables the options `visibility` does not allow. */
  private applyVisibility(visibility: PortalVisibility): void {
    const options = [
      [this.form.controls.anonymousEnabled, allowsAnonymous(visibility)],
      [this.form.controls.selfSignupEnabled, allowsSelfSignup(visibility)],
    ] as const;
    for (const [control, allowed] of options) {
      if (allowed) {
        control.enable({ emitEvent: false });
      } else {
        control.setValue(false, { emitEvent: false });
        control.disable({ emitEvent: false });
      }
    }
    this.current.set(this.form.getRawValue());
  }
}
