# rule: AGL502
# clean: the parameter `client` shadows the Anthropic SDK object name but is a job
# poller stub, so the bounded loop makes no model call
def poll(client, job_id: str) -> str:
    attempts = 0
    while attempts < 5:
        attempts += 1
        if client.done(job_id):
            return job_id
    return "timeout"
