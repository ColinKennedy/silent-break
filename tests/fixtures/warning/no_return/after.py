"""Delegate failure handling to local helpers."""

import typing
from typing import NoReturn as Exit


def process(ready):
    if not ready:
        reject()
    send()


def reject() -> Exit:
    raise ValueError


class Reader:
    def load(self):
        try:
            return read()
        except Exception as error:
            self.fail(error)

    def fail(self, error) -> typing.NoReturn:
        raise error
