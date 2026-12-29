import { LatestRead } from './latest-read';

describe('the latest read', () => {
  const live = new AbortController().signal;

  it('reads once when nothing changes', async () => {
    const latest = new LatestRead();
    const read = vi.fn(async () => 'first');
    expect(await latest.run(read, live)).toBe('first');
    expect(read).toHaveBeenCalledTimes(1);
  });

  it('reads again when something changed during the read, answered or failed', async () => {
    const latest = new LatestRead();
    let reads = 0;
    const read = async () => {
      reads += 1;
      if (reads < 3) latest.changed();
      if (reads === 1) throw new Error('out of date too');
      return reads;
    };
    expect(await latest.run(read, live)).toBe(3);
  });

  it('reports a failure nothing changed during, and stops once aborted', async () => {
    const latest = new LatestRead();
    await expect(latest.run(() => Promise.reject(new Error('down')), live)).rejects.toThrow('down');
    const abort = new AbortController();
    const read = vi.fn(async () => {
      latest.changed();
      abort.abort();
      return 'last';
    });
    expect(await latest.run(read, abort.signal)).toBe('last');
    expect(read).toHaveBeenCalledTimes(1);
  });
});
