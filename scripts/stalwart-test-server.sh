#!/usr/bin/env bash
# Starts a throwaway Stalwart on http://localhost:8080 with the account the integration tests use.
set -euo pipefail

SERVER=stalwartlabs/stalwart:v1.2.4@sha256:df7bab393cf4cf35c66358cec777d8329049b523ec0a3846f79741f9136b4518
CLI=stalwartlabs/cli:2.0.1@sha256:4380a49b2bcd46094b8e2aa022d9ed94dc36b9dee004d74e9fb94d0668d7360b
ADMIN=admin:stillpost-test-admin
USER_PASSWORD=${STILLPOST_STALWART_PASSWORD:-stillpost-test}
NAME=stillpost-stalwart

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
docker rm -f "$NAME" >/dev/null 2>&1 || true
docker volume rm -f "$NAME-etc" "$NAME-data" >/dev/null

wait_for_server() {
  for _ in $(seq 60); do
    curl -fs http://127.0.0.1:8080/healthz/live >/dev/null && return
    sleep 1
  done
  docker logs "$NAME"
  echo "Stalwart did not come up" >&2
  exit 1
}

run_server() {
  docker run -d --name "$NAME" -p 127.0.0.1:8080:8080 "$@" \
    -v "$NAME-etc:/etc/stalwart" -v "$NAME-data:/var/lib/stalwart" "$SERVER" >/dev/null
}

# An existing config.json skips the setup wizard; everything else lives in the data store.
docker run --rm -v "$NAME-etc:/etc/stalwart" --entrypoint sh "$SERVER" \
  -c 'echo "{\"@type\":\"RocksDb\",\"path\":\"/var/lib/stalwart/\"}" > /etc/stalwart/config.json'

# Recovery mode serves only the management API, which applies the plan.
run_server -e STALWART_RECOVERY_MODE=1 -e STALWART_RECOVERY_ADMIN="$ADMIN"
wait_for_server
cat > "$work/plan.ndjson" <<PLAN
{"@type":"upsert","object":"Domain","matchOn":["name"],"value":{"dom-a":{"name":"example.com","certificateManagement":{"@type":"Manual"},"dkimManagement":{"@type":"Automatic"},"dnsManagement":{"@type":"Manual"},"subAddressing":{"@type":"Enabled"}}}}
{"@type":"update","object":"SystemSettings","value":{"defaultHostname":"mail.example.com","defaultDomainId":"#dom-a"}}
{"@type":"upsert","object":"Account","matchOn":["name"],"value":{"jane":{"@type":"User","name":"jane","domainId":"#dom-a","credentials":{"0":{"@type":"Password","secret":"$USER_PASSWORD"}}}}}
PLAN
# The CLI image runs as an unprivileged user.
chmod a+rx "$work" && chmod a+r "$work/plan.ndjson"
docker run --rm --network host -v "$work:/plan:ro" "$CLI" \
  --url http://127.0.0.1:8080 --user "${ADMIN%%:*}" --password "${ADMIN#*:}" apply --file /plan/plan.ndjson

# A normal start creates the default listeners, including plain HTTP on 8080.
docker rm -f "$NAME" >/dev/null
# The JMAP session would otherwise advertise https://<defaultHostname>.
run_server -e STALWART_PUBLIC_URL=http://localhost:8080
wait_for_server
session=$(curl -fsS -L -u "jane@example.com:$USER_PASSWORD" http://127.0.0.1:8080/.well-known/jmap)
echo "$session" | grep -o '"apiUrl":"[^"]*"'
echo "$session" | grep -q '"apiUrl":"http://localhost:8080/' || { echo "unexpected apiUrl" >&2; exit 1; }
