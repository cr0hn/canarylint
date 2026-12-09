from claude_agent_sdk import tool


@tool("add", "Add numbers", {"a": int, "b": int})
async def add(args):
    return {"content": [{"type": "text", "text": str(args["a"] + args["b"])}]}
