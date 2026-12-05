import { Component } from '@angular/core';
import { MatButtonModule } from '@angular/material/button';
import { MatDialogModule } from '@angular/material/dialog';
import { TranslocoPipe } from '@jsverse/transloco';

/** The shortcuts listed, each its keys and what it does (translated under the Gantt's keyboard section). */
export const GANTT_SHORTCUTS = ['rows', 'pages', 'ends', 'move', 'end', 'save', 'cancel', 'dependencies', 'open', 'help'] as const;

/** The Gantt's keyboard shortcuts (L12-US05), documented where they are used. */
@Component({
  selector: 'app-gantt-shortcuts-dialog',
  imports: [MatButtonModule, MatDialogModule, TranslocoPipe],
  templateUrl: './shortcuts-dialog.html',
  styleUrl: './shortcuts-dialog.scss',
})
export class GanttShortcutsDialog {
  protected readonly shortcuts = GANTT_SHORTCUTS;
}
