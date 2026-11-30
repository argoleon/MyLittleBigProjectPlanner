import { StatusCategory, Version } from 'ui';

/**
 * How a version reads in the list (mockup 18): released, in progress (not
 * released, some ticket started or done), planned (nothing started) or
 * archived.
 */
export type VersionPhase = 'released' | 'in_progress' | 'planned' | 'archived';

export function versionPhase(version: Version): VersionPhase {
  switch (version.status) {
    case 'released':
      return 'released';
    case 'archived':
      return 'archived';
    default:
      return version.progress.inProgress + version.progress.done > 0 ? 'in_progress' : 'planned';
  }
}

/** The color of a phase, as a status category. */
export function phaseCategory(phase: VersionPhase): StatusCategory {
  switch (phase) {
    case 'released':
      return 'done';
    case 'in_progress':
      return 'progress';
    default:
      return 'todo';
  }
}

/** The share of a version's tickets done, from 0 to 100. */
export function donePercent(version: Version): number {
  const { done, total } = version.progress;
  return total === 0 ? 0 : Math.round((done * 100) / total);
}

/** The open tickets of a version: not done. */
export function openTickets(version: Version): number {
  return version.progress.todo + version.progress.inProgress;
}

/** Where the open tickets of `version` may go when it is released: the other unreleased versions. */
export function releaseTargets(version: Version, all: readonly Version[]): Version[] {
  return all.filter((v) => v.id !== version.id && v.status === 'unreleased');
}
