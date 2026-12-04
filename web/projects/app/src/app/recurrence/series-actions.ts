import { MatDialog } from '@angular/material/dialog';
import { firstValueFrom } from 'rxjs';
import { Api, RecurringSeries, deleteRecurringSeries, todayIn } from 'ui';

import { openSeriesDialog } from './series-dialog';
import { ScopeChoice, chooseScope } from './series-scope-dialog';

/**
 * Changes `series` (L11-US04): its dialog filled with it, then the
 * occurrences the change applies to (`occurrenceDate`: opened from that
 * occurrence's ticket). The series as it then is (the new one of a split),
 * or none when cancelled.
 */
export function changeSeries(dialog: MatDialog, series: RecurringSeries, occurrenceDate?: string): Promise<RecurringSeries | undefined> {
  return firstValueFrom(
    openSeriesDialog(dialog, {
      projectId: series.project.id,
      projectKey: series.project.key,
      projectName: series.project.name,
      series,
      occurrenceDate,
    }),
  );
}

/**
 * Deletes occurrences of `series` (L11-US04): this one (`occurrenceDate`,
 * from its ticket), the following ones from a day, or all. The choice
 * made, or none when cancelled; a refusal is thrown.
 */
export async function deleteSeries(
  api: Api,
  dialog: MatDialog,
  series: RecurringSeries,
  occurrenceDate?: string,
): Promise<ScopeChoice | undefined> {
  const choice = await firstValueFrom(chooseScope(dialog, { action: 'delete', occurrenceDate, today: todayIn(series.timeZone) }));
  if (!choice) return undefined;
  await api.invoke(deleteRecurringSeries, {
    id: series.id,
    scope: choice.scope,
    occurrenceDate: choice.occurrenceDate,
    'If-Match': `"${series.version}"`,
  });
  return choice;
}
