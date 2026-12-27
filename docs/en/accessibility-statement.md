# Accessibility statement

My Little Big Project Planner is committed to making its application and its request portals accessible, following the French accessibility framework RGAA 4.1.2, which applies WCAG 2.1 level AA.

This statement applies to the application and the request portals of this version of the software. It is also shown in the software, on the “Accessibility” page linked from every page (`/accessibility` in the application, `/portal/<portal>/accessibility` in a portal). An organization that deploys the software can adapt it, in particular its contact.

## Compliance status

This version is **partially compliant** with RGAA 4.1.2, because of the non-compliance listed below.

## Test results

The audit finds **98.7%** of the applicable RGAA criteria met: 74 criteria met, 1 not met, 31 not applicable. The grid, criterion by criterion, is in the [accessibility audit](accessibility-audit.md).

## Content that is not accessible

### Non-compliance

- A session ends after 8 hours without activity, with no warning and no way to extend it (criterion 13.1). The administrator of the deployment can raise this limit beyond 20 hours (`SESSION_IDLE_MINUTES`, see the [configuration reference](operations/configuration.md)).

### Content not subject to the accessibility obligation

- Content written or attached by users (ticket descriptions, comments, attachments) is the responsibility of its authors.

## How this statement was prepared

This statement was prepared on 21 December 2026.

### Technologies

HTML, CSS, JavaScript, WAI-ARIA, SVG.

### Test environment

- Chromium (Playwright) on Linux, at 1280 and 320 pixels wide, light and dark modes, in French and in English.
- Keyboard only for the key tasks.
- The Orca screen reader on Linux for the key tasks.

### Tools

- axe-core, through Playwright, on every screen of the application and the portal.
- The automated checks of reflow (320 px) and text spacing listed in the [audit](accessibility-audit.md).

### Pages checked

Sign in, home, a ticket, a Kanban board, the Gantt, the workload heatmap, the search, a dashboard, My account, a portal's settings, the accessibility statement; in a portal: its home, a request form, a request and the sign-in page. The automated checks cover every screen.

## Feedback and contact

If you cannot use a content or a service, tell the administrator of your organization, who can give you an accessible alternative. Report a defect of the software itself on the [project's issue tracker](https://github.com/argoleon/MyLittleBigProjectPlanner/issues).

## Remedies

In France, if you reported a defect and did not get a satisfying answer, you can contact the Défenseur des droits:

- through the [online form](https://formulaire.defenseurdesdroits.fr/);
- by post: Défenseur des droits, Libre réponse 71120, 75342 Paris CEDEX 07.
