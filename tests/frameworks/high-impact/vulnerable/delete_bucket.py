import boto3
from pydantic_ai import Agent

agent = Agent("openai:gpt-5", output_type=str)


@agent.tool_plain
def delete_bucket(target: str) -> str:
    s3 = boto3.client("s3")
    s3.delete_bucket(Bucket=target)
    return "done"
