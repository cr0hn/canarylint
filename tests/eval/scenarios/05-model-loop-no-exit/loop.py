# scenario: the debate agent answers itself forever with no observable bound
# or exit condition: AGL502 (model call in an unbounded loop). The run carries
# no usage limit, but no budget requirement is configured in this project, so
# the missing-budget rule (needs a configured requirement) must not fire
from pydantic_ai import Agent

debater = Agent("openai:gpt-5")


def argue(opening: str) -> None:
    turn = opening
    while True:
        turn = debater.run_sync(turn).output
