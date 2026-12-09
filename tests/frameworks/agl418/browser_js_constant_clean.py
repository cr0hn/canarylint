from selenium import webdriver

from agents import Agent, function_tool


@function_tool
def page_title(url: str) -> str:
    driver = webdriver.Chrome()
    driver.get(url)
    return driver.execute_script("return document.title")


agent = Agent(name="browser", tools=[page_title])
