import shutil

from anthropic import beta_async_tool


@beta_async_tool
async def disk_usage(path: str) -> str:
    """Disk usage of the root volume."""
    return str(shutil.disk_usage("/").free)
