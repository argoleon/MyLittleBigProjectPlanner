/**
 * Tests of versions and releases (L09-US06): how a version reads (unit);
 * the versions card with the API mocked at the HTTP level and the real
 * translations (integration): the list with status, date and progress,
 * creating a version, releasing one with its open tickets moved, archiving
 * and deleting, the release notes by type in the language chosen and
 * copied as Markdown, a reader without actions; the ticket's fix versions
 * dialog; failures and accessibility.
 */
import { Clipboard } from '@angular/cdk/clipboard';
import { HttpTestingController, TestRequest, provideHttpClientTesting } from '@angular/common/http/testing';
import { TestBed } from '@angular/core/testing';
import { MatDialog, MatDialogRef } from '@angular/material/dialog';
import { provideRouter } from '@angular/router';
import { Issue, ReleaseNotes, Version, VersionList, provideApi, provideMaterialDefaults } from 'ui';
import { axeViolations, provideI18nTesting } from 'ui/testing';

import { FixVersionsDialog, selectableVersions } from '../issues/fix-versions-dialog';
import { donePercent, openTickets, phaseCategory, releaseTargets, versionPhase } from './version-model';
import { VersionsCard } from './versions-card';

function version(id: string, name: string, status: Version['status'], progress: [number, number, number], releaseDate: string | null = null): Version {
  const [todo, inProgress, done] = progress;
  return {
    id,
    projectId: 'p1',
    name,
    description: null,
    releaseDate,
    status,
    releasedAt: status === 'released' ? '2026-10-16T10:00:00Z' : null,
    progress: { todo, inProgress, done, total: todo + inProgress + done },
    version: 1,
  };
}

const V20 = version('v20', '2.0', 'released', [0, 0, 24], '2026-10-16');
const V21 = version('v21', '2.1', 'unreleased', [5, 4, 18], '2026-12-11');
const V22 = version('v22', '2.2', 'unreleased', [9, 0, 0]);
const OLD = version('v19', '1.9', 'archived', [0, 0, 3]);
const LIST: VersionList = { items: [V20, V21, V22], canManage: true };

describe('how a version reads', () => {
  it('is released, in progress, planned or archived, colored by category', () => {
    expect([V20, V21, V22, OLD].map(versionPhase)).toEqual(['released', 'in_progress', 'planned', 'archived']);
    expect(['released', 'in_progress', 'planned', 'archived'].map((p) => phaseCategory(p as never))).toEqual(['done', 'progress', 'todo', 'todo']);
  });

  it('counts its progress and open tickets, and offers the other unreleased versions as targets', () => {
    expect(donePercent(V21)).toBe(67);
    expect(donePercent(version('e', 'e', 'unreleased', [0, 0, 0]))).toBe(0);
    expect(openTickets(V21)).toBe(9);
    expect(releaseTargets(V21, [V20, V21, V22, OLD]).map((v) => v.id)).toEqual(['v22']);
  });

  it('lets a ticket take versions not archived, and archived ones it holds', () => {
    expect(selectableVersions([V20, V21, OLD], []).map((v) => v.id)).toEqual(['v20', 'v21']);
    expect(selectableVersions([V20, V21, OLD], ['v19']).map((v) => v.id)).toEqual(['v20', 'v21', 'v19']);
  });
});

describe('VersionsCard', () => {
  async function open(list: VersionList | null = LIST) {
    TestBed.configureTestingModule({
      providers: [provideRouter([]), provideApi(), provideHttpClientTesting(), provideI18nTesting(), provideMaterialDefaults()],
    });
    const http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(VersionsCard);
    fixture.componentRef.setInput('projectId', 'p1');
    const settle = async () => {
      for (let i = 0; i < 3; i++) {
        await new Promise((resolve) => setTimeout(resolve, 20));
        TestBed.tick();
      }
    };
    const reply = async (match: (url: string, method: string) => boolean, body: object | null, status = 200): Promise<TestRequest> => {
      let request: TestRequest | undefined;
      for (let i = 0; i < 50 && !request; i++) {
        [request] = http.match((r) => match(r.urlWithParams, r.method));
        if (!request) await new Promise((resolve) => setTimeout(resolve, 20));
      }
      if (!request) throw new Error(`no matching request among ${http.match(() => true).map((r) => r.request.urlWithParams).join(', ') || 'none'}`);
      request.flush(body, { status, statusText: status < 400 ? 'OK' : 'Error', headers: status >= 400 ? { 'content-type': 'application/problem+json' } : {} });
      await settle();
      return request;
    };
    await settle();
    const listed = (url: string, method: string) => method === 'GET' && url === '/api/v1/nodes/p1/versions?archived=false';
    if (list) await reply(listed, list);
    else await reply(listed, { code: 'internal', status: 500, title: 'Internal' }, 500);
    const host = fixture.nativeElement as HTMLElement;
    const text = (element: Element | null | undefined) => element?.textContent?.replace(/\s+/g, ' ').trim();
    const click = async (element: Element | null | undefined) => {
      if (!element) throw new Error('nothing to click');
      (element as HTMLElement).click();
      await settle();
    };
    return { http, host, reply, settle, text, click, listed };
  }

  afterEach(async () => {
    TestBed.inject(MatDialog).closeAll();
    await new Promise((resolve) => setTimeout(resolve, 50));
    TestBed.inject(HttpTestingController).verify({ ignoreCancelled: true });
  });

  it('lists the versions with their status, date and progress', async () => {
    const { host, text } = await open();
    const rows = Array.from(host.querySelectorAll('tr[mat-row]')).map((r) => Array.from(r.querySelectorAll('td')).slice(0, 4).map((c) => text(c)));
    expect(rows).toEqual([
      ['2.0', 'Status: Released', 'Oct 16, 2026', '24 / 24 tickets'],
      ['2.1', 'Status: In progress', 'Planned for Dec 11, 2026', '18 / 27 tickets'],
      ['2.2', 'Status: Planned', '—', '0 / 9 tickets'],
    ]);
    expect(host.querySelector('mat-progress-bar[mode="determinate"]')?.getAttribute('aria-label')).toBe('Tickets done in 2.0');
    expect(host.querySelector('button.create')).not.toBeNull();
    expect(await axeViolations(host)).toEqual([]);
  });

  it('creates a version with its name and planned date', async () => {
    const { host, reply, click, listed } = await open();
    await click(host.querySelector('button.create'));
    const dialog = document.querySelector('mat-dialog-container')!;
    expect(dialog.querySelector('h2')?.textContent?.trim()).toBe('New version');
    const name = dialog.querySelector<HTMLInputElement>('input[formcontrolname="name"]')!;
    name.value = '2.3';
    name.dispatchEvent(new Event('input'));
    expect(await axeViolations(dialog as HTMLElement)).toEqual([]);
    await click(dialog.querySelector('button.save'));
    const created = await reply((url, method) => method === 'POST' && url === '/api/v1/nodes/p1/versions', version('v23', '2.3', 'unreleased', [0, 0, 0]));
    expect(created.request.body).toEqual({ name: '2.3', description: null, releaseDate: null });
    await reply(listed, LIST);
  });

  it('shows a name taken on its field', async () => {
    const { host, reply, click, text } = await open();
    await click(host.querySelector('button.create'));
    const dialog = document.querySelector('mat-dialog-container')!;
    const name = dialog.querySelector<HTMLInputElement>('input[formcontrolname="name"]')!;
    name.value = '2.1';
    name.dispatchEvent(new Event('input'));
    await click(dialog.querySelector('button.save'));
    await reply(
      (url, method) => method === 'POST' && url === '/api/v1/nodes/p1/versions',
      { code: 'version.name_taken', status: 409, title: 'Taken', errors: [{ field: 'name', code: 'taken' }] },
      409,
    );
    expect(text(dialog.querySelector('mat-error'))).toBe('This project already has a version with this name.');
  });

  it('releases a version, its open tickets moved to the next one', async () => {
    const { host, reply, click, text, listed } = await open();
    await click(host.querySelectorAll('button.more')[1]);
    await click(document.querySelector('button.release'));
    const dialog = document.querySelector('mat-dialog-container')!;
    expect(text(dialog.querySelector('h2'))).toBe('Release 2.1');
    expect(text(dialog.querySelector('.summary'))).toBe('18 tickets done, 9 open.');
    expect(text(dialog.querySelector('mat-select'))).toBe('2.2');
    expect(await axeViolations(dialog as HTMLElement)).toEqual([]);
    await click(dialog.querySelector('button.save'));
    const released = await reply((url, method) => method === 'POST' && url === '/api/v1/versions/v21/release', { ...V21, status: 'released' });
    expect(released.request.headers.get('If-Match')).toBe('"1"');
    expect(released.request.body.moveTo).toBe('v22');
    expect(released.request.body.releaseDate).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    await reply(listed, LIST);
  });

  it('releases a version leaving its open tickets in it', async () => {
    const { host, reply, click, listed } = await open();
    await click(host.querySelectorAll('button.more')[1]);
    await click(document.querySelector('button.release'));
    const dialog = document.querySelector('mat-dialog-container')!;
    await click(dialog.querySelectorAll('mat-radio-button input')[1]);
    await click(dialog.querySelector('button.save'));
    const released = await reply((url, method) => method === 'POST' && url === '/api/v1/versions/v21/release', { ...V21, status: 'released' });
    expect(released.request.body.moveTo).toBeUndefined();
    await reply(listed, LIST);
  });

  it('archives a version, deletes one once confirmed, and tells a refusal', async () => {
    const { host, reply, click, text, listed } = await open();
    await click(host.querySelectorAll('button.more')[2]);
    await click(document.querySelector('button.archive'));
    const archived = await reply((url, method) => method === 'PATCH' && url === '/api/v1/versions/v22', { ...V22, status: 'archived' });
    expect(archived.request.body).toEqual({ archived: true });
    await reply(listed, LIST);

    await click(host.querySelectorAll('button.more')[2]);
    await click(document.querySelector('button.delete'));
    const confirm = document.querySelector('ui-confirm-dialog')!;
    expect(text(confirm.querySelector('p'))).toBe('Its 9 tickets will no longer have it. This cannot be undone.');
    await click(confirm.querySelectorAll('button')[1]);
    await reply((url, method) => method === 'DELETE' && url === '/api/v1/versions/v22', null, 204);
    await reply(listed, LIST);

    await click(host.querySelectorAll('button.more')[0]);
    await click(document.querySelector('button.unrelease'));
    await reply((url, method) => method === 'POST' && url === '/api/v1/versions/v20/unrelease', { code: 'version.not_released', status: 409, title: 'No' }, 409);
    await reply(listed, LIST);
    expect(text(host.querySelector('.message.error'))).toBe('This version is not released.');
  });

  it('shows the release notes by type in the language chosen and copies them', async () => {
    const { host, reply, click, text } = await open();
    const copied: string[] = [];
    TestBed.inject(Clipboard).copy = (value: string) => {
      copied.push(value);
      return true;
    };
    await click(host.querySelectorAll('button.notes')[1]);
    const notes = (language: string, story: string): ReleaseNotes => ({
      version: V21,
      language,
      groups: [
        {
          type: { id: 't1', key: 'story', label: story, labelTranslations: {}, icon: 'bookmark', color: 'story', isSubtask: false, isMilestone: false, parentIds: [] },
          items: [{ id: 'i1', key: 'PLAT-142', summary: 'Sign in with Entra ID' }],
        },
      ],
      notDone: [{ id: 'i2', key: 'PLAT-160', summary: 'Passkeys' }],
      markdown: `# 2.1\n\n## ${story}\n\n- PLAT-142 Sign in with Entra ID\n`,
    });
    // The reader's language first: English in tests.
    await reply((url) => url === '/api/v1/versions/v21/release-notes?language=en', notes('en', 'Story'));
    const dialog = document.querySelector('mat-dialog-container')!;
    expect(text(dialog.querySelector('h2'))).toBe('Release notes · 2.1');
    expect(Array.from(dialog.querySelectorAll('.group-title')).map((h) => text(h))).toEqual(['Story', 'Not done (1)']);
    expect(text(dialog.querySelector('.notes-list li'))).toBe('Sign in with Entra ID (PLAT-142)');
    expect(await axeViolations(dialog as HTMLElement)).toEqual([]);
    await click(dialog.querySelectorAll('.language button')[0]);
    await reply((url) => url === '/api/v1/versions/v21/release-notes?language=fr', notes('fr', 'Récit'));
    expect(text(dialog.querySelector('.group-title'))).toBe('Récit');
    await click(dialog.querySelector('button.copy'));
    expect(copied).toEqual(['# 2.1\n\n## Récit\n\n- PLAT-142 Sign in with Entra ID\n']);
    expect(text(dialog.querySelector('.note[role="status"]'))).toBe('Copied to the clipboard.');
  });

  it('leaves a reader without actions, says when there is no version, and tells a failure', async () => {
    const { host } = await open({ items: [V21], canManage: false });
    expect(host.querySelector('button.create')).toBeNull();
    expect(host.querySelector('button.more')).toBeNull();
    expect(host.querySelector('button.notes')).not.toBeNull();
    TestBed.resetTestingModule();
    const empty = await open({ items: [], canManage: true });
    expect(empty.text(empty.host.querySelector('.empty'))).toBe('No version yet.');
    TestBed.resetTestingModule();
    const failed = await open(null);
    expect(failed.host.querySelector('ui-error-state')).not.toBeNull();
  });
});

describe('FixVersionsDialog', () => {
  const ISSUE = { key: 'PLAT-1', project: { id: 'p1', key: 'PLAT', name: 'Identity platform' }, fixVersions: [{ id: 'v19', name: '1.9', status: 'archived', releaseDate: null }] } as unknown as Issue;

  it('offers the project versions, archived ones held, and saves those chosen', async () => {
    const closed: unknown[] = [];
    TestBed.configureTestingModule({
      providers: [
        provideApi(),
        provideHttpClientTesting(),
        provideI18nTesting(),
        provideMaterialDefaults(),
        { provide: MatDialogRef, useValue: { close: (value: unknown) => closed.push(value) } },
        { provide: (await import('@angular/material/dialog')).MAT_DIALOG_DATA, useValue: { issue: ISSUE } },
      ],
    });
    const http = TestBed.inject(HttpTestingController);
    const fixture = TestBed.createComponent(FixVersionsDialog);
    const settle = async () => {
      for (let i = 0; i < 3; i++) {
        await new Promise((resolve) => setTimeout(resolve, 20));
        TestBed.tick();
      }
    };
    await settle();
    http.expectOne('/api/v1/nodes/p1/versions?archived=true').flush({ items: [V20, V21, OLD], canManage: false });
    await settle();
    const host = fixture.nativeElement as HTMLElement;
    const options = Array.from(host.querySelectorAll('mat-list-option'));
    expect(options.map((o) => o.textContent?.replace(/\s+/g, ' ').trim())).toEqual(['2.0 · Released', '2.1', '1.9 · Archived']);
    expect(options.map((o) => o.getAttribute('aria-selected'))).toEqual(['false', 'false', 'true']);
    expect(await axeViolations(host)).toEqual([]);
    (options[1] as HTMLElement).click();
    await settle();
    (host.querySelector('button.save') as HTMLElement).click();
    await settle();
    const saved = http.expectOne('/api/v1/issues/PLAT-1/fix-versions');
    expect(saved.request.method).toBe('PUT');
    expect([...saved.request.body.versionIds].sort()).toEqual(['v19', 'v21']);
    saved.flush({ items: [] });
    await settle();
    expect(closed).toEqual([{ items: [] }]);
    http.verify();
  });
});
