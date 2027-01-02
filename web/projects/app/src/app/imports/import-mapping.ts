import { Component, computed, effect, inject, input, linkedSignal, output, resource, signal, untracked } from '@angular/core';
import { ReactiveFormsModule } from '@angular/forms';
import { MatButtonModule } from '@angular/material/button';
import { MatFormFieldModule } from '@angular/material/form-field';
import { MatInputModule } from '@angular/material/input';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { MatRadioModule } from '@angular/material/radio';
import { MatSelectModule } from '@angular/material/select';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ConfigProject,
  ErrorState,
  ISSUE_PRIORITY,
  ImportConflictRule,
  ImportDetail,
  ImportField,
  ImportProject,
  ProjectConfig,
  TranslatedPipe,
  checkImport,
  listMembers,
  listProjectConfigProjects,
  listProjectConfigs,
  placeApiErrors,
  proposeImportMapping,
  saveImportMapping,
} from 'ui';

import { Candidate, ImportPeople } from './import-people';
import { MappingForm, ProjectTargetForm, adaptStatuses, applyMode, controlsByPath, mappingForm, mappingInput, startingMapping } from './mapping-form';

/**
 * The mapping of an import (specification §21, P01-US01): the configuration
 * of its projects, where each goes, and what the types, statuses, fields,
 * priorities and people of the source become. Starts from the API's
 * proposal; saving it starts the dry run. An import run again (P01-US04)
 * starts from what was chosen the last time, stays in its projects, and
 * asks what to do of the tickets changed on both sides.
 */
@Component({
  selector: 'app-import-mapping',
  imports: [
    ErrorState,
    ImportPeople,
    MatButtonModule,
    MatFormFieldModule,
    MatInputModule,
    MatProgressBarModule,
    MatRadioModule,
    MatSelectModule,
    ReactiveFormsModule,
    TranslatedPipe,
    TranslocoPipe,
  ],
  templateUrl: './import-mapping.html',
  styleUrl: './import-mapping.scss',
})
export class ImportMappingStep {
  readonly detail = input.required<ImportDetail>();
  /** The import, once its mapping is saved and its dry run asked. */
  readonly changed = output<ImportDetail>();

  private readonly api = inject(Api);

  protected readonly priorities = ISSUE_PRIORITY;
  protected readonly configs = resource({
    loader: async () => {
      const all: ProjectConfig[] = [];
      let cursor: string | undefined;
      do {
        const page = await this.api.invoke(listProjectConfigs, { limit: 200, cursor });
        all.push(...page.items);
        cursor = page.nextCursor ?? undefined;
      } while (cursor);
      return all;
    },
  });
  protected readonly members = resource({
    loader: async () => {
      const all: Candidate[] = [];
      let cursor: string | undefined;
      do {
        const page = await this.api.invoke(listMembers, { limit: 200, cursor, fields: 'accountId,displayName,email,status' });
        all.push(...page.items);
        cursor = page.nextCursor ?? undefined;
      } while (cursor);
      return all;
    },
  });

  private readonly picked = signal<string | null>(null);
  /** The one picked, else the one saved, else the default one. */
  protected readonly configId = computed(() => {
    const configs = this.configs.hasValue() ? this.configs.value() : [];
    const known = (id: string | null) => configs.find((c) => c.id === id)?.id;
    return known(this.picked()) ?? known(this.detail().configId) ?? configs.find((c) => c.isDefault)?.id ?? configs[0]?.id;
  });
  protected readonly choices = resource({
    params: () => {
      const configId = this.configId();
      return configId ? { configId, id: this.detail().import.id } : undefined;
    },
    loader: async ({ params: { id, configId } }) => {
      const [proposal, projects] = await Promise.all([
        this.api.invoke(proposeImportMapping, { id, body: { configId } }),
        this.api.invoke(listProjectConfigProjects, { id: configId }),
      ]);
      return { configId, proposal, projects: projects.items.filter((project) => 'archived' in project && !project.archived) as ConfigProject[] };
    },
  });

  protected readonly form = signal<MappingForm | null>(null);
  protected readonly rules: readonly ImportConflictRule[] = ['report', 'keep', 'overwrite'];
  protected readonly rule = linkedSignal(() => this.detail().import.conflictRule);
  protected readonly people = signal<Readonly<Record<string, string>>>({});
  protected readonly saving = signal(false);
  protected readonly errorKey = signal<string | null>(null);

  /** Version saved here, newer than the one read when the dry run could not be asked. */
  private savedVersion = 0;

  constructor() {
    effect(() => {
      const choices = this.choices.hasValue() ? this.choices.value() : null;
      untracked(() => {
        if (!choices) return this.form.set(null);
        const detail = this.detail();
        const mapping = startingMapping(detail, choices.configId, choices.proposal);
        this.form.set(mappingForm(detail, mapping));
        this.people.set(mapping.people);
      });
    });
  }

  protected pickConfig(id: string): void {
    this.errorKey.set(null);
    this.picked.set(id);
  }

  /** Where `project` can go: one already imported stays where it is. */
  protected projectsFor(project: ImportProject, all: readonly ConfigProject[]): readonly ConfigProject[] {
    return project.since ? all.filter((choice) => choice.id === project.projectId) : all;
  }

  protected switchMode(project: ProjectTargetForm): void {
    applyMode(project);
  }

  protected changeType(form: MappingForm, sourceId: string, typeId: string): void {
    const types = this.choices.value()?.proposal.types ?? [];
    adaptStatuses(
      form,
      this.detail().catalog,
      sourceId,
      types.find((t) => t.id === typeId),
    );
  }

  protected statusesOf(typeId: string) {
    return this.choices.value()?.proposal.types.find((t) => t.id === typeId)?.statuses ?? [];
  }

  /** The fields here that can hold what `field` holds. */
  protected targetsOf(field: ImportField) {
    return (this.choices.value()?.proposal.fields ?? []).filter((target) => target.accepts.includes(field.id));
  }

  protected canBeStart(field: ImportField): boolean {
    return this.choices.value()?.proposal.startDateFields.includes(field.id) ?? false;
  }

  protected async save(form: MappingForm): Promise<void> {
    const configId = this.choices.value()?.configId;
    if (!configId || this.saving()) return;
    if (form.invalid) {
      form.markAllAsTouched();
      this.errorKey.set('imports.mapping.incomplete');
      return;
    }
    this.saving.set(true);
    this.errorKey.set(null);
    const { id, version } = this.detail().import;
    try {
      const saved = await this.api.invoke(saveImportMapping, {
        id,
        'If-Match': `"${Math.max(version, this.savedVersion)}"`,
        body: {
          ...mappingInput(configId, form, this.people()),
          ...(this.detail().import.previousId && { conflictRule: this.rule() }),
        },
      });
      this.savedVersion = saved.import.version;
      this.changed.emit(await this.api.invoke(checkImport, { id, 'If-Match': `"${saved.import.version}"` }));
    } catch (error) {
      this.errorKey.set(placeApiErrors(error, controlsByPath(form)) ?? 'imports.mapping.incomplete');
    } finally {
      this.saving.set(false);
    }
  }
}
