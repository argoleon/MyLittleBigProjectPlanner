import { Component } from '@angular/core';
import { TranslocoPipe } from '@jsverse/transloco';

/** Where defects of the software are reported. */
export const PROJECT_ISSUES_URL = 'https://github.com/argoleon/MyLittleBigProjectPlanner/issues';
/** The online form of the Défenseur des droits (French remedies). */
export const DEFENSEUR_DES_DROITS_URL = 'https://formulaire.defenseurdesdroits.fr/';

/**
 * The accessibility statement (RGAA 4.1.2, L17-US04), the same in the
 * application and in the portals; its audit is in docs/<lang>/accessibility-audit.md.
 * A page of its own, whose main heading it holds.
 */
@Component({
  selector: 'ui-accessibility-statement',
  imports: [TranslocoPipe],
  styleUrl: './accessibility-statement.scss',
  templateUrl: './accessibility-statement.html',
})
export class AccessibilityStatement {
  protected readonly issues = PROJECT_ISSUES_URL;
  protected readonly remedies = DEFENSEUR_DES_DROITS_URL;
}
