import { Component, inject } from '@angular/core';
import { RouterOutlet } from '@angular/router';

import { AppThemes } from './themes/app-themes';

/** Root of the internal application; its pages are listed in app.routes.ts. */
@Component({
  selector: 'app-root',
  imports: [RouterOutlet],
  template: `<router-outlet />`,
})
export class App {
  constructor() {
    // The last theme shown applies from the first page, signing in included.
    inject(AppThemes);
  }
}
