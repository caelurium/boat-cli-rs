import json
from pathlib import Path
from http.server import BaseHTTPRequestHandler


class Fixture(BaseHTTPRequestHandler):
    def request_json(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.server.requests.append((self.command, self.path, json.loads(body or "null")))
        response = self.server.responses.get((self.command, self.path))
        if response is None:
            return self.send_error(404)
        self.send_response(200)
        if isinstance(response, bytes):
            self.send_header("Content-Type", "application/pdf")
            self.end_headers()
            self.wfile.write(response)
            return
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(dict(ok=True, **response)).encode())

    do_GET = do_POST = do_PUT = do_DELETE = do_PATCH = request_json


class AccountTests:
    def test_compliance(self):
        self.fixture({
            ("GET", "/account/data-retention"): dict(enabled=False),
            ("GET", "/deletion-operations/op"): dict(operation=dict(status="pending")),
            ("GET", "/billing/subprocessors"): dict(current=dict(version="v2")),
            ("GET", "/billing/subprocessors/v2/pdf"): b"%PDF-1.4\n",
            ("POST", "/billing/subprocessors/contacts"): dict(success=True),
            ("POST", "/billing/dpa/preview"): dict(sha256="digest"),
            ("POST", "/billing/dpa/send"): dict(success=True),
        })
        self.assertEqual(self.cli("data-retention", "enable").returncode, 2)
        self.assertNotEqual(self.cli("data-retention", "enable", "--yes").returncode, 0)
        self.assertEqual(self.api.requests, [])
        self.assertFalse(json.loads(self.cli("data-retention", "status", "--json").stdout)["enabled"])
        self.assertIn("pending", self.cli("deletion", "status", "op").stdout)
        path = Path(self.env["HOME"]) / "list.pdf"
        result = self.cli("subprocessors", "download", "-o", path)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(path.read_bytes(), b"%PDF-1.4\n")
        self.assertEqual(self.cli("subprocessors", "notify", "remove", "me@example.org").returncode, 0)
        self.assertTrue(self.api.requests[-1][2]["remove"])
        args = ["dpa", "send", "--company", "Demo", "--country", "US", "--address", "Example",
                "--role", "controller", "--signer", "Jane", "--signer-email", "j@example.org", "--signer-title", "CEO"]
        self.assertEqual(self.cli(*args).returncode, 0)
        self.assertEqual(self.api.requests[-1][1], "/billing/dpa/preview")
        self.assertEqual(self.cli(*args, "--yes").returncode, 0)
        self.assertEqual(self.api.requests[-1][2]["sha256"], "digest")

    def test_customer_keys(self):
        self.fixture({
            ("GET", "/account/key"): dict(key=dict(recipient="age1demo", fingerprint="abc")),
            ("DELETE", "/account/key/passkeys/p1"): dict(success=True),
        })
        self.assertEqual(json.loads(self.cli("key", "public", "--json").stdout)["recipient"], "age1demo")
        self.assertEqual(self.cli("key", "remove-passkey", "p1").returncode, 0)
        self.assertEqual(self.cli("key", "forget", "--yes").returncode, 2)
        self.assertIn("BOATR_KEY_HELPER", self.cli("key", "create").stderr)
        helper = Path(self.env["HOME"]) / "helper"
        helper.write_text('#!/bin/sh\nprintf "%s\\n" "$@"\nexit 17\n')
        helper.chmod(0o700)
        self.env.update(BOATR_KEY_HELPER=str(helper), BOATR_CURRENT="demo")
        result = self.cli("key", "send", "current", "--key-file", "my key")
        self.assertEqual(result.returncode, 17)
        self.assertEqual(result.stdout.splitlines(), ["--no-update", "--key-file", "my key", "--api-url",
                                                      self.env["BOAT_API_URL"], "key", "send", "demo"])
        self.assertEqual(self.cli("env", "push", "dev", "current").stdout.splitlines()[-3:], ["push", "dev", "demo"])
        self.assertEqual(self.cli("ai", "push", "current").stdout.splitlines()[-3:], ["ai", "push", "demo"])
        self.assertEqual(len(self.api.requests), 2)

    def test_org_admin(self):
        self.fixture({
            ("GET", "/orgs"): dict(type="orgs", activeWalletChosen=True, orgs=[
                dict(id="team_1", name="acme", active=True, type="org", role="owner", memberCount=3)]),
            ("GET", "/teams/team_1"): dict(members=[dict(id="a", name="Alex"), dict(id="b", name="Alex")]),
            ("POST", "/teams/team_1/transfer"): dict(success=True),
            ("POST", "/billing/move-to-org"): dict(success=True),
            ("DELETE", "/teams/team_1"): dict(success=True),
        })
        for cmd in ("delete", "migrate"):
            self.assertEqual(self.cli("org", cmd).returncode, 2)
        self.assertIn("ambiguous", self.cli("org", "transfer", "Alex").stderr)
        self.assertTrue(all(method == "GET" for method, _, _ in self.api.requests))
        self.assertEqual(self.cli("org", "transfer", "a").returncode, 0)
        self.assertEqual(self.api.requests[-1][2], dict(memberId="a"))
        self.assertEqual(self.cli("org", "migrate", "--yes").returncode, 0)
        self.assertEqual(self.api.requests[-1][2], dict(teamId="team_1"))
        self.assertEqual(self.cli("org", "delete", "--yes").returncode, 0)
        self.assertEqual(self.api.requests[-1][0], "DELETE")

    def test_label_delete(self):
        self.fixture({
            ("GET", "/sandboxes?limit=200&label=type%3Dci"): dict(type="list", sandboxes=[
                dict(id="demo", name="demo", state="ready", labels=dict(type="prod"),
                     desktopAvailable=False, snapshotAvailable=False)]),
        })
        self.assertEqual(self.cli("delete", "--label", "type=ci").returncode, 2)
        result = self.cli("delete", "--label", "type=ci", "--yes")
        self.assertIn("non-matching", result.stderr)
        self.assertEqual(len(self.api.requests), 1)

    def test_ci(self):
        self.fixture({
            ("GET", "/ci?state=active&limit=2&repo=org%2Fdemo"): dict(jobs=[dict(id="j1")]),
            ("GET", "/ci/jobs/j1/logs"): dict(logs="passed\n", done=True),
            ("POST", "/ci/public"): dict(success=True),
        })
        result = self.cli("ci", "--repo", "org/demo", "--state", "active", "--limit", "2", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["jobs"][0]["id"], "j1")
        self.assertEqual(self.cli("ci", "logs", "j1", "-f").stdout, "passed\n")
        self.assertEqual(self.cli("ci", "public", "org").returncode, 0)
        self.assertEqual(self.api.requests[-1][2], dict(account="org", dryRun=True))
        self.assertNotEqual(self.cli("ci", "public", "org", "on", "--users", " ").returncode, 0)
        self.assertEqual(len(self.api.requests), 3)
        self.assertEqual(self.cli("ci", "public", "org", "on", "--users", "alice").returncode, 0)
        self.assertEqual(self.api.requests[-1][2], dict(account="org", allow=True, users="alice"))

    def test_apps(self):
        self.fixture({
            ("GET", "/oauth/apps"): dict(apps=[dict(clientId="a", name="dev", clientSecret="redact"),
                dict(clientId="b", name="dev")], connections=[dict(clientId="c", appName="dev")]),
            ("POST", "/oauth/apps"): dict(clientId="app"),
            ("PATCH", "/oauth/apps/a"): dict(app=dict(clientId="a", name="new")),
            ("DELETE", "/oauth/connections/c"): dict(success=True),
        })
        result = self.cli("app", "create", "demo", "--redirect-uri", "http://localhost:4321", "--no-secret")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.requests[-1][2]["clientType"], "public")
        self.assertNotIn("redact", self.cli("app", "list", "--json").stdout)
        self.assertEqual(self.cli("app", "delete", "a").returncode, 2)
        self.assertIn("ambiguous", self.cli("app", "secret", "dev").stderr)
        self.assertEqual(self.cli("app", "update", "a", "--name", "new").returncode, 0)
        self.assertEqual(self.api.requests[-1][2], {"name": "new"})
        self.assertEqual(self.cli("app", "disconnect", "dev").returncode, 0)
        self.assertEqual(self.api.requests[-1][:2], ("DELETE", "/oauth/connections/c"))

    def test_integrations(self):
        hook = dict(id="wh_1", url="https://example.org", secret="private")
        self.fixture({
            ("POST", "/webhooks"): dict(webhook=hook, secret="once"),
            ("GET", "/webhooks"): dict(webhooks=[hook]),
            ("PUT", "/telemetry"): dict(telemetry=dict(endpoint="https://example.org", headers=["key"]),
                                        test=dict(ok=False, status=401, message="private")),
        })
        self.assertNotEqual(self.cli("webhook", "create", "http://example.org").returncode, 0)
        self.assertEqual(self.api.requests, [])
        result = self.cli("webhook", "create", "https://example.org", "-e", "ready,error")
        self.assertEqual(result.stdout.strip(), "once", result.stderr)
        self.assertEqual(self.api.requests[-1][2]["events"], ["sandbox.ready", "sandbox.error"])
        result = self.cli("webhook", "list", "--json")
        self.assertEqual(json.loads(result.stdout)[0]["id"], "wh_1")
        self.assertNotIn("private", result.stdout)
        result = self.cli("telemetry", "set", "https://example.org", "-H", "key=private==", "--json")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.api.requests[-1][2]["headers"], {"key": "private=="})
        self.assertEqual(json.loads(result.stdout)["testStatus"], 401)
        self.assertNotIn("private", result.stdout + result.stderr)

    def test_billing(self):
        self.fixture({
            ("GET", "/orgs"): dict(type="orgs", activeWalletChosen=True, orgs=[
                dict(id="team_1", name="acme", active=False, type="org", role="owner", memberCount=1)]),
            ("GET", "/limits?include=features"): dict(sandboxPlanTiers=[dict(key="box_100", dollars=100)]),
            ("POST", "/billing/checkout"): dict(url="https://example.org/checkout"),
            ("POST", "/billing/wallet/auto-top-up"): dict(enabled=False),
            ("GET", "/billing/wallet?teamId=team_1"): dict(balanceDollars=25),
        })
        self.assertEqual(self.cli("billing", "cancel").returncode, 2)
        self.assertNotEqual(self.cli("billing", "plan", "100").returncode, 0)
        self.assertNotEqual(self.cli("wallet", "auto-top-up", "1").returncode, 0)
        self.assertFalse(any(method == "POST" for method, _, _ in self.api.requests))
        result = self.cli("billing", "plan", "100", "--org", "acme", "--yes")
        self.assertEqual(result.stdout.strip(), "https://example.org/checkout", result.stderr)
        self.assertEqual(self.api.requests[-1][2], dict(kind="subscription", tier="box_100", teamId="team_1"))
        self.assertIn("25", self.cli("wallet", "--org", "acme").stdout)
        self.assertEqual(self.cli("wallet", "auto-top-up", "off").returncode, 0)
        self.assertEqual(self.api.requests[-1][2], dict(enabled=False))

    def test_ai(self):
        profile = dict(id="profile1", name="main", isDefault=True, canManage=True, connected=["provider"],
                       owner=dict(id="me", kind="personal", name="Me", aiProxyEnabled=True),
                       createdAt="now", updatedAt="now", customApis=[], value="never-display")
        self.fixture({
            ("GET", "/credential-profiles"): dict(type="profiles", profiles=[profile]),
            ("PUT", "/credential-profiles/main/keys/provider"): dict(type="profile", success=True, profile=profile),
            ("PUT", "/credential-profiles/profile1/accounts/provider/account1/active"):
                dict(type="accounts", success=True, accounts=[dict(id="account1", label="test", active=True)],
                     profileId="profile1", credential="provider"),
            ("PUT", "/sandboxes/demo/ai-access"): dict(type="ai", success=True, blocked=True, sandboxId="demo"),
            ("GET", "/sandboxes/demo/ai-usage?days=2"): dict(dollars=1.25),
        })
        result = self.cli("ai", "profile", "set-key", "main", "provider", input="never-display\n")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.requests[-1][2], dict(value="never-display"))
        self.assertNotIn("never-display", result.stdout + result.stderr)
        self.assertNotIn("never-display", self.cli("ai", "profiles", "--json").stdout)
        self.assertEqual(json.loads(self.cli("ai", "profiles", "--org-only", "--json").stdout), [])
        self.assertEqual(self.cli("ai", "profile", "access", "main", "--everyone", "--only", "a").returncode, 2)
        result = self.cli("ai", "switch", "provider", "account1", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue(json.loads(result.stdout)[0]["active"])
        self.assertEqual(self.cli("ai", "block", "demo").returncode, 0)
        self.assertEqual(self.api.requests[-1][2], dict(blocked=True))
        self.assertIn("1.25", self.cli("ai", "usage", "demo", "--days", "2").stdout)

    def fixture(self, responses):
        self.api.RequestHandlerClass = Fixture
        self.api.responses = responses
        self.api.requests = []

    def test_keys(self):
        key = dict(id="k1", name="ci", credentialLane="account", keyPrefix="abc",
                   keyLastFour="1234", createdAt="now", usage=dict(requests=12, windowDays=30),
                   resources=dict(total=1, sandboxes=1, agents=0))
        secret = dict(type="issued", secret="once-only", apiKey=key, apiKeys=[key])
        self.fixture({
            ("POST", "/api-keys/scoped"): secret,
            ("POST", "/api-keys/k1/rotate"): secret,
            ("DELETE", "/api-keys/k1"): dict(type="revoked", apiKeys=[]),
            ("GET", "/api-keys/k1/usage"): dict(type="usage", **key, createdResources=[]),
            ("GET", "/api-keys"): dict(type="keys", apiKeys=[dict(key, secret="hidden"),
                dict(key, id="machine", sandboxId="box")], catalog=dict(actions=[], presets={},
                defaultTtl="30d", maxTtl="365d", scopedCreationEnabled=True))})
        result = self.cli("api-key", "create", "ci", "--sandbox", "demo", "--actions", "exec,file.read")
        self.assertEqual(result.stdout.strip(), "once-only", result.stderr)
        self.assertNotIn("once-only", result.stderr)
        self.assertEqual(self.api.requests[-1][2], dict(name="ci", sandboxIds=["demo"], actions=["exec", "file.read"]))
        for args in [[], ["--preset", "admin", "--actions", "exec"]]:
            self.assertEqual(self.cli("api-key", "create", *args).returncode, 2)
        self.assertEqual(len(self.api.requests), 1)
        result = self.cli("api-key", "list", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("hidden", result.stdout)
        self.assertEqual([k["id"] for k in json.loads(result.stdout)], ["k1"])
        self.assertIn("12 requests", self.cli("api-key", "usage", "k1").stdout)
        self.assertEqual(self.cli("api-key", "rotate", "k1").stdout.strip(), "once-only")
        self.assertEqual(self.cli("api-key", "revoke", "k1").returncode, 0)
