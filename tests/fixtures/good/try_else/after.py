try:
    raw = lookup()
except ValueError:
    raise
else:
    parse(raw)
