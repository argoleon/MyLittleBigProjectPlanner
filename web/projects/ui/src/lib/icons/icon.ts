import { Pipe, PipeTransform } from '@angular/core';

import { ICON_NAMES } from './icon-names';

/** What stands for an icon the self-hosted font does not hold. */
export const FALLBACK_ICON = 'help';

/**
 * `name` when the self-hosted icon font holds it, else FALLBACK_ICON. The
 * font holds the icons the code uses (#474), but an icon chosen through the
 * API (an issue type's, a request type's) may name any Material Symbol:
 * without this, its name would show as text.
 */
export function iconOrFallback(name: string | null | undefined, names: ReadonlySet<string> = ICON_NAMES): string {
  return name && names.has(name) ? name : FALLBACK_ICON;
}

/** `{{ type.icon | uiIcon }}`: see iconOrFallback. */
@Pipe({ name: 'uiIcon' })
export class IconPipe implements PipeTransform {
  transform(name: string | null | undefined): string {
    return iconOrFallback(name);
  }
}
