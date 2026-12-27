import { Component } from '@angular/core';
import { AccessibilityStatement } from 'ui';

/**
 * The accessibility statement (L17-US04), linked from every page of the
 * portal; open to anyone, like signing in.
 */
@Component({
  selector: 'portal-accessibility-page',
  imports: [AccessibilityStatement],
  styleUrl: './accessibility-page.scss',
  template: `<ui-accessibility-statement />`,
})
export class AccessibilityPage {}
