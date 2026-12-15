import { Injectable, inject, signal } from '@angular/core';
import { Api, countMyUnreadNotifications } from 'ui';

/**
 * The shortest time between two readings of the count: a burst of signals
 * (a recurring series creating many tickets, a bulk action) reads it a few
 * times, not once per notification, and stays within the API's rate limits.
 */
export const UNREAD_MIN_INTERVAL_MS = 1_000;

/**
 * How many notifications the member has not read, in all their
 * organizations (L05-US07): read by the bell, updated by the notifications
 * page when it marks some read.
 */
@Injectable({ providedIn: 'root' })
export class NotificationCenter {
  private readonly api = inject(Api);
  private readonly unreadSignal = signal(0);
  /** The reading asked for and not started yet, shared by every caller. */
  private next: Promise<void> | null = null;
  private lastStart = Number.NEGATIVE_INFINITY;

  readonly unread = this.unreadSignal.asReadonly();

  /**
   * Reads the count again, at once or as soon as {@link UNREAD_MIN_INTERVAL_MS}
   * has passed since the last reading started; calls meanwhile share that
   * reading, which starts after them and so sees what they were told of.
   * Keeps the last count if the API cannot answer.
   */
  refresh(): Promise<void> {
    if (this.next) return this.next;
    const wait = Math.max(0, this.lastStart + UNREAD_MIN_INTERVAL_MS - Date.now());
    this.next = new Promise<void>((resolve) => setTimeout(resolve, wait)).then(() => {
      this.next = null;
      this.lastStart = Date.now();
      return this.read();
    });
    return this.next;
  }

  /** Takes the count the API just gave. */
  update(total: number): void {
    this.unreadSignal.set(total);
  }

  private async read(): Promise<void> {
    try {
      this.unreadSignal.set((await this.api.invoke(countMyUnreadNotifications)).total);
    } catch {
      // The bell keeps its count; the page says what went wrong.
    }
  }
}
