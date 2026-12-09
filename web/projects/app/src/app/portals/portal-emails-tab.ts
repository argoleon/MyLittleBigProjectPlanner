import { Component, inject, resource } from '@angular/core';
import { MatExpansionModule } from '@angular/material/expansion';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { TranslocoPipe } from '@jsverse/transloco';
import { Api, ErrorState, listPortalEmailTemplates } from 'ui';

import { PortalEmailPanel } from './portal-email-panel';
import { PortalContext } from './portal-settings-page';

/**
 * "Emails" tab of a portal's settings (L13-US06): the emails requesters
 * receive, the acknowledgment of a request, a change of its public status
 * and a public comment of the team, one panel each, with the default
 * template until the portal writes its own.
 */
@Component({
  selector: 'app-portal-emails-tab',
  imports: [ErrorState, MatExpansionModule, MatProgressBarModule, PortalEmailPanel, TranslocoPipe],
  styleUrl: './portal-emails-tab.scss',
  template: `
    @if (context.portal(); as portal) {
      <p class="intro">{{ 'portals.emails.intro' | transloco }}</p>
      @if (templates.isLoading() && !templates.hasValue()) {
        <mat-progress-bar mode="indeterminate" [attr.aria-label]="'state.loading' | transloco" />
      } @else if (templates.error()) {
        <ui-error-state [error]="templates.error()" [headingLevel]="2" (retry)="templates.reload()" />
      } @else if (templates.hasValue()) {
        <mat-accordion multi class="emails">
          @for (template of templates.value().items; track template.notice) {
            <mat-expansion-panel [attr.data-notice]="template.notice">
              <mat-expansion-panel-header>
                <mat-panel-title>{{ 'portals.emails.notice.' + template.notice + '.title' | transloco }}</mat-panel-title>
                <mat-panel-description>
                  <span class="description">{{ 'portals.emails.notice.' + template.notice + '.hint' | transloco }}</span>
                  <span class="state" [class.customized]="template.customized">
                    {{ (template.customized ? 'portals.emails.customized' : 'portals.emails.default') | transloco }}
                  </span>
                </mat-panel-description>
              </mat-expansion-panel-header>
              <ng-template matExpansionPanelContent>
                <app-portal-email-panel [portalId]="portal.id" [template]="template" (changed)="templates.reload()" />
              </ng-template>
            </mat-expansion-panel>
          }
        </mat-accordion>
      }
    }
  `,
})
export class PortalEmailsTab {
  private readonly api = inject(Api);
  protected readonly context = inject(PortalContext);

  protected readonly templates = resource({
    params: () => this.context.portal()?.id,
    loader: ({ params: id }) => this.api.invoke(listPortalEmailTemplates, { id }),
  });
}
