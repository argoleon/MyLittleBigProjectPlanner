# Portfolios, programs and projects

How your organization's work is organized: portfolios, programs and projects form a hierarchy, each with its own page, indicators and settings. This page explains how to read and build that hierarchy, who has access to what, how to make a project confidential or archive it, and how to manage the versions of a project.

En français : [Portefeuilles, programmes et projets](../../fr/user-guide/projects.md)

## How the hierarchy works

Every element of the hierarchy is a node: a portfolio, a program or a project. Only projects hold tickets. Portfolios and programs group projects and add up their figures.

A node can sit under several parents, within these rules:

| Node | May sit under |
| --- | --- |
| Portfolio | A portfolio |
| Program | A portfolio or a program |
| Project | A portfolio, a program or a project |

A node can also stay at the root, without a parent. A node can never sit under one of its own descendants: the application refuses any link that would create a cycle.

Each node has a key, unique in your organization:

- A project's key, such as `WEB`, prefixes the keys of its tickets (`WEB-12`). It is set at creation and never changes.
- A portfolio's or program's key, such as `DIG` or `PORTF-HR`, names it in queries (`project IN descendantsOf("DIG")`, see [Search and filters](search.md)). It can be changed, but the filters that use it then stop working.

## Browse the hierarchy

Open **Portfolios** in the navigation drawer. The page lists the top of the hierarchy with its aggregated figures. Expand a row to see what sits under it. A node attached to several parents appears under each of them, with the note **Also under:** and the other parents.

| Column | What it shows |
| --- | --- |
| **Name** | The node, with its type |
| **Owners** | The people responsible for it |
| **Health** | **On track**, **At risk** or **Off track**, as its owners set it |
| **Progress** | The share of done tickets, by status category |
| **Planned load** | The hours planned through assignments |
| **Open** | Tickets not done yet |
| **Late** | Open tickets past their due date |

Use **Active** and **Archived** at the top of the page to switch between the active nodes and the archived projects.

You only see the nodes where you have a role, and what sits under them. A confidential project you have no access to shows as **Confidential project**, locked, without its name: its figures still count in its parents.

## A node's page

Click a node to open its page. The breadcrumb at the top shows its parents.

![The page of the portfolio Digital services: its indicators, its load and capacity by month, and the program Customer experience under it](images/portfolio.png)

The page shows:

- Four indicators: **Planned load**, **Consumed capacity** (of the teams assigned), **Open tickets** and **Late tickets**. They cover every distinct project below the node: a project attached to two programs counts once. Archived projects are left out.
- **Load and capacity**: the load planned on its projects against the capacity of their resources, by week or month (see [Resources and workload](workload.md)).
- The table of what is attached to it, with the same columns as the **Portfolios** page.

The buttons at the top lead to the node's Gantt chart (**Portfolio Gantt**, **Program Gantt** or **Project Gantt**, see [Planning and Gantt](gantt.md)), its **Boards** (see [Boards and sprints](boards.md)), the **Team workload** and its **Settings**.

## A project's page

A project's page adds what belongs to a project: the **New ticket** button (see [Tickets](tickets.md)), the **Versions** of the project (see [Manage the versions of a project](#manage-the-versions-of-a-project)) and its **Recurring tasks** (see [Recurring tasks](recurring-tasks.md)).

![The page of the project Website redesign: its dates, buttons, indicators, load and capacity, and the Versions card](images/project.png)

## Create a portfolio, program or project

Organization admins create nodes at the root. Organization admins and the members who administer a node add children under it.

1. At the root: on the **Portfolios** page, select **New node**. Under a node: open its page and select **Add a child**.
2. Choose the **Type**. Under a parent, only the types it may hold are offered.
3. Enter the **Name** and the **Key**: 2 to 10 capital letters and digits for a project (`WEB`), 2 to 20 capital letters, digits and dashes for a portfolio or program (`PORTF-HR`), a letter first.
4. Optionally, set the **Start** and **End** dates and add **Owners**.
5. Select **Create**. The node opens on its settings, to complete it.

Nobody adds a child to an archived project.

## Change a node's details

Open the node, select **Settings**, then the **General** tab. You can change the **Name**, the **Key** (portfolios and programs only), the **Description**, the **Objectives**, the **Start** and **End** dates, the **Health** and the **Owners** (20 at most). Select **Save**.

Organization admins and the members who administer the node change these details.

## Attach a node to other parents

The **Attachments and permissions** tab of the settings lists the node's **Parents** and **Children**.

- To attach the node under another parent, select **Add a parent**, then search for the node by name or key. The nodes it cannot go under show why: already a parent, a type that is not allowed, a link that would create a cycle, or a node you do not administer. You need to administer both nodes.
- Each parent link has a weighting, 100% by default. It only applies to that parent's figures, for example a project shared half and half between two programs. Higher up, the node still counts once.
- To remove a link, select the detach button next to the parent.

## Who has access

Access goes through roles granted on nodes. A role is a set of permissions, defined by your organization admins (see [Administration](administration.md)). A role granted on a node applies to the node and to everything below it. With several parents, you get every role that reaches you through any of them: permissions only add up, nothing denies access.

The permissions are:

| Permission | Lets you |
| --- | --- |
| **View** | See the node, its tickets and its boards |
| **Create a ticket** | Create tickets in the project |
| **Edit** | Change tickets, run their transitions, link them, attach files |
| **Comment** | Write comments |
| **Log time** | Log time on tickets |
| **Assign resources** | Assign resources to tickets |
| **Force an overload** | Confirm an assignment that overloads a resource |
| **Manage sprints** | Plan, start and close sprints, rank tickets |
| **Manage boards** | Create, configure and delete boards on the node |
| **Manage versions** | Create, release, archive and delete the project's versions |
| **Manage members** | Grant and revoke roles on the node |
| **Administer the node** | Change the node, add children, attach it, archive it |

A new organization starts with four roles, which its admins may change: **Reader** (view), **Contributor** (view, create a ticket, edit, comment, log time), **Project manager** (the contributor's permissions, plus assigning resources, forcing an overload and managing sprints, boards and versions) and **Node admin** (every permission). Organization admins see and manage every node, whatever their roles.

### Grant or revoke a role

The members who hold **Manage members** on a node see the **Effective access** card in the **Attachments and permissions** tab. It lists everyone who has a role there: the roles granted on the node itself, and those inherited from a parent, with where they come from.

1. Select **Add**.
2. In **Member or group**, search by name or email.
3. Choose the **Role**, then select **Grant**.

The role applies to the node and to everything below it from the next page you open. To revoke a role granted on the node, select the cross next to it. An inherited role is revoked on the node it comes from.

## Make a project confidential

A confidential project blocks inherited access: only the people with a role granted on the project itself reach it. In the lists of its parents, it appears as **Confidential project**, without name or detail, and its figures still count in their totals.

Organization admins and the members who administer the project turn on **Confidential project** in the **Confidentiality** card of the **Attachments and permissions** tab. A member who is not an organization admin needs a role granted on the project itself first: the application refuses a change that would lock them out.

## Change a project's configuration

The **Configuration** tab of a project shows the project configuration it uses: its issue types, fields, workflows, screens and notifications. Organization admins and configuration admins choose another one in **Configuration** and select **Move the project**. The project uses the published version of the new configuration at once. Building configurations is described in [Administration](administration.md).

## Archive or restore a project

A finished project can be archived from the **Archiving** tab of its settings. An archived project:

- becomes read-only: neither it, its links nor its tickets can be changed;
- leaves the active lists and the figures of its portfolios and programs;
- keeps its history, and can be restored at any time.

Organization admins and the members who administer the project select **Archive the project**, then confirm. Its sub-projects are archived first. To find an archived project, select **Archived** on the **Portfolios** page, open it, then select **Restore the project** in the same tab. If its parent project is archived, restore that one first.

## Manage the versions of a project

The **Versions** card of a project's page lists its versions, with their status, date and progress (the share of their tickets that are done). Archived versions stay hidden until you turn on **Show archived**. Everyone who sees the project reads the versions and their release notes; the members with **Manage versions** change them.

| Status | Meaning |
| --- | --- |
| **Planned** | Not released, no ticket started yet |
| **In progress** | Not released, some tickets started or done |
| **Released** | Released on its date |
| **Archived** | Kept, out of the list |

- **Create a version**: select **New version**, enter its **Name** (unique in the project, for example `2.1`), a **Description** and a planned **Release date** if you know it, then select **Create**.
- **Put tickets in a version**: on the ticket's page, change its **Fix versions** (see [Tickets](tickets.md#fix-versions)). A ticket can be in several versions of its project, for a fix and its backport.
- **Release a version**: in the version's menu, select **Release**. Set the **Release date** (today by default). If tickets are still open, choose **Leave them in this version** or **Move them to another version** and pick it among the unreleased versions. Select **Release**. **Unrelease** undoes it.
- **Read the release notes**: select **Release notes**. They list the done tickets grouped by type, in the language you choose in **Language of the release notes**. **Copy as Markdown** copies them for a changelog or an email.
- **Archive** hides a version you no longer need; **Unarchive** brings it back. **Delete** removes the version from its tickets, which cannot be undone.

Tickets find their versions with the query `fixVersion = "2.1"` (see [Search and filters](search.md)).
