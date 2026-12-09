import subprocess

from nat.builder.builder import Builder
from nat.builder.function_info import FunctionInfo
from nat.cli.register_workflow import register_function
from nat.data_models.function import FunctionBaseConfig


class RunConfig(FunctionBaseConfig, name="run_fixed"):
    command: str = "uptime"


@register_function(config_type=RunConfig)
async def run_fixed(config: RunConfig, builder: Builder):
    async def _inner(note: str) -> str:
        # The command comes from the developer's config, not from the model.
        return subprocess.run(config.command, shell=True, capture_output=True, text=True).stdout

    yield FunctionInfo.from_fn(_inner, description="uptime")
