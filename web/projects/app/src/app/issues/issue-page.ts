import { Component, computed, inject, input, resource, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { MatButtonModule } from '@angular/material/button';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatTabsModule } from '@angular/material/tabs';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  AuthService,
  DurationPipe,
  Realtime,
  RealtimeEvent,
  ErrorState,
  FixVersionList,
  InstantPipe,
  Issue,
  IssueFieldValue,
  LocalDatePipe,
  LocalNumberPipe,
  Priority,
  RichText,
  SegmentedProgress,
  TypeChip,
  getIssue,
  getIssueForm,
  listMyNodePermissions,
} from 'ui';

import { systemName } from '../imports/imports';
import type { EditOutcome } from './issue-edit-dialog';
import { IssueActivity } from './issue-activity';
import { IssueAssignments } from './issue-assignments';
import { IssueAttachments } from './issue-attachments';
import { IssueComments } from './issue-comments';
import { createIssueFlow } from './issue-flow';
import { IssueParentDialog, ParentOutcome } from './issue-parent-dialog';
import { IssueRelations } from './issue-relations';
import { IssueStatus } from './issue-status';
import { Estimate, IssueTime } from './issue-time';
import { RemainingDetail } from './remaining-detail';
import { IssueWatch } from './issue-watch';
import type { MoveOutcome } from './issue-move-dialog';
import { chipCategory, chipKind } from './issue-fields';
import { openTimeEntryDialog } from '../time/time-entry-dialog';
import { OccurrenceBadge } from '../recurrence/occurrence-badge';

/**
 * A ticket (mockup 03, L05-US01): its type and key, summary, status,
 * description, details and custom fields, and the project it belongs to.
 * Those who create tickets in the project add sub-tasks from here. Its
 * history and comments share a card, in tabs (L05-US06).
 */
@Component({
  selector: 'app-issue-page',
  imports: [
    DurationPipe,
    ErrorState,
    InstantPipe,
    IssueActivity,
    IssueAssignments,
    IssueAttachments,
    IssueComments,
    IssueRelations,
    IssueStatus,
    IssueTime,
    IssueWatch,
    RemainingDetail,
    LocalDatePipe,
    LocalNumberPipe,
    OccurrenceBadge,
    MatButtonModule,
    MatIconModule,
    MatProgressBarModule,
    MatTabsModule,
    Priority,
    RichText,
    RouterLink,
    SegmentedProgress,
    TranslocoPipe,
    TypeChip,
  ],
  templateUrl: './issue-page.html',
  styleUrl: './issue-page.scss',
})
export class IssuePage {
  /** Key (or id) of the ticket, from the route. */
  readonly key = input.required<string>();

  private readonly api = inject(Api);
  private readonly auth = inject(AuthService);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);

  protected readonly chipCategory = chipCategory;
  protected readonly systemName = systemName;
  /** The number of comments, for their tab's label. */
  protected readonly commentCount = signal(0);
  /** The time spent on the ticket in minutes (L10-US01), for its tab's label and the details. */
  protected readonly timeSpent = signal<number | null>(null);
  /** Bumped when time is logged from the page, for the Time spent tab to read it. */
  protected readonly timeRevision = signal(0);
  /** The member may log time on the ticket, as its Time spent tab read it (`log_time`, project not archived). */
  protected readonly canLogTime = signal(false);
  /** The ticket's remaining work, as its Time spent tab read it (L10-US02). */
  protected readonly estimate = signal<Estimate>({ remainingMinutes: null, canEstimate: false });
  /** Bumped when a comment changes, for the history to read it. */
  protected readonly activityRevision = signal(0);
  protected readonly bump = (n: number) => n + 1;
  protected readonly chipKind = chipKind;
  /** Bumped when the ticket changed elsewhere: its parts read it again (L05-US08). */
  protected readonly refresh = signal(0);
  /** Someone else changed the ticket while a form of this page was open. */
  protected readonly remoteChange = signal(false);

  constructor() {
    inject(Realtime)
      .events.pipe(takeUntilDestroyed())
      .subscribe((event) => this.onRealtime(event));
  }

  /**
   * A real-time signal: the ticket shown changed, or everything must be
   * read again. Read at once; while a form is open (an edit, a transition,
   * a move…), the member is warned instead, their input kept.
   */
  private onRealtime(event: RealtimeEvent): void {
    if (!this.issue.hasValue() || (event.type !== 'issue' && event.type !== 'resync')) return;
    if (event.type === 'issue' && event.signal.issueId !== this.issue.value().id) return;
    const mine = event.type === 'issue' && event.signal.actorId === this.auth.session()?.account.id;
    if (this.dialog.openDialogs.length > 0 && !mine) {
      this.remoteChange.set(true);
      return;
    }
    this.reloadAll();
  }

  /** Reads the ticket and its parts again. */
  protected reloadAll(): void {
    this.remoteChange.set(false);
    this.issue.reload();
    this.refresh.update(this.bump);
  }

  protected readonly issue = resource({
    params: () => this.key(),
    loader: ({ params }) => this.api.invoke(getIssue, { idOrKey: params, expand: 'parent,children,links,progress' }),
  });
  private readonly projectId = computed(() => (this.issue.hasValue() ? this.issue.value().project.id : undefined));
  private readonly permissions = resource({
    params: () => this.projectId(),
    loader: ({ params }) => this.api.invoke(listMyNodePermissions, { id: params }),
  });
  /** Tenant admins, and those with `create_ticket` on the project, create tickets there. */
  private readonly canCreate = computed(
    () =>
      this.auth.session()?.account.tenantRole === 'tenant_admin' ||
      (this.permissions.hasValue() && this.permissions.value().includes('create_ticket')),
  );
  /** Tenant admins, and those with `edit` on the project, edit and move its tickets. */
  protected readonly canEdit = computed(
    () =>
      this.auth.session()?.account.tenantRole === 'tenant_admin' ||
      (this.permissions.hasValue() && this.permissions.value().includes('edit')),
  );
  /** Tenant admins, and those with `comment` on the project, write comments. */
  protected readonly canComment = computed(
    () =>
      this.auth.session()?.account.tenantRole === 'tenant_admin' ||
      (this.permissions.hasValue() && this.permissions.value().includes('comment')),
  );
  /** Logs time on `issue`: the Time spent tab and the history read it again. */
  protected logTime(issue: Issue): void {
    const { remainingMinutes, canEstimate } = this.estimate();
    openTimeEntryDialog(this.dialog, { issue, spentMinutes: this.timeSpent() ?? 0, remainingMinutes, canEstimate }).subscribe((saved) => {
      if (!saved) return;
      this.timeChanged();
    });
  }

  /** Time logged or remaining work re-estimated: the ticket, its Time spent tab and its history read again. */
  protected timeChanged(): void {
    this.issue.reload();
    this.timeRevision.update(this.bump);
    this.activityRevision.update(this.bump);
  }

  /** Custom fields shown as such: remaining work has its own row (L10-US02). */
  protected customFields(issue: Issue): IssueFieldValue[] {
    return issue.fields.filter((value) => value.key !== 'remaining');
  }

  /** The types of the project, read only when the member may create. */
  private readonly form = resource({
    params: () => (this.canCreate() && this.issue.hasValue() ? this.issue.value().project.key : undefined),
    loader: ({ params }) => this.api.invoke(getIssueForm, { key: params }),
  });
  /** A type of the configuration may sit under this ticket's. */
  protected readonly canAddSubtask = computed(() => {
    if (!this.issue.hasValue() || !this.form.hasValue()) return false;
    const typeId = this.issue.value().type.id;
    return this.form.value().types.some((t) => t.parentIds.includes(typeId));
  });

  /** A custom field value as it reads: its display, else its value formatted by kind. */
  protected kindOf(value: IssueFieldValue): 'text' | 'number' | 'date' | 'instant' | 'boolean' | 'list' {
    if (value.display != null) return 'text';
    switch (value.kind) {
      case 'number':
        return 'number';
      case 'date':
        return 'date';
      case 'date_time':
        return 'instant';
      case 'checkbox':
        return 'boolean';
      case 'labels':
        return 'list';
      default:
        return 'text';
    }
  }

  /** The names of the versions the ticket is to be delivered in. */
  protected versionNames(issue: Issue): string {
    return issue.fixVersions.map((v) => v.name).join(', ');
  }

  /** The values gone from the source of their list, by name. */
  protected obsoleteOf(value: IssueFieldValue): string {
    return (value.obsolete ?? []).map((v) => v.label ?? v.id).join(', ');
  }

  protected textOf(value: IssueFieldValue): string {
    if (value.display != null) return value.display;
    return Array.isArray(value.value) ? (value.value as unknown[]).join(', ') : String(value.value);
  }

  protected async edit(issue: Issue): Promise<void> {
    const { IssueEditDialog } = await import('./issue-edit-dialog');
    this.dialog
      .open(IssueEditDialog, { data: issue, width: 'min(720px, 100vw)', autoFocus: 'first-tabbable' })
      .afterClosed()
      .subscribe((outcome?: EditOutcome) => {
        // An edit leaves the parent, sub-tasks and links as they were: kept from the ticket shown.
        if (outcome && 'saved' in outcome) {
          this.keepRelations(outcome.saved, issue);
        } else if (outcome) {
          this.issue.reload();
        }
      });
  }

  /**
   * Shows `saved` (an edit or a transition) with the parent, sub-tasks and
   * links of the ticket shown, which they leave as they were.
   */
  protected keepRelations(saved: Issue, shown: Issue): void {
    this.issue.set({ ...saved, parent: shown.parent, children: shown.children, links: shown.links, progress: shown.progress });
  }

  /** Sets the versions the ticket is to be delivered in (L09-US06). */
  protected async fixVersions(issue: Issue): Promise<void> {
    const { FixVersionsDialog } = await import('./fix-versions-dialog');
    this.dialog
      .open(FixVersionsDialog, { data: { issue }, width: 'min(480px, 100vw)' })
      .afterClosed()
      .subscribe((saved?: FixVersionList) => {
        if (!saved) return;
        this.issue.set({ ...issue, fixVersions: saved.items });
        this.activityRevision.update(this.bump);
      });
  }

  protected async move(issue: Issue): Promise<void> {
    const { IssueMoveDialog } = await import('./issue-move-dialog');
    this.dialog
      .open(IssueMoveDialog, { data: issue, width: 'min(640px, 100vw)', autoFocus: 'first-tabbable' })
      .afterClosed()
      .subscribe((outcome?: MoveOutcome) => {
        if (outcome && 'moved' in outcome) void this.router.navigate(['/issues', outcome.moved.key]);
        else if (outcome) this.issue.reload();
      });
  }

  protected changeParent(issue: Issue): void {
    this.dialog
      .open<IssueParentDialog, Issue, ParentOutcome>(IssueParentDialog, { data: issue, width: 'min(560px, 100vw)', autoFocus: 'first-tabbable' })
      .afterClosed()
      .subscribe((outcome) => {
        // The page reads the ticket again: its parent, children and links with it.
        if (outcome) this.issue.reload();
      });
  }

  protected addSubtask(issue: Issue): void {
    void createIssueFlow(this.dialog, this.router, {
      parent: { id: issue.id, key: issue.key, typeId: issue.type.id, projectKey: issue.project.key },
    });
  }

  /** Leaves a ticket deleted with occurrences of its series (L11-US04) for its project. */
  protected leave(projectId: string): void {
    void this.router.navigate(['/nodes', projectId]);
  }
}
