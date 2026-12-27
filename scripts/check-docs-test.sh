#!/usr/bin/env bash
# Tests of scripts/check-docs.sh, on a small repository made for each case.
set -euo pipefail

check="$(cd "$(dirname "$0")" && pwd)/check-docs.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

failures=0
pass() { echo "  ok    $*"; }
fail() {
    echo "  FAIL  $*" >&2
    failures=$((failures + 1))
}

# A repository where everything is documented: a variable read by the code,
# one read only by a test, one read by compose.yaml.
fixture() {
    rm -rf "$work/repo"
    mkdir -p "$work/repo/backend/crates/infra/src" "$work/repo/deploy" \
        "$work/repo/docs/en/operations" "$work/repo/docs/fr/operations" \
        "$work/repo/docs/en/developer-guide"
    cd "$work/repo"
    cat > backend/crates/infra/src/config.rs << 'EOF'
pub fn from_env(env: &Env) -> Result<Config, ConfigError> {
    // Not this one: "COMMENT_VARIABLE"
    let size = env.optional(
        "SERVICE_SIZE",
        10,
    )?;
}

#[cfg(test)]
mod tests {
    fn env() -> Env { Env::from_pairs([("TEST_ONLY_VARIABLE", "1")]) }
}
EOF
    cat > deploy/compose.yaml << 'EOF'
services:
  api:
    environment:
      SERVICE_SIZE: ${SERVICE_SIZE:-10}
      DOMAIN: ${STACK_DOMAIN:?set it}
EOF
    printf '# SERVICE_SIZE=10\nSTACK_DOMAIN=example.org\nRUST_LOG=info\n' > deploy/.env.example
    for lang in en fr; do
        cat > "docs/$lang/operations/configuration.md" << 'EOF'
# Reference

| `SERVICE_SIZE` | |
| `STACK_DOMAIN` | |
| `RUST_LOG` | |

[Index](README.md)
EOF
        printf '# Index\n\n[Reference](configuration.md#top), [web](https://example.org)\n' > "docs/$lang/operations/README.md"
    done
    echo '# English only' > docs/en/developer-guide/notes.md
}

# Runs the check; expects its status, and a line of its output.
expect() {
    local name="$1" status="$2" line="$3" out code=0
    out="$("$check" "$work/repo" 2>&1)" || code=$?
    if [ "$code" -ne "$status" ]; then
        fail "$name: exit $code, expected $status: $out"
    elif ! grep -qF -- "$line" <<< "$out"; then
        fail "$name: no \"$line\" in: $out"
    else
        pass "$name"
    fi
}

echo "[check-docs-test]"
fixture
expect "everything documented passes; test-only and commented variables are not required" 0 "3 variables documented"

fixture
sed -i '/SERVICE_SIZE/d' docs/fr/operations/configuration.md
expect "a variable of the code missing from the French reference fails" 1 "SERVICE_SIZE in docs/fr/operations/configuration.md"

fixture
sed -i '/STACK_DOMAIN/d' docs/en/operations/configuration.md
expect "a variable of compose.yaml missing from the English reference fails" 1 "STACK_DOMAIN in docs/en/operations/configuration.md"

fixture
sed -i '/SERVICE_SIZE/d' deploy/.env.example
expect "a variable missing from .env.example fails" 1 "SERVICE_SIZE in deploy/.env.example"

fixture
echo '# New' > docs/en/operations/upgrades.md
expect "an English page without its French page fails" 1 "docs/fr/operations/upgrades.md (French page of docs/en/operations/upgrades.md)"

fixture
echo '[Gone](backups.md)' >> docs/fr/operations/README.md
expect "a link to a missing page fails" 1 "docs/fr/operations/backups.md (linked from docs/fr/operations/README.md)"

if [ "$failures" -gt 0 ]; then
    echo "[check-docs-test] $failures failed" >&2
    exit 1
fi
echo "[check-docs-test] all passed"
