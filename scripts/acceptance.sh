#!/usr/bin/env bash
# The acceptance scenario catalog (L17-US07, docs/{en,fr}/acceptance/):
#
#   scripts/acceptance.sh check
#       Every page has its French page with the same scenarios, kinds and
#       automated tests; every scenario is complete (story, kind, who, steps
#       or evidence, expected results); every test it names exists in web/e2e/;
#       the packages table of each README counts the pages' scenarios.
#   scripts/acceptance.sh round VERSION [PREVIOUS_BODY_FILE [RERUN…]]
#       Prints the body of the checklist issue of an acceptance round of
#       VERSION (a release candidate). With the body of the previous round's
#       issue, its ticked scenarios stay ticked, but those of RERUN: scenario
#       ids (L05-US03) or packages (L05) touched by the fixes since.
#
# Run from the repository root; `just docs-check` and
# `just acceptance-round` call it. ACCEPTANCE_DOCS (default docs) and
# ACCEPTANCE_E2E (default web/e2e) point the tests to fixtures.
set -euo pipefail

docs="${ACCEPTANCE_DOCS:-docs}"
e2e="${ACCEPTANCE_E2E:-web/e2e}"
repository_url="https://github.com/argoleon/MyLittleBigProjectPlanner"

usage() {
    sed -n '2,18p' "$0" >&2
    exit 2
}

# scenarios FILE LANGUAGE: one line per scenario, fields separated by the
# unit separator (\037: `read` would merge empty fields between tabs):
# id, title, kind, who, level, story number, tests (" | "-separated),
# evidence count, step count, expected (yes/no).
scenarios() {
    awk -v lang="$2" '
        BEGIN {
            if (lang == "fr") {
                story = "^- Récit : "; kind = "^- Nature : "; who = "^- Qui : "
                tests = "^- Automatisé par : "; evidence = "^- Preuve : "; expected = "^Attendu :$"
            } else {
                story = "^- Story: "; kind = "^- Kind: "; who = "^- Who: "
                tests = "^- Automated by: "; evidence = "^- Evidence: "; expected = "^Expected:$"
            }
        }
        function flush() {
            if (id != "") printf "%s\037%s\037%s\037%s\037%s\037%s\037%s\037%d\037%d\037%s\n", id, title, k, w, level, number, t, ev, steps, expects
        }
        /^## L[0-9][0-9]-US[0-9]+ · / {
            flush()
            id = $2; title = $0; sub(/^## [^ ]+ · /, "", title)
            k = ""; w = ""; level = ""; number = ""; t = ""; ev = 0; steps = 0; expects = "no"
            next
        }
        id == "" { next }
        $0 ~ story {
            line = $0
            if (match(line, /\[#[0-9]+\]/)) number = substr(line, RSTART + 2, RLENGTH - 3)
            n = split(line, parts, ", "); level = parts[n]
            next
        }
        $0 ~ kind { k = $0; sub(kind, "", k); next }
        $0 ~ who { w = $0; sub(who, "", w); next }
        $0 ~ tests { ref = $0; sub(tests, "", ref); t = (t == "" ? ref : t " | " ref); next }
        $0 ~ evidence { ev++; next }
        /^[0-9]+\. / { steps++; next }
        $0 ~ expected { expects = "yes"; next }
        END { flush() }
    ' "$1"
}

# table LANGUAGE: the rows of the packages table of the catalog's README,
# counted from the pages.
table() {
    local lang="$1" page name heading rows level
    for page in "$docs/$lang"/acceptance/l[0-9][0-9].md; do
        name="$(basename "$page")"
        heading="$(sed -n '1s/^# //p' "$page")"
        rows="$(scenarios "$page" "$lang")"
        level="$(cut -d $'\037' -f 5 <<< "$rows" | sort -u | paste -sd, - | sed 's/,/, /g')"
        awk -F '\037' -v link="[$heading]($name)" -v level="$level" -v lang="$lang" '
            { all++; kind[$3]++ }
            END {
                if (lang == "fr") { m = "manuel"; a = "automatisé"; e = "preuve" } else { m = "manual"; a = "automated"; e = "evidence" }
                printf "| %s | %s | %d | %d | %d | %d |\n", link, level, all, kind[m], kind[a], kind[e]
            }
        ' <<< "$rows"
    done
}

# kind_in_english FRENCH_KIND
kind_in_english() {
    case "$1" in
        manuel) echo manual ;;
        automatisé) echo automated ;;
        preuve) echo evidence ;;
        *) echo "?$1" ;;
    esac
}

# test_exists "`file` › title": the spec exists and declares that test.
test_exists() {
    local ref="$1" file title
    [[ "$ref" =~ ^\`([^\`]+)\`\ ›\ (.+)$ ]] || return 1
    file="${BASH_REMATCH[1]}" title="${BASH_REMATCH[2]}"
    [ -f "$e2e/$file" ] || return 1
    grep -F -- "$title" "$e2e/$file" | grep -q "test("
}

check() {
    local failures=0 pages=0 count=0
    problem() {
        echo "  FAIL  $*" >&2
        failures=$((failures + 1))
    }
    local en fr name
    shopt -s nullglob
    for en in "$docs"/en/acceptance/l[0-9][0-9].md; do
        name="$(basename "$en")"
        fr="$docs/fr/acceptance/$name"
        pages=$((pages + 1))
        local lot
        lot="$(tr '[:lower:]' '[:upper:]' <<< "${name%.md}")"
        [ -f "$fr" ] || {
            problem "$name: no French page"
            continue
        }
        local en_rows fr_rows
        en_rows="$(scenarios "$en" en)"
        fr_rows="$(scenarios "$fr" fr)"
        [ -n "$en_rows" ] || problem "$name: no scenario"
        if [ "$(cut -d $'\037' -f 1 <<< "$en_rows")" != "$(cut -d $'\037' -f 1 <<< "$fr_rows")" ]; then
            problem "$name: the English and French pages do not have the same scenarios, in the same order"
            continue
        fi
        local id title kind who level number tests evidence steps expected
        local fr_kind fr_tests fr_level
        while IFS=$'\037' read -r id title kind who level number tests evidence steps expected; do
            count=$((count + 1))
            [[ "$id" == "$lot"-* ]] || problem "$id is on the page of $lot"
            [ -n "$number" ] || problem "$id: no story link"
            [[ "$level" =~ ^(essential|important)$ ]] || problem "$id: level '$level', not essential or important"
            [ -n "$who" ] || problem "$id: no Who"
            [ "$expected" = yes ] || problem "$id: no Expected"
            case "$kind" in
                manual | automated) [ "$steps" -gt 0 ] || problem "$id: no steps" ;;
                evidence) [ "$evidence" -gt 0 ] || problem "$id: no Evidence" ;;
                *) problem "$id: kind '$kind', not manual, automated or evidence" ;;
            esac
            if [ "$kind" = automated ]; then
                [ -n "$tests" ] || problem "$id: automated, but no test"
            elif [ -n "$tests" ]; then
                problem "$id: $kind, but names tests"
            fi
            local ref
            if [ -n "$tests" ]; then
                while IFS= read -r ref; do
                    test_exists "$ref" || problem "$id: no such test in $e2e: $ref"
                done <<< "${tests// | /$'\n'}"
            fi
            IFS=$'\037' read -r _ _ fr_kind _ fr_level _ fr_tests _ _ _ < <(awk -F '\037' -v id="$id" '$1 == id' <<< "$fr_rows")
            [ "$(kind_in_english "$fr_kind")" = "$kind" ] || problem "$id: kind $kind in English, $fr_kind in French"
            [ "$fr_tests" = "$tests" ] || problem "$id: the French page names other tests"
            case "$level/$fr_level" in
                essential/essentiel | important/important) ;;
                *) problem "$id: level $level in English, $fr_level in French" ;;
            esac
        done <<< "$en_rows"
        local duplicates
        duplicates="$(cut -d $'\037' -f 1 <<< "$en_rows" | sort | uniq -d)"
        [ -z "$duplicates" ] || problem "$name: scenarios twice: $duplicates"
    done
    for fr in "$docs"/fr/acceptance/l[0-9][0-9].md; do
        [ -f "$docs/en/acceptance/$(basename "$fr")" ] || problem "$(basename "$fr"): no English page"
    done
    [ "$pages" -gt 0 ] || problem "no page in $docs/en/acceptance/"
    local lang readme
    for lang in en fr; do
        readme="$docs/$lang/acceptance/README.md"
        if [ "$(grep '^| \[L[0-9]' "$readme" 2> /dev/null)" != "$(table "$lang")" ]; then
            problem "$readme: the packages table is not that of the pages; it should read:
$(table "$lang")"
        fi
    done
    if [ "$failures" -gt 0 ]; then
        echo "acceptance: $failures problem(s)" >&2
        exit 1
    fi
    echo "acceptance: $count scenarios on $pages pages, in English and French, every test found"
}

round() {
    local version="$1" previous="${2:-}"
    shift $(($# < 2 ? $# : 2))
    local rerun=("$@")
    [[ "$version" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$ ]] || usage
    [ -z "$previous" ] || [ -f "$previous" ] || {
        echo "acceptance: no file $previous" >&2
        exit 2
    }
    # Ticked in the previous round, and not to run again.
    passed() {
        local id="$1" item
        [ -n "$previous" ] || return 1
        for item in "${rerun[@]}"; do
            if [ "$id" = "$item" ] || [ "${id%%-*}" = "$item" ]; then
                return 1
            fi
        done
        grep -Eq "^- \[[xX]\] \*\*$id\*\*" "$previous"
    }

    local catalog="$repository_url/blob/$version/docs"
    cat << EOF
Acceptance round of **$version** on the acceptance environment (\`just deploy acceptance $version\`, then \`just env-check acceptance\`).

Catalog: [English]($catalog/en/acceptance/README.md) · [français]($catalog/fr/acceptance/README.md). How to run a round: [Acceptance scenarios]($catalog/en/acceptance/README.md#running-a-round).

- **Manual** scenarios: the key user named in *Who* runs it on the acceptance environment, then ticks it, or comments with what failed and opens a defect (label \`acceptance\`, linked here).
- **Automated** scenarios: the release manager ticks them once the CI run of the release branch at $version is green.
- **Evidence** scenarios: the release manager checks the evidence the catalog names, and ticks them.
- An **accepted workaround** is ticked, with a comment naming the workaround and who accepted it.
EOF
    if [ -n "$previous" ]; then
        echo "- Carried from the previous round: the scenarios it passed${rerun[*]:+, except ${rerun[*]}} (to run again after the fixes)."
    fi
    local en name lot heading id title kind who level number tests evidence steps expected box
    for en in "$docs"/en/acceptance/l[0-9][0-9].md; do
        name="$(basename "$en" .md)"
        heading="$(sed -n '1s/^# //p' "$en")"
        printf '\n## %s\n\n' "$heading"
        while IFS=$'\037' read -r id title kind who level number tests evidence steps expected; do
            box=" "
            passed "$id" && box="x"
            printf -- '- [%s] **%s** [%s](%s/en/acceptance/%s.md#%s) · %s · %s%s\n' \
                "$box" "$id" "$title" "$catalog" "$name" "$(anchor "$id · $title")" "$kind" "$who" \
                "$([ "$level" = important ] && echo " · important" || true)"
        done < <(scenarios "$en" en)
    done
}

# anchor HEADING: GitHub's anchor of a heading.
anchor() {
    tr '[:upper:]' '[:lower:]' <<< "$1" | sed -E 's/[^[:alnum:] _-]//g; s/ /-/g'
}

[ $# -ge 1 ] || usage
command="$1"
shift
case "$command" in
    check)
        [ $# -eq 0 ] || usage
        check
        ;;
    round)
        [ $# -ge 1 ] || usage
        round "$@"
        ;;
    *) usage ;;
esac
