from langchain_community.chat_message_histories import RedisChatMessageHistory


def history_for(tenant_id: str, user_id: str) -> RedisChatMessageHistory:
    return RedisChatMessageHistory(f"{tenant_id}:{user_id}", url="redis://localhost:6379")
