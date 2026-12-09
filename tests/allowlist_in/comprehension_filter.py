import json
import urllib.request
from pathlib import Path

REQUIRED_FILES = ("model.bin", "config.json")


def download(repo_url: str, snapshot: Path) -> None:
    with urllib.request.urlopen(repo_url) as resp:
        payload = json.loads(resp.read().decode("utf-8"))
    wanted = [
        item
        for item in payload.get("Files", [])
        if isinstance(item, dict) and item.get("Name") in REQUIRED_FILES
    ]
    for item in wanted:
        name = item["Name"]
        part = snapshot / f"{name}.part"
        part.unlink(missing_ok=True)
