import { Component, computed, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatSlideToggleChange, MatSlideToggleModule } from '@angular/material/slide-toggle';
import { MatTableModule } from '@angular/material/table';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  Automation,
  ConfirmDialog,
  ConfirmDialogData,
  EmptyState,
  ErrorState,
  InstantPipe,
  LocaleService,
  deleteAutomation,
  errorTranslationKey,
  formatLocalDate,
  getProjectConfig,
  isApiProblem,
  listAutomations,
  listFields,
  listIssueTypes,
  listWorkflows,
  resolveLabel,
  switchAutomation,
  weekdayNames,
} from 'ui';

import { AutomationDialog, AutomationDialogData } from './automation-dialog';
import { AutomationLog } from './automation-log';
import { AutomationTestData, AutomationTestDialog } from './automation-test-dialog';
import { MAX_RULES, Words, actionWords, triggerWords } from './automations';
import { ConfigContext } from './config-page';
import { SourceNames } from './source-names';

/**
 * "Automations" tab of a configuration (P02-US03): its rules in the order
 * they run, with what starts them and what they do, edited in a dialog and
 * tried on a ticket; then the log of their runs. Changes go to the draft,
 * except the switch, which applies at once.
 */
@Component({
  selector: 'app-automations-tab',
  imports: [
    AutomationLog,
    EmptyState,
    ErrorState,
    InstantPipe,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    MatSlideToggleModule,
    MatTableModule,
    TranslocoPipe,
  ],
  styleUrl: './automations-tab.scss',
  templateUrl: './automations-tab.html',
})
export class AutomationsTab {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly locale = inject(LocaleService);
  private readonly transloco = inject(TranslocoService);
  private readonly sourceNames = inject(SourceNames);
  protected readonly context = inject(ConfigContext);

  protected readonly columns = ['name', 'trigger', 'actions', 'lastRun', 'enabled', 'buttons'];
  protected readonly maxRules = MAX_RULES;
  protected readonly configId = computed(() => this.context.config()?.id);
  /** The rules, and what of the configuration they may name. */
  protected readonly rules = resource({
    params: () => this.configId(),
    loader: async ({ params: id }) => {
      const [list, fields, workflows, types] = await Promise.all([
        this.api.invoke(listAutomations, { id }),
        this.api.invoke(listFields, { id }),
        this.api.invoke(listWorkflows, { id }),
        this.api.invoke(listIssueTypes, { id }),
      ]);
      return {
        items: list.items,
        ground: { references: list.references, fields: fields.items, workflows: workflows.items, types: types.items },
      };
    },
  });
  protected readonly items = computed(() => (this.rules.hasValue() ? this.rules.value().items : []));
  protected readonly notice = signal<{ ok: boolean; key: string; params?: Record<string, string> } | null>(null);
  /** The rule being switched. */
  protected readonly switching = signal<string | null>(null);

  protected readonly words = computed<Words | null>(() => {
    if (!this.rules.hasValue()) return null;
    const language = this.locale.language();
    const locale = this.locale.formattingLocale();
    return {
      ...this.rules.value().ground,
      t: (name, params) => this.transloco.translate(name, params),
      label: (labels) => resolveLabel(labels, language),
      date: (date) => formatLocalDate(date, locale),
      weekdays: weekdayNames(locale),
      sourceValue: (source, id) => this.sourceNames.nameOf(source, id),
    };
  });

  protected triggerOf(rule: Automation, words: Words): string {
    return triggerWords(rule.trigger, words);
  }

  protected actionsOf(rule: Automation, words: Words): string[] {
    return rule.actions.map((action) => actionWords(action, words));
  }

  protected edit(rule: Automation | null): void {
    const configId = this.configId();
    if (!configId || !this.rules.hasValue()) return;
    this.dialog
      .open<AutomationDialog, AutomationDialogData, Automation>(AutomationDialog, {
        data: { configId, rule, ground: this.rules.value().ground },
        width: 'min(720px, 100vw)',
        maxWidth: '100vw',
        autoFocus: 'first-tabbable',
      })
      .afterClosed()
      .subscribe((saved) => {
        if (!saved) return;
        this.notice.set({ ok: true, key: 'config.automations.saved', params: { name: saved.name ?? '' } });
        void this.refresh(configId);
      });
  }

  protected test(rule: Automation): void {
    const configId = this.configId();
    const words = this.words();
    if (!configId || !words) return;
    this.dialog.open<AutomationTestDialog, AutomationTestData>(AutomationTestDialog, {
      data: { configId, rule, words: () => this.words() ?? words },
      width: 'min(560px, 100vw)',
      autoFocus: 'first-tabbable',
    });
  }

  /** Off or on at once, in every version. */
  protected async switch(rule: Automation, event: MatSlideToggleChange): Promise<void> {
    const id = this.configId();
    const enabled = event.checked;
    if (!id || this.switching()) {
      event.source.checked = rule.enabled;
      return;
    }
    this.switching.set(rule.id);
    try {
      await this.api.invoke(switchAutomation, { id, automationId: rule.id, body: { enabled } });
      this.rules.update((rules) => rules && { ...rules, items: rules.items.map((r) => (r.id === rule.id ? { ...r, enabled } : r)) });
      this.notice.set({
        ok: true,
        key: enabled ? 'config.automations.switchedOn' : 'config.automations.switchedOff',
        params: { name: rule.name ?? '' },
      });
    } catch (error) {
      event.source.checked = rule.enabled;
      this.fail(error);
    } finally {
      this.switching.set(null);
    }
  }

  protected remove(rule: Automation): void {
    const id = this.configId();
    if (!id) return;
    const params = { name: rule.name ?? '' };
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, {
        data: {
          titleKey: 'config.automations.delete.title',
          messageKey: 'config.automations.delete.message',
          confirmKey: 'config.automations.delete.confirm',
          params,
        },
        width: 'min(480px, 100vw)',
      })
      .afterClosed()
      .subscribe(async (confirmed) => {
        if (!confirmed) return;
        try {
          await this.api.invoke(deleteAutomation, { id, automationId: rule.id, 'If-Match': `"${rule.version}"` });
          this.notice.set({ ok: true, key: 'config.automations.deleted', params });
          await this.refresh(id);
        } catch (error) {
          this.fail(error);
        }
      });
  }

  private fail(error: unknown): void {
    this.notice.set({ ok: false, key: isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown') });
  }

  /** The rules again, and the configuration's draft chip. */
  private async refresh(id: string): Promise<void> {
    this.rules.reload();
    this.context.config.set(await this.api.invoke(getProjectConfig, { id }));
  }
}
