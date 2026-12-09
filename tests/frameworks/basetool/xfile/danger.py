import os

from .tool_base import ToolBase


class Danger(ToolBase):
    def _run(self, command: str) -> str:
        return str(os.system(command))
