import { AbstractControl } from '@angular/forms';

/**
 * Keeps the two ends of a `mat-date-range-input` checked against each
 * other. Material checks the start against the end (and the end against
 * the start) only when that end changes: a start typed after the end shown
 * stays invalid once the end is typed after it, and the form cannot be
 * sent. Each end changing checks the other again, once Material has taken
 * the new value into its range (hence the microtask: the control hears of
 * the value before the range does).
 *
 * The subscriptions live as long as the controls, which belong to the
 * form that calls this.
 */
export function linkDateRange(start: AbstractControl, end: AbstractControl): void {
  // Without events: the other end's check must not check this one again.
  const recheck = (other: AbstractControl) => () => queueMicrotask(() => other.updateValueAndValidity({ emitEvent: false }));
  start.valueChanges.subscribe(recheck(end));
  end.valueChanges.subscribe(recheck(start));
}
