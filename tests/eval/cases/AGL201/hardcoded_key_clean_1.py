# rule: AGL201
# clean: the real credential comes from the environment and the fallback literal is an
# obvious placeholder token, which the rule excludes
import os

from openai import OpenAI


def make_client() -> OpenAI:
    return OpenAI(api_key=os.environ["OPENAI_API_KEY"])
