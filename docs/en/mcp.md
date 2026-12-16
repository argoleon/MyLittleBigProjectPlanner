# Using an AI assistant (MCP)

My Little Big Project Planner has an MCP server: an AI assistant (Claude, ChatGPT, an IDE assistant…) can search tickets, read the state of a portfolio, or find who is available, in your name. This page explains how to connect one and what its tools do. Specification §16. How the server is built is in the [developer guide](developer-guide/mcp.md).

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
- It gets only the **scopes** you accept: `tickets:read`, `projects:read` and `workload:read` for the tools below.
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

All of them only read. The answers are short: a long list comes in pages, and a long text is cut with `…`. The assistant asks for the rest when it needs it.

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

```json
{"project": "PLAT", "type": "story"}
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

## When something is refused

The assistant gets the reason and usually corrects its call by itself. What you may have to do:

| Code | What it means |
| --- | --- |
| `insufficient_scope` | You did not accept this scope: connect the assistant again |
| `not_found` | It does not exist, or you may not see it |
| `too_many_requests` | Too many calls: it has to wait |
| `unavailable` | The application does not answer: try again later |
