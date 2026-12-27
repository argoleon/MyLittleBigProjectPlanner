# Time tracking

You log the time you spend on tickets, with a date, a duration, a comment and whether it is billable, and you re-estimate the work that remains. The time spent shows on each ticket, your own time shows week by week under **My time**, and the remaining work feeds the burndown of boards estimated in hours. This page explains how to log, change and review time, and how remaining work is kept up to date.

En français : [Suivi du temps](../../fr/user-guide/time-tracking.md)

## Who can do what

| Action | Who |
| --- | --- |
| Read the time logged on a ticket and its total | Whoever sees the ticket |
| Log time on a ticket, for yourself | Members with **Log time** on the ticket's project (in the default roles: **Contributor**, **Project manager** and **Node admin**) |
| Re-estimate the remaining work | Members with **Log time** or **Edit** on the project |
| Change or delete an entry | Its author, while they still hold **Log time** there; members with **Administer the node** on the project, and organization admins, for anyone's entry |

Organization admins hold every permission. You always log time for yourself: nobody logs time on behalf of someone else.

## Log time on a ticket

1. On the ticket's page, select **Log time**.
2. Set the **Date** you worked. It is today by default and cannot be in the future.
3. Type the **Duration**, from 1 minute to 24 h (see [Durations](#durations)).
4. Add a **Comment** if useful, for example "Review with marketing".
5. Turn on **Billable time** if the time counts toward what is billed to the customer.
6. If you may re-estimate it, check the **Remaining work** (see below).
7. Select **Save**.

The dialog shows the **Time spent on this ticket once saved**. Logging time records a line in the ticket's activity history.

### Durations

A duration can be typed in several ways. All of these mean an hour and a half:

| Typed | Read as |
| --- | --- |
| `1h30` | 1 hour 30 minutes |
| `1.5` | 1.5 hours |
| `1,5` | 1.5 hours (decimal comma) |
| `90m` | 90 minutes |
| `1:30` | 1 hour 30 minutes |

A plain number is a number of hours: `2` is two hours. Durations are kept in minutes and shown as hours and minutes.

### Limits

- **24 h per person per day**: all your entries on one date, across every ticket, add up to 24 h at most. Beyond, the entry is refused with "Your time on this day would exceed 24 h."
- **No future dates**: time is logged up to your today, in your time zone, not ahead.
- The date is a calendar day, without time zone: an entry made on Monday stays on Monday for every reader.

## Time spent on a ticket

The ticket's details show its **Time spent**. The **Time spent** tab lists its entries, the latest work date first, with their author, date, duration, comment and **Billable** mark, and the totals: **Time spent** and **of which billable**. An entry made through the API or an AI assistant is marked "via the API" or "via MCP". An entry whose author's account no longer exists shows **Former member**.

If you may change an entry, the buttons beside it change it (**Change the time logged**, same fields) or delete it, after confirming. A deleted entry no longer counts in the ticket's time spent.

## Remaining work

**Remaining work** is a field of every ticket, in hours: your estimate of what is left to do. The burndown of a Scrum board estimated in hours relies on it (see [Boards and sprints](boards.md)). It is different from the **Original estimate**, the initial estimate that such a board sums in its columns and sprints.

There are two ways to update it:

- On the ticket's page, next to **Remaining work**, select **Re-estimate the remaining work**, type the new value, and save it.
- When you log time, the **Remaining work** field of the dialog is filled with the current remaining work minus the time you are logging, never below zero. Keep it, or type another value. A ticket not estimated yet stays without remaining work unless you type one.

Each change is kept in the ticket's history, which the burndown replays day by day.

## My time

![My time: the current week with its total and billable time, and the entries of each day with their ticket, comment and duration](images/time.png)

Select **My time** in the navigation to review the time you logged, week by week (Monday to Sunday), on the tickets you see.

- **Previous week** and **Next week** move between weeks; **This week** comes back to the current one.
- The header gives the **Week total** and the **Billable** time.
- Entries are grouped by day, each day with its total. Each entry shows its **Ticket** (a link to it), its comment, its duration and whether it is billable.
- The buttons of an entry change or delete it, as on the ticket.

To log new time, open the ticket: **My time** does not create entries.

## Time logged by integrations

Time can also be logged through the REST API and by AI assistants connected through MCP, with the same rules: for the person whose token is used, 24 h per day at most, no future dates. See [API and AI assistants](integrations.md), the [API guide](../api-guide.md) and the [MCP server](../mcp.md).

## What time tracking does not do

The time you log is not your workload. Workload is planned through assignments of resources to tickets, in hours per day, and compared with capacity (see [Resources and workload](workload.md#assignments)). Time logging records what was spent, after the fact.
