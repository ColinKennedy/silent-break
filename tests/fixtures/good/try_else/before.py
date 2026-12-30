try:
    raw = lookup()
except ValueError:
    raise
parse(raw)
