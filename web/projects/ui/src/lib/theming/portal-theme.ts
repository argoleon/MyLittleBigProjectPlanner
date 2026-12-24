/**
 * Runtime Material 3 theming for portals.
 *
 * Each portal has its own brand color. The full M3 color scheme (light and
 * dark) is derived from it with @material/material-color-utilities
 * (Apache-2.0) and applied as --mat-sys-* overrides on the portal's root
 * element, so every Angular Material component and every --app-* token
 * follows the portal brand without any extra stylesheet.
 *
 * The portal's shell applies it to the document's root element, so that
 * overlays (menus, dialogs) follow the brand too; the Appearance tab of the
 * portal's settings applies it to its preview. Import it from
 * `ui/portal-theme`, an entry point of its own: the color library then
 * loads only where a brand color is shown.
 *
 * The values come from the M3 dynamic scheme and can differ by a shade from
 * the static values emitted by mat.theme() for the same color (mostly in dark
 * mode). Portals only ever use this helper, so they stay consistent.
 */
import {
  argbFromHex,
  DynamicScheme,
  hexFromArgb,
  Hct,
  SchemeTonalSpot,
} from '@material/material-color-utilities';

import { ROLES, Role, toCssName } from './material-roles';

/** Returns the --mat-sys-* declarations for a brand color, as light-dark() pairs. */
export function portalThemeVariables(brandHex: string): Record<string, string> {
  const source = Hct.fromInt(argbFromHex(brandHex));
  const light: DynamicScheme = new SchemeTonalSpot(source, false, 0);
  const dark: DynamicScheme = new SchemeTonalSpot(source, true, 0);
  const vars: Record<string, string> = {};
  for (const role of ROLES) {
    const l = (light as unknown as Record<Role, number>)[role];
    const d = (dark as unknown as Record<Role, number>)[role];
    vars[toCssName(role)] = `light-dark(${hexFromArgb(l)}, ${hexFromArgb(d)})`;
  }
  return vars;
}

/** Applies a portal brand color to an element and its descendants. */
export function applyPortalTheme(element: HTMLElement, brandHex: string): void {
  for (const [name, value] of Object.entries(portalThemeVariables(brandHex))) {
    element.style.setProperty(name, value);
  }
}

/** Removes what {@link applyPortalTheme} set: the product's theme again. */
export function clearPortalTheme(element: HTMLElement): void {
  for (const role of ROLES) {
    element.style.removeProperty(toCssName(role));
  }
}
