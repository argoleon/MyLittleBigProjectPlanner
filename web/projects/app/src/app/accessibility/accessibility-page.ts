import { Component } from '@angular/core';
import { AccessibilityStatement, AuthLayout } from 'ui';

/**
 * The accessibility statement (L17-US04), linked from every page; open to
 * anyone, signed in or not.
 */
@Component({
  selector: 'app-accessibility-page',
  imports: [AccessibilityStatement, AuthLayout],
  template: `
    <ui-auth-layout [wide]="true">
      <ui-accessibility-statement />
    </ui-auth-layout>
  `,
})
export class AccessibilityPage {}
