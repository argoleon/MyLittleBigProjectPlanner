import { Component, computed, inject, resource, signal } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatIconModule } from '@angular/material/icon';
import { MatProgressBarModule } from '@angular/material/progress-bar';
import { ActivatedRoute } from '@angular/router';
import { TranslocoPipe } from '@jsverse/transloco';
import {
  Api,
  ApiScope,
  AuthLayout,
  AuthService,
  ErrorState,
  LEAVE_APPLICATION,
  decideOAuthAuthorization,
  errorTranslationKey,
  getOAuthAuthorization,
  isApiProblem,
} from 'ui';

/** The parameters of an authorization request the page passes on. */
const PARAMETERS = [
  'client_id',
  'redirect_uri',
  'response_type',
  'scope',
  'state',
  'code_challenge',
  'code_challenge_method',
  'resource',
] as const;
type Parameter = (typeof PARAMETERS)[number];

/** Material Symbols icon of each scope family. */
const FAMILY_ICONS: Record<string, string> = {
  tickets: 'confirmation_number',
  projects: 'account_tree',
  workload: 'groups',
  time: 'schedule',
  dashboards: 'dashboard',
  notifications: 'notifications',
  admin: 'admin_panel_settings',
};

/** The icon of `scope`. */
export function scopeIcon(scope: ApiScope): string {
  return FAMILY_ICONS[scope.split(':')[0]] ?? 'key';
}

/**
 * OAuth consent (mockup 08, L15-US03): the authorization endpoint of the
 * organization. An application, an MCP client among them, asks to act on
 * behalf of the signed-in member in this organization only, with the scopes
 * shown; the member authorizes or refuses, and the browser goes back to the
 * application with a code or `access_denied`. A request the API cannot send
 * back (unknown application, unregistered address) is shown as an error.
 */
@Component({
  selector: 'app-authorize-page',
  imports: [AuthLayout, ErrorState, MatButtonModule, MatIconModule, MatProgressBarModule, TranslocoPipe],
  templateUrl: './authorize-page.html',
  styleUrl: './authorize-page.scss',
})
export class AuthorizePage {
  private readonly api = inject(Api);
  private readonly leave = inject(LEAVE_APPLICATION);
  private readonly auth = inject(AuthService);

  /** The request as the application sent it. */
  private readonly request: Partial<Record<Parameter, string>> = (() => {
    const query = inject(ActivatedRoute).snapshot.queryParamMap;
    const request: Partial<Record<Parameter, string>> = {};
    for (const name of PARAMETERS) {
      const value = query.get(name);
      if (value !== null) request[name] = value;
    }
    return request;
  })();

  protected readonly authorization = resource({
    loader: async () => {
      const found = await this.api.invoke(getOAuthAuthorization, this.request);
      // Refused at once (no PKCE, unknown scope…): back to the application,
      // unless it registered itself. Anyone may do so: the member is told
      // where they would go, and goes there only if they choose to.
      if (found.redirectTo && !found.client?.dynamic) this.leave(found.redirectTo);
      return found;
    },
  });

  protected readonly memberName = computed(() => this.auth.session()?.account.displayName ?? '');
  protected readonly deciding = signal<'approve' | 'refuse' | null>(null);
  protected readonly errorKey = signal<string | null>(null);
  protected readonly scopeIcon = scopeIcon;

  /** Goes back to an application that registered itself, whose request was refused. */
  protected goBack(redirectTo: string): void {
    this.leave(redirectTo);
  }

  protected async decide(approve: boolean): Promise<void> {
    this.deciding.set(approve ? 'approve' : 'refuse');
    this.errorKey.set(null);
    try {
      const answer = await this.api.invoke(decideOAuthAuthorization, { body: { request: this.request, approve } });
      this.leave(answer.redirectTo);
    } catch (error) {
      this.errorKey.set(isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown'));
      this.deciding.set(null);
    }
  }
}
