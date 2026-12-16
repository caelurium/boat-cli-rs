"""Local integration tests: uv run --with paramiko python tests/cli.py"""

import json
import os
import shlex
import socket
import subprocess
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

import paramiko


class Boat(BaseHTTPRequestHandler):
    def respond(self, **body):
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.end_headers()
        self.wfile.write(json.dumps({"ok": True, **body}).encode())

    def do_POST(self):
        self.server.body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        if self.path == "/sandboxes/demo/sshkey":
            self.respond(type="sshKey", sshUser="user", hostKey=self.server.host_key,
                         sshEndpoint=self.server.endpoint)
        elif self.path == "/sandboxes/demo/commands":
            self.respond(type="command", success=False, stdout="out", stderr="err",
                         exitCode=42, timedOut=False)
        elif self.path == "/sandboxes/demo/fork":
            self.respond(type="fork", id="copy", status="starting")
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

    def do_PUT(self):
        if self.path != "/blob?secret=private-token" or "Authorization" in self.headers:
            return self.send_error(403)
        self.server.blob = self.rfile.read(int(self.headers["Content-Length"]))
        self.send_response(204)
        self.end_headers()

    def do_GET(self):
        if self.path == "/blob?secret=private-token":
            if "Authorization" in self.headers:
                return self.send_error(403)
            self.send_response(200)
            self.send_header("Content-Length", str(len(self.server.blob)))
            self.end_headers()
            self.wfile.write(self.server.blob[:getattr(self.server, "cut", None)])
            return
        page = {"/sandboxes": 1, "/sandboxes?cursor=next": 2}.get(self.path)
        if not page:
            return self.send_error(404)
        self.respond(type="list", sandboxes=[dict(id=str(page), name="demo", state="running",
                     desktopAvailable=False, snapshotAvailable=False)],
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


class CLI(unittest.TestCase):
    def setUp(self):
        home = tempfile.TemporaryDirectory()
        self.addCleanup(home.cleanup)
        self.api = HTTPServer(("127.0.0.1", 0), Boat)
        threading.Thread(target=self.api.serve_forever, daemon=True).start()
        self.addCleanup(self.api.server_close)
        self.addCleanup(self.api.shutdown)
        self.env = dict(HOME=home.name, PATH=os.environ["PATH"], BOAT_API_KEY="test",
                        BOAT_API_URL=f"http://127.0.0.1:{self.api.server_port}")

    def cli(self, *args, timeout=10):
        return subprocess.run(["target/debug/boatr", *args], env=self.env, timeout=timeout,
                              stdin=subprocess.DEVNULL, capture_output=True, text=True)

    def test_exec(self):
        result = self.cli("exec", "demo", "printf", "%s", "two words")
        self.assertEqual((result.returncode, result.stdout, result.stderr), (42, "out", "err"))
        self.assertEqual(shlex.split(self.api.body["command"]), ["printf", "%s", "two words"])

    def test_list(self):
        result = self.cli("list", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual([s["id"] for s in json.loads(result.stdout)], ["1", "2"])

    def test_fork(self):
        result = self.cli("fork", "demo", "--no-auto-stop", "--no-env", "--json")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["id"], "copy")
        self.assertEqual(self.api.body, {"ttlSeconds": None, "noEnv": True})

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
