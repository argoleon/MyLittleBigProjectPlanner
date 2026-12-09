import { Component, computed, effect, inject, input, output, signal, untracked } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { FormControl, FormGroup, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatDialog } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import { merge } from 'rxjs';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  PortalEmailFormat,
  PortalEmailPreview,
  PortalEmailTemplate,
  errorTranslationKey,
  isApiProblem,
  placeApiErrors,
  previewPortalEmailTemplate,
  resetPortalEmailTemplate,
  updatePortalEmailTemplate,
} from 'ui';
import { RichTextDoc, RichTextEditor } from 'ui/rich-text';

import {
  BODY_MAX,
  EMAIL_LANGUAGES,
  EmailDraft,
  EmailLanguage,
  SUBJECT_MAX,
  bodyOf,
  docToText,
  draftOf,
  placeholder,
  textToDoc,
} from './portal-emails';

type Texts = FormGroup<Record<EmailLanguage, FormControl<string>>>;
type Docs = FormGroup<Record<EmailLanguage, FormControl<RichTextDoc | null>>>;

function texts(max: number): Texts {
  const control = () => new FormControl('', { nonNullable: true, validators: [Validators.required, Validators.maxLength(max)] });
  return new FormGroup({ fr: control(), en: control() });
}

function docs(): Docs {
  const control = () => new FormControl<RichTextDoc | null>(null, Validators.required);
  return new FormGroup({ fr: control(), en: control() });
}

/**
 * One email of a portal's Emails tab (L13-US06): its format (plain or rich
 * text), its subject and body in French and English with the variables it
 * offers, a preview with made-up values, saved as the portal's own
 * template or reset to the default.
 */
@Component({
  selector: 'app-portal-email-panel',
  imports: [
    MatButtonModule,
    MatButtonToggleModule,
    MatFormFieldModule,
    MatInputModule,
    MatProgressBarModule,
    ReactiveFormsModule,
    RichTextEditor,
    TranslocoPipe,
  ],
  styleUrl: './portal-email-panel.scss',
  templateUrl: './portal-email-panel.html',
})
export class PortalEmailPanel {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);

  readonly portalId = input.required<string>();
  readonly template = input.required<PortalEmailTemplate>();
  /** Saved or reset: the template the portal now uses. */
  readonly changed = output<void>();

  protected readonly languages = EMAIL_LANGUAGES;
  protected readonly subjectMax = SUBJECT_MAX;
  protected readonly bodyMax = BODY_MAX;
  protected readonly format = new FormControl<PortalEmailFormat>('text', { nonNullable: true });
  protected readonly subject = texts(SUBJECT_MAX);
  protected readonly text = texts(BODY_MAX);
  protected readonly rich = docs();
  protected readonly variables = computed(() => this.template().variables.map(placeholder));
  private readonly baseline = signal<string | null>(null);
  private readonly current = signal<string | null>(null);
  /** Whether there are changes not saved yet. */
  readonly dirty = computed(() => this.baseline() !== null && this.baseline() !== this.current());
  protected readonly busy = signal(false);
  protected readonly notice = signal<{ ok: boolean; key: string } | null>(null);
  protected readonly previewLanguage = new FormControl<EmailLanguage>('fr', { nonNullable: true });
  protected readonly preview = signal<PortalEmailPreview | null>(null);

  constructor() {
    this.format.valueChanges.pipe(takeUntilDestroyed()).subscribe((format) => this.switchTo(format));
    merge(this.format.valueChanges, this.subject.valueChanges, this.text.valueChanges, this.rich.valueChanges)
      .pipe(takeUntilDestroyed())
      .subscribe(() => this.current.set(this.snapshot()));
    // Loaded, saved or reset: the form starts from the template.
    effect(() => {
      const template = this.template();
      untracked(() => this.load(draftOf(template)));
    });
  }

  private load(draft: EmailDraft): void {
    this.format.setValue(draft.format, { emitEvent: false });
    this.subject.setValue({ ...draft.subject });
    this.text.setValue({ ...draft.text });
    this.rich.setValue({ ...draft.rich });
    this.enableFormat(draft.format);
    this.preview.set(null);
    const snapshot = this.snapshot();
    this.baseline.set(snapshot);
    this.current.set(snapshot);
  }

  /** The bodies of the format left, carried over to `format`. */
  private switchTo(format: PortalEmailFormat): void {
    for (const language of EMAIL_LANGUAGES) {
      if (format === 'rich') {
        this.rich.controls[language].setValue(textToDoc(this.text.controls[language].value));
      } else {
        this.text.controls[language].setValue(docToText(this.rich.controls[language].value));
      }
    }
    this.enableFormat(format);
    this.current.set(this.snapshot());
  }

  /** Only the bodies of the format chosen are checked and sent. */
  private enableFormat(format: PortalEmailFormat): void {
    const [on, off] = format === 'rich' ? [this.rich, this.text] : [this.text, this.rich];
    on.enable({ emitEvent: false });
    off.disable({ emitEvent: false });
  }

  private draft(): EmailDraft {
    return {
      format: this.format.value,
      subject: this.subject.getRawValue(),
      text: this.text.getRawValue(),
      rich: this.rich.getRawValue(),
    };
  }

  private snapshot(): string {
    return JSON.stringify(bodyOf(this.draft()));
  }

  private bodies(): Texts | Docs {
    return this.format.value === 'rich' ? this.rich : this.text;
  }

  /** Whether the form can be sent; shows the errors otherwise. */
  private ready(): boolean {
    this.subject.markAllAsTouched();
    this.bodies().markAllAsTouched();
    return this.subject.valid && this.bodies().valid;
  }

  private fail(error: unknown): void {
    const key = isApiProblem(error)
      ? placeApiErrors(error, { subjectTranslations: this.subject, bodyTranslations: this.bodies(), locale: this.previewLanguage })
      : errorTranslationKey('unknown');
    if (key) this.notice.set({ ok: false, key });
  }

  protected async showPreview(): Promise<void> {
    if (!this.ready()) return;
    this.busy.set(true);
    this.notice.set(null);
    try {
      const shown = await this.api.invoke(previewPortalEmailTemplate, {
        id: this.portalId(),
        notice: this.template().notice,
        body: { ...bodyOf(this.draft()), locale: this.previewLanguage.value },
      });
      this.preview.set(shown);
    } catch (error) {
      this.preview.set(null);
      this.fail(error);
    } finally {
      this.busy.set(false);
    }
  }

  protected async save(): Promise<void> {
    if (!this.ready()) return;
    this.busy.set(true);
    this.notice.set(null);
    try {
      await this.api.invoke(updatePortalEmailTemplate, {
        id: this.portalId(),
        notice: this.template().notice,
        body: bodyOf(this.draft()),
      });
      this.notice.set({ ok: true, key: 'portals.emails.saved' });
      this.changed.emit();
    } catch (error) {
      this.fail(error);
    } finally {
      this.busy.set(false);
    }
  }

  protected reset(): void {
    const data: ConfirmDialogData = {
      titleKey: 'portals.emails.resetTitle',
      messageKey: 'portals.emails.resetMessage',
      confirmKey: 'portals.emails.reset',
    };
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data })
      .afterClosed()
      .subscribe((yes) => {
        if (yes) void this.resetNow();
      });
  }

  private async resetNow(): Promise<void> {
    this.busy.set(true);
    this.notice.set(null);
    try {
      await this.api.invoke(resetPortalEmailTemplate, { id: this.portalId(), notice: this.template().notice });
      this.notice.set({ ok: true, key: 'portals.emails.resetDone' });
      this.changed.emit();
    } catch (error) {
      this.fail(error);
    } finally {
      this.busy.set(false);
    }
  }
}
