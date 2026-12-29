import { Component } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';

/**
 * Where the source code of the running version is published. The AGPL-3.0
 * (section 13) requires a modified version used over a network to offer its
 * own source code: whoever deploys one changes this address to theirs.
 */
export const PROJECT_SOURCE_URL = 'https://github.com/argoleon/MyLittleBigProjectPlanner';

/** The link to the source code, in the footer of every page. */
@Component({
  selector: 'ui-source-link',
  imports: [TranslocoPipe],
  styleUrl: './source-link.scss',
  template: `<a class="source" [href]="url">{{ 'sourceCode.link' | transloco }}</a>`,
})
export class SourceLink {
  protected readonly url = PROJECT_SOURCE_URL;
}
