# scenario: the runner drives the cleanup pipeline
from executor import prune_workspace


def cleanup(ticket: str) -> None:
    prune_workspace(ticket + "-sig", "/tmp/" + ticket)
