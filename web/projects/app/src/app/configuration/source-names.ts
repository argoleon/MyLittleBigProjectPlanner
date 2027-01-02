import { Injectable, inject, signal } from '@angular/core';
import { Api, ExternalValue, listExternalSourceValues } from 'ui';

/**
 * The names of values of external sources (P02-US05), read when they are
 * first asked for: a configuration holds their identifiers only. All those
 * asked for together are read in one request per source.
 */
@Injectable({ providedIn: 'root' })
export class SourceNames {
  private readonly api = inject(Api);
  /** By identifier; null: gone for good. */
  private readonly values = signal<ReadonlyMap<string, ExternalValue | null>>(new Map());
  private readonly asked = new Set<string>();
  private readonly waiting = new Map<string, Set<string>>();

  /** The name of the value `id`: null until it is read, empty if it is gone for good. */
  nameOf(sourceId: string, id: string): string | null {
    const value = this.valueOf(sourceId, id);
    return value === undefined ? null : (value?.label ?? '');
  }

  /** The value `id`: undefined until it is read, null if it is gone for good. */
  valueOf(sourceId: string, id: string): ExternalValue | null | undefined {
    const value = this.values().get(id);
    if (value === undefined && !this.asked.has(id)) {
      this.asked.add(id);
      if (this.waiting.size === 0) queueMicrotask(() => void this.read());
      const ids = this.waiting.get(sourceId) ?? new Set<string>();
      this.waiting.set(sourceId, ids.add(id));
    }
    return value;
  }

  /** Keeps what a search found: no need to read it again. */
  remember(found: readonly ExternalValue[]): void {
    this.values.update((values) => new Map([...values, ...found.map((v) => [v.id, v] as const)]));
  }

  private async read(): Promise<void> {
    const waiting = [...this.waiting];
    this.waiting.clear();
    await Promise.all(
      waiting.map(async ([id, ids]) => {
        try {
          const found = await this.api.invoke(listExternalSourceValues, { id, ids: [...ids].join(',') });
          this.values.update((values) => new Map([...values, ...[...ids].map((v) => [v, found.find((f) => f.id === v) ?? null] as const)]));
        } catch {
          // Read again the next time it is asked for.
          for (const value of ids) this.asked.delete(value);
        }
      }),
    );
  }
}
