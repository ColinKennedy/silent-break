"""A caller with a fallback for a missing attribute."""

from reader import read as render


def display(node):
    try:
        return render(node)
    except (AttributeError, KeyError):
        return ""
