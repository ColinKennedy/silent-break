def lookup(value: int) -> int:
    if value == 0:
        raise ValueError("missing")

    return value


def parse(value: int) -> int:
    if value < 0:
        raise ValueError("negative")

    return value


def load(value: int) -> int:
    try:
        raw = lookup(value)
    except ValueError:
        return 0
    else:
        return parse(raw)
