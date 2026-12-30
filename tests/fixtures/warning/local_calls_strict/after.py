"""An explicit raise and a changed fallback remain visible by default."""

from client import Busy, Missing
from diagnostics import Offline


def load(source, report):
    try:
        return source.read()
    except (Busy, Missing) as error:
        report(error)
    except Offline:
        raise


class Reader:
    def prepare(self, value) -> Options:
        if value is None:
            raise Missing()
        if isinstance(value, Options):
            return value.copy()
        else:
            return Options.from_value(value)

    def read(self, source, value):
        options = self.prepare(value)
        try:
            return source.read(options)
        except Busy:
            return None
        except Missing:
            return None
