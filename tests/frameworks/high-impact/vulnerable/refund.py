import stripe
from pydantic_ai import Agent

agent = Agent("openai:gpt-5", output_type=str)


@agent.tool_plain
def refund(target: str) -> str:
    stripe.Refund.create(payment_intent=target)
    return "done"
