# Contributing

Thank you for your interest in My Little Big Project Planner. Bug reports, ideas, documentation, translations and code are all welcome.

> **Pull requests from outside are not merged yet.** They need a signed [contributor license agreement](CLA.md), which is still a draft under legal review. Until then, issues are the best way to help.

## Reporting a problem or an idea

- **Bug**: open an [issue](https://github.com/argoleon/MyLittleBigProjectPlanner/issues) with the version, the steps, what you expected and what happened. Leave out personal data and secrets.
- **Security flaw**: never in a public issue. Use [private vulnerability reporting](https://github.com/argoleon/MyLittleBigProjectPlanner/security/advisories/new).
- **Idea**: open an issue that describes the need before the solution. The [specification](docs/en/specification.md) says what is planned (sections 20 and 21).

## Before you write code

Open an issue first, or comment on an existing one, and wait for an answer: it saves you from working on something that is already under way or does not fit the specification. Small fixes (typo, broken link) can go straight to a pull request.

[CLAUDE.md](CLAUDE.md) holds the complete development rules, for people as well as for AI assistants. The essentials are below.

## Setting up

You need Docker, git and [`just`](https://just.systems), nothing else: builds, tests and development servers all run in containers. Do not run `cargo` or `npm` on your machine.

1. Fork the repository and create a branch from `develop`: `feature/<short-description>`.
2. Run `just dev`: the application is on http://127.0.0.1:4200 and the API on http://127.0.0.1:18080, both with live reload.

| Command | Use |
| --- | --- |
| `just lint`, `just test` | Rust linters and tests |
| `just web-lint`, `just web-test` | Front-end linters and tests |
| `just e2e <spec>` | One end-to-end test (Playwright) |
| `just docs-check` | Documentation: links, variables, French pages |

`just clean-cache` frees the disk space of the build caches, which grow fast.

## What a change needs

- **Tests**: unit tests for every rule, component and service; integration tests on real dependencies for every endpoint, repository and job. A bug fix starts with a test that reproduces the bug. Never weaken a test to make it pass.
- **Language**: code, comments, commits and documentation in English. Interface texts are translation keys, provided in French and English.
- **Interface**: Angular Material and the theme's tokens only, WCAG 2.1 AA.
- **Dependencies**: only MIT, Apache-2.0, BSD, ISC, 0BSD, Zlib or Unicode-3.0. The CI refuses the others, GPL and AGPL included.
- **Commits**: [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `test:`, `docs:`, `refactor:`, `chore:`).
- **AI tools** are allowed. You are responsible for the result: review it, understand it and test it as your own.

## Opening a pull request

1. Run the linters and the tests of what you changed.
2. Open the pull request to `develop`, never to `main`. Say what changes and why, how you tested it, and link the issue (`Closes #123`).
3. Point out any code, image or text that is not yours, with its origin and license.
4. On your first pull request, sign the [contributor license agreement](CLA.md) with a comment (its section 12).
5. A maintainer approves the CI run, reviews the change and merges it once the CI is green.

One subject per pull request: it is reviewed faster.

## Contributor license agreement

The project is under the [AGPL-3.0](LICENSE). The [agreement](CLA.md) ([French](CLA.fr.md), the authoritative version) leaves you the owner of your work and allows the project's owner to publish it under other terms as well, a commercial license for example. In return, every contribution published in the project stays available under an open source license.

If you contribute as part of your job, or if your employer may have rights in your code, get their agreement first: they may have to sign too.
