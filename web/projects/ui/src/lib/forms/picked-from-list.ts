import { MatSelectChange } from '@angular/material/select';

/**
 * Whether `change` was chosen in the open list of its select. Closed, a
 * select changes its value with the arrow keys or by typing: one whose
 * change acts at once (leaves the page, saves, switches the language)
 * would act on every key (RGAA 7.4, WCAG 3.2.2). Then its value goes back
 * to `current` and its list opens, to choose there.
 *
 * ```html
 * <mat-select [value]="id()" (selectionChange)="open($event)">
 * ```
 * ```ts
 * open(change: MatSelectChange<string>) {
 *   if (pickedFromList(change, this.id())) void this.router.navigate([change.value]);
 * }
 * ```
 */
export function pickedFromList<T>(change: MatSelectChange<T>, current: T): boolean {
  if (change.source.panelOpen) return true;
  change.source.value = current;
  // Once the select is done with this selection: opened now, it would
  // close the list right away, as after a choice in it.
  void Promise.resolve().then(() => change.source.open());
  return false;
}
