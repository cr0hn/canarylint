import google.generativeai as genai
from google.generativeai.types import HarmBlockThreshold, HarmCategory

model = genai.GenerativeModel(
    "gemini-2.5-pro",
    safety_settings={HarmCategory.HARM_CATEGORY_HARASSMENT: HarmBlockThreshold.BLOCK_MEDIUM_AND_ABOVE},
)
