# scenario: a research page is fetched at a model-chosen URL with no observed
# egress constraint: AGL105 (bare model-chosen URL, medium confidence)
import urllib.request


def fetch(location: str) -> str:
    with urllib.request.urlopen(location) as response:
        return response.read().decode()
