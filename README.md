# My Little Big Project Planner

**English** · [Français](README.fr.md)

An open source project and ticket management tool, licensed under the AGPL-3.0.

- **Custom configuration**: issue types, custom fields, workflows and screens, shared between projects.
- **Request portals** for internal users, customers and suppliers, with optional anonymous submission.
- **Portfolios, programs and projects** in a multi-parent hierarchy, with aggregates that never count a project twice.
- **Planning**: Gantt charts across projects, Kanban and Scrum boards, sprints, versions.
- **Fine-grained workload**: assign people by percentage, hours per day or total effort, over several periods; daily capacity checks; recurring tasks.
- **REST API and MCP server** so AI assistants can work with your projects, always with the user's own permissions.

> **Status**: the features of the first version (MVP) are developed, and final acceptance on production-like servers is still to be done. Until version 1.0, a release may bring breaking changes: read the [release notes](https://github.com/argoleon/MyLittleBigProjectPlanner/releases) before upgrading.

![Workload heatmap: daily load per person over eight weeks](docs/mockups/previews/01-workload-heatmap.png)

## Stack

Angular with Material Design 3 · Rust (Axum, SQLx, Tokio) · PostgreSQL · Docker Compose, ready for horizontal scaling.

## Documentation

| Document | Content |
| --- | --- |
| [Functional and technical specification](docs/en/specification.md) | Decisions, data model, architecture, API, MCP, non-functional requirements, MVP work packages and schedule |
| [Mockups](docs/mockups/README.md) | 25 screens covering the MVP scope (interface in French) |
| [Public API guide](docs/en/api-guide.md) | Calling the REST API: tokens, scopes, pagination, field selection, idempotency, ETags, errors, rate limits, bulk operations, a BI extraction |
| [Using an AI assistant (MCP)](docs/en/mcp.md) | Connecting an AI assistant, what each tool does, with examples |
| [Accessibility statement](docs/en/accessibility-statement.md) | RGAA 4.1.2 / WCAG 2.1 AA compliance, what is not accessible, contact; the [audit grid](docs/en/accessibility-audit.md) behind it |
| [CLAUDE.md](CLAUDE.md) | Development guidelines for Claude Code and for contributors |
| [Contributing](CONTRIBUTING.md) | Reporting a problem, setting up, what a change needs; the [contributor license agreement](CLA.md) (draft) |

All documentation is available in French: [specification](docs/fr/specification.md) (also as [PDF](docs/fr/specification.pdf), with the original diagrams), [mockups](docs/mockups/README.fr.md), [API guide](docs/fr/api-guide.md), [AI assistant guide](docs/fr/mcp.md), [accessibility statement](docs/fr/accessibility-statement.md) and [accessibility audit](docs/fr/accessibility-audit.md). The French specification is the original; the English one is its translation.

## License

[GNU Affero General Public License v3.0](LICENSE) (`AGPL-3.0-only`).

Copyright (C) 2026 Jérémy Achard

You may use, modify and redistribute it, including within a company. If you distribute a modified version, or let users interact with one over a network, you must offer them its source code under the same license. The link **Source code** in the footer of every page is there for this: point it to your code (`PROJECT_SOURCE_URL` in `web/projects/ui/src/lib/components/source-link.ts`).

Versions up to v0.17.1 were published under the MIT license and remain available under it.
