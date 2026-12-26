#!/usr/bin/env python3
"""Repository labels: syncs the label list and labels issues and PRs.

Reads `.github/labels.json` and talks to the GitHub REST API using only the
standard library. Subcommands:

  sync            creates or updates the labels (renames those in `aliases`)
  issue NUMBER    labels an issue from its title, body and form answers
  pr NUMBER       labels a PR from its title and the files it changes
  backfill        labels every open issue and PR

Environment: GITHUB_TOKEN, GITHUB_REPOSITORY and, optionally,
LABELS_CONFIG (path to the JSON) and DRY_RUN=1 (only print what it would do).
"""

from __future__ import annotations

import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

API = "https://api.github.com"
CONVENTIONAL = re.compile(r"^(?P<type>\w+)(?:\((?P<scope>[^)]*)\))?(?P<bang>!)?:\s")
DRY = os.environ.get("DRY_RUN") == "1"


def load_config() -> dict:
    path = Path(os.environ.get("LABELS_CONFIG", ".github/labels.json"))
    return json.loads(path.read_text(encoding="utf-8"))


def request(method: str, path: str, body: dict | None = None):
    url = path if path.startswith("http") else f"{API}{path}"
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method=method)
    req.add_header("Accept", "application/vnd.github+json")
    req.add_header("X-GitHub-Api-Version", "2022-11-28")
    req.add_header("Authorization", f"Bearer {os.environ['GITHUB_TOKEN']}")
    if data is not None:
        req.add_header("Content-Type", "application/json")
    with urllib.request.urlopen(req, timeout=30) as resp:
        raw = resp.read()
        nxt = None
        for part in (resp.headers.get("Link") or "").split(","):
            if 'rel="next"' in part:
                nxt = part[part.index("<") + 1 : part.index(">")]
        return (json.loads(raw) if raw else None), nxt


def paged(path: str) -> list:
    sep = "&" if "?" in path else "?"
    items, url = [], f"{path}{sep}per_page=100"
    while url:
        page, url = request("GET", url)
        items.extend(page)
    return items


def repo() -> str:
    return f"/repos/{os.environ['GITHUB_REPOSITORY']}"


def quote(name: str) -> str:
    return urllib.parse.quote(name, safe="")


# --- sync ------------------------------------------------------------------


def sync(cfg: dict) -> None:
    existing = {lab["name"]: lab for lab in paged(f"{repo()}/labels")}
    lower = {name.lower(): name for name in existing}
    for lab in cfg["labels"]:
        want = {"name": lab["name"], "color": lab["color"], "description": lab["description"]}
        current = lower.get(lab["name"].lower())
        if current is None:
            # Renaming an alias keeps the label on older issues and PRs.
            current = next((lower[a.lower()] for a in lab.get("aliases", []) if a.lower() in lower), None)
        if current is None:
            print(f"create {lab['name']}")
            if not DRY:
                request("POST", f"{repo()}/labels", want)
            continue
        old = existing[current]
        if (old["name"], old["color"], old.get("description") or "") == (want["name"], want["color"], want["description"]):
            continue
        print(f"update {current} -> {lab['name']}")
        if not DRY:
            request("PATCH", f"{repo()}/labels/{quote(current)}", {"new_name": want["name"], "color": want["color"], "description": want["description"]})
        lower.pop(current.lower(), None)
        lower[lab["name"].lower()] = lab["name"]
        existing[lab["name"]] = {**old, **want}
        # An alias that already coexists with the new label stays: deleting it
        # would also remove it from older issues and PRs.


# --- classification--------------------------------------------------------


def matches(patterns: list[str], text: str) -> bool:
    return any(re.search(p, text, re.IGNORECASE | re.MULTILINE) for p in patterns)


def from_title(cfg: dict, title: str) -> set[str]:
    m = CONVENTIONAL.match(title)
    if not m:
        return set()
    out = set()
    kind, scope = m["type"].lower(), (m["scope"] or "").lower()
    # `build(deps)`, `ci(deps)`, `build(toolchain)`: an update, not a build change.
    if scope.startswith("deps") or scope == "toolchain":
        out.add("dependencies")
    elif kind in cfg["types"]:
        out.add(cfg["types"][kind])
    if m["bang"]:
        out.add("breaking")
    return out


def form_answers(body: str) -> dict[str, str]:
    """Answers of an issue form: `### Question` followed by the value."""
    out, parts = {}, re.split(r"^###\s+(.+?)\s*$", body or "", flags=re.MULTILINE)
    for i in range(1, len(parts) - 1, 2):
        out[parts[i].strip().lower()] = parts[i + 1].strip()
    return out


def classify_issue(cfg: dict, issue: dict) -> set[str]:
    title, body = issue.get("title") or "", issue.get("body") or ""
    out = from_title(cfg, title)
    text = f"{title}\n{body}"
    for rule in cfg.get("rules", []):
        if rule.get("title") and matches(rule["title"], title):
            out.update(rule["labels"])
        if rule.get("text") and matches(rule["text"], text):
            out.update(rule["labels"])
    answers = form_answers(body)
    questions = [q.lower() for q in cfg.get("area_question", ["Area"])]
    area_answer = next((answers[q] for q in questions if q in answers), "").lower()
    picked = False
    for area in cfg.get("areas", []):
        if area_answer and any(o.lower() == area_answer for o in area.get("options", [])):
            out.add(area["label"])
            picked = True
    if not picked:
        for area in cfg.get("areas", []):
            if area.get("keywords") and matches(area["keywords"], title):
                out.add(area["label"])
    return out


def classify_pr(cfg: dict, pr: dict, files: list[str]) -> set[str]:
    out = from_title(cfg, pr.get("title") or "")
    if re.search(r"^BREAKING[ -]CHANGE:", pr.get("body") or "", re.MULTILINE):
        out.add("breaking")
    for rule in cfg.get("rules", []):
        if rule.get("paths") and any(matches(rule["paths"], f) for f in files):
            out.update(rule["labels"])
    for area in cfg.get("areas", []):
        if any(matches(area["paths"], f) for f in files):
            out.add(area["label"])
    return out


def managed(cfg: dict) -> set[str]:
    """Labels the script may remove from a PR once they no longer apply."""
    names = {a["label"] for a in cfg.get("areas", [])}
    names.update(cfg["types"].values())
    for rule in cfg.get("rules", []):
        if rule.get("paths"):
            names.update(rule["labels"])
    names.add("breaking")
    return names


def apply(number: int, want: set[str], have: set[str], removable: set[str]) -> None:
    add = sorted(want - have)
    drop = sorted((have & removable) - want)
    if add:
        print(f"#{number} + {', '.join(add)}")
        if not DRY:
            request("POST", f"{repo()}/issues/{number}/labels", {"labels": add})
    for name in drop:
        print(f"#{number} - {name}")
        if not DRY:
            request("DELETE", f"{repo()}/issues/{number}/labels/{quote(name)}")


def label_issue(cfg: dict, issue: dict, opened: bool = False) -> None:
    want = classify_issue(cfg, issue)
    owner = os.environ["GITHUB_REPOSITORY"].split("/")[0].lower()
    have = {lab["name"] for lab in issue["labels"]}
    author = (issue.get("user") or {}).get("login", "").lower()
    # Only when opened: an older issue has already been seen by the maintainer.
    if opened and author not in (owner, "github-actions[bot]"):
        want.add("triage")
    # Issues only gain labels: whatever someone added or removed by hand stays.
    apply(issue["number"], want, have, set())


def label_pr(cfg: dict, pr: dict) -> None:
    files = [f["filename"] for f in paged(f"{repo()}/pulls/{pr['number']}/files")]
    have = {lab["name"] for lab in pr["labels"]}
    apply(pr["number"], classify_pr(cfg, pr, files), have, managed(cfg))


def main() -> int:
    cfg = load_config()
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    try:
        if cmd == "sync":
            sync(cfg)
        elif cmd == "issue":
            issue, _ = request("GET", f"{repo()}/issues/{int(sys.argv[2])}")
            label_issue(cfg, issue, opened=os.environ.get("ACTION") == "opened")
        elif cmd == "pr":
            pr, _ = request("GET", f"{repo()}/pulls/{int(sys.argv[2])}")
            label_pr(cfg, pr)
        elif cmd == "backfill":
            sync(cfg)
            for item in paged(f"{repo()}/issues?state=open"):
                if "pull_request" in item:
                    pr, _ = request("GET", f"{repo()}/pulls/{item['number']}")
                    label_pr(cfg, pr)
                else:
                    label_issue(cfg, item)
        else:
            print(__doc__, file=sys.stderr)
            return 2
    except urllib.error.HTTPError as err:
        print(f"::error::GitHub API {err.code}: {err.read().decode(errors='replace')}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
