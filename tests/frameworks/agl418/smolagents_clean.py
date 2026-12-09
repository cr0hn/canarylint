from smolagents import CodeAgent

agent = CodeAgent(
    tools=[],
    model=model,
    additional_authorized_imports=["os"],
    executor_type="docker",
)
