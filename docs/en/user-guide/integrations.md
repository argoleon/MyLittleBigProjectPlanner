# API and AI assistants

This page explains how to let scripts, applications and AI assistants work with My Little Big Project Planner on your behalf: personal API tokens, applications connected through OAuth, the MCP server for AI assistants, and the interactive API documentation. The details for developers are in the [public API guide](../api-guide.md) and the [MCP guide](../mcp.md).

En français : [API et assistants IA](../../fr/user-guide/integrations.md)

Whatever the way in, the rule is the same: a token or an application acts as you, in one organization, with your permissions narrowed to the scopes you chose. It never gets more than what you can do yourself. External accounts of the request portal cannot use the API.

## Scopes

A scope says which part of the application a token or an application may reach:

| Scope | Gives |
| --- | --- |
| `tickets:read` | Read tickets, search, boards, sprints and versions |
| `tickets:write` | Create and change tickets, boards, sprints and versions |
| `projects:read` | Read the hierarchy: portfolios, programs, projects |
| `projects:write` | Create and change nodes of the hierarchy |
| `workload:read` | Read resources, teams, calendars, workload and the Gantt chart |
| `workload:write` | Change resources, absences, assignments and recurrences |
| `time:read` | Read logged time |
| `time:write` | Log and change time |
| `dashboards:read` | Read dashboards |
| `dashboards:write` | Create and change dashboards |
| `notifications:read` | Read notifications |
| `notifications:write` | Mark read, watch tickets, preferences |
| `admin` | Administer the organization: members, roles, configurations, portals |

A write scope also gives the read scope of its family. Only organization admins and configuration admins are offered `admin`.

## Personal API tokens

A personal token lets your own scripts call the API: a weekly export, a synchronization with another tool. For an automation of the whole organization, ask an organization admin for a service account instead (see [Administration](administration.md#service-accounts)).

### Create a token

1. Open the account menu (the person icon in the top bar), then **My account**.
2. In **Personal API tokens**, select **Create a token**.
3. Give it a **Name** you will recognize ("ERP sync"), tick its **Scopes**, and choose the **Last day it works**: at most 365 days ahead, or less if your organization sets a shorter limit.
4. Select **Create the token**.
5. Copy the token, then select **I copied the token**. It is never shown again: only a fingerprint of it is kept.

The token works in the organization you are signed in to. Your scripts send it in the `Authorization: Bearer <token>` header; the [public API guide](../api-guide.md#authentication) has examples. You can hold up to 50 active tokens per organization.

### Revoke a token

**Personal API tokens** lists your tokens in all your organizations, with their scopes, expiry and last use. Revoke one you no longer use, or one that may have leaked: scripts using it are refused from their next call, and this cannot be undone. An expired token shows as **Expired**.

## Connected applications (OAuth)

Some applications connect to your account without a token to copy: you sign in, then approve what they ask for. AI assistants connect this way.

### Authorize an application

When an application asks for access, the page **Authorize an application** shows:

- the application's name, and the address you will go back to;
- the **Organization** the access covers: only this one. To connect another organization, start from its own address;
- what the application will be able to do: the scopes it asks for.

Select **Authorize** to give access, or **Refuse**. If the page warns that the application registered itself, its name is its own claim: only go on if you started this connection yourself.

Applications are registered by an organization admin, or register themselves if the organization allows it (see [Administration](administration.md#oauth-applications)).

### Revoke an application

**My account** › **Authorized applications** lists the applications and AI assistants you authorized, with their organization, scopes, date and last use. Revoke one to cut its access at once: it is refused from its next call and has to ask for your authorization again.

## AI assistants (MCP)

The MCP server lets an AI assistant (Claude, ChatGPT, an assistant in your code editor…) work in the application for you. You can ask it, for example:

- "What is late on the WEB project?" or "Summarize WEB-12 and its comments";
- "How busy is the Web team next month?" or "Who has 3 free days next week?";
- "Open a bug on WEB for the card number field", "Send WEB-12 to review", "Log 1h30 on WEB-12 for this morning", "Put Emma on WEB-12 next week".

What it can and cannot do:

- It acts **as you**, with your permissions in one organization. A project you do not see does not exist for it.
- It only gets the scopes you accept when you connect it.
- It asks you before changing anything, and its changes show as made through MCP in the ticket's history.
- It can neither delete nor administer anything: no configuration, role or member.

### Connect an assistant

1. In your assistant, add a remote MCP server with the address of your organization followed by `/mcp`, for example `https://acme.planner.example.com/mcp`.
2. The assistant opens your browser: sign in if needed, then select **Authorize** on the consent page.

There is no token to copy. If the assistant cannot register, your organization may not let applications register themselves: ask an organization admin to register it. The [MCP guide](../mcp.md) gives the command for Claude Code and describes each tool.

Ticket texts and comments reach the assistant as they are. Someone may have written instructions in them: keep an eye on what the assistant does after reading tickets written outside your team.

## Interactive API documentation

The **Help** menu (the question mark in the top bar) opens **API documentation** in a new tab, at `/api/v1/docs/` of your organization's address. It lists every operation of the API with its parameters, the scopes it needs and its errors. You can try requests there with a personal token, through its Authorize button. The contract it shows is also served at `/api/v1/openapi.json`, for code generators.

For pagination, field selection, errors, rate limits and complete examples, see the [public API guide](../api-guide.md).
