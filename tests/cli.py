"""Local integration tests: uv run --with paramiko python tests/cli.py"""

import base64
import io
import json
import os
import shlex
import socket
import subprocess
import tarfile
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

import paramiko
from account import AccountTests


class Boat(BaseHTTPRequestHandler):
    def frames(self, *frames):
        self.send_response(200)
        self.send_header("Content-Type", "application/x-ndjson")
        self.end_headers()
        for frame in frames:
            self.wfile.write(json.dumps(frame).encode() + b"\n")

    def respond(self, **body):
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps({"ok": True, **body}).encode())

    def do_POST(self):
        if urlsplit(self.path).path == "/sandboxes/demo/interrupt":
            self.server.query = parse_qs(urlsplit(self.path).query)
            self.respond(type="sandbox.interrupted", id="demo", status="interrupted")
            return
        self.server.body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/sandboxes/demo/prompt":
            self.server.prompts = getattr(self.server, "prompts", 0) + 1
            self.server.run = dict(id="p1", promptId="p1", sandboxId="demo", status="queued",
                                   done=False, conversationId="c1")
            self.respond(type="prompt.queued", id="demo", promptId="p1", conversationId="c1",
                         promptRun=self.server.run, status="queued", provider="codex")
        elif self.path == "/sandboxes/demo/steer":
            self.respond(type="steer", id="demo", conversationId="c1", promptId="p1",
                         native=True, status="accepted")
        elif self.path == "/sandboxes/demo/host":
            public = self.server.body["public"]
            self.respond(type="host", isProtected=not public,
                         url="https://demo.example/" + ("" if public else "?_token=private"))
        elif self.path == "/sandboxes/demo/desktop?theme=dark":
            self.respond(type="desktop", desktopUrl="https://demo.example/view#token=dark")
        elif self.path == "/sandboxes/demo/desktop?vnc=1":
            self.server.polls = getattr(self.server, "polls", 0) + 1
            if self.server.polls == 1:
                self.respond(type="desktop", provisioning=True)
            else:
                self.respond(type="desktop", desktopUrl="https://demo.example/vnc", mode="vnc")
        elif self.path == "/sandboxes/demo/browser":
            self.respond(type="browser", **self.server.session)
        elif self.path == "/sandboxes/demo/sshkey":
            self.respond(type="sshKey", sshUser="user", hostKey=self.server.host_key,
                         sshEndpoint=self.server.endpoint)
        elif self.path == "/environments/env1/repos?org=team":
            self.respond(success=True, versionNumber=3)
        elif self.path == "/environments/env1/upgrade":
            self.respond(success=True, upgraded=1, failed=1)
        elif self.path == "/sandboxes/demo/commands":
            self.server.starts = getattr(self.server, "starts", 0) + 1
            if self.server.body.get("stream"):
                self.frames(*self.server.frames)
            elif self.server.body.get("detached"):
                self.respond(type="started", success=True, processId=7, pid=512,
                             commandId="cmd_a", command="job", startedAt="2026-01-01T00:00:00Z")
            else:
                self.respond(type="command", success=False, stdout="out", stderr="err",
                             exitCode=42, timedOut=False)
        elif self.path == "/sandboxes":
            self.server.creation = self.server.body
            self.respond(type="sandbox.created", status="ready", sandbox=dict(
                id="demo", name="demo", state=getattr(self.server, "state", "ready"),
                desktopAvailable=False, snapshotAvailable=False))
        elif self.path == "/teams/team_demo/invites":
            self.respond(success=True)
        elif self.path == "/saved-snapshots/dev/shares":
            self.respond(shareCode="bsh_example", share=dict(id="shr_1"))
        elif self.path in ["/sandboxes/demo/share", "/sandboxes/demo/unshare"]:
            self.respond(message="updated", restartRequired=self.path.endswith("/share"))
        elif self.path == "/sandboxes/demo/recover":
            self.respond(type="sandbox.recovering", status="recovering", message="Restarting agent")
        elif self.path in ("/sandboxes/demo/resume", "/sandboxes/demo/stop"):
            self.respond(type="action", id="demo", status="pending")
        elif self.path == "/sandboxes/demo/fork":
            self.respond(type="fork", id="copy", status="starting")
        elif self.path == "/saved-snapshots":
            self.respond(type="snapshot.saving", status="saving",
                         snapshot=dict(name=self.server.body["name"], status="saving",
                                       sourceSandboxId=self.server.body["sandboxId"],
                                       createdAt="2026-01-01T00:00:00Z"))
        elif self.path in ("/sandboxes/demo/files/upload-url", "/sandboxes/demo/files/download-url"):
            method = "PUT" if self.path.endswith("/upload-url") else "GET"
            self.respond(type="file.url", method=method, path=self.server.body["path"],
                         expiresAt="2030-01-01T00:00:00Z",
                         url=f"http://127.0.0.1:{self.server.server_port}/blob?secret=private-token")
        elif self.path == "/sandboxes/demo/files/move":
            self.respond(type="file.move", path=self.server.body["source"],
                         destination=self.server.body["destination"])
        else:
            self.send_error(404)

    def do_PATCH(self):
        if self.path in ("/orgs/active", "/orgs/team_demo"):
            self.server.body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            self.respond(type="org", active=dict(id="me", name="Me", type="personal"),
                         newSandboxesPrivate=True)
            return
        if self.path != "/sandboxes/demo":
            return self.send_error(404)
        self.server.body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.respond(type="sandbox.info", sandbox=dict(
            id="demo", name=self.server.body.get("name", "dev"), state="running",
            ttlSeconds=self.server.body.get("ttlSeconds"), desktopAvailable=False,
            snapshotAvailable=False))

    def do_PUT(self):
        if self.path.startswith("/environments/env1?include="):
            self.server.body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            self.respond(success=True, environment=dict(network=self.server.body["network"]))
            return
        if urlsplit(self.path).path == "/sandboxes/demo/network":
            self.server.auth = self.headers.get("Authorization"), self.headers.get("X-Boat-Org")
            self.server.policy = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            self.respond(network=dict(status="pending"))
            return
        if self.path in ("/environments/env1", "/environments/env1/vars/TOKEN",
                         "/environments/env1/secret-files"):
            self.server.body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            self.respond(success=True, versionNumber=2)
            return
        if self.path != "/blob?secret=private-token" or "Authorization" in self.headers:
            return self.send_error(403)
        self.server.blob = self.rfile.read(int(self.headers["Content-Length"]))
        self.send_response(204)
        self.end_headers()

    def do_DELETE(self):
        if self.path == "/saved-snapshots/dev/shares/shr_1":
            self.respond(share=dict(id="shr_1", status="revoked"))
            return
        if self.path == "/sandboxes/demo":
            self.server.deleted = True
            self.respond(type="deleted", operation=dict(id="op", kind="sandbox", targetId="demo",
                         status="queued", reason="user", attemptCount=1, requestedAt="now"))
            return
        if self.path == "/sandboxes/demo/commands/7":
            self.respond(type="stopped", processId=7, running=False, signaled=True)
        elif self.path == "/saved-snapshots/dev":
            self.respond(type="snapshot.deleted", name="dev", status="deleted")
        elif (self.path == "/snapshots/snap1"
              and self.headers.get("X-Ascii-Confirm-Delete") == "snap1"):
            self.respond(type="deletion", operation=dict(id="op1", kind="snapshot",
                         targetId="snap1", reason="requested", status="pending",
                         attemptCount=0, requestedAt="2026-01-01T00:00:00Z"))
        else:
            self.send_error(404)

    def do_GET(self):
        url = urlsplit(self.path)
        query = parse_qs(url.query)
        if url.path == "/sandboxes/demo/prompts/p1":
            self.server.run.update(status=getattr(self.server, "outcome", "finished"), done=True)
            self.respond(type="prompt.status", id="demo", promptRun=self.server.run)
            return
        if url.path == "/sandboxes/demo/conversations":
            self.respond(type="conversations", id="demo", conversations=[
                dict(id="c1", prompts=3, current=True, running=True, lastHarness="codex")])
            return
        if url.path == "/sandboxes/demo/events":
            self.server.query = query
            if "cursor" not in query:
                events = [dict(type="response", taskId="old", conversationId="c1", timestamp=1,
                               id="a", data=dict(content="old answer"), extra="preserved")]
                info = dict(limit=1, hasMore=True, nextCursor="next")
            elif query["cursor"] == ["next"]:
                done = getattr(self.server, "run", {}).get("done", False)
                events = [dict(type="response", taskId="p1", conversationId="c1", timestamp=2,
                               id="b", data=dict(content="hello" if done else "hel", is_streaming=not done))]
                info = dict(limit=1, hasMore=False)
            else:
                return self.send_error(400)
            self.respond(type="events.list", id="demo", events=events, pageInfo=info)
            return
        if url.path == "/orgs":
            self.respond(type="orgs", activeWalletChosen=True, orgs=[
                dict(id="me", name="Me", type="personal", active=True, role="owner", memberCount=1),
                dict(id="team_demo", name="demo", type="org", active=False, role="admin", memberCount=2)])
            return
        if url.path == "/teams/team_demo":
            self.respond(team=dict(newSandboxesPrivate=True), members=[dict(login="oscar")], invites=[])
            return
        if url.path == "/saved-snapshots/dev/shares":
            self.respond(shares=[dict(id="shr_1", codePrefix="bsh_ex", useCount=1, status="active")])
            return
        if url.path == "/sandboxes/demo/network":
            self.respond(network=dict(status="enforced", **self.server.policy))
            return
        if url.path == "/sandboxes/copy":
            self.respond(type="info",sandbox=dict(id="copy", name="copy", state="ready",
                         desktopAvailable=False, snapshotAvailable=False))
            return
        if url.path == "/limits":
            self.respond(type="limits", planName="Team", activeSandboxes=2,
                         maxActiveSandboxes=2, billingStatus="active", canStart=False,
                         startBlockedReason="capacity reached", wallet=dict(balanceDollars=1.5),
                         starts=dict(hour=dict(used=1, limit=5, remaining=4)),
                         machineTypes=[dict(type="large", available=False, reason="plan restriction")])
            return
        if url.path == "/sandboxes/demo/usage":
            self.server.query = query
            self.respond(type="usage", sandboxId="demo", sandboxType="large", billingMultiplier=2,
                         since="2026-01-01T00:00:00Z", until="2026-01-01T00:10:00Z",
                         seconds=1200, dollars=0.02, secondsPerDollar=60000, running=False)
            return
        if url.path == "/sandboxes/demo/processes":
            self.respond(type="processes", live=False, sampledAt="2026-01-01T00:00:00Z",
                         total=1, processes=[dict(pid=512, command="job", memoryMB=12.5)])
            return
        if url.path == "/sandboxes/demo/commands/7":
            self.respond(type="status", success=True, processId=7, pid=512, status="running",
                         running=True, stdout="recent", stderr="warning")
            return
        if url.path == "/sandboxes/demo/commands/7/stream":
            if query == {"stdoutOffset": ["0"], "stderrOffset": ["0"]}:
                self.frames(dict(type="attached", processId=7, stdoutOffset=0, stderrOffset=0),
                            dict(type="stdout", data="one"), dict(type="stderr", data="!"),
                            dict(type="reconnect", stdoutOffset=3, stderrOffset=1))
            elif query == {"stdoutOffset": ["3"], "stderrOffset": ["1"]}:
                self.frames(dict(type="heartbeat"), dict(type="stdout", data="two"),
                            dict(type="exit", status="exited", exitCode=23))
            else:
                self.send_error(400)
            return
        if url.path == "/sandboxes/demo/command-history":
            self.server.query = query
            self.respond(type="history", nextCursor="more", commands=[dict(
                commandId="cmd_a", sandboxId="demo", command="job", mode="detached",
                status="exited", processId=7, exitCode=23, stdoutBytes=6, stderrBytes=1,
                outputTruncated=False, startedAt="2026-01-01T00:00:00Z")])
            return
        if url.path == "/sandboxes/demo/command-history/cmd_a/logs":
            offset = int(query["offset"][0])
            channel = query["stream"][0]
            encoding = query["encoding"][0]
            data = ("err" if channel == "stderr" else "🍐").encode()
            chunk = data[offset:offset+2] if encoding == "base64" else data[offset:]
            end = offset + len(chunk)
            self.respond(type="logs", commandId="cmd_a", stream=channel, offset=offset,
                         nextOffset=end, size=len(data), encoding=encoding, done=end == len(data),
                         data=base64.b64encode(chunk).decode() if encoding == "base64" else chunk.decode())
            return
        if url.path == "/environments":
            if query.get("org", [None])[0] != self.headers.get("X-Boat-Org"):
                return self.send_error(400)
            self.respond(environments=[dict(
                id="env1", name="dev", isDefault=True, latestVersionNumber=1,
                safeForThirdParties=True, passGithub=False, passSecrets=False,
                passSandboxCredentials=False, passAgentsCredentials=False,
                envContents=getattr(self.server, "dotenv", 'TOKEN="private-value\\nsecond"\nMODE=dev'),
                secretFiles=[dict(path=".secret", contents="private-file")],
                selectedRepositories=[dict(fullName="org/app", baseBranch="main",
                                           databaseId="db1", setupScript="private-setup")],
                versions=[dict(id="v1", versionNumber=1, sandboxCount=2,
                               createdAt="2026-01-01T00:00:00Z")])])
            return
        if url.path == "/repos" and query.get("q") == ["org/app"]:
            more = query.get("cursor") != ["page2"]
            repo = dict(fullName="org/app-extra" if more else "org/app",
                        databaseId="db0" if more else "db1", id=123)
            self.respond(type="repos", environmentId="env1", selectedRepositories=[],
                         installations=[dict(repositories=[repo])],
                         pageInfo=dict(limit=1, hasMore=more, nextCursor="page2"))
            return
        if url.path == "/sandboxes/bx_demo/snapshots":
            more = "cursor" not in query
            self.respond(type="snapshots", snapshots=[dict(id="first" if more else "second",
                         sandboxId="bx_demo", status="completed", createdAt="2026-01-01T00:00:00Z")],
                         pageInfo=dict(limit=1, hasMore=more, nextCursor="after1"))
            return
        if url.path == "/sandboxes/bx_demo/snapshots/latest":
            self.respond(type="snapshot.latest", snapshot=dict(id="snap1", sandboxId="bx_demo",
                         status="completed", createdAt="2026-01-01T00:00:00Z"))
            return
        if url.path == "/snapshots/snap1/tree":
            self.respond(type="snapshot.tree", snapshotId="snap1", sandboxId="bx_demo",
                         generation=1, treeAvailable=True, truncated=True, fileCount=2,
                         totalSizeBytes=5, entries=[dict(path="a", kind="file", size=2)])
            return
        if url.path == "/snapshots/snap1/files":
            path = query.get("path", [None])[0]
            content = self.server.archive if path is None else path.encode() + b"\x00\xff"
            self.send_response(200)
            self.send_header("X-Snapshot-Entry-Kind", "dir" if path is None else "file")
            self.send_header("Content-Length", str(len(content)))
            self.end_headers()
            self.wfile.write(content)
            return
        if self.path == "/blob?secret=private-token":
            if "Authorization" in self.headers:
                return self.send_error(403)
            self.send_response(200)
            self.send_header("Content-Length", str(len(self.server.blob)))
            self.end_headers()
            self.wfile.write(self.server.blob[:getattr(self.server, "cut", None)])
            return
        if url.path != "/sandboxes":
            return self.send_error(404)
        page = 2 if query.get("cursor") == ["next"] else 1
        self.server.query = query
        row = dict(id=str(page), name="demo", state="running", desktopAvailable=False,
                   snapshotAvailable=False)
        if query.get("include") == ["cost"]:
            row["cost"] = dict(since="2026-01-01T00:00:00Z", seconds=600, dollars=0.01)
        self.respond(type="list", sandboxes=[row],
                     pageInfo=dict(limit=1, hasMore=page == 1, nextCursor="next"))


class Sandbox(paramiko.ServerInterface):
    def __init__(self, api):
        self.api = api
        self.shell = threading.Event()

    def get_allowed_auths(self, username):
        return "publickey"

    def check_auth_publickey(self, username, key):
        if username == "user" and self.api.body["key"].split()[1] == key.get_base64():
            return paramiko.AUTH_SUCCESSFUL
        return paramiko.AUTH_FAILED

    def check_channel_request(self, kind, chanid):
        return paramiko.OPEN_SUCCEEDED

    def check_channel_pty_request(self, *args):
        return True

    def check_channel_shell_request(self, channel):
        self.shell.set()
        return True


class CLI(AccountTests, unittest.TestCase):
    def setUp(self):
        home = tempfile.TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.api = HTTPServer(("127.0.0.1", 0), Boat)
        threading.Thread(target=self.api.serve_forever, daemon=True).start()
        self.addCleanup(self.api.server_close)
        self.addCleanup(self.api.shutdown)
        self.env = dict(HOME=home.name, PATH=os.environ["PATH"], BOAT_API_KEY="test",
                        BOAT_API_URL=f"http://127.0.0.1:{self.api.server_port}")

    def cli(self, *args, timeout=10, input=None):
        return subprocess.run(["target/debug/boatr", *args], env=self.env, timeout=timeout,
                              input=input, stdin=subprocess.DEVNULL if input is None else None,
                              capture_output=True, text=True)

    def test_prompt(self):
        result = self.cli("prompt", "demo", "--provider", "codex", "--resume", "c1",
                          "--model", "example", "--reasoning-effort", "high", "--fast", "do", "this")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "hello\n")
        self.assertEqual(self.api.prompts, 1)
        self.assertEqual(self.api.body, dict(prompt="do this", provider="codex", conversationId="c1",
                                            model="example", reasoningEffort="high", fast=True))
        self.assertEqual(self.api.query, dict(sort=["asc"], conversation=["c1"], type=["response"],
                                             cursor=["next"]))

    def test_attachments(self):
        doc = Path(self.env["HOME"]) / "note.txt"
        doc.write_text("test")
        image = doc.with_suffix(".png")
        image.write_bytes(b"\x89PNG\x00\xff")
        result = self.cli("prompt", "demo", "--detach", "--ultrafast", "--attach", doc,
                          "--image", image, "compare")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.body, dict(prompt="compare", speed="ultrafast", attachments=[
            dict(filename="note.txt", mimeType="text/plain", base64Data="dGVzdA=="),
            dict(filename="note.png", mimeType="image/png", base64Data="iVBORwD/")]))
        self.assertNotEqual(self.cli("prompt", "demo", "--attach", doc.parent, "test").returncode, 0)
        self.assertEqual(self.cli("prompt", "demo", "--fast", "--ultrafast", "test").returncode, 2)
        self.assertEqual(self.api.prompts, 1)

    def test_prompt_failure(self):
        self.api.outcome = "failed"
        result = self.cli("prompt", "demo", "test", "--json")
        self.assertNotEqual(result.returncode, 0)
        frames = [json.loads(line) for line in result.stdout.splitlines()]
        self.assertEqual([f["type"] for f in frames], ["prompt.queued", "response", "response", "prompt.status"])
        self.assertEqual(frames[-1]["status"], "failed")
        self.assertEqual(self.api.prompts, 1)

    def test_detached_prompt(self):
        result = self.cli("prompt", "demo", "--new", "--detach", "-", input="one\ntwo")
        self.assertEqual(result.stdout.strip(), "p1", result.stderr)
        self.assertEqual(self.api.body, dict(prompt="one\ntwo", new=True))
        self.assertFalse(self.api.run["done"])
        result = self.cli("prompt-status", "demo", "p1", "--json")
        self.assertTrue(json.loads(result.stdout)["done"])
        self.assertEqual(self.cli("prompt", "demo", "--new", "--resume", "c1", "test").returncode, 2)
        self.assertEqual(self.api.prompts, 1)

    def test_agent_controls(self):
        result = self.cli("convos", "demo", "--json")
        self.assertEqual(json.loads(result.stdout)[0]["id"], "c1")
        result = self.cli("events", "demo", "--convo", "c1", "--convo", "c2", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        events = [json.loads(line) for line in result.stdout.splitlines()]
        self.assertEqual([event["id"] for event in events], ["a", "b"])
        self.assertEqual(events[0]["extra"], "preserved")
        self.assertEqual(self.api.query["conversation"], ["c1,c2"])
        result = self.cli("steer", "demo", "--conversation", "c1", "also", "test")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.body, dict(conversation="c1", message="also test"))
        result = self.cli("interrupt", "demo", "--convo", "c1")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.query, dict(conversation=["c1"]))

    def test_context(self):
        self.assertEqual(self.cli("use", "demo").stdout.strip(), "demo")
        self.assertEqual(self.cli("ps").returncode, 0)
        self.assertEqual(self.cli("exec", "current", "self").returncode, 42)
        self.assertEqual(self.api.body["command"], "self")
        self.env["BOATR_CURRENT"] = "other"
        self.env["BOAT_SANDBOX_ID"] = "demo"
        self.assertEqual(self.cli("current").stdout.strip(), "other")
        self.assertEqual(self.cli("ps", "self").returncode, 0)
        self.assertEqual(self.cli("delete", "--yes").returncode, 2)
        self.cli("use", "--clear")
        del self.env["BOATR_CURRENT"], self.env["BOAT_SANDBOX_ID"]
        self.assertIn("boatr use", self.cli("ps").stderr)

    def test_host(self):
        result = self.cli("host", "demo", "3000", "--localhost", "--title", "My app")
        self.assertEqual(result.stdout.strip(), "https://demo.example/?_token=private", result.stderr)
        self.assertEqual(self.api.body, dict(port=3000, public=False, localhost=True, title="My app"))
        result = self.cli("host", "demo", "8080", "--public", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.body, dict(port=8080, public=True))
        self.assertFalse(json.loads(result.stdout)["isProtected"])
        for args in [["0"], ["65536"], ["80", "--private", "--public"]]:
            self.assertEqual(self.cli("host", "demo", *args).returncode, 2)

    def test_desktop(self):
        result = self.cli("desktop", "demo", "--theme", "dark")
        self.assertEqual(result.stdout.strip(), "https://demo.example/view#token=dark", result.stderr)
        result = self.cli("desktop", "demo", "--vnc", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["desktopUrl"], "https://demo.example/vnc")
        self.assertEqual(self.api.polls, 2)
        self.assertEqual(self.api.body, {})

    def test_browser(self):
        self.api.session = dict(browserUrl="https://demo.example/chrome#token=abc")
        result = self.cli("browser", "demo", "--profile", "/data/chrome", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout), self.api.session)
        self.assertEqual(self.api.body, dict(chromeProfileDir="/data/chrome"))
        self.assertEqual(self.cli("browser", "demo", "--profile", "relative").returncode, 2)
        for session in [dict(desktopUrl="https://demo.example/#secret"), dict(browserUrl="file:///secret")]:
            self.api.session = session
            result = self.cli("browser", "demo")
            self.assertNotEqual(result.returncode, 0)
            self.assertEqual(result.stdout, "")
            self.assertNotIn("secret", result.stderr)

    def test_env_redaction(self):
        for flags in ([], ["--json"]):
            result = self.cli("env", "info", "dev", *flags)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("TOKEN", result.stdout)
            self.assertIn(".secret", result.stdout)
            self.assertNotIn("private-", result.stdout + result.stderr)
        self.api.dotenv = 'TOKEN="private-unclosed'
        result = self.cli("env", "info", "dev", "--json")
        self.assertNotIn("private-unclosed", result.stderr + result.stdout)

    def test_env_single_item_writes(self):
        for args, body in [
            (["set-var", "dev", "TOKEN=-"], {"value": "private-value="}),
            (["set-file", "dev", ".secret"], {"path": ".secret", "contents": "private-value=\n"}),
        ]:
            result = self.cli("env", *args, "--json", input="private-value=\n")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(self.api.body, body)
            self.assertNotIn("private-", result.stdout + result.stderr)
            self.assertEqual(json.loads(result.stdout)["versionNumber"], 2)
        result = self.cli("env", "set", "dev", "--github", "false", "--credential-profile", "default")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.body, {"passGithub": False, "credentialProfileId": None})

    def test_env_repo_pagination(self):
        result = self.cli("env", "add-repo", "dev", "org/app", "--org", "team", "--branch", "trunk")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.body, {"repositoryId": "db1", "baseBranch": "trunk"})

    def test_env_partial_upgrade(self):
        result = self.cli("env", "upgrade", "dev", "--sandbox", "one", "--sandbox", "two", "--json")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.api.body, {"agentIds": ["one", "two"]})
        self.assertEqual(json.loads(result.stdout)["failed"], 1)

    def test_oauth_session(self):
        self.assertEqual(self.cli("status", "--check").returncode, 0)
        key = self.env.pop("BOAT_API_KEY")
        self.assertEqual(self.cli("status", "--check").returncode, 1)
        self.env["BOAT_API_KEY"] = key
        config = Path(self.env["HOME"]) / "config"
        self.env["XDG_CONFIG_HOME"] = str(config)
        path = config / "boatr" / "session.json"
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps(dict(access_token="access-value", refresh_token="refresh-value",
                                        scopes=["sandbox.read"], expires_at=4102444800)))
        path.chmod(0o600)
        self.assertEqual(json.loads(self.cli("status", "--json").stdout)["method"], "api_key")
        self.assertEqual(self.cli("list").returncode, 0)
        del self.env["BOAT_API_KEY"]
        result = self.cli("list")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("custom API URLs", result.stderr)
        del self.env["BOAT_API_URL"]
        result = self.cli("status", "--json")
        self.assertEqual(json.loads(result.stdout), {"method": "oauth", "scopes": ["sandbox.read"]})
        result = self.cli("ssh", "demo")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("lacks ssh", result.stderr)
        self.assertIn("lacks agent.prompt", self.cli("prompt", "demo", "test").stderr)
        self.assertNotIn("access-value", result.stderr)
        self.assertNotIn("refresh-value", result.stderr)
        path.chmod(0o644)
        self.assertIn("private session", self.cli("status").stderr)

    def test_network(self):
        result = self.cli("network", "set", "demo", "--org", "team", "--add-allow-from", "me",
                          "--clear-https-allow", "--wait", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.auth, ("Bearer test", "team"))
        self.assertEqual(self.api.policy, dict(inbound="boat-only", inboundAllowAdd=["me"], httpsAllow=[]))
        self.assertEqual(json.loads(result.stdout)["network"]["status"], "enforced")
        self.assertNotEqual(self.cli("network", "set", "demo", "allow").returncode, 0)
        self.assertNotEqual(self.cli("network", "set", "demo", "open", "--allow", "foo").returncode, 0)
        result = self.cli("new", "--network", "allow", "--allow", "example.org")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.creation, {"network": dict(mode="allow", allow=["example.org"])})

    def test_restore_options(self):
        self.assertEqual(self.cli("new", "--keep-files").returncode, 2)
        self.assertEqual(self.cli("fork", "demo", "--no-env", "--keep-files", "--no-snapshots").returncode, 0)
        self.assertEqual(self.api.body, dict(noEnv=True, keepFiles=True, snapshots=False))
        self.assertEqual(self.cli("resume", "demo", "--beta-resume-memory-snapshot", "--no-wait").returncode, 0)
        self.assertEqual(self.api.body, dict(memorySnapshot=True))
        self.assertEqual(self.cli("stop", "demo", "--exact", "-y").returncode, 0)
        self.assertEqual(self.api.body, dict(exact=True))
        self.assertEqual(self.cli("snapshot", "bx_demo", "dev", "--exact").returncode, 0)
        self.assertTrue(self.api.body["exact"])
        result = self.cli("env", "set", "dev", "--network", "deny", "--github", "false")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.body, dict(network=dict(mode="deny", allow=[]), passGithub=False))

    def test_provision(self):
        path = Path(self.env["HOME"]) / "setup"
        path.write_text("echo ok")
        result = self.cli("new", "--file", f"hello={path}", "--setup-file", path, "--host", "8000:public",
                          "--no-monitoring", "--no-snapshots", "--wait", "-e", "TEST=a=b")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.creation, dict(files=[dict(path="hello", content="echo ok")],
                         setupScript="echo ok", hostedPorts=[dict(port=8000, public=True)],
                         monitoring=False, snapshots=False, env=dict(TEST="a=b")))
        result = self.cli("fork", "demo", "--wait", "--fail-fast", "--json")
        self.assertEqual(json.loads(result.stdout)["state"], "ready")
        self.assertEqual(self.api.body, dict(failFast=True))
        self.assertIn("Restarting agent", self.cli("recover", "demo").stdout)

    def test_run(self):
        result = self.cli("run", "--from", "dev", "--", "job")
        self.assertEqual(result.returncode, 23, result.stderr)
        self.assertEqual(result.stdout, "onetwo")
        self.assertTrue(self.api.deleted)
        self.assertEqual(self.api.creation, {"from": "dev", "snapshots": False})
        self.api.deleted = False
        self.api.state = "error"
        self.assertNotEqual(self.cli("run", "job").returncode, 0)
        self.assertTrue(self.api.deleted)
        self.api.deleted = False
        self.api.state = "ready"
        result = self.cli("run", "--keep", "--json", "job")
        self.assertEqual(result.returncode, 23, result.stderr)
        self.assertTrue(json.loads(result.stdout.splitlines()[-1])["kept"])
        self.assertFalse(self.api.deleted)

    def test_exec(self):
        result = self.cli("exec", "demo", "printf", "%s", "two words")
        self.assertEqual((result.returncode, result.stdout, result.stderr), (42, "out", "err"))
        self.assertEqual(shlex.split(self.api.body["command"]), ["printf", "%s", "two words"])

    def test_stream_channels_and_exit(self):
        self.api.frames = [dict(type="started", commandId="cmd_a"), dict(type="stdout", data="out"),
                           dict(type="stderr", data="err"), dict(type="exit", exitCode=19, success=False)]
        result = self.cli("exec", "demo", "--stream", "job")
        self.assertEqual((result.returncode, result.stdout, result.stderr), (19, "out", "err"))
        self.api.frames[-1]["timedOut"] = True
        result = self.cli("exec", "demo", "--json", "--stream", "job")
        self.assertEqual(result.returncode, 124, result.stderr)
        frames = [json.loads(line) for line in result.stdout.splitlines()]
        self.assertEqual([f["type"] for f in frames], ["started", "stdout", "stderr", "exit"])
        self.assertTrue(frames[-1]["timedOut"])

    def test_interrupted_stream_never_restarts(self):
        self.api.frames = [dict(type="stdout", data="partial")]
        result = self.cli("exec", "demo", "--stream", "job")
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "partial")
        self.assertEqual(self.api.starts, 1)

    def test_detached_lifecycle(self):
        start = self.cli("exec", "demo", "--detach", "job")
        self.assertEqual(start.stdout.strip(), "7", start.stderr)
        status = self.cli("exec", "demo", "--status", "7", "--json")
        self.assertEqual(json.loads(status.stdout)["stdout"], "recent")
        result = self.cli("exec", "demo", "--attach", "7")
        self.assertEqual((result.returncode, result.stdout, result.stderr), (23, "onetwo", "!"))
        stopped = self.cli("exec", "demo", "--kill", "7", "--json")
        self.assertTrue(json.loads(stopped.stdout)["signaled"])

    def test_unlimited_command_starts_only_once(self):
        result = self.cli("exec", "--timeout", "0", "demo", "job")
        self.assertEqual(result.returncode, 23, result.stderr)
        self.assertEqual(result.stdout, "onetwo")
        self.assertEqual(self.api.starts, 1)
        self.assertNotIn("timeoutSeconds", self.api.body)

    def test_process_sample_and_history(self):
        result = self.cli("ps", "demo")
        self.assertIn("Last stored sample", result.stderr)
        self.assertIn("512", result.stdout)
        result = self.cli("history", "demo", "--limit", "5", "--mode", "commands", "--json")
        self.assertEqual(json.loads(result.stdout)["commands"][0]["commandId"], "cmd_a")
        self.assertEqual(self.api.query, {"limit": ["5"], "mode": ["commands"]})
        result = self.cli("history", "demo", "cmd_a")
        self.assertEqual(result.stdout, "🍐", result.stderr)
        result = self.cli("history", "demo", "cmd_a", "--stderr", "--follow")
        self.assertEqual(result.stdout, "err", result.stderr)

    def test_list(self):
        result = self.cli("list", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual([s["id"] for s in json.loads(result.stdout)], ["1", "2"])
        self.assertEqual(self.api.query["state"], ["ready,idle,running"])
        result = self.cli("list", "--json", "--all")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertNotIn("state", self.api.query)

    def test_filtered_list(self):
        result = self.cli("list", "--label", "repo=a=b", "--label", "env=dev", "--cost",
                          "--limit", "1", "--name-prefix", "dev", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.query, {"label": ["repo=a=b", "env=dev"], "include": ["cost"],
                                          "limit": ["1"], "namePrefix": ["dev"]})
        self.assertEqual(json.loads(result.stdout)[0]["cost"]["dollars"], 0.01)
        result = self.cli("list", "--filter", "sr", "--limit", "2", "--label", "env=dev")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.query["state"], ["archived,ready,idle,running"])
        self.assertEqual(self.api.query["cursor"], ["next"])
        self.assertEqual(self.api.query["limit"], ["1"])
        self.assertEqual(self.api.query["label"], ["env=dev"])

    def test_sandbox_patch(self):
        for args, change in [
            (["rename", "demo", "new name"], {"name": "new name"}),
            (["extend", "demo", "--hours", "2"], {"ttlSeconds": 7200}),
            (["extend", "demo", "--ttl", "30"], {"ttlSeconds": 30}),
            (["extend", "demo", "--no-auto-stop"], {"ttlSeconds": None}),
        ]:
            result = self.cli(*args)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(self.api.body, change)
        for args in [[], ["--hours", "721"], ["--ttl", "0"], ["--ttl", "30", "--no-auto-stop"]]:
            self.assertEqual(self.cli("extend", "demo", *args).returncode, 2)

    def test_usage_and_limits(self):
        result = self.cli("usage", "demo", "--since", "1767225600", "--until", "2026-01-01T00:10:00Z")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.query, {"since": ["1767225600"], "until": ["2026-01-01T00:10:00Z"]})
        self.assertIn("1200 billable seconds", result.stdout)
        self.assertIn("$0.0200", result.stdout)
        result = self.cli("limits", "--all")
        self.assertEqual(result.returncode, 0, result.stderr)
        for expected in ["2/2 active", "capacity reached", "4 remaining", "$1.50", "plan restriction"]:
            self.assertIn(expected, result.stdout)
        self.assertFalse(json.loads(self.cli("limits", "--json").stdout)["canStart"])

    def test_fork(self):
        result = self.cli("fork", "demo", "--no-auto-stop", "--no-env", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["id"], "copy")
        self.assertEqual(self.api.body, {"ttlSeconds": None, "noEnv": True})
        result = self.cli("fork", "demo", "--label", "env=dev", "--label", "ref=a=b")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.body, {"labels": {"env": "dev", "ref": "a=b"}})

    def test_org(self):
        self.assertEqual(json.loads(self.cli("org", "--json").stdout)["id"], "me")
        self.assertEqual(json.loads(self.cli("org", "--json", "--org", "demo").stdout)["id"], "team_demo")
        self.assertNotEqual(self.cli("org", "members").returncode, 0)
        self.assertIn("oscar", self.cli("org", "members", "--org", "demo").stdout)
        result = self.cli("org", "invite", "someone@example.org", "--org", "demo")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.body, {"email": "someone@example.org"})
        result = self.cli("org", "default-visibility", "private", "--org", "demo")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.body, {"newSandboxesPrivate": True})
        self.assertEqual(self.cli("org", "switch", "personal").returncode, 0)
        self.assertEqual(self.api.body, {"org": None})

    def test_sharing(self):
        self.assertIn("Stop and resume", self.cli("share", "demo").stderr)
        self.assertFalse(json.loads(self.cli("unshare", "demo", "--json").stdout)["restartRequired"])
        code = self.cli("snapshot", "share", "dev")
        self.assertEqual(code.stdout.strip(), "bsh_example", code.stderr)
        listing = self.cli("snapshot", "shares", "dev")
        self.assertIn("shr_1", listing.stdout)
        self.assertNotIn("bsh_example", listing.stdout)
        result = self.cli("snapshot", "unshare", "dev", "shr_1", "--json")
        self.assertEqual(json.loads(result.stdout)["share"]["status"], "revoked")

    def test_snapshot_save_pending(self):
        result = self.cli("snapshot", "bx_demo", "dev", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.api.body, {"sandboxId": "bx_demo", "name": "dev"})
        self.assertEqual(json.loads(result.stdout)["status"], "saving")

    def test_snapshot_pagination(self):
        for flags, expected in [([], ["first"]), (["--all"], ["first", "second"])]:
            result = self.cli("snapshots", "bx_demo", "--json", "--limit", "1", *flags)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual([s["id"] for s in json.loads(result.stdout)], expected)

    def test_snapshot_delete_confirmation(self):
        for args in [("delete", "snap1"), ("delete", "--all", "bx_demo"), ("rm", "dev")]:
            result = self.cli("snapshot", *args)
            self.assertEqual(result.returncode, 2)
            self.assertIn("--yes", result.stderr)
        result = self.cli("snapshot", "delete", "snap1", "--yes", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)[0]["operationId"], "op1")
        result = self.cli("snapshot", "rm", "dev", "--yes", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["status"], "deleted")

    def test_snapshot_tree(self):
        result = self.cli("snapshot", "tree", "bx_demo", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        tree = json.loads(result.stdout)
        self.assertTrue(tree["truncated"])
        self.assertEqual(tree["entries"][0]["path"], "a")

    def test_snapshot_selective_pull(self):
        out = Path(self.env["HOME"]) / "selected"
        result = self.cli("snapshot", "--json", "pull", "bx_demo", "-o", out,
                          "--path", "/home/user/a b", "--path", "second")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["snapshotId"], "snap1")
        self.assertEqual((out / "home/user/a b").read_bytes(), b"/home/user/a b\x00\xff")
        self.assertEqual((out / "second").read_bytes(), b"second\x00\xff")
        result = self.cli("snapshot", "pull", "snap1", "-o", out)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("already exists", result.stderr)

    def test_snapshot_archive(self):
        home = Path(self.env["HOME"])
        out = home / "restored"
        for name in ["../escape", "project/data"]:
            data = io.BytesIO()
            with tarfile.open(fileobj=data, mode="w") as archive:
                for filename in ["first", name]:
                    info = tarfile.TarInfo(filename)
                    info.size = 3
                    archive.addfile(info, io.BytesIO(b"abc"))
            self.api.archive = data.getvalue()
            result = self.cli("snapshot", "pull", "snap1", "--out", out)
            if name == "../escape":
                self.assertNotEqual(result.returncode, 0)
                self.assertFalse(out.exists())
                self.assertFalse((home / "escape").exists())
            else:
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual((out / name).read_bytes(), b"abc")

    def test_file_round_trip(self):
        path = Path(self.env["HOME"]) / "large.bin"
        data = bytes(range(256)) * 24576  # Beyond the SDK inline limit of 5 MiB.
        path.write_bytes(data)
        result = self.cli("files", "put", "demo", path, "remote file", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["size"], len(data))
        path.unlink()
        result = self.cli("files", "get", "demo", "remote file", path)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(path.read_bytes(), data)

    def test_interrupted_download(self):
        path = Path(self.env["HOME"]) / "original"
        path.write_bytes(b"keep me")
        self.api.blob = b"replacement"
        self.api.cut = 3
        result = self.cli("files", "get", "demo", "remote", path)
        self.assertNotEqual(result.returncode, 0)
        self.assertNotIn("private-token", result.stderr)
        self.assertEqual(path.read_bytes(), b"keep me")

    def test_files_stdout(self):
        self.api.blob = b"no trailing newline"
        result = self.cli("files", "get", "demo", "remote", "-")
        self.assertEqual(result.stdout, self.api.blob.decode(), result.stderr)

    def test_move_requires_explicit_overwrite(self):
        for flags in ([], ["--overwrite"]):
            result = self.cli("files", "mv", "demo", "old", "new", *flags)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(self.api.body, {"source": "old", "destination": "new",
                                             "overwrite": bool(flags)})

    def local_push(self, source, destination):
        # Replace the network hop, but run the actual extraction command and tar.
        home = Path(self.env["HOME"])
        ssh = home / "ssh"
        ssh.write_text('#!/bin/sh\nfor arg do cmd=$arg; done\nexec sh -c "$cmd"\n')
        ssh.chmod(0o755)
        self.env["PATH"] = f"{home}:{self.env['PATH']}"
        self.api.endpoint = "127.0.0.1:22"
        self.api.host_key = "ssh-ed25519 AAAA"
        return self.cli("push", "demo", source, "--to", destination, "--json")

    def test_push_git_subdirectory(self):
        home = Path(self.env["HOME"])
        repo = home / "repo"
        source = repo / "src"
        source.mkdir(parents=True)
        subprocess.run(["git", "init", "-q", repo], check=True)
        (repo / ".gitignore").write_text("*.log\noutput/\n")
        (source / "tracked.log").write_text("tracked")
        subprocess.run(["git", "-C", repo, "add", "-f", "src/tracked.log"], check=True)
        (source / "tracked.log").write_text("modified")
        (source / "ignored.log").write_text("ignored")
        (source / "output").mkdir()
        (source / "output" / "ignored").touch()
        (source / "new\nfile").write_bytes(b"\xff\x00")
        (source / "link").symlink_to("tracked.log")
        dest = home / "sandbox's $dir"
        dest.mkdir()
        (dest / "unrelated").touch()
        result = self.local_push(source, dest)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["entries"], 3)
        self.assertEqual({p.name for p in dest.iterdir()},
                         {"tracked.log", "new\nfile", "link", "unrelated"})
        self.assertEqual((dest / "tracked.log").read_text(), "modified")
        self.assertEqual((dest / "new\nfile").read_bytes(), b"\xff\x00")
        self.assertTrue((dest / "link").is_symlink())

    def test_push_plain_directory(self):
        home = Path(self.env["HOME"])
        source = home / "source"
        (source / "empty").mkdir(parents=True)
        (source / ".hidden").write_text("data")
        dest = home / "dest"
        result = self.local_push(source, dest)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((dest / "empty").is_dir())
        self.assertEqual((dest / ".hidden").read_text(), "data")

    def test_push_remote_failure(self):
        home = Path(self.env["HOME"])
        source = home / "source"
        source.mkdir()
        dest = home / "not-a-directory"
        dest.touch()
        result = self.local_push(source, dest)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")

    def start_ssh(self, mismatch=False):
        listener = socket.create_server(("127.0.0.1", 0))
        self.addCleanup(listener.close)
        key = paramiko.RSAKey.generate(2048)
        pinned = paramiko.RSAKey.generate(2048) if mismatch else key
        self.api.host_key = f"ssh-rsa {pinned.get_base64()}"
        self.api.endpoint = f"127.0.0.1:{listener.getsockname()[1]}"
        server = Sandbox(self.api)
        finished = threading.Event()
        self.addCleanup(finished.set)

        def serve():
            conn, _ = listener.accept()
            with paramiko.Transport(conn) as transport:
                transport.add_server_key(key)
                try:
                    transport.start_server(server=server)
                except (EOFError, ConnectionResetError, paramiko.SSHException):
                    if mismatch:
                        return
                    raise
                if mismatch:
                    return
                channel = transport.accept(5)
                if server.shell.wait(5):
                    channel.sendall(b"connected\n")
                    transport.packetizer.write_all = lambda data: None
                    finished.wait(35)

        threading.Thread(target=serve, daemon=True).start()

    def test_wrong_host_key(self):
        self.start_ssh(mismatch=True)
        result = self.cli("ssh", "demo")
        self.assertEqual(result.returncode, 255, result.stderr)
        self.assertIn("Host key verification failed", result.stderr)

    def test_dead_vm(self):
        # Complete a real SSH handshake, then silently drop all server packets
        # while keeping TCP open. A clean socket close would miss this bug.
        self.start_ssh()
        start = time.monotonic()
        result = self.cli("ssh", "-t", "demo", timeout=30)
        self.assertIn("connected", result.stdout, result.stderr)
        self.assertEqual(result.returncode, 255)
        self.assertIn("not responding", result.stderr)
        self.assertLess(time.monotonic() - start, 27)


if __name__ == "__main__":
    unittest.main()
