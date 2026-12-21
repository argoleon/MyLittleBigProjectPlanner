#!/usr/bin/env bash
# Checks the documentation against the code (L17-US06):
#
# - every variable the services read (backend/crates/*/src, through
#   infra::config::Env) or compose.yaml reads (${NAME}) is in the
#   configuration reference, in English and in French, and in
#   deploy/.env.example;
# - every page of the documentation in English has its French page
#   (docs/en/developer-guide and docs/en/adr are for the developers, in
#   English only);
# - the relative links of the operations guide and of the user guide lead
#   to a file that exists.
#
#   scripts/check-docs.sh [ROOT]     ROOT: the repository (default: here)
#
# Exits 1, listing what is missing. Tested by scripts/check-docs-test.sh.
set -euo pipefail

root="${1:-.}"
cd "$root"

problems=0
problem() {
    echo "  missing: $*" >&2
    problems=$((problems + 1))
}

# The variables of the code: the UPPER_SNAKE strings of the files that read
# the environment, tests and comments left out.
code_variables() {
    local file
    grep -rlE '(env: &Env|Env::from_process)' backend/crates/*/src --include='*.rs' | sort | while read -r file; do
        awk '/#\[cfg\(test\)\]/ { exit } { print }' "$file" \
            | grep -vE '^\s*//' \
            | grep -oE '"[A-Z][A-Z0-9]*(_[A-Z0-9]+)+"' \
            | tr -d '"' || true
    done
    # Read by tracing's EnvFilter, not by Env.
    echo RUST_LOG
}

compose_variables() {
    grep -oE '\$\{[A-Z][A-Z0-9_]*' deploy/compose.yaml | cut -c3- || true
}

variables="$( { code_variables; compose_variables; } | sort -u)"
[ -n "$variables" ] || { echo "check-docs: no variable found: wrong ROOT?" >&2; exit 2; }

reference_en=docs/en/operations/configuration.md
reference_fr=docs/fr/operations/configuration.md
example=deploy/.env.example
for file in "$reference_en" "$reference_fr" "$example"; do
    [ -f "$file" ] || { echo "check-docs: $file not found" >&2; exit 2; }
done

while read -r name; do
    grep -q "\`$name\`" "$reference_en" || problem "$name in $reference_en"
    grep -q "\`$name\`" "$reference_fr" || problem "$name in $reference_fr"
    grep -qE "^(# )?$name=" "$example" || problem "$name in $example"
done <<< "$variables"

# Every English page has its French page.
while read -r page; do
    [ -f "docs/fr/${page#docs/en/}" ] || problem "docs/fr/${page#docs/en/} (French page of $page)"
done < <(find docs/en -name '*.md' -not -path 'docs/en/developer-guide/*' -not -path 'docs/en/adr/*' | sort)

# Relative links of the guides lead somewhere.
while read -r page; do
    dir="$(dirname "$page")"
    while read -r target; do
        target="${target%%#*}"
        [ -z "$target" ] && continue
        [ -e "$dir/$target" ] || problem "$dir/$target (linked from $page)"
    done < <(grep -oE '\]\([^)]+\)' "$page" | sed -E 's/^\]\((.*)\)$/\1/' | grep -vE '^(https?:|mailto:|#)' || true)
done < <(find docs/en/operations docs/fr/operations docs/en/user-guide docs/fr/user-guide -name '*.md' 2> /dev/null | sort)

if [ "$problems" -gt 0 ]; then
    echo "check-docs: $problems missing (see above)" >&2
    exit 1
fi
echo "check-docs: $(wc -l <<< "$variables") variables documented, every page translated, every link found"
