# Compatibility of the API contract

The REST API keeps its compatibility within a major version (specification
§15): additions are allowed, removals go through an announced deprecation.
`just contract-check` enforces it, in the backend CI job: it compares
`backend/openapi.json` (generated from the code) with the contract of the last
release, `backend/openapi.json` at the latest `vX.Y.Z` tag, using
[oasdiff](https://github.com/oasdiff/oasdiff) (Apache-2.0, installed in the
backend development image).

The check fails on what would break a client written against the released
contract: a removed operation, response field or enum value of a request, a
new required parameter or request field, a changed type, a narrower range.
`just contract-check-selftest` runs it on the fixtures of `fixtures/`: a
removed field or operation must fail; an addition, and removing an operation
deprecated with a past sunset date, must pass.

## What is not a break

`oasdiff-levels.txt` lowers these rules to information:

- `response-property-enum-value-added`: an enum of a response gains a value,
  for example a new error `code` or a new status category. Clients must accept
  values they do not know; the API guide says so.

## Removing something

1. Mark it deprecated in a release: `deprecated` in its `#[utoipa::path]` (or
   `#[deprecated]` on a field), with an `x-sunset` extension giving the date
   from which it may go, and say so in the release notes.
2. Once a release carrying the deprecation is out and the sunset date has
   passed, remove it: the check lets it through.

## Accepted breaks

Before 1.0, a story may need a break without a deprecation period (for
example requiring `If-Match` on an operation that did not). List each one in
`accepted-breaks.txt`, one line per oasdiff error (`METHOD /path` and the
message it prints), and announce it in the release notes. The release branch and
`main` are still compared with the previous release, so they keep the file;
once the new version is tagged and merged back into `develop`, a pull request
to `develop` empties it, so that it never covers a later change.
