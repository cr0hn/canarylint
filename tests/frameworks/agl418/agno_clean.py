from agno.agent import Agent
from agno.tools.shell import ShellTools
from agno.tools.slack import SlackTools

agent = Agent(
    tools=[
        ShellTools(requires_confirmation_tools=["run_shell_command"]),
        SlackTools(enable_send_message=False, enable_send_message_thread=False),
    ]
)
