# Administration

This page is for organization admins, and for configuration admins where it says so. It covers the members of the organization, their invitations and groups, the roles, the authentication settings, the project configurations (issue types, fields, workflows, screens, notifications), the workload settings, the forced overloads, the quotas, the import of projects from Jira and OpenProject, the export of the organization and the service accounts. Installing the application, its environment variables and Keycloak are in the operations guide: see [Members and sign-in](../operations/members-and-sign-in.md).

En français : [Administration](../../fr/user-guide/administration.md)

## Who administers what

Each member has one role in the organization, shown in the **Organization role** column of the members list:

| Organization role | What they administer |
| --- | --- |
| **Member** | Nothing at the organization level. Their access to portfolios, programs and projects comes from the roles granted on them. |
| **Configuration admin** | The project configurations, and which configuration a project uses. Not the members. |
| **Resource manager** | Resources, teams, capacities, calendars and absences (see [Resources and workload](workload.md)). Not the members. |
| **Organization admin** | Everything on this page, the request portals (see [Request portals](portals.md)), and the settings and access of every portfolio, program and project. Working on tickets still goes through node roles. |

Open **Administration** from the navigation drawer. Organization admins see every tab; configuration admins only see **Project configurations**.

## Members and invitations

The **Members** tab lists the members and the pending invitations. Search by name or email, and narrow the list with the **Internal**, **External** and **Pending invitations** chips. The **MFA** column shows who has turned on two-step verification.

![The Members tab: the members of the organization with their type, role, groups and status](images/members.png)

### Invite someone

1. Select **Invite**.
2. Enter the **Email**.
3. Choose the **Account type**: **Internal** for people who use the application, **External** for a customer or supplier who only uses the request portal. External accounts are always plain members.
4. Choose the **Organization role**, then select **Send the invitation**.

The person receives a link valid for 7 days. Opening it creates their account, or adds the organization to the account they already have. Until then the invitation shows as **Invitation sent**, then **Invitation expired**. Its **⋮** menu offers **Send the invitation again** and **Revoke the invitation**.

### Change a member's access

In the member's **⋮** menu, select **Change access**. You can change the account type, the organization role, and **Local account**: a local account signs in with a password even when the organization requires its identity provider, which suits contractors outside your directory.

**Remove from the organization** takes the member out at once: they lose access and leave their groups. Their account and their other organizations stay.

The organization always keeps an active organization admin: the last one cannot be demoted, made external or removed.

## Groups

Groups let you grant roles to several members at once. They also serve in the rules of the workflows (who may take a transition) and of the notifications (whom an event notifies).

- **New group**: a name and an optional description.
- **Members**: add members by name or email, or take them off the group.
- Deleting a group removes the roles granted to it; its members stay in the organization.

## Roles

A node role is a set of permissions, granted to a member, a group or a service account on a portfolio, a program or a project, and inherited by everything below it. You grant roles from the settings of the node, tab **Attachments and permissions**, card **Effective access**: see [Portfolios, programs and projects](projects.md).

The **Roles** tab lists the roles with their number of permissions and of grants. Every organization starts with four roles, which you can change or delete:

| Role | Permissions |
| --- | --- |
| Reader | View |
| Contributor | View, Create a ticket, Edit, Comment, Log time |
| Project manager | All but Manage members and Administer the node |
| Node admin | All |

The permissions:

| Permission | Lets the holder |
| --- | --- |
| **View** | See the node, its tickets and its figures |
| **Create a ticket** | Create tickets in its projects |
| **Edit** | Change tickets and take their transitions |
| **Comment** | Comment tickets |
| **Log time** | Log time on tickets |
| **Assign resources** | Assign resources to tickets |
| **Force an overload** | Save an assignment beyond a resource's capacity when the organization refuses overloads |
| **Manage sprints** | Create, start and close sprints |
| **Manage boards** | Create and change boards |
| **Manage versions** | Create and release versions |
| **Manage members** | Grant and remove roles on the node, within their own permissions |
| **Administer the node** | Change the node's settings, add children under it, and moderate comments, attachments and time entries |

To create a role, select **New role**, give its **Name in French** and **Name in English** (at least one), tick its **Permissions**, then **Save**. **Duplicate** starts a new role from the one selected. A change to a role applies at once to every grant of it. A role still granted somewhere cannot be deleted: remove its grants first.

## Authentication

The **Authentication** tab holds the authentication policy, the identity providers and the OAuth applications.

### Authentication policy

| Setting | Effect |
| --- | --- |
| **Internal accounts sign in through the identity provider** | Internal members must use an identity provider, except those marked as local accounts. It applies once a provider is enabled. |
| **Local accounts need two-step verification** | Members signing in with a password must use two-step verification; those without it set it up at their next sign-in. |
| **Portal: sign-in with a password** | External accounts of the request portal may sign in with a password. |
| **Portal: sign-in with a link sent by email** | External accounts of the request portal may sign in with a link sent by email. |
| **Applications may register themselves for OAuth** | Applications, such as AI assistants, may connect without you registering them first (on by default). Each member still authorizes each one. |
| **Longest lifetime of API tokens** | From 1 to 365 days (365 by default). Tokens already created keep their expiry. |

Select **Save** to apply the policy. Passwords need at least 12 characters; this is not a setting.

### Identity providers

To let members sign in with Entra ID, Google, Okta, Keycloak or another OIDC provider, select **Add a provider** and fill in:

- **Name on the button**: the sign-in page shows "Continue with" followed by it;
- **Issuer URL**, **Client ID** and **Client secret**, from the provider;
- **Email claim**: `email` (verified by the provider), or a directory claim such as `upn`;
- **Enabled on the sign-in page**.

Register at the provider the redirect URI the dialog shows, then select **Test the connection** in the providers list. Members are recognized by their email: invite them first, nobody is created at sign-in. SAML and LDAP directories go through Keycloak, which the operator sets up: see [Members and sign-in](../operations/members-and-sign-in.md).

### OAuth applications

The **OAuth applications** card lists the applications allowed to ask members for access, including those that **Registered itself**. To add one, select **Register an application**: a **Name** shown to members, a **Type** (**Public** for a desktop, mobile or browser application or an MCP client; **Confidential** for a server application, which gets a secret shown once) and its **Redirect URIs**. Deleting an application stops every access members gave it. How members authorize applications is in [API and AI assistants](integrations.md).

## Project configurations

A project configuration gathers the issue types, fields, workflows, screens, notifications and automations of the projects that share it. Organization admins and configuration admins manage them in **Administration** › **Project configurations**. Every organization has a **Default** configuration, which new projects get.

The list shows each configuration with its published version, the number of projects using it, and a chip such as **Unpublished draft · 2 changes** when changes are waiting. **New configuration** creates one; a configuration can be deleted when no project uses it and it is not the default one.

### Draft and published versions

Projects always use the published version of their configuration. Every change you make goes to a draft first, so you can prepare several changes and publish them together.

1. Open the configuration and make your changes in its tabs.
2. Select **Publish the changes**. The dialog lists the projects the new version applies to.
3. If the draft removes a type or a status that tickets still use, select **Map and migrate**, choose the new type or status of each, then confirm the migration. The migration runs in the background; the new version is published once every ticket has moved, and the history of each ticket keeps its former values.

A workflow with a problem (no status, no initial status, a status nothing leads to, a repeated transition) shows **To fix before publishing**, and blocks publication until it is fixed. **Discard the draft** drops every unpublished change.

**Duplicate** creates a new configuration from the published version, without its projects or its draft.

### Issue types

The **Types** tab lists the issue types in their order. Each type has a **Label**, an **Identifier** that cannot change later, an **Icon**, a **Color**, its **Allowed parent types** (none: its tickets stay at the top) and the **Workflow** it follows. A **Sub-task type** always sits under a ticket of a parent type. A **Milestone type** makes one-day tickets, shown as a diamond on the Gantt.

### Fields

The **Fields** tab lists the system fields and the custom fields. **New field** offers short text, rich long text, number, checkbox, date, date and time, single select, multi-select, cascading select, user, group, labels, URL and link to a ticket. Choose the issue types that show the field, then set its **Rules per type and per step**: click a cell to go from **Hidden** to **Visible**, then **Required**, at creation and in each status of the workflow. A list value you no longer offer can be deactivated: tickets that have it keep it.

#### Calculated fields

A number, short text, date or checkbox field can be calculated: turn on **Calculated field** when you add it, then write its **Formula**. The suggestions complete the fields and the functions as you type. Nobody enters the value: it follows the other fields of the ticket.

| To get | Write |
| --- | --- |
| The days between two dates | `due - start` |
| A date a week before the due date | `due - 7` |
| A score from two number fields | `round(value / effort, 1)` |
| A checkbox for urgent work | `priority = "highest" or due - start < 3` |
| A text | `upper(priority) & ": " & summary` |

- Fields are written with their **Identifier**, and `summary`, `priority`, `start` and `due` stand for what every ticket has.
- `and`, `or` and `not` combine conditions, `&` joins texts, `if(condition, yes, no)` chooses, and `ifEmpty(value, other)` replaces an empty value. An empty value otherwise gives an empty result.
- Lists, users and rich texts can only be tested with `isEmpty(field)`.

Before saving, **Try** checks the formula; with the key of a ticket, it also shows the value the ticket would get. A mistake is explained and selected in the formula. The tickets are calculated again in the background once the configuration is published. A field that a formula reads cannot be removed until that formula changes.

#### Values from an external source

The values of a single select or multi-select can come from another tool: turn on **Values given by an external source** when you add the field, then choose the **Source**. Organization admins manage the sources (see [Sources](#sources)). The list then follows its source without a new version of the configuration. This choice does not change afterwards.

### Workflows

The **Workflows** tab shows, for each workflow, the issue types that follow it, its diagram, and the tables of its statuses and transitions. The diagram and the tables show the same draft: change either one.

![The Workflows tab of a project configuration: the standard workflow with its graph, statuses and transitions](images/workflows.png)

- **Add a status**: a label, a **Category** (**To do**, **In progress** or **Done**, which boards, progress and burndown rely on), a **Label on the portal** that requesters see, and whether it is the initial status of new tickets.
- **Add a transition**: its name, **From** (one status, or **All statuses**) and **To**.

On the diagram:

| To | With the mouse or a finger | With the keyboard |
| --- | --- | --- |
| Move a status | Drag it | Select it with Tab, then the arrow keys (with Shift, larger steps) |
| Link two statuses | Drag the dot on the right of the first one onto the other | Enter on the status, then **Add a transition from here** |
| Change or remove a status or a transition | Select it | Enter on it |
| Undo the last change | **Undo** | Ctrl+Z |

The places you give are kept with the workflow, published and copied with it; **Automatic layout** computes them again. A status or a transition with a problem is outlined in red. **Undo** goes back over the changes you made since you opened the workflow, as long as nobody changed the same thing. A removal asks for confirmation and cannot be undone, nor can what came before it.

Each transition can carry rules:

| Rule | Effect |
| --- | --- |
| **Who may take it** | Node roles on the project, or groups; one of them is enough. With none, whoever may edit the ticket takes it. **Combine more conditions** asks for more, see below. |
| **Required fields** | The transition is refused, naming them, while one of these fields is empty. |
| **Post-functions** | Run in order when the transition is taken: **Assign the ticket**, **Set a field**, **Clear a field** or **Add a comment**. |
| **Transition screen** | A screen shown before the transition runs. |

**Combine more conditions** adds conditions on the ticket to those on people: the value of a field, the assignee, the reporter, the status of the sub-tasks or of the linked tickets. For each group, choose **All of these** or **One of these**; **Add a group** puts a group inside another. The roles and groups already chosen are kept, and **Offered when** sums up the whole in words.

A transition is offered only when its conditions are met. If it is refused all the same, because the ticket changed meanwhile for example, the message names what is not met. Organization administrators always meet what is asked of people, never what is asked of the ticket. The values entered on the transition screen do not count: the ticket is judged as it was before.

The Standard workflow of the default configuration has five statuses, To do, In progress, In review, Done and Cancelled, and five transitions: Start (To do to In progress), Send to review (In progress to In review), Reject (back to In progress), Validate (In review to Done) and Cancel (from any status to Cancelled).

### Screens

The **Screens** tab sets the fields shown, in their order, when a ticket is created (**Creation**), viewed (**View**) or moved by a transition (**Transition**). A screen is general, or for one issue type, which then uses it instead of the general one. Drag fields onto the screen or add them from the list, and check the result in **Preview**. The field rules win: a hidden field is not shown, and a required field missing from the screen is added at the end.

### Notifications

The **Notifications** tab says whom each ticket event notifies on the projects using the configuration: the people of the ticket (reporter, assignee, watchers, people mentioned), node roles on the project, groups and members. The events are **Ticket created**, **Ticket assigned**, **Status changed**, **Comment added**, **Someone mentioned**, **Absence conflict** and **Late recurring occurrence**. Whoever makes a change is never notified of it, and each member can mute events in their own preferences.

### Automations

The **Automations** tab lists the rules that act on the tickets by themselves. Each rule says what starts it, the condition the ticket must meet, and what is then done.

| Part | What you choose |
| --- | --- |
| **When** | A ticket is created, a field changes, a status is reached, a comment is added, or a schedule: every day, some days of the week, or a day of the month, at a time of the organization's time zone. |
| **If** | A query, as in the search, which the ticket must match. Optional, except for a schedule: it chooses the tickets, 500 at most each time. `currentUser()` is refused, since nobody runs the rule. |
| **Then** | 1 to 10 actions, in order: set or clear a field, take a transition, assign, comment, create a ticket, notify. In the texts, `{ticket}` is the key of the ticket and `{title}` its summary. |

Rules follow the draft of the configuration: a new or changed rule runs once published. The switch of the list is the exception: it turns a rule off or on at once, for every project of the configuration. A schedule whose time has already passed when you publish starts the next day it falls on.

Rules act as **Automation**, which holds no role. A transition restricted to some roles or groups therefore refuses it, and so does one that assigns the ticket to whoever takes it. Fields required by a transition must be filled in, by an earlier action of the rule if needed. If one action cannot be done, none of them is.

**Try on a ticket** tells what a rule would do on a ticket, and why it would fail, without changing or notifying anything. You stand for the author of the change.

The **log** under the list keeps the runs for 30 days:

| Result | Meaning |
| --- | --- |
| **Done** | The actions were done, or the ticket was already so. |
| **Failed** | An action could not be done; the log says which one and why. Nothing changed. |
| **Stopped** | More than 5 rules in a row were starting one another: likely a loop. |
| **Limit reached** | The organization had used all its runs of the hour, 2,000 unless your operator changed it. |

A rule whose condition is not met does not run, and is not in the log. The history of a ticket names the rule behind each change.

### Assign a configuration to a project

The **Projects** tab of a configuration lists the projects using it. **Detach** gives a project its own copy of the configuration: later changes to the original no longer affect it.

To move a project to another configuration, open the project's settings, tab **Configuration**, choose the **Configuration** and select **Move the project**. The project uses the published version of its new configuration at once. Only organization admins and configuration admins can do it; an archived project keeps its configuration until it is restored.

## Workload settings

The **Workload** tab applies to the whole organization:

- **Default capacity**: hours per day of the week for every resource without a capacity period (7 hours Monday to Friday at first).
- **Tolerance**: load accepted above capacity before a day counts as overloaded, from 0 to 100% (0% at first).
- **When an assignment overloads a resource**: **Refuse it** (the default; members with **Force an overload** may override it) or **Accept it with a warning**.
- **Count provisional assignments in the overload check** (on at first).
- **Occurrences created ahead**: how many days ahead each occurrence of a recurring series becomes a ticket, from 7 to 365 (90 at first).

How these settings play on assignments is in [Resources and workload](workload.md) and [Recurring tasks](recurring-tasks.md).

## Forced overloads

The **Forced overloads** tab lists, newest first, every assignment saved beyond a resource's capacity plus tolerance by a member allowed to force it: the date, the ticket, the resource, who forced it and the overloaded days. Each one is also in the ticket's history.

## Themes

The **Themes** tab holds the themes offered to every member of the organization, 50 at most. **New theme** creates one from a main color and an accent (**Simple**), or color by color for the light and dark modes (**Advanced**); colors that would make the text hard to read are refused. **Default theme** is what members who have not chosen a theme see: **Standard**, **Sharp** or one of your themes. Everyone can choose another theme, or create their own in **My account**.

A change is seen the next time a member opens the application. When you delete a theme, those who used it go back to the default; if it was the default, the standard theme replaces it. The request portals keep their own brand color.

## Quotas

The **Quotas** tab shows the limits in force: API requests per minute (for all the organization's tokens and applications together, for each token or application, for each person in the web interface, and for requests without sign-in) and the attachment storage used. Beyond a limit, requests are refused for a moment. The platform administrator sets the quotas: ask them to change one.

## Sources

The **Sources** tab holds the lists kept in other tools, such as customers, sites or products, that feed the fields of the project configurations. Only organization admins see it.

1. Select **Add a source** and choose its **Kind of source**: an **Address that answers JSON**, or a **CSV file**.
2. For an address, enter it, then **Where the list is** in the answer: `data.items` for `{"data": {"items": […]}}`, nothing if the answer itself is the list. If it asks for an authorization, enter the whole **Authorization header**, such as `Bearer …`. For a file, choose it: its first line names the columns.
3. Name the **Key**, the column or property that identifies a value for good, and the **Label**, the one people see.
4. Select **Test**: the first values show, or why the source cannot be read.
5. Choose how often an address is read, then select **Save**.

- A new label renames the value everywhere. A value gone from the source is no longer offered; the tickets that have it keep it, marked **obsolete**. This relies on the key: choose a code, not a name that may change.
- The list shows when each source was last read, and the lines left out. You can read an address at once, or send a new file, from its line.
- When a source cannot be read, its last values stay and the organization admins receive one email. The tab says why and since when; an address is tried again within the hour.
- A source that gives no value at all is taken for a failure: nothing becomes obsolete by accident.
- A source cannot be deleted while a field uses it, in the published version or the draft of a configuration.

## Import

The **Import** tab brings the projects and tickets of a Jira Cloud site or an OpenProject instance into the organization. Nothing is created before you start the import at the last step, and you can leave the page at any time: the import is found again in the tab.

1. Select **New import**, then **Add a connection**, and choose the tool. For **Jira**: the address of the site, the email of an Atlassian account and one of its API tokens, created in the security settings of that account. For **OpenProject**: the address and an API token, created in the access tokens of an account. The import reads what this account sees. **Save and test** lists the projects it reads.
2. Choose the projects (20 at most), then **Read the tickets**.
3. Check the mapping:
   - the **Project configuration** the imported projects use;
   - where each project goes: **A new project**, where the tickets keep their numbers, or **An existing project** of that configuration, where they are numbered after its own;
   - the equivalent of each type and each status, all required;
   - what each field becomes: an existing field, the start date, or **Create this field**. A field to create is added to the configuration, which is then published: it appears in all its projects. Publish or discard the draft of the configuration first;
   - the priorities, and the members the people of the source are. No account is created for someone without a member.
4. **Save and check** shows what the import will do: the tickets and links to create, the tickets left out, and what cannot be represented. Go back with **Change the mapping** as often as needed.
5. **Start the import**. Nobody is notified. At the end, the report gives what was created and links to the projects.

The tickets come with their current state, description, fields, parent and links, not their past history. Their page shows their key at the source, with a link to the original.

Their comments, time entries and files follow, with their original author and date. Someone without a member here is shown by name, followed by "(no account)". Comments are **Internal**, except those the requester saw in a service project of Jira, which are **Public (portal)**. The report lists the comments and time kept for some people at the source, internal comments of OpenProject included: here, everyone who sees the ticket sees them. Files are copied last, and each can be downloaded once the antivirus has scanned it. A file that is too large, or beyond the storage quota, is left out and listed in the report.

With OpenProject:

- The work packages of subprojects are not read with their parent project: choose each of them.
- The hierarchy follows the parent types your configuration allows. OpenProject accepts any, such as a task under a feature: allow it in the issue types of the configuration first, or the ticket is created without its parent, as the report says.
- "Follows" and "precedes" become dependencies, with their lag. "Includes" and "part of" have no equivalent: they become simple links, listed in the report.
- An account that does not see the time of a project imports none.

An import that stops says why: a token refused, a source that does not answer, a configuration that changed. Once the cause is fixed, select **Resume**: it goes on where it stopped and creates nothing twice. An unfinished import left untouched for 30 days is deleted.

### Import again

While the original tool is still in use, bring what changed there since the last import: select **Import again** on a completed import, in the tab or on its page. The steps are the same, and start from your last choices; each project stays where it is. Only the tickets created or changed at the source since are read.

The **Mapping** step asks what to do with the **tickets changed on both sides**, at the source and here:

- **Report them to me**: nothing changes here, and the next import reports them again;
- **Keep the values here**: they are no longer reported, unless they change again at the source;
- **Take the values of the source**: the changes made here are replaced; the history of the tickets keeps them.

The report lists these tickets in every case, with a link to each. A ticket changed only here stays as it is.

Comments, time entries and files added at the source always come. A comment or a time entry changed here is not replaced, and one deleted here does not come back. Nothing is deleted here when it is deleted at the source.

A ticket left out by an earlier import, for lack of an equivalent for its type for instance, comes once it changes at the source. To bring it earlier, start a **New import** of its project into the existing project: the tickets already imported are left as they are.

The **Import** tab lists the past imports with the tickets each created, updated, found in conflict or left out, and why one stopped.

## Export

The **Export** tab puts all the data of the organization in one archive: projects (confidential ones included), tickets, comments, attachments, workload, time entries, members and settings, in an open format (JSON). Passwords, tokens and other secrets are left out.

1. Select **Export the organization**. The archive is prepared in the background: you can leave the page.
2. An email tells you when it is ready. Back in the **Export** tab, select **Download**.

The last archive can be downloaded for 7 days by every organization admin, then it is deleted; a new export replaces it. It holds personal data: keep it in a safe place. Its content is described in [Exporting an organization](../operations/organization-export.md).

## Service accounts

A service account lets an automation (an ERP import, a CI pipeline) call the API under its own name, rather than with a member's personal token. It never signs in to the application, and what it does shows under its name in the history.

1. In **Service accounts**, select **New service account**: a **Name**, a **Description** and a **Role in the organization**, which limits the scopes of its tokens.
2. Grant it roles on the nodes it works on, from their **Effective access** card, as for a member.
3. Select **Tokens**, then **New token**: a name, its scopes and its last day. Copy the value at once: it is shown only once.

Disabling a service account refuses its tokens from their next call; you can enable it again later. Revoking a token cannot be undone. Personal tokens are described in [API and AI assistants](integrations.md).
