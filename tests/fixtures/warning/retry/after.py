def fetch():
    result = read()
    while result is None and pending():
        if cancelled():
            return result
        pause()
        result = read()
    if result is None:
        result = fallback()
    return result
