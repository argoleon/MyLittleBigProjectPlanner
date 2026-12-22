# Recurring tasks

A recurring task is a series that repeats on a schedule: a weekly meeting, a monthly report, a daily check. Each occurrence becomes a real ticket of the project, and the series' future load counts in the workload even before its tickets exist. A series can also take place at a fixed time, which books a time slot for its resources. This page explains how to create a series, how its occurrences become tickets, how to change or delete it, and what happens to missed occurrences.

En français : [Tâches récurrentes](../../fr/user-guide/recurring-tasks.md)

## Who can do what

| Action | Who |
| --- | --- |
| See a project's series and their occurrences | Whoever sees the project |
| Create, change or delete a series | Members with both **Create a ticket** and **Assign resources** on the project (in the default roles: **Project manager** and **Node admin**), and organization admins |
| Create a series that overloads a resource, in blocking mode | Those who also hold **Force an overload** |

## Where series are

- On a project's page, the **Recurring tasks** card lists its series, each with its rule, its period and its resources. Select one to open its page.
- On a resource's page, the **Recurring tasks** tab lists the series it takes part in (see [Resources and workload](workload.md)).
- On an occurrence's ticket, a badge names the series and the occurrence's date, with the series' actions.

## Create a recurring task

1. On the project's page, in the **Recurring tasks** card, select **New recurring task**.
2. Give the **Title** and the **Type** of the tickets to create.
3. Set the rule:
   - **Frequency**: **Every day**, **Every week**, **Every month** or **Every year**, and **Every** *n* days, weeks, months or years (1 to 99).
   - **Start**: the first day of the series.
   - Weekly: the **Days** of the week, for example Monday and Thursday.
   - Monthly: on the same day of the month as the start (**On day 15**), or on the same weekday of the month (**On the second Tuesday**; the last one when the start is after the 28th).
   - **End**: **Never**, **On a date** (the **Last day**), or **After a number of occurrences** (1 to 1,000).
4. Choose what happens **If the day is not a working day**: **Move to the next working day** (the default), **Move to the previous working day**, or **Skip the occurrence**.
5. Choose what happens **If an occurrence is missed** (see [Missed occurrences](#missed-occurrences)).
6. Give the **Duration of an occurrence**, such as `3h`, `1h30` or `90m`, or turn on **Fixed time** (see [Time-slot bookings](#time-slot-bookings)).
7. Add the **Resources** who take part. The first one's calendar decides the working days, marked **(calendar)**; without resources, the organization's calendar does.
8. Check the preview and select **Create the series**.

### The preview

While you fill the form, **Next occurrences** lists the coming dates, with the generated rule (in the RFC 5545 RRULE format). Each date shows:

- **Moved from** a date, when a non-working day moved it;
- **Over capacity**, when it takes a resource beyond its capacity;
- **Overlaps** another booking, for a fixed-time series.

To skip one date, select the button to remove it: it joins the **Removed** list, from which **Restore** brings it back.

Under the list, a line tells the result of the capacity check, for example "Capacity checked over 12 months: no conflict." The check covers the whole series up to its end, or 12 months for a series without end.

### Capacity and overloads

A series loads its resources like an assignment does, and the same overload rules apply (see [Resources and workload](workload.md#overloads)):

- In blocking mode, a series that overloads a resource is refused. The dialog lists the **Conflicting days**; change the resources, days or duration, or, if you may force overloads, select **Create anyway**.
- In warning mode, the series is created and the overloaded days count in the workload.

## How occurrences become tickets

The occurrences become tickets ahead of time, over a rolling window: 90 days by default. An organization admin sets it between 7 and 365 days under **Occurrences created ahead**, in the workload settings (see [Administration](administration.md#workload-settings)). Beyond the window, the load is computed from the series, so that the heatmap and the overload check see it.

Each occurrence ticket:

- belongs to the series' project, with its title, type and priority;
- has the occurrence's day as its start and due date;
- is assigned to the member linked to the series' first resource, if any; its reporter is whoever created the series;
- gives each resource an assignment of the occurrence's duration on that day. The assignment is provisional when it would overload the resource, and none is made on a day the resource does not work.

Past occurrences are never created. A ticket of an occurrence is a normal ticket: comment on it, log time on it, move it through its workflow.

## The page of a series

![The Weekly team meeting series: every week on Monday, from 9:30 to 10:00, its resources, and its upcoming occurrences with their tickets](images/recurring-series.png)

The page of a series shows how it **Repeats**, its **Period**, its **Fixed time** or **Duration**, its non-working day and missed occurrence choices, its **Resources** and its **Time zone**. Below, **Upcoming occurrences** and **Past occurrences** list each date with its ticket, status and assignee. An occurrence can be marked **Late**, **Not done** or **Detached**.

The series is computed in its time zone, that of the member who created it: a daylight saving change never moves its days or times.

## Change or delete a series

Select **Change** or **Delete…** on the series' page, or **Change the series…** or **Delete occurrences…** from an occurrence's badge on its ticket. A change opens the same form; **Save the changes…** then asks which occurrences it applies to:

| Choice | Effect |
| --- | --- |
| **This occurrence only** | Its ticket takes the new values and is detached from the series. Deleted, its date leaves the series. |
| **This one and the following ones** (or **The occurrences from a day on**, from the series' page) | The series ends the day before; a change starts a new series with the new values from that day. |
| **All occurrences** | The series takes the new values; deleted, it is removed. |

In every case:

- Past and completed occurrences never change, nor those already edited on their own (detached).
- An open occurrence the new rule no longer holds is deleted if nobody worked on it; otherwise it is kept, detached from the series.
- Missing occurrences are created with the new values.

## Missed occurrences

An occurrence is missed when its day has passed and its ticket is still open. Each series chooses what happens:

- **Keep it open, marked late, and alert its assignee** (the default): from the day after, the occurrence shows **Late** and its assignee is notified once.
- **Close it as not done when the next one comes**: once the next occurrence's day has come, the missed one is closed and shows **Not done**.

"The day after" is counted in the series' time zone.

## Time-slot bookings

Turn on **Fixed time** to give occurrences a time of day instead of a duration:

- A weekly series has one slot per day of the week it repeats on, for example Monday 9:00–12:00 and Thursday 14:00–18:00.
- A daily, monthly or yearly series has one slot for **Every occurrence**.

Each occurrence books its slot for each resource, and loads the resource's day with the slot's length. An occurrence moved off a non-working day keeps its time.

Two bookings of the same resource cannot overlap. The preview lists each overlapping slot with the booking it overlaps and its resource. Such a series cannot be saved, even by forcing: change the time or the resources, or remove the occurrence.

Without a fixed time, an occurrence is a duration within its day, counted only in the daily load.
