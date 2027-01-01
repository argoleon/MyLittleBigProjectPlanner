# User guide

How to use My Little Big Project Planner: tickets, boards, planning, workload, portals and dashboards. The help menu of the application (**Help**, in the top bar) opens this guide at the version installed in your organization.

En français : [Guide utilisateur](../../fr/user-guide/README.md)

| Page | Covers |
| --- | --- |
| [Portfolios, programs and projects](projects.md) | The hierarchy, a node's page, health, who has access, archiving, versions |
| [Tickets](tickets.md) | Creating and editing tickets, comments, attachments, links, sub-tasks and epics, history, bulk changes, exports |
| [Search and filters](search.md) | The query language, saved filters and their sharing, exports of a list |
| [Boards and sprints](boards.md) | Kanban and Scrum boards, the backlog, sprints, burndown and velocity |
| [Planning and Gantt](gantt.md) | Dates, dependencies, the Gantt chart, calendars |
| [Resources and workload](workload.md) | Resources, teams, absences, assignments, the workload heatmap, overloads |
| [Recurring tasks](recurring-tasks.md) | Recurring series and time-slot bookings |
| [Time tracking](time-tracking.md) | Logging time, My time, remaining work |
| [Dashboards](dashboards.md) | Dashboards, gadgets and sharing |
| [Request portals](portals.md) | Setting up a portal, and using it as a requester |
| [Administration](administration.md) | Members, groups, roles, sign-in settings, project configurations, quotas |
| [API and AI assistants](integrations.md) | Personal API tokens, authorized applications, the MCP server |

The people who install and run the application have their own guide: [Operations guide](../operations/README.md).

## Sign in

Your organization gives you the address of the application, for example `https://planner.example.org`. You join it in one of two ways:

- **An invitation by email.** Follow its link, then choose your password. If your organization signs you in through its identity provider, the invitation only confirms that you joined it.
- **An account created by the people who run the application**, who give you your email and a first password.

On the **Sign in** page, enter your **Email** and **Password**, then select **Sign in**. If your organization uses an identity provider (Microsoft Entra ID, Google, Keycloak…), select **Continue with** followed by its name instead: you sign in on its page and come back signed in.

If you forgot your password, select **Forgot your password?** and enter your email: you receive a link to choose a new one. Changing your password signs your other sessions out.

A session ends after a period without activity set by your organization; you are then sent back to the sign-in page, and to the page you were on once signed in again.

### Two-step verification

Two-step verification asks, after your password, for a 6-digit code shown by an authenticator app on your phone (any app that supports time-based codes). Your organization may require it; you can also turn it on yourself:

1. Open the account menu (the account icon at the right of the top bar) and select **Two-step verification**. It is also under **Security** in **My account**. Enter your current password.
2. Scan the QR code with your authenticator app, or enter the key shown under it.
3. Enter the **6-digit code** shown by the app, then select **Enable**.
4. Keep the **Backup codes**: **Copy** or **Download** them, then select **I kept my codes**.

Each backup code works once, in place of a code from the app, for example if you lose your phone. **My account** shows how many are left. To turn two-step verification off, enter a code from the app or a backup code; you cannot turn it off when your organization requires it.

## The screen

![The My tickets page, with the navigation on the left and the help menu open in the top bar](images/help-menu.png)

**The navigation drawer**, on the left, leads to the main screens:

| Entry | What you find there |
| --- | --- |
| **My tickets** | The tickets assigned to you ([Tickets](tickets.md)) |
| **My time** | The time you logged ([Time tracking](time-tracking.md)) |
| **Search** | Every ticket you can see, with the query language ([Search and filters](search.md)) |
| **Boards** | Kanban and Scrum boards ([Boards and sprints](boards.md)) |
| **Gantt** | The planning of the tickets of a query ([Planning and Gantt](gantt.md)) |
| **Workload** | Resources, teams, calendars and the heatmap ([Resources and workload](workload.md)) |
| **Portfolios** | Portfolios, programs and projects ([Portfolios, programs and projects](projects.md)) |
| **Portals** | The request portals, for organization admins ([Request portals](portals.md)) |
| **Dashboards** | Your dashboards and those shared with you ([Dashboards](dashboards.md)) |
| **Administration** | The organization's settings, for administrators ([Administration](administration.md)) |
| **Platform** | The organizations and accounts of the installation, for its super admin only ([Platform super admin](../operations/members-and-sign-in.md#platform-super-admin)) |

**Home** is the first page after signing in: it shows the dashboard of your choice ([Choose your home page](dashboards.md#choose-your-home-page)).

If you belong to several organizations, the drawer starts with the **Organization** you are in: pick another one to switch. Each organization's data stays separate; switching signs you in to the other one.

On a narrow screen, the drawer is hidden: open it with the menu button at the left of the top bar.

**The top bar** holds, from left to right:

- the interface **language** (English or French);
- the **theme**: light, dark, or the system's **mode**; and the theme itself: **Standard**, **Sharp** (the same colors with nearly square corners), one of your organization's or one of your own (see [Your account](#your-account));
- **Help**: this **User guide**, in the interface's language, and the **API documentation**, both in a new tab;
- the **Notifications** bell, with the number of unread notifications;
- the account menu: **My account**, **Two-step verification** and **Sign out**.

Every screen can be used with the keyboard; the first Tab stop is a link that skips to the content. The Gantt chart and the workload heatmap also have an equivalent table view. The footer of every page links to the accessibility statement.

## Notifications

You are notified, in the application and by email, of what concerns you:

| Kind | When |
| --- | --- |
| **Mentions** | Someone mentions you with `@` in a description or a comment |
| **Assignments** | A ticket is assigned to you |
| **Status changes** | A ticket changes status |
| **Comments** | Someone comments on a ticket |
| **New tickets** | A ticket is created |
| **Exports** | A list export you asked for is ready |
| **Bulk actions** | A bulk change you started is done |
| **Absence conflicts** | Hours planned for a resource fall on its absence and need rescheduling |
| **Late occurrences** | A recurring occurrence's day passed and it is still open |

For ticket events, the project's configuration decides who is notified among the ticket's reporter, its assignee, its watchers (**Watch**, on the ticket's page) and the people mentioned ([Administration](administration.md)). You are never notified of your own changes.

The bell opens **Notifications**: the most recent first, grouped by **Today**, **This week** and **Earlier**, filtered by **Kind of notification** and, if you belong to several organizations, by **Organization** (signed in through an organization's identity provider, you see that organization's only). Selecting a notification opens what it is about and marks it read; **Mark all as read** clears the count.

On the same page, **Notification preferences** turn each event on or off **In the app** and by **Email**, for all your organizations. **Daily email digest** sends one email each working day at 8:00 instead of one email per event.

## Your account

![My account: organizations, preferences, security, API tokens, authorized applications and personal data](images/account.png)

**My account**, in the account menu, gathers:

- **My organizations**: the organizations you belong to, the current one marked.
- **Preferences**: the interface **Language** (by default, the device's) and your **Time zone** (by default, the organization's). Dates and times are shown in this time zone; planning dates (start, due, absences) are calendar days and never shift with it.
- **Theme**: the theme you see in this organization. **Organization default** follows your administrators' choice. **New theme** creates one of your own, up to 10, found in all your organizations:
  - **Simple**: a **Main color** and, if you like, an **Accent**; the other colors are derived from them, light and dark.
  - **Advanced**: each color, for the light mode and for the dark one. A color that would make the text hard to read is marked, with the contrast needed, and the theme cannot be saved until it is fixed.
  - **Corners**: rounded or sharp.
- **Security**: **Two-step verification**, your **Password** (**Change**), and your **Active sessions**, which you can review and end one by one (**Manage**).
- **Personal API tokens** and **Authorized applications**: see [API and AI assistants](integrations.md).
- **My personal data**: **Export (JSON)** downloads everything the application holds about you. **Delete my account** erases your account in all your organizations: your name and email are replaced everywhere by "Deleted user #N", your sessions end, and the content you created is kept, except your comments if you choose **Also delete my comments**. It cannot be undone; your password is asked to confirm (or, with an identity provider, a sign-in less than 10 minutes old).

The organization's own rules on personal data are in [Data protection](../operations/data-protection.md).
