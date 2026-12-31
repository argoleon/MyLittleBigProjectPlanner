# Dashboards

A dashboard gathers on one page the gadgets you need to see at a glance: your tickets, the results of a query, counters, charts, a sprint burndown or a team's workload. This page explains how to create a dashboard, add and arrange gadgets, set them up, and share the dashboard with others.

En français : [Tableaux de bord](../../fr/user-guide/dashboards.md)

![The Website launch dashboard: its two counters, Open tickets and Open bugs, and a ring chart of the tickets by status](images/dashboard.png)

## Open your dashboards

Select **Dashboards** in the navigation. The page opens the dashboard you viewed last, or the first one if you have not viewed any yet. The **Dashboard** selector at the top switches between them: it lists **My dashboards** first, then those **Shared with me**.

Under the title, a line says whose dashboard it is when it is not yours, whether you can only read it, and whom it is shared with.

## Choose your home page

**Home**, the first page after signing in, shows one of your dashboards or one shared with you. The choice is yours alone, in each organization.

- With nothing chosen yet, select **Create my home page**: you get a dashboard that lists your tickets, to which you can add gadgets.
- To show another dashboard, pick it in **Dashboard shown here** on **Home**, or open it and select **Use as my home page** in its actions menu. **None** empties the page.

Home is read only: **Open the dashboard** takes you to where you change it. If the dashboard is deleted or no longer shared with you, Home offers to choose another one.

## Create a dashboard

1. Open the dashboard actions menu (the button with three dots, **Dashboard actions**) and select **New dashboard**. When you have no dashboard yet, the page offers the same button.
2. Enter a **Name** (100 characters at most) and select **Create**.

The same menu has **Rename** and **Delete**. Deleting a dashboard deletes its gadgets and cannot be undone.

You can own up to 50 dashboards, each with up to 30 gadgets.

## Add a gadget

1. Select **Add a gadget**.
2. Choose a kind from the catalog.
3. For every kind except **My tickets**, the settings open: fill them in and select **Save**.

The gadget appears at the end of the dashboard. To change its settings later, open its menu (the button next to its title) and select **Settings**. Every kind with settings also takes an optional **Title**; left empty, the gadget shows the name of its kind.

## Gadget kinds

| Gadget | What it shows | Settings |
| --- | --- | --- |
| **My tickets** | Unresolved tickets assigned to you, the most urgent first, with a link to see them all in the search | None |
| **Filter results** | The tickets of a query or saved filter, in a table, a page at a time | **Tickets** (query or saved filter), **Columns** (up to 8), **Rows per page** (5, 10 or 20) |
| **Counter** | How many tickets a query or saved filter finds; selecting the number opens them in the search | **Tickets** |
| **Chart** | Tickets counted per value of a field, in bars or a ring | **Tickets**, **Chart type**, **Count by**, **Values shown** |
| **Sprint burndown** | The burndown of the active sprint of a Scrum board, in points or hours as the board counts | **Scrum board** |
| **Team workload** | A team's occupation rate per resource and week, from this week on, overloads highlighted | **Team**, **Weeks shown** (2 to 12, 4 by default) |

### Where the tickets come from

**Filter results**, **Counter** and **Chart** take their tickets from either:

- a **Query** of their own, written in the query language (for example `project = WEB AND statusCategory != done`); see [Search and filters](search.md);
- a **Saved filter**, which the gadget follows: when the filter changes, the gadget changes with it.

If the saved filter is deleted or no longer shared with you, the gadget says so: choose another source in its settings.

Each reader sees only the tickets they are allowed to see. A gadget shared with a colleague may therefore count fewer tickets for them than for you.

### Chart settings

- **Chart type**: **Bars** or **Ring**.
- **Count by**: a field such as status, type, priority, assignee, project, sprint or a custom field. For a date field, choose the period with **Per** (**Day**, **Week** or **Month**); for a number field, the **Range width**.
- **Values shown**: from 5 to 20; the other values are grouped under "Others".

**Show as a table** displays the chart's figures as a table, for reading them precisely or with a screen reader.

### Sprint burndown and team workload

The **Sprint burndown** follows the active sprint of the chosen board; between two sprints it says that there is no active sprint. **Detail** opens the board's reports (see [Boards and sprints](boards.md)).

The **Team workload** gadget is a small version of the workload heatmap: **Full heatmap** opens the heatmap filtered on the team (see [Resources and workload](workload.md)).

Drawn one column wide or one row high, both gadgets show only their key figure: the remaining work, or the team's average occupation this week and its overloads. Both offer **Show as a table**.

### When tickets change

Gadgets update on their own: when tickets change, they read them again once the burst of changes is over, without reloading the page. The **Team workload** gadget also follows absences, capacities and calendars.

## Arrange the gadgets

Gadgets flow in a grid of four columns, in order. Each gadget is 1 to 4 columns wide and 1 to 3 rows high.

- Drag a gadget by its handle to move it.
- Or open its menu: **Move earlier** and **Move later** change its place, **Wider**, **Narrower**, **Taller** and **Shorter** its size, **Remove** takes it off the dashboard.

The menu works with the keyboard, and every move or resize is announced to screen readers.

The layout is saved as you go. If the dashboard was changed elsewhere in the meantime (in another tab, or by an editor), your change is not saved: the page says so, and **Reload** shows the current state.

## Share a dashboard

A dashboard starts private: only you see it.

1. Select **Share**.
2. In **Share with**, find a member, a group, a team, or everyone in the organization.
3. Choose the **Role**: **Can view** or **Can edit**.
4. Select **Share**.

The dialog lists the current shares under **Shared with**: you can change a role or stop sharing there.

| Role | Can do |
| --- | --- |
| Owner | Everything, including deleting the dashboard |
| **Can edit** | Add, set up, move and remove gadgets, rename the dashboard, and share it |
| **Can view** | Read the dashboard; no edit control is shown |

When a reader is reached by several shares (for example as a member and through a team), the strongest role wins. Only the owner deletes a dashboard; an organization admin can also delete a shared one, for example when its owner has left.

When a dashboard is no longer shared with you, it says it is no longer available, and **Open my dashboards** takes you back to yours.
