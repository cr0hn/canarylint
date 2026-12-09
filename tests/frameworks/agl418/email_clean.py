import smtplib
from email.message import EmailMessage

from agents import Agent, function_tool


@function_tool(needs_approval=True)
def send_mail(to: str, body: str) -> str:
    message = EmailMessage()
    message["To"] = to
    message.set_content(body)
    with smtplib.SMTP("localhost") as server:
        server.send_message(message)
    return "sent"


agent = Agent(name="mailer", tools=[send_mail])
