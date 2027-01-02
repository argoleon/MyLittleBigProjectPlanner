# Search and filters

The **Search** page finds tickets across every project you can see, with a visual builder or a query language. The same language feeds boards, the Gantt chart, dashboards, the API and the MCP server. This page describes how to search, the whole query language, saved filters and their sharing, and how to export a list of tickets.

En français : [Recherche et filtres](../../fr/user-guide/search.md)

## Search for tickets

Open **Search** in the navigation drawer. The page has two ways to write a search, chosen with **Builder** and **Query** above the results; the application remembers your choice. Results only ever include the tickets of projects you may see.

![The search page on the website project's tickets: the saved filters on the left, the criteria of the builder, and the tickets in a table](images/search.png)

The number of results shows under the title. The address of the page holds the query: bookmark it or send it to a colleague, who sees the results their own access allows.

### With the builder

The builder offers a row of criteria, joined by AND: **Project**, **Type**, **Status**, **Assignee** (**Me**, or people searched by name), **Priority**, **Due** (**Overdue**, **This week**, **This month**, **No due date**, or a **Custom range…**), **Created** (**Last 7 days**, **Last 30 days**, or a custom range) and **Text contains**. The results follow each change.

The builder writes a query; switch to **Query** to see it and refine it. A query that the builder cannot show, for example one with OR, stays in the editor.

### With a query

In **Query** mode, type the query and press Enter, or select **Search**. Shift+Enter adds a new line.

Suggestions follow your cursor: fields, operators, functions, and values such as statuses, types, projects and people, each with its label in your language. Use the arrow keys to browse them, Enter to accept one and Escape to close them; Ctrl+Space opens them.

Queries use stable identifiers, the same in every language: `status = in_progress`, never the translated label of the status.

## The query language

A query is a list of conditions, then an optional sort:

```
project = WEB AND statusCategory != done ORDER BY due ASC
```

- A condition names a field, an operator and a value: `priority = high`.
- Combine conditions with `AND`, `OR` and `NOT`, and group them with parentheses. `NOT` comes first, then `AND`, then `OR`: `type = bug OR type = task AND priority = high` reads as `type = bug OR (type = task AND priority = high)`.
- Keywords (`AND`, `OR`, `NOT`, `IN`, `IS`, `EMPTY`, `NULL`, `ORDER BY`, `ASC`, `DESC`) and field names are read in any case.
- An empty query finds every ticket you may see.
- A condition on an empty field is false: `assignee != currentUser()` leaves out unassigned tickets, while `NOT assignee = currentUser()` keeps them.

### Operators

| Operator | Meaning | Example |
| --- | --- | --- |
| `=` `!=` | Equal, different | `status = in_progress` |
| `<` `<=` `>` `>=` | Before, after, less, more | `created > -7d`, `priority >= high` |
| `IN (…)` `NOT IN (…)` | One of the values, none of them | `status IN (todo, in_progress)` |
| `~` `!~` | Contains the words, does not | `text ~ "home page"` |
| `IS EMPTY` `IS NOT EMPTY` | Has no value, has one (`NULL` works as `EMPTY`) | `assignee IS EMPTY` |
| `WAS` `WAS IN (…)` | Has the value now, or had it before | `status WAS in_review` |
| `CHANGED` | Changed at least once (see [Search the history](#search-the-history)) | `status CHANGED AFTER -7d` |

### Fields

| Field | Operators | Values |
| --- | --- | --- |
| `key` | `=` `!=` `IN` | Ticket keys: `WEB-12` |
| `project` | `=` `!=` `IN` | Project keys, or `descendantsOf(…)` after `IN` |
| `type` | `=` `!=` `IN` | Type keys: `epic`, `story`, `task`, `bug`, `subtask`… |
| `status` | `=` `!=` `IN` | Status keys: `todo`, `in_progress`, `in_review`, `done`, `cancelled`… |
| `statusCategory` | `=` `!=` `IN` | `todo`, `in_progress`, `done`, whatever the workflow |
| `priority` | all comparisons, `IN` | `highest`, `high`, `medium`, `low`, `lowest` |
| `assignee`, `reporter` | `=` `!=` `IN` `IS EMPTY` | Email addresses, or `currentUser()` |
| `parent` | `=` `!=` `IN` `IS EMPTY` | Ticket keys |
| `summary` | `~` `!~` | Words |
| `description` | `~` `!~` `IS EMPTY` | Words |
| `text` | `~` `!~` | Words, in the summary, the description and the comments |
| `created`, `updated` | all comparisons | Dates and durations |
| `due`, `start` | all comparisons, `IS EMPTY` | Dates and durations |
| `sprint` | `=` `!=` `IN` `IS EMPTY` | Sprint names, or `openSprints()` after `IN` |
| `fixVersion` | `=` `!=` `IN` `IS EMPTY` | Version names: `"2.1"` |
| `late` | `=` `!=` | `true` or `false`: recurring occurrences whose day passed while still open |

`IN` comes with `NOT IN` wherever it is allowed. The keys of types and statuses are those of your project configurations; the suggestions list them.

Custom fields are named by their key, such as `story_points`, and take the operators that fit their kind: `story_points > 3`, `story_points IS EMPTY`. List values are written by one of their labels.

### Values

- A value is a word (`in_progress`, `WEB-12`, `emma.hughes@example.org`) or a text in quotes (`"Website redesign"`, `'2.1'`). Quote a value that holds spaces or other characters than letters, digits and `_ - . @ : /`. Inside quotes, `\` escapes the next character.
- Dates are written `2026-11-20`, or `"2026-11-20 09:30"` in quotes with a time, in your time zone.
- Durations count from now: `-7d` is 7 days ago, `2w` is in 2 weeks. The units are `y` (years), `M` (months), `w` (weeks), `d` (days), `h` (hours) and `m` (minutes).

### Functions

| Function | Stands for | Example |
| --- | --- | --- |
| `currentUser()` | You, whoever runs the query | `assignee = currentUser()` |
| `now()` | This instant | `due < now()` |
| `startOfDay()`, `endOfDay()` | Start or end of today | `updated > startOfDay()` |
| `startOfWeek()`, `endOfWeek()` | Monday or Sunday of this week | `due <= endOfWeek()` |
| `startOfMonth()`, `endOfMonth()` | This month | `created >= startOfMonth()` |
| `startOfYear()`, `endOfYear()` | This year | `due <= endOfYear()` |
| `descendantsOf("KEY")` | A node and every project below it | `project IN descendantsOf("DIG")` |
| `openSprints()` | The sprints under way | `sprint IN openSprints()` |

Days, weeks, months and years follow your time zone. `descendantsOf` takes the key of a portfolio, program or project (see [Portfolios, programs and projects](projects.md)).

### Search the history

`WAS` and `CHANGED` read the history of the tickets.

- `status WAS in_review` finds the tickets in review, and those that were at some point, even if they left it since. `status WAS IN (in_review, done)` accepts several values. For the tickets that were never in review, write `NOT status WAS in_review`.
- `status CHANGED` finds the tickets whose status changed at least once. Add one or more details, in any order, each once: the query then finds the tickets with **one** change that matches them all.

| Detail | Keeps the changes | Example |
| --- | --- | --- |
| `FROM` | That replaced this value, or one of a list | `status CHANGED FROM in_review` |
| `TO` | That set this value, or one of a list | `priority CHANGED TO (high, highest)` |
| `BY` | Made by this person | `assignee CHANGED BY currentUser()` |
| `BEFORE`, `AFTER` | Made before or after a date | `status CHANGED TO done AFTER startOfWeek()` |
| `DURING (…, …)` | Made between two dates, the last day included | `status CHANGED DURING (2026-11-01, 2026-11-30)` |

The history can be searched for `type`, `status`, `priority`, `assignee`, `reporter`, `parent`, `due`, `start`, `fixVersion` and the custom fields. For `summary`, `description` and the formatted text fields, only `CHANGED` is available, without `FROM` nor `TO`. The other fields, and the calculated ones, keep no history: the page says so.

### Search the links

Two functions are conditions of their own, without a field or an operator:

- `linkedTo("WEB-12")` finds the tickets linked to WEB-12. Add a kind of link to keep only those: `linkedTo("WEB-12", blocks)` finds the tickets that block WEB-12.
- `hasLink()` finds the tickets with at least one link, `hasLink(blocked_by)` those blocked by another ticket.

The kinds are `blocks`, `blocked_by`, `depends_on`, `required_by`, `duplicates`, `duplicated_by` and `relates_to`; they read from the tickets found. A ticket moved to another project is also found by its former key. Links to tickets you may not see are left out, as if they did not exist.

The **Link** criterion of the builder writes these conditions for you.

### Sort the results

End the query with `ORDER BY`, then one to five fields, each `ASC` (ascending, the default) or `DESC`: `ORDER BY priority DESC, due ASC`. Tickets without a value come last.

You can sort by `key`, `project`, `type`, `status`, `statusCategory`, `priority` (`DESC` puts the highest first), `assignee`, `reporter`, `summary`, `created`, `updated`, `due`, `start`, `parent`, and by custom fields. Without `ORDER BY`, the newest tickets come first; a text search lists the best matches first.

### Search text

`text ~ "home page"` finds the tickets whose summary, description or one of whose comments holds every word given, in any order. `summary ~` and `description ~` search only there.

- French and English are both understood: `pages` also finds `page`, and accents do not matter.
- A word of 4 letters or more that nobody in your organization ever wrote is treated as a possible typo: it also finds close words already written, such as `navigaton` for `navigation`.

### Examples

| To find | Query |
| --- | --- |
| Your open tickets | `assignee = currentUser() AND statusCategory != done` |
| The website's tickets by due date | `project = WEB ORDER BY due` |
| Everything urgent in the Digital services portfolio | `project IN descendantsOf("DIG") AND priority >= high` |
| The current sprint's unassigned tickets | `sprint IN openSprints() AND assignee IS EMPTY` |
| Bugs reported this week | `type = bug AND created >= startOfWeek()` |
| Open tickets due before the end of the week | `due <= endOfWeek() AND statusCategory != done` |
| Tickets of version 2.1 not done yet | `fixVersion = "2.1" AND statusCategory != done` |
| Tickets you finished in the last 7 days | `status CHANGED TO done AFTER -7d BY currentUser()` |
| Tickets sent back from review | `status CHANGED FROM in_review TO in_progress` |
| Open tickets blocked by another | `hasLink(blocked_by) AND statusCategory != done` |
| Tickets about payment | `text ~ payment ORDER BY updated DESC` |

### When a query is refused

If a query cannot run, the page says why and highlights the part concerned: an unknown field or function, an operator the field does not take, a value it does not accept, a quote never closed, a date written otherwise than `YYYY-MM-DD`. Correct it and search again. A query is limited to 10,000 characters, 200 conditions, 500 values in one list and 5 sort fields.

## Choose the columns and sort

The results table shows **Key**, **Summary**, **Type**, **Status**, **Assignee**, **Priority** and **Due** by default. Use **Columns** to add **Reporter**, **Start**, **Project**, **Created** or **Updated**, or to hide some; the key always stays. Your choice is kept on this device.

Click a column header to sort by it: the query's `ORDER BY` changes with it. A ticket marked **Late** is a recurring occurrence whose day has passed (see [Recurring tasks](recurring-tasks.md)).

To change the selected tickets together, tick them: see [Change several tickets at once](tickets.md#change-several-tickets-at-once).

## Saved filters

A saved filter keeps a query under a name and an icon, to run it again in one click. The **Saved filters** panel on the left lists **My filters** and the filters **Shared with me**. Click one to run it; the line under the title then names the filter, says whether it is personal or shared, and notes **query changed** once you change it.

### Save a filter

1. Run the query you want to keep, then select **Save the filter**.
2. Enter a **Name** and choose an **Icon**. The **Query saved** shows what is kept.
3. In **Shared with**, choose **Only me**, **Groups** (then pick one or more groups) or **The whole organization**.
4. Select **Save**.

Any member can save filters and share them. People you share a filter with run it with their own access: each sees only the tickets they may see.

### Change or delete a filter

Only the owner of a filter changes it. Open the filter's actions in the panel, then:

- **Edit** opens the same dialog, with the query you are running if the filter is open: change the name, icon, query or sharing, and select **Save**, or **Save as a new filter** to keep the original.
- **Delete** removes it. A shared filter disappears for everyone it is shared with. Organization admins can also delete a filter shared by someone else, for example the filter of someone who left.

## Export a list

The **Export** button of the search page, and of **My tickets**, saves the list as a **CSV file (.csv)** or an **Excel file (.xlsx)**. The file holds every ticket of the query, as you see them, with the columns displayed, in their order, and headers in your language.

- CSV files are in UTF-8, with ISO dates, so that spreadsheets in any language read them. Excel files have typed cells: numbers, dates and times sort and compute. A text that starts like a formula is never run as one.
- Up to 1,000 tickets, the file downloads at once. Beyond, it is prepared in the background: select **Follow it** to see where it stands, and you are notified when it is ready to **Download**.
- An export holds at most 100,000 tickets: narrow the query beyond that.
- The file is kept 24 hours, and only you can download it.
