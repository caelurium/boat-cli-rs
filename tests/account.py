import json
from http.server import BaseHTTPRequestHandler


class Fixture(BaseHTTPRequestHandler):
    def request_json(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        self.server.requests.append((self.command, self.path, json.loads(body or "null")))
        response = self.server.responses.get((self.command, self.path))
        if response is None:
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps(dict(ok=True, **response)).encode())

    do_GET = do_POST = do_PUT = do_DELETE = do_PATCH = request_json


class AccountTests:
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
