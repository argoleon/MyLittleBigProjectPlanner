import { ResourceRef, inject } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { Realtime, RealtimeEvent } from 'ui';
import { Subject, asyncScheduler, filter, throttleTime } from 'rxjs';

/** Shortest time between two reads of the workload while it keeps changing. */
export const WORKLOAD_REFRESH_MS = 2000;

/** The first and last days a view shows. */
export interface ShownDays {
  readonly from: string;
  readonly to: string;
}

/** What is read again: a resource. */
export type Refreshed = Pick<ResourceRef<unknown>, 'status' | 'reload'>;

/**
 * Whether `event` tells of load or capacity that changed within the days
 * `shown`, or that signals were missed.
 */
export function changesWorkload(event: RealtimeEvent, shown: ShownDays): boolean {
  return event.type === 'resync' || (event.type === 'workload' && event.from <= shown.to && event.until >= shown.from);
}

/**
 * Keeps `resources` in step with the workload of the days `shown`
 * (L18-US02): read again when it changes, at once then at most once per
 * `WORKLOAD_REFRESH_MS` for as long as the changes last. What they hold
 * stays shown meanwhile. Returns how to ask for a read, for other reasons,
 * under the same limit. Call it in an injection context.
 */
export function followWorkload(shown: () => ShownDays, resources: () => readonly Refreshed[]): () => void {
  const asked = new Subject<void>();
  asked
    .pipe(throttleTime(WORKLOAD_REFRESH_MS, asyncScheduler, { leading: true, trailing: true }), takeUntilDestroyed())
    .subscribe(() => {
      // One read for the first time may have started before the change: it is read once more.
      const missed = resources().filter((r) => !r.reload() && r.status() === 'loading');
      if (missed.length > 0) setTimeout(() => asked.next());
    });
  inject(Realtime)
    .events.pipe(
      filter((event) => changesWorkload(event, shown())),
      takeUntilDestroyed(),
    )
    .subscribe(() => asked.next());
  return () => asked.next();
}
