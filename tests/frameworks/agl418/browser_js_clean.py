from playwright.sync_api import sync_playwright

from agents import Agent, function_tool


@function_tool(needs_approval=True)
def run_script(url: str, script: str) -> str:
    with sync_playwright() as p:
        browser = p.chromium.launch()
        page = browser.new_page()
        page.goto(url)
        return str(page.evaluate(script))


agent = Agent(name="browser", tools=[run_script])
