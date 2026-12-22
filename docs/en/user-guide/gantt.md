# Planning and Gantt

Tickets are planned with a start date and a due date, linked by dependencies, and shown on a Gantt chart over one project or a whole program or portfolio. This page explains the dates of a ticket, milestones, dependencies and their lag, how to read and use the Gantt with the mouse or the keyboard, and how calendars affect planning.

En français : [Planification et Gantt](../../fr/user-guide/gantt.md)

## Dates of a ticket

A ticket has an optional **Start** and **Due** date, set when you create or edit it (see [Tickets](tickets.md)). The due date cannot be before the start date.

Planning dates are calendar days, not instants: a task planned on Monday stays on Monday for every reader, whatever their time zone.

## Milestones

A milestone is a ticket of a milestone type, such as the default **Milestone** type. It lasts one day: its start and due dates, when both are set, are the same day. The Gantt shows it as a diamond. Which types are milestone types is set in the project configuration (see [Administration](administration.md#issue-types)).

## Dependencies

A dependency says that one ticket can only start once another is finished (finish to start). Two link types make dependencies:

| Link on the ticket | Meaning on the Gantt |
| --- | --- |
| A **Blocks** B (B is **Blocked by** A) | A is the predecessor, B waits for it |
| A **Depends on** B (B is **Required by** A) | B is the predecessor, A waits for it |

Dependencies may cross projects.

### Lag

A dependency has a lag in working days of the organization's calendar. With a lag of 0, the successor may start on the first working day after the predecessor ends. A lag of +2 waits two more working days; a negative lag lets the tickets overlap (−1 lets the successor start on the predecessor's last working day). The lag goes from −365 to +365.

On a ticket page, under **Sub-tasks and links**, a dependency shows its lag ("Lag: 2 working days"); the button beside it changes the lag.

### Dependencies not met

Scheduling is manual: nothing moves on its own. When a successor starts before the earliest day its dependency allows, the dependency is not met. The Gantt highlights the dependency and its successor, and lists it above the chart, for example "1 dependency not met", with the earliest day the ticket could start. Move one of the two tickets, or change the lag, to resolve it.

A dependency that would close a cycle is refused.

## Open the Gantt

There are two ways to open it:

- From a node's page, select **Project Gantt**, **Program Gantt** or **Portfolio Gantt**. The Gantt opens on the query of that node, for example `project = "WEB" ORDER BY start`, or `project IN descendantsOf("CX") ORDER BY start` for a program.
- Select **Gantt** in the navigation, type a query in **Tickets to plan** and select **Show**. Without a query, it reruns the last one you ran in this browser.

Any query of the search language works (see [Search and filters](search.md)). The Gantt shows the tickets of the projects you see, at most 5,000; beyond, a message asks you to refine the query.

![The Gantt of the Website redesign project: tickets grouped under the project, bars over several weeks, dependency arrows between them](images/gantt.png)

## Read the Gantt

- On the left, a list with each ticket's **Key**, **Title**, **Start**, **End** and **Assignee**. On the right, the timeline. Both scroll together.
- Tickets are grouped by project, under a summary bar that spans from the project's earliest start to its latest end and shows the share of its tickets done. A project reached twice by the query (through two programs, for example) appears once.
- A bar spans a ticket's dates and shows how far it is: the share of its children done when it has some (an epic, a story with sub-tasks), otherwise 0 % to do, 50 % in progress, 100 % done. A ticket with only one date lasts that day; a ticket without dates has a line but no bar.
- Arrows join the predecessors to their successors.

Above the chart:

- **Scale**: **Day**, **Week** (the default), **Month** or **Quarter**.
- **Today** scrolls the timeline to today.
- **Display**: **Chart** or **Table** (see [The table view](#the-table-view)).

The query, the scale and the display are kept in the page's address, so you can bookmark or share a Gantt. Changes made by other members update the chart in place, and a message says so.

## Reschedule with the mouse

You can change the tickets of the projects where you hold the **Edit** permission and that are not archived.

- **Move** a bar: drag it. Both dates move by the same number of days; the ticket keeps its length.
- **Resize** a bar: drag its start or its end. Only that date changes.

A drag snaps to a day at the Day and Week scales, and to a week at the Month and Quarter scales.

When the moved ticket has assignments, a dialog asks **What moves**:

- **The dates and its assignments**: the assignment segments move too. Under **How the assignments move**, choose **Calendar days** (same weekdays) or **Working days** (as many working days of each resource as the ticket's start moved, skipping weekends, public holidays and days off). The dialog lists the **Assignments moved**.
- **The dates only**: the assignments stay; those left outside the ticket's dates are flagged on the ticket.

Moving assignments requires the **Assign resources** permission; without it, only the dates change. If the move would overload a resource, the dialog says so: depending on the organization's setting, the move is refused (unless you can force the overload), or saved with the overload flagged. See [Resources and workload](workload.md#overloads).

If someone changed the ticket meanwhile, the move is refused and the Gantt shows the ticket as it is now.

## Draw a dependency

Drag the handle just past the end of a bar or a milestone onto another ticket: that ticket becomes the successor. The **New dependency** dialog asks for the **Lag (working days)**; select **Add**. The dependency is saved as a **Blocks** link between the two tickets.

## Use the keyboard

The list on the left is a grid: one row takes the focus at a time, is outlined on the timeline, and is read with its key, title, dates, assignee and dependencies. Select the keyboard button above the chart, or press `?`, to show **Keyboard shortcuts**.

| Key | Action |
| --- | --- |
| ↑ ↓ | The previous or next ticket |
| Page up, Page down | A page of tickets up or down |
| Home, End | The first or last ticket |
| ← → | Moves the ticket a step earlier or later (a day, or a week at the Month and Quarter scales): previewed, not saved yet |
| Shift + ← → | Moves its end date only |
| Enter | Saves the move previewed, as a drop would; with nothing moved, opens the ticket or the project |
| Escape | Puts the ticket back |
| D, Shift + F10, Menu | Its dependencies |

The dependencies dialog of a ticket has two lists: **Waits for** (its predecessors) and **Waited for by** (its successors), with the ones **Not met** marked. Remove one with the button beside it, or select **Add a dependency**: choose whether **The ticket chosen** **Is a predecessor** or **Is a successor**, find it by key or title, and give its lag.

## The table view

**Display** › **Table** shows the same tickets as an accessible table: key, title, start, end, assignee, **Predecessors (lag)** and **Dependencies** not met. If you can edit a ticket, change its start and end dates in place with the date pickers. The table holds thousands of rows and stays fast.

## Calendars and planning

Working days are not the same for everyone. The organization's calendar, the site calendars and each resource's own exceptions are managed under **Workload** › **Calendars** (see [Resources and workload](workload.md#calendars)). In planning, they apply as follows:

| What | Calendar used |
| --- | --- |
| Lag of a dependency, earliest start of a successor | The organization's calendar: the working weekdays of the default capacity, minus its public holidays and closed days |
| Assignments moved by **Working days** | Each resource's calendar: its weekly capacity, the public holidays and closures of its site or of the organization, its own exceptions and absences |
| Ideal line of a sprint burndown | The organization's calendar (see [Boards and sprints](boards.md)) |
| Days of a recurring series | The calendar of the series' first resource (see [Recurring tasks](recurring-tasks.md)) |

Public holidays are computed for every year from a set: **France**, **France, Alsace-Moselle** (with Good Friday and St Stephen's Day) or **No public holiday**. A calendar can add holidays or closed days, or mark a public holiday as worked.

The ticket's own start and due dates are free: you may plan a ticket over a weekend or a holiday. Calendars decide the lag, the load of assignments and the capacity, not the dates you type.
