# Using an AI assistant (MCP)

My Little Big Project Planner has an MCP server: an AI assistant (Claude, ChatGPT, an IDE assistant…) can search tickets, read the state of a portfolio, find who is available, create, change or comment tickets, log time and assign people, in your name. This page explains how to connect one and what its tools do. Specification §16. How the server is built is in the [developer guide](developer-guide/mcp.md).

## Connecting an assistant

Give your assistant the address of your organization followed by `/mcp`, as a remote MCP server (Streamable HTTP):

```
https://<your organization>/mcp
```

With Claude Code, for example:

```
claude mcp add --transport http planner https://acme.planner.example.com/mcp
```

The assistant opens your browser: sign in, then accept what it asks for. There is no token to copy.

- It acts **as you**, with your permissions in this organization and nothing more. A project you do not see does not exist for it.
- It gets only the **scopes** you accept: `tickets:read`, `projects:read` and `workload:read` to read, `tickets:write` to change tickets, `time:write` to log time and `workload:write` to assign.
- It **asks you before changing anything**: the tools that write say so to the assistant. It can neither delete nor administer anything: no configuration, role or member.
- **My account › Authorized applications** lists the assistants you connected, and revokes them at once.

The texts of tickets and comments reach the assistant as they are. Someone may have written instructions in them: keep an eye on what the assistant does after reading tickets from outside your team.

## Which tool for what

| You ask | Tool |
| --- | --- |
| "What is late on PLAT?", "My tickets due this week" | `search_tickets` |
| "Summarize PLAT-142 and its comments" | `get_ticket` |
| "Which types and statuses does PLAT have?" | `list_options` |
| "How is the Digital portfolio doing?" | `browse_hierarchy` |
| "How busy is Camille in January?", "Is the Platform team overloaded?" | `get_resource_load` |
| "Who has 3 free days next week in the Platform team?" | `find_availability` |
| "Open a bug on PLAT for the login error" | `create_ticket` |
| "Move PLAT-142 to next Friday", "Give it 5 points" | `update_ticket` |
| "Send PLAT-142 to review" | `transition_ticket` |
| "Tell the requester it is deployed" | `add_comment` |
| "Log 1h30 on PLAT-142 for this morning" | `log_time` |
| "Put Camille on PLAT-142 half-time next week" | `assign_resource` |

The first six only read. The other six write, recorded in their history as made through MCP; the assistant asks you to confirm each time. The answers are short: a long list comes in pages, and a long text is cut with `…`. The assistant asks for the rest when it needs it.

### `search_tickets`

Searches with the query language of the application. Scope `tickets:read`.

| Argument | Meaning |
| --- | --- |
| `query` | The query; empty, every ticket you may see |
| `limit` | Tickets per page, 1 to 50 (20 by default) |
| `cursor` | `next_cursor` of the previous page |

```json
{"query": "assignee = currentUser() AND statusCategory != done ORDER BY due ASC"}
{"query": "project IN descendantsOf(\"PORTF-HR\") AND due < startOfDay() AND statusCategory != done"}
{"query": "project = PLAT AND type IN (bug, story) AND text ~ \"login\"", "limit": 50}
```

### `get_ticket`

Reads a ticket: fields, description, links, sub-tasks, assignments and latest comments. Scope `tickets:read`, and `workload:read` for the assignments.

| Argument | Meaning |
| --- | --- |
| `key` | Key of the ticket |
| `comments` | How many comments, 0 to 50 (10 by default) |
| `comments_before` | Id of a comment: those before it |

```json
{"key": "PLAT-142", "comments": 20}
```

### `list_options`

Lists what the tickets of a project can be: types, statuses, transitions, fields and their values. Scope `tickets:read`.

| Argument | Meaning |
| --- | --- |
| `project` | Key of the project |
| `type` | Only what applies to this type |
| `field` | Only this field, with all its values |
| `value` | With `field`, when it is marked `searchable`: its values that hold this text. Such a field is fed by an external source with a long list, and only shows its first values otherwise |

```json
{"project": "PLAT", "type": "story"}
{"project": "PLAT", "field": "customer", "value": "acme"}
```

### `browse_hierarchy`

Gives a portfolio, a program or a project and what is right below it, each with its planned load, capacity, progress, open and late tickets. Scope `projects:read`.

| Argument | Meaning |
| --- | --- |
| `node` | Key or id of a node; left out, the top of the hierarchy |
| `limit` | Children per page, 1 to 50 (50 by default) |
| `offset` | `next_offset` of the previous page |

```json
{}
{"node": "PORTF-HR"}
```

A confidential project you have no access to counts in the totals, and shows as `"confidential": true` with its load only, without a name.

### `get_resource_load`

Compares the load of a resource or a team with its capacity. Scope `workload:read`.

| Argument | Meaning |
| --- | --- |
| `resource` | Name (or part of it) or id of a resource, or `me` |
| `team` | Name or id of a team, instead of `resource` |
| `from`, `to` | First and last days |
| `scale` | `day` (92 days at most), `week` (53) or `month` (24); left out, by day up to 31 days, then by week, then by month beyond a year |
| `include_provisional` | Count provisional assignments (`true` by default) |
| `offset` | For a team, `next_offset` of the previous page of members |

```json
{"resource": "Camille Martin", "from": "2027-01-11", "to": "2027-01-24"}
{"team": "Platform", "from": "2027-01-01", "to": "2027-03-31", "scale": "week"}
```

Work on tickets you may not see counts in the load, as `hidden_hours`. When several resources match a name, the answer lists them with their ids for the assistant to choose.

### `find_availability`

Finds who has free time, most free time first. Scope `workload:read`.

| Argument | Meaning |
| --- | --- |
| `from`, `to` | First and last days, 92 days at most |
| `team` | Only the members of this team |
| `min_hours` | At least these free hours, 1 to 2000 |
| `min_days` | Or at least this many working days entirely free, 1 to 92 |
| `include_provisional` | Provisional assignments take free time (`true` by default) |
| `limit` | Resources per page, 1 to 50 (20 by default) |
| `offset` | `next_offset` of the previous page |

```json
{"from": "2027-01-11", "to": "2027-01-15", "team": "Platform", "min_days": 3}
```

### `create_ticket`

Creates a ticket in the first status of its workflow. Scope `tickets:write`.

| Argument | Meaning |
| --- | --- |
| `project` | Key of the project |
| `type` | Key of the type (`list_options`) |
| `summary` | The title |
| `description` | The description, plain text; a blank line between paragraphs |
| `priority` | `highest`, `high`, `medium` (by default), `low` or `lowest` |
| `assignee` | Who works on it: a name, an email, an id, or `me` |
| `start`, `due` | First day and due date |
| `parent` | Key of the ticket it sits under; required for a sub-task |
| `fields` | Values of the project's fields, by key; list values by label, people by name |

```json
{"project": "PLAT", "type": "story", "summary": "Migrate to OIDC", "assignee": "me", "fields": {"application": "Mail", "story_points": 3}}
```

### `update_ticket`

Changes fields of a ticket; what is not given stays as it is, and `null` empties a field. Scope `tickets:write`.

| Argument | Meaning |
| --- | --- |
| `key` | Key of the ticket |
| `version` | The `version` that `get_ticket` read: if someone changed the ticket since, nothing is written |
| `summary`, `description`, `priority` | As for `create_ticket`; a new description replaces the whole of it |
| `assignee` | A name, an email, an id, `me`, or `null` for nobody |
| `start`, `due` | Dates, or `null` |
| `fields` | Values to change, by key |

```json
{"key": "PLAT-142", "version": 3, "due": "2027-02-12", "fields": {"story_points": 5}}
```

### `transition_ticket`

Changes the status of a ticket through its workflow. Scope `tickets:write`.

| Argument | Meaning |
| --- | --- |
| `key` | Key of the ticket |
| `to` | Key of the status to reach |
| `transition` | Or the name or id of the transition |
| `fields` | Values a transition asks for, by key |
| `version` | Optional: change it only if nobody did since `get_ticket` read it |

```json
{"key": "PLAT-142", "to": "in_review"}
```

The workflow and your role decide. A transition you may not run, or whose condition the ticket does not meet, is refused with what is missing, and the assistant gets those you may.

### `add_comment`

Comments on a ticket. Scope `tickets:write`.

| Argument | Meaning |
| --- | --- |
| `key` | Key of the ticket |
| `text` | The comment, plain text; ticket keys become links |
| `visibility` | `internal` (by default): your team only; `public`: also the requester on a request portal |

```json
{"key": "PLAT-142", "text": "Deployed on staging.", "visibility": "internal"}
```

### `log_time`

Logs time you spent on a ticket, for yourself. Scope `time:write`.

| Argument | Meaning |
| --- | --- |
| `key` | Key of the ticket |
| `date` | The day, today at the latest |
| `duration` | How long: `1h30`, `1.5` (hours), `90m` or `1:30`; at most 24 h in your day |
| `comment` | What was done |
| `billable` | Billable to a customer (`false` by default) |
| `remaining` | The ticket's remaining work afterwards; left out, lowered by the time logged |

```json
{"key": "PLAT-142", "date": "2027-01-11", "duration": "1h30", "comment": "OIDC client set up"}
```

### `assign_resource`

Assigns a resource to a ticket over one or more periods. Scope `workload:write`.

| Argument | Meaning |
| --- | --- |
| `key` | Key of the ticket |
| `resource` | Name (or part of it), id, or `me` |
| `segments` | The periods, which never share a day: each with `start`, `end` and one of `hours_per_day`, `percent` (of the capacity) or `total_hours` (spread over its working days) |
| `provisional` | Pencilled in, not firm (`false` by default) |
| `force` | Write it even beyond the capacity, if your role allows it |

```json
{"key": "PLAT-142", "resource": "Camille Martin", "segments": [{"start": "2027-01-11", "end": "2027-01-15", "hours_per_day": 4}]}
```

The application checks the load of each day against the resource's capacity, as on the ticket's page. In blocking mode an overload is refused, and the assistant gets the days in excess, in hours: it can offer other days, someone else, or to force it if your role allows it. In warning mode the assignment is written and those days are listed.

## When something is refused

The assistant gets the reason and usually corrects its call by itself. What you may have to do:

| Code | What it means |
| --- | --- |
| `insufficient_scope` | You did not accept this scope: connect the assistant again |
| `not_found` | It does not exist, or you may not see it |
| `permission.denied` | Your role does not allow it, such as a transition for project managers |
| `validation_failed` | A value is missing or wrong: `errors` names the fields |
| `workload.overload` | The assignment would overload the resource: `days` lists them, `forceable` says whether you may force it |
| `conflict` | Someone changed the ticket meanwhile: nothing was written; the assistant reads it again and tells you |
| `too_many_requests` | Too many calls: it has to wait |
| `unavailable` | The application does not answer: try again later |
