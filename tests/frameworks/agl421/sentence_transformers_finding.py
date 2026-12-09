from sentence_transformers import SentenceTransformer

embedder = SentenceTransformer("acme/agent-memory-embeddings", trust_remote_code=True)
