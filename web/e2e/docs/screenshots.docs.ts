/**
 * Screenshots of the user guide (L17-US06), in English and French, run by
 * `just docs-screenshots` on the local production stack (and on the
 * acceptance environment, L17-US07). Not a test: the main configuration
 * does not pick `*.docs.ts` files, playwright.docs.config.ts does.
 *
 * Each language has its own demo data, created through the API by its own
 * organization admin (DOCS_EN_EMAIL… and DOCS_FR_EMAIL…, created by the
 * recipe with their colleagues): a portfolio, a program and two projects,
 * an epic and its tickets with dates, dependencies and assignments, a
 * Kanban board and a Scrum board with an active sprint, a team with an
 * absence, a recurring series, time entries, a dashboard and a portal.
 * The images go to docs/<language>/user-guide/images/.
 *
 * The project keys are fixed, for the images: start from an empty stack
 * (`just compose-reset`, then `just compose-up`).
 */
import { type Page, expect, test } from '@playwright/test';
import fs from 'node:fs';
import path from 'node:path';

type Language = 'en' | 'fr';

/** The demo organization's names and texts, in each language. */
const DEMO = {
  en: {
    colleagues: ['Noah Carter', 'Emma Hughes', 'Liam Foster', 'Ava Morgan'],
    jobTitles: ['Product owner', 'Developer', 'Designer', 'Developer', 'Tester'],
    portfolio: { key: 'DIG', name: 'Digital services' },
    program: { key: 'CX', name: 'Customer experience' },
    website: { key: 'WEB', name: 'Website redesign' },
    mobile: { key: 'APP', name: 'Mobile app' },
    epics: ['New design system', 'Online payment'],
    stories: ['Design the home page', 'Build the navigation menu', 'Write the style guide'],
    payment: ['Integrate the payment provider', 'Show the order summary'],
    bug: 'The card number field accepts letters',
    tasks: [
      'Migrate the content',
      'Set up the audience measurement',
      'Accessibility audit',
      'Load test before the launch',
    ],
    mobileIssues: [
      'Sign in with a fingerprint',
      'Push notifications',
      'Offline mode',
      'Publish to the stores',
    ],
    description:
      'A home page that presents the three services in one screen, on a phone as on a computer.',
    comments: ['The mockups are ready for review.', 'Approved by marketing: we can build it.'],
    kanban: 'Mobile app board',
    scrum: 'Website sprints',
    sprint: { name: 'Sprint 4', goal: 'A home page and a menu ready for the user tests' },
    team: { fr: 'Équipe web', en: 'Web team' },
    series: 'Weekly team meeting',
    timeComments: [
      'Mockups of the home page',
      'Review with marketing',
      'Style guide',
      'Navigation menu',
      'Content migration',
    ],
    dashboard: 'Website launch',
    gadgets: [
      'Open tickets',
      'Open bugs',
      'Tickets by status',
      'Sprint burndown',
      'Web team workload',
    ],
    portal: { name: 'IT help desk', slug: 'it-help-desk' },
    requestTypes: [
      {
        name: 'Report a problem',
        description: 'Something does not work as expected.',
        icon: 'report',
      },
      {
        name: 'Request access',
        description: 'Access to an application or a shared folder.',
        icon: 'key',
      },
    ],
    request: 'The printer on the second floor does not print in color',
  },
  fr: {
    colleagues: ['Lucas Bernard', 'Inès Moreau', 'Hugo Petit', 'Léa Dubois'],
    jobTitles: ['Product owner', 'Développeur', 'Designer', 'Développeur', 'Testeuse'],
    portfolio: { key: 'NUM', name: 'Services numériques' },
    program: { key: 'XPC', name: 'Expérience client' },
    website: { key: 'SITE', name: 'Refonte du site' },
    mobile: { key: 'MOB', name: 'Application mobile' },
    epics: ['Nouveau design system', 'Paiement en ligne'],
    stories: [
      'Concevoir la page d’accueil',
      'Construire le menu de navigation',
      'Rédiger la charte graphique',
    ],
    payment: ['Intégrer le prestataire de paiement', 'Afficher le récapitulatif de commande'],
    bug: 'Le champ du numéro de carte accepte des lettres',
    tasks: [
      'Migrer les contenus',
      'Mettre en place la mesure d’audience',
      'Audit d’accessibilité',
      'Test de charge avant la mise en ligne',
    ],
    mobileIssues: [
      'Connexion par empreinte digitale',
      'Notifications push',
      'Mode hors ligne',
      'Publication sur les stores',
    ],
    description:
      'Une page d’accueil qui présente les trois services sur un seul écran, sur téléphone comme sur ordinateur.',
    comments: [
      'Les maquettes sont prêtes pour la relecture.',
      'Validé par le marketing : on peut la construire.',
    ],
    kanban: 'Tableau de l’application mobile',
    scrum: 'Sprints du site',
    sprint: {
      name: 'Sprint 4',
      goal: 'Une page d’accueil et un menu prêts pour les tests utilisateurs',
    },
    team: { fr: 'Équipe site', en: 'Website team' },
    series: 'Réunion d’équipe hebdomadaire',
    timeComments: [
      'Maquettes de la page d’accueil',
      'Relecture avec le marketing',
      'Charte graphique',
      'Menu de navigation',
      'Migration des contenus',
    ],
    dashboard: 'Lancement du site',
    gadgets: [
      'Tickets ouverts',
      'Bugs ouverts',
      'Tickets par statut',
      'Burndown du sprint',
      'Charge de l’équipe site',
    ],
    portal: { name: 'Support informatique', slug: 'support-informatique' },
    requestTypes: [
      {
        name: 'Signaler un problème',
        description: 'Quelque chose ne fonctionne pas comme prévu.',
        icon: 'report',
      },
      {
        name: 'Demander un accès',
        description: 'Accès à une application ou à un dossier partagé.',
        icon: 'key',
      },
    ],
    request: 'L’imprimante du deuxième étage n’imprime plus en couleur',
  },
} satisfies Record<Language, unknown>;

type Texts = (typeof DEMO)[Language];

/** The search the guide shows: the website's tickets by due date. */
const byDueDate = (key: string) => `project = ${key} ORDER BY due`;

/** What the screenshots open, from the data created. */
interface Seed {
  portfolioId: string;
  websiteId: string;
  websiteKey: string;
  homePageKey: string;
  kanbanId: string;
  scrumId: string;
  resourceId: string;
  seriesId: string;
  dashboardId: string;
  configurationId: string;
  portalId: string;
  portalSlug: string;
  requestTypeId: string;
  teamName: string;
}

/** The interface's labels, from the translation files the application loads. */
function labels(language: Language): (key: string) => string {
  const file = path.join('projects', 'ui', 'i18n', `${language}.json`);
  const all = JSON.parse(fs.readFileSync(file, 'utf8')) as Record<string, unknown>;
  return (key) => {
    const value = key
      .split('.')
      .reduce<unknown>((node, part) => (node as Record<string, unknown>)?.[part], all);
    if (typeof value !== 'string') throw new Error(`no label ${key} in ${file}`);
    return value;
  };
}

for (const language of ['en', 'fr'] as const) {
  test(`screenshots of the user guide in ${language}`, async ({ browser }) => {
    test.setTimeout(600_000);
    const email = process.env[`DOCS_${language.toUpperCase()}_EMAIL`];
    const secret = process.env[`DOCS_${language.toUpperCase()}_SECRET`];
    if (!email || !secret)
      throw new Error(
        `DOCS_${language.toUpperCase()}_EMAIL and _SECRET are needed: run just docs-screenshots`,
      );
    const t = labels(language);
    const images = path.join('..', 'docs', language, 'user-guide', 'images');
    fs.mkdirSync(images, { recursive: true });

    const context = await browser.newContext({
      viewport: { width: 1280, height: 800 },
      locale: language === 'fr' ? 'fr-FR' : 'en-GB',
    });
    await context.addInitScript((language) => {
      localStorage.setItem('mlbpp.language', language);
      localStorage.setItem('mlbpp.theme', 'light');
    }, language);
    const page = await context.newPage();
    await page.goto('/sign-in');
    await page.getByLabel(t('auth.signIn.email')).fill(email);
    await page.getByLabel(t('auth.signIn.password')).fill(secret);
    await page.getByRole('button', { name: t('auth.signIn.submit') }).click();
    // The sign-in page has a heading too: wait until it is left.
    await expect(page).not.toHaveURL(/sign-in/);
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();

    const seed = await createSeed(page, language, DEMO[language]);
    await totalsComputed(page, [seed.portfolioId, seed.websiteId]);

    const shot = async (
      name: string,
      url: string | null,
      ready?: (page: Page) => Promise<void>,
    ) => {
      if (url) await page.goto(url);
      await expect(page.getByRole('heading', { level: 1 }).first()).toBeVisible();
      if (ready) await ready(page);
      await settled(page);
      await page.screenshot({ path: path.join(images, `${name}.png`), animations: 'disabled' });
    };

    // Home is not a screen of its own yet: the help menu over My tickets.
    await shot('tickets', '/tickets');
    await shot('help-menu', null, async (page) => {
      await page.getByRole('button', { name: t('shell.help.label') }).click();
      await expect(page.getByRole('menuitem').first()).toBeVisible();
    });
    await page.keyboard.press('Escape');
    await shot('portfolio', `/nodes/${seed.portfolioId}`);
    await shot('project', `/nodes/${seed.websiteId}`);
    await shot('issue', `/issues/${seed.homePageKey}`);
    await shot('search', `/search?q=${encodeURIComponent(byDueDate(seed.websiteKey))}`);
    await shot('kanban-board', `/boards/${seed.kanbanId}`);
    await shot('scrum-board', `/boards/${seed.scrumId}`);
    await shot('gantt', `/gantt?q=${encodeURIComponent(`project = ${seed.websiteKey}`)}`);
    await shot('heatmap', '/workload/heatmap', async (page) => {
      await page.getByRole('combobox', { name: t('workload.heatmap.team') }).click();
      await page.getByRole('option', { name: seed.teamName }).click();
    });
    await shot('resource', `/workload/resources/${seed.resourceId}`);
    await shot('recurring-series', `/recurring-series/${seed.seriesId}`);
    await shot('time', '/time');
    await shot('dashboard', `/dashboards/${seed.dashboardId}`);
    await shot('portal-settings', `/portals/${seed.portalId}/request-types`);
    await shot('members', '/admin/members');
    await shot('workflows', `/admin/configurations/${seed.configurationId}/workflows`);
    await shot('account', '/account');
    await shot('portal-home', `/portal/${seed.portalSlug}`);
    await shot('portal-request', `/portal/${seed.portalSlug}/new/${seed.requestTypeId}`);
    await shot('portal-requests', `/portal/${seed.portalSlug}/requests`);
    await context.close();
  });
}

/** Waits for the page to stop loading: no progress bar nor spinner, then fonts and a short rest. */
async function settled(page: Page): Promise<void> {
  await expect(
    page.locator('mat-progress-bar[mode="indeterminate"], mat-progress-spinner, mat-spinner'),
  ).toHaveCount(0, { timeout: 30_000 });
  await page.evaluate(() => document.fonts.ready);
  await page.waitForTimeout(700);
}

/**
 * Waits for the worker to total the nodes' load: it does so three seconds
 * after a change, once for the changes made meanwhile.
 */
async function totalsComputed(page: Page, nodeIds: string[]): Promise<void> {
  await page.waitForTimeout(4_000);
  for (const id of nodeIds) {
    await expect
      .poll(
        // From the page: the browser alone maps the host to Traefik.
        () =>
          page.evaluate(async (id) => {
            const response = await fetch(`/api/v1/nodes/${id}/aggregate`);
            return ((await response.json()) as { plannedMinutes: number }).plannedMinutes;
          }, id),
        { message: `planned load of the node ${id}`, timeout: 60_000 },
      )
      .toBeGreaterThan(0);
  }
}

/** Creates the language's demo data through the API, as the signed-in admin. */
async function createSeed(page: Page, language: Language, demo: Texts): Promise<Seed> {
  const texts = demo;
  return page.evaluate(
    async ({ language, texts }) => {
      const session = (await (await fetch('/api/v1/auth/session')).json()) as { csrfToken: string };
      const headers = {
        'content-type': 'application/json',
        'accept-language': language,
        'x-csrf-token': session.csrfToken,
      };
      const call = async <T>(
        method: string,
        url: string,
        body?: unknown,
        extra: Record<string, string> = {},
      ): Promise<T> => {
        const response = await fetch(url, {
          method,
          headers: { ...headers, ...extra },
          body: body === undefined ? undefined : JSON.stringify(body),
        });
        if (!response.ok)
          throw new Error(`${method} ${url}: ${response.status} ${await response.text()}`);
        return (response.status === 204 ? undefined : await response.json()) as T;
      };
      const get = <T>(url: string) => call<T>('GET', url);
      const once = () => ({ 'idempotency-key': crypto.randomUUID() });
      const day = (offset: number) => {
        // From the Monday of the current week, in local dates.
        const now = new Date();
        const monday = new Date(
          now.getFullYear(),
          now.getMonth(),
          now.getDate() - ((now.getDay() + 6) % 7),
        );
        const date = new Date(monday.getFullYear(), monday.getMonth(), monday.getDate() + offset);
        return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
      };
      const doc = (text: string) => ({
        type: 'doc',
        content: [{ type: 'paragraph', content: [{ type: 'text', text }] }],
      });

      // The admin and their colleagues, created by the recipe, each with a resource.
      const me = await get<{ displayName: string }>('/api/v1/me');
      // The interface in the guide's language, whatever the device's.
      await call('PUT', '/api/v1/me/preferences', { locale: language, timeZone: null });
      const members = (
        await get<{ items: { accountId: string; displayName: string }[] }>(
          '/api/v1/tenant/members?limit=200',
        )
      ).items;
      const people = [me.displayName, ...texts.colleagues].map((name) => {
        const member = members.find((m) => m.displayName === name);
        if (!member) throw new Error(`no member named ${name}: run just docs-screenshots`);
        return member;
      });
      const team = await call<{ id: string }>('POST', '/api/v1/teams', {
        nameTranslations: texts.team,
      });
      const resources: string[] = [];
      for (const [index, person] of people.entries()) {
        const resource = await call<{ id: string }>('POST', '/api/v1/resources', {
          kind: 'person',
          accountId: person.accountId,
          jobTitle: texts.jobTitles[index],
        });
        await call('PUT', `/api/v1/teams/${team.id}/members/${resource.id}`);
        resources.push(resource.id);
      }
      await call('POST', `/api/v1/resources/${resources[2]}/absences`, {
        kind: 'leave',
        start: day(14),
        end: day(18),
      });

      // The hierarchy.
      const portfolio = await call<{ id: string }>('POST', '/api/v1/nodes', {
        type: 'portfolio',
        ...texts.portfolio,
        health: 'on_track',
      });
      const program = await call<{ id: string }>('POST', '/api/v1/nodes', {
        type: 'program',
        ...texts.program,
        parentId: portfolio.id,
        health: 'at_risk',
      });
      const website = await call<{ id: string }>('POST', '/api/v1/nodes', {
        type: 'project',
        ...texts.website,
        parentId: program.id,
        startDate: day(-7),
        endDate: day(41),
        health: 'on_track',
      });
      const mobile = await call<{ id: string }>('POST', '/api/v1/nodes', {
        type: 'project',
        ...texts.mobile,
        parentId: program.id,
        startDate: day(0),
        endDate: day(55),
        health: 'at_risk',
      });

      // The tickets of the website, dated for the Gantt.
      const form = await get<{ types: { id: string; key: string }[] }>(
        `/api/v1/projects/${texts.website.key}/issue-form`,
      );
      const type = (...keys: string[]) =>
        (keys.map((k) => form.types.find((t) => t.key === k)).find(Boolean) ?? form.types[0]).id;
      const create = async (project: string, fields: Record<string, unknown>) =>
        call<{ id: string; key: string }>(
          'POST',
          `/api/v1/projects/${project}/issues`,
          { priority: 'medium', ...fields },
          once(),
        );
      const web = texts.website.key;
      const who = (index: number) => people[index].accountId;
      const designEpic = await create(web, {
        summary: texts.epics[0],
        typeId: type('epic'),
        startDate: day(-7),
        dueDate: day(25),
      });
      const paymentEpic = await create(web, {
        summary: texts.epics[1],
        typeId: type('epic'),
        startDate: day(14),
        dueDate: day(39),
      });
      const homePage = await create(web, {
        summary: texts.stories[0],
        typeId: type('story'),
        parentId: designEpic.id,
        assigneeId: who(2),
        priority: 'high',
        startDate: day(-7),
        dueDate: day(4),
        description: doc(texts.description),
      });
      const menu = await create(web, {
        summary: texts.stories[1],
        typeId: type('story'),
        parentId: designEpic.id,
        assigneeId: who(3),
        startDate: day(14),
        dueDate: day(20),
      });
      const guide = await create(web, {
        summary: texts.stories[2],
        typeId: type('story'),
        parentId: designEpic.id,
        assigneeId: who(2),
        startDate: day(0),
        dueDate: day(11),
      });
      const provider = await create(web, {
        summary: texts.payment[0],
        typeId: type('story'),
        parentId: paymentEpic.id,
        assigneeId: who(4),
        startDate: day(14),
        dueDate: day(27),
      });
      const summary = await create(web, {
        summary: texts.payment[1],
        typeId: type('story'),
        parentId: paymentEpic.id,
        assigneeId: who(3),
        startDate: day(28),
        dueDate: day(34),
      });
      const bug = await create(web, {
        summary: texts.bug,
        typeId: type('bug', 'task'),
        assigneeId: who(3),
        priority: 'highest',
        startDate: day(1),
        dueDate: day(3),
      });
      const content = await create(web, {
        summary: texts.tasks[0],
        typeId: type('task'),
        assigneeId: who(1),
        startDate: day(0),
        dueDate: day(18),
      });
      await create(web, {
        summary: texts.tasks[1],
        typeId: type('task'),
        assigneeId: who(4),
        priority: 'low',
        startDate: day(21),
        dueDate: day(25),
      });
      const audit = await create(web, {
        summary: texts.tasks[2],
        typeId: type('task'),
        assigneeId: who(0),
        startDate: day(28),
        dueDate: day(32),
      });
      const load = await create(web, {
        summary: texts.tasks[3],
        typeId: type('task'),
        assigneeId: who(4),
        priority: 'high',
        startDate: day(35),
        dueDate: day(39),
      });
      for (const [from, to] of [
        [homePage, menu],
        [guide, menu],
        [provider, summary],
        [content, audit],
        [summary, load],
        [audit, load],
      ]) {
        await call('POST', `/api/v1/issues/${from.key}/links`, {
          issue: to.key,
          relation: 'blocks',
        });
      }
      for (const [index, text] of texts.comments.entries()) {
        await call('POST', `/api/v1/issues/${homePage.key}/comments`, {
          content: doc(text),
          visibility: 'internal',
        });
        if (index === 0) await new Promise((resolve) => setTimeout(resolve, 50));
      }

      // Statuses: the first ones done or under way.
      const move = async (key: string, category: 'in_progress' | 'done') => {
        for (let step = 0; step < 3; step++) {
          const transitions = await get<
            { id: string; fields: unknown[]; toStatus: { key: string; category: string } }[]
          >(`/api/v1/issues/${key}/transitions`);
          // Done, not Cancelled: both are of the done category.
          const next =
            transitions.find(
              (t) =>
                t.toStatus.category === category &&
                t.fields.length === 0 &&
                !t.toStatus.key.includes('cancel'),
            ) ??
            transitions.find((t) => t.toStatus.category === 'in_progress' && t.fields.length === 0);
          if (!next) return;
          await call(
            'POST',
            `/api/v1/issues/${key}/transitions`,
            { transitionId: next.id, fields: {} },
            { 'if-match': '*' },
          );
          if (next.toStatus.category === category) return;
        }
      };
      await move(homePage.key, 'in_progress');
      await move(content.key, 'in_progress');
      await move(bug.key, 'in_progress');
      await move(guide.key, 'done');

      // Who works on what, and when.
      const assign = (issue: string, resource: string, start: string, end: string, value: number) =>
        call('POST', `/api/v1/issues/${issue}/assignments`, {
          resourceId: resource,
          segments: [{ start, end, mode: 'percentage', value }],
          force: true,
        });
      await assign(homePage.key, resources[2], day(-7), day(4), 60);
      await assign(guide.key, resources[2], day(0), day(11), 30);
      await assign(menu.key, resources[3], day(14), day(20), 80);
      await assign(bug.key, resources[3], day(1), day(3), 50);
      await assign(content.key, resources[1], day(0), day(18), 40);
      await assign(provider.key, resources[4], day(14), day(27), 70);
      await assign(summary.key, resources[3], day(28), day(34), 60);
      await assign(audit.key, resources[0], day(28), day(32), 50);

      // The mobile app, on its Kanban board.
      const mobileKey = texts.mobile.key;
      const mobileIssues = [];
      for (const [index, text] of texts.mobileIssues.entries()) {
        mobileIssues.push(
          await create(mobileKey, {
            summary: text,
            typeId: type('story', 'task'),
            assigneeId: who(index + 1),
            startDate: day(index * 7),
            dueDate: day(index * 7 + 12),
          }),
        );
      }
      await move(mobileIssues[0].key, 'done');
      await move(mobileIssues[1].key, 'in_progress');
      const kanban = await call<{ id: string }>('POST', '/api/v1/boards', {
        nodeId: mobile.id,
        name: texts.kanban,
        kind: 'kanban',
        filter: `project = ${mobileKey}`,
        swimlanes: 'none',
      });

      // The website's sprints: the current one started.
      const scrum = await call<{ id: string }>('POST', '/api/v1/boards', {
        nodeId: website.id,
        name: texts.scrum,
        kind: 'scrum',
        filter: `project = ${web}`,
      });
      const sprint = await call<{ id: string }>('POST', `/api/v1/boards/${scrum.id}/sprints`, {
        name: texts.sprint.name,
      });
      for (const issue of [homePage, guide, bug, content, menu]) {
        await call('POST', `/api/v1/boards/${scrum.id}/backlog/moves`, {
          issueId: issue.id,
          sprintId: sprint.id,
        });
      }
      await call(
        'POST',
        `/api/v1/sprints/${sprint.id}/start`,
        {
          name: texts.sprint.name,
          goal: texts.sprint.goal,
          startDate: day(0),
          endDate: day(11),
        },
        { 'if-match': '*' },
      );

      // A weekly meeting, on Mondays.
      const series = await call<{ id: string }>(
        'POST',
        `/api/v1/nodes/${mobile.id}/recurring-series`,
        {
          summary: texts.series,
          typeId: type('task'),
          frequency: 'weekly',
          weekdays: ['mo'],
          startsOn: day(0),
          count: 8,
          resourceIds: [resources[0]],
          fixedTime: [{ weekday: 'mo', start: '09:30', end: '10:00' }],
          force: true,
        },
      );

      // The admin's time this week and last week (never in the future).
      const today = new Date();
      const past = [-7, -6, -5, -4, -3, -2, -1, 0, 1, 2, 3, 4]
        .map(day)
        .filter(
          (d) =>
            d <=
            `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, '0')}-${String(today.getDate()).padStart(2, '0')}`,
        );
      const logged = [homePage, homePage, guide, menu, content];
      for (const [index, workDate] of past.slice(-5).entries()) {
        await call('POST', `/api/v1/issues/${logged[index].key}/time-entries`, {
          workDate,
          minutes: 90 + 30 * (index % 3),
          comment: texts.timeComments[index],
        });
      }

      // The launch dashboard.
      const dashboard = await call<{ id: string }>('POST', '/api/v1/dashboards', {
        name: texts.dashboard,
      });
      const gadgets = [
        {
          kind: 'counter',
          title: texts.gadgets[0],
          settings: { query: `project = ${web} AND statusCategory != done` },
        },
        {
          kind: 'counter',
          title: texts.gadgets[1],
          settings: { query: `project = ${web} AND type = bug AND statusCategory != done` },
        },
        {
          kind: 'chart',
          title: texts.gadgets[2],
          settings: {
            query: `project = ${web}`,
            chart: 'pie',
            groupBy: { field: 'status' },
            limit: 5,
          },
        },
        { kind: 'burndown', title: texts.gadgets[3], settings: { boardId: scrum.id } },
        {
          kind: 'workload_heatmap',
          title: texts.gadgets[4],
          settings: { teamId: team.id, weeks: 4 },
        },
        { kind: 'my_tickets', settings: {} },
      ];
      for (const gadget of gadgets)
        await call('POST', `/api/v1/dashboards/${dashboard.id}/gadgets`, gadget, {
          'if-match': '*',
        });

      // The help desk portal, public.
      const portal = await call<{ id: string }>('POST', '/api/v1/portals', {
        name: texts.portal.name,
        slug: texts.portal.slug,
        projectId: mobile.id,
        visibility: 'public',
        anonymousEnabled: true,
        selfSignupEnabled: true,
      });
      const options = await get<{
        issueTypes: {
          id: string;
          label?: string | null;
          offerable: boolean;
          fields: { fieldId?: string | null; requiredByConfiguration: boolean }[];
        }[];
      }>(`/api/v1/portals/${portal.id}/request-type-options`);
      // A request is a task or a story, not an epic.
      const offerable = options.issueTypes.filter((t) => t.offerable);
      const offered = offerable.find((t) => !/epic/i.test(t.label ?? '')) ?? offerable[0];
      const requestTypes = [];
      for (const requestType of texts.requestTypes) {
        requestTypes.push(
          await call<{ id: string }>('POST', `/api/v1/portals/${portal.id}/request-types`, {
            nameTranslations: { [language]: requestType.name },
            descriptionTranslations: { [language]: requestType.description },
            icon: requestType.icon,
            issueTypeId: offered.id,
            fields: [
              { builtin: 'summary', required: true },
              { builtin: 'description', required: false },
              ...offered.fields
                .filter((f) => f.fieldId && f.requiredByConfiguration)
                .map((f) => ({ fieldId: f.fieldId, required: true })),
            ],
          }),
        );
      }
      await call(
        'PUT',
        `/api/v1/portals/${portal.id}/publication`,
        { published: true },
        { 'if-match': '*' },
      );
      await call('POST', `/api/v1/portal/${texts.portal.slug}/requests`, {
        requestTypeId: requestTypes[0].id,
        summary: texts.request,
      });

      const configurations = await get<{ items: { id: string }[] } | { id: string }[]>(
        '/api/v1/project-configs',
      );
      const configuration = (
        Array.isArray(configurations) ? configurations : configurations.items
      )[0];
      return {
        portfolioId: portfolio.id,
        websiteId: website.id,
        websiteKey: web,
        homePageKey: homePage.key,
        kanbanId: kanban.id,
        scrumId: scrum.id,
        resourceId: resources[2],
        seriesId: series.id,
        dashboardId: dashboard.id,
        configurationId: configuration.id,
        portalId: portal.id,
        portalSlug: texts.portal.slug,
        requestTypeId: requestTypes[0].id,
        teamName: texts.team[language],
      };
    },
    { language, texts },
  );
}
