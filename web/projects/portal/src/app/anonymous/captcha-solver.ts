import { Injectable } from '@angular/core';
import { CaptchaChallenge } from 'ui';

import { search } from './proof-of-work';

/** Nonces tried by the page between two pauses, when no worker is at hand. */
const PAGE_CHUNK = 5_000;

/**
 * Solves the portal's captcha (L13-US05) in a Web Worker, so the page stays
 * responsive for the second or so it takes; in the page itself, in short
 * slices, where workers are not available (tests, old browsers).
 */
@Injectable({ providedIn: 'root' })
export class CaptchaSolver {
  /** The nonce solving `challenge`, as the API expects it. */
  solve(challenge: CaptchaChallenge): Promise<string> {
    if (challenge.algorithm !== 'SHA-256')
      return Promise.reject(new Error(`Unknown captcha algorithm ${challenge.algorithm}`));
    if (typeof Worker === 'undefined') return solveInPage(challenge);
    return new Promise((resolve, reject) => {
      const worker = new Worker(new URL('./captcha.worker', import.meta.url), { type: 'module' });
      worker.onmessage = ({ data }: MessageEvent<{ nonce: number }>) => {
        worker.terminate();
        resolve(String(data.nonce));
      };
      worker.onerror = (event) => {
        event.preventDefault();
        worker.terminate();
        solveInPage(challenge).then(resolve, reject);
      };
      worker.postMessage({ salt: challenge.salt, difficulty: challenge.difficulty });
    });
  }
}

async function solveInPage(challenge: CaptchaChallenge): Promise<string> {
  for (let from = 0; from < Number.MAX_SAFE_INTEGER; from += PAGE_CHUNK) {
    const nonce = search(challenge.salt, challenge.difficulty, from, PAGE_CHUNK);
    if (nonce !== null) return String(nonce);
    await new Promise((resolve) => setTimeout(resolve));
  }
  throw new Error('Captcha not solved');
}
