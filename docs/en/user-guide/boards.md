# Boards and sprints

A board shows the tickets of a query in columns that follow their workflow. A Kanban board is a continuous flow; a Scrum board also plans its tickets in sprints from a backlog, and reports their burndown and velocity. This page explains how to create and configure a board, move cards, plan and run sprints, and read the reports.

En français : [Boards et sprints](../../fr/user-guide/boards.md)

## Who can do what

A board belongs to a node of the hierarchy: a portfolio, a program or a project. Whoever sees the node sees the board, and each member only sees the tickets they may see on it.

| Action | Permission needed on the board's node |
| --- | --- |
| Open the board, filter it, read the backlog and the reports | View |
| Move a card to another column | Moving a card runs a workflow transition: the transition's own rules apply |
| Create, configure or delete a board | **Manage boards** |
| Reorder cards, plan the backlog, create, start, close and delete sprints | **Manage sprints** |

In the default roles, **Project manager** and **Node admin** hold both permissions; **Contributor** and **Reader** do not. Organization admins can do everything. See [Administration](administration.md#roles) for roles, and [Portfolios, programs and projects](projects.md) for access on a node.

A board on an archived node is read-only: the subtitle shows **Archived: read-only**.

## Find a board

Select **Boards** in the navigation. The page lists the boards you see, grouped by node, each with its filter. From a node's page, the **Boards** button opens the boards of that node only; **All boards** brings back the full list.

## Create a board

1. On the **Boards** page, select **New board**.
2. Choose the **Portfolio, program or project** the board belongs to. Only the nodes where you can manage boards are offered.
3. Choose the **Kind**: **Kanban** or **Scrum**. The kind cannot be changed afterwards.
4. Give it a **Name** and a **Filter**: a query of the search language, for example `project = WEB`. Left empty, the board shows every ticket you may see. See [Search and filters](search.md) for the language.
5. Choose the **Estimation**: **Story points** or **Hours (original estimate)**, and the **Swimlanes when it opens**.
6. Select **Create the board**.

A new board starts with one column per status category (To do, In progress, Done) and two quick filters, "My tickets" and "Bugs". Change them with **Configure the board**.

## Configure a board

Select **Configure the board** on the board. Besides the name, filter, estimation and swimlanes, you set:

- **Columns**: up to 12. Each column has a name, one or more **Statuses**, and an optional **WIP limit** (work in progress). A status sits in one column at most; the list marks the statuses already **in another column**. Reorder or remove columns with the buttons beside them, add one with **Add a column**.
- **Quick filters**: up to 10, each a **Label** and a **Query** (a clause of the language, without `ORDER BY`), for example `assignee = currentUser()`.

Tickets whose status no column takes stay off the board; the subtitle counts them, for example "2 without a column".

To delete the board, select **Delete the board** in the same dialog. The tickets stay as they are.

## Use a Kanban board

![The Mobile app board: To do, In progress and Done columns with their cards, quick filters and swimlane choice above](images/kanban-board.png)

Each card shows the ticket's key, title, type, priority, assignee, estimate and epic, and **Blocked by** with the keys of the tickets that block it. Each column header shows its count, the total estimate (tickets with no estimate counted apart, for example "2 not estimated") and its WIP limit: **Limit reached** at the limit, **Limit exceeded** beyond it.

Above the columns:

- **Board filter** shows the board's query; **Open in search** runs it in the search.
- **Quick filters**: select a chip to add its clause to the filter; select several to combine them.
- **Swimlanes**: **No swimlanes**, **By assignee** or **By epic**. Cards without an assignee or epic come last.

A board shows the first 1,000 tickets of its filter. A cell shows 20 cards; **Show N more tickets** reveals the rest. On a board of a project, **New ticket** creates a ticket in that project.

Changes made by other members appear on the board as they happen.

### Move a card

Drag a card to another column. The move runs the workflow transition that leads from the ticket's status to a status of that column, with its conditions and validators:

- If the transition asks for fields, its form opens.
- If several transitions lead to the column, a dialog asks which one.
- If no transition can run, the card goes back and a message says why, for example "no transition of its workflow leads from In progress to To do".

With the keyboard, focus a card, open its menu (**Move WEB-12**) and choose **Move to** a column.

### Reorder cards

Cards follow the board's own order, shared with its Scrum backlog when it has one. Tickets that were never ranked come after, in the order of the filter's `ORDER BY`. If you can manage sprints, drag a card up or down within its column, or use **Move up** and **Move down** in its menu.

## Plan sprints on a Scrum board

A Scrum board has three views: **Backlog**, **Active sprint** and **Reports**. It opens on the active sprint when there is one, otherwise on the backlog.

### The backlog

The **Backlog** view lists the open sprints, then the backlog: the board's tickets that are in no open sprint, finished tickets and sub-tasks left out. Sub-tasks follow their parent into a sprint and show as a count on its row. Each list shows its number of tickets and its total estimate.

- **Epics** lists the epics of the backlog's tickets with their progress. Select one to show only its tickets; **Show every ticket** clears it.
- A ticket is in one open sprint at most, across all boards. A sprint planned by another board that holds tickets of this filter shows there with "Planned by the board *name*, read-only here".
- **Closed sprints**, at the bottom, lists the past sprints with what they committed to and completed. **See its scope** shows each ticket, whether it was **Committed** or **Added later**, and its outcome.

### Create a sprint and plan it

1. Select **Create a sprint**. Its **Name** is optional: left empty, it is named after the project, for example "WEB Sprint 5". The **Goal** and **Dates** are optional at this stage (both dates, or none).
2. Drag tickets from the backlog to the sprint, or open a ticket's menu (**Plan WEB-12**) and choose **Move to** the sprint. The same menu offers **Move to the backlog**, **Move to the top**, **Move up**, **Move down** and **Move to the bottom**.

Adding a ticket to the active sprint, or taking one out, asks for confirmation: the change is recorded for the burndown.

**Edit the sprint** and **Delete the sprint** are in the sprint's actions menu. Only a sprint not yet started can be deleted; its tickets go back to the backlog.

### Start a sprint

A board has one active sprint at a time. Select **Start the sprint** on a planned sprint, check its name and goal, and give its **Start** and **End** dates, which are required. Its tickets, with their estimates at that moment, become the scope it commits to.

### Run the active sprint

![The Website sprints board on its active sprint, Sprint 4, with its dates, days left, goal and columns](images/scrum-board.png)

The **Active sprint** view shows the sprint's tickets in the board's columns, under a header with its dates, the days left and its goal. Cards move and reorder as on a Kanban board, with the same quick filters and swimlanes.

### Close a sprint

1. Select **Close the sprint**, in the active sprint view or in the backlog.
2. The dialog counts the done and unfinished tickets. Under **Move the unfinished tickets to**, choose **The backlog**, **A future sprint** of the board, or **A new sprint**.
3. Select **Close the sprint**.

The sprint keeps the scope it committed to and completed, for the velocity.

## Estimation

Each board estimates in one unit, set in its configuration:

- **Story points**: the ticket's **Points** field.
- **Hours (original estimate)**: the ticket's **Original estimate** field, in hours. The burndown of an hours board relies on the **Remaining work** field instead (see [Time tracking](time-tracking.md)).

Columns, sprints and the backlog show their total, the tickets without an estimate counted apart. Workload always stays in hours, through assignments: see [Resources and workload](workload.md#assignments).

## Reports

The **Reports** view of a Scrum board shows two reports. Each can be read as a **Chart** or as a **Table**.

**Burndown**: what remains to do at the end of each day of a sprint, against the **Ideal** line. Choose the **Sprint**: the active one, or a closed one. What remains is the estimate of the sprint's tickets not done (story points, or remaining work on an hours board). Tickets added or removed, estimates changed and tickets reopened show on the day they happen. The ideal line falls only on working days of the organization's calendar. A sentence under the chart tells where the last known day stands against the ideal line.

**Velocity**: what the last closed sprints **Committed** to and **Completed**, and their **Average**. Choose how many sprints to show (3, 6, 9 or 12; 6 by default). A sprint keeps the unit it started with: if the board's estimation changed since, that sprint shows **Estimated in** its unit and stays out of the chart and the average.

A burndown can also be placed on a dashboard: see [Dashboards](dashboards.md).

## Related

- `sprint IN openSprints()` finds the tickets of open sprints in the search: see [Search and filters](search.md).
- Versions and releases of a project: see [Portfolios, programs and projects](projects.md).
