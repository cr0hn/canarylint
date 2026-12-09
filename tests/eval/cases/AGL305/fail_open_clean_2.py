# rule: AGL305
# clean: the parameter `client` shadows the SDK client naming convention but is a task
# queue stub with no guardrail machinery, so no fail-open pattern exists
def drain(client) -> None:
    try:
        client.submit([])
    except RuntimeError:
        raise
