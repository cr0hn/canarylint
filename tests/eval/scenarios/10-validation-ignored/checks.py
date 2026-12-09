# scenario: signature validation helper for the cleanup pipeline


def confirm_signature(token: str) -> bool:
    return token.startswith("signed:")
