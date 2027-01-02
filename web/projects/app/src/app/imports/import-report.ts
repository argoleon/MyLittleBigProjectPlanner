import { Component, computed, input } from '@angular/core';
import { RouterLink } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import { ImportConflictRule, ImportFinding, ImportReport, LocalNumberPipe } from 'ui';

import { isRefusal, lossKey } from './imports';

/**
 * The report of an import: what the dry run foresees, or what was created
 * once it is `done`; the tickets left out, and what the others lose. For an
 * import run again, those updated and those changed on both sides too.
 */
@Component({
  selector: 'app-import-report',
  imports: [LocalNumberPipe, RouterLink, TranslocoPipe],
  templateUrl: './import-report.html',
  styleUrl: './import-report.scss',
})
export class ImportReportView {
  readonly report = input.required<ImportReport>();
  readonly done = input(false);
  /** What becomes of the tickets changed on both sides; none for a first import. */
  readonly rule = input<ImportConflictRule | null>(null);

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
