import { LiveAnnouncer } from '@angular/cdk/a11y';
import { CdkDrag, CdkDragDrop, CdkDropList, CdkDropListGroup, moveItemInArray, transferArrayItem } from '@angular/cdk/drag-drop';
import {
  Component,
  DOCUMENT,
  DestroyRef,
  ElementRef,
  Injector,
  afterNextRender,
  computed,
  effect,
  inject,
  input,
  linkedSignal,
  resource,
  signal,
  untracked,
} from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatChipsModule } from '@angular/material/chips';
import { MatDialog } from '@angular/material/dialog';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { Router, RouterLink } from '@angular/router';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import {
  Api,
  Avatar,
  Board,
  BoardCard as Card,
  BoardCards,
  BoardColumnCards,
  BoardLane,
  BoardSwimlanes,
  ErrorState,
  Issue,
  IssueTransition,
  LoadingState,
  LocalDatePipe,
  LocalNumberPipe,
  Realtime,
  SprintClosed,
  toLocalDate,
  errorTranslationKey,
  getBoard,
  getBoardCards,
  isApiProblem,
  moveBoardCard,
  rankBoardIssue,
} from 'ui';

import { createIssueFlow } from '../issues/issue-flow';
import { TransitionDialog, TransitionDialogData, TransitionOutcome } from '../issues/transition-dialog';
import { placement } from './backlog-model';
import { BacklogView } from './backlog-view';
import { ReportsView } from './reports-view';
import { BoardCard } from './board-card';
import { BoardSettingsDialog, BoardSettingsData, BoardSettingsOutcome } from './board-settings-dialog';
import { ChooseTransitionDialog, ChooseTransitionData } from './choose-transition-dialog';
import { CloseSprintData, CloseSprintDialog } from './close-sprint-dialog';
import { LatestRead } from './latest-read';
import { Remaining, remaining } from './sprint-dates';

/** Cards a cell shows before "Show N more". */
export const CELL_LIMIT = 20;
/** How long real-time signals gather before the board reads its cards again. */
export const REALTIME_DELAY_MS = 300;

/** Where a card list sits: its lane and column. */
interface Cell {
  readonly lane: number;
  readonly column: string;
}

/** A message about the last move: its translation key and parameters. */
interface Message {
  readonly key: string;
  readonly params?: Record<string, string>;
  /** What a transition refused asks that is not met. */
  readonly conditions?: readonly string[];
}

/** A card moved, and the column it was moved to. */
interface Follow {
  readonly card: Card;
  readonly column: string;
}

/**
 * A Kanban board (mockup 04, L06-US05): the tickets of its filter in the
 * columns of their status, each column showing its count against its work
 * in progress limit (highlighted beyond it), grouped in swimlanes by
 * assignee or epic, narrowed by quick filters. A card dragged to another
 * column (or moved through its menu, with the keyboard) runs the workflow's
 * transition: one with fields opens its form, several leading there ask
 * which; a refusal puts the card back and tells why. Moves by others show
 * as they happen. Planners reorder the cards of a column (dragged, or
 * moved up and down through the menu): the board's rank (L09-US01).
 *
 * A Scrum board shows its backlog (`BacklogView`) or its active sprint
 * (L09-US02): the same columns with the sprint's tickets only, under a
 * header with its dates, the days left and its goal, from where planners
 * close it. It opens on the active sprint when there is one.
 */
@Component({
  selector: 'app-board-page',
  imports: [
    Avatar,
    BacklogView,
    ReportsView,
    BoardCard,
    CdkDrag,
    CdkDropList,
    CdkDropListGroup,
    ErrorState,
    LoadingState,
    LocalDatePipe,
    LocalNumberPipe,
    MatButtonModule,
    MatButtonToggleModule,
    MatChipsModule,
    MatIconModule,
    MatProgressBarModule,
    RouterLink,
    TranslocoPipe,
  ],
  templateUrl: './board-page.html',
  styleUrl: './board-page.scss',
})
export class BoardPage {
  /** Id of the board, from the route. */
  readonly id = input.required<string>();
  /** `?view=` of the address: the view of a Scrum board to open on (`backlog`, `sprint` or `reports`). */
  readonly view = input<string | undefined>();

  private readonly api = inject(Api);
  private readonly dialog = inject(MatDialog);
  private readonly router = inject(Router);
  private readonly destroyRef = inject(DestroyRef);
  private readonly announcer = inject(LiveAnnouncer);
  private readonly transloco = inject(TranslocoService);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly document = inject(DOCUMENT);
  private readonly injector = inject(Injector);

  protected readonly cellLimit = CELL_LIMIT;
  protected readonly board = resource({
    params: () => this.id(),
    loader: ({ params }) => this.api.invoke(getBoard, { id: params }),
  });
  /** The view of a Scrum board the member chose, or the address asks for; `null` until then. */
  protected readonly chosenView = linkedSignal<'backlog' | 'sprint' | 'reports' | null>(() => {
    const asked = this.view();
    return asked === 'backlog' || asked === 'sprint' || asked === 'reports' ? asked : null;
  });
  /**
   * The view shown: a Kanban board's own; on a Scrum board, the one chosen,
   * else the active sprint when there is one, else the backlog.
   */
  protected readonly shownView = computed<'kanban' | 'backlog' | 'sprint' | 'reports' | null>(() => {
    if (!this.board.hasValue()) return null;
    if (this.board.value().kind !== 'scrum') return 'kanban';
    return this.chosenView() ?? (this.cards.error() ? 'sprint' : null);
  });
  /** The quick filters toggled on, by position. */
  protected readonly quick = signal<readonly number[]>([]);
  /** The swimlanes shown: the board's own until the member switches. */
  protected readonly swimlanes = linkedSignal<Board | undefined, BoardSwimlanes>({
    source: () => (this.board.hasValue() ? this.board.value() : undefined),
    computation: (board, previous) => previous?.value ?? board?.swimlanes ?? 'none',
  });
  /** What the cards are read for; equal values ask nothing again (the view settling, say). */
  private readonly cardsQuery = computed(
    () =>
      this.board.hasValue() && (this.board.value().kind !== 'scrum' || (this.chosenView() !== 'backlog' && this.chosenView() !== 'reports'))
        ? { id: this.board.value().id, quick: this.quick(), swimlanes: this.swimlanes(), version: this.board.value().version }
        : undefined,
    { equal: (a, b) => JSON.stringify(a) === JSON.stringify(b) },
  );
  private readonly latest = new LatestRead();
  protected readonly cards = resource({
    params: () => this.cardsQuery(),
    loader: ({ params, abortSignal }) =>
      this.latest.run(
        () =>
          this.api.invoke(getBoardCards, {
            id: params.id,
            quick: params.quick.length > 0 ? params.quick.join(',') : undefined,
            swimlanes: params.swimlanes,
          }),
        abortSignal,
      ),
  });
  /**
   * The lanes as drawn: the cards read, a card moved by the member already
   * in its new column until they are read again. What is read during the
   * move may not know it: left out, the cards being read again after it.
   */
  protected readonly lanes = linkedSignal<BoardCards | undefined, BoardLane[]>({
    source: () => (this.cards.hasValue() ? this.cards.value() : undefined),
    computation: (cards, previous) => (cards && !(previous?.value.length && untracked(this.moving)) ? cards.lanes.map((lane) => ({ ...lane, cells: lane.cells.map((cell) => [...cell]) })) : (previous?.value ?? [])),
  });
  protected readonly columns = computed<BoardColumnCards[]>(() => (this.cards.hasValue() ? this.cards.value().columns : []));
  /** The columns showing all their cards. */
  protected readonly expanded = signal<ReadonlySet<string>>(new Set());
  /** The card whose move is under way. */
  protected readonly moving = signal<string | null>(null);
  protected readonly message = signal<Message | null>(null);
  protected readonly canMove = computed(() => this.board.hasValue() && !this.board.value().node.archived);
  /** The member may reorder the cards of a column. */
  protected readonly canRank = computed(() => this.board.hasValue() && this.board.value().canPlan);
  protected readonly canCreate = computed(
    () => this.board.hasValue() && this.board.value().node.nodeType === 'project' && !this.board.value().node.archived,
  );
  protected readonly gridColumns = computed(() => `repeat(${Math.max(this.columns().length, 1)}, minmax(232px, 1fr))`);

  /**
   * A card just moved to the column `column`, until the cards are read
   * again: then where it went is announced, and its menu given the focus
   * if the focus was lost with the card drawn in its old column.
   */
  private readonly follow = signal<Follow | null>(null);

  private refreshTimer: ReturnType<typeof setTimeout> | null = null;

  constructor() {
    // A Scrum board opens on its active sprint, or on its backlog without one.
    effect(() => {
      if (this.chosenView() === null && this.cards.hasValue() && this.board.hasValue() && this.board.value().kind === 'scrum') {
        this.chosenView.set(this.cards.value().sprint ? 'sprint' : 'backlog');
      }
    });
    effect(() => {
      const follow = this.follow();
      if (!follow || this.cards.isLoading() || !this.cards.hasValue()) return;
      untracked(() => this.followed(follow));
    });
    inject(Realtime)
      .events.pipe(takeUntilDestroyed())
      .subscribe((event) => {
        if (event.type === 'issue' || event.type === 'resync') this.refreshSoon();
      });
    this.destroyRef.onDestroy(() => {
      if (this.refreshTimer) clearTimeout(this.refreshTimer);
    });
  }

  /** Reads the cards again after a change, even while a read is under way. */
  private readCardsAgain(): void {
    this.latest.changed();
    this.cards.reload();
  }

  /** Reads the cards again once the signals of a burst have come. */
  private refreshSoon(): void {
    if (this.refreshTimer) clearTimeout(this.refreshTimer);
    this.refreshTimer = setTimeout(() => {
      this.refreshTimer = null;
      if (!this.moving()) this.readCardsAgain();
    }, REALTIME_DELAY_MS);
  }

  protected setView(view: 'backlog' | 'sprint' | 'reports'): void {
    this.chosenView.set(view);
  }

  /** A sprint started or closed from the backlog: its board, then. */
  protected cycled(change: 'started' | 'closed'): void {
    if (change === 'started') this.chosenView.set('sprint');
    else if (this.chosenView() !== 'backlog') this.readCardsAgain();
  }

  /** What remains of a sprint ending on `end`, from today. */
  protected remainingOf(end: string): { kind: Remaining['kind']; days: number } {
    const left = remaining(toLocalDate(new Date()), end);
    return { kind: left.kind, days: left.kind === 'lastDay' ? 0 : left.days };
  }

  /** Closes the active sprint, counting its tickets (sub-tasks aside) done or not. */
  protected closeSprint(): void {
    const read = this.cards.hasValue() ? this.cards.value() : undefined;
    if (!read?.sprint) return;
    const cards = read.lanes.flatMap((lane) => lane.cells.flat()).filter((card) => !card.type.isSubtask);
    const done = cards.filter((card) => card.status.category === 'done').length;
    const data: CloseSprintData = { sprint: read.sprint, done, unfinished: cards.length - done };
    this.dialog
      .open<CloseSprintDialog, CloseSprintData, SprintClosed>(CloseSprintDialog, { data, width: 'min(520px, 100vw)', autoFocus: 'first-tabbable' })
      .afterClosed()
      .subscribe((closed) => {
        if (closed) this.chosenView.set('backlog');
      });
  }

  protected toggleQuick(index: number, selected: boolean): void {
    this.quick.update((quick) => (selected ? [...quick, index].sort((a, b) => a - b) : quick.filter((i) => i !== index)));
  }

  protected isQuickOn(index: number): boolean {
    return this.quick().includes(index);
  }

  protected setSwimlanes(value: BoardSwimlanes): void {
    this.swimlanes.set(value);
  }

  protected showAll(column: string): void {
    this.expanded.update((set) => new Set([...set, column]));
  }

  protected shown(cell: readonly Card[], column: string): readonly Card[] {
    return this.expanded().has(column) ? cell : cell.slice(0, CELL_LIMIT);
  }

  protected cellOf(lane: number, column: string): Cell {
    return { lane, column };
  }

  protected laneCount(lane: BoardLane): number {
    return lane.cells.reduce((sum, cell) => sum + cell.length, 0);
  }

  protected wipOf(column: BoardColumnCards): string {
    return column.wip;
  }

  /** A card dropped in a cell: moved there at once, then for real. */
  protected dropped(event: CdkDragDrop<Cell, Cell, Card>): void {
    const from = event.previousContainer.data;
    const to = event.container.data;
    if (this.moving()) return;
    if (from.column === to.column) {
      if (from.lane === to.lane && event.previousIndex !== event.currentIndex) {
        void this.rank(event.item.data, to, event.previousIndex, event.currentIndex);
      }
      return;
    }
    const columns = this.columns().map((c) => c.id);
    const lanes = this.lanes().map((lane) => ({ ...lane, cells: lane.cells.map((cell) => [...cell]) }));
    const source = lanes[from.lane]?.cells[columns.indexOf(from.column)];
    const target = lanes[to.lane]?.cells[columns.indexOf(to.column)];
    if (!source || !target) return;
    const index = source.findIndex((c) => c.id === event.item.data.id);
    if (index < 0) return;
    transferArrayItem(source, target, index, 0);
    this.lanes.set(lanes);
    void this.move(event.item.data, to.column);
  }

  /** Moves `card` of a cell one place up (-1) or down (1). */
  protected step(card: Card, cell: Cell, step: -1 | 1): void {
    const cards = this.cellCards(cell);
    const from = cards.findIndex((c) => c.id === card.id);
    if (from < 0 || from + step < 0 || from + step >= cards.length) return;
    void this.rank(card, cell, from, from + step);
  }

  private cellCards(cell: Cell): readonly Card[] {
    const column = this.columns().findIndex((c) => c.id === cell.column);
    return this.lanes()[cell.lane]?.cells[column] ?? [];
  }

  /** Moves `card` from position `from` to `to` of its cell: at once, then in the board's rank. */
  private async rank(card: Card, cell: Cell, from: number, to: number): Promise<void> {
    const board = this.board.hasValue() ? this.board.value() : undefined;
    if (!board || !this.canRank()) return;
    const column = this.columns().findIndex((c) => c.id === cell.column);
    const lanes = this.lanes().map((lane) => ({ ...lane, cells: lane.cells.map((c) => [...c]) }));
    const cards = lanes[cell.lane]?.cells[column];
    if (!cards) return;
    moveItemInArray(cards, from, to);
    this.lanes.set(lanes);
    const others = cards.filter((c) => c.id !== card.id).map((c) => c.id);
    this.message.set(null);
    this.moving.set(card.id);
    try {
      await this.api.invoke(rankBoardIssue, { id: board.id, body: { issueId: card.id, ...placement(others, to) } });
    } catch (error) {
      this.message.set({ key: isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown') });
    } finally {
      this.moving.set(null);
      this.readCardsAgain();
    }
  }

  /**
   * Moves `card` to `column` through the workflow; `transitionId` once the
   * member picked among several. The cards are read again afterwards: a
   * refused card goes back to its column.
   */
  protected async move(card: Card, column: string, transitionId?: string): Promise<void> {
    const board = this.board.hasValue() ? this.board.value() : undefined;
    if (!board) return;
    this.message.set(null);
    this.moving.set(card.id);
    try {
      const result = await this.api.invoke(moveBoardCard, {
        id: board.id,
        'If-Match': `"${card.version}"`,
        body: { issueId: card.id, columnId: column, transitionId },
      });
      if (result.outcome === 'screen') {
        await this.runWithFields(result.issue, result.transitions[0]);
      } else if (result.outcome === 'choose') {
        const picked = await this.choose(card, result.transitions);
        if (picked && picked.fields.length > 0) await this.runWithFields(result.issue, picked);
        else if (picked) {
          this.moving.set(null);
          await this.move({ ...card, version: result.issue.version }, column, picked.id);
          return;
        }
      }
    } catch (error) {
      this.message.set({ ...this.refusal(error, card, column), conditions: isApiProblem(error) ? error.conditions : [] });
    } finally {
      if (this.moving() === card.id) this.moving.set(null);
      this.follow.set({ card, column });
      this.readCardsAgain();
    }
  }

  /** Announces where a moved card is now, and gives its menu the focus the page lost. */
  private followed({ card, column }: Follow): void {
    this.follow.set(null);
    const lanes = this.cards.hasValue() ? this.cards.value().lanes : [];
    const index = lanes.map((lane) => lane.cells.findIndex((cell) => cell.some((c) => c.id === card.id))).find((i) => i >= 0);
    const now = index === undefined ? undefined : this.columns()[index];
    // Refused or left where it was: the reason, if any, is in the page.
    if (now?.id === column) {
      void this.announcer.announce(this.transloco.translate('boards.move.done', { key: card.key, column: now.name }));
    }
    afterNextRender(
      () => {
        const active = this.document.activeElement;
        if (active && active !== this.document.body) return;
        this.host.nativeElement.querySelector<HTMLElement>(`app-board-card[data-issue="${card.id}"] button.move`)?.focus();
      },
      { injector: this.injector },
    );
  }

  /** Why a move was refused, in the member's words. */
  private refusal(error: unknown, card: Card, column: string): Message {
    const columnName = this.columns().find((c) => c.id === column)?.name ?? '';
    const status = card.status.label ?? card.status.key;
    if (!isApiProblem(error)) return { key: errorTranslationKey('unknown') };
    if (error.code === 'board.no_transition') {
      return { key: 'boards.move.noTransition', params: { key: card.key, status, column: columnName } };
    }
    if (error.status === 403) {
      return { key: 'boards.move.restricted', params: { key: card.key, column: columnName } };
    }
    if (error.status === 412) return { key: 'boards.move.conflict', params: { key: card.key } };
    return { key: error.translationKey };
  }

  /** Opens the form of a transition with fields; resolves once closed. */
  private runWithFields(ticket: Issue, transition: IssueTransition): Promise<void> {
    const data: TransitionDialogData = { ticket, transition };
    return new Promise((resolve) => {
      this.dialog
        .open<TransitionDialog, TransitionDialogData, TransitionOutcome>(TransitionDialog, {
          data,
          width: 'min(560px, 100vw)',
          autoFocus: 'first-tabbable',
        })
        .afterClosed()
        .subscribe(() => resolve());
    });
  }

  /** Asks which of several transitions to run. */
  private choose(card: Card, transitions: IssueTransition[]): Promise<IssueTransition | undefined> {
    const data: ChooseTransitionData = { key: card.key, transitions };
    return new Promise((resolve) => {
      this.dialog
        .open<ChooseTransitionDialog, ChooseTransitionData, IssueTransition>(ChooseTransitionDialog, {
          data,
          width: 'min(440px, 100vw)',
          autoFocus: 'first-tabbable',
        })
        .afterClosed()
        .subscribe((picked) => resolve(picked));
    });
  }

  protected configure(): void {
    if (!this.board.hasValue()) return;
    const data: BoardSettingsData = { board: this.board.value() };
    this.dialog
      .open<BoardSettingsDialog, BoardSettingsData, BoardSettingsOutcome>(BoardSettingsDialog, {
        data,
        width: 'min(840px, 100vw)',
        autoFocus: 'first-tabbable',
      })
      .afterClosed()
      .subscribe((outcome) => {
        if (outcome === 'deleted') void this.router.navigate(['/boards']);
        else if (outcome) {
          this.quick.set([]);
          this.swimlanes.set(outcome.swimlanes);
          this.board.set(outcome);
        }
      });
  }

  protected async newTicket(): Promise<void> {
    if (!this.board.hasValue()) return;
    await createIssueFlow(this.dialog, this.router, { projectKey: this.board.value().node.key });
  }

  protected retry(): void {
    if (this.board.error()) this.board.reload();
    else this.readCardsAgain();
  }
}
