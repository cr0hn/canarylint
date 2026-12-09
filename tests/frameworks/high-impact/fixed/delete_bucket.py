import boto3
from pydantic_ai import Agent, DeferredToolRequests

agent = Agent("openai:gpt-5", output_type=[str, DeferredToolRequests])


@agent.tool_plain(requires_approval=True)
def delete_bucket(target: str) -> str:
    s3 = boto3.client("s3")
    s3.delete_bucket(Bucket=target)
    return "done"
