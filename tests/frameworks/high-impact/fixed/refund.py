import stripe
from pydantic_ai import Agent, DeferredToolRequests

agent = Agent("openai:gpt-5", output_type=[str, DeferredToolRequests])


@agent.tool_plain(requires_approval=True)
def refund(target: str) -> str:
    stripe.Refund.create(payment_intent=target)
    return "done"
