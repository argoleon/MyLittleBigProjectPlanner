/**
 * Reads again until nothing changed meanwhile. A resource ignores
 * `reload()` while it is loading: a read sent before a change would
 * otherwise be the last one, and show again what the change replaced.
 */
export class LatestRead {
  private changes = 0;

  /** Something changed: the answers of the reads under way are out of date. */
  changed(): void {
    this.changes += 1;
  }

  /** The answer of the first `read` nothing changed during. */
  async run<T>(read: () => Promise<T>, abort: AbortSignal): Promise<T> {
    for (;;) {
      const before = this.changes;
      try {
        const answer = await read();
        if (before === this.changes || abort.aborted) return answer;
      } catch (error) {
        if (before === this.changes || abort.aborted) throw error;
      }
    }
  }
}
