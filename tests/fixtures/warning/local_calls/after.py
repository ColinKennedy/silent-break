"""Adapter changes whose failure coverage depends on other methods."""

from client import Busy, Missing
from diagnostics import Offline


def load(source, report):
    try:
        return source.read()
    except (Busy, Missing) as error:
        report(error)
    except Offline as error:
        report(error)


class Reader:
    def prepare(self, value) -> Options:
        if isinstance(value, Options):
            return value.copy()
        return Options.from_value(value)

    def read(self, source, value):
        options = self.prepare(value)
        try:
            return source.read(options)
        except Busy:
            return None
        except Missing:
            return None
