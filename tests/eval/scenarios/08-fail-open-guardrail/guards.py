# scenario: a run-level input guardrail trips on destructive shell commands
from agents import Agent, GuardrailFunctionOutput
from agents.decorators import input_guardrail


@input_guardrail
async def no_destructive_commands(ctx, agent, inp, context) -> GuardrailFunctionOutput:
    blocked = "rm -rf" in str(inp)
    return GuardrailFunctionOutput(
        output_info="blocked destructive command" if blocked else None,
        tripwire_triggered=blocked,
    )


admin = Agent(name="admin", input_guardrails=[no_destructive_commands])
