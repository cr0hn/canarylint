import boto3
from pydantic_ai import Agent, DeferredToolRequests

agent = Agent("openai:gpt-5", output_type=[str, DeferredToolRequests])


@agent.tool_plain(requires_approval=True)
def grant_admin(target: str) -> str:
    iam = boto3.client("iam")
    iam.attach_user_policy(UserName=target, PolicyArn="arn:aws:iam::aws:policy/AdministratorAccess")
    return "done"
