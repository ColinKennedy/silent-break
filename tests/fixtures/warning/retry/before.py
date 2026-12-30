def fetch():
    result = read()
    while result is None and pending():
        pause()
        result = read()
    if result is None:
        result = fallback()
    return result
