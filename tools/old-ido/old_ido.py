#!/usr/bin/env python3
"""old-ido: the pinned Ido fork under Docker, for IWillDo's T4 harness.

PLAN.md §6 (T4) and §9 M0 (S4); docs/spikes/s4-old-ido.md has the details.
Run it through the flake (`nix run .#old-ido -- <command>`), which supplies
python3 and the docker CLI. Standard library only.

Commands:
  up [--port N] [--cast FILE]   start a fresh container, provision the cast
  down                          remove the container (its data stays until the next up)
  status                        container state, URL and identities
  logs                          the container's log
  tools-list [--out FILE]       MCP initialize + tools/list, as JSON
  call TOOL [ARGS] [--as KEY]   one MCP tool call (debugging)
  rest METHOD PATH [BODY]       one REST call (debugging)
  mcp SCRIPT [--out FILE]       run an op script, write its transcript
  dump DIR                      consistent copy of the SQLite files and attachments
  fixture SCRIPT DIR            up, tools-list, mcp, dump and down, into DIR
  compare EXPECTED ACTUAL       diff two transcripts after normalisation
  validate SCRIPT...            static check of op scripts (run in T1)

Never point this at a live server: it only talks to the container it started.
"""

from __future__ import annotations

import argparse
import datetime as dt
import difflib
import hashlib
import json
import os
import re
import shutil
import socket
import sqlite3
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

IMAGE = (
    "ghcr.io/idanreed/ido:0.17.0-3"
    "@sha256:cb547657f5759c6f52d34353251f58dfd99f650737bb00e2c8200d0f4ad032ac"
)
HERE = Path(__file__).resolve().parent
DEFAULT_CAST = HERE / "cast.json"
TRANSCRIPT_FORMAT = "old-ido-transcript/1"
TOOLS_FORMAT = "old-ido-tools/1"
DUMP_FORMAT = "old-ido-dump/1"
MCP_ACCEPT = "application/json, text/event-stream"
MCP_PROTOCOL_VERSION = "2025-06-18"

# The fork's 19 MCP tools at 251ba447 (apps/api/src/mcp/server.ts).
FORK_TOOLS = {
    "list_projects",
    "get_project",
    "get_agenda",
    "search",
    "get_items",
    "create_tasks",
    "update_tasks",
    "schedule_tasks",
    "move_tasks",
    "delete_tasks",
    "add_comments",
    "update_comments",
    "delete_comments",
    "create_project",
    "create_folder",
    "update_projects",
    "update_folders",
    "delete_projects",
    "delete_folders",
}
STEP_KINDS = ("mcp", "rest", "trpc", "rpc", "sleep", "restart")

UUID_RE = re.compile(r"\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")
PLACEHOLDER_RE = re.compile(r"\$\{([^}]+)\}")
DATE_EXPR_RE = re.compile(r"^(ms:)?today(?:([+-])(\d+))?$")
ISO_DATETIME_RE = re.compile(
    r"\b\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?(?:Z|[+-]\d{2}:\d{2})?"
)
UTC_MINUTE_RE = re.compile(r"\b\d{4}-\d{2}-\d{2} \d{2}:\d{2} UTC\b")
DATE_RE = re.compile(r"\b(\d{4})-(\d{2})-(\d{2})\b(?P<wd> (?:Mon|Tue|Wed|Thu|Fri|Sat|Sun)\b)?")
EPOCH_MS_MIN = 946_684_800_000  # 2000-01-01
EPOCH_MS_MAX = 7_258_118_400_000  # 2200-01-01


class HarnessError(Exception):
    pass


def log(message: str) -> None:
    print(f"old-ido: {message}", file=sys.stderr, flush=True)


# --------------------------------------------------------------------------
# State: one container and data directory per instance (default: per worktree)


def default_instance() -> str:
    try:
        top = subprocess.run(
            ["git", "rev-parse", "--show-toplevel"],
            capture_output=True,
            text=True,
            check=True,
        ).stdout.strip()
    except (OSError, subprocess.CalledProcessError):
        top = os.getcwd()
    return "wt-" + hashlib.sha1(top.encode()).hexdigest()[:8]


class Paths:
    def __init__(self, instance: str | None, state_dir: str | None):
        self.instance = instance or os.environ.get("IWILLDO_OLD_IDO_INSTANCE") or default_instance()
        if not re.fullmatch(r"[A-Za-z0-9_.-]+", self.instance):
            raise HarnessError(f"bad instance name {self.instance!r}")
        base = state_dir or os.environ.get("IWILLDO_OLD_IDO_STATE")
        if base:
            self.root = Path(base)
        else:
            cache = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
            self.root = cache / "iwilldo" / "old-ido" / self.instance
        self.data = self.root / "data"
        self.state_file = self.root / "state.json"
        self.container = f"iwilldo-old-ido-{self.instance}"

    def load(self) -> dict[str, Any]:
        if not self.state_file.exists():
            raise HarnessError(f"no state at {self.state_file}; run `old-ido up` first")
        return json.loads(self.state_file.read_text())


# --------------------------------------------------------------------------
# Docker


def docker(*args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
    result = subprocess.run(["docker", *args], check=False, capture_output=True, text=True)
    if check and result.returncode != 0:
        raise HarnessError(
            f"docker {' '.join(args[:2])} failed: {result.stderr.strip() or result.stdout.strip()}"
        )
    return result


def container_status(name: str) -> str | None:
    result = docker("inspect", "-f", "{{.State.Status}}", name, check=False)
    return result.stdout.strip() if result.returncode == 0 else None


def ensure_image() -> None:
    if docker("image", "inspect", IMAGE, check=False).returncode != 0:
        log(f"pulling {IMAGE}")
        docker("pull", IMAGE)


def free_port() -> int:
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return int(sock.getsockname()[1])


def run_container(paths: Paths, port: int) -> None:
    env = {
        # Storage: plain SQLite files in the bind-mounted directory.
        "WBD_STORAGE_PATH": "/data",
        "WBD_DB_PATH": "/data/db",
        "WBD_DB_ENGINE": "sqlite",
        "WBD_SYNC_NOTIFICATIONS_BACKEND": "memory",
        # Scripts make many calls a second from one IP.
        "WBD_RATE_LIMIT_ENABLED": "false",
        # Recurring generation runs on a space call at most once per interval
        # per process. A day means: only on each space's first call after a
        # (re)start, so a script decides when it happens (a `restart` step)
        # instead of the wall clock.
        "WBD_TASK_GENERATION_INTERVAL_MS": "86400000",
        "TZ": "UTC",
        "HOME": "/tmp",
    }
    args = [
        "run",
        "-d",
        "--name",
        paths.container,
        "--label",
        f"iwilldo.old-ido.instance={paths.instance}",
        "--user",
        f"{os.getuid()}:{os.getgid()}",
        # No resolver: nothing in the container can reach a named host.
        "--dns",
        "127.0.0.1",
        "-p",
        f"127.0.0.1:{port}:3000",
        "-v",
        f"{paths.data}:/data",
    ]
    for key, value in env.items():
        args += ["-e", f"{key}={value}"]
    docker(*args, IMAGE)


def wait_healthy(container: str, base: str, timeout: float = 90.0) -> None:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            status, _, body = http("GET", f"{base}/api/health", timeout=2)
            if status == 200 and json.loads(body).get("ok") is True:
                return
        except (OSError, ValueError):
            pass
        if container_status(container) not in ("running", "created"):
            tail = docker("logs", "--tail", "40", container, check=False)
            raise HarnessError(f"container stopped while starting:\n{tail.stdout}{tail.stderr}")
        time.sleep(0.25)
    raise HarnessError(f"{base}/api/health not ready after {timeout:.0f}s")


# --------------------------------------------------------------------------
# HTTP (proxies off: only the local container is ever contacted)

_OPENER = urllib.request.build_opener(urllib.request.ProxyHandler({}))


def http(
    method: str,
    url: str,
    *,
    token: str | None = None,
    json_body: Any = None,
    raw: bytes | None = None,
    content_type: str | None = None,
    accept: str | None = None,
    timeout: float = 60,
) -> tuple[int, Any, bytes]:
    if not url.startswith(("http://127.0.0.1:", "http://localhost:")):
        raise HarnessError(f"refusing a non-local URL: {url}")
    headers: dict[str, str] = {}
    data = None
    if json_body is not None:
        data = json.dumps(json_body).encode()
        headers["content-type"] = "application/json"
    elif raw is not None:
        data = raw
        headers["content-type"] = content_type or "application/octet-stream"
    if token:
        headers["authorization"] = f"Bearer {token}"
    if accept:
        headers["accept"] = accept
    request = urllib.request.Request(url, data=data, method=method, headers=headers)
    try:
        with _OPENER.open(request, timeout=timeout) as response:
            return response.status, response.headers, response.read()
    except urllib.error.HTTPError as error:
        return error.code, error.headers, error.read()


def parse_json(body: bytes) -> Any:
    if not body:
        return None
    try:
        return json.loads(body)
    except ValueError:
        return {"_raw": body.decode(errors="replace")}


def trpc(base: str, procedure: str, payload: Any, token: str | None = None) -> Any:
    status, _, body = http("POST", f"{base}/api/trpc/{procedure}", token=token, json_body=payload)
    doc = parse_json(body)
    if status != 200 or not isinstance(doc, dict) or "error" in doc:
        raise HarnessError(f"tRPC {procedure} failed ({status}): {short(doc)}")
    # A mutation that returns nothing answers `{"result":{}}`.
    return doc["result"].get("data")


def rest(
    base: str,
    method: str,
    path: str,
    token: str | None,
    body: Any = None,
    raw: bytes | None = None,
) -> tuple[int, Any]:
    status, _, response = http(method, base + path, token=token, json_body=body, raw=raw)
    return status, parse_json(response)


def mcp_rpc(base: str, token: str, method: str, params: Any, rpc_id: int) -> tuple[int, Any]:
    message: dict[str, Any] = {"jsonrpc": "2.0", "id": rpc_id, "method": method}
    if params is not None:
        message["params"] = params
    status, headers, body = http(
        "POST", f"{base}/api/mcp", token=token, json_body=message, accept=MCP_ACCEPT
    )
    ctype = (headers.get("content-type") or "") if headers else ""
    if "text/event-stream" in ctype:
        # Not used by the fork (enableJsonResponse), kept for other servers.
        for line in body.decode().splitlines():
            if line.startswith("data:"):
                event = json.loads(line[5:])
                if event.get("id") == rpc_id:
                    return status, event
        raise HarnessError(f"no SSE response for {method}")
    return status, parse_json(body)


def short(value: Any, limit: int = 400) -> str:
    text = value if isinstance(value, str) else json.dumps(value, ensure_ascii=False)
    return text if len(text) <= limit else text[:limit] + "…"


# --------------------------------------------------------------------------
# Provisioning: register the cast, its agents, spaces and memberships


def provision(base: str, cast: dict[str, Any]) -> dict[str, Any]:
    users: dict[str, dict[str, Any]] = {}
    for user in cast["users"]:
        reg = trpc(base, "register", {"email": user["email"], "password": user["password"]})
        entry: dict[str, Any] = {
            "email": user["email"],
            "password": user["password"],
            "id": reg["userId"],
            "token": reg["token"],
            "name": user["name"],
            "color": user["color"],
        }
        if user.get("agent"):
            agent = trpc(base, "createAgent", {"name": user["agent"]}, entry["token"])
            entry["agent"] = {"id": agent["id"], "name": agent["name"], "token": agent["token"]}
        users[user["key"]] = entry

    retired = []
    for spec in cast.get("retired_agents", []):
        owner = users[spec["user"]]
        agent = trpc(base, "createAgent", {"name": spec["name"]}, owner["token"])
        trpc(base, "deleteAgent", {"agentId": agent["id"]}, owner["token"])
        retired.append({"user": spec["user"], "id": agent["id"], "name": spec["name"]})

    spaces: dict[str, dict[str, Any]] = {}
    for spec in cast["spaces"]:
        owner = users[spec["owner"]]
        status, doc = rest(base, "POST", "/api/v1/spaces", owner["token"], {"name": spec["name"]})
        if status != 201:
            raise HarnessError(f"create space {spec['name']} failed ({status}): {short(doc)}")
        space_id = doc["space"]["id"]
        members = {spec["owner"]: "owner"}
        for member in spec.get("members", []):
            invite = trpc(
                base,
                "sharing.invite",
                {
                    "spaceId": space_id,
                    "email": users[member["user"]]["email"],
                    "role": member["role"],
                },
                owner["token"],
            )
            trpc(
                base,
                "sharing.acceptInvite",
                {"token": invite["token"]},
                users[member["user"]]["token"],
            )
            members[member["user"]] = member["role"]
        for pending in spec.get("pending_invites", []):
            trpc(
                base,
                "sharing.invite",
                {"spaceId": space_id, "email": pending["email"], "role": pending["role"]},
                owner["token"],
            )
        spaces[spec["key"]] = {
            "id": space_id,
            "name": spec["name"],
            "owner": spec["owner"],
            "members": members,
            "pending_invites": [p["email"] for p in spec.get("pending_invites", [])],
        }

    # Names and colours reach each space's member_profiles; one space call per
    # member records the profile even where the profile update did not.
    for entry in users.values():
        trpc(
            base, "updateProfile", {"name": entry["name"], "color": entry["color"]}, entry["token"]
        )
    for space in spaces.values():
        for key in space["members"]:
            status, doc = rest(
                base, "GET", f"/api/v1/spaces/{space['id']}/projects", users[key]["token"]
            )
            if status != 200:
                raise HarnessError(f"space read as {key} failed ({status}): {short(doc)}")

    return {"users": users, "retired_agents": retired, "spaces": spaces}


def identities(state: dict[str, Any]) -> dict[str, Any]:
    """The provisioned cast without passwords or tokens."""
    return {
        "users": {
            key: {
                "id": user["id"],
                "email": user["email"],
                "name": user["name"],
                "color": user["color"],
                **(
                    {"agent": {"id": user["agent"]["id"], "name": user["agent"]["name"]}}
                    if "agent" in user
                    else {}
                ),
            }
            for key, user in state["users"].items()
        },
        "retired_agents": state["retired_agents"],
        "spaces": state["spaces"],
    }


# --------------------------------------------------------------------------
# Op scripts


def today_utc() -> dt.date:
    return dt.datetime.now(dt.UTC).date()


def identity_vars(state: dict[str, Any]) -> dict[str, Any]:
    out: dict[str, Any] = {}
    for key, user in state["users"].items():
        out[f"user.{key}"] = user["id"]
        out[f"email.{key}"] = user["email"]
        if "agent" in user:
            out[f"agent.{key}"] = user["agent"]["id"]
    for key, space in state["spaces"].items():
        out[f"space.{key}"] = space["id"]
    for agent in state["retired_agents"]:
        out[f"retired.{agent['user']}"] = agent["id"]
    return out


def date_expr(name: str, today: dt.date) -> Any:
    match = DATE_EXPR_RE.match(name)
    if not match:
        return None
    offset = int(match.group(3) or 0) * (-1 if match.group(2) == "-" else 1)
    day = today + dt.timedelta(days=offset)
    if match.group(1):
        midnight = dt.datetime(day.year, day.month, day.day, tzinfo=dt.UTC)
        return int(midnight.timestamp() * 1000)
    return day.isoformat()


def substitute(value: Any, lookup: Any) -> Any:
    if isinstance(value, str):
        whole = PLACEHOLDER_RE.fullmatch(value)
        if whole:
            return lookup(whole.group(1))
        return PLACEHOLDER_RE.sub(lambda m: str(lookup(m.group(1))), value)
    if isinstance(value, list):
        return [substitute(item, lookup) for item in value]
    if isinstance(value, dict):
        return {key: substitute(item, lookup) for key, item in value.items()}
    return value


def capture_from_text(text: str, spec: Any) -> str:
    if isinstance(spec, str):
        spec = {"title": spec}
    lines = text.splitlines()
    start = 0
    if "after" in spec:
        start = next((i for i, line in enumerate(lines) if spec["after"] in line), None)
        if start is None:
            raise HarnessError(f"capture: no line contains {spec['after']!r}")
    pattern = re.compile(r"(?:^|\s)" + re.escape(spec["title"]) + r" \(([0-9a-f-]{36})\)")
    hits = [m.group(1) for line in lines[start:] for m in [pattern.search(line)] if m]
    nth = spec.get("nth", 1)
    if len(hits) < nth:
        raise HarnessError(f"capture: no line #{nth} titled {spec['title']!r}")
    return hits[nth - 1]


def capture_from_json(doc: Any, path: str) -> Any:
    """Dotted path; a segment `list[key=value]` picks the first match."""
    current = doc
    for segment in path.split("."):
        match = re.fullmatch(r"([^\[]*)\[([^=\]]+)=([^\]]*)\]", segment)
        if match:
            name, key, wanted = match.groups()
            items = current.get(name) if name else current
            current = next(
                (item for item in items or [] if str(item.get(key)).lower() == wanted.lower()),
                None,
            )
        elif isinstance(current, list):
            current = current[int(segment)]
        elif isinstance(current, dict):
            current = current.get(segment)
        else:
            current = None
        if current is None:
            raise HarnessError(f"capture: {path!r} not found")
    return current


def step_kind(step: dict[str, Any]) -> str:
    kinds = [kind for kind in STEP_KINDS if kind in step]
    if len(kinds) != 1:
        raise HarnessError(f"a step needs exactly one of {STEP_KINDS}: {short(step)}")
    return kinds[0]


class Runner:
    def __init__(self, state: dict[str, Any]):
        self.state = state
        self.base = state["base_url"]
        self.today = today_utc()
        self.vars: dict[str, Any] = identity_vars(state)
        self.rpc_id = 0

    def lookup(self, name: str) -> Any:
        if name in self.vars:
            return self.vars[name]
        value = date_expr(name, self.today)
        if value is None:
            raise HarnessError(f"unknown placeholder ${{{name}}}")
        return value

    def token(self, who: str, kind: str) -> str:
        user = self.state["users"].get(who)
        if user is None:
            raise HarnessError(f"unknown identity {who!r}")
        if kind in ("mcp", "rpc"):
            if "agent" not in user:
                raise HarnessError(f"{who} has no agent for MCP")
            return user["agent"]["token"]
        return user["token"]

    def run(self, script: dict[str, Any]) -> tuple[list[dict[str, Any]], str | None]:
        steps: list[dict[str, Any]] = []
        for n, raw_step in enumerate(script["steps"], start=1):
            try:
                steps.append(self.run_step(n, raw_step))
            except HarnessError as error:
                return steps, f"step {n}: {error}"
        return steps, None

    def run_step(self, n: int, step: dict[str, Any]) -> dict[str, Any]:
        kind = step_kind(step)
        who = step.get("as", "owner")
        record: dict[str, Any] = {"n": n, "kind": kind}
        if "why" in step:
            record["why"] = step["why"]
        if kind == "sleep":
            time.sleep(float(step["sleep"]))
            record["seconds"] = step["sleep"]
            return record
        if kind == "restart":
            # Each space's next call runs recurring generation (see run_container).
            docker("restart", "-t", "30", self.state["container"])
            wait_healthy(self.state["container"], self.base)
            return record
        record["as"] = who
        token = self.token(who, kind)

        if kind == "mcp":
            args = substitute(step.get("args", {}), self.lookup)
            self.rpc_id += 1
            status, doc = mcp_rpc(
                self.base,
                token,
                "tools/call",
                {"name": step["mcp"], "arguments": args},
                self.rpc_id,
            )
            result = (doc or {}).get("result") or {}
            is_error = status != 200 or "error" in (doc or {}) or bool(result.get("isError"))
            text = "\n".join(
                c.get("text", "") for c in result.get("content", []) if c.get("type") == "text"
            )
            if "error" in (doc or {}):
                text = json.dumps(doc["error"], ensure_ascii=False)
            record.update(tool=step["mcp"], args=args, status=status, is_error=is_error, text=text)
            self.check(step, record, is_error, text)
            for name, spec in step.get("capture", {}).items():
                self.vars[name] = capture_from_text(text, spec)
        elif kind == "rpc":
            params = substitute(step.get("params"), self.lookup)
            self.rpc_id += 1
            status, doc = mcp_rpc(self.base, token, step["rpc"], params, self.rpc_id)
            is_error = status != 200 or "error" in (doc or {})
            record.update(
                method=step["rpc"], params=params, status=status, is_error=is_error, response=doc
            )
            self.check(step, record, is_error, json.dumps(doc))
        elif kind == "rest":
            method, path = step["rest"].split(" ", 1)
            path = substitute(path, self.lookup)
            body = substitute(step.get("body"), self.lookup)
            raw = step.get("raw")
            status, doc = rest(
                self.base, method, path, token, body, raw.encode() if raw is not None else None
            )
            record.update(method=method, path=path, status=status, response=doc)
            if body is not None:
                record["body"] = body
            if raw is not None:
                record["raw"] = raw
            expected = step.get("expect_status")
            ok = status == expected if expected is not None else 200 <= status < 300
            if not ok:
                raise HarnessError(
                    f"REST {method} {path}: status {status}, expected {expected or '2xx'}: {short(doc)}"
                )
            for name, path_spec in step.get("capture", {}).items():
                self.vars[name] = capture_from_json(doc, path_spec)
        elif kind == "trpc":
            payload = substitute(step.get("input"), self.lookup)
            data = trpc(self.base, step["trpc"], payload, token)
            record.update(procedure=step["trpc"], input=payload, response=data)
            for name, path_spec in step.get("capture", {}).items():
                self.vars[name] = capture_from_json(data, path_spec)
        return record

    @staticmethod
    def check(step: dict[str, Any], record: dict[str, Any], is_error: bool, text: str) -> None:
        expect = step.get("expect", "ok")
        if (expect == "error") != is_error:
            what = record.get("tool") or record.get("method")
            raise HarnessError(
                f"{what}: expected {expect}, got {'error' if is_error else 'ok'}: {short(text)}"
            )
        for needle in step.get("expect_text", []):
            if needle not in text:
                raise HarnessError(f"expected text {needle!r} missing from: {short(text, 800)}")


# --------------------------------------------------------------------------
# Normalisation: IDs become names, dates become offsets from the run's today


class Normaliser:
    def __init__(self, names: dict[str, str], today: dt.date):
        self.names = dict(names)
        self.today = today
        self.counter = 0

    def uuid(self, value: str) -> str:
        if value not in self.names:
            self.counter += 1
            self.names[value] = f"<id:{self.counter}>"
        return self.names[value]

    def relative(self, day: dt.date) -> str:
        delta = (day - self.today).days
        return "<today>" if delta == 0 else f"<today{delta:+d}>"

    def text(self, value: str) -> str:
        value = UUID_RE.sub(lambda m: self.uuid(m.group(0)), value)
        value = ISO_DATETIME_RE.sub("<datetime>", value)
        value = UTC_MINUTE_RE.sub("<datetime>", value)

        def date(match: re.Match[str]) -> str:
            try:
                day = dt.date(int(match.group(1)), int(match.group(2)), int(match.group(3)))
            except ValueError:
                return match.group(0)
            if not 1900 <= day.year <= 2199:
                return match.group(0)
            return self.relative(day) + (" <weekday>" if match.group("wd") else "")

        return DATE_RE.sub(date, value)

    def json(self, value: Any, key: str = "") -> Any:
        if isinstance(value, str):
            return self.text(value)
        if isinstance(value, bool) or value is None:
            return value
        if isinstance(value, int) and EPOCH_MS_MIN <= value <= EPOCH_MS_MAX:
            moment = dt.datetime.fromtimestamp(value / 1000, dt.UTC)
            if moment.time() == dt.time(0):
                return f"<ms:{self.relative(moment.date())[1:-1]}>"
            return "<epoch-ms>"
        if isinstance(value, list):
            return [self.json(item) for item in value]
        if isinstance(value, dict):
            return {k: self.json(v, k) for k, v in value.items()}
        return value


def normalise_steps(
    steps: list[dict[str, Any]], names: dict[str, str], today: dt.date
) -> list[Any]:
    norm = Normaliser(names, today)
    out = []
    for step in steps:
        if step["kind"] == "mcp":
            out.append({"is_error": step["is_error"], "text": norm.text(step["text"])})
        elif step["kind"] in ("rest", "rpc", "trpc"):
            out.append({"status": step.get("status"), "response": norm.json(step.get("response"))})
        else:
            out.append(None)
    return out


def names_from_vars(variables: dict[str, Any]) -> dict[str, str]:
    names: dict[str, str] = {}
    for name, value in variables.items():
        if isinstance(value, str) and UUID_RE.fullmatch(value) and value not in names:
            names[value] = f"<{name}>"
    return names


# --------------------------------------------------------------------------
# Dump: stop the server so every file is closed, copy with SQLite's backup API


def describe_db(path: Path) -> dict[str, int]:
    conn = sqlite3.connect(f"file:{path}?mode=ro", uri=True)
    try:
        tables = [
            row[0]
            for row in conn.execute(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name"
            )
        ]
        return {t: conn.execute(f'SELECT count(*) FROM "{t}"').fetchone()[0] for t in tables}
    finally:
        conn.close()


def copy_db(src: Path, dst: Path) -> None:
    source = sqlite3.connect(src)
    target = sqlite3.connect(dst)
    try:
        source.backup(target)
        # No WAL, and small pages: each of the ~40 mostly empty tables and
        # their indexes would otherwise take whole 4 KiB pages.
        target.execute("PRAGMA journal_mode=DELETE")
        target.execute("PRAGMA page_size=1024")
        target.execute("VACUUM")
    finally:
        target.close()
        source.close()


def dump(paths: Paths, out: Path, leave_stopped: bool = False) -> dict[str, Any]:
    state = paths.load()
    status = container_status(paths.container)
    if status == "running":
        docker("stop", "-t", "30", paths.container)
    db_dir = paths.data / "db"
    if not db_dir.is_dir():
        raise HarnessError(f"no database directory at {db_dir}")
    for leftover in ("db", "attachments"):
        shutil.rmtree(out / leftover, ignore_errors=True)
    (out / "db").mkdir(parents=True, exist_ok=True)
    files: dict[str, dict[str, int]] = {}
    for src in sorted(db_dir.glob("*.sqlite")):
        copy_db(src, out / "db" / src.name)
        files[src.name] = describe_db(out / "db" / src.name)
    attachments = []
    if (paths.data / "attachments").is_dir():
        shutil.copytree(paths.data / "attachments", out / "attachments")
        attachments = sorted(
            str(p.relative_to(out / "attachments"))
            for p in (out / "attachments").rglob("*")
            if p.is_file()
        )
    manifest = {
        "format": DUMP_FORMAT,
        "image": IMAGE,
        "dumped_at_today": today_utc().isoformat(),
        "identities": identities(state),
        "files": files,
        "attachments": attachments,
    }
    (out / "dump.json").write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n")
    if status == "running" and not leave_stopped:
        docker("start", paths.container)
        wait_healthy(paths.container, state["base_url"])
    return manifest


# --------------------------------------------------------------------------
# Commands


def cmd_up(paths: Paths, args: argparse.Namespace) -> int:
    if container_status(paths.container) is not None:
        docker("rm", "-f", paths.container)
    shutil.rmtree(paths.data, ignore_errors=True)
    (paths.data / "db").mkdir(parents=True)
    ensure_image()
    port = args.port or free_port()
    base = f"http://127.0.0.1:{port}"
    run_container(paths, port)
    wait_healthy(paths.container, base)
    cast = json.loads(Path(args.cast).read_text())
    state = provision(base, cast)
    state.update(
        instance=paths.instance,
        container=paths.container,
        image=IMAGE,
        base_url=base,
        data_dir=str(paths.data),
        started_at=dt.datetime.now(dt.UTC).isoformat(timespec="seconds"),
    )
    paths.state_file.write_text(json.dumps(state, indent=2) + "\n")
    paths.state_file.chmod(0o600)
    print(
        f"old-ido: up at {base} ({paths.container}); "
        f"{len(state['users'])} users, {len(state['spaces'])} spaces, state {paths.state_file}"
    )
    return 0


def cmd_down(paths: Paths, _args: argparse.Namespace) -> int:
    if container_status(paths.container) is None:
        print(f"old-ido: {paths.container} is not running")
        return 0
    docker("rm", "-f", paths.container)
    print(f"old-ido: removed {paths.container} (data kept in {paths.data} until the next up)")
    return 0


def cmd_status(paths: Paths, _args: argparse.Namespace) -> int:
    status = container_status(paths.container)
    report: dict[str, Any] = {
        "instance": paths.instance,
        "container": paths.container,
        "status": status,
    }
    if paths.state_file.exists():
        state = paths.load()
        report["base_url"] = state["base_url"]
        report["data_dir"] = state["data_dir"]
        report["identities"] = identities(state)
        if status == "running":
            try:
                code, _, body = http("GET", f"{state['base_url']}/api/health", timeout=2)
                report["health"] = parse_json(body) if code == 200 else code
            except OSError as error:
                report["health"] = str(error)
    print(json.dumps(report, indent=2))
    return 0 if status == "running" else 1


def cmd_logs(paths: Paths, _args: argparse.Namespace) -> int:
    result = docker("logs", paths.container, check=False)
    sys.stdout.write(result.stdout + result.stderr)
    return result.returncode


def tools_list(state: dict[str, Any]) -> dict[str, Any]:
    token = state["users"]["owner"]["agent"]["token"]
    status, init = mcp_rpc(
        state["base_url"],
        token,
        "initialize",
        {
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "iwilldo-old-ido", "version": "0"},
        },
        1,
    )
    if status != 200 or "result" not in init:
        raise HarnessError(f"initialize failed ({status}): {short(init)}")
    status, listed = mcp_rpc(state["base_url"], token, "tools/list", {}, 2)
    if status != 200 or "result" not in listed:
        raise HarnessError(f"tools/list failed ({status}): {short(listed)}")
    return {
        "format": TOOLS_FORMAT,
        "image": IMAGE,
        "initialize": init["result"],
        "tools": listed["result"]["tools"],
    }


def cmd_tools_list(paths: Paths, args: argparse.Namespace) -> int:
    doc = tools_list(paths.load())
    write_json(args.out, doc)
    print(f"old-ido: tools/list: {len(doc['tools'])} tools", file=sys.stderr)
    return 0


def cmd_call(paths: Paths, args: argparse.Namespace) -> int:
    state = paths.load()
    runner = Runner(state)
    step = {
        "mcp": args.tool,
        "args": json.loads(args.arguments or "{}"),
        "as": args.as_,
        "expect": "any",
    }
    step_args = substitute(step["args"], runner.lookup)
    status, doc = mcp_rpc(
        state["base_url"],
        runner.token(args.as_, "mcp"),
        "tools/call",
        {"name": args.tool, "arguments": step_args},
        1,
    )
    result = (doc or {}).get("result") or {}
    for content in result.get("content", []):
        print(content.get("text", ""))
    if "error" in (doc or {}):
        print(json.dumps(doc["error"], indent=2))
    return 1 if status != 200 or result.get("isError") or "error" in (doc or {}) else 0


def cmd_rest(paths: Paths, args: argparse.Namespace) -> int:
    state = paths.load()
    runner = Runner(state)
    body = substitute(json.loads(args.body), runner.lookup) if args.body else None
    status, doc = rest(
        state["base_url"],
        args.method.upper(),
        substitute(args.path, runner.lookup),
        runner.token(args.as_, "rest"),
        body,
    )
    print(status)
    print(json.dumps(doc, indent=2, ensure_ascii=False))
    return 0 if 200 <= status < 300 else 1


def run_script(state: dict[str, Any], script_path: Path) -> tuple[dict[str, Any], str | None]:
    script = json.loads(script_path.read_text())
    problems = validate_script(script, set(identity_keys(state)))
    if problems:
        raise HarnessError("invalid script:\n  " + "\n  ".join(problems))
    runner = Runner(state)
    steps, failure = runner.run(script)
    names = names_from_vars(runner.vars)
    counts = {kind: sum(1 for s in steps if s["kind"] == kind) for kind in STEP_KINDS}
    transcript = {
        "format": TRANSCRIPT_FORMAT,
        "script": script_path.stem,
        "description": script.get("description", ""),
        "image": IMAGE,
        "today": runner.today.isoformat(),
        "identities": identities(state),
        "vars": {k: v for k, v in runner.vars.items() if isinstance(v, (str, int))},
        "summary": {
            "steps": len(steps),
            "mcp_calls": counts["mcp"],
            "rest_calls": counts["rest"],
            "trpc_calls": counts["trpc"],
            "rpc_calls": counts["rpc"],
            "expected_errors": sum(
                1 for s in steps if s.get("is_error") or s.get("status", 200) >= 400
            ),
            "complete": failure is None,
        },
        "steps": steps,
    }
    normalised = normalise_steps(steps, names, runner.today)
    for step, norm in zip(steps, normalised):
        if norm is not None:
            step["normalized"] = norm["text"] if step["kind"] == "mcp" else norm["response"]
    return transcript, failure


def identity_keys(state: dict[str, Any]) -> list[str]:
    return list(identity_vars(state))


def cmd_mcp(paths: Paths, args: argparse.Namespace) -> int:
    state = paths.load()
    script_path = Path(args.script)
    transcript, failure = run_script(state, script_path)
    out = args.out or str(paths.root / "transcripts" / f"{script_path.stem}.json")
    write_json(out, transcript)
    print_transcript_summary(transcript, out)
    if failure:
        log(f"FAILED at {failure}")
        return 1
    return 0


def print_transcript_summary(transcript: dict[str, Any], out: str) -> None:
    summary = transcript["summary"]
    print(
        f"old-ido: {transcript['script']}: {summary['steps']} steps "
        f"({summary['mcp_calls']} MCP, {summary['rest_calls']} REST, {summary['trpc_calls']} tRPC, "
        f"{summary['expected_errors']} expected errors) → {out}",
        file=sys.stderr,
    )


def cmd_dump(paths: Paths, args: argparse.Namespace) -> int:
    manifest = dump(paths, Path(args.dir), args.leave_stopped)
    print_dump_summary(manifest, args.dir)
    return 0


def print_dump_summary(manifest: dict[str, Any], where: str) -> None:
    total = sum(sum(tables.values()) for tables in manifest["files"].values())
    print(
        f"old-ido: dumped {len(manifest['files'])} SQLite files ({total} rows) "
        f"and {len(manifest['attachments'])} attachment files to {where}",
        file=sys.stderr,
    )
    for name, tables in manifest["files"].items():
        nonempty = ", ".join(f"{t}={n}" for t, n in tables.items() if n)
        print(f"  {name}: {nonempty}", file=sys.stderr)


def cmd_fixture(paths: Paths, args: argparse.Namespace) -> int:
    out = Path(args.dir)
    out.mkdir(parents=True, exist_ok=True)
    cmd_up(paths, args)
    try:
        state = paths.load()
        write_json(str(out / "tools-list.json"), tools_list(state))
        transcript, failure = run_script(state, Path(args.script))
        write_json(str(out / "mcp.json"), transcript)
        print_transcript_summary(transcript, str(out / "mcp.json"))
        if failure:
            log(f"FAILED at {failure}")
            return 1
        manifest = dump(paths, out, leave_stopped=True)
        print_dump_summary(manifest, str(out))
    finally:
        cmd_down(paths, args)
    return 0


def cmd_compare(_paths: Paths | None, args: argparse.Namespace) -> int:
    expected = json.loads(Path(args.expected).read_text())
    actual = json.loads(Path(args.actual).read_text())
    if expected.get("format") == TOOLS_FORMAT or actual.get("format") == TOOLS_FORMAT:
        return compare_tools(expected, actual)

    def normalised(doc: dict[str, Any]) -> list[Any]:
        today = dt.date.fromisoformat(doc["today"])
        return normalise_steps(doc["steps"], names_from_vars(doc["vars"]), today)

    left, right = normalised(expected), normalised(actual)
    differences = 0
    if len(left) != len(right):
        print(f"step count differs: {len(left)} expected, {len(right)} actual")
        differences += 1
    for n, (a, b, step) in enumerate(zip(left, right, actual["steps"]), start=1):
        if a == b:
            continue
        differences += 1
        label = (
            step.get("tool")
            or f"{step.get('method', '')} {step.get('path', step.get('procedure', ''))}"
        )
        print(f"--- step {n}: {label}")
        a_text = (
            a["text"]
            if isinstance(a, dict) and "text" in a
            else json.dumps(a, indent=2, ensure_ascii=False)
        )
        b_text = (
            b["text"]
            if isinstance(b, dict) and "text" in b
            else json.dumps(b, indent=2, ensure_ascii=False)
        )
        for line in difflib.unified_diff(
            a_text.splitlines(), b_text.splitlines(), "expected", "actual", lineterm="", n=2
        ):
            print(line)
    compared = min(len(left), len(right))
    if differences:
        print(f"old-ido compare: {differences} of {compared} steps differ")
        return 1
    print(f"old-ido compare: {compared} steps identical after normalisation")
    return 0


def compare_tools(expected: dict[str, Any], actual: dict[str, Any]) -> int:
    a = json.dumps({k: expected[k] for k in ("initialize", "tools")}, indent=2, sort_keys=True)
    b = json.dumps({k: actual[k] for k in ("initialize", "tools")}, indent=2, sort_keys=True)
    if a == b:
        print(f"old-ido compare: tools/list identical ({len(actual['tools'])} tools)")
        return 0
    for line in difflib.unified_diff(
        a.splitlines(), b.splitlines(), "expected", "actual", lineterm=""
    ):
        print(line)
    return 1


# --------------------------------------------------------------------------
# Static validation of op scripts (T1)


def validate_script(script: Any, known: set[str]) -> list[str]:
    problems: list[str] = []
    if not isinstance(script, dict) or not isinstance(script.get("steps"), list):
        return ["a script is an object with a `steps` list"]
    defined = set(known)
    users = {name.split(".", 1)[1] for name in known if name.startswith("user.")}
    agents = {name.split(".", 1)[1] for name in known if name.startswith("agent.")}
    for n, step in enumerate(script["steps"], start=1):
        where = f"step {n}"
        if not isinstance(step, dict):
            problems.append(f"{where}: not an object")
            continue
        try:
            kind = step_kind(step)
        except HarnessError as error:
            problems.append(f"{where}: {error}")
            continue
        allowed = {
            "mcp": {"mcp", "args", "as", "capture", "expect", "expect_text", "why"},
            "rest": {"rest", "body", "raw", "as", "capture", "expect_status", "why"},
            "trpc": {"trpc", "input", "as", "capture", "why"},
            "rpc": {"rpc", "params", "as", "expect", "why"},
            "sleep": {"sleep", "why"},
            "restart": {"restart", "why"},
        }[kind]
        for key in set(step) - allowed:
            problems.append(f"{where}: unknown key {key!r} for a {kind} step")
        who = step.get("as", "owner")
        if kind in ("mcp", "rpc") and who not in agents:
            problems.append(f"{where}: {who!r} has no agent")
        elif kind in ("rest", "trpc") and who not in users:
            problems.append(f"{where}: unknown identity {who!r}")
        if kind == "mcp" and step["mcp"] not in FORK_TOOLS:
            problems.append(f"{where}: {step['mcp']!r} is not one of the fork's tools")
        if kind == "rest" and not re.fullmatch(
            r"(GET|POST|PUT|PATCH|DELETE) /api/\S+", step["rest"]
        ):
            problems.append(f"{where}: rest is `METHOD /api/...`, got {step['rest']!r}")
        if step.get("expect", "ok") not in ("ok", "error"):
            problems.append(f"{where}: expect is ok or error")
        if not isinstance(step.get("expect_text", []), list):
            problems.append(f"{where}: expect_text is a list")
        if kind == "restart" and step["restart"] is not True:
            problems.append(f"{where}: restart is `true`")
        if kind == "sleep" and not (
            isinstance(step["sleep"], (int, float)) and 0 < step["sleep"] <= 10
        ):
            problems.append(f"{where}: sleep is 0..10 seconds")
        for name in placeholders(step):
            if name not in defined and date_expr(name, dt.date(2000, 1, 1)) is None:
                problems.append(f"{where}: ${{{name}}} is not defined by then")
        for name, spec in step.get("capture", {}).items():
            if kind == "mcp" and not (
                isinstance(spec, str) or (isinstance(spec, dict) and "title" in spec)
            ):
                problems.append(f"{where}: capture {name!r} needs a title")
            if kind in ("rest", "trpc") and not isinstance(spec, str):
                problems.append(f"{where}: capture {name!r} is a dotted JSON path")
            defined.add(name)
    return problems


def placeholders(value: Any) -> list[str]:
    if isinstance(value, str):
        return PLACEHOLDER_RE.findall(value)
    if isinstance(value, list):
        return [p for item in value for p in placeholders(item)]
    if isinstance(value, dict):
        return [p for key, item in value.items() if key != "capture" for p in placeholders(item)]
    return []


def cast_identity_keys(cast: dict[str, Any]) -> set[str]:
    keys: set[str] = set()
    for user in cast["users"]:
        keys |= {f"user.{user['key']}", f"email.{user['key']}"}
        if user.get("agent"):
            keys.add(f"agent.{user['key']}")
    for space in cast["spaces"]:
        keys.add(f"space.{space['key']}")
    for agent in cast.get("retired_agents", []):
        keys.add(f"retired.{agent['user']}")
    return keys


def cmd_validate(_paths: Paths | None, args: argparse.Namespace) -> int:
    known = cast_identity_keys(json.loads(Path(args.cast).read_text()))
    failed = 0
    for path in args.scripts:
        problems = validate_script(json.loads(Path(path).read_text()), known)
        steps = len(json.loads(Path(path).read_text()).get("steps", []))
        if problems:
            failed += 1
            print(f"{path}: {len(problems)} problems")
            for problem in problems:
                print(f"  {problem}")
        else:
            print(f"{path}: ok ({steps} steps)")
    return 1 if failed else 0


def cmd_selftest(_paths: Paths | None, _args: argparse.Namespace) -> int:
    """Offline checks of the pieces scripts and T4 rely on (run in T1)."""
    today = dt.date(2026, 12, 20)
    a, b = "01a29489-99ee-79e2-b9d4-b18b205aeef4", "06cc68ce-b48d-5415-a3d3-e14fa34e91ec"
    norm = Normaliser({a: "<milk>"}, today)
    got = norm.text(
        f"- [ ] Buy milk ({a}) · 2026-12-21 09:30 · in {b}\n## 2026-12-19 Sat · free\n2026-12-20 17:32 UTC"
    )
    want = "- [ ] Buy milk (<milk>) · <today+1> 09:30 · in <id:1>\n## <today-1> <weekday> · free\n<datetime>"
    checks = [
        (got == want, f"normalise text: {got!r}"),
        (
            norm.json({"createdAt": 1797724800000, "x": 1797788562326, "n": 5})
            == {"createdAt": "<ms:today>", "x": "<epoch-ms>", "n": 5},
            "normalise epoch ms",
        ),
        (date_expr("today-2", today) == "2026-12-18", "date expression"),
        (date_expr("ms:today+1", today) == 1797811200000, "ms date expression"),
        (
            substitute(
                {"d": "${today}", "s": "on ${today+1}", "n": "${ms:today}"},
                lambda n: date_expr(n, today),
            )
            == {"d": "2026-12-20", "s": "on 2026-12-21", "n": 1797724800000},
            "substitute",
        ),
        (
            capture_from_text(
                f"- Inbox ({b}) [inbox]\n  - section: Inbox ({a})", {"title": "Inbox", "nth": 2}
            )
            == a,
            "capture nth",
        ),
        (
            capture_from_text(f"# Homework ({b})\n## Work ({a})", "Work") == a,
            "capture word boundary",
        ),
        (
            capture_from_json(
                {"projects": [{"isInbox": False, "id": "x"}, {"isInbox": True, "id": "y"}]},
                "projects[isInbox=true].id",
            )
            == "y",
            "capture json filter",
        ),
        (
            validate_script(
                {"steps": [{"mcp": "nope"}, {"mcp": "list_projects", "args": {"q": "${later}"}}]},
                {"user.owner", "agent.owner"},
            )
            == [
                "step 1: 'nope' is not one of the fork's tools",
                "step 2: ${later} is not defined by then",
            ],
            "validate",
        ),
    ]
    failed = [message for ok, message in checks if not ok]
    for message in failed:
        print(f"selftest FAILED: {message}")
    print(f"old-ido selftest: {len(checks) - len(failed)}/{len(checks)} passed")
    return 1 if failed else 0


def write_json(path: str | None, doc: Any) -> None:
    text = json.dumps(doc, indent=2, ensure_ascii=False) + "\n"
    if path in (None, "-"):
        sys.stdout.write(text)
        return
    Path(path).parent.mkdir(parents=True, exist_ok=True)
    Path(path).write_text(text)


# --------------------------------------------------------------------------


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(prog="old-ido", description=__doc__.split("\n\n")[0])
    parser.add_argument("--instance", help="container/state name (default: per worktree)")
    parser.add_argument(
        "--state-dir", help="state directory (default: ~/.cache/iwilldo/old-ido/<instance>)"
    )
    sub = parser.add_subparsers(dest="command", required=True)

    up = sub.add_parser("up", help="start a fresh container and provision the cast")
    up.add_argument("--port", type=int, help="host port on 127.0.0.1 (default: a free one)")
    up.add_argument("--cast", default=str(DEFAULT_CAST))
    sub.add_parser("down", help="remove the container")
    sub.add_parser("status", help="container state, URL and identities")
    sub.add_parser("logs", help="the container's log")

    tl = sub.add_parser("tools-list", help="initialize + tools/list as JSON")
    tl.add_argument("--out", help="file to write (default: stdout)")

    call = sub.add_parser("call", help="one MCP tool call")
    call.add_argument("tool")
    call.add_argument("arguments", nargs="?", help="JSON arguments; ${...} placeholders allowed")
    call.add_argument("--as", dest="as_", default="owner")

    rst = sub.add_parser("rest", help="one REST call")
    rst.add_argument("method")
    rst.add_argument("path")
    rst.add_argument("body", nargs="?")
    rst.add_argument("--as", dest="as_", default="owner")

    mcp = sub.add_parser("mcp", help="run an op script and write its transcript")
    mcp.add_argument("script")
    mcp.add_argument("--out", help="transcript file (default: <state>/transcripts/<script>.json)")

    dmp = sub.add_parser("dump", help="copy the SQLite files and attachments consistently")
    dmp.add_argument("dir")
    dmp.add_argument(
        "--leave-stopped", action="store_true", help="don't restart the server afterwards"
    )

    fix = sub.add_parser("fixture", help="up, tools-list, mcp, dump and down, into DIR")
    fix.add_argument("script")
    fix.add_argument("dir")
    fix.add_argument("--port", type=int)
    fix.add_argument("--cast", default=str(DEFAULT_CAST))

    cmp_ = sub.add_parser(
        "compare", help="diff two transcripts (or tools lists) after normalisation"
    )
    cmp_.add_argument("expected")
    cmp_.add_argument("actual")

    val = sub.add_parser("validate", help="static check of op scripts")
    val.add_argument("scripts", nargs="+")
    val.add_argument("--cast", default=str(DEFAULT_CAST))
    sub.add_parser("selftest", help="offline checks of the normaliser, captures and validation")

    args = parser.parse_args(argv)
    commands = {
        "up": cmd_up,
        "down": cmd_down,
        "status": cmd_status,
        "logs": cmd_logs,
        "tools-list": cmd_tools_list,
        "call": cmd_call,
        "rest": cmd_rest,
        "mcp": cmd_mcp,
        "dump": cmd_dump,
        "fixture": cmd_fixture,
        "compare": cmd_compare,
        "validate": cmd_validate,
        "selftest": cmd_selftest,
    }
    try:
        offline = ("compare", "validate", "selftest")
        paths = None if args.command in offline else Paths(args.instance, args.state_dir)
        return commands[args.command](paths, args)
    except HarnessError as error:
        log(f"error: {error}")
        return 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
