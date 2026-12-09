from sentence_transformers import SentenceTransformer

embedder = SentenceTransformer(
    "acme/agent-memory-embeddings",
    trust_remote_code=True,
    revision="9b8a7c6d5e4f3a2b1c0d9e8f7a6b5c4d3e2f1a0b",
)
