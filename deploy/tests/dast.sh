#!/usr/bin/env bash
# Security scan of the production stack (L17-US03-T01): the security headers
# and cookie flags of each entry point (internal application, portal, API,
# MCP), then OWASP ZAP (Apache-2.0) as a signed-in tenant administrator:
# the API from its OpenAPI contract, the pages, the portal and the MCP
# endpoint, passive then active scan (deploy/tests/zap/plan.yaml). Fails on
# a missing header or flag, or on any High alert. The reports go to
# deploy/build/dast/ (a CI artifact).
#
# Needs the local stack running: `just dast` starts it. The scan writes
# data into the default tenant (projects, tickets…): use a stack whose data
# does not matter.
source "$(dirname "$0")/lib.sh"

ZAP_IMAGE=ghcr.io/zaproxy/zaproxy:2.17.0@sha256:9624669db72f54d86c4b46a7064518bd9bf79d8c61a4c31befa9923489f328af
REPORTS=deploy/build/dast
WORK=deploy/build/dast-work

rm -rf "$REPORTS" "$WORK"
mkdir -p "$REPORTS" "$WORK"
# ZAP runs as its own user (uid 1000) and writes there.
chmod a+rwx "$REPORTS" "$WORK"
headers_report="$REPORTS/headers.txt"

section "security headers"
# expect_header PATH HEADER_REGEX DESCRIPTION
expect_header() {
    local path="$1" pattern="$2" description="$3" headers
    headers="$(curl_edge --include --output /dev/null --dump-header - "https://localhost$path" | tr -d '\r')"
    grep -qiE "^$pattern" <<< "$headers" || fail "$path: $description missing: $headers"
    grep -iE "^$pattern" <<< "$headers" | head -1 | sed "s|^|$path  |" >> "$headers_report"
}
for path in / /portal/ /api/v1/ping /api/v1/openapi.json /.well-known/oauth-authorization-server /mcp; do
    expect_header "$path" 'strict-transport-security: max-age=31536000; includeSubDomains' "HSTS"
    expect_header "$path" 'x-content-type-options: nosniff' "X-Content-Type-Options"
done
pass "HSTS and nosniff on every entry point"
for path in / /portal/ /sign-in; do
    expect_header "$path" "content-security-policy: default-src 'self'; script-src 'self';" "a Content-Security-Policy without inline scripts"
    expect_header "$path" "content-security-policy: .*frame-ancestors 'none'" "frame-ancestors 'none'"
    expect_header "$path" "content-security-policy: .*object-src 'none'" "object-src 'none'"
    expect_header "$path" 'referrer-policy: strict-origin-when-cross-origin' "Referrer-Policy"
done
pass "the application and the portal send their Content-Security-Policy and Referrer-Policy"

section "a tenant administrator for the scan"
dast_email="dast-$(date +%s)@example.test"
dast_secret="$(head -c 24 /dev/urandom | base64 | tr -d '/+=')Aa1!"
printf '%s\n' "$dast_secret" | compose exec -T api /usr/local/bin/api add-member default "$dast_email" "Security Scan" --role tenant_admin > /dev/null \
    || fail "api add-member failed"
signed_in="$(curl_edge --include -X POST https://localhost/api/v1/auth/sign-in \
    -H 'content-type: application/json' -d "{\"email\": \"$dast_email\", \"password\": \"$dast_secret\"}" | tr -d '\r')"
grep -q '^HTTP/[0-9.]* 200' <<< "$signed_in" || fail "sign-in failed: $signed_in"
for cookie in mlbpp_session mlbpp_csrf; do
    line="$(grep -i "^set-cookie: $cookie=" <<< "$signed_in")" || fail "no $cookie cookie: $signed_in"
    grep -qi '; Secure' <<< "$line" || fail "$cookie is not Secure: $line"
    grep -qiE '; SameSite=(Lax|Strict)' <<< "$line" || fail "$cookie has no SameSite: $line"
    sed -E 's/=[^;]*;/=…;/' <<< "$line" >> "$headers_report"
done
grep -i '^set-cookie: mlbpp_session=' <<< "$signed_in" | grep -qi '; HttpOnly' || fail "the session cookie is not HttpOnly"
DAST_SESSION="$(grep -i '^set-cookie: mlbpp_session=' <<< "$signed_in" | sed -E 's/^[^=]*=([^;]*);.*/\1/')"
DAST_CSRF="$(grep -i '^set-cookie: mlbpp_csrf=' <<< "$signed_in" | sed -E 's/^[^=]*=([^;]*);.*/\1/')"
export DAST_SESSION DAST_CSRF
pass "signed in as $dast_email: HttpOnly, Secure, SameSite session cookie; Secure, SameSite CSRF cookie"

section "OWASP ZAP"
curl_edge --fail --silent --show-error https://localhost/api/v1/openapi.json > "$WORK/openapi-full.json" \
    || fail "no API contract"
# On the host's network: https://localhost:18443 is the stack's published
# port, the address its tenant and OAuth metadata are configured for.
# -silent: no request of ZAP's own (update checks), which would also wait
# on a network without Internet access.
status=0
docker run --rm --network host \
    -v "$PWD/deploy/tests/zap:/zap/plan:ro" \
    -v "$PWD/$WORK:/zap/work:rw" \
    -v "$PWD/$REPORTS:/zap/wrk:rw" \
    -e DAST_SESSION -e DAST_CSRF \
    --entrypoint sh "$ZAP_IMAGE" -c '
        python3 /zap/plan/contract.py /zap/plan/plan.yaml /zap/work/openapi-full.json /zap/work/openapi.json https://localhost:18443 \
        && zap.sh -cmd -silent -autorun /zap/plan/plan.yaml' || status=$?
[ -s "$REPORTS/zap-report.json" ] || fail "ZAP wrote no report (exit $status)"
summary="$(grep -E '^\| (High|Medium|Low|Informational) \|' "$REPORTS/zap-report.md" || true)"
echo "$summary"
[ "$status" -eq 0 ] || fail "ZAP found High alerts, or failed (exit $status): see $REPORTS/zap-report.html"
pass "no High alert (reports in $REPORTS)"
