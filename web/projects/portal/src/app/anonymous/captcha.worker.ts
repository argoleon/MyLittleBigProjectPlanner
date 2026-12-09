/// <reference lib="webworker" />

import { search } from './proof-of-work';

/** Nonces tried between two looks at the clock. */
const CHUNK = 50_000;

/** Solves one challenge (`{ salt, difficulty }`) and answers `{ nonce }`. */
addEventListener('message', ({ data }: MessageEvent<{ salt: string; difficulty: number }>) => {
  for (let from = 0; from < Number.MAX_SAFE_INTEGER; from += CHUNK) {
    const nonce = search(data.salt, data.difficulty, from, CHUNK);
    if (nonce !== null) {
      postMessage({ nonce });
      return;
    }
  }
});
