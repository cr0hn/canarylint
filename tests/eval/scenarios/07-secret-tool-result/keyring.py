# scenario: the vault helper reads a provider credential from the recognized
# environment source
import os


def load_token() -> str:
    return os.environ["OPENAI_API_KEY"]
