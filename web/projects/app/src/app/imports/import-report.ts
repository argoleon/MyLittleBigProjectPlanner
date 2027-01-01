import { Component, computed, input } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';
import { ImportFinding, ImportReport, LocalNumberPipe } from 'ui';

import { isRefusal, lossKey } from './imports';

/**
 * The report of an import: what the dry run foresees, or what was created
 * once it is `done`; the tickets left out, and what the others lose.
 */
@Component({
  selector: 'app-import-report',
  imports: [LocalNumberPipe, TranslocoPipe],
  template: `
    @let tense = done() ? 'done' : 'foreseen';
    <dl class="counts">
      <div class="count">
        <dt>{{ 'imports.report.' + tense + '.created' | transloco }}</dt>
        <dd>{{ report().created | localNumber }}</dd>
      </div>
      <div class="count">
        <dt>{{ 'imports.report.' + tense + '.skipped' | transloco }}</dt>
        <dd>{{ report().skipped | localNumber }}</dd>
      </div>
      <div class="count">
        <dt>{{ 'imports.report.' + tense + '.linked' | transloco }}</dt>
        <dd>{{ report().linked | localNumber }}</dd>
      </div>
      <div class="count">
        <dt>{{ 'imports.report.' + tense + '.comments' | transloco }}</dt>
        <dd>{{ report().comments | localNumber }}</dd>
      </div>
      <div class="count">
        <dt>{{ 'imports.report.' + tense + '.timeEntries' | transloco }}</dt>
        <dd>{{ report().timeEntries | localNumber }}</dd>
      </div>
      <div class="count">
        <dt>{{ 'imports.report.' + tense + '.files' | transloco }}</dt>
        <dd>{{ report().files | localNumber }}</dd>
      </div>
    </dl>
    @if (report().newFields.length > 0) {
      <p class="fields">{{ 'imports.report.' + tense + '.newFields' | transloco: { names: report().newFields.join(', ') } }}</p>
    }
    @for (part of parts(); track part.id) {
      <section class="part" [attr.aria-labelledby]="'import-' + part.id">
        <h3 class="part-title" [id]="'import-' + part.id">{{ 'imports.report.' + part.id | transloco }}</h3>
        <ul class="findings">
          @for (finding of part.findings; track finding.loss + finding.about) {
            <li class="finding">
              <span>
                {{ keyOf(finding) | transloco }}
                @if (finding.about) {
                  <strong>{{ finding.about }}</strong>
                }
              </span>
              <span class="secondary">{{
                'imports.report.tickets' | transloco: { n: finding.count, examples: finding.examples.join(', ') }
              }}</span>
            </li>
          }
        </ul>
      </section>
    } @empty {
      <p class="fields">{{ 'imports.report.nothingLost' | transloco }}</p>
    }
  `,
  styleUrl: './import-report.scss',
})
export class ImportReportView {
  readonly report = input.required<ImportReport>();
  readonly done = input(false);

  /** The tickets left out first, then what is lost; neither when empty. */
  protected readonly parts = computed(() => {
    const { findings } = this.report();
    return [
      { id: 'refused', findings: findings.filter(isRefusal) },
      { id: 'lost', findings: findings.filter((f) => !isRefusal(f)) },
    ].filter((part) => part.findings.length > 0);
  });

  protected keyOf(finding: ImportFinding): string {
    return lossKey(finding.loss);
  }
}
