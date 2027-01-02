import { Component, computed, input, model, signal } from '@angular/core';
import { MatAutocompleteModule, MatAutocompleteSelectedEvent } from '@angular/material/autocomplete';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { TranslocoPipe } from '@jsverse/transloco';
import { ImportPerson, Member } from 'ui';

/** A member to choose, as the list of members gives it. */
export type Candidate = Pick<Member, 'accountId' | 'displayName' | 'email' | 'status'>;

/** Members suggested at once. */
const SUGGESTIONS = 8;
/** People shown at once: a site may have thousands. */
export const PEOPLE_PAGE = 50;

/**
 * Who the people of the source are among the members. Someone left without
 * a member stays named in the report, and the ticket without them.
 */
@Component({
  selector: 'app-import-people',
  imports: [MatAutocompleteModule, MatButtonModule, MatButtonToggleModule, MatFormFieldModule, MatInputModule, TranslocoPipe],
  template: `
    <div class="bar">
      <mat-button-toggle-group
        [value]="view()"
        [hideSingleSelectionIndicator]="true"
        [attr.aria-label]="'imports.people.show' | transloco"
        (change)="show($event.value)"
      >
        <mat-button-toggle value="missing">{{ 'imports.people.missing' | transloco: { n: missing() } }}</mat-button-toggle>
        <mat-button-toggle value="all">{{ 'imports.people.all' | transloco: { n: people().length } }}</mat-button-toggle>
      </mat-button-toggle-group>
    </div>
    <ul class="rows" [attr.aria-label]="'imports.people.title' | transloco">
      @for (person of shown(); track person.id) {
        <li class="row">
          <span class="from">
            {{ person.name }}
            @if (person.email) {
              <span class="secondary">{{ person.email }}</span>
            }
          </span>
          <mat-form-field appearance="outline" class="to" subscriptSizing="dynamic">
            <mat-label>{{ 'imports.people.member' | transloco: { name: person.name } }}</mat-label>
            <input
              matInput
              #field
              [value]="nameOf(mapping()[person.id])"
              [placeholder]="'imports.people.nobody' | transloco"
              [matAutocomplete]="auto"
              (focus)="open(person.id, field)"
              (input)="query.set(field.value)"
              (blur)="auto.isOpen || settle()"
            />
          </mat-form-field>
        </li>
      } @empty {
        <li class="hint">{{ 'imports.people.allFound' | transloco }}</li>
      }
    </ul>
    @if (rest() > 0) {
      <button matButton type="button" (click)="limit.set(limit() + page)">{{ 'imports.people.more' | transloco: { n: rest() } }}</button>
    }
    <mat-autocomplete #auto="matAutocomplete" [displayWith]="display" (optionSelected)="choose($event)" (closed)="settle()">
      @for (member of suggestions(); track member.accountId) {
        <mat-option [value]="member">{{ member.displayName }} · {{ member.email }}</mat-option>
      } @empty {
        <mat-option disabled>{{ 'imports.people.noMatch' | transloco }}</mat-option>
      }
    </mat-autocomplete>
  `,
  styleUrl: './import-mapping.scss',
})
export class ImportPeople {
  readonly people = input.required<readonly ImportPerson[]>();
  readonly members = input.required<readonly Candidate[]>();
  /** Accounts of the members, by id of the person at the source. */
  readonly mapping = model.required<Readonly<Record<string, string>>>();

  protected readonly page = PEOPLE_PAGE;
  protected readonly limit = signal(PEOPLE_PAGE);
  protected readonly view = signal<'missing' | 'all'>('missing');
  /** Those without a member when the view was opened: one just matched stays in sight. */
  private readonly listed = signal<ReadonlySet<string> | null>(null);
  protected readonly query = signal('');
  private active: { id: string; field: HTMLInputElement } | null = null;

  private readonly byId = computed(() => new Map(this.members().map((m) => [m.accountId, m])));
  protected readonly missing = computed(() => this.people().filter((p) => !this.mapping()[p.id]).length);
  private readonly matching = computed(() => {
    if (this.view() === 'all') return this.people();
    const listed = this.listed();
    return this.people().filter((p) => listed?.has(p.id) || !this.mapping()[p.id]);
  });
  protected readonly shown = computed(() => this.matching().slice(0, this.limit()));
  protected readonly rest = computed(() => this.matching().length - this.shown().length);
  protected readonly suggestions = computed(() => {
    const words = this.query().trim().toLocaleLowerCase();
    return this.members()
      .filter((m) => m.status === 'active' && `${m.displayName} ${m.email}`.toLocaleLowerCase().includes(words))
      .slice(0, SUGGESTIONS);
  });
  protected readonly display = (member: Candidate | string | null) => (typeof member === 'string' ? member : (member?.displayName ?? ''));

  protected nameOf(accountId: string | undefined): string {
    return accountId ? (this.byId().get(accountId)?.displayName ?? '') : '';
  }

  protected show(view: 'missing' | 'all'): void {
    this.listed.set(null);
    this.limit.set(PEOPLE_PAGE);
    this.view.set(view);
  }

  protected open(id: string, field: HTMLInputElement): void {
    this.active = { id, field };
    this.query.set('');
  }

  protected choose(event: MatAutocompleteSelectedEvent): void {
    const { active } = this;
    if (!active) return;
    const member = event.option.value as Candidate;
    this.listed.update((listed) => new Set([...(listed ?? []), active.id]));
    this.mapping.update((known) => ({ ...known, [active.id]: member.accountId }));
    active.field.value = member.displayName;
  }

  /** An emptied field means nobody; a text left unfinished is undone. */
  protected settle(): void {
    const { active } = this;
    if (!active) return;
    const current = this.mapping()[active.id];
    if (current && active.field.value.trim() === '') {
      this.listed.update((listed) => new Set([...(listed ?? []), active.id]));
      this.mapping.update((known) => Object.fromEntries(Object.entries(known).filter(([id]) => id !== active.id)));
    } else {
      active.field.value = this.nameOf(current);
    }
  }
}
