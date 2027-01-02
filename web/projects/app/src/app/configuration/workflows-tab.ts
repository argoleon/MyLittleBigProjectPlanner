import { LiveAnnouncer } from '@angular/cdk/a11y';
import { ComponentType } from '@angular/cdk/portal';
import { Component, computed, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTableModule } from '@angular/material/table';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  ConfirmDialog,
  ConfirmDialogData,
  ErrorState,
  StatusChip,
  TranslatedPipe,
  Workflow,
  WorkflowList,
  WorkflowPlacement,
  WorkflowProblem,
  WorkflowStatus,
  WorkflowTransition,
  deleteWorkflow,
  deleteWorkflowStatus,
  deleteWorkflowTransition,
  errorTranslationKey,
  getProjectConfig,
  isApiProblem,
  listFields,
  listIssueTypes,
  listScreens,
  LocaleService,
  listWorkflows,
  Translations,
  resolveLabel,
  updateWorkflowLayout,
  updateWorkflowStatus,
  updateWorkflowTransition,
} from 'ui';

import { ConfigContext } from './config-page';
import { NewLink, WorkflowGraph } from './workflow-graph';
import {
  StatusDialog,
  StatusDialogData,
  TransitionDialog,
  TransitionDialogData,
  WorkflowDialog,
  WorkflowDialogData,
} from './workflow-dialogs';
import { chipCategory } from './workflow-layout';
import { conditionTexts } from './conditions';
import { SourceNames } from './source-names';
import { Summary, conditionNames, postFunctionSummaries } from './transition-rules';
import { UndoStep, WorkflowChange, undoSteps } from './workflow-undo';

/** Most changes kept to be undone. */
const HISTORY = 50;

/**
 * "Workflows" tab of a configuration (mockup 11, L04-US04): the workflows
 * with the issue types that follow them; for the one chosen, what keeps it
 * from being published, its diagram, edited in place (P02-US01), and its
 * statuses and transitions in tables, edited in the same dialogs. Changes go
 * to the draft; those made here can be undone, last first, until something
 * is removed.
 */
@Component({
  selector: 'app-workflows-tab',
  imports: [ErrorState, MatButtonModule, MatIconModule, MatProgressBarModule, MatTableModule, StatusChip, TranslatedPipe, TranslocoPipe, WorkflowGraph],
  styleUrl: './workflows-tab.scss',
  templateUrl: './workflows-tab.html',
})
export class WorkflowsTab {
  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly locale = inject(LocaleService);
  private readonly announcer = inject(LiveAnnouncer);
  private readonly transloco = inject(TranslocoService);
  private readonly sourceNames = inject(SourceNames);
  protected readonly context = inject(ConfigContext);

  protected readonly statusColumns = ['label', 'key', 'category', 'portal', 'actions'];
  protected readonly transitionColumns = ['name', 'move', 'rules', 'actions'];
  protected readonly configId = computed(() => this.context.config()?.id);
  protected readonly workflows = resource({
    params: () => this.configId(),
    loader: ({ params }) => this.api.invoke(listWorkflows, { id: params }),
  });
  private readonly types = resource({
    params: () => this.configId(),
    loader: ({ params }) => this.api.invoke(listIssueTypes, { id: params }),
  });
  protected readonly items = computed(() => (this.workflows.hasValue() ? this.workflows.value().items : []));
  /** The names of the roles, groups and members the transition rules name. */
  private readonly references = computed(() => (this.workflows.hasValue() ? this.workflows.value().references : null));
  private readonly fieldList = resource({
    params: () => this.configId(),
    loader: ({ params }) => this.api.invoke(listFields, { id: params }),
  });
  private readonly fields = computed(() => (this.fieldList.hasValue() ? this.fieldList.value().items : []));
  private readonly screenList = resource({
    params: () => this.configId(),
    loader: ({ params }) => this.api.invoke(listScreens, { id: params }),
  });
  /** The transition screens a transition may show. */
  private readonly transitionScreens = computed(() =>
    this.screenList.hasValue() ? this.screenList.value().items.filter((s) => s.kind === 'transition') : [],
  );

  /** The name of the transition screen of `transition`, if any. */
  protected screenOf(transition: WorkflowTransition): string | null {
    const screen = this.transitionScreens().find((s) => s.id === transition.rules.screenId);
    return screen ? resolveLabel(screen.nameTranslations, this.locale.language()) : null;
  }
  private readonly chosen = signal<string | null>(null);
  /** The workflow shown: the one chosen, else the first. */
  protected readonly selected = computed(() => this.items().find((w) => w.id === this.chosen()) ?? this.items()[0] ?? null);
  protected readonly notice = signal<{ ok: boolean; key: string; params?: Record<string, string> } | null>(null);
  protected readonly chipCategory = chipCategory;
  /** What was changed here in the workflow shown, the last one last. */
  protected readonly history = signal<readonly WorkflowChange[]>([]);
  /** Saves of the diagram, one after the other: each needs the version the former left. */
  private saving: Promise<void> = Promise.resolve();

  protected choose(workflow: Workflow): void {
    if (workflow.id !== this.selected()?.id) this.history.set([]);
    this.chosen.set(workflow.id);
  }

  /** The labels of the issue types that follow `workflow`. */
  protected typesOf(workflow: Workflow): string {
    const types = this.types.hasValue() ? this.types.value().items : [];
    return types
      .filter((t) => workflow.issueTypeIds.includes(t.id))
      .map((t) => resolveLabel(t.labelTranslations, this.locale.language()))
      .join(', ');
  }

  /** Who may take `transition`, by name; empty: everyone. A role or group deleted since is said so. */
  protected restrictedTo(transition: WorkflowTransition): string[] {
    const { roles, groups } = conditionNames(transition.rules, this.references(), (labels) =>
      resolveLabel(labels, this.locale.language()),
    );
    return [...roles, ...groups].map((name) => name ?? '');
  }

  /** What the conditions of `transition` ask, when more than roles and groups. */
  protected conditionsOf(transition: WorkflowTransition): string[] {
    const references = this.references();
    const label = (labels: Translations) => resolveLabel(labels, this.locale.language());
    return conditionTexts(transition.rules.conditions, references, {
      t: (name, params) => this.transloco.translate(name, params),
      label,
      fields: this.fields(),
      sourceValue: (source, id) => this.sourceNames.nameOf(source, id),
      role: (id) => {
        const role = references?.roles.find((r) => r.id === id);
        return role && label(role.labelTranslations);
      },
    });
  }

  /** The fields `transition` requires, by label. */
  protected requiredFields(transition: WorkflowTransition): string[] {
    return (transition.rules.validators ?? []).map((id) => this.fieldName(id));
  }

  protected postFunctions(transition: WorkflowTransition): Summary[] {
    return postFunctionSummaries(transition.rules, this.references(), (id) => this.fieldName(id));
  }

  private fieldName(id: string | null | undefined): string {
    const field = this.fields().find((f) => f.id === id);
    return field ? resolveLabel(field.labelTranslations, this.locale.language()) : '';
  }

  protected statusLabel(workflow: Workflow, id: string | null): string {
    const status = workflow.statuses.find((s) => s.id === id);
    return status ? resolveLabel(status.labelTranslations, this.locale.language()) : '';
  }

  /** What a problem says, naming its status or transition. */
  protected problemParams(workflow: Workflow, problem: WorkflowProblem): Record<string, string> {
    const transition = workflow.transitions.find((t) => t.id === problem.transitionId);
    return {
      status: this.statusLabel(workflow, problem.statusId),
      transition: transition ? resolveLabel(transition.nameTranslations, this.locale.language()) : '',
    };
  }

  protected addWorkflow(): void {
    const data: WorkflowDialogData = { configId: this.configId()!, workflows: this.items() };
    this.open(WorkflowDialog, data, 'config.workflows.saved');
  }

  protected renameWorkflow(workflow: Workflow): void {
    const data: WorkflowDialogData = { configId: this.configId()!, workflow, workflows: this.items() };
    this.open(WorkflowDialog, data, 'config.workflows.saved');
  }

  protected editStatus(workflow: Workflow, status?: WorkflowStatus): void {
    const data: StatusDialogData = { configId: this.configId()!, workflow, status };
    this.open(StatusDialog, data, 'config.workflows.status.saved');
  }

  protected editTransition(workflow: Workflow, transition?: WorkflowTransition, link?: NewLink): void {
    const data: TransitionDialogData = {
      configId: this.configId()!,
      workflow,
      transition,
      link,
      fields: this.fields(),
      references: this.references(),
      screens: this.transitionScreens(),
    };
    // Its rules may name roles, groups or members the list does not name yet.
    this.open(TransitionDialog, data, 'config.workflows.transition.saved', { width: 'min(720px, 100vw)', reload: true });
  }

  protected removeWorkflow(workflow: Workflow): void {
    this.confirm('config.workflows.remove.', resolveLabel(workflow.labelTranslations, this.locale.language()), () =>
      this.api.invoke(deleteWorkflow, { id: this.configId()!, workflowId: workflow.id, 'If-Match': `"${workflow.version}"` }),
    );
  }

  protected removeStatus(status: WorkflowStatus): void {
    this.confirm('config.workflows.status.remove.', resolveLabel(status.labelTranslations, this.locale.language()), () =>
      this.api.invoke(deleteWorkflowStatus, { id: this.configId()!, statusId: status.id, 'If-Match': `"${status.version}"` }),
    );
  }

  protected removeTransition(transition: WorkflowTransition): void {
    this.confirm('config.workflows.transition.remove.', resolveLabel(transition.nameTranslations, this.locale.language()), () =>
      this.api.invoke(deleteWorkflowTransition, {
        id: this.configId()!,
        transitionId: transition.id,
        'If-Match': `"${transition.version}"`,
      }),
    );
  }

  /** Keeps the places of the statuses on the diagram; none: computed ones again. */
  protected savePlaces(workflow: Workflow, statuses: WorkflowPlacement[]): void {
    this.enqueue(async () => {
      const before = this.items().find((w) => w.id === workflow.id);
      if (!before) return;
      const after = await this.saveLayout(before, statuses);
      this.replace(after);
      this.remember(before, after);
      void this.announcer.announce(this.transloco.translate('config.workflows.diagram.placed'));
      await this.refreshConfig();
    });
  }

  /** Undoes the last change made here, unless someone changed the same thing since. */
  protected undoLast(workflow: Workflow): void {
    this.enqueue(async () => {
      const change = this.history().at(-1);
      const current = this.items().find((w) => w.id === workflow.id);
      if (!change || !current || change.after.id !== current.id) return;
      const steps = undoSteps(change, current);
      if (!steps) {
        this.history.set([]);
        this.notice.set({ ok: false, key: 'config.workflows.diagram.undoStale' });
        this.workflows.reload();
        return;
      }
      let now = current;
      for (const step of steps) now = await this.apply(step, now);
      this.history.update((history) => history.slice(0, -1));
      this.notice.set({ ok: true, key: 'config.workflows.diagram.undone' });
      this.replace(now);
      // What a removal leaves, its problems above all, comes from the API.
      this.workflows.reload();
      await this.refreshConfig();
    });
  }

  /** Does `step` on `now`; the workflow it leaves. */
  private async apply(step: UndoStep, now: Workflow): Promise<Workflow> {
    const id = this.configId()!;
    const etag = (items: readonly { id: string; version: number }[], item: string) => `"${items.find((i) => i.id === item)?.version}"`;
    switch (step.kind) {
      case 'removeTransition':
        await this.api.invoke(deleteWorkflowTransition, { id, transitionId: step.id, 'If-Match': etag(now.transitions, step.id) });
        return { ...now, transitions: now.transitions.filter((t) => t.id !== step.id) };
      case 'removeStatus':
        await this.api.invoke(deleteWorkflowStatus, { id, statusId: step.id, 'If-Match': etag(now.statuses, step.id) });
        return { ...now, statuses: now.statuses.filter((s) => s.id !== step.id) };
      case 'saveStatus': {
        const { labelTranslations, portalLabelTranslations, category, isInitial } = step.status;
        return this.api.invoke(updateWorkflowStatus, {
          id,
          statusId: step.status.id,
          'If-Match': etag(now.statuses, step.status.id),
          body: { labelTranslations, portalLabelTranslations, category, isInitial },
        });
      }
      case 'saveTransition': {
        const { nameTranslations, fromId, toId, rules } = step.transition;
        return this.api.invoke(updateWorkflowTransition, {
          id,
          transitionId: step.transition.id,
          'If-Match': etag(now.transitions, step.transition.id),
          body: { nameTranslations, fromId, toId, rules },
        });
      }
      case 'layout':
        return this.saveLayout(now, step.placements);
    }
  }

  private saveLayout(workflow: Workflow, statuses: WorkflowPlacement[]): Promise<Workflow> {
    return this.api.invoke(updateWorkflowLayout, {
      id: this.configId()!,
      workflowId: workflow.id,
      'If-Match': `"${workflow.version}"`,
      body: { statuses },
    });
  }

  /** Runs `save` after the saves before it; if it fails, says why and shows the workflow as it is. */
  private enqueue(save: () => Promise<void>): void {
    this.saving = this.saving.then(save).catch((error: unknown) => {
      this.history.set([]);
      this.fail(error);
      this.workflows.reload();
    });
  }

  private remember(before: Workflow | undefined, after: Workflow): void {
    if (before && after.id === this.selected()?.id) this.history.update((history) => [...history, { before, after }].slice(-HISTORY));
  }

  private fail(error: unknown): void {
    this.notice.set({ ok: false, key: isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown') });
  }

  private open<C, D>(
    component: ComponentType<C>,
    data: D,
    noticeKey: string,
    options: { width?: string; reload?: boolean } = {},
  ): void {
    this.dialog
      .open<C, D, Workflow>(component, { data, width: options.width ?? 'min(560px, 100vw)', autoFocus: 'first-tabbable' })
      .afterClosed()
      .subscribe(async (saved) => {
        if (!saved) return;
        const before = this.items().find((w) => w.id === saved.id);
        if (saved.id !== this.selected()?.id) this.history.set([]);
        this.chosen.set(saved.id);
        this.notice.set({ ok: true, key: noticeKey, params: { name: resolveLabel(saved.labelTranslations, this.locale.language()) } });
        this.replace(saved);
        this.remember(before, saved);
        if (options.reload) this.workflows.reload();
        await this.refreshConfig();
      });
  }

  /** The workflow saved in place of its former self, or added. */
  private replace(saved: Workflow): void {
    if (!this.workflows.hasValue()) return;
    const list: WorkflowList = this.workflows.value();
    const found = list.items.some((w) => w.id === saved.id);
    const items = found ? list.items.map((w) => (w.id === saved.id ? saved : w)) : [...list.items, saved];
    this.workflows.set({ stage: 'draft', items, references: list.references });
  }

  /** Asks to confirm a removal; `base` is the prefix of its keys (`config.workflows.remove.`). */
  private confirm(base: string, name: string, remove: () => Promise<unknown>): void {
    const data: ConfirmDialogData = {
      titleKey: `${base}title`,
      messageKey: `${base}message`,
      confirmKey: `${base}confirm`,
      params: { name },
    };
    this.dialog
      .open<ConfirmDialog, ConfirmDialogData, boolean>(ConfirmDialog, { data, width: 'min(480px, 100vw)' })
      .afterClosed()
      .subscribe(async (confirmed) => {
        if (!confirmed) return;
        try {
          await remove();
          // It does not come back the same: nothing before it can be undone.
          this.history.set([]);
          this.notice.set({ ok: true, key: `${base}done`, params: { name } });
          this.workflows.reload();
          this.types.reload();
          await this.refreshConfig();
        } catch (error) {
          this.fail(error);
        }
      });
  }

  private async refreshConfig(): Promise<void> {
    const id = this.configId();
    if (id) this.context.config.set(await this.api.invoke(getProjectConfig, { id }));
  }
}
