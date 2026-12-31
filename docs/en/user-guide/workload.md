# Resources and workload

How work is planned on people: resources and teams, their capacity and calendars, absences, assignments of resources to tickets, the workload heatmap, the availability search and overloads. Everything here is under **Workload** in the navigation, except assignments, which are made on a ticket's page.

En français : [Ressources et charge](../../fr/user-guide/workload.md)

## Who can do what

| Action | Who |
| --- | --- |
| See resources, teams, calendars, absences, the heatmap and availability | Every internal member |
| Create and change resources, teams, capacity periods and calendars | Organization admins and resource managers |
| Declare an absence | The person linked to the resource, organization admins and resource managers |
| Assign resources to a ticket | Roles with the **Assign resources** permission on the ticket's project |
| Force an overload | Roles with the **Force an overload** permission on the ticket's project |
| Change the default capacity, the tolerance and the overload mode | Organization admins (**Administration** › **Workload**) |

**Resource manager** is an organization role, given to a member in [Administration](administration.md). Of the default node roles, **Project manager** and **Node admin** hold both assignment permissions; see [Portfolios, programs and projects](projects.md) for how roles are granted on a node.

## Resources

A resource is what work is planned on. It is separate from the user account:

- a **Person**, linked to a member's account (the resource then shows the member's name), or without an account, for a subcontractor who never signs in;
- a **Generic resource**, an unnamed role such as "Rust developer", replaced by a person later.

A member is linked to one resource at most. When a member leaves the organization, their resource stays, unlinked and inactive, under the name it showed. Resources are never deleted: an inactive resource is no longer offered for new assignments.

### Create a resource

1. Open **Workload** › **Resources** and select **New resource**.
2. Choose the **Type**: **Person** or **Generic resource**.
3. For a person, search the **Linked account** by name or email; for a person without an account, leave it empty and enter the **Name**. For a generic resource, enter the **Role**.
4. Optionally enter a **Job title** and a **Site**: the site decides which public holidays and closures apply (see [Calendars](#calendars)).
5. Select **Create**.

The list filters by type (**People**, **Generic**) and status (**Active**, **Inactive**), and searches by name or job title.

### A resource's page

![The page of Emma Hughes, designer: details, absences, capacity over the next four weeks and weekly capacity](images/resource.png)

Open a resource to see its details and three tabs:

- **Capacity and calendar**: its **Absences**, the **Capacity over the next 4 weeks** (hours available after public holidays, closures and absences), its **Weekly capacity** periods and a month calendar of worked, closed and holiday days.
- **Assignments**: the tickets it works on, grouped by project, with their periods and load. **Show past assignments** adds the finished ones. Time on tickets you are not allowed to see is grouped under **Busy**, with only its periods and hours.
- **Recurring tasks**: the series it takes part in (see [Recurring tasks](recurring-tasks.md)).

Members find their own resource from their account page, through **My absences**.

### Replace a generic resource with a person

On a generic resource's page, **Replace with a person** moves its assignments to a person from today on; days before today stay on the generic resource. The dialog lists what moves and checks the person's capacity first. Tick **Deactivate … afterwards** to retire the generic resource at the same time, then select **Replace**.

## Teams

Teams group resources to filter the heatmap, the availability search and dashboard gadgets. A resource can belong to several teams. You never assign a team: assignments always target a resource.

Under **Workload** › **Teams**, **New team** asks for a name (in each language) and a description. On a team's page, **Add a resource** adds members, and the **Load and capacity** card shows the team's planned load against the capacity of its active members, by week or month. Deleting a team keeps its resources and their assignments.

## Capacity

A resource's capacity is the hours it can work each day. It is also the maximum load of that day.

- The **Weekly capacity** gives hours per weekday, which covers part time: for example 7 h Monday to Thursday and 3.5 h on Friday. A day at 0 h is not worked.
- Capacity is historized: **New period** adds a period that applies **From** a date until the next one, with an optional **Label** such as "Part time 80%". A period that starts after today shows as planned.
- Without any period, the **Organization default** applies. It is set by organization admins.

The capacity of a day is the weekly hours, minus public holidays and closures, minus absences.

## Calendars

Calendars hold public holidays and dated exceptions. Under **Workload** › **Calendars**:

- the **Organization calendar** applies to every resource without a site;
- each **Site** (created with **New site**) applies to the resources attached to it.

Each calendar has a set of **Public holidays**: **France**, **France, Alsace-Moselle** (with Good Friday and St Stephen's Day), **No public holiday**, or for a site **Same as the organization**. Holidays are computed for every year. On a calendar's page, **Add an exception** records a **Holiday added**, a **Closed** day (a closure or a bridge day) or a **Worked** day that cancels a public holiday.

A resource can also have its own exceptions, entered on its month calendar by a manager. The closest level decides: the resource's exceptions, then its site's, then the organization's. How calendars affect ticket dates is described in [Planning and Gantt](gantt.md).

## Absences

**Declare an absence** on a resource's page, with:

- a **Kind**: **Leave**, **Training** or **Other absence**;
- a **First day** and a **Last day**, both included; **Starts at noon (the morning is worked)** and **Ends at noon (the afternoon is worked)** make half days, each removing half of that day's capacity;
- an optional **Comment**, which only the person and the managers read.

Absences of a resource never overlap. Every internal member sees their dates and kind.

What an absence does to assignments depends on their mode. A percentage assignment drops to 0 on that day. Hours per day and total effort stay where they are and become a conflict: the ticket shows "7 h to reschedule: the resource is away" with the days, and the absence shows the hours in conflict. Nothing is moved automatically; the conflict goes once the segment or the absence changes. The project is told through the **Absence conflict** notification event of the project's notification rules (see [Administration](administration.md)).

## Assignments

An assignment links a resource to a ticket. It is made on the ticket's page, in the **Assignments** card, which shows the planned total and every resource assigned.

### Assign a resource to a ticket

1. On the ticket, select **Add a resource**.
2. Choose the **Resource**, by name or job title.
3. Describe the work in one or more **Segments**. Each has a period and a mode:

   | Mode | Example | Load on a day |
   | --- | --- | --- |
   | **Percentage** | 50% from 3 to 14 March | That share of the day's capacity: 50% of a 3.5 h Friday is 1.75 h, a public holiday is 0 |
   | **Hours per day** | 2 h a day from 3 to 14 March | Those hours, on each working day |
   | **Total effort** | 40 h from 3 to 28 March | The hours spread evenly over the working days |

   **Add a segment** chains another period, for example 4 h a day in the first week then 2 h a day in the second.
4. Tick **Provisional assignment** for a tentative booking.
5. Check the load preview, then select **Save**.

The load preview shows, for each day, the **Capacity**, the **Existing load**, **This assignment** and the **Total**, overloaded days highlighted.

Rules to know:

- Segments never overlap and stay within the ticket's start and due dates, when it has them. If the ticket's dates change later, the ticket says that some segments fall outside them; nothing is blocked.
- A resource has one assignment per ticket: a new period is a new segment of it.
- Several resources can work on the same ticket, each with their own assignment. The ticket's load is their sum.
- To book someone on a project without a specific task, create a ticket for that activity and assign them to it.
- Moving a ticket in the Gantt offers to shift its assignments (see [Planning and Gantt](gantt.md)).

### Provisional assignments

A provisional assignment is hatched in the heatmap. Whether it counts in the overload check is an organization setting (it counts by default). **Confirm** makes it firm; if confirming would overload the resource, the same overload rules apply.

## The workload heatmap

![The workload heatmap of the web team by week: the load of each member as a percentage of their capacity, and a week of absence](images/heatmap.png)

**Workload** › **Heatmap** shows the active resources by period, colored by their occupation rate: **Under 40%**, **40 to 70%**, **70 to 95%**, **95 to 100%**, and **Overload** beyond the capacity plus the tolerance. Provisional load is hatched, absences are marked, and time on tickets you do not see counts as confidential.

- **Scale**: **Day** (four weeks), **Week** (eight weeks) or **Month** (six months). The arrows move a whole screen back or forward; **Today** comes back.
- **Team** keeps the members of one team.
- **Portfolio, program or project** keeps the resources with load on that node in the period. Their whole load is still shown, and the details mark the tickets of the filter as **In the filter**.
- **Include provisional** (on by default) counts provisional assignments.

The line above the grid sums up the number of resources, the period and the number of overloads.

Select a cell to see what makes up the load: the **Capacity**, **Planned** and **Gap** totals, then each ticket with its segments, upcoming occurrences of [recurring tasks](recurring-tasks.md), and any overload forced on that period.

With the keyboard, the arrows move between cells, Home and End go to the ends of the row, and Enter opens the details. The **Table** view shows the same data as an accessible table.

The heatmap stays up to date on its own: when someone changes an assignment, an absence, a capacity, a calendar or a recurring task, the cells follow within a few seconds. The cell you are on, the open details and the scroll position do not move.

The same load and capacity, summed up, appear on a team's page and on the page of a portfolio, program or project, in the **Load and capacity** card.

## Find who is available

**Workload** › **Availability** answers questions such as "who has 3 free days next week in the web team?".

1. Choose the **Period** (92 days at most) and optionally a **Team**.
2. Choose what you are **Looking for**: **Free days** (working days entirely free, not necessarily in a row) or **Free hours** (capacity left over the period), and enter **At least**.
3. Select **Search**.

Results list the resources with the most free time first, with their free days and planned load. Absences, public holidays and closures are deducted; the overload tolerance is not counted as free time. **See in the heatmap** opens the resource's load.

## Overloads

When an assignment is saved, each day it adds load to is compared with the resource's capacity plus the organization's tolerance (0% by default). A day the assignment does not add to never blocks it. Organization admins choose what happens in **Administration** › **Workload**:

- **Refuse it** (the default): the assignment is not saved, and the message lists the days concerned, such as "Capacity exceeded — Mon 14 Apr: 9 h planned for 7 h available (+2 h)". Reduce its segments, or, if your role has **Force an overload**, select **Force overload**.
- **Accept it with a warning**: the assignment is saved and flagged.

An overloaded assignment shows an **Overload** badge on the ticket, with the days concerned. A forced overload is traced in the ticket's history and in **Administration** › **Forced overloads**, which organization admins read; the heatmap details say who forced it and when.

The check takes the future load of recurring tasks into account, and two people assigning the same resource at the same time cannot overload it between them.
