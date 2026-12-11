import { Component, computed, inject, resource, signal } from '@angular/core';
import { toSignal } from '@angular/core/rxjs-interop';
import { FormBuilder, ReactiveFormsModule, Validators } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatButtonToggleModule } from '@angular/material/button-toggle';
import { MAT_DIALOG_DATA, MatDialogModule, MatDialogRef } from '@angular/material/dialog';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatSelectModule } from '@angular/material/select';
import { TranslocoPipe, TranslocoService } from '@jsverse/transloco';
import { Api, isApiProblem, listBoards, listSavedFilters, listTeams, placeApiErrors, suggestQuery } from 'ui';

import { QueryEditor } from '../search/query-editor';
import { QueryErrorMessage, queryErrorMessage } from '../search/query-error';
import {
  CHART_DEFAULT_VALUES,
  CHART_MAX_VALUES,
  CHART_MIN_VALUES,
  BurndownSettings,
  ChartSettings,
  DEFAULT_LIST_COLUMNS,
  GROUPABLE_FIELDS,
  HEATMAP_DEFAULT_WEEKS,
  HEATMAP_MAX_WEEKS,
  HEATMAP_MIN_WEEKS,
  HeatmapSettings,
  LIST_COLUMNS,
  ListSettings,
  MAX_LIST_COLUMNS,
  NAME_MAX,
  PAGE_SIZES,
  grouping,
  kindInfo,
} from './dashboard-layout';

/** The title and settings chosen. */
export interface GadgetSettingsResult {
  readonly title: string | null;
  readonly settings: Record<string, unknown>;
}

/** What the dialog edits: a gadget's kind, title and settings so far, and how to save them. */
export interface GadgetSettingsDialogData {
  readonly kind: string;
  readonly title: string | null;
  /** The settings so far; none for a new gadget. */
  readonly settings: Record<string, unknown> | null;
  /** Saves them; rejects with the API's problem to show. */
  readonly save: (result: GadgetSettingsResult) => Promise<void>;
}

/** A field a chart can count by. */
interface GroupField {
  readonly name: string;
  /** Its name in the reader's language, custom fields' label. */
  readonly label: string | null;
  readonly grouping: 'value' | 'dated' | 'numeric';
}

const DEFAULT_WIDTH = 10;

/**
 * The settings of a gadget: for those fed by a query (L14-US02), where
 * their tickets come from (a query written with the editor of the search,
 * or a saved filter it follows) and what the kind shows (the columns and
 * page size of a list; the field, type and number of values of a chart);
 * the Scrum board of a burndown, the team and weeks of a workload
 * mini-heatmap (L14-US03). Nothing is saved while the API refuses them:
 * the reason is shown where it applies. Closes with `true` once saved.
 */
@Component({
  selector: 'app-gadget-settings-dialog',
  imports: [
    MatButtonModule,
    MatButtonToggleModule,
    MatDialogModule,
    MatFormFieldModule,
    MatInputModule,
    MatSelectModule,
    QueryEditor,
    ReactiveFormsModule,
    TranslocoPipe,
  ],
  templateUrl: './gadget-settings-dialog.html',
  styleUrl: './gadget-settings-dialog.scss',
})
export class GadgetSettingsDialog {
  protected readonly data = inject<GadgetSettingsDialogData>(MAT_DIALOG_DATA);
  private readonly dialogRef = inject<MatDialogRef<GadgetSettingsDialog, boolean>>(MatDialogRef);
  private readonly api = inject(Api);
  private readonly transloco = inject(TranslocoService);

  protected readonly titleKey = kindInfo(this.data.kind)?.titleKey ?? 'dashboards.kinds.unknown.title';
  protected readonly nameMax = NAME_MAX;
  protected readonly listColumns = LIST_COLUMNS;
  protected readonly maxColumns = MAX_LIST_COLUMNS;
  protected readonly pageSizes = PAGE_SIZES;
  protected readonly minValues = CHART_MIN_VALUES;
  protected readonly maxValues = CHART_MAX_VALUES;
  protected readonly isList = this.data.kind === 'filter_results';
  protected readonly isChart = this.data.kind === 'chart';
  protected readonly isBurndown = this.data.kind === 'burndown';
  protected readonly isHeatmap = this.data.kind === 'workload_heatmap';
  /** Its tickets come from a query or a saved filter. */
  protected readonly fedByQuery = !this.isBurndown && !this.isHeatmap;
  protected readonly weekCounts = Array.from({ length: HEATMAP_MAX_WEEKS - HEATMAP_MIN_WEEKS + 1 }, (_, i) => HEATMAP_MIN_WEEKS + i);

  private readonly initial = this.data.settings ?? {};
  private readonly list = this.initial as Partial<ListSettings>;
  private readonly chart = this.initial as Partial<ChartSettings>;
  private readonly burndown = this.initial as Partial<BurndownSettings>;
  private readonly heatmap = this.initial as Partial<HeatmapSettings>;

  /** The query of the gadget, as typed. */
  protected readonly query = signal(typeof this.initial['query'] === 'string' ? this.initial['query'] : '');
  /** Why the API refused the query. */
  protected readonly queryError = signal<QueryErrorMessage | null>(null);
  /** The query refused, to show the part concerned. */
  private readonly refused = signal('');

  protected readonly form = inject(FormBuilder).nonNullable.group({
    title: [this.data.title ?? '', [Validators.maxLength(NAME_MAX)]],
    source: [typeof this.initial['filterId'] === 'string' ? 'filter' : 'query'],
    /** Carries the API's errors about the query. */
    query: [''],
    filterId: [typeof this.initial['filterId'] === 'string' ? this.initial['filterId'] : ''],
    columns: [[...(this.list.columns ?? DEFAULT_LIST_COLUMNS)]],
    pageSize: [this.list.pageSize ?? 10],
    chart: [this.chart.chart ?? 'bar'],
    field: [this.chart.groupBy?.field ?? 'status'],
    period: [this.chart.groupBy?.period ?? 'week'],
    width: [this.chart.groupBy?.width ?? DEFAULT_WIDTH],
    limit: [this.chart.limit ?? CHART_DEFAULT_VALUES],
    boardId: [this.burndown.boardId ?? ''],
    teamId: [this.heatmap.teamId ?? ''],
    weeks: [this.heatmap.weeks ?? HEATMAP_DEFAULT_WEEKS],
  });
  protected readonly source = toSignal(this.form.controls.source.valueChanges, { initialValue: this.form.controls.source.value });
  private readonly field = toSignal(this.form.controls.field.valueChanges, { initialValue: this.form.controls.field.value });

  protected readonly filters = resource({
    params: () => (this.fedByQuery ? true : undefined),
    loader: () => this.api.invoke(listSavedFilters, {}),
  });
  /** The Scrum boards the member sees, for a burndown. */
  protected readonly boards = resource({
    params: () => (this.isBurndown ? true : undefined),
    loader: async () => (await this.api.invoke(listBoards, {})).items.filter((b) => b.kind === 'scrum'),
  });
  /** The teams, for a mini-heatmap. */
  protected readonly teams = resource({
    params: () => (this.isHeatmap ? true : undefined),
    loader: async () => (await this.api.invoke(listTeams, {})).items,
  });
  /** The custom fields known, with their kind: from the suggestions of the query editor. */
  private readonly customFields = resource({
    params: () => (this.isChart ? true : undefined),
    loader: () => this.api.invoke(suggestQuery, { body: { query: '', cursor: 0 } }),
  });
  protected readonly groupFields = computed<GroupField[]>(() => {
    const system = GROUPABLE_FIELDS.map((name) => ({ name, label: null, grouping: grouping(name, null)! }));
    const custom = (this.customFields.hasValue() ? this.customFields.value().suggestions : []).flatMap((s) => {
      if (s.kind !== 'field' || GROUPABLE_FIELDS.includes(s.text)) return [];
      const how = grouping(s.text, s.detail);
      return how ? [{ name: s.text, label: s.label, grouping: how }] : [];
    });
    const fields = [...system, ...custom];
    // A field of the settings no longer suggested stays offered.
    const current = this.chart.groupBy?.field;
    if (current && !fields.some((f) => f.name === current)) {
      const how = this.chart.groupBy?.period ? 'dated' : this.chart.groupBy?.width ? 'numeric' : 'value';
      fields.push({ name: current, label: null, grouping: how });
    }
    return fields;
  });
  protected readonly grouping = computed(() => this.groupFields().find((f) => f.name === this.field())?.grouping ?? 'value');

  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  /** The name of a system field, translated; custom fields go by their label. */
  protected fieldName(field: GroupField): string {
    if (field.label) return field.label;
    const key = `search.fields.${field.name}`;
    const translated = this.transloco.translate<string>(key);
    return translated === key ? field.name : translated;
  }

  protected excerpt(error: QueryErrorMessage): [string, string, string] {
    const query = this.refused();
    return [query.slice(0, error.start), query.slice(error.start, error.end) || ' ', query.slice(error.end)];
  }

  /** The settings as the API takes them. */
  private settings(): Record<string, unknown> {
    const value = this.form.getRawValue();
    if (this.isBurndown) return { boardId: value.boardId || null };
    if (this.isHeatmap) return { teamId: value.teamId || null, weeks: Number(value.weeks) };
    const source = value.source === 'filter' ? { filterId: value.filterId || null } : { query: this.query().trim() };
    if (this.isList) return { ...source, columns: value.columns, pageSize: value.pageSize };
    if (this.isChart) {
      const how = this.grouping();
      const groupBy = {
        field: value.field,
        ...(how === 'dated' ? { period: value.period } : {}),
        ...(how === 'numeric' ? { width: Number(value.width) } : {}),
      };
      return { ...source, chart: value.chart, groupBy, limit: Number(value.limit) };
    }
    return source;
  }

  protected async submit(): Promise<void> {
    if (this.form.invalid) {
      this.form.markAllAsTouched();
      return;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    this.queryError.set(null);
    const title = this.form.controls.title.value.trim();
    try {
      await this.data.save({ title: title || null, settings: this.settings() });
      this.dialogRef.close(true);
    } catch (error) {
      this.refusedBy(error);
    } finally {
      this.saving.set(false);
    }
  }

  private refusedBy(error: unknown): void {
    if (isApiProblem(error) && error.code === 'query.invalid' && error.query) {
      this.refused.set(this.query().trim());
      this.queryError.set(queryErrorMessage(error.query, (key, params) => this.transloco.translate(key, params)));
      return;
    }
    const c = this.form.controls;
    this.errorKey.set(
      placeApiErrors(error, {
        title: c.title,
        'settings.query': c.query,
        'settings.filterId': c.filterId,
        'settings.columns': c.columns,
        'settings.pageSize': c.pageSize,
        'settings.chart': c.chart,
        'settings.groupBy.field': c.field,
        'settings.groupBy.period': c.period,
        'settings.groupBy.width': c.width,
        'settings.limit': c.limit,
        'settings.boardId': c.boardId,
        'settings.teamId': c.teamId,
        'settings.weeks': c.weeks,
      }),
    );
  }
}
