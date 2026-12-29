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
        return parse(lookup(value))
    except ValueError:
        return 0
