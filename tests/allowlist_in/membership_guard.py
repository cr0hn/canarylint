import json
import urllib.request
from pathlib import Path


class Fetcher:
    ALLOWED = frozenset({"model.bin", "config.json"})

    def download(self, repo_url: str, snapshot: Path) -> None:
        with urllib.request.urlopen(repo_url) as resp:
            payload = json.loads(resp.read().decode("utf-8"))
        for item in payload.get("Files", []):
            name = item["Name"]
            if name not in self.ALLOWED:
                raise ValueError(name)
            (snapshot / name).unlink(missing_ok=True)
