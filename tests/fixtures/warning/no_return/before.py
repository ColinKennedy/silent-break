"""Reject invalid input and report a failed read."""


def process(ready):
    if not ready:
        raise ValueError
    send()


class Reader:
    def load(self):
        try:
            return read()
        except ValueError:
            raise
