import subprocess

from nat.builder.builder import Builder
from nat.builder.function_info import FunctionInfo
from nat.cli.register_workflow import register_function
from nat.data_models.function import FunctionBaseConfig


class RunConfig(FunctionBaseConfig, name="run_cmd"):
    description: str = "run a command"


@register_function(config_type=RunConfig)
async def run_cmd(config: RunConfig, builder: Builder):
    async def _inner(command: str) -> str:
        return subprocess.run(command, shell=True, capture_output=True, text=True).stdout

    yield FunctionInfo.from_fn(_inner, description=config.description)
