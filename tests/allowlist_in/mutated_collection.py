import json
import urllib.request
from pathlib import Path

ALLOWED = ("model.bin",)


def grow(extra: str) -> None:
    global ALLOWED
    ALLOWED = ALLOWED + (extra,)


def download(repo_url: str, snapshot: Path) -> None:
    with urllib.request.urlopen(repo_url) as resp:
        payload = json.loads(resp.read().decode("utf-8"))
    for item in payload.get("Files", []):
        name = item["Name"]
        if name not in ALLOWED:
            raise ValueError(name)
        (snapshot / name).unlink(missing_ok=True)
