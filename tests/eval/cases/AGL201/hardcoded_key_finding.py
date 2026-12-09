# rule: AGL201
# finding: a recognized SDK client receives a literal bearing the OpenAI key shape and
# high entropy as a credential parameter (value is a dummy, never printed)
from openai import OpenAI

API_KEY = "sk-proj-9f4Kc2mQx7vN1sTzWd8Yb3Eh6J0rLpA5uC2iG4oXwDqM"


def make_client() -> OpenAI:
    return OpenAI(api_key=API_KEY)
