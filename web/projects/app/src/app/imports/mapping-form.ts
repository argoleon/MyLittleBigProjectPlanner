import { AbstractControl, FormControl, FormGroup, FormRecord, Validators } from '@angular/forms';
import {
  ImportCatalog,
  ImportDetail,
  ImportFieldMapping,
  ImportMapping,
  ImportMappingInput,
  ImportProject,
  ImportProposal,
  ImportTargetType,
} from 'ui';

/** Where a project goes: one to create, or an existing one. */
export type ProjectTargetForm = FormGroup<{
  mode: FormControl<'new' | 'existing'>;
  key: FormControl<string>;
  name: FormControl<string>;
  projectId: FormControl<string>;
}>;

export type TypeForm = FormGroup<{
  typeId: FormControl<string>;
  statuses: FormRecord<FormControl<string>>;
}>;

/**
 * The mapping as the assistant edits it, each record by id at the source.
 * A field's value is an action (`ignore`, `start_date`, `create`) or
 * `map:<id of the field here>`.
 */
export type MappingForm = FormGroup<{
  projects: FormRecord<ProjectTargetForm>;
  types: FormRecord<TypeForm>;
  fields: FormRecord<FormControl<string>>;
  priorities: FormRecord<FormControl<string>>;
}>;

const MAP_PREFIX = 'map:';

function text(value: string | null | undefined, required = false): FormControl<string> {
  return new FormControl(value ?? '', { nonNullable: true, validators: required ? Validators.required : [] });
}

export function fieldValue(mapping: ImportFieldMapping | undefined): string {
  if (!mapping) return 'ignore';
  return mapping.action === 'map' ? `${MAP_PREFIX}${mapping.fieldId}` : mapping.action;
}

export function fieldMapping(value: string): ImportFieldMapping {
  return value.startsWith(MAP_PREFIX)
    ? { action: 'map', fieldId: value.slice(MAP_PREFIX.length) }
    : { action: value as ImportFieldMapping['action'] };
}

/**
 * The key proposed for a project known as `key` at its source: 2 to 10
 * capital letters and digits, a letter first. Empty when too little is left.
 */
export function projectKey(key: string): string {
  const kept = key
    .normalize('NFD')
    .toUpperCase()
    .replace(/[^A-Z0-9]/g, '')
    .replace(/^[0-9]+/, '')
    .slice(0, 10);
  return kept.length >= 2 ? kept : '';
}

function projectForm(project: ImportProject): ProjectTargetForm {
  const { target } = project;
  const form: ProjectTargetForm = new FormGroup({
    mode: new FormControl<'new' | 'existing'>(target?.projectId ? 'existing' : 'new', { nonNullable: true }),
    key: text(target?.key ?? projectKey(project.key), true),
    name: text(target?.name ?? project.name, true),
    projectId: text(target?.projectId, true),
  });
  applyMode(form);
  return form;
}

/** Only the fields of the chosen mode count. */
export function applyMode(form: ProjectTargetForm): void {
  const { mode, key, name, projectId } = form.controls;
  const creates = mode.value === 'new';
  for (const [control, used] of [
    [key, creates],
    [name, creates],
    [projectId, !creates],
  ] as const) {
    if (used) control.enable();
    else control.disable();
  }
}

function record<C extends AbstractControl>(entries: readonly (readonly [string, C])[]): FormRecord<C> {
  return new FormRecord<C>(Object.fromEntries(entries) as Record<string, C>);
}

/** The form of `detail`, filled with `mapping`. */
export function mappingForm(detail: ImportDetail, mapping: ImportMapping): MappingForm {
  const { catalog } = detail;
  return new FormGroup({
    projects: record(detail.import.projects.map((p) => [p.id, projectForm(p)] as const)),
    types: record(
      catalog.types.map((type) => {
        const chosen = mapping.types[type.id];
        const form: TypeForm = new FormGroup({
          typeId: text(chosen?.typeId, true),
          statuses: record(type.statuses.map((s) => [s.id, text(chosen?.statuses[s.id], true)] as const)),
        });
        return [type.id, form] as const;
      }),
    ),
    fields: record(catalog.fields.map((f) => [f.id, text(fieldValue(mapping.fields[f.id]))] as const)),
    priorities: record(catalog.priorities.map((name) => [name, text(mapping.priorities[name])] as const)),
  });
}

/**
 * After another type is chosen for `sourceId`, keeps the statuses its
 * workflow also has, finds the others by name, and leaves the rest to choose.
 */
export function adaptStatuses(form: MappingForm, catalog: ImportCatalog, sourceId: string, target: ImportTargetType | undefined): void {
  const source = catalog.types.find((t) => t.id === sourceId);
  const statuses = form.controls.types.controls[sourceId]?.controls.statuses.controls ?? {};
  const normal = (label: string) => label.trim().toLocaleLowerCase();
  for (const status of source?.statuses ?? []) {
    const control = statuses[status.id];
    if (target?.statuses.some((s) => s.id === control.value)) continue;
    const named = target?.statuses.find((s) => Object.values(s.labelTranslations).some((l) => normal(l) === normal(status.name)));
    control.setValue(named?.id ?? '');
  }
}

function mapped<C, V>(controls: Readonly<Record<string, C>>, value: (control: C) => V): Record<string, V> {
  return Object.fromEntries(Object.entries(controls).map(([id, control]) => [id, value(control)]));
}

/** What the API saves. */
export function mappingInput(configId: string, form: MappingForm, people: Readonly<Record<string, string>>): ImportMappingInput {
  const { projects, types, fields, priorities } = form.controls;
  const chosen = Object.entries(priorities.controls).filter(([, control]) => control.value !== '');
  return {
    configId,
    projects: mapped(projects.controls, ({ controls }) =>
      controls.mode.value === 'new'
        ? { key: controls.key.value.trim(), name: controls.name.value.trim() }
        : { projectId: controls.projectId.value },
    ),
    mapping: {
      types: mapped(types.controls, ({ controls }) => ({
        typeId: controls.typeId.value,
        statuses: mapped(controls.statuses.controls, (control) => control.value),
      })),
      fields: mapped(fields.controls, (control) => fieldMapping(control.value)),
      priorities: mapped(Object.fromEntries(chosen), (control) => control.value),
      people: { ...people },
    },
  };
}

/** The controls by the path the API names them with in its errors. */
export function controlsByPath(form: MappingForm): Record<string, AbstractControl> {
  const { projects, types, fields } = form.controls;
  const paths: Record<string, AbstractControl> = {};
  for (const [id, group] of Object.entries(projects.controls)) {
    for (const [name, control] of Object.entries(group.controls)) paths[`projects.${id}.${name}`] = control;
  }
  for (const [id, group] of Object.entries(types.controls)) {
    paths[`types.${id}`] = group.controls.typeId;
    for (const [status, control] of Object.entries(group.controls.statuses.controls)) {
      paths[`types.${id}.statuses.${status}`] = control;
    }
  }
  for (const [id, control] of Object.entries(fields.controls)) paths[`fields.${id}`] = control;
  return paths;
}

/**
 * The mapping to start from: the one saved for this configuration, else the
 * one proposed, which already holds the last one for an import run again.
 */
export function startingMapping(detail: ImportDetail, configId: string, proposal: ImportProposal): ImportMapping {
  return detail.configId === configId && detail.mapping && !detail.import.previousId ? detail.mapping : proposal.mapping;
}
