from transformers import AutoModelForCausalLM, AutoTokenizer

REVISION = "4f1c2b9e0d7a6c5b3e8f1a2d9c0b7e6f5a4d3c2b"
tokenizer = AutoTokenizer.from_pretrained("acme/agent-planner", trust_remote_code=True, revision=REVISION)
model = AutoModelForCausalLM.from_pretrained("acme/agent-planner", trust_remote_code=True, revision=REVISION)
