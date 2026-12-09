from transformers import AutoModelForCausalLM, AutoTokenizer

tokenizer = AutoTokenizer.from_pretrained("acme/agent-planner", trust_remote_code=True)
model = AutoModelForCausalLM.from_pretrained("acme/agent-planner", trust_remote_code=True)
