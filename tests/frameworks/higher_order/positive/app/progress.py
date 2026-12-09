import asyncio


async def run_with_progress(ctx, func, *args, timeout=None):
    if ctx is None:
        return await asyncio.to_thread(func, *args)
    return None


def call_it(func, *args):
    return func(*args)
