#!/usr/bin/env bash
# Screenshots of the user guide (L17-US06), in English and French, taken
# on the local production stack by `just docs-screenshots`: creates the
# demo organization's members (an admin and four colleagues per language),
# then web/e2e/docs/screenshots.docs.ts creates the rest through the API and
# writes docs/<language>/user-guide/images/*.png.
#
# The project keys and the members' addresses are fixed, for the images:
# start from an empty stack (`just compose-reset`, then `just compose-up`).
# Extra arguments go to `playwright test`.
source "$(dirname "$0")/lib.sh"

# Adds a member to the default organization; its password, random, is printed.
add() {
    local email="$1" name="$2" role="$3" passphrase
    passphrase="docs $(head -c 18 /dev/urandom | base64 | tr -d '/+=')"
    if ! printf '%s\n' "$passphrase" \
        | compose exec -T api /usr/local/bin/api add-member default "$email" "$name" --role "$role" > /dev/null; then
        fail "api add-member $email failed: the demo data needs an empty stack (just compose-reset, then just compose-up)"
    fi
    printf '%s' "$passphrase"
}

section "demo members"
declare -A secret
secret[en]=$(add olivia.bennett@example.test "Olivia Bennett" tenant_admin)
for name in "Noah Carter" "Emma Hughes" "Liam Foster" "Ava Morgan"; do
    email="$(echo "$name" | tr 'A-Z ' 'a-z.')@example.test"
    add "$email" "$name" member > /dev/null
done
secret[fr]=$(add camille.martin@example.test "Camille Martin" tenant_admin)
for name in "Lucas Bernard" "Inès Moreau" "Hugo Petit" "Léa Dubois"; do
    email="$(echo "$name" | iconv -f utf-8 -t ascii//TRANSLIT | tr 'A-Z ' 'a-z.')@example.test"
    add "$email" "$name" member > /dev/null
done
pass "created two admins and eight colleagues"

section "playwright"
docker run --rm --network mlbpp_edge --ipc host --user "${DEV_UID:-$(id -u)}:${DEV_GID:-$(id -g)}" \
    -v "$PWD:/workspace" -w /workspace/web \
    -e E2E_BASE_URL=https://localhost -e "E2E_HOST_RULES=MAP localhost traefik" \
    -e DOCS_EN_EMAIL=olivia.bennett@example.test -e "DOCS_EN_SECRET=${secret[en]}" \
    -e DOCS_FR_EMAIL=camille.martin@example.test -e "DOCS_FR_SECRET=${secret[fr]}" \
    mlbpp-dev-e2e npx playwright test --config playwright.docs.config.ts "$@"
pass "images in docs/en/user-guide/images and docs/fr/user-guide/images"
