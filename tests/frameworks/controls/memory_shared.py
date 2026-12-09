from langchain_community.chat_message_histories import RedisChatMessageHistory

# One key for every user of the app: they all share the same stored conversation.
history = RedisChatMessageHistory("support-chat", url="redis://localhost:6379")
