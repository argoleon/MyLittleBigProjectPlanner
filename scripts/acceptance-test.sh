#!/usr/bin/env bash
# Tests of scripts/acceptance.sh, on a small catalog made for each case.
set -euo pipefail

script="$(cd "$(dirname "$0")" && pwd)/acceptance.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
export ACCEPTANCE_DOCS="$work/docs" ACCEPTANCE_E2E="$work/e2e"

failures=0
pass() { echo "  ok    $*"; }
fail() {
    echo "  FAIL  $*" >&2
    failures=$((failures + 1))
}

# A complete catalog: one package, an automated scenario and an evidence one.
fixture() {
    rm -rf "$work/docs" "$work/e2e"
    mkdir -p "$work/docs/en/acceptance" "$work/docs/fr/acceptance" "$work/e2e"
    cat > "$work/e2e/tickets-stack.spec.ts" << 'EOF'
test('a ticket is created, then opened', async ({ page }) => {});
EOF
    cat > "$work/docs/en/acceptance/l05.md" << 'EOF'
# L05 Tickets and collaboration

## L05-US01 · Create a ticket

- Story: [#101](https://github.com/argoleon/MyLittleBigProjectPlanner/issues/101), essential
- Kind: automated
- Automated by: `tickets-stack.spec.ts` › a ticket is created, then opened
- Who: member

1. Open the project.
2. Select **Create**.

Expected:

- The ticket opens.

## L05-US02 · The outbox keeps every event

- Story: [#102](https://github.com/argoleon/MyLittleBigProjectPlanner/issues/102), important
- Kind: evidence
- Evidence: the backend CI job
- Who: release manager

Expected:

- It is green.
EOF
    cat > "$work/docs/fr/acceptance/l05.md" << 'EOF'
# L05 Tickets et collaboration

## L05-US01 · Créer un ticket

- Récit : [#101](https://github.com/argoleon/MyLittleBigProjectPlanner/issues/101), essentiel
- Nature : automatisé
- Automatisé par : `tickets-stack.spec.ts` › a ticket is created, then opened
- Qui : membre

1. Ouvrir le projet.

Attendu :

- Le ticket s’ouvre.

## L05-US02 · L’outbox garde chaque événement

- Récit : [#102](https://github.com/argoleon/MyLittleBigProjectPlanner/issues/102), important
- Nature : preuve
- Preuve : le job backend de la CI
- Qui : responsable de la mise en production

Attendu :

- Il est vert.
EOF
    cat > "$work/docs/en/acceptance/README.md" << 'EOF'
| Package | Level | Scenarios | Manual | Automated | Evidence |
| --- | --- | --- | --- | --- | --- |
| [L05 Tickets and collaboration](l05.md) | essential, important | 2 | 0 | 1 | 1 |
EOF
    cat > "$work/docs/fr/acceptance/README.md" << 'EOF'
| [L05 Tickets et collaboration](l05.md) | essentiel, important | 2 | 0 | 1 | 1 |
EOF
}

# expect_check_fails DESCRIPTION MESSAGE: the check fails, saying MESSAGE.
expect_check_fails() {
    if "$script" check > "$work/out" 2>&1; then
        fail "$1: the check passed"
    elif grep -qF -- "$2" "$work/out"; then
        pass "$1"
    else
        fail "$1: $(cat "$work/out")"
    fi
}

echo "[acceptance-test] check"
fixture
if "$script" check > "$work/out" 2>&1; then pass "a complete catalog passes"; else fail "complete catalog: $(cat "$work/out")"; fi
grep -q "2 scenarios on 1 pages" "$work/out" || fail "the count: $(cat "$work/out")"

fixture
sed -i 's/a ticket is created, then opened/a ticket is created/' "$work/e2e/tickets-stack.spec.ts"
expect_check_fails "a test that does not exist fails" "no such test"

fixture
rm "$work/docs/fr/acceptance/l05.md"
expect_check_fails "a page without its French page fails" "no French page"

fixture
sed -i 's/^## L05-US02 · .*/## L05-US03 · Autre/' "$work/docs/fr/acceptance/l05.md"
expect_check_fails "other scenarios in French fail" "not have the same scenarios"

fixture
sed -i 's/^- Nature : preuve/- Nature : manuel/' "$work/docs/fr/acceptance/l05.md"
expect_check_fails "another kind in French fails" "kind evidence in English, manuel in French"

fixture
sed -i '/^- Automated by:/d' "$work/docs/en/acceptance/l05.md"
expect_check_fails "an automated scenario without a test fails" "automated, but no test"

fixture
sed -i 's/^- Kind: automated/- Kind: manual/' "$work/docs/en/acceptance/l05.md"
expect_check_fails "a manual scenario naming a test fails" "manual, but names tests"

fixture
sed -i '/^- Evidence:/d' "$work/docs/en/acceptance/l05.md"
expect_check_fails "an evidence scenario without evidence fails" "no Evidence"

fixture
sed -i '/^1\. /d; /^2\. /d' "$work/docs/en/acceptance/l05.md"
expect_check_fails "a scenario without steps fails" "no steps"

fixture
sed -i 's/^- Who: member//' "$work/docs/en/acceptance/l05.md"
expect_check_fails "a scenario without Who fails" "no Who"

fixture
sed -i 's/^## L05-US02 /## L06-US02 /' "$work/docs/en/acceptance/l05.md" "$work/docs/fr/acceptance/l05.md"
expect_check_fails "a scenario on another package's page fails" "L06-US02 is on the page of L05"

fixture
sed -i 's/| 2 | 0 | 1 | 1 |/| 3 | 1 | 1 | 1 |/' "$work/docs/fr/acceptance/README.md"
expect_check_fails "a packages table that does not count the pages fails" "the packages table is not that of the pages"

echo "[acceptance-test] round"
fixture
"$script" round v0.17.0-rc.1 > "$work/round1"
if grep -qF -- '- [ ] **L05-US01** [Create a ticket](https://github.com/argoleon/MyLittleBigProjectPlanner/blob/v0.17.0-rc.1/docs/en/acceptance/l05.md#l05-us01--create-a-ticket) · automated · member' "$work/round1"; then
    pass "a scenario is an unticked line, linked to its heading at the version"
else
    fail "round: $(cat "$work/round1")"
fi
if grep -qF -- '**L05-US02** [The outbox keeps every event]' "$work/round1" && grep -q '· important$' "$work/round1"; then
    pass "important scenarios are marked"
else
    fail "important: $(cat "$work/round1")"
fi
if grep -q '^## L05 Tickets and collaboration$' "$work/round1"; then pass "one section per package"; else fail "sections: $(cat "$work/round1")"; fi

sed -i 's/^- \[ \] \*\*L05-US01\*\*/- [x] **L05-US01**/; s/^- \[ \] \*\*L05-US02\*\*/- [x] **L05-US02**/' "$work/round1"
"$script" round v0.17.0-rc.2 "$work/round1" L05-US02 > "$work/round2"
if grep -q '^- \[x\] \*\*L05-US01\*\*' "$work/round2" && grep -q '^- \[ \] \*\*L05-US02\*\*' "$work/round2"; then
    pass "the next round keeps the passed scenarios, but those to run again"
else
    fail "carried: $(cat "$work/round2")"
fi
"$script" round v0.17.0-rc.2 "$work/round1" L05 > "$work/round3"
if grep -q '^- \[x\]' "$work/round3"; then fail "a package to run again kept ticks"; else pass "a package named runs again whole"; fi
if "$script" round 0.17.0 > /dev/null 2>&1; then fail "a version without v was accepted"; else pass "a round needs vX.Y.Z or vX.Y.Z-rc.N"; fi

if [ "$failures" -gt 0 ]; then
    echo "[acceptance-test] $failures failure(s)" >&2
    exit 1
fi
echo "[acceptance-test] all passed"
