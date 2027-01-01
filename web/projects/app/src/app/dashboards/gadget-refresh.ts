import { Signal, inject, signal } from '@angular/core';
import { takeUntilDestroyed } from '@angular/core/rxjs-interop';
import { Realtime } from 'ui';
import { debounceTime, filter } from 'rxjs';

/** Quiet time after a burst of ticket changes before the gadgets read them again. */
export const REFRESH_DELAY_MS = 2000;

/**
 * Bumped once a burst of ticket changes has ended: the gadgets of a page
 * read them again. Call it in an injection context.
 */
export function gadgetRefresh(): Signal<number> {
  const refresh = signal(0);
  inject(Realtime)
    .events.pipe(
      filter((event) => event.type === 'issue' || event.type === 'resync'),
      debounceTime(REFRESH_DELAY_MS),
      takeUntilDestroyed(),
    )
    .subscribe(() => refresh.update((n) => n + 1));
  return refresh.asReadonly();
}
